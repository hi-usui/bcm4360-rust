// SPDX-License-Identifier: GPL-2.0
//! PCI driver and mac80211 glue: the parts of b43-next's main.c and
//! bcma-next's host_pci.c that talk to the kernel. Every call into the
//! hardware layer is made under `Wl::lock` (C `wl->mutex`).

use crate::hw::b43::{self as b43, Dev, TxQueueParams};
use crate::hw::bcma::regs::BCMN_CORE_80211;
use crate::hw::bcma::Bus;
use crate::hw::wowlan::{self as wow, GroupKey, GroupRekey, Rekey, Wake};
use crate::platform::{self, Io};
use crate::sys;
use core::ffi::{c_int, c_uint, c_void};
use core::mem::{size_of, MaybeUninit};
use core::pin::Pin;
use core::ptr::{addr_of_mut, copy_nonoverlapping, null_mut};
use core::sync::atomic::{AtomicI64, Ordering};
use kernel::prelude::*;
use kernel::sync::{Mutex, SpinLockIrq};
use kernel::{new_mutex, new_spinlock_irq};

const TX_RING: usize = 512;

/// Frames from `op_tx()` (atomic context) waiting for the TX work.
pub struct TxRing {
    skb: [*mut sys::sk_buff; TX_RING],
    head: usize,
    len: usize,
}

// SAFETY: the pointers are owned frames, moved between contexts under the lock.
unsafe impl Send for TxRing {}

impl TxRing {
    fn push(&mut self, skb: *mut sys::sk_buff) -> bool {
        if self.len == TX_RING {
            return false;
        }
        self.skb[(self.head + self.len) % TX_RING] = skb;
        self.len += 1;
        true
    }
    fn pop(&mut self) -> Option<*mut sys::sk_buff> {
        if self.len == 0 {
            return None;
        }
        let s = self.skb[self.head];
        self.head = (self.head + 1) % TX_RING;
        self.len -= 1;
        Some(s)
    }
    fn push_front(&mut self, skb: *mut sys::sk_buff) -> bool {
        if self.len == TX_RING {
            return false;
        }
        self.head = (self.head + TX_RING - 1) % TX_RING;
        self.skb[self.head] = skb;
        self.len += 1;
        true
    }
}

/// `b43_5ghz_acphy_chantable`: the 802.11ac UNII 20 MHz channels of the
/// BCM4352/4360 AC-PHY.
const CHANNELS_5GHZ: [u16; 25] = [
    36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 144, 149, 153, 157, 161, 165,
];

/// `struct b43_wl` and the device: one per PCI device.
pub struct Wl {
    pub hw: *mut sys::ieee80211_hw,
    pdev: *mut sys::pci_dev,
    mmio: *mut c_void,
    irq: c_int,
    nvec: c_int,
    regions: bool,
    irq_requested: bool,
    registered: bool,
    dev: *mut Dev,
    lock: Pin<KBox<Mutex<()>>>,
    txq: Pin<KBox<SpinLockIrq<TxRing>>>,
    tx_work: sys::work_struct,
    /// `dev->periodic_work`
    periodic_work: sys::delayed_work,
    /// `dev->restart_work` (`b43_controller_restart()`)
    restart_work: sys::work_struct,
    fw: [*const sys::firmware; 3],
    /// The wake microcode's files, each null if missing (`WAKE_FW_NAMES`).
    wake_fw: [*const sys::firmware; 4],
    channels: [sys::ieee80211_channel; 14],
    channels_5ghz: [sys::ieee80211_channel; CHANNELS_5GHZ.len()],
    rates: [sys::ieee80211_rate; 12],
    band: sys::ieee80211_supported_band,
    band_5ghz: sys::ieee80211_supported_band,
    /// The station interface (`wl->vif`), null without one.
    vif: *mut sys::ieee80211_vif,
}

/// Runs `f` on the device under the driver mutex.
fn with_dev<R>(wl: &Wl, f: impl FnOnce(&mut Dev) -> R) -> R {
    let _g = wl.lock.lock();
    // SAFETY: the device lives as long as wl; the mutex serialises access.
    let dev = unsafe { &mut *wl.dev };
    let r = f(dev);
    if dev.txpower_adjust_pending {
        b43::b43_txpower_adjust_work(dev);
    }
    restart_check(wl, dev);
    r
}

/// Queues the restart work when `b43_controller_restart()` asked for it;
/// queued already, it is not queued twice.
fn restart_check(wl: &Wl, dev: &Dev) {
    let wlp = dev.bus.io.wl;
    if dev.restart_pending && wl.registered && !wlp.is_null() {
        // SAFETY: wlp is wl, registered with mac80211: its workqueue is up.
        unsafe { sys::ieee80211_queue_work(wl.hw, addr_of_mut!((*wlp).restart_work)) };
    }
}

/// `b43_chip_reset()` by mac80211's restart: the device stopped and its
/// interface forgotten (`b43::b43_restart_prepare()`), mac80211 starts it
/// and sets it up again, the interface, its station and the keys
/// (`ieee80211_restart_hw()`). The frames in the queues are dropped.
unsafe extern "C" fn restart_work(work: *mut sys::work_struct) {
    // SAFETY: the work is embedded in a live Wl.
    let wlp = unsafe { work.cast::<u8>().sub(core::mem::offset_of!(Wl, restart_work)).cast::<Wl>() };
    // SAFETY: as above.
    let wl = unsafe { &*wlp };
    {
        let _g = wl.lock.lock();
        // SAFETY: under the mutex.
        if !unsafe { (*wl.dev).restart_pending } {
            return;
        }
    }
    // Stopped before the device, outside the mutex: op_start() queues the
    // periodic work again.
    // SAFETY: the works belong to wl.
    unsafe {
        sys::cancel_delayed_work_sync(addr_of_mut!((*wlp).periodic_work));
        sys::cancel_work_sync(addr_of_mut!((*wlp).tx_work));
    }
    let up = with_dev(wl, |dev| {
        let up = b43::b43_restart_prepare(dev);
        if up {
            dev.bus.io.forget_keys();
            // mac80211 stops its queues; its restart work starts the
            // device once the mutex is free (op_start()).
            // SAFETY: the hw is registered (restart_check()).
            unsafe { sys::ieee80211_restart_hw(wl.hw) };
        }
        up
    });
    while let Some(skb) = wl.txq.lock().pop() {
        // SAFETY: frames we hold.
        unsafe { sys::ieee80211_free_txskb(wl.hw, skb) };
    }
    if up {
        pr_info!("Controller stopped: mac80211 restarts it\n");
    }
}

/// Not in b43-next: the chip reset and its bus set up again,
/// from within (`Bus::chip_reset()`), or else by the PCI core
/// (`Io::pci_reset()`; `locked`: the caller holds the device lock). The
/// device is down. True if done.
fn chip_reset(dev: &mut Dev, locked: bool) -> bool {
    if dev.bus.chip_reset() {
        return true;
    }
    let e = dev.bus.io.pci_reset(locked);
    if e != 0 {
        pr_err!("Chip reset failed ({}): reset the PCI device and reload the driver\n", e);
        return false;
    }
    dev.bus.wedged = false;
    dev.bus.bus_resume();
    true
}

/// The glue state of a mac80211 hw (`hw->priv` holds a pointer to it).
unsafe fn hw_to_wlp(hw: *mut sys::ieee80211_hw) -> *mut Wl {
    // SAFETY: priv holds the Wl pointer from probe until free_hw.
    unsafe { *((*hw).priv_ as *mut *mut Wl) }
}
unsafe fn hw_to_wl<'a>(hw: *mut sys::ieee80211_hw) -> &'a Wl {
    // SAFETY: as hw_to_wlp().
    unsafe { &*hw_to_wlp(hw) }
}

pub unsafe fn queue_tx_work(wl: *mut Wl) {
    // SAFETY: wl and its hw are live while frames flow.
    unsafe { sys::ieee80211_queue_work((*wl).hw, addr_of_mut!((*wl).tx_work)) };
}

/// `ieee80211_send_bar()` on the station interface.
pub unsafe fn send_bar(wl: *mut Wl, ra: &[u8; 6], tid: u8, ssn: u16) {
    // SAFETY: wl is live; its vif is mac80211's while it is set.
    unsafe {
        let vif = (*wl).vif;
        if vif.is_null() {
            return;
        }
        let mut ra = *ra;
        sys::ieee80211_send_bar(vif, ra.as_mut_ptr(), tid as u16, ssn);
    }
}

/// Frames back to the head of the TX queue, in order, their Retry bit set
/// (`b43_dma_ampdu_resend()` and `b43_dma_ampdu_resend_flush()`).
pub unsafe fn tx_requeue(wl: *mut Wl, tokens: &[usize]) {
    // SAFETY: wl is live; the tokens are frames the driver holds.
    unsafe {
        let mut dropped = [null_mut::<sys::sk_buff>(); 8];
        let mut ndropped = 0;
        {
            let mut q = (*wl).txq.lock();
            for &t in tokens.iter().rev() {
                let skb = t as *mut sys::sk_buff;
                // frame_control |= IEEE80211_FCTL_RETRY
                *(*skb).data.add(1) |= 0x08;
                if !q.push_front(skb) {
                    if ndropped < dropped.len() {
                        dropped[ndropped] = skb;
                        ndropped += 1;
                    }
                }
            }
        }
        for &skb in &dropped[..ndropped] {
            sys::ieee80211_free_txskb((*wl).hw, skb);
        }
        queue_tx_work(wl);
    }
}

/// Whether no frame waits in the TX queue.
pub unsafe fn tx_queue_empty(wl: *mut Wl) -> bool {
    // SAFETY: wl is live.
    unsafe { (*wl).txq.lock().len == 0 }
}

// ---------------------------------------------------------------------------
// TX
// ---------------------------------------------------------------------------

unsafe extern "C" fn op_tx(hw: *mut sys::ieee80211_hw, _control: *mut sys::ieee80211_tx_control, skb: *mut sys::sk_buff) {
    // SAFETY: mac80211 hands over the frame; hw is ours.
    unsafe {
        let wl = hw_to_wlp(hw);
        let ok = (*wl).txq.lock().push(skb);
        if !ok {
            sys::ieee80211_free_txskb(hw, skb);
            return;
        }
        queue_tx_work(wl);
    }
}

/// `b43_tx_work()`
unsafe extern "C" fn tx_work(work: *mut sys::work_struct) {
    // SAFETY: the work is embedded in a live Wl.
    let wl = unsafe { &*(work.cast::<u8>().sub(core::mem::offset_of!(Wl, tx_work)).cast::<Wl>()) };
    let _g = wl.lock.lock();
    // SAFETY: under the mutex.
    let dev = unsafe { &mut *wl.dev };
    loop {
        let Some(skb) = wl.txq.lock().pop() else { break };
        // SAFETY: a frame we own until it is queued or freed.
        unsafe {
            let len = (*skb).len as usize;
            let mut info = platform::tx_info_get(skb);
            if !b43::b43_tx_ok(dev, &info, len) || (*skb).data_len != 0 {
                sys::ieee80211_free_txskb(wl.hw, skb);
                continue;
            }
            let frame = core::slice::from_raw_parts_mut((*skb).data, len);
            let queue = (*skb).queue_mapping as u8;
            let err = b43::b43_tx_frame(dev, frame, &mut info, queue, skb as usize);
            if err == -(b43::ENOSPC) {
                // Just taken off the queue: there is room.
                wl.txq.lock().push_front(skb);
                break;
            }
            if err != 0 {
                sys::ieee80211_free_txskb(wl.hw, skb);
                continue;
            }
            platform::tx_info_put_rates(skb, &info);
        }
    }
    restart_check(wl, dev);
}

/// `TIMER_IRQSAFE`
const TIMER_IRQSAFE: u32 = 0x0020_0000;

/// `b43_periodic_work_handler()`: requeues itself while the device runs.
unsafe extern "C" fn periodic_work(work: *mut sys::work_struct) {
    // SAFETY: the work is the first member of the delayed work in a live Wl.
    unsafe {
        let wl = work.cast::<u8>().sub(core::mem::offset_of!(Wl, periodic_work)).cast::<Wl>();
        let ms = with_dev(&*wl, b43::b43_periodic_work);
        if ms != 0 {
            queue_periodic_work(wl, ms);
        }
    }
}

unsafe fn queue_periodic_work(wl: *mut Wl, ms: u32) {
    // SAFETY: wl and its hw are live while the device runs.
    unsafe {
        sys::ieee80211_queue_delayed_work((*wl).hw, addr_of_mut!((*wl).periodic_work), sys::__msecs_to_jiffies(ms));
    }
}

// ---------------------------------------------------------------------------
// mac80211 callbacks
// ---------------------------------------------------------------------------

/// `hw->conf` into `dev.conf`.
unsafe fn conf_sync(dev: &mut Dev, hw: *mut sys::ieee80211_hw) {
    // SAFETY: hw is live; mac80211 holds the wiphy lock around config.
    unsafe {
        let c = &(*hw).conf;
        dev.conf.flags = c.flags;
        dev.conf.power_level = c.power_level;
        dev.conf.listen_interval = c.listen_interval;
        dev.conf.long_frame_max_tx_count = c.long_frame_max_tx_count;
        dev.conf.short_frame_max_tx_count = c.short_frame_max_tx_count;
        dev.conf.radar_enabled = c.radar_enabled;
        let d = &c.chandef;
        if !d.chan.is_null() {
            dev.conf.chandef.chan = chan_mirror(&*d.chan);
        }
        dev.conf.chandef.width = d.width as u32;
        dev.conf.chandef.center_freq1 = d.center_freq1;
        dev.conf.chandef.center_freq2 = d.center_freq2;
    }
}

fn chan_mirror(c: &sys::ieee80211_channel) -> b43::Channel {
    b43::Channel {
        band: c.band as u32,
        center_freq: c.center_freq as u16,
        freq_offset: c.freq_offset,
        hw_value: c.hw_value,
        flags: c.flags,
        max_antenna_gain: c.max_antenna_gain,
        max_power: c.max_power,
        max_reg_power: c.max_reg_power,
        orig_flags: c.orig_flags,
        dfs_state: c.dfs_state as u32,
        dfs_cac_ms: c.dfs_cac_ms,
    }
}

/// The wiphy's channels (regulatory limits included) into the device.
fn channels_sync(wl: &Wl, dev: &mut Dev) {
    for (i, c) in Iterator::chain(wl.channels.iter(), wl.channels_5ghz.iter()).enumerate() {
        if i < dev.wiphy_channels.len() {
            dev.wiphy_channels[i] = chan_mirror(c);
        }
    }
}

/// A band's HT and VHT capabilities (`b43_ac_set_ht_vht_cap()`'s).
fn band_caps(band: &mut sys::ieee80211_supported_band, c: &b43::BandCap) {
    let ht = &mut band.ht_cap;
    ht.cap = c.ht_cap.cap;
    ht.ht_supported = c.ht_cap.ht_supported;
    ht.ampdu_factor = c.ht_cap.ampdu_factor;
    ht.ampdu_density = c.ht_cap.ampdu_density;
    ht.mcs.rx_mask = c.ht_cap.rx_mask;
    ht.mcs.rx_highest = c.ht_cap.rx_highest.to_le();
    ht.mcs.tx_params = c.ht_cap.tx_params;
    let vht = &mut band.vht_cap;
    vht.vht_supported = c.vht_cap.vht_supported;
    vht.cap = c.vht_cap.cap;
    vht.vht_mcs.rx_mcs_map = c.vht_cap.rx_mcs_map.to_le();
    vht.vht_mcs.tx_mcs_map = c.vht_cap.tx_mcs_map.to_le();
}

/// `vif` and its BSS configuration into `dev.vif`.
unsafe fn vif_sync(dev: &mut Dev, vif: *mut sys::ieee80211_vif) {
    // SAFETY: vif is live for the callback.
    unsafe {
        let v = &*vif;
        dev.vif.present = true;
        dev.vif.r#type = v.type_ as i32;
        dev.vif.addr = v.addr;
        let b = &v.bss_conf;
        dev.vif.bssid = if b.bssid.is_null() { [0; 6] } else { *(b.bssid as *const [u8; 6]) };
        dev.vif.beacon_int = b.beacon_int;
        dev.vif.dtim_period = b.dtim_period;
        dev.vif.enable_beacon = b.enable_beacon;
        dev.vif.use_short_slot = b.use_short_slot;
        dev.vif.use_short_preamble = b.use_short_preamble;
        dev.vif.use_cts_prot = b.use_cts_prot;
        dev.vif.basic_rates = b.basic_rates;
        dev.vif.txpower = b.txpower;
        dev.vif.sync_tsf = b.sync_tsf;
        dev.vif.sync_dtim_count = b.sync_dtim_count;
        dev.vif.assoc = v.cfg.assoc;
        dev.vif.aid = v.cfg.aid;
        dev.vif.ps = v.cfg.ps;
    }
}

unsafe extern "C" fn op_start(hw: *mut sys::ieee80211_hw) -> c_int {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    let err = with_dev(wl, |dev| {
        // Still up: mac80211 restarts the device without the driver asking
        // (ieee80211_restart_hw(), as debugfs `reset` does), and adds the
        // interface, its station and the keys again after this.
        if b43::b43_status(dev) >= b43::B43_STAT_INITIALIZED {
            dev.restart_pending = true;
            b43::b43_restart_prepare(dev);
            dev.bus.io.forget_keys();
        }
        if dev.bus.wedged {
            pr_warn!("Resetting the wedged chip\n");
            chip_reset(dev, false);
        }
        // SAFETY: hw is live.
        unsafe { conf_sync(dev, hw) };
        channels_sync(wl, dev);
        b43::b43_op_start(dev)
    });
    if err != 0 {
        pr_err!("start failed: {}\n", err);
        return err;
    }
    // SAFETY: as above. b43_wireless_core_start() wakes the queues, those
    // a full DMA ring stopped included, and queues the periodic work after
    // a second (the AC-PHY has 1-second work).
    unsafe {
        sys::ieee80211_wake_queues(hw);
        op_config(hw, -1, !0);
        queue_periodic_work(hw_to_wlp(hw), 1000);
    }
    0
}

unsafe extern "C" fn op_stop(hw: *mut sys::ieee80211_hw, _suspend: bool) {
    // SAFETY: mac80211 callback on our hw.
    let wlp = unsafe { hw_to_wlp(hw) };
    // SAFETY: as above.
    let wl = unsafe { &*wlp };
    // SAFETY: the works belong to wl; cancelled without the mutex held.
    unsafe { sys::cancel_delayed_work_sync(addr_of_mut!((*wlp).periodic_work)) };
    with_dev(wl, b43::b43_op_stop);
    // SAFETY: as above.
    unsafe { sys::cancel_work_sync(addr_of_mut!((*wlp).tx_work)) };
    while let Some(skb) = wl.txq.lock().pop() {
        // SAFETY: frames we hold.
        unsafe { sys::ieee80211_free_txskb(hw, skb) };
    }
}

unsafe extern "C" fn op_config(hw: *mut sys::ieee80211_hw, _radio_idx: c_int, changed: u32) -> c_int {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    with_dev(wl, |dev| {
        // SAFETY: hw is live.
        unsafe { conf_sync(dev, hw) };
        channels_sync(wl, dev);
        b43::b43_op_config(dev, changed)
    })
}

unsafe extern "C" fn op_add_interface(hw: *mut sys::ieee80211_hw, vif: *mut sys::ieee80211_vif) -> c_int {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    let err = with_dev(wl, |dev| {
        // SAFETY: vif is live.
        unsafe { vif_sync(dev, vif) };
        b43::b43_op_add_interface(dev)
    });
    if err == 0 {
        // SAFETY: as above; the vif is mac80211's until remove_interface.
        unsafe {
            (*hw_to_wlp(hw)).vif = vif;
            op_bss_info_changed(hw, vif, addr_of_mut!((*vif).bss_conf), !0);
        }
    }
    err
}

unsafe extern "C" fn op_remove_interface(hw: *mut sys::ieee80211_hw, _vif: *mut sys::ieee80211_vif) {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    with_dev(wl, |dev| {
        // SAFETY: the vif goes; nothing sends on it any more.
        unsafe { (*hw_to_wlp(hw)).vif = null_mut() };
        dev.bus.io.forget_keys();
        b43::b43_op_remove_interface(dev)
    });
}

unsafe extern "C" fn op_sta_state(
    hw: *mut sys::ieee80211_hw,
    _vif: *mut sys::ieee80211_vif,
    sta: *mut sys::ieee80211_sta,
    old_state: sys::ieee80211_sta_state,
    new_state: sys::ieee80211_sta_state,
) -> c_int {
    // SAFETY: mac80211 callback on our hw; sta is valid.
    unsafe {
        let wl = hw_to_wl(hw);
        let addr = (*sta).addr;
        with_dev(wl, |dev| b43::b43_op_sta_state(dev, &addr, old_state as u32, new_state as u32))
    }
}

unsafe extern "C" fn op_ampdu_action(
    hw: *mut sys::ieee80211_hw,
    vif: *mut sys::ieee80211_vif,
    params: *mut sys::ieee80211_ampdu_params,
) -> c_int {
    // SAFETY: mac80211 callback on our hw; params and its station are valid.
    unsafe {
        let wl = hw_to_wl(hw);
        let p = &*params;
        let sta = &*p.sta;
        let ap = b43::AmpduParams {
            action: p.action as u32,
            addr: sta.addr,
            tid: p.tid,
            buf_size: p.buf_size,
            ht_ampdu_factor: sta.deflink.ht_cap.ampdu_factor,
            ht_ampdu_density: sta.deflink.ht_cap.ampdu_density,
            vht_supported: sta.deflink.vht_cap.vht_supported,
            vht_cap: sta.deflink.vht_cap.cap,
        };
        let r = with_dev(wl, |dev| b43::b43_ampdu_action(dev, &ap));
        if ap.action == b43::IEEE80211_AMPDU_TX_STOP_CONT {
            sys::ieee80211_stop_tx_ba_cb_irqsafe(vif, sta.addr.as_ptr(), p.tid);
        }
        r
    }
}

/// `b43_op_flush()`: waits up to 500 ms for the queued frames, whether or
/// not mac80211 asks to drop them.
unsafe extern "C" fn op_flush(hw: *mut sys::ieee80211_hw, _vif: *mut sys::ieee80211_vif, _queues: u32, _drop: bool) {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    for _ in 0..250 {
        if wl.txq.lock().len == 0 && with_dev(wl, b43::b43_tx_flushed) {
            return;
        }
        // SAFETY: process context.
        unsafe { sys::usleep_range_state(2000, 2500, sys::TASK_UNINTERRUPTIBLE) };
    }
    pr_debug!("TX flush timed out\n");
}

unsafe extern "C" fn op_bss_info_changed(
    hw: *mut sys::ieee80211_hw,
    vif: *mut sys::ieee80211_vif,
    _info: *mut sys::ieee80211_bss_conf,
    changed: u64,
) {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    with_dev(wl, |dev| {
        // SAFETY: vif is live.
        unsafe { vif_sync(dev, vif) };
        if !dev.vif.assoc {
            dev.bus.io.forget_keys();
        }
        b43::b43_op_bss_info_changed(dev, changed)
    });
}

unsafe extern "C" fn op_configure_filter(hw: *mut sys::ieee80211_hw, changed: c_uint, total: *mut c_uint, _mc: u64) {
    // SAFETY: mac80211 callback on our hw; total is valid.
    unsafe {
        let wl = hw_to_wl(hw);
        let t = *total;
        *total = with_dev(wl, |dev| b43::b43_op_configure_filter(dev, changed, t));
    }
}

unsafe extern "C" fn op_conf_tx(
    hw: *mut sys::ieee80211_hw,
    _vif: *mut sys::ieee80211_vif,
    _link_id: c_uint,
    ac: u16,
    params: *const sys::ieee80211_tx_queue_params,
) -> c_int {
    // SAFETY: mac80211 callback on our hw; params is valid.
    unsafe {
        let wl = hw_to_wl(hw);
        let p = &*params;
        let q = TxQueueParams { txop: p.txop, cw_min: p.cw_min, cw_max: p.cw_max, aifs: p.aifs, acm: p.acm, uapsd: p.uapsd };
        with_dev(wl, |dev| b43::b43_op_conf_tx(dev, ac as u32, &q))
    }
}

unsafe extern "C" fn op_set_key(
    hw: *mut sys::ieee80211_hw,
    cmd: sys::set_key_cmd,
    _vif: *mut sys::ieee80211_vif,
    sta: *mut sys::ieee80211_sta,
    key: *mut sys::ieee80211_key_conf,
) -> c_int {
    // SAFETY: mac80211 callback on our hw; key is valid, sta may be null.
    unsafe {
        let wl = hw_to_wl(hw);
        let k = &mut *key;
        let mut kc = b43::KeyConf { cipher: k.cipher, keyidx: k.keyidx, flags: k.flags, hw_key_idx: k.hw_key_idx, keylen: k.keylen, ..Default::default() };
        let len = (k.keylen as usize).min(kc.key.len());
        core::ptr::copy_nonoverlapping(k.key.as_ptr(), kc.key.as_mut_ptr(), len);
        let addr = if sta.is_null() { None } else { Some((*sta).addr) };
        let (cipher, pairwise) = (k.cipher, k.flags & b43::IEEE80211_KEY_FLAG_PAIRWISE != 0);
        let r = with_dev(wl, |dev| {
            let io = &mut dev.bus.io;
            if cmd == sys::SET_KEY {
                // Keys the hardware refuses stay with mac80211: the
                // association uses keys either way (op_suspend()).
                io.keyed = true;
                io.mfp |= BIP_CIPHERS.contains(&cipher);
            } else if io.ptk == key {
                io.ptk = null_mut();
            }
            let r = b43::b43_op_set_key(dev, cmd, addr.as_ref(), &mut kc);
            // The keys the driver answers the group key handshake with.
            if r == 0 && cmd == sys::SET_KEY && cipher == b43::WLAN_CIPHER_SUITE_CCMP {
                if pairwise {
                    dev.bus.io.ptk = key;
                } else {
                    dev.bus.io.group_ccmp = true;
                }
            }
            r
        });
        if r == 0 {
            k.flags = kc.flags;
            k.hw_key_idx = kc.hw_key_idx;
        }
        r
    }
}

/// `WLAN_CIPHER_SUITE_AES_CMAC`, `_BIP_GMAC_128`, `_BIP_GMAC_256`,
/// `_BIP_CMAC_256`: the IGTK ciphers.
const BIP_CIPHERS: [u32; 4] = [0x000F_AC06, 0x000F_AC0B, 0x000F_AC0C, 0x000F_AC0D];

/// The KEK, KCK and replay counter of each key handshake, which the driver
/// answers the group key handshake with while the system sleeps.
unsafe extern "C" fn op_set_rekey_data(
    hw: *mut sys::ieee80211_hw,
    _vif: *mut sys::ieee80211_vif,
    data: *mut sys::cfg80211_gtk_rekey_data,
) {
    // SAFETY: mac80211 callback on our hw; data and its keys are valid.
    unsafe {
        let wl = hw_to_wl(hw);
        let d = &*data;
        let mut r = Rekey::ZERO;
        let ok = d.kek_len as usize == r.kek.len()
            && d.kck_len as usize == r.kck.len()
            && !d.kek.is_null()
            && !d.kck.is_null()
            && !d.replay_ctr.is_null();
        if ok {
            copy_nonoverlapping(d.kek, r.kek.as_mut_ptr(), r.kek.len());
            copy_nonoverlapping(d.kck, r.kck.as_mut_ptr(), r.kck.len());
            copy_nonoverlapping(d.replay_ctr, r.replay_ctr.as_mut_ptr(), r.replay_ctr.len());
            r.akm = d.akm;
        }
        with_dev(wl, |dev| dev.bus.io.set_rekey(ok.then_some(r)));
        platform::wipe(&mut r, Rekey::ZERO);
    }
}

unsafe extern "C" fn op_sw_scan_start(hw: *mut sys::ieee80211_hw, _vif: *mut sys::ieee80211_vif, _mac: *const u8) {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    with_dev(wl, b43::b43_op_sw_scan_start);
}

unsafe extern "C" fn op_sw_scan_complete(hw: *mut sys::ieee80211_hw, _vif: *mut sys::ieee80211_vif) {
    // SAFETY: mac80211 callback on our hw.
    let wl = unsafe { hw_to_wl(hw) };
    with_dev(wl, b43::b43_op_sw_scan_complete);
}

unsafe extern "C" fn op_set_rts_threshold(_hw: *mut sys::ieee80211_hw, _radio_idx: c_int, _value: u32) -> c_int {
    0
}

/// Wake on WLAN (not in b43-next): the station stays associated through
/// suspend to idle, its radio and interrupt thread running, and
/// `platform::Io::rx_deliver()` wakes the system on a trigger and answers
/// the AP's group key handshake (`wowlan_rekeyed()`). In suspend to RAM,
/// where the thread stops, the wake microcode does instead
/// (`op_suspend_deep()`). 1, for mac80211's usual suspend (disconnect and
/// stop), when WoWLAN is off, the device may not wake the system, the
/// station is not associated, or the system sleeps deeper still.
unsafe extern "C" fn op_suspend(hw: *mut sys::ieee80211_hw, wowlan: *mut sys::cfg80211_wowlan) -> c_int {
    // SAFETY: mac80211 callback on our hw; wowlan and its patterns are
    // valid or null.
    unsafe {
        let wlp = hw_to_wlp(hw);
        let wl = &*wlp;
        let target = (&raw const sys::pm_suspend_target_state).read();
        if wowlan.is_null() || (*wl.pdev).dev.power.wakeup.is_null() {
            return 1;
        }
        if target == sys::PM_SUSPEND_MEM {
            return op_suspend_deep(wlp, &*wowlan);
        }
        if target != sys::PM_SUSPEND_TO_IDLE {
            return 1;
        }
        let w = &*wowlan;
        let armed = with_dev(wl, |dev| {
            if !dev.vif.assoc {
                return false;
            }
            let io = &mut dev.bus.io;
            // The handshake needs the PTK in the hardware for its frames
            // and a CCMP GTK's slot for the new key.
            let rekey = if io.group_ccmp { io.rekey } else { None };
            let Some(mut b) = platform::Wowlan::boxed(rekey, io.ptk) else { return false };
            let t = &mut b.triggers;
            // `any`: whatever the device can wake on but patterns.
            t.any = w.any;
            t.magic_pkt = w.magic_pkt || w.any;
            t.disconnect = w.disconnect || w.any;
            t.eap_identity_req = w.eap_identity_req || w.any;
            t.four_way_handshake = w.four_way_handshake || w.any;
            t.gtk_rekey_failure = w.gtk_rekey_failure || w.any;
            // cfg80211 holds the patterns to the limits in WOWLAN.
            let n = (w.n_patterns.max(0) as usize).min(wow::N_PATTERNS);
            for (i, q) in t.patterns[..n].iter_mut().enumerate() {
                let p = &*w.patterns.add(i);
                q.len = (p.pattern_len.max(0) as usize).min(wow::PATTERN_MAX);
                q.offset = p.pkt_offset.max(0) as usize;
                copy_nonoverlapping(p.pattern, q.bytes.as_mut_ptr(), q.len);
                copy_nonoverlapping(p.mask, q.mask.as_mut_ptr(), q.len.div_ceil(8));
            }
            t.n_patterns = n;
            t.protected = io.keyed;
            t.mfp = io.mfp;
            t.addr = dev.vif.addr;
            t.bssid = dev.vif.bssid;
            io.wowlan = Some(b);
            true
        });
        if !armed {
            return 1;
        }
        sys::cancel_delayed_work_sync(addr_of_mut!((*wlp).periodic_work));
        0
    }
}

/// Wake on WLAN in suspend to RAM: the wake microcode
/// (`b43::b43_wowl_enable()`) keeps the station associated, the card
/// powered through the host's PERST#, and signals PME on a magic packet,
/// the loss of the association, an EAP identity request, a 4-way handshake
/// or a group key handshake it cannot answer. Patterns are not matched
/// there. It needs the wake microcode, and the association's pairwise key
/// in the hardware if it has keys (AES-CCMP).
unsafe fn op_suspend_deep(wlp: *mut Wl, w: &sys::cfg80211_wowlan) -> c_int {
    // SAFETY: wl is live; mac80211 is quiesced for the suspend.
    let wl = unsafe { &*wlp };
    let mut flags = 0;
    if w.magic_pkt || w.any {
        flags |= b43::WOWL_MAGIC;
    }
    if w.disconnect || w.any {
        flags |= b43::WOWL_DIS | b43::WOWL_BCN | b43::WOWL_RETR;
    }
    if w.eap_identity_req || w.any {
        flags |= b43::WOWL_EAPID;
    }
    if w.four_way_handshake || w.any {
        flags |= b43::WOWL_M1;
    }
    if w.gtk_rekey_failure || w.any {
        flags |= b43::WOWL_GTK_FAILURE;
    }
    if flags == 0 {
        pr_info!("WoWLAN: patterns are not matched in suspend to RAM\n");
        return 1;
    }
    let cfg = with_dev(wl, |dev| {
        let io = &dev.bus.io;
        if !dev.vif.assoc || !dev.wowl_fw.ok() || (io.keyed && io.ptk.is_null()) {
            return None;
        }
        // SAFETY: mac80211 keeps the PTK until it disables it, after
        // resume; tx_pn is the last packet number it gave.
        let tx_pn = if io.ptk.is_null() {
            0
        } else {
            unsafe { AtomicI64::from_ptr(addr_of_mut!((*io.ptk).tx_pn.counter)).load(Ordering::SeqCst) as u64 + 1 }
        };
        Some(b43::WowlConfig {
            flags,
            addr: dev.vif.addr,
            bssid: dev.vif.bssid,
            aid: dev.vif.aid,
            dtim_period: dev.vif.dtim_period,
            tx_pn,
        })
    });
    let Some(cfg) = cfg else {
        pr_info!("WoWLAN: no wake microcode, or no keys it can use: disconnecting for suspend to RAM\n");
        return 1;
    };
    if w.n_patterns > 0 {
        pr_warn!("WoWLAN: patterns are not matched in suspend to RAM\n");
    }
    // SAFETY: the works belong to wl; cancelled without the mutex held.
    // mac80211 has stopped and flushed the queues.
    unsafe {
        sys::cancel_delayed_work_sync(addr_of_mut!((*wlp).periodic_work));
        sys::cancel_work_sync(addr_of_mut!((*wlp).tx_work));
        while let Some(skb) = wl.txq.lock().pop() {
            sys::ieee80211_free_txskb(wl.hw, skb);
        }
    }
    let err = with_dev(wl, |dev| {
        let ptk = dev.bus.io.ptk;
        let Some(mut b) = platform::Wowlan::boxed(None, ptk) else { return ENOMEM.to_errno() };
        let err = b43::b43_wowl_enable(dev, &cfg);
        if err == 0 {
            b.deep = true;
            b.triggers.addr = cfg.addr;
            b.triggers.bssid = cfg.bssid;
            b.triggers.mfp = dev.bus.io.mfp;
            dev.bus.io.wowlan = Some(b);
        }
        err
    });
    if err != 0 {
        pr_warn!("WoWLAN: wake microcode not armed ({}): disconnecting for suspend to RAM\n", err);
        // Still running when it failed before stopping the device; else
        // its core is reset, and op_stop() has nothing left to do.
        if with_dev(wl, |dev| b43::b43_status(dev) >= b43::B43_STAT_STARTED) {
            // SAFETY: wl is live and the device runs.
            unsafe { queue_periodic_work(wlp, 1000) };
        }
        return 1;
    }
    0
}

/// The wake microcode stopped, once, and what it left kept for
/// `op_resume()`: in `pci_resume()` after suspend to RAM, or in
/// `op_resume()` when the suspend was cut short before the PCI device's.
/// The chip is reset after it (`b43::b43_wowl_disable()`), its
/// bus set up again (`chip_reset()`); `locked`: the caller holds the
/// device lock. The result if it was not stopped already.
fn wowl_deep_disarm(dev: &mut Dev, locked: bool) -> Option<b43::WowlResult> {
    let pending = dev.bus.io.wowlan.as_ref().is_some_and(|w| w.deep && w.deep_result.is_none());
    if !pending {
        return None;
    }
    let r = b43::b43_wowl_disable(dev, |dev| chip_reset(dev, locked));
    if let Some(w) = dev.bus.io.wowlan.as_mut() {
        w.deep_result = Some(r);
    }
    Some(r)
}

/// A group key handshake answered while the system sleeps: the new GTK
/// goes to its hardware slot and message 2 to the AP under the PTK, at the
/// PTK's next packet number (mac80211, suspended, sends nothing meanwhile
/// and goes on from it).
fn wowlan_rekeyed(dev: &mut Dev, g: &GroupRekey) {
    let Some(w) = dev.bus.io.wowlan.as_ref() else { return };
    let (ptk, addr, bssid) = (w.ptk, w.triggers.addr, w.triggers.bssid);
    if ptk.is_null() {
        return;
    }
    let mut slot = 0;
    let err = b43::b43_key_write(dev, g.gtk.idx as i32, b43::B43_SEC_ALGO_AES, &g.gtk.key, g.gtk.key.len(), &[], &mut slot);
    if err != 0 {
        // Unanswered, the AP repeats the handshake, then disconnects.
        pr_warn!("WoWLAN: group key {} not installed ({})\n", g.gtk.idx, err);
        return;
    }
    // SAFETY: mac80211 keeps the PTK until it disables it, after resume;
    // tx_pn is the atomic64_t mac80211 numbers the PTK's frames with.
    let (pn, keyidx, hw_key_idx, icv_len) = unsafe {
        let k = &mut *ptk;
        let pn = AtomicI64::from_ptr(addr_of_mut!(k.tx_pn.counter)).fetch_add(1, Ordering::SeqCst) + 1;
        (pn as u64, k.keyidx as u8, k.hw_key_idx, k.icv_len)
    };
    let mut frame = [0u8; 24 + 8 + 8 + wow::EAPOL_REPLY_LEN];
    let len = wow::eapol_frame(&addr, &bssid, keyidx, pn, &g.reply, &mut frame);
    let band = b43::b43_current_band(dev);
    let rates = b43::b43_band_rates(band);
    let Some(r6) = rates.iter().position(|r| r.bitrate == 60) else { return };
    // SIFS and the ACK at the highest basic rate up to 6 Mb/s, as
    // mac80211's ieee80211_duration().
    let ack = rates
        .iter()
        .enumerate()
        .filter(|&(i, r)| r.bitrate <= 60 && dev.vif.basic_rates & (1 << i) != 0)
        .map(|(_, r)| r)
        .max_by_key(|r| r.bitrate)
        .unwrap_or(&rates[r6]);
    let erp = b43::b43_is_ofdm_rate(ack.hw_value as i32);
    let dur = b43::ieee80211_frame_duration(band, 10, ack.bitrate as u32, erp, dev.vif.use_short_preamble);
    frame[2..4].copy_from_slice(&(dur as u16).to_le_bytes());
    let mut info = b43::TxInfo {
        flags: b43::IEEE80211_TX_CTL_ASSIGN_SEQ | b43::IEEE80211_TX_CTL_FIRST_FRAGMENT,
        band,
        hw_key: true,
        hw_key_idx,
        icv_len,
        vif: true,
        fc: u16::from_le_bytes([frame[0], frame[1]]),
        addr1: bssid,
        ..Default::default()
    };
    info.rates[0] = b43::Ieee80211TxRate { idx: r6 as i8, count: 4, flags: 0 };
    for r in &mut info.rates[1..] {
        r.idx = -1;
    }
    dev.bus.io.own_tx = info;
    // The voice queue, as mac80211 sends EAPOL.
    let err = b43::b43_tx_frame(dev, &mut frame[..len], &mut info, 0, platform::OWN_FRAME);
    if err != 0 {
        pr_warn!("WoWLAN: group key handshake reply not sent ({})\n", err);
    } else if let Some(w) = dev.bus.io.wowlan.as_mut() {
        w.replies += 1;
    }
}

/// A group key the driver installed while the system slept, to mac80211
/// with its receive counter. mac80211 calls set_key for it only when it
/// replaces a key the hardware has; otherwise the GTK's slot, its index,
/// is recorded here.
unsafe fn wowlan_key_to_mac80211(wl: &Wl, k: &GroupKey) {
    // SAFETY: in resume, before mac80211 leaves its WoWLAN state; frames
    // still stop at the driver. The vif is live.
    unsafe {
        let mut key = k.key;
        let conf = sys::ieee80211_gtk_rekey_add(wl.vif, k.idx, key.as_mut_ptr(), key.len() as u8, -1);
        platform::wipe(&mut key, [0; 16]);
        if conf.is_null() || sys::is_err(conf) {
            pr_warn!("WoWLAN: mac80211 refused group key {}\n", k.idx);
            return;
        }
        // The PN, most significant byte first.
        let mut seq: sys::ieee80211_key_seq = core::mem::zeroed();
        for (i, b) in k.rsc.iter().rev().enumerate() {
            seq.__bindgen_anon_1.ccmp.pn[i] = *b;
        }
        // A GTK has a counter per TID (TID 0's for non-QoS frames too), an
        // IGTK or BIGTK TID 0's alone.
        for tid in 0..if k.idx < 4 { 16 } else { 1 } {
            sys::ieee80211_set_key_rx_seq(conf, tid, &mut seq);
        }
        if k.idx < 4 {
            (*conf).hw_key_idx = k.idx;
        }
    }
}

/// The end of a WoWLAN suspend: the group keys the driver installed go to
/// mac80211 first, while frames still stop at the driver, the new replay
/// counter to the supplicant; then the wakeup is reported to cfg80211 (none
/// if something else woke the system), and a disconnection that woke it is
/// passed to mac80211. After suspend to RAM, see `op_resume_deep()`.
unsafe extern "C" fn op_resume(hw: *mut sys::ieee80211_hw) -> c_int {
    // SAFETY: mac80211 callback on our hw.
    unsafe {
        let wlp = hw_to_wlp(hw);
        let wl = &*wlp;
        let deep = with_dev(wl, |dev| {
            if !dev.bus.io.wowlan.as_ref().is_some_and(|w| w.deep) {
                return None;
            }
            wowl_deep_disarm(dev, false);
            let w = dev.bus.io.wowlan.take()?;
            Some((w.deep_result.unwrap_or_default(), w.ptk, w.triggers.mfp))
        });
        if let Some((r, ptk, mfp)) = deep {
            return op_resume_deep(wl, &r, ptk, mfp);
        }
        let rekeyed = with_dev(wl, |dev| {
            let io = &mut dev.bus.io;
            let w = io.wowlan.as_mut()?;
            w.closed = true;
            let rc = w.rekey.as_ref()?.replay_ctr;
            if w.keys.iter().all(Option::is_none) {
                return None;
            }
            if let Some(r) = io.rekey.as_mut() {
                r.replay_ctr = rc;
            }
            Some((w.keys, rc, w.triggers.bssid, w.replies, w.acked))
        });
        if let Some((mut keys, rc, bssid, replies, acked)) = rekeyed {
            if !wl.vif.is_null() {
                for k in keys.iter().flatten() {
                    wowlan_key_to_mac80211(wl, k);
                }
                sys::ieee80211_gtk_rekey_notify(wl.vif, bssid.as_ptr(), rc.as_ptr(), kernel::bindings::GFP_KERNEL);
            }
            platform::wipe(&mut keys, [None; 8]);
            pr_info!("WoWLAN: answered the group key handshake ({} replies, {} acknowledged)\n", replies, acked);
        }
        // The report alone comes out; the rest, keys, is wiped in place.
        let report = with_dev(wl, |dev| {
            let r = dev.bus.io.wowlan.as_ref().map(|w| w.report);
            dev.bus.io.wowlan = None;
            r
        });
        if let Some(w) = report {
            let mut wakeup: sys::cfg80211_wowlan_wakeup = core::mem::zeroed();
            wakeup.pattern_idx = -1;
            match w.wake {
                Some(Wake::MagicPacket) => {
                    wakeup.magic_pkt = true;
                    pr_info!("WoWLAN: woken by a magic packet\n");
                }
                Some(Wake::Disconnect) => {
                    wakeup.disconnect = true;
                    pr_info!("WoWLAN: woken by a disconnection\n");
                }
                Some(Wake::Packet) => pr_info!("WoWLAN: woken by a packet\n"),
                Some(Wake::Pattern(i)) => {
                    wakeup.pattern_idx = i as i32;
                    pr_info!("WoWLAN: woken by pattern {}\n", i);
                }
                Some(Wake::EapIdentityRequest) => {
                    wakeup.eap_identity_req = true;
                    pr_info!("WoWLAN: woken by an EAP identity request\n");
                }
                Some(Wake::FourWayHandshake) => {
                    wakeup.four_way_handshake = true;
                    pr_info!("WoWLAN: woken by a 4-way handshake\n");
                }
                Some(Wake::GtkRekeyFailure) => {
                    wakeup.gtk_rekey_failure = true;
                    pr_info!("WoWLAN: woken by a group key handshake it could not answer\n");
                }
                None => {}
            }
            if let Some((p, len)) = w.packet() {
                wakeup.packet_80211 = true;
                wakeup.packet = p.as_ptr().cast();
                wakeup.packet_present_len = p.len() as u32;
                wakeup.packet_len = len as u32;
            }
            if !wl.vif.is_null() {
                let report = if w.wake.is_some() { &raw mut wakeup } else { null_mut() };
                sys::ieee80211_report_wowlan_wakeup(wl.vif, report, kernel::bindings::GFP_KERNEL);
            }
            if let Some((frame, st)) = w.kept() {
                with_dev(wl, |dev| dev.bus.io.rx_deliver(frame, st));
            }
        }
        queue_periodic_work(wlp, 1000);
        0
    }
}

/// After suspend to RAM with the wake microcode: its wake reason to
/// cfg80211, a lost association to mac80211, and the pairwise key's packet
/// number past any the microcode used. With management frame protection a
/// deauthentication or disassociation alone does not end the association:
/// the microcode does not check that it was protected, so anyone could
/// have sent it; if the AP did drop the station, it rejects its next
/// frames and the supplicant's SA query finds out. The device is down
/// (`b43::b43_wowl_disable()`): 1 has mac80211 start and set it up again,
/// the association included.
unsafe fn op_resume_deep(wl: &Wl, r: &b43::WowlResult, ptk: *mut sys::ieee80211_key_conf, mfp: bool) -> c_int {
    if !r.alive {
        pr_warn!("WoWLAN: the card lost its power or was reset in suspend to RAM\n");
    }
    let woke = r.alive && !b43::wowl_reason_none(r.reason);
    // SAFETY: a zeroed cfg80211_wowlan_wakeup is a valid "nothing".
    let mut wakeup: sys::cfg80211_wowlan_wakeup = unsafe { core::mem::zeroed() };
    wakeup.pattern_idx = -1;
    let mut lost = 0;
    if woke {
        pr_info!("WoWLAN: woken from suspend to RAM by {}\n", format_args!("{}", b43::WowlReason(r.reason)));
        let why = r.reason;
        wakeup.magic_pkt = why & b43::WOWL_MAGIC != 0;
        wakeup.disconnect = why & (b43::WOWL_DIS | b43::WOWL_BCN | b43::WOWL_RETR) != 0;
        wakeup.eap_identity_req = why & b43::WOWL_EAPID != 0;
        wakeup.four_way_handshake = why & b43::WOWL_M1 != 0;
        wakeup.gtk_rekey_failure = why & b43::WOWL_GTK_FAILURE != 0;
        lost = why & b43::WOWL_LINK_LOST & if mfp { !b43::WOWL_DIS } else { !0 };
    }
    // SAFETY: in resume; the vif and the PTK are mac80211's and live.
    unsafe {
        if !wl.vif.is_null() {
            let report = if woke { &raw mut wakeup } else { null_mut() };
            sys::ieee80211_report_wowlan_wakeup(wl.vif, report, kernel::bindings::GFP_KERNEL);
            if lost != 0 {
                sys::ieee80211_resume_disconnect(wl.vif);
            }
        }
        if r.alive && !ptk.is_null() && r.tx_pn > 0 {
            AtomicI64::from_ptr(addr_of_mut!((*ptk).tx_pn.counter)).fetch_max(r.tx_pn as i64 - 1, Ordering::SeqCst);
        }
    }
    1
}

unsafe extern "C" fn op_set_wakeup(hw: *mut sys::ieee80211_hw, enabled: bool) {
    // SAFETY: mac80211 callback on our hw; the device is bound.
    unsafe { sys::device_set_wakeup_enable(addr_of_mut!((*hw_to_wl(hw).pdev).dev), enabled) };
}

/// The interrupt thread: `b43_interrupt_handler()` and
/// `b43_interrupt_thread_handler()` under the mutex.
unsafe extern "C" fn irq_thread(_irq: c_int, data: *mut c_void) -> sys::irqreturn_t {
    // SAFETY: data is the Wl registered with the IRQ.
    let wl = unsafe { &*(data as *const Wl) };
    let r = with_dev(wl, |dev| {
        let r = b43::b43_interrupt(dev);
        if let Some(mut g) = dev.bus.io.wowlan.as_mut().and_then(|w| w.pending.take()) {
            wowlan_rekeyed(dev, &g);
            platform::wipe(&mut g, GroupRekey::ZERO);
        }
        r
    });
    if r == b43::IRQ_NONE {
        sys::IRQ_NONE_RET as _
    } else {
        sys::IRQ_HANDLED_RET as _
    }
}

static mut OPS: MaybeUninit<sys::ieee80211_ops> = MaybeUninit::zeroed();

/// `b43_hw_ops`
unsafe fn ops() -> *const sys::ieee80211_ops {
    // SAFETY: filled once in probe, before mac80211 sees it.
    unsafe {
        let o = &mut *(&raw mut OPS).cast::<sys::ieee80211_ops>();
        o.add_chanctx = Some(sys::ieee80211_emulate_add_chanctx);
        o.remove_chanctx = Some(sys::ieee80211_emulate_remove_chanctx);
        o.change_chanctx = Some(sys::ieee80211_emulate_change_chanctx);
        o.switch_vif_chanctx = Some(sys::ieee80211_emulate_switch_vif_chanctx);
        o.tx = Some(op_tx);
        o.wake_tx_queue = Some(sys::ieee80211_handle_wake_tx_queue);
        o.conf_tx = Some(op_conf_tx);
        o.add_interface = Some(op_add_interface);
        o.remove_interface = Some(op_remove_interface);
        o.config = Some(op_config);
        o.bss_info_changed = Some(op_bss_info_changed);
        o.configure_filter = Some(op_configure_filter);
        o.start = Some(op_start);
        o.stop = Some(op_stop);
        o.sw_scan_start = Some(op_sw_scan_start);
        o.sw_scan_complete = Some(op_sw_scan_complete);
        o.set_rts_threshold = Some(op_set_rts_threshold);
        o.set_key = Some(op_set_key);
        o.sta_state = Some(op_sta_state);
        o.ampdu_action = Some(op_ampdu_action);
        o.flush = Some(op_flush);
        o.suspend = Some(op_suspend);
        o.resume = Some(op_resume);
        o.set_wakeup = Some(op_set_wakeup);
        o.set_rekey_data = Some(op_set_rekey_data);
        o
    }
}

static mut WOWLAN: MaybeUninit<sys::wiphy_wowlan_support> = MaybeUninit::zeroed();

// ---------------------------------------------------------------------------
// PCI driver
// ---------------------------------------------------------------------------

const FW_NAMES: [&kernel::str::CStr; 3] = [c"b43/ucode42.fw", c"b43/ac1initvals42.fw", c"b43/ac1bsinitvals42.fw"];
/// Optional: wake on WLAN in suspend to RAM (`tools/wake-firmware.py`).
const WAKE_FW_NAMES: [&kernel::str::CStr; 4] =
    [c"b43/ucode42_wowl.fw", c"b43/ucode42_aeswake.fw", c"b43/wakeac1initvals42.fw", c"b43/wakeac1bsinitvals42.fw"];

unsafe fn fw_slice(fw: *const sys::firmware) -> &'static [u8] {
    // SAFETY: the firmware is released only after the device stops.
    unsafe { core::slice::from_raw_parts((*fw).data, (*fw).size) }
}

/// `b43_bcma_probe()` and the host's `bcmn_host_pci_probe()`. Every
/// resource is recorded in the Wl (`*out`) as it is taken, so that
/// teardown() releases exactly those on any failure.
unsafe fn probe(pdev: *mut sys::pci_dev, out: &mut *mut Wl) -> Result {
    // SAFETY: probe runs with the device bound to us.
    unsafe {
        let pdevp = addr_of_mut!((*pdev).dev);
        to_result(sys::pci_enable_device(pdev))?;
        let w = Wl {
            hw: null_mut(),
            pdev,
            mmio: null_mut(),
            irq: 0,
            nvec: 0,
            regions: false,
            irq_requested: false,
            registered: false,
            dev: null_mut(),
            lock: KBox::pin_init(new_mutex!(()), GFP_KERNEL)?,
            txq: KBox::pin_init(new_spinlock_irq!(TxRing { skb: [null_mut(); TX_RING], head: 0, len: 0 }), GFP_KERNEL)?,
            tx_work: core::mem::zeroed(),
            periodic_work: core::mem::zeroed(),
            restart_work: core::mem::zeroed(),
            fw: [null_mut(); 3],
            wake_fw: [null_mut(); 4],
            channels: core::mem::zeroed(),
            channels_5ghz: core::mem::zeroed(),
            rates: core::mem::zeroed(),
            band: core::mem::zeroed(),
            band_5ghz: core::mem::zeroed(),
            vif: null_mut(),
        };
        let wl = KBox::into_raw(KBox::new(w, GFP_KERNEL)?);
        *out = wl;
        sys::init_work_with_key(addr_of_mut!((*wl).tx_work), Some(tx_work), false, c"bcm4360_tx".as_ptr(), null_mut());
        sys::init_work_with_key(addr_of_mut!((*wl).restart_work), Some(restart_work), false, c"bcm4360_restart".as_ptr(), null_mut());
        // INIT_DELAYED_WORK()
        let pw = addr_of_mut!((*wl).periodic_work);
        sys::init_work_with_key(addr_of_mut!((*pw).work), Some(periodic_work), false, c"bcm4360_pwork".as_ptr(), null_mut());
        sys::timer_init_key(addr_of_mut!((*pw).timer), Some(sys::delayed_work_timer_fn), TIMER_IRQSAFE, null_mut(), null_mut());

        sys::pci_set_master(pdev);
        let nvec = sys::pci_alloc_irq_vectors(pdev, 1, 1, sys::PCI_IRQ_INTX | sys::PCI_IRQ_MSI);
        (*wl).nvec = nvec.max(0);
        (*wl).irq = if nvec > 0 { sys::pci_irq_vector(pdev, 0) } else { (*pdev).irq as c_int };
        // Disable the RETRY_TIMEOUT register (0x41).
        let mut val = 0u32;
        sys::pci_read_config_dword(pdev, 0x40, &mut val);
        if val & 0x0000ff00 != 0 {
            sys::pci_write_config_dword(pdev, 0x40, val & 0xffff00ff);
        }
        if sys::pci_request_regions(pdev, c"bcm4360".as_ptr()) != 0 {
            return Err(EBUSY);
        }
        (*wl).regions = true;
        let mmio = sys::pci_iomap(pdev, 0, 0);
        if mmio.is_null() {
            return Err(ENOMEM);
        }
        (*wl).mmio = mmio;

        // The bus (bcma) and the device.
        let mut io = Io::new(mmio.cast(), pdev);
        io.wl = wl;
        let devp = sys::vzalloc_noprof(size_of::<Dev>()) as *mut Dev;
        if devp.is_null() {
            return Err(ENOMEM);
        }
        // Built in place: the device is too large for the stack.
        Dev::init_zeroed(devp, Bus::new(io, (*pdev).subsystem_vendor, (*pdev).subsystem_device));
        (*wl).dev = devp;
        let dev = &mut *devp;
        if let Err(e) = dev.bus.host_pci_probe() {
            pr_err!("bus probe failed: {}\n", e);
            return Err(Error::from_errno(e));
        }
        if let Some(v) = dev.bus.pcie2_survive_perst_leftover() {
            pr_warn!("WoWLAN: PCIe clock control 0x{:08x} left from a suspend to RAM that did not end: cleared\n", v);
        }
        let Some(core) = dev.bus.find_core(BCMN_CORE_80211) else {
            pr_err!("no 802.11 core\n");
            return Err(ENODEV);
        };
        dev.set_core(core);
        let err = b43::b43_probe(dev);
        if err != 0 {
            pr_err!("core attach failed: {}\n", err);
            if dev.bus.wedged {
                pr_err!("The chip is wedged: reset the PCI device (its sysfs `reset`) or the system\n");
            }
            return Err(Error::from_errno(err));
        }

        // Firmware (b43_request_firmware()).
        for (i, name) in FW_NAMES.iter().enumerate() {
            let mut fw: *const sys::firmware = null_mut();
            let e = sys::request_firmware(&mut fw, name.as_char_ptr().cast(), pdevp);
            if e != 0 {
                pr_err!("firmware {:?} missing: {}\n", name, e);
                return Err(Error::from_errno(e));
            }
            (*wl).fw[i] = fw;
        }
        dev.fw.ucode = fw_slice((*wl).fw[0]);
        dev.fw.initvals = fw_slice((*wl).fw[1]);
        dev.fw.initvals_band = fw_slice((*wl).fw[2]);
        for (i, name) in WAKE_FW_NAMES.iter().enumerate() {
            let mut fw: *const sys::firmware = null_mut();
            if sys::request_firmware_direct(&mut fw, name.as_char_ptr().cast(), pdevp) == 0 {
                (*wl).wake_fw[i] = fw;
            }
        }
        let slice = |fw: *const sys::firmware| if fw.is_null() { &[][..] } else { fw_slice(fw) };
        dev.wowl_fw = b43::WakeFirmware {
            ucode: slice((*wl).wake_fw[0]),
            ucode_aes: slice((*wl).wake_fw[1]),
            initvals: slice((*wl).wake_fw[2]),
            initvals_band: slice((*wl).wake_fw[3]),
        };
        if dev.wowl_fw.ok() {
            pr_info!("WoWLAN: wake microcode found: wake on WLAN in suspend to RAM\n");
        } else if (*wl).wake_fw.iter().any(|f| !f.is_null()) {
            pr_warn!("WoWLAN: wake microcode incomplete or damaged: wake on WLAN in suspend to idle only\n");
            dev.wowl_fw = b43::WakeFirmware::default();
        }

        // mac80211 (b43_wireless_init()).
        let hw = sys::ieee80211_alloc_hw_nm(size_of::<*mut Wl>(), ops(), null_mut());
        if hw.is_null() {
            return Err(ENOMEM);
        }
        (*wl).hw = hw;
        *((*hw).priv_ as *mut *mut Wl) = wl;
        sys::ieee80211_hw_set(hw, sys::IEEE80211_HW_RX_INCLUDES_FCS_BIT);
        sys::ieee80211_hw_set(hw, sys::IEEE80211_HW_SIGNAL_DBM_BIT);
        sys::ieee80211_hw_set(hw, sys::IEEE80211_HW_MFP_CAPABLE_BIT);
        // A rate and its fallbacks, a TX header block each.
        (*hw).max_rates = b43::B43_TXH_AC_RATES as u8;
        // Block ack sessions: the microcode aggregates (b43_ampdu_action()).
        sys::ieee80211_hw_set(hw, sys::IEEE80211_HW_AMPDU_AGGREGATION_BIT);
        (*hw).max_tx_aggregation_subframes = b43::IEEE80211_MAX_AMPDU_BUF_HT;
        (*hw).max_rx_aggregation_subframes = b43::IEEE80211_MAX_AMPDU_BUF_HT;
        (*hw).queues = b43::B43_QOS_QUEUE_NUM as u16;
        dev.queues = (*hw).queues;
        let wiphy = (*hw).wiphy;
        (*wiphy).interface_modes = 1 << sys::NL80211_IFTYPE_STATION;
        (*wiphy).dev.parent = pdevp;
        let ws = (&raw mut WOWLAN).cast::<sys::wiphy_wowlan_support>();
        (*ws).flags = sys::WIPHY_WOWLAN_ANY
            | sys::WIPHY_WOWLAN_MAGIC_PKT
            | sys::WIPHY_WOWLAN_DISCONNECT
            | sys::WIPHY_WOWLAN_SUPPORTS_GTK_REKEY
            | sys::WIPHY_WOWLAN_GTK_REKEY_FAILURE
            | sys::WIPHY_WOWLAN_EAP_IDENTITY_REQ
            | sys::WIPHY_WOWLAN_4WAY_HANDSHAKE;
        (*ws).n_patterns = wow::N_PATTERNS as c_int;
        (*ws).pattern_min_len = 1;
        (*ws).pattern_max_len = wow::PATTERN_MAX as c_int;
        (*ws).max_pkt_offset = wow::MAX_PKT_OFFSET as c_int;
        (*wiphy).wowlan = ws;
        // In suspend to idle the interrupt wakes the system, in suspend to
        // RAM PCI PME, from the wake microcode (op_suspend()).
        sys::device_set_wakeup_capable(pdevp, true);
        let sprom = dev.bus.sprom;
        let mac = if sprom.et1mac.iter().any(|&b| b != 0) && sprom.et1mac[0] & 1 == 0 { sprom.et1mac } else { sprom.il0mac };
        (*wiphy).perm_addr = mac;
        // The bands (b43_setup_bands()): b43_band_2GHz, channels 1-14 and
        // the CCK and OFDM rates, and b43_band_5GHz_acphy, its OFDM rates
        // the same table's from the fifth on; each with the capabilities
        // the device gives it.
        for (i, r) in b43::B43_RATETABLE.iter().enumerate() {
            (*wl).rates[i] = sys::ieee80211_rate { flags: r.flags, bitrate: r.bitrate, hw_value: r.hw_value, hw_value_short: 0 };
        }
        let cap = dev.band_cap;
        if cap[b43::NL80211_BAND_2GHZ as usize].present {
            for (i, ch) in (*wl).channels.iter_mut().enumerate() {
                let n = i as u32 + 1;
                ch.band = sys::NL80211_BAND_2GHZ;
                ch.center_freq = if n == 14 { 2484 } else { 2407 + 5 * n };
                ch.hw_value = n as u16;
                ch.max_power = 30;
            }
            let band = &mut (*wl).band;
            band.channels = (*wl).channels.as_mut_ptr();
            band.n_channels = (*wl).channels.len() as c_int;
            band.bitrates = (*wl).rates.as_mut_ptr();
            band.n_bitrates = (*wl).rates.len() as c_int;
            band.band = sys::NL80211_BAND_2GHZ;
            band_caps(band, &cap[b43::NL80211_BAND_2GHZ as usize]);
            (*wiphy).bands[sys::NL80211_BAND_2GHZ as usize] = band;
        }
        if cap[b43::NL80211_BAND_5GHZ as usize].present {
            for (ch, &n) in (*wl).channels_5ghz.iter_mut().zip(CHANNELS_5GHZ.iter()) {
                ch.band = sys::NL80211_BAND_5GHZ;
                ch.center_freq = 5000 + 5 * n as u32;
                ch.hw_value = n;
                ch.max_power = 30;
            }
            let band = &mut (*wl).band_5ghz;
            band.channels = (*wl).channels_5ghz.as_mut_ptr();
            band.n_channels = CHANNELS_5GHZ.len() as c_int;
            band.bitrates = (*wl).rates.as_mut_ptr().add(4);
            band.n_bitrates = (*wl).rates.len() as c_int - 4;
            band.band = sys::NL80211_BAND_5GHZ;
            band_caps(band, &cap[b43::NL80211_BAND_5GHZ as usize]);
            (*wiphy).bands[sys::NL80211_BAND_5GHZ as usize] = band;
        }

        // The interrupt thread, which runs on in suspend to idle for WoWLAN.
        let flags = sys::IRQF_ONESHOT | sys::IRQF_NO_SUSPEND;
        let e = sys::request_threaded_irq((*wl).irq as u32, None, Some(irq_thread), flags, c"bcm4360".as_ptr(), wl.cast());
        if e != 0 {
            pr_err!("IRQ {} unavailable: {}\n", (*wl).irq, e);
            return Err(Error::from_errno(e));
        }
        (*wl).irq_requested = true;

        let e = sys::ieee80211_register_hw(hw);
        if e != 0 {
            pr_err!("ieee80211_register_hw: {}\n", e);
            return Err(Error::from_errno(e));
        }
        (*wl).registered = true;
        pr_info!(
            "Broadcom {:04X} WLAN found (core revision {}), {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, IRQ {}\n",
            dev.chip_id,
            dev.core_rev,
            mac[0],
            mac[1],
            mac[2],
            mac[3],
            mac[4],
            mac[5],
            (*wl).irq
        );
        Ok(())
    }
}

/// Releases what probe() took, in reverse.
unsafe fn teardown(wl: *mut Wl) {
    // SAFETY: wl came from probe(); nothing else uses it any more.
    unsafe {
        let w = &mut *wl;
        if w.registered {
            sys::ieee80211_unregister_hw(w.hw);
        }
        if w.irq_requested {
            sys::free_irq(w.irq as u32, wl.cast());
        }
        sys::cancel_delayed_work_sync(addr_of_mut!(w.periodic_work));
        sys::cancel_work_sync(addr_of_mut!(w.tx_work));
        sys::cancel_work_sync(addr_of_mut!(w.restart_work));
        while let Some(skb) = w.txq.lock().pop() {
            sys::ieee80211_free_txskb(w.hw, skb);
        }
        if !w.dev.is_null() {
            let dev = &mut *w.dev;
            if b43::b43_status(dev) >= b43::B43_STAT_INITIALIZED {
                let _g = w.lock.lock();
                b43::b43_op_stop(dev);
            }
            // Left clean for the next probe; teardown() runs in probe or
            // remove, which hold the device lock.
            if dev.bus.wedged && chip_reset(dev, true) {
                pr_info!("The wedged chip was reset\n");
            }
            sys::vfree(w.dev.cast());
        }
        for fw in Iterator::chain(w.fw.into_iter(), w.wake_fw) {
            if !fw.is_null() {
                sys::release_firmware(fw);
            }
        }
        if !w.hw.is_null() {
            sys::ieee80211_free_hw(w.hw);
        }
        let pdev = w.pdev;
        sys::device_set_wakeup_enable(addr_of_mut!((*pdev).dev), false);
        if !w.mmio.is_null() {
            sys::pci_iounmap(pdev, w.mmio);
        }
        if w.regions {
            sys::pci_release_regions(pdev);
        }
        if w.nvec > 0 {
            sys::pci_free_irq_vectors(pdev);
        }
        sys::pci_clear_master(pdev);
        sys::pci_disable_device(pdev);
        drop(KBox::from_raw(wl));
    }
}

static mut DRVDATA: *mut Wl = null_mut();

unsafe extern "C" fn pci_probe(pdev: *mut sys::pci_dev, _id: *const sys::pci_device_id) -> c_int {
    // SAFETY: called by the PCI core for our device.
    unsafe {
        if !DRVDATA.is_null() {
            return ENODEV.to_errno();
        }
        let mut wl: *mut Wl = null_mut();
        match probe(pdev, &mut wl) {
            Ok(()) => {
                DRVDATA = wl;
                0
            }
            Err(e) => {
                if wl.is_null() {
                    sys::pci_disable_device(pdev);
                } else {
                    teardown(wl);
                }
                e.to_errno()
            }
        }
    }
}

unsafe extern "C" fn pci_remove(_pdev: *mut sys::pci_dev) {
    // SAFETY: the PCI core calls this once, after a successful probe.
    unsafe {
        let wl = DRVDATA;
        DRVDATA = null_mut();
        if !wl.is_null() {
            teardown(wl);
        }
    }
}

/// The device stays in D0 through system sleep: with WoWLAN armed its
/// radio runs on (op_suspend()), otherwise mac80211 has stopped it. With the
/// state saved here, the PCI core does not put it in D3hot. With the wake
/// microcode armed, for suspend to RAM, it does: in D3hot, PME enabled
/// (pci_prepare_to_sleep()), the card wakes the system.
unsafe extern "C" fn pci_suspend(dev: *mut sys::device) -> c_int {
    // SAFETY: DRVDATA is the bound device's from probe to remove.
    let wl = unsafe { DRVDATA };
    // SAFETY: as above.
    if !wl.is_null() && with_dev(unsafe { &*wl }, |d| d.bus.io.wowlan.as_ref().is_some_and(|w| w.deep)) {
        return 0;
    }
    // SAFETY: dev is the device of a pci_dev bound to us.
    unsafe { sys::pci_save_state(dev.byte_sub(core::mem::offset_of!(sys::pci_dev, dev)).cast()) }
}

/// `bcmn_host_pci_resume()`, after any sleep but suspend to idle with
/// WoWLAN armed, where the card ran on: suspend to RAM and hibernation cut
/// its power (in a VM, QEMU resets it), so the bus is set up again before
/// mac80211 starts the device (`Bus::bus_resume()`). With the wake
/// microcode the card kept its power: the microcode is stopped first, its
/// wake reason kept for op_resume() (`wowl_deep_disarm()`).
unsafe extern "C" fn pci_resume(_dev: *mut sys::device) -> c_int {
    // SAFETY: DRVDATA is the bound device's from probe to remove, which the
    // PCI core does not run during a system sleep.
    let wl = unsafe { DRVDATA };
    if !wl.is_null() {
        // SAFETY: as above.
        with_dev(unsafe { &*wl }, |dev| {
            let deep = match dev.bus.io.wowlan.as_ref() {
                None => false,
                Some(w) if w.deep => true,
                Some(_) => return,
            };
            dev.bus.io.unmap();
            // The PM core holds the device lock. Reset, the chip has its
            // bus set up already.
            if deep && wowl_deep_disarm(dev, true).is_some_and(|r| r.chip_reset) {
                return;
            }
            dev.bus.bus_resume();
        });
    }
    0
}

static mut ID_TABLE: [sys::pci_device_id; 2] = unsafe { core::mem::zeroed() };
static mut PM_OPS: MaybeUninit<sys::dev_pm_ops> = MaybeUninit::zeroed();
static mut DRIVER: MaybeUninit<sys::pci_driver> = MaybeUninit::zeroed();

/// Registers the PCI driver (`module_pci_driver`).
pub unsafe fn register(module: *mut c_void) -> Result {
    // SAFETY: module init, single-threaded.
    unsafe {
        let ids = &mut *(&raw mut ID_TABLE);
        ids[0].vendor = 0x14e4;
        ids[0].device = 0x43a0;
        ids[0].subvendor = !0;
        ids[0].subdevice = !0;
        let d = &mut *(&raw mut DRIVER).cast::<sys::pci_driver>();
        d.name = c"bcm4360".as_ptr();
        d.id_table = ids.as_ptr();
        d.probe = Some(pci_probe);
        d.remove = Some(pci_remove);
        let pm = (&raw mut PM_OPS).cast::<sys::dev_pm_ops>();
        (*pm).suspend = Some(pci_suspend);
        (*pm).resume = Some(pci_resume);
        // Hibernation: after the snapshot is taken, and after it is restored.
        (*pm).thaw = Some(pci_resume);
        (*pm).restore = Some(pci_resume);
        d.driver.pm = pm;
        to_result(sys::__pci_register_driver(d, module.cast(), c"bcm4360".as_ptr()))
    }
}

pub unsafe fn unregister() {
    // SAFETY: registered in register().
    unsafe { sys::pci_unregister_driver((&raw mut DRIVER).cast()) };
}

fn to_result(e: c_int) -> Result {
    if e < 0 {
        Err(Error::from_errno(e))
    } else {
        Ok(())
    }
}
