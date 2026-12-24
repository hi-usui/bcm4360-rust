// SPDX-License-Identifier: GPL-2.0
//! The hardware side of b43-next's mac80211 callbacks (`b43_op_*` in
//! main.c), its work items and its interrupt thread, for one station
//! interface on the BCM4360's AC core.
//!
//! The Linux glue serialises every call here under one mutex (C
//! `wl->mutex`), fills the mirrors in `Dev` (`conf`, `vif`) from mac80211's
//! structures before a call, and does the kernel-side work the C callbacks
//! also do (queueing work items, rfkill polling, skb queues).

use super::*;

/// `enum ieee80211_bss_change`
pub const BSS_CHANGED_ASSOC: u64 = 1 << 0;
pub const BSS_CHANGED_ERP_CTS_PROT: u64 = 1 << 1;
pub const BSS_CHANGED_ERP_PREAMBLE: u64 = 1 << 2;
pub const BSS_CHANGED_ERP_SLOT: u64 = 1 << 3;
pub const BSS_CHANGED_HT: u64 = 1 << 4;
pub const BSS_CHANGED_BASIC_RATES: u64 = 1 << 5;
pub const BSS_CHANGED_BEACON_INT: u64 = 1 << 6;
pub const BSS_CHANGED_BSSID: u64 = 1 << 7;
pub const BSS_CHANGED_BEACON: u64 = 1 << 8;
pub const BSS_CHANGED_BEACON_ENABLED: u64 = 1 << 9;
pub const BSS_CHANGED_PS: u64 = 1 << 17;
pub const BSS_CHANGED_TXPOWER: u64 = 1 << 18;
pub const BSS_CHANGED_BEACON_INFO: u64 = 1 << 20;

/// `irqreturn_t`
pub const IRQ_NONE: u32 = 0;
pub const IRQ_HANDLED: u32 = 1;
pub const IRQ_WAKE_THREAD: u32 = 2;

/// `b43_bcma_probe()` once the bus is up: `b43_one_core_attach()`.
pub fn b43_probe(dev: &mut Dev) -> i32 {
    b43_set_status(dev, B43_STAT_UNINIT);
    b43_wireless_core_attach(dev)
}

/// C: main.c:7535. The caller runs `b43_op_config(dev, !0)` after it
/// (outside the mutex in C) when this succeeds.
pub fn b43_op_start(dev: &mut Dev) -> i32 {
    // Not in b43-next: a wedged chip (`Bus::core_disable()`) is not touched.
    if dev.bus.wedged {
        hw_err!("The chip is wedged and must be reset first\n");
        return -EIO;
    }
    dev.bssid = [0; 6];
    dev.mac_addr = [0; 6];
    dev.filter_flags = 0;
    dev.radiotap_enabled = false;
    b43_qos_clear(dev);
    b43_beacon_reset(dev);
    dev.radio_enabled = true;
    let mut did_init = false;
    if b43_status(dev) < B43_STAT_INITIALIZED {
        let err = b43_wireless_core_init(dev);
        if err != 0 {
            return err;
        }
        did_init = true;
    }
    if b43_status(dev) < B43_STAT_STARTED {
        let err = b43_wireless_core_start(dev);
        if err != 0 {
            if did_init {
                b43_wireless_core_exit(dev);
            }
            return err;
        }
    }
    0
}

/// C: main.c:7589
pub fn b43_op_stop(dev: &mut Dev) {
    b43_beacon_stop(dev);
    if b43_status(dev) >= B43_STAT_STARTED {
        b43_wireless_core_stop(dev);
    }
    b43_wireless_core_exit(dev);
    dev.radio_enabled = false;
    // glue: C cancels the restart work with the device; the next start
    // brings the core up anew.
    dev.restart_pending = false;
}

/// The interface forgotten as if mac80211 had removed it, the device
/// stopped, for mac80211 to add it again when it sets the device up anew
/// (`ieee80211_reconfig()`). Its stations keep their rows but for the BAR
/// bookkeeping of their block ack sessions: the frames it follows were
/// dropped with the DMA rings.
pub fn b43_forget_interface(dev: &mut Dev) {
    dev.operating = false;
    dev.vif.present = false;
    dev.ps_enabled = false;
    dev.mac_addr = [0; 6];
    for s in dev.sta_info.iter_mut() {
        s.ampdu_bar = [AmpduBar::ZERO; IEEE80211_NUM_TIDS];
    }
}

/// The restart `b43_controller_restart()` asks for. C's restart work
/// (`b43_chip_reset()`) takes the core down and up again itself, which
/// clears the key memory (`b43_security_init()`) while mac80211 holds the
/// keys as in the hardware. The glue has mac80211 restart the device
/// instead (`ieee80211_restart_hw()`), which starts it again and adds the
/// interface, its station and the keys; here it is stopped and the
/// interface forgotten for that. True if the device was up.
pub fn b43_restart_prepare(dev: &mut Dev) -> bool {
    let up = dev.restart_pending && b43_status(dev) >= B43_STAT_INITIALIZED;
    dev.restart_pending = false;
    if up {
        b43_op_stop(dev);
        b43_forget_interface(dev);
    }
    up
}

/// C: main.c:5763. `dev.conf` holds `hw->conf`.
pub fn b43_op_config(dev: &mut Dev, mut changed: u32) -> i32 {
    let ac = dev.phy.r#type as u32 == B43_PHYTYPE_AC;
    let recycles = b43_phy_recycles(dev);
    let tracks = recycles || b43_phy_init_tunes(dev);
    let cac_was = dev.cac_pending;
    let mut retune = true;
    let mut switched = false;
    let mut err = 0;

    b43_mac_suspend(dev);
    'out: {
        if changed & IEEE80211_CONF_CHANGE_LISTEN_INTERVAL != 0 && !b43_ps_core(dev) {
            let li = dev.conf.listen_interval;
            b43_set_beacon_listen_interval(dev, li);
        }
        if changed & IEEE80211_CONF_CHANGE_CHANNEL != 0 {
            dev.phy.chandef_set = true;
            dev.phy.channel = dev.conf.chandef.chan.hw_value as u32;
            let chan = dev.conf.chandef.chan;
            err = b43_switch_band(dev, &chan);
            if err != 0 {
                break 'out;
            }
            err = b43_switch_bandwidth(dev);
            if err != 0 {
                break 'out;
            }
            let def = dev.conf.chandef;
            if tracks {
                retune = b43_retune_needed(dev, &def);
            }
            if ac {
                let conf = dev.conf;
                let cac = b43_ac_cac_needed(dev, &conf);
                if cac || retune {
                    dev.cac_pending = cac;
                }
                if retune {
                    dev.radar_arm = b43_ac_radar_arm_wanted(dev, &conf);
                }
            }
            if dev.scan_detuned {
                dev.scan_detuned = false;
                retune = true;
            }
            if retune {
                if recycles && dev.tuned_chandef.chan.center_freq != 0 {
                    err = b43_phy_recycle(dev);
                    if err != 0 {
                        break 'out;
                    }
                } else {
                    let ch = dev.phy.channel;
                    b43_switch_channel(dev, ch);
                }
                switched = true;
                if tracks {
                    dev.tuned_chandef = dev.conf.chandef;
                }
                if ac {
                    b43_txbf_update_slots(dev);
                }
            }
            if ac && dev.cac_pending != cac_was {
                let open = !dev.cac_pending;
                b43_ac_cac_match_gate(dev, open);
            }
        }
        if changed & IEEE80211_CONF_CHANGE_RETRY_LIMITS != 0 {
            let (s, l) = (dev.conf.short_frame_max_tx_count, dev.conf.long_frame_max_tx_count);
            b43_set_retry_limits(dev, s as u32, l as u32);
        }
        changed &= !(IEEE80211_CONF_CHANGE_RETRY_LIMITS | IEEE80211_CONF_CHANGE_PS);
        if changed == 0 {
            break 'out;
        }
        dev.radiotap_enabled = dev.conf.flags & IEEE80211_CONF_MONITOR != 0;
        b43_update_cck_rx(dev, None, false);
        b43_update_txpower(dev, ac && switched);
        b43_mgmtframe_txantenna(dev, B43_ANTENNA_DEFAULT);
        if dev.radio_enabled != dev.phy.radio_on {
            let blocked = !dev.radio_enabled;
            phy_common::b43_software_rfkill(dev, blocked);
            if blocked {
                hw_info!("Radio turned off by software\n");
            } else {
                hw_info!("Radio turned on by software\n");
            }
        }
    }
    if switched {
        b43_phy_ac_op_channel_calibrate(dev, false);
    } else {
        b43_mac_enable(dev);
    }
    err
}

/// C: main.c:7395, for the one station interface. `dev.vif` holds the
/// interface; the caller runs `b43_op_bss_info_changed(dev, !0)` after it.
pub fn b43_op_add_interface(dev: &mut Dev) -> i32 {
    let ty = dev.vif.r#type;
    if ty != NL80211_IFTYPE_STATION {
        return -EOPNOTSUPP;
    }
    if dev.operating {
        return -EOPNOTSUPP;
    }
    hw_dbg!("Adding Interface type {}\n", ty);
    dev.operating = true;
    dev.if_type = ty;
    dev.mac_addr = dev.vif.addr;
    b43_adjust_opmode(dev);
    b43_set_pretbtt(dev);
    b43_set_synth_pu_delay(dev, false);
    b43_upload_card_macaddress(dev);
    0
}

/// C: main.c:7479
pub fn b43_op_remove_interface(dev: &mut Dev) {
    warn_on(!dev.operating);
    dev.vif.present = false;
    dev.ps_enabled = false;
    dev.operating = false;
    b43_adjust_opmode(dev);
    dev.mac_addr = [0; 6];
    b43_upload_card_macaddress(dev);
}

/// C: main.c:6009. `dev.vif` holds `vif->bss_conf`/`vif->cfg`.
pub fn b43_op_bss_info_changed(dev: &mut Dev, changed: u64) {
    if b43_status(dev) < B43_STAT_STARTED {
        return;
    }
    if changed & BSS_CHANGED_BSSID != 0 {
        dev.bssid = dev.vif.bssid;
    }
    if b43_status(dev) >= B43_STAT_INITIALIZED {
        if changed & BSS_CHANGED_BSSID != 0 {
            b43_write_mac_bssid_templates(dev);
        }
    }
    if changed & BSS_CHANGED_TXPOWER != 0 {
        b43_update_txpower(dev, false);
    }
    b43_mac_suspend(dev);
    if changed & BSS_CHANGED_BEACON_INT != 0 {
        let bi = dev.vif.beacon_int;
        b43_beacon_set_interval(dev, bi);
    }
    if changed & BSS_CHANGED_BASIC_RATES != 0 {
        let br = dev.vif.basic_rates;
        b43_update_basic_rates(dev, br);
    }
    if changed & (BSS_CHANGED_BASIC_RATES | BSS_CHANGED_ASSOC) != 0 {
        b43_update_cck_rx(dev, None, false);
    }
    if changed & BSS_CHANGED_ERP_SLOT != 0 {
        if dev.vif.use_short_slot {
            b43_short_slot_timing_enable(dev);
        } else {
            b43_short_slot_timing_disable(dev);
        }
    }
    b43_mac_enable(dev);
}

/// C: main.c:6240. Returns the flags mac80211 gets back (`*fflags`).
pub fn b43_op_configure_filter(dev: &mut Dev, changed: u32, fflags: u32) -> u32 {
    let mask = FIF_ALLMULTI | FIF_FCSFAIL | FIF_PLCPFAIL | FIF_CONTROL | FIF_OTHER_BSS | FIF_BCN_PRBRESP_PROMISC;
    let fflags = fflags & mask;
    let mut changed = changed & mask;
    changed |= dev.filter_flags ^ fflags;
    dev.filter_flags = fflags;
    if changed != 0 && b43_status(dev) >= B43_STAT_INITIALIZED {
        b43_adjust_opmode(dev);
    }
    fflags
}

/// `modparam_nohwcrypt` (default off)
const MODPARAM_NOHWCRYPT: bool = false;

/// `enum set_key_cmd`
pub const SET_KEY: u32 = 0;
pub const DISABLE_KEY: u32 = 1;

/// `WLAN_CIPHER_SUITE_*`
pub const WLAN_CIPHER_SUITE_WEP40: u32 = 0x000f_ac01;
pub const WLAN_CIPHER_SUITE_TKIP: u32 = 0x000f_ac02;
pub const WLAN_CIPHER_SUITE_CCMP: u32 = 0x000f_ac04;
pub const WLAN_CIPHER_SUITE_WEP104: u32 = 0x000f_ac05;

/// `enum ieee80211_key_flags`
pub const IEEE80211_KEY_FLAG_GENERATE_IV: u16 = 1 << 1;
pub const IEEE80211_KEY_FLAG_GENERATE_MMIC: u16 = 1 << 2;
pub const IEEE80211_KEY_FLAG_PAIRWISE: u16 = 1 << 3;
pub const IEEE80211_KEY_FLAG_SW_MGMT_TX: u16 = 1 << 4;

/// The parts of `struct ieee80211_key_conf` the driver reads; `flags` and
/// `hw_key_idx` go back to mac80211.
#[derive(Clone, Copy, Default, Debug)]
pub struct KeyConf {
    pub cipher: u32,
    pub keyidx: i8,
    pub flags: u16,
    pub hw_key_idx: u8,
    pub keylen: u8,
    pub key: [u8; 32],
}

/// C: main.c:6088. `sta`: the peer's address for a pairwise key.
pub fn b43_op_set_key(dev: &mut Dev, cmd: u32, sta: Option<&[u8; 6]>, key: &mut KeyConf) -> i32 {
    if MODPARAM_NOHWCRYPT {
        return -ENOSPC; // User disabled HW-crypto
    }

    // RSN IBSS group keys stay in software.
    if (dev.vif.r#type == NL80211_IFTYPE_ADHOC || dev.vif.r#type == NL80211_IFTYPE_MESH_POINT)
        && (key.cipher == WLAN_CIPHER_SUITE_TKIP || key.cipher == WLAN_CIPHER_SUITE_CCMP)
        && key.flags & IEEE80211_KEY_FLAG_PAIRWISE == 0
    {
        return -EOPNOTSUPP;
    }

    if b43_status(dev) < B43_STAT_INITIALIZED {
        return -ENODEV;
    }

    if dev.fw.pcm_request_failed || !dev.hwcrypto_enabled {
        // No firmware for the crypto engine: software crypto.
        return -EOPNOTSUPP;
    }

    let algorithm = match key.cipher {
        WLAN_CIPHER_SUITE_WEP40 => B43_SEC_ALGO_WEP40,
        WLAN_CIPHER_SUITE_WEP104 => B43_SEC_ALGO_WEP104,
        WLAN_CIPHER_SUITE_TKIP => B43_SEC_ALGO_TKIP,
        WLAN_CIPHER_SUITE_CCMP => B43_SEC_ALGO_AES,
        // CCMP-256, GCMP and BIP keys are handled by mac80211
        _ => return -EOPNOTSUPP,
    };
    let index = key.keyidx as u8;
    if index > 3 {
        return -EINVAL;
    }

    let mut err = -EINVAL;
    match cmd {
        SET_KEY => {
            if algorithm == B43_SEC_ALGO_TKIP
                && (key.flags & IEEE80211_KEY_FLAG_PAIRWISE == 0 || !MODPARAM_HWTKIP || !dev.fw_layout.hw_tkip)
            {
                // We support only pairwise key
                return -EOPNOTSUPP;
            }

            let len = (key.keylen as usize).min(key.key.len());
            let material = key.key;
            let vif = dev.vif;
            if key.flags & IEEE80211_KEY_FLAG_PAIRWISE != 0 {
                let Some(addr) = sta else {
                    warn_on(true);
                    return -EOPNOTSUPP;
                };
                // Pairwise key with an assigned MAC address.
                err = b43_key_write(dev, -1, algorithm, &material[..len], len, addr, &mut key.hw_key_idx);
                // b43_txbf_link() only acts with beamforming on (modparam
                // txbf, default off).
            } else if b43_mbss_slot(dev, &vif) >= 0 && !b43_amt_wide(dev) {
                return -EOPNOTSUPP;
            } else if b43_mbss_slot(dev, &vif) >= 0 {
                // A further BSS's group key: a free per-row slot with the
                // zero address.
                err = b43_key_write(dev, -1, algorithm, &material[..len], len, &[0; 6], &mut key.hw_key_idx);
            } else {
                // Group key
                err = b43_key_write(dev, index as i32, algorithm, &material[..len], len, &[], &mut key.hw_key_idx);
            }
            if err != 0 {
                return err;
            }

            if !dev.fw_layout.hf_usedefkeys {
                key.flags |= IEEE80211_KEY_FLAG_SW_MGMT_TX;
            } else if algorithm == B43_SEC_ALGO_WEP40 || algorithm == B43_SEC_ALGO_WEP104 {
                let hf = b43_hf_read(dev);
                b43_hf_write(dev, hf | B43_HF_USEDEFKEYS);
            } else {
                let hf = b43_hf_read(dev);
                b43_hf_write(dev, hf & !B43_HF_USEDEFKEYS);
            }
            key.flags |= IEEE80211_KEY_FLAG_GENERATE_IV;
            if algorithm == B43_SEC_ALGO_TKIP {
                key.flags |= IEEE80211_KEY_FLAG_GENERATE_MMIC;
            }
            // The hardware encrypts every frame as a data frame, which is
            // wrong for robust management frames under MFP.
            if algorithm == B43_SEC_ALGO_AES {
                key.flags |= IEEE80211_KEY_FLAG_SW_MGMT_TX;
            }
        }
        DISABLE_KEY => {
            err = b43_key_clear(dev, key.hw_key_idx as i32);
            if err != 0 {
                return err;
            }
        }
        _ => {
            warn_on(true);
        }
    }

    if err == 0 {
        hw_dbg!(
            "{} hardware based encryption for keyidx: {}, mac: {:02x?}\n",
            if cmd == SET_KEY { "Using" } else { "Disabling" },
            key.keyidx,
            sta.copied().unwrap_or([0xff; 6])
        );
    }
    err
}


/// C: main.c:5213
pub fn b43_op_conf_tx(dev: &mut Dev, queue: u32, params: &TxQueueParams) -> i32 {
    if queue as usize >= B43_QOS_QUEUE_NUM {
        return 0;
    }
    if b43_status(dev) < B43_STAT_INITIALIZED {
        return -ENODEV;
    }
    dev.qos_params[queue as usize].p = *params;
    b43_mac_suspend(dev);
    let p = dev.qos_params[queue as usize].p;
    b43_qos_params_upload(dev, &p, B43_QOS_SHM_OFFSETS[queue as usize]);
    b43_mac_enable(dev);
    0
}

/// C: main.c:7688
pub fn b43_op_sw_scan_start(dev: &mut Dev) {
    if b43_status(dev) >= B43_STAT_INITIALIZED {
        let hf = b43_hf_read(dev);
        b43_hf_write(dev, hf | B43_HF_SKCFPUP as u64);
        dev.cck_scanning = true;
        b43_update_cck_rx(dev, None, false);
    }
    dev.ps_scanning = true;
}

/// C: main.c:7714
pub fn b43_op_sw_scan_complete(dev: &mut Dev) {
    if b43_status(dev) >= B43_STAT_INITIALIZED {
        b43_scan_retune(dev);
        let hf = b43_hf_read(dev);
        b43_hf_write(dev, hf & !(B43_HF_SKCFPUP as u64));
        dev.cck_scanning = false;
        b43_update_cck_rx(dev, None, false);
    }
    dev.ps_scanning = false;
}

/// `b43_phy_txpower_adjust_work()` (phy_common.c:521)
pub fn b43_txpower_adjust_work(dev: &mut Dev) {
    dev.txpower_adjust_pending = false;
    if b43_status(dev) >= B43_STAT_STARTED {
        b43_phy_ac_op_adjust_txpower(dev);
    }
}

/// `b43_periodic_work_handler()` (main.c:4232). Returns the delay until
/// the next run in milliseconds, or 0 to stop.
pub fn b43_periodic_work(dev: &mut Dev) -> u32 {
    if b43_status(dev) != B43_STAT_STARTED {
        return 0;
    }
    do_periodic_work(dev);
    // Not in b43-next.
    b43_dma_tx_watchdog(dev);
    dev.periodic_state = dev.periodic_state.wrapping_add(1);
    if b43_periodic_ticks_per_15sec(dev) > 1 {
        1000
    } else {
        15000
    }
}

/// The interrupt: `b43_interrupt_handler()` then, if it woke the thread,
/// `b43_do_interrupt_thread()`. Both run in the IRQ thread here, under the
/// mutex. Returns `IRQ_NONE` for an interrupt that was not the device's.
pub fn b43_interrupt(dev: &mut Dev) -> u32 {
    if b43_status(dev) < B43_STAT_STARTED {
        return IRQ_NONE;
    }
    let ret = b43_do_interrupt(dev);
    if ret == IRQ_WAKE_THREAD {
        b43_do_interrupt_thread(dev);
        return IRQ_HANDLED;
    }
    ret
}

/// C: main.c:2729
pub fn b43_do_interrupt_thread(dev: &mut Dev) {
    if b43_status(dev) != B43_STAT_STARTED {
        return;
    }
    let reason = dev.irq_reason;
    dev.irq_reason = 0;
    let dma_reason = dev.dma_reason;
    dev.dma_reason = [0; 6];
    let merged_dma_reason = dma_reason.iter().fold(0, |a, &b| a | b);

    if reason & B43_IRQ_MAC_TXERR != 0 {
        hw_err!("MAC transmission error\n");
    }
    if reason & B43_IRQ_PHY_TXERR != 0 {
        b43_ac_report_phy_txerr(dev);
    }
    if merged_dma_reason & B43_DMAIRQ_FATALMASK != 0 {
        hw_err!(
            "Fatal DMA error: 0x{:08X}, 0x{:08X}, 0x{:08X}, 0x{:08X}, 0x{:08X}, 0x{:08X}\n",
            dma_reason[0],
            dma_reason[1],
            dma_reason[2],
            dma_reason[3],
            dma_reason[4],
            dma_reason[5]
        );
        b43_controller_restart(dev, b"DMA error");
        return;
    }
    if reason & B43_IRQ_TIMER0 != 0 {
        let d0 = b43_read32(dev, B43_MMIO_PSM_DEBUG) & 0xFFFF;
        let d1 = b43_read32(dev, B43_MMIO_PSM_DEBUG) & 0xFFFF;
        let d2 = b43_read32(dev, B43_MMIO_PSM_DEBUG) & 0xFFFF;
        let r1 = b43_read16(dev, B43_MMIO_PSM_PC_REG1);
        let r3 = b43_read16(dev, B43_MMIO_PSM_PC_REG3);
        hw_err!("PSM microcode watchdog fired\n");
        hw_err!(
            "Microcode error: psmdebug {:04x} {:04x} {:04x}, 0x4d0 {:04x}, 0x4d4 {:04x}\n",
            d0,
            d1,
            d2,
            r1,
            r3
        );
        b43_controller_restart(dev, b"PSM watchdog");
        return;
    }
    if reason & B43_IRQ_TIMEOUT != 0 {
        b43_write32(dev, B43_MMIO_GPTIMER, 0);
    }
    if reason & B43_IRQ_TBTT_INDI != 0 {
        handle_irq_tbtt_indication(dev);
    }
    if reason & B43_IRQ_ATIM_END != 0 {
        handle_irq_atim_end(dev);
    }
    if reason & B43_IRQ_BEACON != 0 {
        b43_beacon_irq(dev);
    }
    if reason & B43_IRQ_PMQ != 0 {
        handle_irq_pmq(dev);
    }
    if reason & B43_IRQ_NOISESAMPLE_OK != 0 {
        handle_irq_noise(dev);
    }
    if dma_reason[0] & B43_DMAIRQ_RDESC_UFLOW != 0 {
        hw_warn!("RX descriptor underrun\n");
        dev.rx_ht_valid = false;
    }
    if dma_reason[0] & (B43_DMAIRQ_RX_DONE | B43_DMAIRQ_RDESC_UFLOW) != 0 {
        b43_dma_rx(dev);
    }
    for r in &dma_reason[1..] {
        warn_on(r & B43_DMAIRQ_RX_DONE != 0);
    }
    if reason & B43_IRQ_TX_OK != 0 {
        b43_txstatus_poll_ac(dev);
    }
    let mask = dev.irq_mask;
    b43_write32(dev, B43_MMIO_GEN_IRQ_MASK, mask);
}

/// `b43_op_tx()`'s checks before a frame is queued: false to drop it.
pub fn b43_tx_ok(dev: &Dev, info: &TxInfo, len: usize) -> bool {
    // Too short, this can't be a valid frame.
    if len < 2 + 2 + 6 {
        return false;
    }
    if !b43_tx_rates_ok(dev, info) {
        let r = info.rates[0];
        hw_warn!("TX dropped: rate {} flags 0x{:x} not in the header\n", r.idx, r.flags);
        return false;
    }
    true
}

/// One frame of `b43_tx_work()`: 0 when the frame is on its way, `-ENOSPC`
/// when its ring is full (the caller keeps it and stops the queue), other
/// errors drop it.
pub fn b43_tx_frame(dev: &mut Dev, frame: &mut [u8], info: &mut TxInfo, queue: u8, token: usize) -> i32 {
    if b43_status(dev) < B43_STAT_STARTED {
        return -ENODEV;
    }
    b43_dma_tx(dev, frame, info, queue, token)
}

// ---------------------------------------------------------------------------
// Stations and their block ack sessions
// ---------------------------------------------------------------------------

/// The `struct b43_sta` of the station at `addr`.
pub fn b43_sta_find_idx(dev: &Dev, addr: &[u8]) -> Option<usize> {
    dev.sta_info.iter().position(|s| s.present && s.addr[..] == *addr)
}

pub fn b43_sta_find<'a>(dev: &'a Dev, addr: &[u8]) -> Option<&'a StaInfo> {
    b43_sta_find_idx(dev, addr).map(|i| &dev.sta_info[i])
}

/// `enum ieee80211_sta_state`
pub const IEEE80211_STA_NOTEXIST: u32 = 0;
pub const IEEE80211_STA_NONE: u32 = 1;

/// C: main.c:7627, for a station interface on the AC core: the CCK
/// reception and the beamforming links are the HT-PHY's and an AP's.
// glue: C keeps struct b43_sta in the station's drv_priv, which mac80211
// zeroes when it allocates the station; here it is a row of dev.sta_info,
// taken when the station is added and freed when it is removed. A station
// mac80211 adds again without removing it, when it reconfigures the device
// (ieee80211_reconfig()), keeps its row as its drv_priv.
pub fn b43_op_sta_state(dev: &mut Dev, addr: &[u8; 6], old_state: u32, new_state: u32) -> i32 {
    if old_state == IEEE80211_STA_NOTEXIST && new_state == IEEE80211_STA_NONE {
        if b43_sta_find_idx(dev, addr).is_some() {
            return 0;
        }
        if let Some(i) = dev.sta_info.iter().position(|s| !s.present) {
            dev.sta_info[i] = StaInfo { present: true, addr: *addr, ..StaInfo::ZERO };
        } else {
            hw_warn!("No room for station {:02x?}\n", addr);
        }
    } else if old_state == IEEE80211_STA_NONE && new_state == IEEE80211_STA_NOTEXIST {
        if let Some(i) = b43_sta_find_idx(dev, addr) {
            dev.sta_info[i] = StaInfo::ZERO;
        }
    }
    0
}

/// `enum ieee80211_ampdu_mlme_action`
pub const IEEE80211_AMPDU_RX_START: u32 = 0;
pub const IEEE80211_AMPDU_RX_STOP: u32 = 1;
pub const IEEE80211_AMPDU_TX_START: u32 = 2;
pub const IEEE80211_AMPDU_TX_STOP_CONT: u32 = 3;
pub const IEEE80211_AMPDU_TX_STOP_FLUSH: u32 = 4;
pub const IEEE80211_AMPDU_TX_STOP_FLUSH_CONT: u32 = 5;
pub const IEEE80211_AMPDU_TX_OPERATIONAL: u32 = 6;
pub const IEEE80211_AMPDU_TX_START_IMMEDIATE: i32 = 1;

/// The parts of `struct ieee80211_ampdu_params` and of its station the
/// driver reads.
#[derive(Clone, Copy, Default, Debug)]
pub struct AmpduParams {
    pub action: u32,
    pub addr: [u8; 6],
    pub tid: u16,
    pub buf_size: u16,
    /// `sta->deflink.ht_cap.ampdu_factor`, `.ampdu_density`
    pub ht_ampdu_factor: u8,
    pub ht_ampdu_density: u8,
    /// `sta->deflink.vht_cap.vht_supported`, `.cap`
    pub vht_supported: bool,
    pub vht_cap: u32,
}

/// C: xmit.c:1043 — the station's longest A-MPDU, as an exponent.
fn b43_sta_ampdu_exp(p: &AmpduParams) -> u8 {
    if !p.vht_supported {
        return p.ht_ampdu_factor;
    }
    field_get(IEEE80211_VHT_CAP_MAX_A_MPDU_LENGTH_EXPONENT_MASK, p.vht_cap) as u8
}

/// C: ampdu.c:556, for the AC cores, which aggregate in the microcode: on
/// RX it answers A-MPDUs and block ack requests itself and mac80211
/// reorders; on TX the MPDUs of a session carry its window
/// (b43_txhdr_ac_ampdu()).
// glue: after IEEE80211_AMPDU_TX_STOP_CONT the glue calls
// ieee80211_stop_tx_ba_cb_irqsafe().
pub fn b43_ampdu_action(dev: &mut Dev, p: &AmpduParams) -> i32 {
    let tid = p.tid as usize;
    let si = b43_sta_find_idx(dev, &p.addr);

    if tid >= IEEE80211_NUM_TIDS {
        return -EINVAL;
    }
    match p.action {
        IEEE80211_AMPDU_TX_START | IEEE80211_AMPDU_RX_START => {
            let rx = p.action == IEEE80211_AMPDU_RX_START;
            // Neither the HT cores' host aggregation nor PIO here.
            let ok = dev.fw_layout.ampdu;
            if ok && !rx {
                if let Some(i) = si {
                    dev.sta_info[i].ampdu_bar[tid] = AmpduBar::ZERO;
                }
            }
            if !ok {
                return -EOPNOTSUPP;
            }
            if rx {
                return 0;
            }
            IEEE80211_AMPDU_TX_START_IMMEDIATE
        }
        IEEE80211_AMPDU_TX_OPERATIONAL => {
            if let Some(i) = si {
                let sta = &mut dev.sta_info[i];
                sta.ampdu_win[tid] = core::cmp::min(p.buf_size, u8::MAX as u16) as u8;
                sta.ampdu_exp = b43_sta_ampdu_exp(p);
                sta.ampdu_density = p.ht_ampdu_density;
            }
            b43_dma_ac_epoch_invalidate(dev);
            0
        }
        IEEE80211_AMPDU_TX_STOP_CONT | IEEE80211_AMPDU_TX_STOP_FLUSH | IEEE80211_AMPDU_TX_STOP_FLUSH_CONT => {
            // Queued and retried members continue as ordinary MPDUs.
            if let Some(i) = si {
                dev.sta_info[i].ampdu_win[tid] = 0;
            }
            b43_dma_ac_epoch_invalidate(dev);
            0
        }
        IEEE80211_AMPDU_RX_STOP => 0,
        _ => -EOPNOTSUPP,
    }
}

/// C: main.c:7740 — whether every frame from mac80211 has got its TX
/// status (the glue checks its own queue).
pub fn b43_tx_flushed(dev: &mut Dev) -> bool {
    b43_status(dev) < B43_STAT_STARTED || b43_dma_tx_empty(dev)
}
