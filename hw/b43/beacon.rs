// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `beacon.c`: the microcode's two beacon templates. The
//! further APs' beacons (`b43_mbss_beacons()`) are mac80211's and the TX
//! queues', left to the Linux glue.


use super::*;
use super::xmit::{b43_generate_plcp_hdr, b43_legacy_phy_ctl1};

/// `IS_ENABLED(CONFIG_B43_NEXT_CSA)`: off unless built with B43_NEXT_CSA=y.
const CONFIG_B43_NEXT_CSA: bool = false;
/// `offsetof(struct ieee80211_mgmt, u.beacon.variable)`
const BEACON_VARIABLE_OFF: u32 = 24 + 8 + 2 + 2;
/// `WLAN_EID_TIM`
const WLAN_EID_TIM: u8 = 5;

/// C: beacon.c:32 — the modes in which the first interface beacons.
pub fn b43_beacon_mode(wl: &mut Dev) -> bool {
    b43_is_mode(wl, NL80211_IFTYPE_AP) || b43_is_mode(wl, NL80211_IFTYPE_MESH_POINT) || b43_is_mode(wl, NL80211_IFTYPE_ADHOC)
}

/// C: beacon.c:39
pub fn b43_beaconing(wl: &mut Dev) -> bool {
    wl.vif.present && wl.vif.enable_beacon
}

/// `b43_mbss_beacons`: the further APs' beacons at the primary's TBTT.
// glue: wholly mac80211's and the TX queues': unless the voice queue is
// stopped or holds 2 * B43_MBSS_MAX frames, each wl->mbss_vif[] with
// enable_beacon gets ieee80211_beacon_get() (a finished CSA countdown:
// ieee80211_csa_finish() instead), the first frame got reads the TSF
// (b43_tsf_read()) into the timestamps, and the frames go out on the voice
// queue behind their held multicast.
fn b43_mbss_beacons(_dev: &mut Dev) {}

/// C: beacon.c:139 — byte `i` of a template: a `hdr_len` header with the
/// PLCP at `plcp_off`, then the frame.
pub fn b43_tpl_byte(hdr_len: u8, plcp_off: u8, plcp: &PlcpHdr4, data: &[u8], size: u16, i: u32) -> u8 {
    if i >= hdr_len as u32 {
        let j = i - hdr_len as u32;
        return if j < size as u32 { data.get(j as usize).copied().unwrap_or(0) } else { 0 };
    }
    if i >= plcp_off as u32 && i - (plcp_off as u32) < plcp.raw.len() as u32 {
        return plcp.raw[(i - plcp_off as u32) as usize];
    }
    0
}

/// C: beacon.c:150
pub fn b43_write_template_common(dev: &mut Dev, data: &[u8], size: u16, ram_offset: u16, shm_size_offset: u16, rate: u8) {
    // The microcode 784's layout has the templates.
    let tpl = match dev.fw_layout.tpl {
        Some(tpl) => tpl,
        None => return,
    };
    let plcp_off = if b43_is_cck_rate(rate as i32) { tpl.plcp_off_cck } else { tpl.plcp_off };
    let total: u32 = tpl.hdr_len as u32 + size as u32;
    let mut seq = RamSeq { next: u16::MAX, swap: false };
    let in_sequence = b43_ram_in_sequence(dev);
    let mut plcp = PlcpHdr4::default();

    if in_sequence {
        seq.swap = b43_read32(dev, B43_MMIO_MACCTL) & B43_MACCTL_BE != 0;
    }

    plcp.raw = [0; 4];
    b43_generate_plcp_hdr(&mut plcp, size.wrapping_add(FCS_LEN as u16), rate);

    let mut i: u32 = 0;
    while i < total {
        let mut tmp: u32 = 0;

        for b in 0..4u32 {
            tmp |= (b43_tpl_byte(tpl.hdr_len, plcp_off, &plcp, data, size, i + b) as u32) << (8 * b);
        }
        let s = if in_sequence { Some(&mut seq) } else { None };
        b43_tpl_write(dev, s, ram_offset.wrapping_add(i as u16), tmp);
        i += 4;
    }
    b43_shm_write16(dev, B43_SHM_SHARED, shm_size_offset, total as u16);
}

/// `b43_ht_txcore` (main.c): the HT microcode's TX core table word of
/// `nsts` streams.
fn b43_ht_txcore(dev: &Dev, nsts: u32) -> u16 {
    let cores = dev.txchain.count_ones();
    let mut exp: u16 = 0;

    if nsts > cores {
        return 0;
    }
    if cores == 2 && nsts == 1 {
        exp = 1;
    } else if cores == 3 && nsts < 3 {
        exp = (nsts + 1) as u16;
    }
    (exp << 8) | dev.txchain as u16
}

/// C: beacon.c:181 — the beacon's PHY control words where the microcode
/// keeps them in SHM.
pub fn b43_write_beacon_phytxctl(dev: &mut Dev, rate: u16) {
    let mut ctl = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL);
    // We can't send beacons with short preamble. Would get PHY errors.
    ctl &= !(B43_TXH_PHY_SHORTPRMBL as u16);
    ctl &= !(B43_TXH_PHY_ANT as u16);
    ctl &= !(B43_TXH_PHY_ENC as u16);
    ctl |= b43_antenna_to_phyctl(dev, B43_ANTENNA_DEFAULT);
    // LCN-PHY: the beacon goes on the TX chain mask.
    if dev.phy.r#type as u32 == B43_PHYTYPE_LCN {
        ctl &= !(B43_TXH_PHY_ANT as u16);
        ctl |= field_prep(B43_TXH_PHY_ANT, dev.txchain as u32) as u16;
    }
    if b43_is_cck_rate(rate as i32) {
        ctl |= B43_TXH_PHY_ENC_CCK as u16;
    } else {
        ctl |= B43_TXH_PHY_ENC_OFDM as u16;
    }
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL, ctl);

    // Word 1 in EXTNPHYCTL: the whole word on the HT and LCN40, the 20 MHz
    // half of a 40 MHz channel on the N.
    if dev.phy.r#type as u32 == B43_PHYTYPE_HT || dev.phy.r#type as u32 == B43_PHYTYPE_LCN40 {
        let v = b43_legacy_phy_ctl1(dev, rate as u8) | (b43_ht_txcore(dev, 1) & 0x1F00) << 2;
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_EXTNPHYCTL, v);
    } else if dev.phy.r#type as u32 == B43_PHYTYPE_N {
        let mut ctl1 = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_EXTNPHYCTL);
        ctl1 &= !(B43_TXH_PHY1_BW as u16);
        if b43_is_40mhz(dev)
            && dev.phy.chandef_set
            && dev.conf.chandef.chan.center_freq as u32 > dev.conf.chandef.center_freq1
        {
            ctl1 |= B43_TXH_PHY1_BW_20U as u16;
        } else {
            ctl1 |= B43_TXH_PHY1_BW_20 as u16;
        }
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_EXTNPHYCTL, ctl1);
    }
}

/// C: beacon.c:246 — the AC's beacon encoding, and the PHY's power offset.
pub fn b43_write_beacon_phytxctl_ac(dev: &mut Dev, rate: u16) {
    let mut ctl = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC);
    ctl &= !(B43_TXH_PHY_ENC as u16);
    ctl |= if b43_is_cck_rate(rate as i32) { B43_TXH_PHY_ENC_CCK as u16 } else { B43_TXH_PHY_ENC_OFDM as u16 };
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC, ctl);
    // ops->beacon_rate_set
    b43_phy_ac_op_beacon_rate_set(dev, b43_is_cck_rate(rate as i32));
}

fn byte_at(b: &[u8], i: u32) -> Option<u8> {
    b.get(i as usize).copied()
}

/// `b43_write_beacon_template`: `wl->current_beacon`, which C clones under
/// beacon_lock, from `dev.current_beacon`.
fn b43_write_beacon_template(dev: &mut Dev, ram_offset: u16, shm_size_offset: u16) {
    let tpl = match dev.fw_layout.tpl {
        Some(tpl) => tpl,
        None => return,
    };
    let mut tim_found = false;

    if !dev.current_beacon.present {
        hw_dbg!("Could not upload beacon. Failed to clone beacon skb.");
        return;
    }
    let rate = dev.current_beacon.rate;
    let bcn: [u8; B43_BEACON_MAX] = dev.current_beacon.data;
    let len: u32 = core::cmp::min(
        dev.current_beacon.len as u32,
        (tpl.bcn_size as u32).wrapping_sub(tpl.hdr_len as u32),
    );

    b43_write_template_common(dev, &bcn, len as u16, ram_offset, shm_size_offset, rate);

    if dev.fw_layout.phytxctl_shm {
        b43_write_beacon_phytxctl(dev, rate as u16);
    } else {
        b43_write_beacon_phytxctl_ac(dev, rate as u16);
    }

    // Find the position of the TIM and the DTIM_period value and write them
    // to SHM.
    let ie = &bcn[..];
    let variable_len: u32 = len.wrapping_sub(BEACON_VARIABLE_OFF);
    let mut i: u32 = 0;
    while i < variable_len.wrapping_sub(2) {
        let (ie_id, ie_len) = match (
            byte_at(ie, BEACON_VARIABLE_OFF + i),
            byte_at(ie, BEACON_VARIABLE_OFF + i + 1),
        ) {
            (Some(id), Some(l)) => (id, l),
            _ => break,
        };
        if ie_id == WLAN_EID_TIM {
            // This is the TIM Information Element

            // Check whether the ie_len is in the beacon data range.
            if variable_len < (ie_len as u32).wrapping_add(2).wrapping_add(i) {
                break;
            }
            // A valid TIM is at least 4 bytes long.
            if ie_len < 4 {
                break;
            }
            tim_found = true;

            let mut tim_position: u16 = tpl.hdr_len as u16;
            tim_position = tim_position.wrapping_add(BEACON_VARIABLE_OFF as u16);
            tim_position = tim_position.wrapping_add(i as u16);

            let dtim_period = byte_at(ie, BEACON_VARIABLE_OFF + i + 3).unwrap_or(0) as u16;

            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_TIMBPOS, tim_position);
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_DTIMPER, dtim_period);
            break;
        }
        i = i.wrapping_add(ie_len as u32 + 2);
    }
    if !tim_found {
        // The ucode modifies the TIM behind the beacon (e.g. mesh networking).
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_TIMBPOS, len.wrapping_add(tpl.hdr_len as u32) as u16);
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_DTIMPER, 0);
    }
    hw_dbg!("Updated beacon template at 0x{:x}\n", ram_offset);
}

/// `b43_upload_beacon0`
fn b43_upload_beacon0(dev: &mut Dev) {
    if dev.beacon0_uploaded {
        return;
    }
    let base = match dev.fw_layout.tpl {
        Some(tpl) => tpl.bcn_base[0],
        None => return,
    };
    b43_write_beacon_template(dev, base, B43_SHM_SH_BTL0);
    dev.beacon0_uploaded = true;
}

/// `b43_upload_beacon1`
fn b43_upload_beacon1(dev: &mut Dev) {
    if dev.beacon1_uploaded {
        return;
    }
    let base = match dev.fw_layout.tpl {
        Some(tpl) => tpl.bcn_base[1],
        None => return,
    };
    b43_write_beacon_template(dev, base, B43_SHM_SH_BTL1);
    dev.beacon1_uploaded = true;
}

/// C: beacon.c:370 — B43_IRQ_BEACON: a template is free for the next beacon.
pub fn b43_beacon_irq(dev: &mut Dev) {
    if !b43_beacon_mode(dev) {
        return;
    }

    // This is the bottom half of the asynchronous beacon update.

    // Ignore interrupt in the future.
    dev.irq_mask &= !B43_IRQ_BEACON;

    let mut cmd = b43_read32(dev, B43_MMIO_MACCMD);
    let beacon0_valid = cmd & B43_MACCMD_BEACON0_VALID;
    let beacon1_valid = cmd & B43_MACCMD_BEACON1_VALID;

    // Schedule interrupt manually, if busy.
    if beacon0_valid != 0 && beacon1_valid != 0 {
        b43_write32(dev, B43_MMIO_GEN_IRQ_REASON, B43_IRQ_BEACON);
        dev.irq_mask |= B43_IRQ_BEACON;
        return;
    }

    if dev.beacon_templates_virgin {
        // Never uploaded a beacon: upload both, but only mark one valid.
        dev.beacon_templates_virgin = false;
        b43_upload_beacon0(dev);
        b43_upload_beacon1(dev);
        cmd = b43_read32(dev, B43_MMIO_MACCMD);
        cmd |= B43_MACCMD_BEACON0_VALID;
        b43_write32(dev, B43_MMIO_MACCMD, cmd);
    } else if beacon0_valid == 0 {
        b43_upload_beacon0(dev);
        cmd = b43_read32(dev, B43_MMIO_MACCMD);
        cmd |= B43_MACCMD_BEACON0_VALID;
        b43_write32(dev, B43_MMIO_MACCMD, cmd);
    } else if beacon1_valid == 0 {
        b43_upload_beacon1(dev);
        cmd = b43_read32(dev, B43_MMIO_MACCMD);
        cmd |= B43_MACCMD_BEACON1_VALID;
        b43_write32(dev, B43_MMIO_MACCMD, cmd);
    }
}

/// `b43_do_beacon_update_trigger_work`: the beacon update now, or at the IRQ.
// glue: the work runs this with wl->mutex and, off SDIO, wl->hardirq_lock
// held, on a device at B43_STAT_INITIALIZED or up.
pub fn b43_do_beacon_update_trigger_work(dev: &mut Dev) {
    let old_irq_mask = dev.irq_mask;

    // update beacon right away or defer to irq
    b43_beacon_irq(dev);
    if old_irq_mask != dev.irq_mask {
        // The handler updated the IRQ mask.
        warn_on(dev.irq_mask == 0);
        if b43_read32(dev, B43_MMIO_GEN_IRQ_MASK) != 0 {
            b43_write32(dev, B43_MMIO_GEN_IRQ_MASK, dev.irq_mask);
        }
        // Else the IRQ thread is scheduled and writes the mask itself.
    }
}

/// `b43_beacon_update`: a new beacon from mac80211, its content or its TIM.
// glue: `beacon` is ieee80211_beacon_get(wl->hw, wl->vif, 0)'s frame (the
// glue does not call this without one) and `rate` its
// ieee80211_get_tx_rate()->hw_value; the glue frees the old skb and queues
// beacon_update_trigger when `dev.beacon_update_pending` is set.
pub fn b43_beacon_update(dev: &mut Dev, beacon: &[u8], rate: u8) {
    if !b43_beacon_mode(dev) {
        return;
    }
    let n = core::cmp::min(beacon.len(), B43_BEACON_MAX);
    dev.current_beacon.data[..n].copy_from_slice(&beacon[..n]);
    dev.current_beacon.len = n as u16;
    dev.current_beacon.rate = rate;
    dev.current_beacon.present = true;
    dev.beacon0_uploaded = false;
    dev.beacon1_uploaded = false;
    dev.beacon_update_pending = true;
}

/// C: beacon.c:483 — the beacon interval in TU; 0 leaves it as it is.
pub fn b43_beacon_set_interval(dev: &mut Dev, beacon_int: u16) {
    if !b43_beacon_mode(dev) || beacon_int == 0 {
        return;
    }

    b43_time_lock(dev);
    if dev.core_rev >= 3 {
        b43_write32(dev, B43_MMIO_TSF_CFP_REP, (beacon_int as u32) << 16);
        b43_write32(dev, B43_MMIO_TSF_CFP_START, (beacon_int as u32) << 10);
    } else {
        b43_write16(dev, 0x606, beacon_int >> 6);
        b43_write16(dev, 0x610, beacon_int);
    }
    b43_time_unlock(dev);
    hw_dbg!("Set beacon interval to {}\n", beacon_int);
}

/// C: beacon.c:506 — a channel switch on the hardware-beaconed AP.
// glue: with CONFIG_B43_NEXT_CSA, on vif->bss_conf.csa_active:
// ieee80211_csa_finish() once ieee80211_beacon_cntdwn_is_complete(), else
// b43_beacon_update().
pub fn b43_beacon_csa_tbtt(wl: &mut Dev) {
    if !CONFIG_B43_NEXT_CSA || !wl.vif.present {
        return;
    }
}

/// C: beacon.c:520 — B43_IRQ_TBTT_INDI: true when the TBTT was an AP's.
pub fn b43_beacon_tbtt(dev: &mut Dev) -> bool {
    if !b43_is_mode(dev, NL80211_IFTYPE_AP) {
        return false;
    }
    b43_beacon_csa_tbtt(dev);
    b43_mbss_beacons(dev);
    true
}

/// C: beacon.c:529
// glue: spin_lock_init(&wl->beacon_lock) and INIT_WORK(&wl->beacon_update_trigger).
pub fn b43_beacon_init(_wl: &mut Dev) {}

/// C: beacon.c:536 — both templates need an upload before the first beacon.
pub fn b43_beacon_reset(wl: &mut Dev) {
    wl.beacon0_uploaded = false;
    wl.beacon1_uploaded = false;
    wl.beacon_templates_virgin = true;
}

/// C: beacon.c:543
// glue: cancel_work_sync(&wl->beacon_update_trigger).
pub fn b43_beacon_stop(wl: &mut Dev) {
    wl.beacon_update_pending = false;
}

/// C: beacon.c:548
// glue: dev_kfree_skb_any(wl->current_beacon).
pub fn b43_beacon_release(wl: &mut Dev) {
    if wl.current_beacon.present {
        wl.current_beacon.present = false;
        wl.current_beacon.len = 0;
    }
}
