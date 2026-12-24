// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 5598-7463).


use super::*;

/// Saved by tempsense_radio_setup(), restored by tempsense_radio_restore().
pub static B43_PHY_AC_TEMPSENSE_RADIO_REGS: [u16; 7] = [0x016e, 0x000e, 0x0161, 0x0017, 0x015f, 0x0024, 0x0025];

/// `struct b43_ac_b2j_op`: a non-zero `mask_bits` is a maskset, zero a raw
/// write.
#[derive(Clone, Copy, Debug)]
pub struct AcB2jOp {
    pub reg_off: u16,
    pub mask_bits: u16,
    pub val: u16,
    pub bw_step: u16,
    pub from: u8,
}

/// The anonymous `B2J_*` enum.
pub const B2J_LIT: u8 = 0;
pub const B2J_73A_07: u8 = 1;
pub const B2J_739_7E: u8 = 2;
pub const B2J_73A_08: u8 = 3;
pub const B2J_73A_60: u8 = 4;
pub const B2J_SITE: u8 = 5;
pub const B2J_LPF: u8 = 6;

pub static B43_PHY_AC_B2J_OPS: [AcB2jOp; 56] = [
    AcB2jOp { reg_off: 0x0728, mask_bits: 0x0002, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0720, mask_bits: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0040, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0080, val: 0x0080, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0080, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0020, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x2000, val: 0x2000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0xe000, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0800, val: 0x0800, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0800, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0400, val: 0x0400, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0400, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x4000, val: 0x4000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0728, mask_bits: 0x3800, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x1000, val: 0x1000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x1000, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0720, mask_bits: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0728, mask_bits: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0720, mask_bits: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0728, mask_bits: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0720, mask_bits: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0728, mask_bits: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0721, mask_bits: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0729, mask_bits: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0727, mask_bits: 0x0004, val: 0x0004, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073c, mask_bits: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0724, mask_bits: 0x0000, val: 0x03ff, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0736, mask_bits: 0x0000, val: 0x0000, bw_step: 0, from: B2J_SITE },
    AcB2jOp { reg_off: 0x073a, mask_bits: 0x0007, val: 0x0000, bw_step: 0, from: B2J_73A_07 },
    AcB2jOp { reg_off: 0x0725, mask_bits: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0739, mask_bits: 0x007e, val: 0x0000, bw_step: 0, from: B2J_739_7E },
    AcB2jOp { reg_off: 0x0725, mask_bits: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073a, mask_bits: 0x0008, val: 0x0000, bw_step: 0, from: B2J_73A_08 },
    AcB2jOp { reg_off: 0x0725, mask_bits: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073a, mask_bits: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0725, mask_bits: 0x0080, val: 0x0080, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073a, mask_bits: 0x0060, val: 0x0000, bw_step: 0, from: B2J_73A_60 },
    AcB2jOp { reg_off: 0x0725, mask_bits: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0008, val: 0x0008, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0800, val: 0x0800, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0735, mask_bits: 0x0700, val: 0x0300, bw_step: 0x0100, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0735, mask_bits: 0x3800, val: 0x1800, bw_step: 0x0800, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0738, mask_bits: 0x0007, val: 0x0003, bw_step: 1, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0735, mask_bits: 0x0001, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0735, mask_bits: 0x4000, val: 0x0000, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0723, mask_bits: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0735, mask_bits: 0x001e, val: 0x0008, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0727, mask_bits: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073c, mask_bits: 0x000e, val: 0x0004, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x0727, mask_bits: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
    AcB2jOp { reg_off: 0x073c, mask_bits: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
];

pub static B43_PHY_AC_CHAIN_RANGE_REGS: [u16; 7] = [0x001a, 0x001b, 0x001c, 0x001e, 0x001f, 0x0024, 0x0170];

/// C: phy_ac.c:5598
pub fn b43_phy_ac_crs_min_pwr(dev: &mut Dev, idx: u32, cold: bool) -> u8 {
    let mut crs = B43_PHY_AC_CRS_LADDER[b43_ppr_bw(dev.phy.ac.cal_width) as usize][idx as usize];

    if cold || dev.phy.rev <= 1 {
        crs = crs.wrapping_add(4); /* cold bump */
    }

    crs
}

/// C: phy_ac.c:5622
/// The 0x0910-0x0913 bank: each other chain's CRS threshold offset from
/// chain 0's.
pub fn b43_phy_ac_prog_bank_0910(dev: &mut Dev) {
    let row: &'static [u8; 15] = &B43_PHY_AC_CRS_LADDER[b43_ppr_bw(dev.phy.ac.cal_width) as usize];
    let ref_ = row[b43_phy_ac_crs_index(dev, 0) as usize] as u32;
    let others: u64 = dev.phy.ac.coremask & !(1u64 << 0);

    for core in set_bits(others, dev.phy.ac.num_cores as u32) {
        let base = (0x0710 + core * 0x200) as u16;
        let off: i16 = row[b43_phy_ac_crs_index(dev, core) as usize] as i16 - ref_ as i16;
        let hi = (((off as i32) & 0xff) << 8) as u16;
        let lo = ((off as i32) & 0xff) as u16;
        b43_phy_maskset(dev, base + 0, !0xff00, hi);
        b43_phy_maskset(dev, base + 0, !0x00ff, lo);
        b43_phy_maskset(dev, base + 2, !0xff00, hi);
        b43_phy_maskset(dev, base + 2, !0x00ff, lo);
        b43_phy_maskset(dev, base + 1, !0x00ff, lo);
        b43_phy_maskset(dev, base + 1, !0xff00, hi);
        b43_phy_maskset(dev, base + 3, !0x00ff, lo);
        b43_phy_maskset(dev, base + 3, !0xff00, hi);
    }
}

/// C: phy_ac.c:5653
pub fn b43_phy_ac_crs_write(dev: &mut Dev, idx: u32, cold: bool, bank: bool) {
    let crs = b43_phy_ac_crs_min_pwr(dev, idx, cold);

    b43_phy_ac_crs_regs_write(dev, crs as u16);
    if bank {
        b43_phy_ac_prog_bank_0910(dev);
        b43_phy_ac_crs_note_prog(dev, idx);
    } else {
        dev.phy.ac.crs_prog[0] = idx as u8;
    }
}

/// C: phy_ac.c:5670
pub fn b43_phy_ac_op_pwork_60sec(dev: &mut Dev) {
    let cold = dev.phy.ac.cal_cycles < 2;

    let idx = b43_phy_ac_crs_index(dev, 0);
    let crs = b43_phy_ac_crs_min_pwr(dev, idx, cold);

    if dev.phy.ac.cal_cycles < 2 {
        dev.phy.ac.cal_cycles += 1;
    }

    /* Only when the threshold changes. */
    if crs as u16 == dev.phy.ac.crs_low {
        return;
    }

    b43_phy_ac_crs_write(dev, idx, cold, false);
}

/// C: phy_ac.c:5716
pub fn b43_phy_ac_afe_gain_regs(dev: &mut Dev, gain_word: bool) {
    b43_phy_maskset(dev, 0x0070, !0xe000, 0xe000);
    if gain_word {
        for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
            b43_phy_maskset(dev, (0x0644 + c * 0x200) as u16, !0x007f, 0x0014);
        }
    }
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_maskset(dev, (0x0678 + c * 0x200) as u16, !0x0004, 0);
    }
}

/// C: phy_ac.c:5731
pub fn b43_phy_ac_afe_gain_regs_reemit(dev: &mut Dev) {
    let gain_word = dev.phy.ac.iqlo_saved;

    b43_phy_ac_afe_gain_regs(dev, gain_word);
}

/// C: phy_ac.c:5753
pub fn b43_phy_ac_chanspec_tail(dev: &mut Dev) {
    static POST_BW1F_RAW: [(u16, u16); 10] = [
        (0x00ec, 0x0b54), (0x00ed, 0x0290), (0x00ee, 0x0004),
        (0x00ef, 0x0a40), (0x00f0, 0x0290), (0x00f1, 0x0005),
        (0x00f2, 0x0a06), (0x00f3, 0x0240), (0x00f4, 0x0005),
        (0x00f5, 0x0080),
    ];
    static FIRST_IDX: [u8; 3] = [4, 6, 7];
    let mut gain: u16 = 0x00bf;
    let crs_idx: u32;

    if b43_current_band(dev) != NL80211_BAND_5GHZ {
        gain = 0x00ff;
    } else if dev.conf.chandef.width == NL80211_CHAN_WIDTH_80 {
        gain = 0x0100;
    }

    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP != 0
        || dev.phy.ac.cal_width != NL80211_CHAN_WIDTH_20
    {
        crs_idx = FIRST_IDX[b43_ppr_bw(dev.phy.ac.cal_width) as usize] as u32;
    } else {
        crs_idx = b43_phy_ac_crs_index(dev, 0);
    }

    if dev.phy.ac.cal_width != NL80211_CHAN_WIDTH_80 {
        b43_phy_maskset(dev, 0x0164, !0x0010, 0x0000);
    }
    b43_phy_maskset(dev, 0x030f, !0xc000, 0x0000);

    b43_phy_write(dev, 0x031c, gain);
    b43_phy_write(dev, 0x031d, gain);
    b43_phy_write(dev, 0x031e, gain);
    b43_phy_write(dev, 0x031f, gain);

    b43_phy_ac_crs_write(dev, crs_idx, true, true);

    b43_phy_mask(dev, 0x03a9, !0x0040);
    b43_phy_maskset(dev, 0x03a9, !0x0800, 0x0000);

    for i in 0..POST_BW1F_RAW.len() {
        b43_phy_write(dev, POST_BW1F_RAW[i].0, POST_BW1F_RAW[i].1);
    }
}

/// C: phy_ac.c:5838
/// Seed for one chain's RX gain LUT (tables 0x44/0x45 + 0x20 * core).
pub fn b43_phy_ac_rxgain_init(dev: &mut Dev, core: u32) {
    static FILL_07: [u16; 10] = [7, 7, 7, 7, 7, 7, 7, 7, 7, 7];
    static FILL_03: [u16; 10] = [3, 3, 3, 3, 3, 3, 3, 3, 3, 3];
    static FILL_02: [u16; 10] = [2, 2, 2, 2, 2, 2, 2, 2, 2, 2];
    let band_2g = b43_current_band(dev) == NL80211_BAND_2GHZ;
    let rxgains: SpromRxgains = b43_phy_ac_rxgains(dev, core);
    let ps = (core * 0x0200) as u16;
    let ta = (0x0044 + core * 0x0020) as u16;
    let tb = (0x0045 + core * 0x0020) as u16;
    let gainctx = ((((rxgains.triso[core as usize] as i32) + 4) << 1) + 2) as u16;
    let hdr_val = (((rxgains.elnagain[core as usize] as i32) + 3) << 1) as u16;
    let lna1_idx: u16 = FILL_02[0];
    let hdr_arr: [u16; 2] = [hdr_val, hdr_val];

    let v = b43_phy_read_log(dev, 0x073e + ps) & !0x04c0;
    b43_phy_write(dev, 0x073e + ps, v);
    b43_phy_maskset(dev, 0x06f9 + ps, !0x7f00, (((gainctx as i32) << 8) & 0x7f00) as u16);
    b43_phy_maskset(dev, 0x06f9 + ps, !0x007f, lna1_idx & 0x007f);

    b43_actab_write_bulk(dev, ta, 0x0000, 16, 2, &hdr_arr);
    b43_phy_write(dev, 0x173b, if band_2g { 0x0018 } else { 0x002c });
    b43_phy_write(dev, 0x1726, 0x000c);
    b43_actab_write_bulk(dev, ta, 0x0020, 16, FILL_07.len(), if band_2g { &FILL_03 } else { &FILL_07 });
    b43_actab_write_bulk(dev, tb, 0x0020, 16, FILL_02.len(), &FILL_02);
}

/// C: phy_ac.c:5880
pub fn b43_phy_ac_chan_has_radar_duty(dev: &mut Dev) -> bool {
    dev.conf.chandef.chan.flags & IEEE80211_CHAN_RADAR != 0
}

/// C: phy_ac.c:5902
pub fn b43_phy_ac_may_calibrate_tx(dev: &mut Dev) -> bool {
    if !b43_phy_ac_chan_has_radar_duty(dev) {
        return true;
    }
    !dev.phy.ac.cac_pending
}

/// C: phy_ac.c:5914
/// Calibration-statistics readback; the reporting itself is not built in.
pub fn b43_phy_ac_cal_readback(dev: &mut Dev) {
    if !b43_cal_on(dev) {
        return;
    }
}

/// C: phy_ac.c:5934
/// TX power statistics report; the reporting itself is not built in.
pub fn b43_phy_ac_pwr_report(dev: &mut Dev) {
    if !b43_cal_on(dev) {
        return;
    }
}

/// C: phy_ac.c:6033
/// op_channel_calibrate() with cac_done, entered with the MAC suspended.
pub fn b43_phy_ac_bss_up(dev: &mut Dev) {
    if !dev.phy.ac.cac_pending {
        b43_mac_enable(dev);
        return;
    }

    dev.phy.ac.cac_pending = false;

    if b43_phy_ac_cal_reads_temp(dev) {
        b43_phy_ac_tempsense(dev);
    }
    b43_mac_enable(dev);

    if !b43_phy_ac_calibrate(dev) {
        return;
    }

    dev.phy.ac.crs_update_pending = true;
}

/// C: phy_ac.c:6075
pub fn b43_phy_ac_post_switch_calibrations(dev: &mut Dev) {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_RX_WAITED,
        B43_PHY_AC_STATE_CCA_RESET,
        b"b43_phy_ac_post_switch_calibrations",
    ) {
        return;
    }

    if !b43_phy_ac_may_calibrate_tx(dev) {
        b43_phy_ac_post_bringup_tail(dev);
        return;
    }

    if !b43_phy_ac_calibrate(dev) {
        return;
    }
    b43_phy_ac_post_bringup_tail(dev);
}

/// C: phy_ac.c:6129
/// The TX power adjust that follows a channel switch.
pub fn b43_phy_ac_txpwr_adjust(dev: &mut Dev) {
    if b43_phy_ac_locale_20in_ceiling(&mut dev.phy.ac) != 0 {
        dev.phy.ac.txpwr_pass2 = true;
        b43_phy_ac_txpwr_recalc(dev);
    }

    b43_phy_ac_bss_cc_update(dev, B43_PHY_AC_CHAIN_TXPWR);
    let beacpwroff = b43_phy_ac_beacon_phyctl1(dev, B43_PHY_AC_CHAIN_TXPWR);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPWROFF_AC, beacpwroff);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x00d0, 0x0000);

    b43_phy_ac_chainmask_block(dev, B43_PHY_AC_CHAIN_TXPWR);
    b43_phy_ac_prb_rsp_rate_po(dev, B43_PHY_AC_CHAIN_TXPWR);
    let gate = b43_phy_ac_tbl_write_lock(dev);

    let freq = (5000 + 5 * dev.phy.ac.cal_channel as u32) as u16;
    b43_phy_ac_txpwrctrl_setup(dev, freq);

    b43_phy_ac_tbl_write_unlock(dev, gate);
    let gain_word = dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP == 0;
    b43_phy_ac_afe_gain_regs(dev, gain_word);

    if dev.phy.ac.txpwr_pass2 {
        dev.phy.ac.txpwr_pass2 = false;
        b43_phy_ac_txpwr_recalc(dev);
    }
    b43_phy_ac_pwr_report(dev);
}

/// C: phy_ac.c:6190
pub fn b43_phy_ac_tempsense_radio_setup(dev: &mut Dev, core: u8) {
    let s = (core as u32 * 0x200) as u16;

    for i in 0..B43_PHY_AC_TEMPSENSE_RADIO_REGS.len() {
        dev.phy.ac.tempsense_radio_saved[core as usize][i] =
            b43_radio_read(dev, B43_PHY_AC_TEMPSENSE_RADIO_REGS[i] + s);
    }

    b43_radio_maskset(dev, 0x0161 + s, !0x4000, 0x4000);
    b43_radio_maskset(dev, 0x000e + s, !0x0001, 0x0001);
    b43_radio_maskset(dev, 0x0161 + s, !0x1000, 0x1000);
    b43_radio_maskset(dev, 0x0017 + s, !0x0001, 0x0001);
    b43_radio_maskset(dev, 0x0017 + s, !0x0002, 0x0000);
    b43_radio_maskset(dev, 0x015f + s, !0x2000, 0x2000);
    b43_radio_maskset(dev, 0x0025 + s, !0x03ff, 0x0091);
    b43_radio_maskset(dev, 0x015f + s, !0x4000, 0x4000);
    b43_radio_maskset(dev, 0x0024 + s, !0x0700, 0x0300);
}

/// C: phy_ac.c:6212
pub fn b43_phy_ac_tempsense_radio_restore(dev: &mut Dev, core: u8) {
    let s = (core as u32 * 0x200) as u16;

    for i in 0..B43_PHY_AC_TEMPSENSE_RADIO_REGS.len() {
        let v = dev.phy.ac.tempsense_radio_saved[core as usize][i];
        b43_radio_write(dev, B43_PHY_AC_TEMPSENSE_RADIO_REGS[i] + s, v);
    }
}

/// C: phy_ac.c:6231
/// One chain's temperature measurement: four steps of eight reads of 0x0013.
pub fn b43_phy_ac_tempsense_chain(dev: &mut Dev, core: u8) {
    /* { bit1, bit2 } */
    static STEP: [(u16, u16); 4] = [
        (0x0002, 0x0000),
        (0x0000, 0x0000),
        (0x0002, 0x0004),
        (0x0000, 0x0004),
    ];
    let s = (core as u32 * 0x200) as u16;

    let r0393 = b43_phy_read(dev, 0x0393);
    b43_phy_write(dev, 0x0394, 0x0110 | core as u16);
    b43_phy_write(dev, 0x0393, r0393 | 0x8000);

    for k in 0..STEP.len() {
        b43_radio_maskset(dev, 0x016e + s, !0x0002, 0x0002);
        b43_radio_maskset(dev, 0x000e + s, !0x0002, STEP[k].0);
        b43_radio_maskset(dev, 0x016e + s, !0x0001, 0x0001);
        b43_radio_maskset(dev, 0x000e + s, !0x0004, STEP[k].1);
        udelay(dev, 10);
        for i in 0..8 {
            dev.phy.ac.tempsense_samples[core as usize][k][i] = b43_phy_read_log(dev, 0x0013);
        }
    }
}

/// C: phy_ac.c:6283
/// Temperature sense on every wired chain, the chains' state put back after.
pub fn b43_phy_ac_tempsense(dev: &mut Dev) {
    let mut ctl = PhyAcMeasCtl::default();

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_RX_WAITED | B43_PHY_AC_STATE_RX_OFDM,
        B43_PHY_AC_STATE_RX_CCK
            | B43_PHY_AC_STATE_CLIP_ALL_DIS
            | B43_PHY_AC_STATE_CCA_RESET
            | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_tempsense",
    ) {
        return;
    }

    let gate = b43_phy_read(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0040, 0);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0080, 0);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0100, 0);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_ac_rx_gain_regs_program(dev, c);
    }
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_ac_tempsense_radio_setup(dev, c as u8);
    }

    let gate_meas = b43_phy_read(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
    b43_phy_ac_meas_ctl_save(dev, &mut ctl);
    b43_phy_ac_rxgain_perchan_tail(dev);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_ac_tempsense_chain(dev, c as u8);
    }

    b43_phy_write(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, gate);
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        let s = (c * 0x200) as u16;

        for i in 0..B43_PHY_AC_RXGAIN_REGS.len() {
            let v = dev.phy.ac.rxgain_saved[c as usize][i];
            b43_phy_write(dev, B43_PHY_AC_RXGAIN_REGS[i] + s, v);
        }
    }
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_ac_tempsense_radio_restore(dev, c as u8);
    }

    b43_phy_ac_tbl_write_gate(dev, true);
    b43_phy_ac_meas_ctl_restore(dev, &ctl);
    b43_phy_ac_tbl_write_unlock(dev, gate_meas);
    b43_phy_ac_temp_update(dev);
}

/// C: phy_ac.c:6343
/// The temperature of the last reading, from the chains' sample means.
pub fn b43_phy_ac_temp_update(dev: &mut Dev) {
    let mut sum: i32 = 0;
    let mut n: i32 = 0;

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        let mut m: [i32; 4] = [0; 4];
        let smp = &dev.phy.ac.tempsense_samples[c as usize];

        for k in 0..4 {
            for i in 0..8 {
                m[k] += sign_extend32(smp[k][i] as u32, 11);
            }
        }
        sum += (m[1] - m[0]) + (m[3] - m[2]);
        n += 1;
    }
    if n == 0 {
        return;
    }
    /* sum is 16 times the signal per chain. */
    dev.phy.ac.temp = div_round_closest(sum, 16 * 15 * n) + 117;
    dev.phy.ac.temp_valid = true;
}

/// C: phy_ac.c:6377
pub fn b43_phy_ac_temp_delta(dev: &mut Dev) -> i32 {
    let d: u8 = dev.bus.sprom.phycal_tempdelta;

    if d > 64 {
        40
    } else {
        d as i32
    }
}

/// C: phy_ac.c:6385
pub fn b43_phy_ac_temp_cal_mark(ac: &mut PhyAc) {
    ac.temp_cal = ac.temp;
    ac.temp_cal_valid = ac.temp_valid;
}

/// C: phy_ac.c:6391
pub fn b43_phy_ac_temp_recal_due(dev: &mut Dev) -> bool {
    let delta = b43_phy_ac_temp_delta(dev);
    let ac = &dev.phy.ac;

    delta != 0 && ac.temp_valid && ac.temp_cal_valid && (ac.temp - ac.temp_cal).abs() >= delta
}

/// C: phy_ac.c:6414
pub fn b43_phy_ac_cal_reads_temp(dev: &mut Dev) -> bool {
    dev.bus.sprom.phycal_tempdelta != 0
}

/// C: phy_ac.c:6433
/// The calibrations that close a channel switch.
pub fn b43_phy_ac_op_channel_calibrate(dev: &mut Dev, cac_done: bool) {
    if cac_done {
        b43_phy_ac_bss_up(dev);
        return;
    }
    if dev.radar_arm {
        /* ieee80211_queue_delayed_work(&dev->phy.work, B43_RADAR_POLL_MS) */
        dev.phy_work_pending = true;
    }
    if b43_phy_ac_cal_reads_temp(dev) {
        b43_phy_ac_tempsense(dev);
    }
    b43_mac_enable(dev);
    b43_phy_ac_post_switch_calibrations(dev);
}

/// C: phy_ac.c:6467
/// Read the RF-chain inventory into ac.num_cores and ac.coremask.
pub fn b43_phy_ac_probe_cores(dev: &mut Dev) {
    let mut rx: u8 = 0;
    let mut tx: u8 = 0;

    if dev.phy.ac.num_cores != 0 {
        return;
    }

    dev.phy.ac.num_cores = (b43_phy_read(dev, 0x000b) & 0x07) as u8;
    if dev.phy.ac.num_cores as u16 > B43_PHY_AC_MAX_CORES {
        dev.phy.ac.num_cores = B43_PHY_AC_MAX_CORES as u8;
    }

    b43_board_chains(dev, &mut rx, &mut tx);
    dev.phy.ac.coremask = rx as u64;

    hw_dbg!(
        "phy-ac: num_cores={} coremask=0x{:x}\n",
        dev.phy.ac.num_cores,
        dev.phy.ac.coremask
    );
}

/// C: phy_ac.c:6500
/// Pre-op_init analog front end: pdet and the per-core RF front-end gates.
pub fn b43_phy_ac_pre_init_frontend(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;

    b43_phy_ac_set_pdet_on_reset(dev, false);

    for core in 0..num_cores {
        let stride = (core * 0x200) as u16;

        b43_phy_maskset(dev, 0x0729 + stride, !0x1000, 0x1000);
        b43_phy_maskset(dev, 0x0721 + stride, !0x1000, 0x1000);
        b43_radio_maskset(dev, 0x0033 + stride, !0xf000, 0x4000);
    }

    b43_phy_maskset(dev, 0x01b0, !0x8000, 0x8000);

    /* The stock driver reads PHY 0x0000 here, before the PMU regctl. */
    b43_phy_read_log(dev, 0x0000);
}

/// C: phy_ac.c:6526
pub fn b43_phy_ac_mhf_bringup_clears(dev: &mut Dev) {
    b43_mhf_maskset(dev, 0, !0x0010, 0);
    b43_mhf_maskset(dev, 1, !0x0100, 0);
    b43_mhf_maskset(dev, 2, !0x2000, 0);
    b43_mhf_maskset(dev, 1, !0x0200, 0);
    b43_mhf_maskset(dev, 2, !0x1504, 0);
    b43_mhf_maskset(dev, 2, !0x1000, 0);
    b43_mhf_maskset(dev, 4, !0x0006, 0);
}

/// C: phy_ac.c:6546
/// PHY attach/init entry (.init op).
pub fn b43_phy_ac_op_init(dev: &mut Dev) -> i32 {
    dev.phy.ac.tuned = false;
    /* The B43_BUS_BCMA check: the BCM4360 is always on BCMA. */

    if dev.chip_id != 0x4352 && dev.chip_id != 0x4360 {
        hw_err!(
            "AC-PHY: chip 0x{:04x} not in the implemented acphychipid dispatch {{0x4352,0x4360}}\n",
            dev.chip_id
        );
        return -EOPNOTSUPP;
    }

    {
        let pllctl3 = dev.bus.chipco_pll_read(bcma::BCMN_CC_PMU_PLL_CTL3);
        hw_dbg!("AC-PHY: PLLCTL3 = 0x{:08x} on op_init entry\n", pllctl3);
    }

    b43_phy_ac_probe_cores(dev);

    b43_phy_ac_pre_init_frontend(dev);

    if dev.chip_id == 0x4360 {
        dev.bus.chipco_regctl_maskset(0, !0x01f00000, 0x200000);
    } else {
        dev.bus.chipco_regctl_maskset(0, !0x01f00000, 0x100000);
    }

    dev.bus.chipco_gpio_control(0xffff, 0);

    b43_phy_ac_mode_init(dev);

    if dev.phy.do_full_init {
        b43_phy_ac_tables_init(dev);
    }

    b43_phy_ac_init_regs(dev);

    if dev.phy.do_full_init {
        dev.phy.ac.status_mask |= B43_PHY_AC_STATE_FIRST_BRINGUP;
    } else {
        dev.phy.ac.status_mask &= !B43_PHY_AC_STATE_FIRST_BRINGUP;
    }

    0
}

/// C: phy_ac.c:6639
/// Program the PHY analog front-end bank (0x1720-0x173e) for `mode`.
pub fn b43_phy_ac_enable_afe(dev: &mut Dev, mode: PhyAcAfeMode) {
    match mode {
        B43_PHY_AC_AFE_OFF => {
            b43_phy_write(dev, 0x173e, 0x0000);
            b43_phy_write(dev, 0x1739, 0x0000);
            b43_phy_write(dev, 0x173a, 0x0000);
            b43_phy_write(dev, 0x1725, 0x1fff);
            b43_phy_write(dev, 0x1729, 0x0000);
            b43_phy_write(dev, 0x1721, 0xffff);
            b43_phy_write(dev, 0x1728, 0x0000);
            b43_phy_write(dev, 0x1720, 0x03ff);
            dev.phy.ac.status_mask |= B43_PHY_AC_STATE_AFE_OFF;
        }
        B43_PHY_AC_AFE_ON => {
            b43_phy_write(dev, 0x1728, 0x0080);
            b43_phy_write(dev, 0x1720, 0x0180);
            b43_phy_write(dev, 0x1729, 0x0000);
            b43_phy_write(dev, 0x1721, 0x5000);
            dev.phy.ac.status_mask &= !B43_PHY_AC_STATE_AFE_OFF;
        }
        _ => {}
    }
}

/// C: phy_ac.c:6674
/// The analog arm: the AFE bank, the chan-select bit and 0x0417/0x0416.
pub fn b43_phy_ac_afe_arm(dev: &mut Dev, mode: PhyAcAfeMode, v417: u16, v416: u16) {
    b43_phy_ac_enable_afe(dev, mode);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x0002, 0);
    b43_phy_write(dev, 0x0417, v417);
    b43_phy_write(dev, 0x0416, v416);
}

/// C: phy_ac.c:6692
/// The PMU resource request of regctl 0 bit 1, tracked in the status mask.
pub fn b43_phy_ac_pmu_req(dev: &mut Dev, on: bool) {
    dev.bus.chipco_regctl_maskset(0x0000, !0x00000002u32, if on { 0x00000002u32 } else { 0x00000000u32 });
    if on {
        dev.phy.ac.status_mask |= B43_PHY_AC_STATE_PMU_REQ;
    } else {
        dev.phy.ac.status_mask &= !B43_PHY_AC_STATE_PMU_REQ;
    }
}

/// C: phy_ac.c:6720
/// Whether the cold preamble is due on this entry into switch_analog().
pub fn b43_phy_ac_cold_preamble_due(dev: &mut Dev) -> bool {
    if !dev.phy.do_full_init {
        return false;
    }
    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_COLD_PREAMBLE != 0 {
        return false;
    }
    /* phy->chandef points at hw->conf.chandef, whose chan is always set. */
    if !dev.phy.chandef_set {
        return false;
    }
    true
}

/// C: phy_ac.c:6736
/// The end of the stock attach: PMU request up, three host flags.
pub fn b43_phy_ac_attach_mac_preamble(dev: &mut Dev) {
    b43_phy_ac_pmu_req(dev, true);

    b43_mhf_maskset(dev, 2, !0x0040, 0);
    b43_mhf_maskset(dev, 3, !0x0040, 0x0040);
    b43_mhf_maskset(dev, 3, !0x0040, 0x0040);
}

/// C: phy_ac.c:6755
/// Host-flag preamble of a cold bring-up, up to the PMU request release.
pub fn b43_phy_ac_cold_mac_preamble(dev: &mut Dev) {
    b43_mhf_maskset(dev, 4, !0x0080, 0x0080);
    /* From here on a HOSTFn change reaches the cell. */
    dev.mhf_hold = false;
    b43_mhf_maskset(dev, 0, !0x0100, 0x0100);

    if b43_phy_ac_chan_has_radar_duty(dev) {
        b43_phy_ac_radar_thresh(dev);
    }

    b43_phy_ac_pmu_req(dev, false);

    b43_phy_ac_mhf_bringup_clears(dev);
}

/// C: phy_ac.c:6791
/// The analog block of the attach reset; nothing on other entries.
pub fn b43_phy_ac_switch_analog_once(dev: &mut Dev, on: bool, cold: bool) {
    if !cold {
        return;
    }

    b43_phy_read_log(dev, B43_PHY_AC_AFE_C1_OVER);
    b43_phy_read_log(dev, 0x073a);
    b43_phy_read_log(dev, B43_PHY_AC_AFE_C1);
    b43_phy_read_log(dev, 0x0729);
    b43_phy_read_log(dev, 0x0721);
    b43_phy_read_log(dev, 0x0728);
    b43_phy_read_log(dev, 0x0720);
    b43_phy_read_log(dev, B43_PHY_AC_RFCTL_CMD);
    let saved_417 = b43_phy_read_log(dev, 0x0417);
    let saved_416 = b43_phy_read_log(dev, 0x0416);

    b43_phy_ac_afe_arm(
        dev,
        if on { B43_PHY_AC_AFE_OFF } else { B43_PHY_AC_AFE_ON },
        saved_417,
        saved_416,
    );

    b43_phy_ac_radar_thresh(dev);

    b43_phy_ac_mhf_bringup_clears(dev);

    b43_phy_ac_afe_arm(dev, B43_PHY_AC_AFE_OFF, saved_417, saved_416);
}

/// C: phy_ac.c:6870
pub fn b43_phy_ac_op_switch_analog(dev: &mut Dev, on: bool) {
    let attach = on && !dev.phy.ac.attach_preamble_done;

    b43_phy_ac_switch_analog_once(dev, on, attach);

    if attach {
        b43_phy_ac_attach_mac_preamble(dev);
        dev.phy.ac.attach_preamble_done = true;
    } else if on && b43_phy_ac_cold_preamble_due(dev) {
        b43_phy_ac_cold_mac_preamble(dev);
        dev.phy.ac.status_mask |= B43_PHY_AC_STATE_COLD_PREAMBLE;
    }
}

/// C: phy_ac.c:6891
pub fn b43_phy_ac_op_software_rfkill(dev: &mut Dev, blocked: bool) {
    if dev.chip_id != 0x4352 && dev.chip_id != 0x4360 {
        hw_err!(
            "AC-PHY: chip 0x{:04x} not in the implemented {{0x4352,0x4360}}\n",
            dev.chip_id
        );
        return;
    }

    if dev.phy.radio_ver != 0x2069 {
        hw_err!("AC-PHY: radio unsupported: 0x{:04x} \n", dev.phy.radio_ver);
        return;
    }

    /* RF blocked is the PHY half of `wl down`. */
    if blocked {
        b43_phy_ac_down(dev);
        return;
    }

    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_PMU_REQ != 0 {
        b43_phy_ac_pmu_req(dev, false);
    }

    b43_phy_ac_write_chanspec(dev);

    b43_phy_ac_probe_cores(dev);

    if dev.phy.ac.num_cores == 0 || dev.phy.ac.coremask == 0 {
        hw_err!("AC-PHY: not initialized correctly\n");
        return;
    }

    b43_radio_2069_init(dev);
    b43_radio_2069_pwron(dev);
    b43_radio_2069_rccal(dev);

    b43_radio_2069_afe_lpf_stage(dev, 0x0800);
}

/// C: phy_ac.c:6964
/// The RX gate armed for a calibration step, then 0x0339 = 0 and a CCA pulse.
pub fn b43_phy_ac_cal_rx_gate(dev: &mut Dev) {
    b43_phy_ac_classctl_write_peeked(dev, true);
    b43_phy_ac_adc_hold(dev, false);
    b43_phy_ac_clip_det(dev, false);

    b43_phy_write(dev, 0x0339, 0);
    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:6981
/// Post-cal finalize: the second idle-TSSI iteration, with the MAC up.
pub fn b43_phy_ac_cal_idle_tssi(dev: &mut Dev) {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_MAC_EN | B43_PHY_AC_STATE_RX_OFDM | B43_PHY_AC_STATE_RX_WAITED,
        B43_PHY_AC_STATE_RX_CCK | B43_PHY_AC_STATE_CCA_RESET | B43_PHY_AC_STATE_CLIP_ALL_DIS,
        b"b43_phy_ac_cal_idle_tssi",
    ) {
        return;
    }

    b43_phy_ac_cal_rx_gate(dev);
    b43_phy_ac_idle_tssi_meas(dev);
}

/// C: phy_ac.c:7009
/// Suspend the MAC, if it is not, with the CTS-to-self duration armed.
pub fn b43_phy_ac_cal_mac_suspend(dev: &mut Dev) -> bool {
    let shm: Option<&'static ShmLayout> = dev.fw_layout.shm;

    if let Some(shm) = shm {
        if !shm.cts_suspended {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CTS_DURATION, shm.cts_duration);
        }
    }
    if dev.mac_suspended == 0 && !b43_mac_try_suspend(dev) {
        b43_controller_restart(dev, b"AC-PHY calibration suspend timeout");
        return false;
    }
    if let Some(shm) = shm {
        if shm.cts_suspended {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CTS_DURATION, shm.cts_duration);
        }
    }
    true
}

/// C: phy_ac.c:7039
/// RX-cal iteration 3, the last idle-TSSI measurement, MAC suspended.
pub fn b43_phy_ac_cal_idle_tssi_suspended(dev: &mut Dev) -> bool {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_MAC_EN | B43_PHY_AC_STATE_RX_OFDM | B43_PHY_AC_STATE_RX_WAITED,
        B43_PHY_AC_STATE_RX_CCK | B43_PHY_AC_STATE_CCA_RESET | B43_PHY_AC_STATE_CLIP_ALL_DIS,
        b"b43_phy_ac_cal_idle_tssi_suspended",
    ) {
        return false;
    }

    /* RX suspend. */
    b43_phy_write(dev, 0x0339, 0x0fff);

    if !dev.phy.ac.noise_pending {
        b43_phy_ac_wd_stats_clear(dev);
        b43_phy_ac_noise_sample_request(dev);
    }

    /* The caller expects the MAC suspended on return. */
    if !b43_phy_ac_cal_mac_suspend(dev) {
        return false;
    }

    /* Diagnostic preamble: 0x0070, 0x?640 per wired chain, then 0x0070. */
    b43_phy_read_log(dev, 0x0070);
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_read_log(dev, (0x0640 + c * 0x200) as u16);
    }
    b43_phy_maskset(dev, 0x0070, !0xe000, 0);

    b43_phy_ac_cal_rx_gate(dev);
    b43_phy_ac_idle_tssi_meas(dev);
    true
}

/// C: phy_ac.c:7122
pub fn b43_phy_ac_rxgain_field(g: &PhyAcRxgainBw, from: u8, lit: u16) -> u16 {
    match from {
        B2J_73A_07 => g.f73a_07,
        B2J_739_7E => g.f739_7e,
        B2J_73A_08 => g.f73a_08,
        B2J_73A_60 => g.f73a_60,
        _ => lit,
    }
}

/// C: phy_ac.c:7216
/// The RF control overrides of one chain for a TX calibration (B2h-B2j).
pub fn b43_phy_ac_cal_rfctrl_core(dev: &mut Dev, core_off: u16, site_0736: u16) {
    /* B2i's order. */
    static B2I_REGS: [u16; 15] = [
        B43_PHY_AC_AFE_C1, B43_PHY_AC_AFE_C1_OVER, 0x073a, 0x0721,
        0x0729, 0x0720, 0x0728, 0x0724, 0x0736, 0x0723, 0x0735, 0x0737,
        0x0738, 0x0727, 0x073c,
    ];
    let g: &'static PhyAcRxgainBw = b43_phy_ac_rxgain_bw(dev);
    let saved = (core_off / 0x200) as usize;

    /* B2h: 0x073e config: clear bits 4-7, set bits 10/12 */
    dev.phy.ac.rfctrl_saved[saved][(0x073e - 0x0720) as usize] = b43_phy_read_log(dev, 0x073e + core_off);
    b43_phy_write(dev, 0x073e + core_off, 0);
    b43_phy_maskset(dev, 0x073e + core_off, !0x0010, 0);
    b43_phy_maskset(dev, 0x073e + core_off, !0x0020, 0);
    b43_phy_maskset(dev, 0x073e + core_off, !0x0040, 0);
    b43_phy_maskset(dev, 0x073e + core_off, !0x0080, 0);
    b43_phy_maskset(dev, 0x073e + core_off, !0x1000, 0x1000);
    b43_phy_maskset(dev, 0x073e + core_off, !0x0400, 0x0400);

    /* B2i: save the gain registers */
    for i in 0..B2I_REGS.len() {
        dev.phy.ac.rfctrl_saved[saved][(B2I_REGS[i] - 0x0720) as usize] =
            b43_phy_read_log(dev, B2I_REGS[i] + core_off);
    }

    /* B2j: write-back from the table */
    for i in 0..B43_PHY_AC_B2J_OPS.len() {
        let op: &AcB2jOp = &B43_PHY_AC_B2J_OPS[i];
        let addr = op.reg_off + core_off;
        let mut val = op.val;

        if op.bw_step != 0 {
            val = (val as u32 + op.bw_step as u32 * b43_ppr_bw(dev.phy.ac.cal_width) as u32) as u16;
        }
        val = if op.from == B2J_SITE {
            site_0736
        } else {
            b43_phy_ac_rxgain_field(g, op.from, val)
        };

        if op.mask_bits == 0 {
            b43_phy_write(dev, addr, val);
        } else {
            b43_phy_maskset(dev, addr, !op.mask_bits, val);
        }
    }
}

/// C: phy_ac.c:7272
pub fn b43_phy_ac_chain_range_save(dev: &mut Dev, core: u32) {
    let s = (core * 0x200) as u16;

    for i in 0..B43_PHY_AC_CHAIN_RANGE_REGS.len() {
        dev.phy.ac.chain_range_saved[core as usize][i] =
            b43_radio_read(dev, B43_PHY_AC_CHAIN_RANGE_REGS[i] + s);
    }
}

/// C: phy_ac.c:7303
/// Radio setup of the calibration loopback, per chain, after the save.
pub fn b43_phy_ac_cal_radio_setup(dev: &mut Dev, core: u32) {
    let g = b43_current_band(dev) == NL80211_BAND_2GHZ;
    let s = (core * 0x200) as u16;

    b43_phy_ac_chain_range_save(dev, core);
    b43_radio_maskset(dev, 0x001a + s, !0x00f0, if g { 0x0080 } else { 0x00b0 });
    b43_radio_maskset(dev, 0x001f + s, !0x0004, if g { 0 } else { 0x0004 });
    b43_radio_maskset(dev, 0x0170 + s, !0x0100, if g { 0 } else { 0x0100 });
    b43_radio_maskset(dev, 0x0170 + s, !0x4000, if g { 0x4000 } else { 0 });
    b43_radio_maskset(dev, 0x001e + s, !0x0004, if g { 0x0004 } else { 0 });
    b43_radio_maskset(dev, 0x001a + s, !0x0300, 0);
}

/// C: phy_ac.c:7319
/// Save 0x040f for a later write-back, then clear its bit 9.
pub fn b43_phy_ac_cal_040f_save(dev: &mut Dev) {
    dev.phy.ac.cal_040f_saved = b43_phy_read(dev, 0x040f);
    b43_phy_maskset(dev, 0x040f, !0x0200, 0);
}

/// C: phy_ac.c:7345
/// Setup of the TX calibrations (B2a-B2m), called with the MAC suspended.
pub fn b43_phy_ac_txcal_setup(dev: &mut Dev) {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_RX_OFDM | B43_PHY_AC_STATE_RX_WAITED,
        B43_PHY_AC_STATE_MAC_EN
            | B43_PHY_AC_STATE_RX_CCK
            | B43_PHY_AC_STATE_CCA_RESET
            | B43_PHY_AC_STATE_CLIP_ALL_DIS,
        b"b43_phy_ac_txcal_setup",
    ) {
        return;
    }

    /* B2a: RX suspend before the new cal block. */
    b43_phy_write(dev, 0x0339, 0x0fff);

    /* B2b: read the gain curve entries, unlocking after each read. */
    b43_phy_ac_read_chain_gaincurves(dev);

    /* B2c: bit 0 of 0x?678 cleared on all three cores, the peeks saved. */
    dev.phy.ac.r0678_txcal[0] = b43_phy_read(dev, 0x0678);
    b43_phy_maskset(dev, 0x0678, !0x0001, 0);
    dev.phy.ac.r0678_txcal[1] = b43_phy_read(dev, 0x0878);
    b43_phy_maskset(dev, 0x0878, !0x0001, 0);
    dev.phy.ac.r0678_txcal[2] = b43_phy_read(dev, 0x0a78);
    b43_phy_maskset(dev, 0x0a78, !0x0001, 0);

    /* B2d */
    b43_phy_ac_cal_rx_gate(dev);

    /* B2e: extra classifier reset: a peek, then the peeked write. */
    b43_phy_read_log(dev, B43_PHY_AC_CLASSCTL);
    b43_phy_ac_classctl_write_peeked(dev, true);

    /* B2f: per-core radio commit, coremask-guarded. */
    {
        let num_cores: u8 = dev.phy.ac.num_cores;

        for c in set_bits(dev.phy.ac.coremask, num_cores as u32) {
            b43_phy_ac_cal_radio_setup(dev, c);
        }
    }

    /* B2g once, then B2h to B2j per wired chain. */
    {
        let num_cores: u8 = dev.phy.ac.num_cores;

        dev.phy.ac.cal_gate_saved = b43_phy_read(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
        b43_phy_ac_cal_040f_save(dev);

        for c in set_bits(dev.phy.ac.coremask, num_cores as u32) {
            let s = (c * 0x200) as u16;
            b43_phy_ac_cal_rfctrl_core(dev, s, 0x0152);
        }

        /* B2k: set bits 6/7/8 of the gate register. */
        b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0040, 0x0040);
        b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0080, 0x0080);
        b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0100, 0x0100);

        /* B2l: tone generator configuration, forward then reversed. */
        b43_phy_ac_rxgain_perchan_tail(dev);

        /* B2m: the chains' gain-curve entries into table 0x0007. */
        b43_phy_ac_tx_gain_bbmult_load(dev);
    }
}

/// C: phy_ac.c:7441
/// Load a chain's calibration ladder into table 0x000c (IQLOCAL).
pub fn b43_phy_ac_gain_ladder_write(dev: &mut Dev, chain: u32) {
    let bbmult: u16 = if dev.phy.ac.coremask & (1u64 << chain) != 0 {
        dev.phy.ac.bbmult_cal[chain as usize]
    } else {
        0
    };
    let mut lo: u16 = 0;
    let mut iq: u16 = 0;

    let gate = b43_phy_ac_tbl_write_lock(dev);
    for i in 0..B43_TXCAL_LADDER_STEPS {
        b43_txcal_ladder(i, bbmult, &mut lo, &mut iq);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x00 + i) as u16, 16, 1, &lo);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x20 + i) as u16, 16, 1, &iq);
    }
    b43_phy_ac_tbl_write_unlock(dev, gate);
}
