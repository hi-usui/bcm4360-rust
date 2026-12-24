// SPDX-License-Identifier: GPL-2.0
//! The kernel implementation of the hardware layer's platform: register
//! access through the BCM4360's BAR0 windows (bcma-next `host_pci.c`),
//! delays, coherent DMA memory and the frame hand-off to mac80211.

use crate::glue::Wl;
use crate::hw::b43::{
    DmaMem, Ieee80211TxRate, RxStatus, TxInfo, WowlResult, IEEE80211_TX_STAT_ACK, RX_FLAG_DECRYPTED,
    RX_FLAG_FAILED_FCS_CRC, RX_FLAG_FAILED_PLCP_CRC,
};
use crate::hw::bcma::regs::{
    BCMN_CORE_CHIPCOMMON, BCMN_CORE_PCIE, BCMN_CORE_SIZE, BCMN_PCIE2_BAR0_WIN2, BCMN_PCI_BAR0_WIN, BCMN_PCI_BAR0_WIN2,
};
use crate::hw::bcma::Core;
use crate::hw::wowlan::{on_frame, wake_packet, Action, GroupKey, GroupRekey, Rekey, Triggers, Wake};
use crate::sys;
use core::ffi::c_void;
use core::fmt;
use core::ptr::{self, addr_of_mut};
use kernel::alloc::{flags::GFP_KERNEL, KBox};

/// Log levels of `hw_err!` and friends.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Err,
    Warn,
    Info,
    Debug,
}

/// Debug messages are only printed with the `debug` module parameter.
pub static mut DEBUG: bool = false;

/// The `debug` module parameter.
pub fn debug() -> bool {
    // SAFETY: a plain flag set once at module load.
    unsafe { DEBUG }
}

pub fn log(level: Level, args: fmt::Arguments<'_>) {
    match level {
        Level::Err => kernel::pr_err!("{}", args),
        Level::Warn => kernel::pr_warn!("{}", args),
        Level::Info => kernel::pr_info!("{}", args),
        // SAFETY: a plain flag set once at module load.
        Level::Debug => {
            if unsafe { DEBUG } {
                kernel::pr_info!("{}", args)
            }
        }
    }
}

/// The token of the frames the driver sends itself (`b43_dma_tx()`): its
/// replies in the group key handshake while the system sleeps.
pub const OWN_FRAME: usize = usize::MAX - 1;

/// The most of the frame that woke the system a wakeup reports.
const WAKE_PACKET_MAX: usize = 128;

/// What woke the system, for after resume: the start of the data frame
/// that did, for cfg80211, or the disassociation or deauthentication, for
/// mac80211.
#[derive(Clone, Copy)]
pub struct WakeReport {
    pub wake: Option<Wake>,
    kept: [u8; 64],
    kept_len: usize,
    kept_status: RxStatus,
    packet: [u8; WAKE_PACKET_MAX],
    /// The bytes of the packet kept, and its length.
    packet_len: (usize, usize),
}

impl WakeReport {
    const NONE: WakeReport = WakeReport {
        wake: None,
        kept: [0; 64],
        kept_len: 0,
        kept_status: RxStatus {
            mactime: 0,
            flag: 0,
            freq: 0,
            enc_flags: 0,
            encoding: 0,
            bw: 0,
            rate_idx: 0,
            nss: 0,
            antenna: 0,
            band: 0,
            signal: 0,
        },
        packet: [0; WAKE_PACKET_MAX],
        packet_len: (0, 0),
    };

    /// The frame kept for mac80211, if any.
    pub fn kept(&self) -> Option<(&[u8], &RxStatus)> {
        (self.kept_len != 0).then(|| (&self.kept[..self.kept_len], &self.kept_status))
    }
    /// The start of the data frame that woke the system, and its length.
    pub fn packet(&self) -> Option<(&[u8], usize)> {
        (self.packet_len.0 != 0).then(|| (&self.packet[..self.packet_len.0], self.packet_len.1))
    }
}

/// Wake on WLAN while the system sleeps (`glue::op_suspend()`): the
/// triggers, the group key handshakes answered, and what woke the system.
pub struct Wowlan {
    pub triggers: Triggers,
    /// The keys of the group key handshake, when the driver answers it.
    pub rekey: Option<Rekey>,
    /// The pairwise key the replies go under: mac80211's, which keeps it
    /// until after resume.
    pub ptk: *mut sys::ieee80211_key_conf,
    pub report: WakeReport,
    /// Resume has begun: frames are no longer looked at.
    pub closed: bool,
    /// A handshake answered, for the interrupt thread to finish.
    pub pending: Option<GroupRekey>,
    /// The latest group key of each index the handshakes gave.
    pub keys: [Option<GroupKey>; 8],
    /// Replies sent, and acknowledged by the AP.
    pub replies: u32,
    pub acked: u32,
    /// Suspend to RAM: the wake microcode watches the air
    /// (`b43::b43_wowl_enable()`), not the driver.
    pub deep: bool,
    /// What the wake microcode left, once it is stopped.
    pub deep_result: Option<WowlResult>,
}

impl Wowlan {
    /// A new state, with no trigger armed yet. It is built on the heap,
    /// field by field: it is too large for the stack of the suspend path.
    pub fn boxed(rekey: Option<Rekey>, ptk: *mut sys::ieee80211_key_conf) -> Option<KBox<Wowlan>> {
        let mut b = KBox::<Wowlan>::new_uninit(GFP_KERNEL).ok()?;
        let p = b.as_mut_ptr();
        // SAFETY: every field is written before the memory is taken as a
        // Wowlan.
        unsafe {
            addr_of_mut!((*p).triggers).write(Triggers::NONE);
            addr_of_mut!((*p).rekey).write(if ptk.is_null() { None } else { rekey });
            addr_of_mut!((*p).ptk).write(ptk);
            addr_of_mut!((*p).report).write(WakeReport::NONE);
            addr_of_mut!((*p).closed).write(false);
            addr_of_mut!((*p).pending).write(None);
            addr_of_mut!((*p).keys).write([None; 8]);
            addr_of_mut!((*p).replies).write(0);
            addr_of_mut!((*p).acked).write(0);
            addr_of_mut!((*p).deep).write(false);
            addr_of_mut!((*p).deep_result).write(None);
            Some(b.assume_init())
        }
    }

    fn on_frame(&mut self, frame: &[u8], st: &RxStatus) -> bool {
        if self.report.wake.is_some() || self.closed || st.flag & (RX_FLAG_FAILED_FCS_CRC | RX_FLAG_FAILED_PLCP_CRC) != 0 {
            return false;
        }
        match on_frame(&self.triggers, self.rekey.as_mut(), frame, st.flag & RX_FLAG_DECRYPTED != 0) {
            Action::None => false,
            Action::Rekeyed(g) => {
                // mac80211 takes a new IGTK only in place of one (MFP), and
                // no BIGTK: the station does not ask for beacon protection.
                let igtk = g.igtk.filter(|_| self.triggers.mfp);
                for k in [Some(g.gtk), igtk].into_iter().flatten() {
                    self.keys[k.idx as usize] = Some(k);
                }
                self.pending = Some(g);
                false
            }
            Action::Wake(why) => {
                let r = &mut self.report;
                r.wake = Some(why);
                match why {
                    Wake::Disconnect if frame.len() <= r.kept.len() => {
                        r.kept[..frame.len()].copy_from_slice(frame);
                        r.kept_len = frame.len();
                        r.kept_status = *st;
                    }
                    Wake::MagicPacket | Wake::Pattern(_) | Wake::Packet => {
                        r.packet_len = wake_packet(frame, &mut r.packet);
                    }
                    _ => {}
                }
                true
            }
        }
    }
}

impl Drop for Wowlan {
    fn drop(&mut self) {
        wipe(&mut self.rekey, None);
        wipe(&mut self.keys, [None; 8]);
        wipe(&mut self.pending, None);
    }
}

/// Overwrites `v`, key material, with zero bytes, then puts `new` there.
pub fn wipe<T: Copy>(v: &mut T, new: T) {
    let p = (v as *mut T).cast::<u8>();
    // SAFETY: the bytes of a place we own; they are not read as a T before
    // `new` is written, and a Copy T needs no drop.
    unsafe {
        for i in 0..core::mem::size_of::<T>() {
            ptr::write_volatile(p.add(i), 0);
        }
        ptr::write(v, new);
    }
}

/// Register and memory access of one BCM4360 behind PCIe.
pub struct Io {
    pub mmio: *mut u8,
    pub pdev: *mut sys::pci_dev,
    /// `bus->mapped_core`, by core address (0: none).
    mapped: u32,
    pcie2: bool,
    /// The glue's state, for the frame hand-off (set after probe).
    pub wl: *mut Wl,
    /// Set while the system sleeps with WoWLAN armed.
    pub wowlan: Option<KBox<Wowlan>>,
    /// mac80211 set a key for the current association (any cipher).
    pub keyed: bool,
    /// The association's pairwise key, if the hardware has it (CCMP).
    pub ptk: *mut sys::ieee80211_key_conf,
    /// The hardware has the association's group key (CCMP).
    pub group_ccmp: bool,
    /// Management frames are protected: mac80211 has an IGTK.
    pub mfp: bool,
    /// The supplicant's KEK, KCK and replay counter (`set_rekey_data`).
    pub rekey: Option<Rekey>,
    /// The TX info of the driver's own frame (`OWN_FRAME`).
    pub own_tx: TxInfo,
}

impl Io {
    pub fn new(mmio: *mut u8, pdev: *mut sys::pci_dev) -> Self {
        Io {
            mmio,
            pdev,
            mapped: 0,
            pcie2: false,
            wl: ptr::null_mut(),
            wowlan: None,
            keyed: false,
            ptk: ptr::null_mut(),
            group_ccmp: false,
            mfp: false,
            rekey: None,
            own_tx: TxInfo::default(),
        }
    }

    /// `bus->mapped_core = NULL` (`bcmn_host_pci_suspend()`): the BAR0
    /// windows are written again on the next access, as after a power cut
    /// they are the hardware's defaults.
    pub fn unmap(&mut self) {
        self.mapped = 0;
    }

    /// Not in bcma-next: the chip reset by the PCI core (the card has no
    /// function level reset: a reset of its link, in a VM QEMU's of the
    /// card), its configuration space saved and restored around it.
    /// `locked`: the caller holds the device lock (a PM or probe callback);
    /// otherwise the reset is not done if another holds it. 0 or the error.
    pub fn pci_reset(&mut self, locked: bool) -> i32 {
        // SAFETY: pdev is the bound device; the driver does not touch it
        // during the reset.
        let e = unsafe {
            if locked {
                sys::pci_reset_function_locked(self.pdev)
            } else {
                sys::pci_try_reset_function(self.pdev)
            }
        };
        if e == 0 {
            self.unmap();
        }
        e
    }

    /// The association and its keys are gone.
    pub fn forget_keys(&mut self) {
        self.keyed = false;
        self.ptk = ptr::null_mut();
        self.group_ccmp = false;
        self.mfp = false;
        self.set_rekey(None);
    }

    /// Replaces the group key handshake's keys, wiping the old ones.
    pub fn set_rekey(&mut self, r: Option<Rekey>) {
        wipe(&mut self.rekey, r);
    }

    fn dev(&self) -> *mut sys::device {
        // SAFETY: pdev is the bound device for the Io's lifetime.
        unsafe { ptr::addr_of_mut!((*self.pdev).dev) }
    }

    /// `bcmn_host_pci_switch_core`
    fn switch_core(&mut self, core: &Core) {
        let win2 = if self.pcie2 { BCMN_PCIE2_BAR0_WIN2 } else { BCMN_PCI_BAR0_WIN2 };
        self.cfg_write32(BCMN_PCI_BAR0_WIN as u16, core.addr);
        self.cfg_write32(win2 as u16, core.wrap);
        self.mapped = core.addr;
    }

    /// `bcmn_host_pci_provide_access_to_core`
    fn access(&mut self, core: &Core) -> usize {
        match core.id.id as u32 {
            BCMN_CORE_CHIPCOMMON => return 3 * BCMN_CORE_SIZE as usize,
            BCMN_CORE_PCIE => return 2 * BCMN_CORE_SIZE as usize,
            _ => {}
        }
        if self.mapped != core.addr {
            self.switch_core(core);
        }
        0
    }

    fn reg(&mut self, core: &Core, off: u16) -> *mut u8 {
        let base = self.access(core);
        // SAFETY: BAR0 is 32 KiB; window offsets stay below 0x4000.
        unsafe { self.mmio.add(base + off as usize) }
    }

    pub fn read8(&mut self, core: &Core, off: u16) -> u8 {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::read_volatile(r) }
    }
    pub fn read16(&mut self, core: &Core, off: u16) -> u16 {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::read_volatile(r.cast::<u16>()) }
    }
    pub fn read32(&mut self, core: &Core, off: u16) -> u32 {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::read_volatile(r.cast::<u32>()) }
    }
    pub fn write8(&mut self, core: &Core, off: u16, v: u8) {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::write_volatile(r, v) }
    }
    pub fn write16(&mut self, core: &Core, off: u16, v: u16) {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::write_volatile(r.cast::<u16>(), v) }
    }
    pub fn write32(&mut self, core: &Core, off: u16, v: u32) {
        let r = self.reg(core, off);
        // SAFETY: a mapped device register.
        unsafe { ptr::write_volatile(r.cast::<u32>(), v) }
    }
    /// `bcmn_host_pci_aread32`: the core's agent (wrapper) registers.
    pub fn aread32(&mut self, core: &Core, off: u16) -> u32 {
        if self.mapped != core.addr {
            self.switch_core(core);
        }
        // SAFETY: the wrapper window of BAR0.
        unsafe { ptr::read_volatile(self.mmio.add(BCMN_CORE_SIZE as usize + off as usize).cast::<u32>()) }
    }
    pub fn awrite32(&mut self, core: &Core, off: u16, v: u32) {
        if self.mapped != core.addr {
            self.switch_core(core);
        }
        // SAFETY: the wrapper window of BAR0.
        unsafe { ptr::write_volatile(self.mmio.add(BCMN_CORE_SIZE as usize + off as usize).cast::<u32>(), v) }
    }
    /// `bcmn_scan_switch_core`
    pub fn scan_switch_core(&mut self, addr: u32) {
        self.cfg_write32(BCMN_PCI_BAR0_WIN as u16, addr);
        // The sliding window no longer shows the core mapped before.
        self.mapped = 0;
    }
    /// `bcmn_scan_read32`
    pub fn scan_read32(&mut self, off: u16) -> u32 {
        // SAFETY: the sliding window of BAR0.
        unsafe { ptr::read_volatile(self.mmio.add(off as usize).cast::<u32>()) }
    }
    pub fn cfg_read32(&mut self, off: u16) -> u32 {
        let mut v = 0u32;
        // SAFETY: pdev is bound.
        unsafe { sys::pci_read_config_dword(self.pdev, off as i32, &mut v) };
        v
    }
    pub fn cfg_write32(&mut self, off: u16, v: u32) {
        // SAFETY: pdev is bound.
        unsafe { sys::pci_write_config_dword(self.pdev, off as i32, v) };
    }
    pub fn set_pcie2(&mut self, v: bool) {
        self.pcie2 = v;
    }
    pub fn pcie_set_readrq(&mut self, size: u32) -> i32 {
        // SAFETY: pdev is bound.
        unsafe { sys::pcie_set_readrq(self.pdev, size as i32) }
    }
    /// The configuration space kept, and written back, around a reset of
    /// the chip from within (`Bus::chip_reset()`).
    pub fn pci_save_state(&mut self) {
        // SAFETY: pdev is bound.
        unsafe { sys::pci_save_state(self.pdev) };
    }
    pub fn pci_restore_state(&mut self) {
        // SAFETY: pdev is bound; its state was saved.
        unsafe { sys::pci_restore_state(self.pdev) };
    }

    pub fn udelay(&mut self, us: u32) {
        let mut left = us;
        while left > 0 {
            let n = left.min(1000);
            // SAFETY: a busy wait.
            unsafe { sys::__udelay(n as _) };
            left -= n;
        }
    }
    pub fn usleep_range(&mut self, min: u32, max: u32) {
        // SAFETY: process context (every caller holds the driver mutex).
        unsafe { sys::usleep_range_state(min as _, max as _, sys::TASK_UNINTERRUPTIBLE) };
    }
    /// `fsleep()`
    pub fn fsleep(&mut self, us: u32) {
        if us <= 10 {
            self.udelay(us)
        } else if us <= 20_000 {
            self.usleep_range(us, us + (us >> 2))
        } else {
            self.msleep(us.div_ceil(1000))
        }
    }
    pub fn msleep(&mut self, ms: u32) {
        // SAFETY: process context.
        unsafe { sys::msleep(ms) };
    }
    pub fn ktime_us(&mut self) -> u64 {
        // SAFETY: always callable.
        (unsafe { sys::ktime_get() } / 1000) as u64
    }
    pub fn jiffies(&mut self) -> u64 {
        // SAFETY: the kernel's tick counter, read once.
        unsafe { ptr::read_volatile(ptr::addr_of!(sys::jiffies)) as u64 }
    }
    fn hz() -> u64 {
        // SAFETY: a pure conversion.
        unsafe { sys::__msecs_to_jiffies(1000) as u64 }
    }
    pub fn jiffies_to_usecs(&self, j: u32) -> u64 {
        j as u64 * 1_000_000 / Self::hz()
    }
    pub fn msecs_to_jiffies(&self, ms: u32) -> u64 {
        // SAFETY: a pure conversion.
        unsafe { sys::__msecs_to_jiffies(ms) as u64 }
    }

    /// `dma_set_mask_and_coherent()`
    pub fn dma_set_mask(&mut self, bits: u32) -> i32 {
        let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
        // SAFETY: the bound device.
        let err = unsafe { sys::dma_set_mask(self.dev(), mask) };
        if err != 0 {
            return err;
        }
        // SAFETY: the bound device.
        unsafe { sys::dma_set_coherent_mask(self.dev(), mask) }
    }
    /// `dma_alloc_coherent()` (zeroed)
    pub fn dma_alloc(&mut self, size: usize) -> Option<DmaMem> {
        let mut dma: sys::dma_addr_t = 0;
        // SAFETY: the bound device; freed in dma_free().
        let cpu = unsafe { sys::dma_alloc_attrs(self.dev(), size, &mut dma, kernel::bindings::GFP_KERNEL, 0) };
        if cpu.is_null() {
            return None;
        }
        Some(DmaMem { cpu: cpu.cast(), dma: dma as u64, size })
    }
    pub fn dma_free(&mut self, m: DmaMem) {
        // SAFETY: allocated by dma_alloc() on this device.
        unsafe { sys::dma_free_attrs(self.dev(), m.size, m.cpu.cast::<c_void>(), m.dma as _, 0) };
    }

    fn hw(&self) -> *mut sys::ieee80211_hw {
        if self.wl.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: wl outlives the Io.
        unsafe { (*self.wl).hw }
    }

    /// A received frame (with its FCS) for mac80211. While the system
    /// sleeps with WoWLAN armed, mac80211 is suspended: the frame only
    /// decides whether to wake the system.
    pub fn rx_deliver(&mut self, frame: &[u8], st: &RxStatus) {
        let dev = self.dev();
        if let Some(w) = self.wowlan.as_mut() {
            if w.on_frame(frame, st) {
                // SAFETY: the bound device; op_suspend() armed WoWLAN only
                // with its wakeup source enabled.
                unsafe { sys::pm_wakeup_dev_event(dev, 0, true) };
            }
            return;
        }
        let hw = self.hw();
        if hw.is_null() {
            return;
        }
        // SAFETY: a new skb we own until mac80211 takes it.
        unsafe {
            let skb = sys::__netdev_alloc_skb(ptr::null_mut(), frame.len() as u32, kernel::bindings::GFP_ATOMIC);
            if skb.is_null() {
                return;
            }
            let p = sys::skb_put(skb, frame.len() as u32);
            ptr::copy_nonoverlapping(frame.as_ptr(), p.cast::<u8>(), frame.len());
            let rx = sys::skb_rx_status(skb);
            ptr::write_bytes(rx.cast::<u8>(), 0, core::mem::size_of::<sys::ieee80211_rx_status>());
            (*rx).mactime = st.mactime;
            (*rx).flag = st.flag;
            (*rx).set_freq(st.freq as _);
            (*rx).enc_flags = st.enc_flags;
            (*rx).set_encoding(st.encoding as _);
            (*rx).set_bw(st.bw as _);
            (*rx).rate_idx = st.rate_idx;
            (*rx).nss = st.nss;
            (*rx).antenna = st.antenna;
            (*rx).band = st.band as _;
            (*rx).signal = st.signal;
            sys::ieee80211_rx_irqsafe(hw, skb);
        }
    }

    /// The mirror of a queued frame's `ieee80211_tx_info`.
    pub fn tx_info(&mut self, token: usize) -> TxInfo {
        if token == OWN_FRAME {
            return self.own_tx;
        }
        // SAFETY: token is a frame we hold (b43_dma_tx()).
        unsafe { tx_info_get(token as *mut sys::sk_buff) }
    }

    /// A frame's TX status for mac80211; the frame is mac80211's again.
    pub fn tx_complete(&mut self, token: usize, info: &TxInfo) {
        if token == OWN_FRAME {
            if let Some(w) = self.wowlan.as_mut() {
                w.acked += (info.flags & IEEE80211_TX_STAT_ACK != 0) as u32;
            }
            return;
        }
        let skb = token as *mut sys::sk_buff;
        // SAFETY: we hold the frame; its status is written over its control.
        unsafe {
            let ti = sys::skb_tx_info(skb);
            let st = &mut (*ti).__bindgen_anon_1.status;
            // ieee80211_tx_info_clear_status(): the counts, and all after rates.
            let after = ptr::addr_of_mut!(st.ack_signal).cast::<u8>();
            let end = (st as *mut sys::ieee80211_tx_info__bindgen_ty_1__bindgen_ty_3).add(1).cast::<u8>();
            ptr::write_bytes(after, 0, end.offset_from(after) as usize);
            for (i, r) in info.rates.iter().enumerate() {
                st.rates[i].idx = r.idx;
                st.rates[i].set_count(r.count as _);
            }
            st.ampdu_len = info.ampdu_len;
            st.ampdu_ack_len = info.ampdu_ack_len;
            (*ti).flags = info.flags;
            let hw = self.hw();
            sys::ieee80211_tx_status_irqsafe(hw, skb);
        }
    }

    /// A frame dropped without status.
    pub fn tx_drop(&mut self, token: usize) {
        if token == OWN_FRAME {
            return;
        }
        // SAFETY: we hold the frame.
        unsafe { sys::ieee80211_free_txskb(self.hw(), token as *mut sys::sk_buff) };
    }
    pub fn stop_queue(&mut self, q: u8) {
        // SAFETY: a registered hw.
        unsafe { sys::ieee80211_stop_queue(self.hw(), q as i32) };
    }
    pub fn wake_queue(&mut self, q: u8) {
        // SAFETY: a registered hw.
        unsafe { sys::ieee80211_wake_queue(self.hw(), q as i32) };
    }
    pub fn queue_tx_work(&mut self) {
        // While the system sleeps mac80211 queues no work (and sends nothing).
        if !self.wl.is_null() && self.wowlan.is_none() {
            // SAFETY: wl outlives the Io.
            unsafe { crate::glue::queue_tx_work(self.wl) };
        }
    }
    /// `ieee80211_send_bar()` on the interface, to `ra`; `ssn` is the
    /// Starting Sequence Control field.
    pub fn send_bar(&mut self, ra: &[u8; 6], tid: u8, ssn: u16) {
        if !self.wl.is_null() {
            // SAFETY: wl outlives the Io.
            unsafe { crate::glue::send_bar(self.wl, ra, tid, ssn) };
        }
    }
    /// The frames go back to the head of the TX queue, in this order, with
    /// their Retry bit set (`b43_dma_ampdu_resend_flush()`).
    pub fn tx_requeue(&mut self, tokens: &[usize]) {
        if !self.wl.is_null() {
            // SAFETY: wl outlives the Io; the tokens are frames we hold.
            unsafe { crate::glue::tx_requeue(self.wl, tokens) };
        }
    }
    /// Whether no frame waits for the TX work.
    pub fn tx_queue_empty(&mut self) -> bool {
        // SAFETY: wl outlives the Io.
        self.wl.is_null() || unsafe { crate::glue::tx_queue_empty(self.wl) }
    }
}

/// The driver's view of a frame's `ieee80211_tx_info` (its control part).
///
/// # Safety
/// `skb` must be a frame mac80211 handed to the driver.
pub unsafe fn tx_info_get(skb: *mut sys::sk_buff) -> TxInfo {
    // SAFETY: by the caller.
    unsafe {
        let ti = sys::skb_tx_info(skb);
        let c = &(*ti).__bindgen_anon_1.control.__bindgen_anon_1.__bindgen_anon_1;
        let mut info = TxInfo { flags: (*ti).flags, band: (*ti).band() as u32, ..Default::default() };
        info.vif = !(*ti).__bindgen_anon_1.control.vif.is_null();
        info.queue = (*skb).queue_mapping;
        let len = (*skb).len as usize;
        if len >= 24 {
            let d = core::slice::from_raw_parts((*skb).data, len);
            info.fc = u16::from_le_bytes([d[0], d[1]]);
            info.seq_ctrl = u16::from_le_bytes([d[22], d[23]]);
            info.addr1.copy_from_slice(&d[4..10]);
            if crate::hw::b43::ieee80211_is_data_qos(info.fc) {
                info.tid = crate::hw::b43::ieee80211_get_tid(d);
            }
        }
        for i in 0..4 {
            info.rates[i] = Ieee80211TxRate { idx: c.rates[i].idx, count: c.rates[i].count() as u8, flags: c.rates[i].flags() as u16 };
        }
        let key = (*ti).__bindgen_anon_1.control.hw_key;
        if !key.is_null() {
            info.hw_key = true;
            info.hw_key_idx = (*key).hw_key_idx;
            info.icv_len = (*key).icv_len;
        }
        if c.rts_cts_rate_idx >= 0 {
            let r = crate::hw::b43::b43_band_rates(info.band);
            if let Some(rate) = r.get(c.rts_cts_rate_idx as usize) {
                info.rts_cts_rate = Some(rate.hw_value);
            }
        }
        info
    }
}

/// Writes the rates the TX header took back to the frame's control part.
///
/// # Safety
/// `skb` must be a frame mac80211 handed to the driver.
pub unsafe fn tx_info_put_rates(skb: *mut sys::sk_buff, info: &TxInfo) {
    // SAFETY: by the caller.
    unsafe {
        let ti = sys::skb_tx_info(skb);
        let c = &mut (*ti).__bindgen_anon_1.control.__bindgen_anon_1.__bindgen_anon_1;
        for i in 0..4 {
            c.rates[i].idx = info.rates[i].idx;
            c.rates[i].set_count(info.rates[i].count as _);
            c.rates[i].set_flags(info.rates[i].flags as _);
        }
        (*ti).flags = info.flags;
    }
}
