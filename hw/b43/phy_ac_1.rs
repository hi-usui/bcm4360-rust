// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 1-1864).


use super::*;

// ---------------------------------------------------------------------------
// Local #defines, types and tables of phy_ac.c lines 1-1864.
// ---------------------------------------------------------------------------

/// `R2069_RCCAL_POLL_MAX`
pub const R2069_RCCAL_POLL_MAX: u32 = 100;
/// `R2069_PWRON_POLL_MAX`
pub const R2069_PWRON_POLL_MAX: u32 = 100;

/// `B43_PHY_AC_TONE_PERIOD`
pub const B43_PHY_AC_TONE_PERIOD: u32 = 20;
/// `B43_PHY_AC_TONE_MAX_ENTRIES`
pub const B43_PHY_AC_TONE_MAX_ENTRIES: u32 = B43_PHY_AC_TONE_PERIOD << 3;

/// `B43_PHY_AC_RXIQ_TONE_AMP`
pub const B43_PHY_AC_RXIQ_TONE_AMP: u16 = 181;
/// `B43_PHY_AC_DDS_TONE_AMP`
pub const B43_PHY_AC_DDS_TONE_AMP: u16 = 250;

/// `b43_phy_ac_tone_steps[]`
pub static B43_PHY_AC_TONE_STEPS: [i32; 6] = [1, -1, 3, -3, 4, -4];

/// `B43_AC_RT_PLCP`: SIGNAL at +8/+10, duration at +12
pub const B43_AC_RT_PLCP: u16 = 8;
/// `B43_AC_RT_RATE_PO`: mcsbw*po nibble, << 3
pub const B43_AC_RT_RATE_PO: u16 = 14;

/// `struct b43_phy_ac_prb_rsp_rate`
#[derive(Clone, Copy, Default, Debug)]
pub struct PhyAcPrbRspRate {
    pub rate: u8,
    pub idx: u8,
}

/// `b43_phy_ac_prb_rsp_rates[]`
pub static B43_PHY_AC_PRB_RSP_RATES: [PhyAcPrbRspRate; 12] = [
    PhyAcPrbRspRate { rate: B43_CCK_RATE_1MB as u8, idx: 0 },
    PhyAcPrbRspRate { rate: B43_CCK_RATE_2MB as u8, idx: 1 },
    PhyAcPrbRspRate { rate: B43_CCK_RATE_5MB as u8, idx: 2 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_6MB as u8, idx: 0 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_9MB as u8, idx: 1 },
    PhyAcPrbRspRate { rate: B43_CCK_RATE_11MB as u8, idx: 3 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_12MB as u8, idx: 2 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_18MB as u8, idx: 3 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_24MB as u8, idx: 4 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_36MB as u8, idx: 5 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_48MB as u8, idx: 6 },
    PhyAcPrbRspRate { rate: B43_OFDM_RATE_54MB as u8, idx: 7 },
];

/// `b43_phy_ac_local_max_20[]`
pub static B43_PHY_AC_LOCAL_MAX_20: [PprLocale; 3] = [
    PprLocale { first: 36, last: 48, limit: 84 },
    PprLocale { first: 52, last: 64, limit: 120 },
    PprLocale { first: 100, last: 144, limit: 124 },
];

/// `b43_phy_ac_local_max_40[]`
pub static B43_PHY_AC_LOCAL_MAX_40: [PprLocale; 2] = [
    PprLocale { first: 36, last: 44, limit: 106 },
    PprLocale { first: 108, last: 140, limit: 136 },
];

/// `b43_phy_ac_local_max_80[]`
pub static B43_PHY_AC_LOCAL_MAX_80: [PprLocale; 2] = [
    PprLocale { first: 36, last: 36, limit: 104 },
    PprLocale { first: 100, last: 132, limit: 132 },
];

/// `b43_phy_ac_local_max_bw[]`, indexed by `b43_ppr_bw()`
pub static B43_PHY_AC_LOCAL_MAX_BW: [PhyAcLocales; 3] = [
    PhyAcLocales { rows: &B43_PHY_AC_LOCAL_MAX_20 },
    PhyAcLocales { rows: &B43_PHY_AC_LOCAL_MAX_40 },
    PhyAcLocales { rows: &B43_PHY_AC_LOCAL_MAX_80 },
];

/// `b43_phy_ac_legacy_20[]`
pub static B43_PHY_AC_LEGACY_20: [PprLocale; 2] = [
    PprLocale { first: 36, last: 48, limit: 62 },
    PprLocale { first: 52, last: 144, limit: 94 },
];

/// `b43_phy_ac_legacy_40[]`
pub static B43_PHY_AC_LEGACY_40: [PprLocale; 5] = [
    PprLocale { first: 36, last: 44, limit: 74 },
    PprLocale { first: 52, last: 52, limit: 98 },
    PprLocale { first: 60, last: 60, limit: 78 },
    PprLocale { first: 100, last: 100, limit: 86 },
    PprLocale { first: 108, last: 140, limit: 98 },
];

/// `b43_phy_ac_legacy_80[]`
pub static B43_PHY_AC_LEGACY_80: [PprLocale; 4] = [
    PprLocale { first: 36, last: 36, limit: 74 },
    PprLocale { first: 52, last: 52, limit: 90 },
    PprLocale { first: 100, last: 128, limit: 90 },
    PprLocale { first: 132, last: 144, limit: 98 },
];

/// `b43_phy_ac_legacy_bw[]`, indexed by `b43_ppr_bw()`
pub static B43_PHY_AC_LEGACY_BW: [PhyAcLocales; 3] = [
    PhyAcLocales { rows: &B43_PHY_AC_LEGACY_20 },
    PhyAcLocales { rows: &B43_PHY_AC_LEGACY_40 },
    PhyAcLocales { rows: &B43_PHY_AC_LEGACY_80 },
];

// ---------------------------------------------------------------------------
// Header inlines and macros this file uses (private copies).
// ---------------------------------------------------------------------------

/// The all-zero `struct b43_phy_ac` (`devm_kzalloc()`/`memset()`), as a
/// constant so that assigning it does not build a temporary on the stack.
const PHY_AC_ZEROED: PhyAc = PhyAc::zeroed();

/// `b43_phy_ac_status(dev)` (phy_ac.h)
fn b43_phy_ac_status(dev: &Dev) -> u16 {
    dev.phy.ac.status_mask | if dev.mac_suspended == 0 { B43_PHY_AC_STATE_MAC_EN } else { 0 }
}

/// `INT_TO_Q52(i)` (b43.h)
const fn int_to_q52(i: i32) -> i32 {
    i << 2
}

/// `b43_ppr_half_db()` (ppr.h): `DIV_ROUND_UP(qdb, 2)` on an unsigned int.
fn b43_ppr_half_db(qdb: u32) -> u32 {
    qdb.wrapping_add(2).wrapping_sub(1) / 2
}

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

/// C: phy_ac.c:54
/// The check of `B43_PHY_AC_REQUIRE()`: true when `func` must return.
pub fn b43_phy_ac_require_failed(dev: &mut Dev, want: u16, forbid: u16, func: &[u8]) -> bool {
    let sm = b43_phy_ac_status(dev);

    if sm & B43_PHY_AC_STATE_FAULTED != 0 {
        return true;
    }
    if (sm & want) == want && (sm & forbid) == 0 {
        return false;
    }
    hw_err!(
        "phy_ac: {} precondition failed: status=0x{:04x} want=0x{:04x} forbid=0x{:04x}\n",
        core::str::from_utf8(func).unwrap_or("?"),
        sm,
        want,
        forbid
    );
    dev.phy.ac.status_mask |= B43_PHY_AC_STATE_FAULTED;
    true
}

/// C: phy_ac.c:76
/// Force the PHY clock on or release it, with the MAC's side in PSM_PHY_HDR.
pub fn b43_phy_ac_force_clock(dev: &mut Dev, force: bool) {
    if force {
        b43_phy_force_clock(dev, true);
        b43_write16(
            dev,
            B43_MMIO_PSM_PHY_HDR,
            (B43_PSM_HDR_MAC_PHY_CLOCK_EN | B43_PSM_HDR_MAC_PHY_FORCE_CLK) as u16,
        );
        return;
    }
    b43_write16(dev, B43_MMIO_PSM_PHY_HDR, B43_PSM_HDR_MAC_PHY_CLOCK_EN as u16);
    b43_phy_force_clock(dev, false);
}

/// C: phy_ac.c:93
pub fn b43_phy_ac_op_allocate(dev: &mut Dev) -> i32 {
    // devm_kzalloc(): the AC-PHY state is embedded in `Dev`, zeroed here.
    dev.phy.ac = PHY_AC_ZEROED;
    // The host flags reach the cells only from the bring-up's point
    dev.mhf_hold = true;
    // INIT_DELAYED_WORK(&dev->phy.work, b43_phy_ac_radar_work): the work is
    // queued through `dev.phy_work_pending` by the glue; nothing to set up.

    0
}

/// C: phy_ac.c:114
/// Put the chipcommon chipcontrol bits the FEM setup set back.
pub fn b43_phy_ac_op_free(dev: &mut Dev) {
    let chipctl_set = dev.phy.ac.chipctl_set;

    if chipctl_set != 0 {
        dev.bus.cc_mask32(bcma::BCMN_CC_CHIPCTL, !chipctl_set);
    }
}

/// C: phy_ac.c:124
pub fn b43_phy_ac_chipctl_set(dev: &mut Dev, bits: u32) {
    dev.bus.cc_set32(bcma::BCMN_CC_CHIPCTL, bits);
    dev.phy.ac.chipctl_set |= bits;
}

/// C: phy_ac.c:151
pub fn b43_phy_ac_op_get_default_chan(dev: &mut Dev) -> u32 {
    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        return 11;
    }
    36
}

/// C: phy_ac.c:181
pub fn b43_phy_ac_op_recalc_txpower(dev: &mut Dev, _ignore_tssi: bool) -> TxpwrResult {
    let recomputed = b43_phy_ac_txpwr_recalc(dev);

    if !recomputed && !dev.phy.ac.txpwr_adjust_due {
        return B43_TXPWR_RES_DONE;
    }

    B43_TXPWR_RES_NEED_ADJUST
}

/// C: phy_ac.c:206
pub fn b43_phy_ac_op_adjust_txpower(dev: &mut Dev) {
    b43_mac_suspend(dev);
    b43_phy_ac_txpwr_adjust(dev);
    b43_mac_enable(dev);
    dev.phy.ac.txpwr_adjust_due = false;
}

/// C: phy_ac.c:218
/// Reset the AC-PHY state, keeping what must survive a down/up.
pub fn b43_phy_ac_op_prepare_structs(dev: &mut Dev) {
    let attached = dev.phy.ac.attach_preamble_done;
    let pmu_req = dev.phy.ac.status_mask & B43_PHY_AC_STATE_PMU_REQ;

    dev.phy.ac = PHY_AC_ZEROED;

    dev.phy.ac.attach_preamble_done = attached;
    dev.phy.ac.status_mask = pmu_req;
    // 0x?678 as every capture reads it, until the first save
    for i in 0..dev.phy.ac.r0678_txcal.len() {
        dev.phy.ac.r0678_rxgain[i] = 0x0008;
        dev.phy.ac.r0678_txcal[i] = dev.phy.ac.r0678_rxgain[i];
    }
}

/// C: phy_ac.c:268
pub fn b43_phy_ac_mode_init(dev: &mut Dev) {
    b43_phy_write(dev, 0x0410, 0x0077);

    // 0x17xx-page clears
    b43_phy_write(dev, 0x173e, 0x0000);
    b43_phy_write(dev, 0x1725, 0x0000);
    b43_phy_write(dev, 0x1722, 0x0000);
    b43_phy_write(dev, 0x1723, 0x0000);
    b43_phy_write(dev, 0x1724, 0x0000);
    b43_phy_write(dev, 0x1725, 0x0000);
    b43_phy_write(dev, 0x1726, 0x0000);
    b43_phy_write(dev, 0x1727, 0x0000);
    b43_phy_write(dev, 0x1750, 0x0000);

    b43_phy_ac_enable_afe(dev, B43_PHY_AC_AFE_ON);

    // RMW pairs: each read right before its write
    let v = b43_phy_read_log(dev, 0x073a) | 0x0100;
    b43_phy_write(dev, 0x173a, v);
    let v = b43_phy_read_log(dev, B43_PHY_AC_AFE_C1) | 0x0400;
    b43_phy_write(dev, 0x1725, v);
}

/// C: phy_ac.c:310
/// Initial ADC gain words: one pass on the first bring-up, two later.
pub fn b43_phy_ac_init_regs(dev: &mut Dev) {
    static HI_REGS: [u16; 8] = [0x033a, 0x033b, 0x033e, 0x033f, 0x0342, 0x0343, 0x0346, 0x0347];
    static LO_REGS: [u16; 8] = [0x033c, 0x033d, 0x0340, 0x0341, 0x0344, 0x0345, 0x0348, 0x0349];
    let saved: u16;
    let first = dev.phy.do_full_init;
    let two_pass = !first;
    let hi: u16 = if first { 0x097a } else { 0x03bf };
    let lo: u16 = if first { 0x08fa } else { 0x0340 };
    let passes: u32 = if two_pass { 2 } else { 1 };

    if !first {
        saved = b43_phy_ac_tbl_write_lock(dev);
        b43_phy_ac_tbl_write_unlock(dev, saved);
    }

    b43_phy_write(dev, 0x1645, 0x025c);

    for _pass in 0..passes {
        for i in 0..8 {
            b43_phy_write(dev, HI_REGS[i], hi);
        }
        for i in 0..8 {
            b43_phy_write(dev, LO_REGS[i], lo);
        }
    }
}

/// C: phy_ac.c:350
/// 5 GHz pa5ga subband group (0..3) for a channel freq, per subband5gver.
pub fn b43_phy_ac_pa5g_group(dev: &mut Dev, freq: u16) -> u32 {
    match dev.bus.sprom.subband5gver {
        4 => {
            if freq < 5250 {
                return 0;
            }
            if freq < 5500 {
                return 1;
            }
            if freq > 5744 {
                return 3;
            }
            2
        }
        1 => {
            if freq < 5250 {
                return 0;
            }
            if freq > 5744 {
                return 2;
            }
            1
        }
        0 => {
            if freq < 5500 {
                return 0;
            }
            if freq < 5745 {
                return 1;
            }
            2
        }
        _ => {
            if freq < 5100 {
                return 0;
            }
            if freq > 5499 {
                return 2;
            }
            1
        }
    }
}

/// C: phy_ac.c:412
/// Radio 0x066d: 0x18c0 with the 5 GHz cal code in the low three bits.
pub fn b43_radio_2069_cal_066d(freq: u16) -> u16 {
    let code: u16 = if freq < 5000 {
        0
    } else if freq < 5240 {
        4
    } else if freq < 5500 {
        3
    } else if freq < 5540 {
        1
    } else {
        0
    };

    0x18c0 | code
}

/// C: phy_ac.c:446
/// Per-core AFE and radio-LPF stage setup.
pub fn b43_radio_2069_afe_lpf_stage(dev: &mut Dev, afe_728: u16) {
    static CLR49: [u16; 6] = [0xe000, 0x1800, 0x0400, 0x0300, 0x0040, 0x0080];
    let num_cores = dev.phy.ac.num_cores;

    for core in 0..num_cores {
        let co = (core as u32 * 0x200) as u16;

        b43_phy_maskset(dev, 0x0728u16.wrapping_add(co), !0x3800u16, afe_728);
        b43_phy_maskset(dev, 0x0721u16.wrapping_add(co), !0x4000u16, 0x4000);
    }
    for core in 0..num_cores {
        let co = (core as u32 * 0x200) as u16;

        b43_radio_set(dev, 0x0045u16.wrapping_add(co), 0x0080);
        for k in 0..CLR49.len() {
            b43_radio_mask(dev, 0x0049u16.wrapping_add(co), !CLR49[k]);
        }
    }
}

/// C: phy_ac.c:475
/// The radio part of the channel switch: channel table, cal constants, PLL.
pub fn b43_radio_2069_channel_setup(dev: &mut Dev, e: &PhyAcChanneltabERadio2069) {
    // AFE gate pulse on bit 8 of 0x0728
    b43_phy_maskset(dev, 0x0728, !0x0100u16, 0x0100);
    udelay(dev, 1);
    b43_phy_maskset(dev, 0x0728, !0x0100u16, 0x0000);

    r2069_upload_chantab(dev, e);

    // Radio cal constants, right after the channel table writes.
    let cal_freq = dev.phy.ac.cal_freq;
    b43_radio_write(dev, 0x066d, b43_radio_2069_cal_066d(cal_freq));
    b43_radio_write(dev, 0x0893, 0x0001);

    if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80 {
        b43_radio_write(dev, 0x0145, 0x0188);
        b43_radio_write(dev, 0x0146, 0x010c);
    } else {
        b43_radio_write(dev, 0x0145, 0x0185);
        b43_radio_write(dev, 0x0146, 0x00ac);
    }

    b43_radio_write(dev, 0x0723, 0x03e0);

    b43_radio_maskset(dev, 0x0645, !0x7000u16, 0x7000);

    if b43_current_band(dev) == NL80211_BAND_5GHZ {
        b43_radio_maskset(dev, 0x08c9, !0xff00u16, 0x0000);
        b43_radio_maskset(dev, 0x08c9, !0x00ffu16, 0x0002);
        b43_radio_write(dev, 0x08ca, 0x0002);
        b43_radio_maskset(dev, 0x08cc, !0x00ffu16, 0x0002);
        b43_radio_maskset(dev, 0x08cc, !0xff00u16, 0xff00);
        b43_radio_write(dev, 0x08c7, 0xffff);
        b43_radio_write(dev, 0x08c8, 0xffff);
    }

    b43_radio_write(dev, 0x0723, 0x83e0);

    // The lowest 40 MHz block of the band only
    if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_40 && dev.phy.ac.cal_freq == 5190 {
        b43_radio_write(dev, 0x0523, 0x83e9);
    }

    // VCO and PLL enable
    b43_radio_maskset(dev, 0x08e5, !0x4000u16, 0x0000);
    b43_radio_maskset(dev, 0x08d0, !0x0001u16, 0x0000);
    b43_radio_maskset(dev, 0x08e8, !0x0040u16, 0x0000);
    b43_radio_maskset(dev, 0x08dc, !0x2000u16, 0x0000);
    udelay(dev, 11);
    b43_radio_maskset(dev, 0x08d0, !0x0001u16, 0x0001);
    b43_radio_maskset(dev, 0x08e8, !0x0040u16, 0x0040);
    udelay(dev, 1);
    b43_radio_maskset(dev, 0x08dc, !0x2000u16, 0x2000);
    udelay(dev, 60);
}

/// C: phy_ac.c:574
pub fn r2069_mod(dev: &mut Dev, reg: u16, mask: u16, val: u16) {
    b43_radio_maskset(dev, reg, !mask, val & mask);
}

/// C: phy_ac.c:586
/// RC-cal pass preamble: program the engine for this pass.
pub fn b43_r2069_rccal_setup(dev: &mut Dev, pass: u32) {
    let p = R2069_RCCAL_PASSES[pass as usize];

    r2069_mod(
        dev,
        R2069_RCCAL_CFG,
        R2069_RCCAL_CFG_INIT,
        if p.init != 0 { R2069_RCCAL_CFG_INIT } else { 0 },
    );
    r2069_mod(dev, R2069_RCCAL_CFG, R2069_RCCAL_CFG_MODE, field_prep16(R2069_RCCAL_CFG_MODE, p.mode as u16));
    r2069_mod(
        dev,
        R2069_RCCAL_KICK,
        R2069_RCCAL_KICK_NLOOP,
        field_prep16(R2069_RCCAL_KICK_NLOOP, p.nloop as u16),
    );
    b43_radio_write(dev, R2069_RCCAL_SEED, p.seed);
}

/// C: phy_ac.c:607
/// Kick the RC-cal engine and poll the done bit.
pub fn b43_r2069_rccal_run(dev: &mut Dev) -> bool {
    r2069_mod(dev, R2069_RCCAL_CFG, R2069_RCCAL_CFG_START, 0);
    udelay(dev, 1);
    r2069_mod(dev, R2069_RCCAL_CFG, R2069_RCCAL_CFG_START, R2069_RCCAL_CFG_START);
    udelay(dev, 35);
    r2069_mod(dev, R2069_RCCAL_KICK, R2069_RCCAL_KICK_GO, R2069_RCCAL_KICK_GO);

    // read_poll_timeout(b43_radio_read, stat, stat & R2069_RCCAL_STAT_DONE,
    //                   100, 100 * R2069_RCCAL_POLL_MAX, true, dev, R2069_RCCAL_STAT)
    let sleep_us: u32 = 100;
    let timeout_us: u64 = 100 * R2069_RCCAL_POLL_MAX as u64;
    let timeout = ktime_us(dev) + timeout_us;
    usleep_range(dev, (sleep_us >> 2) + 1, sleep_us);
    let done = loop {
        let expired = timeout_us != 0 && ktime_us(dev) > timeout;
        let stat = b43_radio_read(dev, R2069_RCCAL_STAT);
        if stat & R2069_RCCAL_STAT_DONE != 0 {
            break true;
        }
        if expired {
            break false;
        }
        usleep_range(dev, (sleep_us >> 2) + 1, sleep_us);
    };

    r2069_mod(dev, R2069_RCCAL_KICK, R2069_RCCAL_KICK_GO, 0);

    done
}

/// C: phy_ac.c:631
/// RC-cal pass 1: the measured RC code into the per-core trim registers.
pub fn b43_r2069_rccal_apply_code(dev: &mut Dev) {
    let code = b43_radio_read_log(dev, R2069_RCCAL_G) & R2069_RCCAL_G_CODE;

    for core in 0..dev.phy.ac.num_cores as u32 {
        let stride = (core << 9) as u16;

        r2069_mod(dev, R2069_RCCAL_P1_A | stride, R2069_RCCAL_P1_CODE, code);
        r2069_mod(dev, R2069_RCCAL_P1_B | stride, R2069_RCCAL_P1_CODE, code);
    }
}

/// C: phy_ac.c:655
/// RC-cal pass 2 arm: the fixed per-core trim.
pub fn b43_r2069_rccal_apply_fixed(dev: &mut Dev) {
    for core in 0..dev.phy.ac.num_cores as u32 {
        let stride = (core << 9) as u16;

        r2069_mod(dev, R2069_RCCAL_P2_A | stride, R2069_RCCAL_P2_A_FAST, 0);
        r2069_mod(dev, R2069_RCCAL_P2_B | stride, R2069_RCCAL_P2_B_MEAS, R2069_RCCAL_P2_B_MEAS);
    }
}

/// C: phy_ac.c:670
/// RC-cal pass 2 disarm.
pub fn b43_r2069_rccal_disarm_p2b(dev: &mut Dev) {
    for core in 0..dev.phy.ac.num_cores as u32 {
        let stride = (core << 9) as u16;

        r2069_mod(dev, R2069_RCCAL_P2_B | stride, R2069_RCCAL_P2_B_MEAS, 0);
    }
}

/// C: phy_ac.c:686
/// Radio 2069 RC calibration: LPF cap, RC code and DAC buffer cap.
pub fn b43_radio_2069_rccal(dev: &mut Dev) {
    let chipnum = dev.chip_id;

    if chipnum != 0x4352 && chipnum != 0x4360 {
        hw_warn!("radio 2069: rccal skipped, chipnum 0x{:04x} not supported\n", chipnum);
        return;
    }

    let mut pass: u32 = 0;
    while pass < 2 {
        b43_r2069_rccal_setup(dev, pass);
        if !b43_r2069_rccal_run(dev) {
            // b43_cal_report(AC_CAL_RCCAL_TIMEOUT)
        } else if pass == 0 {
            let e = b43_radio_read_log(dev, R2069_RCCAL_E) as i16;
            let f = b43_radio_read_log(dev, R2069_RCCAL_F) as i16;
            let cap = (((f as i32 - e as i32) * 193) >> 8) as u8;

            dev.phy.ac.lpf_cap0 = cap;
            dev.phy.ac.lpf_cap1 = cap;
            hw_dbg!(
                "radio 2069: rccal lpf cap 0x{:02x} (E=0x{:04x} F=0x{:04x})\n",
                cap,
                e as u16,
                f as u16
            );
        } else {
            b43_r2069_rccal_apply_code(dev);
        }
        r2069_mod(dev, R2069_RCCAL_CFG, R2069_RCCAL_CFG_START, 0);
        pass += 1;
    }

    // Last pass (dacbuf cap)
    b43_r2069_rccal_setup(dev, pass);
    b43_r2069_rccal_apply_fixed(dev);
    if !b43_r2069_rccal_run(dev) {
        // b43_cal_report(AC_CAL_RCCAL_TIMEOUT)
    }
    let g = b43_radio_read(dev, R2069_RCCAL_G);
    dev.phy.ac.dacbuf_cap = field_get16(R2069_RCCAL_G_DACBUF, g) as u8;
    b43_r2069_rccal_disarm_p2b(dev);

    r2069_mod(dev, R2069_RCCAL_CFG, R2069_RCCAL_CFG_START, 0);
    r2069_mod(dev, R2069_RCCAL_EN1, R2069_RCCAL_EN1_CAL, 0);
}

/// C: phy_ac.c:763
/// Per-core analog-front-end calibration for the 2069 radio.
pub fn b43_radio_2069_afecal(dev: &mut Dev) {
    let mut gain_saved = [[0u16; 3]; B43_PHY_AC_MAX_CORES as usize];

    r2069_mod(dev, R2069_RCCAL_EN1, R2069_RCCAL_EN1_CAL, R2069_RCCAL_EN1_CAL);

    // Pass 1: arm every active core with the cal clock gated off.
    let coremask = dev.phy.ac.coremask;
    let num_cores = dev.phy.ac.num_cores as u32;
    for core in 0..num_cores {
        if coremask & (1u64 << core) == 0 {
            continue;
        }
        let rbase = (core << 9) as u16;
        let pbase = (core << 9) as u16;

        gain_saved[core as usize][0] = b43_phy_read(dev, B43_PHY_AC_AFE_C1_OVER.wrapping_add(pbase));
        gain_saved[core as usize][1] = b43_phy_read(dev, 0x073au16.wrapping_add(pbase));
        gain_saved[core as usize][2] = b43_phy_read(dev, B43_PHY_AC_AFE_C1.wrapping_add(pbase));

        b43_phy_maskset(dev, B43_PHY_AC_AFE_C1_OVER.wrapping_add(pbase), !0x0080u16, 0x0080);
        b43_phy_maskset(dev, B43_PHY_AC_AFE_C1.wrapping_add(pbase), !0x0004u16, 0x0004);
        r2069_mod(dev, R2069_AFE_CAL_CLK | rbase, R2069_AFE_CAL_CLK_EN, 0);
    }

    fsleep(dev, 100);

    // Pass 2: launch every active core, then finalize its PHY regs.
    let coremask = dev.phy.ac.coremask;
    let num_cores = dev.phy.ac.num_cores as u32;
    for core in 0..num_cores {
        if coremask & (1u64 << core) == 0 {
            continue;
        }
        let rbase = (core << 9) as u16;
        let pbase = (core << 9) as u16;
        let mut post = [0u16; 2];

        r2069_mod(dev, R2069_AFE_CAL_CLK | rbase, R2069_AFE_CAL_CLK_EN, R2069_AFE_CAL_CLK_EN);
        let ctrl = b43_radio_read(dev, R2069_AFE_CAL_CTRL | rbase);

        b43_radio_write(dev, R2069_AFE_CAL_CTRL | rbase, ctrl | R2069_AFE_CAL_CTRL_EN);
        udelay(dev, 10);
        post[0] = b43_radio_read_log(dev, R2069_AFE_CAL_STAT | rbase);
        post[1] = b43_radio_read_log(dev, R2069_AFE_CAL_STAT | rbase);

        hw_dbg!(
            "radio 2069: afecal core {} ctrl=0x{:04x} stat=0x{:04x}/0x{:04x}\n",
            core,
            ctrl,
            post[0],
            post[1]
        );

        b43_radio_write(dev, R2069_AFE_CAL_CTRL | rbase, ctrl);

        b43_phy_write(dev, B43_PHY_AC_AFE_C1_OVER.wrapping_add(pbase), gain_saved[core as usize][0]);
        b43_phy_write(dev, 0x073au16.wrapping_add(pbase), gain_saved[core as usize][1]);
        b43_phy_write(dev, B43_PHY_AC_AFE_C1.wrapping_add(pbase), gain_saved[core as usize][2]);
    }

    r2069_mod(dev, R2069_RCCAL_EN1, R2069_RCCAL_EN1_CAL, 0);
}

/// C: phy_ac.c:839
/// Radio 2069 power-on init.
pub fn b43_radio_2069_init(dev: &mut Dev) {
    let saved_728 = b43_phy_read_log(dev, 0x0728);

    // Prologue: PHY register writes
    b43_phy_write(dev, 0x0415, 0x0000);
    b43_phy_write(dev, 0x040e, 0x0000);
    b43_phy_write(dev, 0x040c, 0x2000);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0000);
    b43_phy_write(dev, 0x0417, 0x0000);
    b43_phy_write(dev, 0x0416, 0x000d);

    b43_phy_write(dev, 0x0728, saved_728 & 0x7e7f);
    let v = b43_phy_read_log(dev, 0x0720) | 0x0180;
    b43_phy_write(dev, 0x0720, v);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0000);

    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0001);
    // Hold armed 1032us for the RF/analog lock to complete.
    fsleep(dev, 1032);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0000);

    if dev.phy.radio_rev == 4 {
        r2069_upload_inittabs(dev);
    }

    // Body: the stock driver's for acphychipid 0x4360 and 0x4352
    b43_radio_set(dev, 0x096b, 0x0800);
    b43_radio_set(dev, 0x096b, 0x4000);
    b43_radio_set(dev, 0x096c, 0x0800);
    b43_radio_set(dev, 0x096b, 0x8000);
    b43_radio_set(dev, 0x096b, 0x1000);
    b43_radio_set(dev, 0x096b, 0x0004);
    b43_radio_set(dev, 0x0407, 0x0002);
    b43_radio_set(dev, 0x055e, 0x0010);

    // Every present core (num_cores), not only the active chains
    for core in 0..dev.phy.ac.num_cores as u32 {
        let stride = (core * 0x200) as u16;

        b43_radio_maskset(dev, 0x0126u16.wrapping_add(stride), !0x0300u16, 0x0100);
        b43_radio_maskset(dev, 0x0127u16.wrapping_add(stride), !0x0003u16, 0x0002);
        b43_radio_maskset(dev, 0x006fu16.wrapping_add(stride), !0x0004u16, 0x0000);
        b43_radio_maskset(dev, 0x006fu16.wrapping_add(stride), !0x0001u16, 0x0000);
        b43_radio_maskset(dev, 0x006fu16.wrapping_add(stride), !0x0002u16, 0x0000);
        b43_radio_maskset(dev, 0x0065u16.wrapping_add(stride), !0x0001u16, 0x0000);
    }

    // Epilogue, the same on every chip
    b43_radio_mask(dev, 0x040c, !0x0010u16);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0006);
    fsleep(dev, 100);
    b43_radio_set(dev, 0x040c, 0x0010);
    b43_phy_write(dev, 0x0417, 0x000d);
    fsleep(dev, 100);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL_CMD, !0x03c7u16, 0x0002);
    b43_phy_write(dev, 0x0728, saved_728 | 0x0180);
    b43_phy_write(dev, 0x0417, 0x0004);
    b43_phy_write(dev, 0x0728, saved_728 & 0xfeff);
}

/// C: phy_ac.c:926
/// Radio power-on sequence, right after `b43_radio_2069_init()`.
pub fn b43_radio_2069_pwron(dev: &mut Dev) {
    let mut polls: u32;
    let mut pon: u16;

    b43_radio_set(dev, R2069_RCCAL_EN1, 0x0040);
    b43_radio_set(dev, R2069_RCCAL_EN1, R2069_RCCAL_EN1_CAL);
    b43_radio_mask(dev, R2069_RCCAL_EN2, !R2069_RCCAL_EN2_MODE);
    b43_radio_mask(dev, R2069_RCCAL_EN2, !0x1800u16);
    b43_radio_set(dev, 0x0548, 0x0001);
    b43_radio_write(dev, 0x0549, 0x0000);
    b43_radio_write(dev, 0x054a, 0x0000);
    b43_radio_write(dev, 0x054b, 0x0000);
    b43_radio_write(dev, 0x054c, 0x0000);
    b43_radio_mask(dev, R2069_PWRON, !R2069_PWRON_KICK);
    udelay(dev, 1);
    b43_radio_set(dev, R2069_PWRON, R2069_PWRON_KICK);

    // poll_timeout_us_atomic((polls++, pon = b43_radio_read(dev, R2069_PWRON)),
    //                        pon & R2069_PWRON_DONE, 10, 10 * R2069_PWRON_POLL_MAX, true)
    polls = 0;
    {
        let timeout_us: u64 = 10 * R2069_PWRON_POLL_MAX as u64;
        let mut left_ns: i64 = (timeout_us * 1000) as i64;
        let delay_us: u32 = 10;
        let delay_ns: i64 = delay_us as i64 * 1000;

        if delay_us != 0 {
            udelay(dev, delay_us);
            if timeout_us != 0 {
                left_ns -= delay_ns;
            }
        }
        loop {
            let expired = timeout_us != 0 && left_ns < 0;
            polls += 1;
            pon = b43_radio_read(dev, R2069_PWRON);
            if pon & R2069_PWRON_DONE != 0 {
                break;
            }
            if expired {
                break;
            }
            if delay_us != 0 {
                udelay(dev, delay_us);
                if timeout_us != 0 {
                    left_ns -= delay_ns;
                }
            }
            if timeout_us != 0 {
                left_ns -= 1;
            }
        }
    }
    pon = b43_radio_read(dev, R2069_PWRON);
    if pon & R2069_PWRON_DONE == 0 {
        hw_warn!("radio 2069: power-on timeout (0x040b=0x{:04x})\n", pon);
    }

    b43_radio_mask(dev, 0x0548, !0x0001u16);
    b43_radio_mask(dev, R2069_RCCAL_EN1, !0x0040u16);
    b43_radio_mask(dev, R2069_RCCAL_EN1, !R2069_RCCAL_EN1_CAL);
    b43_radio_mask(dev, R2069_PWRON, !R2069_PWRON_KICK);

    // The RC-cal block left enabled for b43_radio_2069_rccal().
    b43_radio_set(dev, R2069_RCCAL_EN1, R2069_RCCAL_EN1_CAL);
    b43_radio_maskset(dev, R2069_RCCAL_EN2, !R2069_RCCAL_EN2_MODE, 0x0400);

    hw_dbg!("phy-ac: radio pwron 0x040b readback: {:04x} after {} polls\n", pon, polls);
}

/// C: phy_ac.c:1010
/// The four scattered cells that open the watchdog sweep, in the turn's order.
pub fn b43_phy_ac_wd_head_words(dev: &mut Dev, entry: bool) {
    static HEAD_ENTRY: [u16; 4] = [0x010e, 0x010c, 0x0158, 0x015e];
    static HEAD_STEADY: [u16; 4] = [0x010e, 0x0158, 0x010c, 0x015e];
    let head: &[u16; 4] = if entry { &HEAD_ENTRY } else { &HEAD_STEADY };

    for i in 0..4 {
        b43_shm_read16(dev, B43_SHM_SHARED, head[i]);
    }
}

/// C: phy_ac.c:1021
/// The flat watchdog sweep of 0x0768-0x078a.
pub fn b43_phy_ac_wd_flat_sweep(dev: &mut Dev) {
    let mut off: u16 = 0x0768;

    while off <= 0x078a {
        b43_shm_read16(dev, B43_SHM_SHARED, off);
        off += 2;
    }
}

/// C: phy_ac.c:1051
/// Per-active-core ADC hold bracket on bit 0x0010 of 0x02ed/f1/f5/f9.
pub fn b43_phy_ac_adc_hold(dev: &mut Dev, hold: bool) {
    let set: u16 = if hold { 0x0010 } else { 0x0000 };

    b43_phy_maskset(dev, 0x02ed, !0x0010u16, set);
    b43_phy_maskset(dev, 0x02f1, !0x0010u16, set);
    b43_phy_maskset(dev, 0x02f5, !0x0010u16, set);
    b43_phy_maskset(dev, 0x02f9, !0x0010u16, set);
}

/// C: phy_ac.c:1067
/// The sample count of a calibration tone's play: 0x27/0x4f/0x9f.
pub fn b43_phy_ac_tone_nsamp(dev: &mut Dev) -> u16 {
    ((0x28u32 << b43_ppr_bw(dev.phy.ac.cal_width)) - 1) as u16
}

/// C: phy_ac.c:1086
/// Load a tone of `step` times 18 degrees per entry into the sample-play table.
pub fn b43_phy_ac_tone_table_write(dev: &mut Dev, amp: u16, step: i32) {
    let mut tone = [0u32; B43_PHY_AC_TONE_MAX_ENTRIES as usize];

    let n: u32 = B43_PHY_AC_TONE_PERIOD << (b43_ppr_bw(dev.phy.ac.cal_width) + 1);
    if warn_on(n as usize > tone.len()) {
        return;
    }

    for i in 0..n {
        let mut k = (i as i32).wrapping_mul(step) % B43_PHY_AC_TONE_PERIOD as i32;

        if k < 0 {
            k += B43_PHY_AC_TONE_PERIOD as i32;
        }
        let angle: i32 = cordic_fixed(k * (360 / B43_PHY_AC_TONE_PERIOD as i32));
        tone[i as usize] = b43_tone_pack10(b43_tone_sample(angle, amp));
    }

    b43_actab_write_bulk_scoped(dev, B43_ACTAB_SAMPLE_PLAY as u16, 0x0000, 32, n as usize, &tone);
}

/// C: phy_ac.c:1126
/// Measurement passes: two up to 40 MHz, six at 80.
pub fn b43_phy_ac_meas_passes(dev: &mut Dev) -> u32 {
    let n: u32 = if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80 { 6 } else { 2 };

    if (n as usize) < B43_PHY_AC_TONE_STEPS.len() {
        n
    } else {
        B43_PHY_AC_TONE_STEPS.len() as u32
    }
}

/// C: phy_ac.c:1161
/// The slot of OFDM rate `i` in the direct and basic maps.
pub fn b43_phy_ac_ofdm_slot(i: u32) -> u32 {
    b43_plcp_get_ratecode_ofdm(B43_OFDM_HW_RATES[i as usize]) as u32
}

/// C: phy_ac.c:1176
/// SHM block between the PHY write of 0x0339 and the host flag that follows.
pub fn b43_phy_ac_shm_readback_block(dev: &mut Dev) {
    b43_shm_read16_log(dev, B43_SHM_SHARED, 0x0092);
    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_MINCONT, 0x000f);
    b43_shm_write16(dev, B43_SHM_SCRATCH, B43_SHM_SC_MAXCONT, 0x03ff);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SLOTT, 9);

    let phy_type = dev.phy.r#type as u16;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PHYTYPE, phy_type);
    let phy_rev = dev.phy.rev as u16;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PHYVER, phy_rev);

    b43_ofdm_pctl1_update(dev);
}

/// C: phy_ac.c:1240
/// A power distance in quarter dB as the PHY control word 1 field takes it.
pub fn b43_phy_ac_po_field(qdb: i32) -> u16 {
    b43_ppr_half_db(qdb as u32).wrapping_mul(8) as u16
}

/// C: phy_ac.c:1259
/// The field for the CCK rates: the target's distance from the 1 dBm floor.
pub fn b43_phy_ac_cck_rate_po(ac: &mut PhyAc) -> u16 {
    let target = b43_ppr_get_max(&ac.txpwr_ppr);

    if ac.txpwr_maxp == 0 {
        return 0x00f8;
    }
    core::cmp::min(b43_phy_ac_po_field(target as i32 - int_to_q52(1)), 0xf8)
}

/// C: phy_ac.c:1280
/// BSS basic rate map: each OFDM rate's basic rate block pointer.
pub fn b43_phy_ac_basic_rate_map(dev: &mut Dev) {
    // Index, among the eight OFDM rates, of each one's basic rate.
    static BASIC_OF: [u8; 8] = [0, 0, 2, 2, 4, 4, 4, 4];

    for i in 0..BASIC_OF.len() {
        let off = B43_SHM_SH_OFDMBASIC.wrapping_add((2 * b43_phy_ac_ofdm_slot(i as u32)) as u16);
        let val = dev.dirmap_ofdm[b43_phy_ac_ofdm_slot(BASIC_OF[i] as u32) as usize];
        b43_shm_write16(dev, B43_SHM_SHARED, off, val);
    }
}

/// C: phy_ac.c:1303
/// Load the tone of one RX IQ measurement, at `step` of the period.
pub fn b43_phy_ac_rxiqcal_tone_load(dev: &mut Dev, step: i32) {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_rxiqcal_tone_load",
    ) {
        return;
    }

    b43_phy_ac_tone_table_write(dev, B43_PHY_AC_RXIQ_TONE_AMP, step);
}

/// C: phy_ac.c:1315
/// The SROM's antenna gain of the PHY's band, in quarter dB, negative as none.
pub fn b43_phy_ac_antgain(dev: &mut Dev) -> i32 {
    let g = dev.phy.ac.cal_channel <= 14;

    core::cmp::max(dev.bus.sprom.antenna_gain_qdb[if g { 0 } else { 1 }] as i32, 0)
}

/// C: phy_ac.c:1384
pub fn b43_phy_ac_locale_at(set: &[PhyAcLocales], width: Nl80211ChanWidth, chan: u16) -> u8 {
    let l = &set[b43_ppr_bw(width) as usize];

    b43_ppr_locale_limit(l.rows, l.rows.len() as u32, chan)
}

/// C: phy_ac.c:1398
pub fn b43_phy_ac_local_max(ac: &mut PhyAc, width: Nl80211ChanWidth) -> u16 {
    b43_phy_ac_locale_at(&B43_PHY_AC_LOCAL_MAX_BW, width, ac.cal_channel) as u16
}

/// C: phy_ac.c:1411
/// Chain count of the class whose per-chain offsets are `off`.
pub fn b43_phy_ac_chain_count(board: i32, limit: i32, off: &[u8], chains: u32) -> u32 {
    static GAIN: [u8; 4] = [0, 0, 12, 19]; // 10 log10(n), quarter dB
    let mut best: u32 = 1;
    let mut best_total: i32 = core::cmp::min(board, limit);

    let mut n: u32 = 2;
    while n <= chains {
        let total = core::cmp::min(board, limit - off[n as usize] as i32) + GAIN[n as usize] as i32;

        if total > best_total {
            best_total = total;
            best = n;
        }
        n += 1;
    }
    best
}

/// C: phy_ac.c:1430
/// `n` chains out of coremask, spread as far apart as the mask allows.
pub fn b43_phy_ac_chain_mask(coremask: u16, n: u32) -> u16 {
    let chains = hweight8(coremask as u8 as u32);
    let lowest = coremask & coremask.wrapping_neg();

    if n >= chains {
        return coremask;
    }
    if n == 1 {
        return lowest;
    }
    // two of three: the outer ones
    coremask & !(lowest << 1)
}

/// C: phy_ac.c:1448
/// The one chain left under thermal throttling.
pub fn b43_phy_ac_throttle_chain(dev: &mut Dev) -> u16 {
    let coremask = dev.phy.ac.coremask as u16;
    let tx = dev.txchain as u16 & coremask;

    b43_phy_ac_chain_mask(if tx != 0 { tx } else { coremask }, 1)
}

/// C: phy_ac.c:1457
/// The pair `site` writes on 0x05d6/0x05d8, into `out`.
pub fn b43_phy_ac_chain_pair(dev: &mut Dev, site: PhyAcChainSite, width: Nl80211ChanWidth, out: &mut [u16]) {
    static OFF_CDD: [u8; 4] = [0, 0, 12, 20];
    static OFF_TXBF: [u8; 4] = [0, 0, 24, 39];
    let chains = hweight8(dev.phy.ac.coremask as u32);
    let level = b43_phy_ac_local_max(&mut dev.phy.ac, width);

    if dev.phy.ac.thermal_throttled {
        out[1] = b43_phy_ac_throttle_chain(dev);
        out[0] = out[1];
        return;
    }
    out[1] = dev.phy.ac.coremask as u16;
    out[0] = out[1];
    if level == 0 || dev.phy.ac.txpwr_maxp == 0 {
        return;
    }

    let antgain = b43_phy_ac_antgain(dev);
    let mut limit = level as i32 - antgain;
    if site == B43_PHY_AC_CHAIN_TXPWR && width != NL80211_CHAN_WIDTH_20 {
        limit += 4;
    }
    let board = dev.phy.ac.txpwr_maxp as i32
        - (0x7f - b43_ppr_get_bw_max(&dev.phy.ac.txpwr_spacing, b43_ppr_bw(width)) as i32);

    let coremask = dev.phy.ac.coremask as u16;
    out[0] = b43_phy_ac_chain_mask(coremask, b43_phy_ac_chain_count(board, limit, &OFF_TXBF, chains));
    out[1] = b43_phy_ac_chain_mask(coremask, b43_phy_ac_chain_count(board, limit, &OFF_CDD, chains));
}

/// C: phy_ac.c:1498
/// The microcode's TX core table at 0x05d4, one cell per rate class.
pub fn b43_phy_ac_chainmask_block(dev: &mut Dev, site: PhyAcChainSite) {
    let mask: u16 = if dev.phy.ac.thermal_throttled {
        b43_phy_ac_throttle_chain(dev)
    } else {
        dev.phy.ac.coremask as u16
    };
    let mut pair = [0u16; 2];

    let cal_width = dev.phy.ac.cal_width;
    b43_phy_ac_chain_pair(dev, site, cal_width, &mut pair);
    let cck = if b43_current_band(dev) == NL80211_BAND_2GHZ { b43_phy_ac_chain_mask(mask, 1) } else { mask };
    let txcore = &mut dev.phy.ac.txcore;
    txcore[B43_PHY_AC_TXCORE_CCK as usize] = cck;
    txcore[B43_PHY_AC_TXCORE_OFDM as usize] = pair[0];
    txcore[B43_PHY_AC_TXCORE_NSTS1 as usize] = pair[1];
    txcore[B43_PHY_AC_TXCORE_NSTS1 as usize + 1] = if hweight8(pair[1] as u8 as u32) > 1 { pair[1] } else { mask };
    txcore[B43_PHY_AC_TXCORE_NSTS1 as usize + 2] = mask;
    for i in 0..=(B43_PHY_AC_TXCORE_NSTS1 + 1) {
        let v = dev.phy.ac.txcore[i as usize];
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_TXCORE_AC + 2 * i as u16, v);
    }
}

/// C: phy_ac.c:1530
/// The beacon PHY control word's chain mask (bits 8:6), from 0x05d6's pair.
pub fn b43_phy_ac_bss_cc_update(dev: &mut Dev, site: PhyAcChainSite) {
    let mut pair = [0u16; 2];
    let mut cc = b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC);

    let cal_width = dev.phy.ac.cal_width;
    b43_phy_ac_chain_pair(dev, site, cal_width, &mut pair);
    cc = ((cc as u32 & !0x01c0u32) | ((pair[0] as u32) << 6)) as u16;
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC, cc);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPHYCTL_AC, cc);
}

/// C: phy_ac.c:1561
/// The distances under the target the OFDM and MCS fields are taken from.
pub fn b43_phy_ac_rate_dist(dev: &Dev) -> &Ppr {
    if dev.chip_id == 0x4360 {
        return &dev.phy.ac.txpwr_dist;
    }
    &dev.phy.ac.txpwr_spacing_dist
}

/// C: phy_ac.c:1575
/// The field of a rate `dist` under the target, saturated by `cap`.
pub fn b43_phy_ac_rate_po(ac: &PhyAc, dist: u8, cap: u16) -> u16 {
    let mut d: i32 = dist as i32;

    if cap != 0 {
        d = core::cmp::max(d, b43_ppr_get_max(&ac.txpwr_ppr) as i32 - (cap as i32 - 6));
    }
    b43_phy_ac_po_field(d)
}

/// C: phy_ac.c:1630
/// The legacy limit: `width` selects the row, `pair_width` the chain pair.
pub fn b43_phy_ac_legacy_cap(dev: &mut Dev, site: PhyAcChainSite, width: Nl80211ChanWidth, pair_width: Nl80211ChanWidth) -> u16 {
    static OFF_CDD: [u8; 4] = [0, 0, 12, 20];
    let mut pair = [0u16; 2];

    b43_phy_ac_chain_pair(dev, site, pair_width, &mut pair);
    let chains = core::cmp::min(hweight8(pair[0] as u8 as u32), 3);
    let limit: u8 = b43_phy_ac_locale_at(&B43_PHY_AC_LEGACY_BW, width, dev.phy.ac.cal_channel);
    if limit != 0 {
        (limit as i32 - OFF_CDD[chains as usize] as i32) as u16
    } else {
        0
    }
}

/// C: phy_ac.c:1656
/// The power offset field of VHT MCS 0-9 per width.
pub fn b43_phy_ac_vht_rate_po(dev: &mut Dev) {
    for bw in B43_PPR_BW_20..B43_PPR_BW_NUM {
        for mcs in 0..B43_PPR_MCS_RATES {
            let v = b43_phy_ac_rate_po(
                &dev.phy.ac,
                b43_ppr_get_mcs(b43_phy_ac_rate_dist(dev), bw, B43_PPR_SISO, mcs),
                0,
            );
            dev.phy.ac.rate_po_vht[bw as usize][mcs as usize] = v;
        }
    }
}

/// C: phy_ac.c:1696
/// Field at +0x0e of the per-rate blocks: each rate's power offset.
pub fn b43_phy_ac_prb_rsp_rate_po(dev: &mut Dev, site: PhyAcChainSite) {
    let bw = b43_ppr_bw(dev.phy.ac.cal_width);
    let w = if dev.phy.ac.txpwr_pass2 { NL80211_CHAN_WIDTH_20 } else { dev.phy.ac.cal_width };
    let cap = b43_phy_ac_legacy_cap(dev, site, w, w);

    for i in 0..B43_PHY_AC_PRB_RSP_RATES.len() {
        let r = B43_PHY_AC_PRB_RSP_RATES[i];
        let cck = b43_is_cck_rate(r.rate as i32);
        let cell = b43_rate_block(dev, r.rate as u16).wrapping_add(B43_AC_RT_RATE_PO);
        let val: u16;

        if cck && b43_ppr_has_cck(&dev.phy.ac.txpwr_spacing) {
            let ac = &dev.phy.ac;
            let v = b43_phy_ac_rate_po(ac, b43_ppr_get_cck(&ac.txpwr_spacing_dist, r.idx as u32), 0);
            dev.phy.ac.rate_po_cck = v;
            val = dev.phy.ac.rate_po_cck;
        } else if cck {
            let v = b43_phy_ac_cck_rate_po(&mut dev.phy.ac);
            dev.phy.ac.rate_po_cck = v;
            val = dev.phy.ac.rate_po_cck;
        } else {
            val = b43_phy_ac_rate_po(
                &dev.phy.ac,
                b43_ppr_get_ofdm(b43_phy_ac_rate_dist(dev), bw, B43_PPR_SISO, r.idx as u32),
                cap,
            );
        }

        if !cck {
            dev.phy.ac.rate_po_ofdm[r.idx as usize] = val;
        }
        // wl writes bits 8:3 only, keeping the rest
        let v = (b43_shm_read16(dev, B43_SHM_SHARED, cell) & 0xfe07) | (val & 0x01f8);
        b43_shm_write16(dev, B43_SHM_SHARED, cell, v);
    }

    b43_phy_ac_vht_rate_po(dev);
}

/// C: phy_ac.c:1751
/// The beacon rate's power offset field.
pub fn b43_phy_ac_beacon_pwr_offset_at(dev: &mut Dev, site: PhyAcChainSite) -> u16 {
    let mut w = dev.phy.ac.cal_width;

    if dev.phy.ac.beacon_cck && b43_ppr_has_cck(&dev.phy.ac.txpwr_spacing) {
        let ac = &dev.phy.ac;
        return b43_phy_ac_rate_po(ac, b43_ppr_get_cck(&ac.txpwr_spacing_dist, 0), 0);
    }

    if w == NL80211_CHAN_WIDTH_80 || dev.phy.ac.txpwr_pass2 {
        w = NL80211_CHAN_WIDTH_20;
    }
    let pair_width = if dev.phy.ac.txpwr_pass2 { w } else { dev.phy.ac.cal_width };
    let cap = b43_phy_ac_legacy_cap(dev, site, w, pair_width);
    b43_phy_ac_rate_po(
        &dev.phy.ac,
        b43_ppr_get_ofdm(b43_phy_ac_rate_dist(dev), b43_ppr_bw(w), B43_PPR_SISO, 0),
        cap,
    )
}

/// C: phy_ac.c:1782
/// shm 0x00ce, the beacon's PHY control word 1.
pub fn b43_phy_ac_beacon_phyctl1(dev: &mut Dev, site: PhyAcChainSite) -> u16 {
    b43_phy_ac_beacon_pwr_offset_at(dev, site) | b43_phy_ac_chanspec_sb(dev.phy.ac.chanspec)
}

/// C: phy_ac.c:1794
/// The beacon's rate class, from the template writer.
pub fn b43_phy_ac_op_beacon_rate_set(dev: &mut Dev, cck: bool) {
    if dev.phy.ac.beacon_cck == cck {
        return;
    }
    dev.phy.ac.beacon_cck = cck;
    if b43_ppr_has_cck(&dev.phy.ac.txpwr_spacing) {
        let v = b43_phy_ac_beacon_phyctl1(dev, B43_PHY_AC_CHAIN_TXPWR);
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPWROFF_AC, v);
    }
}

/// C: phy_ac.c:1807
pub fn b43_phy_ac_shm_mac_config_block(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;
    let coremask = dev.phy.ac.coremask;
    b43_shm_mac_config_block(dev, num_cores, coremask);
}

/// C: phy_ac.c:1828
/// CLASSCTL write with a status_mask update: no peek and no clip detect.
pub fn b43_phy_ac_classctl_write(dev: &mut Dev, arm: bool) {
    let mut val: u16 = B43_PHY_AC_CLASSCTL_WAITEDEN;

    if !arm {
        val |= B43_PHY_AC_CLASSCTL_OFDMEN;
        if b43_current_band(dev) == NL80211_BAND_2GHZ {
            val |= B43_PHY_AC_CLASSCTL_CCKEN;
        }
    }
    b43_phy_maskset(
        dev,
        B43_PHY_AC_CLASSCTL,
        !(B43_PHY_AC_CLASSCTL_CCKEN | B43_PHY_AC_CLASSCTL_OFDMEN | B43_PHY_AC_CLASSCTL_WAITEDEN),
        val,
    );
    dev.phy.ac.status_mask = (dev.phy.ac.status_mask & !B43_PHY_AC_STATE_RX_ANY)
        | if arm {
            B43_PHY_AC_STATE_RX_WAITED
        } else {
            B43_PHY_AC_STATE_RX_WAITED | B43_PHY_AC_STATE_RX_OFDM
        };
}
