// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 1865-3720).


use super::*;

// ---------------------------------------------------------------------------
// Tables, types and #defines of phy_ac.c lines 1865-3720.
// ---------------------------------------------------------------------------

/// `b43_phy_ac_locale_20`: the stock driver's locale at 20 MHz, quarter-dBm.
pub static B43_PHY_AC_LOCALE_20: [PprLocale; 5] = [
    PprLocale { first: 36, last: 48, limit: 62 },
    PprLocale { first: 64, last: 64, limit: 82 },
    PprLocale { first: 100, last: 100, limit: 82 },
    PprLocale { first: 104, last: 128, limit: 90 },
    PprLocale { first: 132, last: 144, limit: 86 },
];

/// `b43_phy_ac_locale_40`
pub static B43_PHY_AC_LOCALE_40: [PprLocale; 3] = [
    PprLocale { first: 36, last: 44, limit: 74 },
    PprLocale { first: 60, last: 60, limit: 66 },
    PprLocale { first: 100, last: 100, limit: 74 },
];

/// `b43_phy_ac_locale_80`
pub static B43_PHY_AC_LOCALE_80: [PprLocale; 2] = [
    PprLocale { first: 36, last: 36, limit: 74 },
    PprLocale { first: 100, last: 100, limit: 82 },
];

/// `b43_phy_ac_locale_bw`, indexed by `b43_ppr_bw()`.
pub static B43_PHY_AC_LOCALE_BW: [PhyAcLocales; 3] = [
    // [B43_PPR_BW_20]
    PhyAcLocales { rows: &B43_PHY_AC_LOCALE_20 },
    // [B43_PPR_BW_40]
    PhyAcLocales { rows: &B43_PHY_AC_LOCALE_40 },
    // [B43_PPR_BW_80]
    PhyAcLocales { rows: &B43_PHY_AC_LOCALE_80 },
];

/// `b43_phy_ac_locale_20in`: the locale's limit for a 20 MHz channel inside
/// a bonded one.
pub static B43_PHY_AC_LOCALE_20IN: [PprLocale; 1] = [PprLocale { first: 36, last: 48, limit: 68 }];

/// `B43_BFL3_FEMCTRL_SUB`
pub const B43_BFL3_FEMCTRL_SUB: u32 = 0x00000007;

/// `b43_phy_ac_fems`: the FEM control table of each verified femctrl/sub
/// pair, with what the board writes before (`pre`) and after (`setup`) it.
pub static B43_PHY_AC_FEMS: [PhyAcFem; 6] = [
    PhyAcFem {
        femctrl: 3,
        sub: 3,
        tbl: [Some(&B43_ACTAB_FEM_FC3_SUB3_C0), Some(&B43_ACTAB_FEM_FC3_SUB3_C1), Some(&B43_ACTAB_FEM_FC3_SUB3_C2)],
        pre: Some(b43_phy_ac_fem3_sub3_pre),
        setup: None,
    },
    PhyAcFem {
        femctrl: 3,
        sub: 0,
        tbl: [Some(&B43_ACTAB_FEM_FC3_SUB0_C0), Some(&B43_ACTAB_FEM_FC3_SUB0_C1), Some(&B43_ACTAB_FEM_FC3_SUB0_C2)],
        pre: Some(b43_phy_ac_fem3_sub0_pre),
        setup: None,
    },
    PhyAcFem {
        femctrl: 3,
        sub: 5,
        tbl: [Some(&B43_ACTAB_FEM_FC3_SUB5_C0), Some(&B43_ACTAB_FEM_FC3_SUB5_C1), Some(&B43_ACTAB_FEM_FC3_SUB5_C2)],
        pre: Some(b43_phy_ac_fem3_pre),
        setup: Some(b43_phy_ac_fem3_sub5_setup),
    },
    PhyAcFem {
        femctrl: 6,
        sub: 0,
        tbl: [Some(&B43_ACTAB_FEM_FEMCTRL6), Some(&B43_ACTAB_FEM_FEMCTRL6), Some(&B43_ACTAB_FEM_FEMCTRL6)],
        pre: None,
        setup: None,
    },
    PhyAcFem {
        femctrl: 2,
        sub: 1,
        tbl: [Some(&B43_ACTAB_FEM_FEM5516_FC1), Some(&B43_ACTAB_FEM_X29C_C1_FC2_SUB1), Some(&B43_ACTAB_FEM_FEM5516_FC1)],
        pre: None,
        setup: Some(b43_phy_ac_fem2_sub1_setup),
    },
    PhyAcFem {
        femctrl: 1,
        sub: 0,
        tbl: [Some(&B43_ACTAB_FEM_FEM5516_FC1), Some(&B43_ACTAB_FEM_FEM5516_FC1), Some(&B43_ACTAB_FEM_FEM5516_FC1)],
        pre: Some(b43_phy_ac_fem_040a_set),
        setup: None,
    },
];

// ---------------------------------------------------------------------------
// Helpers for the C macros these functions use.
// ---------------------------------------------------------------------------

/// `INT_TO_Q52()` (b43.h)
#[allow(non_snake_case)]
const fn INT_TO_Q52(i: i32) -> i32 {
    i << 2
}

/// `ieee80211_get_channel(wl->hw->wiphy, freq)`: the wiphy's channel at
/// `freq` MHz, matched in kHz as `ieee80211_get_channel_khz()` does.
fn ieee80211_get_channel(dev: &Dev, freq: i32) -> Option<&Channel> {
    let khz = freq.wrapping_mul(1000) as u32;

    dev.wiphy_channels
        .iter()
        .find(|c| c.center_freq != 0 && c.center_freq as u32 * 1000 + c.freq_offset as u32 == khz)
}

/// Each chain's state, saved before the idle-TSSI measurement and put back.
#[derive(Clone, Copy, Default)]
struct IdleTssiSt {
    r747: u16,
    r732: u16,
    r733: u16,
    r734: u16,
    r722: u16,
    r727: u16,
    r73c: u16,
    r739: u16,
    r73a: u16,
    r725: u16,
    r4e: u16,
    r166: u16,
    inner: u16,
}

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

/// C: phy_ac.c:1865
/// Peeked CLASSCTL write.
pub fn b43_phy_ac_classctl_write_peeked(dev: &mut Dev, arm: bool) {
    b43_phy_read_log(dev, B43_PHY_AC_CLASSCTL);
    b43_phy_ac_classctl_write(dev, arm);
}

/// C: phy_ac.c:1880
/// The RX gate: CLASSCTL, the ADC hold and the clip detect.
pub fn b43_phy_ac_rx_gate_with_adc_hold(dev: &mut Dev, arm: bool) {
    b43_phy_ac_classctl_write_peeked(dev, arm);
    b43_phy_ac_adc_hold(dev, !arm);
    b43_phy_ac_clip_det(dev, !arm);
}

/// C: phy_ac.c:1895
/// Sampling passes per core of one idle-TSSI measurement.
pub fn b43_phy_ac_idle_tssi_passes(dev: &mut Dev) -> u32 {
    if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80 {
        256
    } else {
        1
    }
}

/// C: phy_ac.c:1905
/// Read back each wired chain's bbmult cell and discard it.
pub fn b43_phy_ac_bbmult_peek(dev: &mut Dev) {
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_actab_read_log(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + 4 * c) as u16, 1);
        b43_phy_ac_tbl_write_gate(dev, false);
    }
}

/// C: phy_ac.c:1919
/// Write `val` into both bbmult cells of `core` under its own gate lock.
pub fn b43_phy_ac_bbmult_write(dev: &mut Dev, core: u32, val: &[u16]) {
    let saved = b43_phy_ac_tbl_write_lock(dev);

    b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + 4 * core) as u16, 16, 1, val);
    b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0073 + 4 * core) as u16, 16, 1, val);
    b43_phy_ac_tbl_write_unlock(dev, saved);
}

/// C: phy_ac.c:1939
pub fn b43_phy_ac_meas_ctl_save(dev: &mut Dev, ctl: &mut PhyAcMeasCtl) {
    ctl.r040f = b43_phy_read(dev, 0x040f);
    b43_phy_maskset(dev, 0x040f, !0x0200, 0);
    ctl.r0394 = b43_phy_read(dev, 0x0394);
    ctl.r0393 = b43_phy_read(dev, 0x0393);
}

/// C: phy_ac.c:1948
pub fn b43_phy_ac_meas_ctl_restore(dev: &mut Dev, ctl: &PhyAcMeasCtl) {
    b43_phy_write(dev, 0x0394, ctl.r0394);
    b43_phy_write(dev, 0x0393, ctl.r0393);
    b43_phy_write(dev, 0x040f, ctl.r040f);
}

/// C: phy_ac.c:1967
/// Idle-TSSI: measure and commit the per-core base index.
pub fn b43_phy_ac_idle_tssi_meas(dev: &mut Dev) {
    static ZERO: u16 = 0;

    if !b43_phy_ac_may_calibrate_tx(dev) {
        return;
    }
    let mut st = [IdleTssiSt::default(); B43_PHY_AC_MAX_CORES as usize];
    let mut r013: u16 = 0;
    let mut r012: u16 = 0;
    let mut r464: u16;
    let mut idle_tssi: u16;

    // Enable the TSSI path on each chain.
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        b43_phy_maskset(dev, 0x0072, !0x0004, 0x0004);
        b43_phy_maskset(dev, (0x0727 + c * 0x200) as u16, !0x0004, 0x0004);
        b43_phy_maskset(dev, (0x073c + c * 0x200) as u16, !0x0010, 0x0000);
    }
    b43_phy_ac_radio_percore_setup_1(dev);
    let seq_mode = b43_phy_read_log(dev, B43_PHY_AC_RF_SEQ_MODE);
    let coremask = dev.phy.ac.coremask;
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x0007, coremask as u16);
    let coremask = dev.phy.ac.coremask;
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x7000, (coremask << 12) as u16);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        let p = (core * 0x0200) as u16;
        let mut ctl = PhyAcMeasCtl::default();
        let cm = dev.phy.ac.coremask;
        let nc = dev.phy.ac.num_cores as u32;

        let gate = b43_phy_read(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
        b43_phy_ac_meas_ctl_save(dev, &mut ctl);
        b43_phy_ac_tbl_write_gate(dev, true);

        // Save each chain's bbmult and gain state.
        for c in set_bits(cm, nc) {
            let s = (c * 0x200) as u16;
            let ci = c as usize;
            let mut bbmult = dev.phy.ac.bbmult_saved[ci];

            b43_actab_read_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x63 + 4 * c) as u16, 16, 1, &mut bbmult);
            dev.phy.ac.bbmult_saved[ci] = bbmult;
            st[ci].r747 = b43_phy_read(dev, 0x0747 + s);
            st[ci].r732 = b43_phy_read(dev, 0x0732 + s);
            st[ci].r733 = b43_phy_read(dev, 0x0733 + s);
            st[ci].r734 = b43_phy_read(dev, 0x0734 + s);
            st[ci].r722 = b43_phy_read(dev, 0x0722 + s);
            st[ci].r727 = b43_phy_read(dev, 0x0727 + s);
            st[ci].r73c = b43_phy_read(dev, 0x073c + s);
        }

        // Quiet every chain: gains, bbmult and the TSSI radio path.
        for c in set_bits(cm, nc) {
            let s = (c * 0x200) as u16;
            let ci = c as usize;

            b43_phy_write(dev, 0x0732 + s, 0x0000);
            b43_phy_write(dev, 0x0733 + s, 0x0000);
            b43_phy_write(dev, 0x0747 + s, 0x0000);
            b43_phy_maskset(dev, 0x0734 + s, !0x0038, 0);
            b43_phy_maskset(dev, 0x0722 + s, !0x0001, 0x0001);
            b43_phy_maskset(dev, 0x0722 + s, !0x0008, 0x0008);
            let inner = b43_phy_ac_tbl_write_lock(dev);
            b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + 4 * c) as u16, 16, 1, &ZERO);
            b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0073 + 4 * c) as u16, 16, 1, &ZERO);
            b43_phy_ac_tbl_write_unlock(dev, inner);
            st[ci].r4e = b43_radio_read(dev, 0x004e + s);
            st[ci].r166 = b43_radio_read(dev, 0x0166 + s);
            b43_actab_read_log(dev, B43_ACTAB_RFSEQ as u16, (0x017e + 0x10 * c) as u16, 1);
            b43_radio_maskset(dev, 0x004e + s, !0x0e00, 0);
            b43_radio_maskset(dev, 0x0166 + s, !0x0002, 0x0002);
        }

        // The bbmult cells as they stand mid-sequence, written back.
        b43_phy_ac_tbl_write_unlock(dev, gate);
        fsleep(dev, 100);
        for c in set_bits(cm, nc) {
            b43_actab_read_bulk(
                dev,
                B43_ACTAB_IQLOCAL as u16,
                (0x0063 + 4 * c) as u16,
                16,
                1,
                &mut st[c as usize].inner,
            );
            b43_phy_ac_tbl_write_gate(dev, false);
        }
        for c in set_bits(cm, nc) {
            b43_phy_ac_bbmult_write(dev, c, core::slice::from_ref(&st[c as usize].inner));
        }

        b43_phy_ac_cca_pulse(dev);
        b43_phy_ac_run_samples(dev, 0x0000, false);
        fsleep(dev, 100);

        // Gain override on every chain, then put back in reverse.
        for c in set_bits(cm, nc) {
            let s = (c * 0x200) as u16;
            let ci = c as usize;

            st[ci].r739 = b43_phy_read(dev, B43_PHY_AC_AFE_C1_OVER + s);
            b43_phy_write(dev, B43_PHY_AC_AFE_C1_OVER + s, st[ci].r739 | 0x0080);
            st[ci].r73a = b43_phy_read(dev, 0x073a + s);
            b43_phy_write(dev, 0x073a + s, st[ci].r73a);
            st[ci].r725 = b43_phy_read(dev, B43_PHY_AC_AFE_C1 + s);
            b43_phy_write(dev, B43_PHY_AC_AFE_C1 + s, st[ci].r725 | 0x0004);
        }
        udelay(dev, 1);
        let mut c = dev.phy.ac.num_cores as u32;
        while c > 0 {
            c -= 1;
            let s = (c * 0x200) as u16;
            let ci = c as usize;

            if dev.phy.ac.coremask & (1 << c) == 0 {
                continue;
            }
            b43_phy_write(dev, B43_PHY_AC_AFE_C1 + s, st[ci].r725);
            b43_phy_write(dev, 0x073a + s, st[ci].r73a);
            b43_phy_write(dev, B43_PHY_AC_AFE_C1_OVER + s, st[ci].r739);
        }
        fsleep(dev, 100);

        // Sample the measurement and average it; a zero pass is dropped.
        {
            let passes = b43_phy_ac_idle_tssi_passes(dev);
            let mut sum: u32 = 0;

            for _ in 0..passes {
                let r0393 = b43_phy_read(dev, 0x0393);

                b43_phy_write(dev, 0x0394, (0x0110 | core) as u16);
                b43_phy_write(dev, 0x0393, r0393 | 0x8000);

                r013 = b43_phy_read(dev, 0x0013);
                r012 = b43_phy_read(dev, 0x0012);

                if r012 & B43_PHY_AC_IDLE_TSSI_MEAS == 0 {
                    continue;
                }
                sum += ((r012 & B43_PHY_AC_IDLE_TSSI_MEAS) >> 2) as u32;
            }

            idle_tssi = (B43_PHY_AC_IDLE_TSSI_BASE as u32 + sum / passes) as u16;
        }
        r464 = b43_phy_read(dev, 0x0464);
        b43_phy_set(dev, B43_PHY_AC_SAMP_PLAY_CTL, B43_PHY_AC_SAMP_PLAY_STOP);
        b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !0x0004);
        for c in set_bits(cm, nc) {
            b43_phy_ac_bbmult_write(dev, c, core::slice::from_ref(&ZERO));
        }
        b43_phy_ac_cca_pulse(dev);

        // Put every chain back as it was.
        for c in set_bits(cm, nc) {
            let s = (c * 0x200) as u16;
            let ci = c as usize;

            b43_phy_write(dev, 0x0732 + s, st[ci].r732);
            b43_phy_write(dev, 0x0733 + s, st[ci].r733);
            b43_phy_write(dev, 0x0747 + s, st[ci].r747);
            b43_phy_write(dev, 0x0722 + s, st[ci].r722);
            b43_phy_write(dev, 0x0734 + s, st[ci].r734);
            b43_phy_write(dev, 0x0727 + s, st[ci].r727);
            b43_phy_write(dev, 0x073c + s, st[ci].r73c);
            let bbmult = dev.phy.ac.bbmult_saved[ci];
            b43_phy_ac_bbmult_write(dev, c, &[bbmult]);
            b43_radio_write(dev, 0x004e + s, st[ci].r4e);
            b43_radio_write(dev, 0x0166 + s, st[ci].r166);
        }
        b43_phy_ac_tbl_write_gate(dev, true);
        b43_phy_ac_meas_ctl_restore(dev, &ctl);
        b43_phy_ac_tbl_write_gate(dev, false);

        // The base index, 0x200 + the mean of the measurement field / 4.
        let base_index = idle_tssi & 0x03ff;
        b43_phy_maskset(dev, 0x0645 + p, !0x03ff, base_index);

        hw_dbg!(
            "phy-ac: idle-tssi c{} meas: 0x013=0x{:04x} 0x012=0x{:04x} 0x464=0x{:04x} radio 0x4e=0x{:04x} 0x166=0x{:04x} prog=0x{:04x}\n",
            core,
            r013,
            r012,
            r464,
            st[core as usize].r4e,
            st[core as usize].r166,
            base_index
        );
    }

    b43_phy_write(dev, B43_PHY_AC_RF_SEQ_MODE, seq_mode);
    b43_phy_ac_rx_gate_with_adc_hold(dev, false);
}

/// C: phy_ac.c:2300
pub fn b43_phy_ac_locale_ceiling(ac: &mut PhyAc) -> u16 {
    b43_phy_ac_locale_at(&B43_PHY_AC_LOCALE_BW, ac.cal_width, ac.cal_channel) as u16
}

/// C: phy_ac.c:2306
pub fn b43_phy_ac_locale_20in_ceiling(ac: &mut PhyAc) -> u16 {
    if ac.cal_width == NL80211_CHAN_WIDTH_20 {
        return 0;
    }
    b43_ppr_locale_limit(&B43_PHY_AC_LOCALE_20IN, B43_PHY_AC_LOCALE_20IN.len() as u32, ac.cal_channel) as u16
}

/// C: phy_ac.c:2330
/// Regulatory ceiling of the configuration in quarter-dBm, 0 when none
/// applies.
pub fn b43_phy_ac_reg_ceiling(dev: &mut Dev) -> u16 {
    let mut best: i32 = i32::MAX;

    // `!chandef->chan`: no channel configured yet.
    if dev.conf.chandef.chan.center_freq == 0 {
        return 0;
    }

    let span: u32 = 1 << b43_ppr_bw(dev.phy.ac.cal_width);
    let antgain = b43_phy_ac_antgain(dev);

    // Every 20 MHz channel of the block, from the lowest up.
    let low: u32 = (dev.phy.ac.cal_freq as u32).wrapping_sub(10 * (span - 1));
    for i in 0..span {
        let sub = match ieee80211_get_channel(dev, low.wrapping_add(20 * i) as i32) {
            Some(sub) => sub,
            None => continue,
        };
        if sub.max_power <= 0 {
            continue;
        }

        let mut lim = INT_TO_Q52(sub.max_power).wrapping_sub(antgain);
        if lim < 0 {
            lim = 0;
        }
        if lim < best {
            best = lim;
        }
    }

    // The configured TX power, already capped to the channel's limit.
    if dev.phy.desired_txpower > 0 {
        let mut lim = INT_TO_Q52(dev.phy.desired_txpower).wrapping_sub(antgain);

        if lim < 0 {
            lim = 0;
        }
        if lim < best {
            best = lim;
        }
    }

    {
        let mut locale = b43_phy_ac_locale_ceiling(&mut dev.phy.ac);

        if locale != 0 && (locale as i32) < best {
            best = locale as i32;
        }
        if dev.phy.ac.txpwr_pass2 {
            locale = b43_phy_ac_locale_20in_ceiling(&mut dev.phy.ac);
            if locale != 0 && (locale as i32) < best {
                best = locale as i32;
            }
        }
    }
    if best == i32::MAX {
        0
    } else {
        best as u16
    }
}

/// C: phy_ac.c:2419
/// TX power target: the per-rate table and its maximum per core. Returns
/// whether the target changed since the last computation.
pub fn b43_phy_ac_txpwr_recalc(dev: &mut Dev) -> bool {
    let sb = b43_ppr_sprom_r11_subband(dev.phy.ac.cal_channel, dev.phy.ac.cal_width);
    let ceiling = b43_phy_ac_reg_ceiling(dev);

    if dev.phy.ac.txpwr_calc_chan == dev.phy.ac.cal_channel
        && dev.phy.ac.txpwr_calc_width == dev.phy.ac.cal_width
        && dev.phy.ac.txpwr_calc_ceiling == ceiling
    {
        return false;
    }

    let coremask = dev.phy.ac.coremask as u8;
    let num_cores = dev.phy.ac.num_cores as u32;
    let chan = dev.phy.ac.cal_channel;
    let width = dev.phy.ac.cal_width;
    let maxp = b43_ppr_load_sprom_r11(
        &mut dev.phy.ac.txpwr_ppr,
        &dev.bus.sprom,
        coremask,
        num_cores,
        chan,
        width,
        core::cmp::min(ceiling, 0xff) as u8,
    );
    b43_ppr_load_sprom_r11_spacing(&mut dev.phy.ac.txpwr_spacing, &dev.bus.sprom, chan, width);
    if maxp == 0 {
        hw_warn!(
            "AC-PHY: maxp5ga is 0 for the sub-band of channel {}: the SROM declares no power, target at the floor\n",
            dev.phy.ac.cal_channel
        );
    }
    b43_ppr_add(&mut dev.phy.ac.txpwr_ppr, -6);
    b43_ppr_apply_min(&mut dev.phy.ac.txpwr_ppr, INT_TO_Q52(1) as u8);
    let max = b43_ppr_get_max(&dev.phy.ac.txpwr_ppr);
    {
        let ac = &mut dev.phy.ac;

        b43_ppr_dist(&ac.txpwr_ppr, max, &mut ac.txpwr_dist);
        let spacing_max = b43_ppr_get_max(&ac.txpwr_spacing);
        b43_ppr_dist(&ac.txpwr_spacing, spacing_max, &mut ac.txpwr_spacing_dist);
    }

    dev.phy.ac.txpwr_maxp = maxp;

    // Once per load: the C driver repeats it at every interface start.
    static SUBBAND_PO_WARNED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if b43_ppr_sprom_r11_has_subband_po(&dev.bus.sprom)
        && dev.phy.ac.txpwr_calc_chan == 0
        && !SUBBAND_PO_WARNED.swap(true, core::sync::atomic::Ordering::Relaxed)
    {
        hw_warn!(
            "AC-PHY: the SROM has explicit sub-band row offsets (sb*/dot11agdup*/mcslr*), which are not applied: the 40/80 MHz power target may differ\n"
        );
    }

    let mut core: usize = 0;
    while core < dev.phy.ac.num_cores as usize {
        let pi = &dev.bus.sprom.core_pwr_info[core];
        let own = if dev.phy.ac.cal_channel <= 14 { pi.maxp2ga } else { pi.maxp5ga[sb as usize] };
        let mut target = max;

        if own > maxp {
            target = core::cmp::min(max as u32 + (own - maxp) as u32, 0x7f) as u8;
        }
        dev.phy.ac.txpwr_max[core] = target;
        core += 1;
    }

    dev.phy.ac.txpwr_calc_chan = dev.phy.ac.cal_channel;
    dev.phy.ac.txpwr_calc_width = dev.phy.ac.cal_width;
    dev.phy.ac.txpwr_calc_ceiling = ceiling;

    true
}

/// C: phy_ac.c:2484
/// The per-core target registers, from the highest core down.
pub fn b43_phy_ac_txpwr_target_write(dev: &mut Dev) {
    let mut cr = dev.phy.ac.num_cores as u32;

    while cr > 0 {
        cr -= 1;
        if (dev.phy.ac.coremask >> cr) & 1 == 0 {
            continue;
        }
        let target = dev.phy.ac.txpwr_max[cr as usize] as u16;
        b43_phy_maskset(dev, (0x0646 + cr * 0x0200) as u16, !0x00ff, target);
    }
}

/// C: phy_ac.c:2507
/// est_pwr transfer function of one core, 128 entries capped at 0x7f.
pub fn b43_phy_ac_est_pwr_lut(dev: &mut Dev, core: u32, grp: u32, lut: &mut [u16]) {
    struct PwrdetDef {
        a1: i16,
        b0: i16,
        b1: i16,
    }
    static PWRDET_DEF: [PwrdetDef; 3] = [
        PwrdetDef { a1: 0xff49u16 as i16, b0: 0x12d9u16 as i16, b1: 0xfd99u16 as i16 },
        PwrdetDef { a1: 0xff54u16 as i16, b0: 0x1212u16 as i16, b1: 0xfd89u16 as i16 },
        PwrdetDef { a1: 0xff53u16 as i16, b0: 0x11b7u16 as i16, b1: 0xfdc0u16 as i16 },
    ];
    let pw = &dev.bus.sprom.core_pwr_info[core as usize];
    let pa: [u16; 3] = if b43_current_band(dev) == NL80211_BAND_2GHZ {
        pw.pa2ga
    } else {
        let g = (grp * 3) as usize;
        [pw.pa5ga[g], pw.pa5ga[g + 1], pw.pa5ga[g + 2]]
    };
    let a1: i16;
    let b0: i16;
    let b1: i16;

    if pa[0] != 0 || pa[1] != 0 || pa[2] != 0 {
        a1 = pa[0] as i16;
        b0 = pa[1] as i16;
        b1 = pa[2] as i16;
    } else {
        a1 = PWRDET_DEF[core as usize].a1;
        b0 = PWRDET_DEF[core as usize].b0;
        b1 = PWRDET_DEF[core as usize].b1;
    }

    for (j, v) in lut.iter_mut().take(128).enumerate() {
        *v = (core::cmp::min(b43_ppr_est_pwr(a1, b0, b1, j as u32), 0x7f) & 0xff) as u16;
    }
}

/// C: phy_ac.c:2546
/// The programming half of txpwrctrl_setup() for sub-band `grp`.
pub fn b43_phy_ac_txpwrctrl_program(dev: &mut Dev, grp: u32) {
    let num_cores = dev.phy.ac.num_cores as u32;
    let mut ppr = [0u32; 24];

    // Table 0x21: the power-detector offsets by rate group, a byte per core.
    for core in set_bits(dev.phy.ac.coremask, num_cores) {
        let sp = &dev.bus.sprom;

        if b43_current_band(dev) == NL80211_BAND_2GHZ {
            if sp.pdoffset2g40mvalid != 0 {
                break;
            }
            ppr[5] |= ((sign_extend32(sp.pdoffset2g40ma[core as usize] as u32, 3) as u8) as u32) << (8 * core);
            continue;
        }

        let o40 = ((sp.pdoffset40ma[core as usize] as u32) >> (4 * grp)) & 0xf;
        let o80 = ((sp.pdoffset80ma[core as usize] as u32) >> (4 * grp)) & 0xf;
        ppr[1] |= o40 << (8 * core);
        ppr[5] |= o40 << (8 * core);
        ppr[6] |= o40 << (8 * core);
        ppr[10] |= o80 << (8 * core);
    }

    b43_phy_maskset(dev, 0x0072, !0x0001, 0x0001);
    b43_phy_maskset(dev, 0x0070, !0x8000, 0);
    b43_phy_maskset(dev, 0x0070, !0x0100, 0x0100);
    b43_phy_maskset(dev, 0x0072, !0x4000, 0);
    b43_phy_maskset(dev, 0x0072, !0x4000, 0x4000);
    b43_phy_maskset(dev, 0x0070, !0x8000, 0);

    // Per-core current index: 0x14.
    for core in set_bits(dev.phy.ac.coremask, num_cores) {
        b43_phy_maskset(dev, (0x0644 + core * 0x0200) as u16, !0x007f, 0x0014);
    }

    // Target power and control bits: 0xc8.
    b43_phy_maskset(dev, 0x0071, !0x00ff, 0x00c8);
    b43_phy_maskset(dev, 0x0071, !0x0700, 0x0400);
    b43_phy_maskset(dev, 0x0070, !0x0800, 0);
    b43_phy_maskset(dev, 0x0070, !0x0400, 0x0400);

    b43_phy_ac_txpwr_target_write(dev);

    // Per-core est_pwr LUT, then the per-rate offsets.
    for core in set_bits(dev.phy.ac.coremask, num_cores) {
        let mut lut = [0u16; 128];

        b43_phy_ac_est_pwr_lut(dev, core, grp, &mut lut);
        b43_actab_write_bulk(dev, B43_ACTAB_ESTPWR(core), 0, 16, 128, &lut);
    }
    b43_actab_write_bulk(dev, 0x21, 0, 32, 24, &ppr);
}

/// C: phy_ac.c:2632
pub fn b43_phy_ac_txpwrctrl_setup(dev: &mut Dev, freq: u16) {
    let grp = b43_phy_ac_pa5g_group(dev, freq);

    dev.phy.ac.pa5g_grp = grp as u8;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_RX_WAITED | B43_PHY_AC_STATE_RX_OFDM,
        B43_PHY_AC_STATE_RX_CCK | B43_PHY_AC_STATE_CLIP_ALL_DIS | B43_PHY_AC_STATE_CCA_RESET | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_txpwrctrl_setup",
    ) {
        return;
    }

    b43_phy_ac_txpwrctrl_program(dev, grp);
}

/// C: phy_ac.c:2666
/// Program the per-chain TX gain from the open-loop txgain LUT at `idx`.
pub fn b43_phy_ac_txpwr_by_index(dev: &mut Dev, idx: u8) {
    static BBMULT_LO: [u16; 3] = [0x0063, 0x0067, 0x006b];
    static BBMULT_HI: [u16; 3] = [0x0073, 0x0077, 0x007b];

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_txpwr_by_index",
    ) {
        return;
    }

    let saved = b43_phy_ac_tbl_write_lock(dev);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores as u32) {
        let e = b43_actab_get_tx_gain_table(dev).get(idx as usize).copied().unwrap_or([0; 3]);
        let bbmult: u16 = e[0] & 0x00ff;
        let g0: u16 = (e[0] >> 8) | ((e[1] & 0x00ff) << 8);
        let g1: u16 = (e[1] >> 8) | ((e[2] & 0x00ff) << 8);
        let g2: u16 = e[2] >> 8;

        // The gain code, three RFSEQ cells.
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (core + 0x0100) as u16, 16, 1, &g0);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (core + 0x0103) as u16, 16, 1, &g1);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (core + 0x0106) as u16, 16, 1, &g2);

        // bbmult, both IQLOCAL cells, under a nested lock.
        let inner = b43_phy_ac_tbl_write_lock(dev);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, BBMULT_LO[core as usize], 16, 1, &bbmult);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, BBMULT_HI[core as usize], 16, 1, &bbmult);
        b43_phy_ac_tbl_write_unlock(dev, inner);

        hw_dbg!(
            "phy-ac: txpwr_by_index core {} idx {} gain {:04x}/{:04x}/{:04x} bbmult {:02x}\n",
            core,
            idx,
            g0,
            g1,
            g2,
            bbmult
        );
    }

    b43_phy_ac_tbl_write_unlock(dev, saved);
}

/// C: phy_ac.c:2723
/// Run one RF sequencer command; false on timeout.
pub fn b43_phy_ac_force_rf_sequence(dev: &mut Dev, rf_seq: u16) -> bool {
    let rfctl1 = b43_phy_read_log(dev, B43_PHY_AC_RFCTL1);
    let gate = b43_phy_read_log(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);

    b43_phy_maskset(
        dev,
        B43_PHY_AC_REG_TBL_WRITE_GATE,
        !B43_PHY_AC_RF_SEQ_OVERRIDE_GATE,
        B43_PHY_AC_RF_SEQ_OVERRIDE_GATE,
    );
    b43_phy_set(dev, B43_PHY_AC_RFCTL1, 0x0003);
    b43_phy_set(dev, B43_PHY_AC_RF_SEQ_TRIG, rf_seq);

    let done = b43_phy_ac_rfseq_wait_done(dev, rf_seq, B43_PHY_AC_RF_SEQ_FORCE_TURNS as u32);
    if !done {
        hw_err!("AC-PHY: RF sequence 0x{:04x} timeout\n", rf_seq);
    }

    b43_phy_write(dev, B43_PHY_AC_RFCTL1, rfctl1);
    b43_phy_write(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, gate);
    done
}

/// C: phy_ac.c:2752
/// Play `nsamp` + 1 samples of the loaded tone, looping.
pub fn b43_phy_ac_run_samples(dev: &mut Dev, nsamp: u16, iqmode: bool) {
    b43_phy_mask(dev, 0x0471, !0x0001);
    b43_phy_write(dev, B43_PHY_AC_SAMP_PLAY_NSAMP, nsamp);
    b43_phy_write(dev, B43_PHY_AC_SAMP_PLAY_LOOPS, 0xffff);
    b43_phy_write(dev, B43_PHY_AC_SAMP_PLAY_WAIT, 0x003c);
    let rfctl1 = b43_phy_read_log(dev, B43_PHY_AC_RFCTL1);
    b43_phy_set(dev, B43_PHY_AC_RFCTL1, 0x0001);
    b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !0x0004);
    b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !B43_PHY_AC_SAMP_PLAY_START);
    b43_phy_mask(dev, 0x0382, !0xc000);
    if iqmode {
        b43_phy_set(dev, 0x0382, 0x8000);
    } else {
        b43_phy_set(dev, B43_PHY_AC_SAMP_PLAY_CTL, B43_PHY_AC_SAMP_PLAY_START);
    }

    if !b43_phy_ac_rfseq_wait_done(dev, 0x0001, B43_PHY_AC_RUN_SAMPLES_TURNS as u32) {
        hw_err!("AC-PHY: sample play timeout\n");
    }

    b43_phy_write(dev, B43_PHY_AC_RFCTL1, rfctl1);
}

/// C: phy_ac.c:2810
/// CCA reset strobe: pulse BBCFG RSTCCA with the PHY clock forced.
pub fn b43_phy_ac_cca_pulse(dev: &mut Dev) {
    b43_phy_ac_force_clock(dev, true);
    b43_phy_maskset(dev, B43_PHY_AC_BBCFG, !B43_PHY_AC_BBCFG_RSTCCA, B43_PHY_AC_BBCFG_RSTCCA);
    dev.phy.ac.status_mask |= B43_PHY_AC_STATE_CCA_RESET;
    udelay(dev, 1);
    b43_phy_maskset(dev, B43_PHY_AC_BBCFG, !B43_PHY_AC_BBCFG_RSTCCA, 0);
    dev.phy.ac.status_mask &= !B43_PHY_AC_STATE_CCA_RESET;
    b43_phy_ac_force_clock(dev, false);
    udelay(dev, 2);
}

/// C: phy_ac.c:2836
/// Reset the CCA state machine; see `b43_phy_ac_cca_pulse()`.
pub fn b43_phy_ac_reset_cca(dev: &mut Dev) {
    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:2855
/// Clip detector enable/disable on every silicon core.
pub fn b43_phy_ac_clip_det(dev: &mut Dev, enable: bool) {
    let mut core: u32 = 0;

    while core < dev.phy.ac.num_cores as u32 {
        let bit = ((B43_PHY_AC_STATE_CLIP_C0_DIS as u32) << core) as u16;
        let reg = (0x06d4 + core * 0x200) as u16;

        if enable {
            b43_phy_mask(dev, reg, !0x4000);
            dev.phy.ac.status_mask &= !bit;
        } else {
            b43_phy_set(dev, reg, 0x4000);
            dev.phy.ac.status_mask |= bit;
        }
        core += 1;
    }
}

/// C: phy_ac.c:2896
/// Quiesce the PHY at the start of every set_channel.
pub fn b43_phy_ac_channel_switch_prep(dev: &mut Dev) {
    // A: gate override and bandctl, after a save of 0x019e.
    dev.phy.ac.gate_prep_saved = b43_phy_read_log(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
    b43_phy_maskset(
        dev,
        B43_PHY_AC_REG_TBL_WRITE_GATE,
        !B43_PHY_AC_RF_SEQ_OVERRIDE_GATE,
        B43_PHY_AC_RF_SEQ_OVERRIDE_GATE,
    );
    let band = if b43_current_band(dev) == NL80211_BAND_5GHZ { B43_PHY_AC_BANDCTL_5GHZ } else { 0 };
    b43_phy_maskset(dev, B43_PHY_AC_BANDCTL, !B43_PHY_AC_BANDCTL_5GHZ, band);

    // B: classifier setup, a peek then a plain write, armed.
    {
        let cur = b43_phy_read_log(dev, B43_PHY_AC_CLASSCTL);
        let next = (cur & !0x0007) | B43_PHY_AC_CLASSCTL_WAITEDEN;

        hw_dbg!("phy-ac: channel_switch_prep CLASSCTL 0x{:04x} -> 0x{:04x}\n", cur, next);
        b43_phy_write(dev, B43_PHY_AC_CLASSCTL, next);
    }

    // C: release the ADC hold.
    b43_phy_ac_adc_hold(dev, false);

    // D: per-core clip detect disable.
    b43_phy_ac_clip_det(dev, false);

    // E: extra reset.
    b43_phy_write(dev, 0x0339, 0x0000);

    // F: CCA reset.
    b43_phy_ac_reset_cca(dev);

    dev.phy.ac.status_mask = (dev.phy.ac.status_mask & !B43_PHY_AC_STATE_RX_ANY) | B43_PHY_AC_STATE_RX_WAITED;
}

/// C: phy_ac.c:2963
/// Quiesce the silicon RX cores the board does not wire.
pub fn b43_phy_ac_rxcore_setstate(dev: &mut Dev, coremask: u8) {
    let saved_401 = b43_phy_read_log(dev, B43_PHY_AC_RF_SEQ_MODE);
    let saved_400 = b43_phy_read_log(dev, B43_PHY_AC_RFCTL1);
    let rxgain_ovr = b43_phy_read_log(dev, 0x06d8);

    b43_phy_write(dev, 0x16d8, 0xffff);
    fsleep(dev, 6000);

    b43_phy_maskset(dev, 0x0160, !0x0007, coremask as u16);
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x0070, (coremask as u16) << 4);
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x7000, 0x7000);
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x0007, 0x0000);
    b43_phy_maskset(dev, B43_PHY_AC_RFCTL1, !0x0001, 0x0001);

    b43_phy_ac_force_rf_sequence(dev, B43_PHY_AC_RF_SEQ_RX2TX);
    b43_phy_ac_force_rf_sequence(dev, B43_PHY_AC_RF_SEQ_TX2RX);

    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x0007, coremask as u16);
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x7000, saved_401 & 0x7000);
    b43_phy_write(dev, B43_PHY_AC_RFCTL1, saved_400);

    b43_phy_write(dev, 0x16d8, rxgain_ovr);
}

/// C: phy_ac.c:3055
pub fn b43_phy_ac_fem_040a_set(dev: &mut Dev) {
    b43_phy_set(dev, 0x040a, 0x0100);
}

/// C: phy_ac.c:3067
/// What the MacBookAir6,1 writes after its FEM table.
pub fn b43_phy_ac_fem2_sub1_setup(dev: &mut Dev) {
    b43_phy_ac_fem_040a_set(dev);
    b43_phy_write(dev, 0x0414, 0x0555);
    b43_phy_ac_chipctl_set(dev, 0x00000008);
}

/// C: phy_ac.c:3086
/// Before the table, both femctrl 3 sub-types.
pub fn b43_phy_ac_fem3_pre(dev: &mut Dev) {
    b43_phy_mask(dev, 0x040a, !0x0100);
    dev.bus.chipco_regctl_maskset(0, !0x4u32, 0x4);
}

/// C: phy_ac.c:3103
pub fn b43_phy_ac_fem3_sub0_pre(dev: &mut Dev) {
    b43_phy_ac_fem3_pre(dev);
    b43_phy_ac_chipctl_set(dev, 0x00000010);
}

/// C: phy_ac.c:3119
pub fn b43_phy_ac_fem3_sub3_pre(dev: &mut Dev) {
    b43_phy_ac_fem3_pre(dev);
    dev.bus.cc_mask32(bcma::BCMN_CC_CHIPCTL, !0x10u32);
}

/// C: phy_ac.c:3130
pub fn b43_phy_ac_fem3_sub5_setup(dev: &mut Dev) {
    b43_phy_ac_chipctl_set(dev, 0x00000030);
}

/// C: phy_ac.c:3151
pub fn b43_phy_ac_fem_lookup(dev: &mut Dev) -> Option<&'static PhyAcFem> {
    let sprom = &dev.bus.sprom;
    let sub = (sprom.boardflags3 & B43_BFL3_FEMCTRL_SUB) as u8;

    for fem in B43_PHY_AC_FEMS.iter() {
        if fem.femctrl == sprom.femctrl && fem.sub == sub {
            return Some(fem);
        }
    }
    None
}

/// C: phy_ac.c:3171
/// Load the board's FEM control table inside the table-write gate.
pub fn b43_phy_ac_set_regtbl_on_femctrl(dev: &mut Dev) {
    let fem = match b43_phy_ac_fem_lookup(dev) {
        Some(fem) => fem,
        None => {
            hw_warn!(
                "AC-PHY: femctrl={} femctrl_sub={} not supported: no FEM control table verified for it, so none is loaded; another board's table could damage the front end\n",
                dev.bus.sprom.femctrl,
                dev.bus.sprom.boardflags3 & B43_BFL3_FEMCTRL_SUB
            );
            return;
        }
    };

    // Verified only on phy rev 1.
    if dev.phy.rev != 1 {
        return;
    }

    let saved = b43_phy_ac_tbl_write_lock(dev);

    if let Some(pre) = fem.pre {
        pre(dev);
    }

    let mut core: u8 = 0;
    while core < core::cmp::min(dev.phy.ac.num_cores, fem.tbl.len() as u8) {
        let data = match fem.tbl[core as usize] {
            Some(tbl) => ActabData::U8(tbl),
            None => ActabData::Zero,
        };

        b43_actab_write_bulk(dev, B43_ACTAB_FEMCTRL as u16, (0x20 * core as u32) as u16, 8, 32, data);
        core += 1;
    }

    if let Some(setup) = fem.setup {
        setup(dev);
    }

    // Bluetooth coexistence: chipcommon chipcontrol bit 24.
    if dev.bus.sprom.boardflags_lo as u32 & B43_BFL_BTCOEXIST != 0 {
        b43_phy_ac_chipctl_set(dev, 0x01000000);
    }

    // First TX-to-RX sequencer delay, RFSEQ cell 0x80.
    if dev.board_type != 0xa9c6
        && dev.board_type != 0xaa52
        && (dev.bus.sprom.boardflags2_hi
            & if b43_current_band(dev) == NL80211_BAND_2GHZ { 0x0010 } else { 0x0020 })
            != 0
    {
        static TX2RX_DLY0: u16 = 0x0078;

        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, 0x0080, 16, 1, &TX2RX_DLY0);
    }

    b43_phy_ac_tbl_write_unlock(dev, saved);
}

/// C: phy_ac.c:3252
/// Analog TX-LPF setup: rewrite the selected fields of each selected
/// stage's 25-bit table-7 word (`f* >= 0` only), the gate held.
pub fn b43_phy_ac_set_analog_tx_lpf_locked(dev: &mut Dev, stages: u16, f0: i32, f6: i32, f3: i32, f9: i32, f17: i32, only_core: u32) {
    static LO_OFF: [u16; 3] = [0x142, 0x152, 0x162];
    static HI_OFF: [u16; 3] = [0x362, 0x372, 0x382];
    let num_cores = dev.phy.ac.num_cores;

    for core in set_bits(dev.phy.ac.coremask, num_cores as u32) {
        if only_core != 0xffffffff && core != only_core {
            continue;
        }

        let mut off_lo = LO_OFF[core as usize];
        let mut off_hi = HI_OFF[core as usize];

        let mut stage: u32 = 0;
        while stage < 9 {
            if stages as u32 & (1 << stage) != 0 {
                let mut lo: u16 = 0;
                let mut hi: u16 = 0;

                b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off_lo, 16, 1, &mut lo);
                b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off_hi, 16, 1, &mut hi);
                let mut v: u32 = ((hi as u32) << 16) | lo as u32;

                if f0 >= 0 {
                    v = (f0 as u32) | (v & 0x1fffff8);
                }
                if f3 >= 0 {
                    v = (v & 0x1ffffc7) | ((f3 as u32) << 3);
                }
                if f6 >= 0 {
                    v = (v & 0x1fffe3f) | ((f6 as u32) << 6);
                }
                if f9 >= 0 {
                    v = (v & 0x1fe01ff) | ((f9 as u32) << 9);
                }
                if f17 >= 0 {
                    v = (v & 0x1ffff) | ((f17 as u32) << 17);
                }

                lo = v as u16;
                hi = ((v >> 16) as u16) & 0x1ff;

                b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off_lo, 16, 1, &lo);
                b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off_hi, 16, 1, &hi);
            }
            stage += 1;
            off_lo = off_lo.wrapping_add(1);
            off_hi = off_hi.wrapping_add(1);
        }
    }
}

/// C: phy_ac.c:3299
pub fn b43_phy_ac_set_analog_tx_lpf(dev: &mut Dev, stages: u16, f0: i32, f6: i32, f3: i32, f9: i32, f17: i32, only_core: u32) {
    let saved = b43_phy_ac_tbl_write_lock(dev);

    b43_phy_ac_set_analog_tx_lpf_locked(dev, stages, f0, f6, f3, f9, f17, only_core);

    b43_phy_ac_tbl_write_unlock(dev, saved);
}

/// C: phy_ac.c:3316
/// Wait for the RF sequencer to clear `busy` in 0x0403, 10 us between reads,
/// for up to `turns` times 10 us: `read_poll_timeout_atomic()`, which counts
/// the timeout down by its delays rather than reading a clock.
pub fn b43_phy_ac_rfseq_wait_done(dev: &mut Dev, busy: u16, turns: u32) -> bool {
    let timeout_us: u64 = 10u32.wrapping_mul(turns) as u64;
    let delay_us: u64 = 10;
    let delay_ns: u64 = delay_us * 1000;
    let mut left_ns: i64 = timeout_us.wrapping_mul(1000) as i64;

    loop {
        let expired = timeout_us != 0 && left_ns < 0;
        let stat = b43_phy_read_log(dev, B43_PHY_AC_RF_SEQ_STATUS);

        if stat & busy == 0 {
            return true;
        }
        if expired {
            return false;
        }
        udelay(dev, delay_us as u32);
        if timeout_us != 0 {
            left_ns = left_ns.wrapping_sub(delay_ns as i64);
        }
        if timeout_us != 0 {
            left_ns = left_ns.wrapping_sub(1);
        }
    }
}

/// C: phy_ac.c:3336
/// The width the PHY and the MAC run at: 20 MHz with or without HT.
pub fn b43_phy_ac_width(chandef: &ChanDef) -> Nl80211ChanWidth {
    if chandef.width == NL80211_CHAN_WIDTH_20_NOHT {
        NL80211_CHAN_WIDTH_20
    } else {
        chandef.width
    }
}

/// C: phy_ac.c:3350
/// The chanspec of a configuration, in the layout of B43_PHY_AC_CHANSPEC_*.
pub fn b43_phy_ac_chanspec(chandef: &ChanDef) -> u16 {
    let chan = &chandef.chan;
    let prim: i32 = chan.hw_value as i32;
    let mut centre: i32 = prim;
    let mut half: i32 = 0;
    let mut spec: u16;

    match chandef.width {
        NL80211_CHAN_WIDTH_80 => {
            spec = B43_PHY_AC_CHANSPEC_BW80;
            half = 6;
        }
        NL80211_CHAN_WIDTH_40 => {
            spec = B43_PHY_AC_CHANSPEC_BW40;
            half = 2;
        }
        _ => {
            spec = B43_PHY_AC_CHANSPEC_BW20;
        }
    }
    if half != 0 {
        centre = centre.wrapping_add((chandef.center_freq1 as i32).wrapping_sub(chan.center_freq as i32) / 5);
    }

    spec |= centre as u16;
    spec |= field_prep16(B43_PHY_AC_CHANSPEC_SB_MASK, (prim.wrapping_sub(centre.wrapping_sub(half)) / 4) as u16);
    if chan.band == NL80211_BAND_5GHZ {
        spec |= B43_PHY_AC_CHANSPEC_BAND_5G;
    }
    spec
}

/// C: phy_ac.c:3388
/// The MAC's operating width, `bw` the chanspec's width field.
pub fn b43_mac_bw_set(dev: &mut Dev, bw: u32) {
    let clk = if bw == B43_PHY_AC_CHANSPEC_BW80 as u32 {
        B43_BCMA_IOCTL_PHY_BW_80MHZ
    } else if bw == B43_PHY_AC_CHANSPEC_BW40 as u32 {
        B43_BCMA_IOCTL_PHY_BW_40MHZ
    } else {
        B43_BCMA_IOCTL_PHY_BW_20MHZ
    };

    b43_read32(dev, B43_MMIO_MACCTL);
    b43_write16(dev, B43_MMIO_PHY0, 0);
    b43_phy_bw_clk_set(dev, clk);
    b43_read32(dev, B43_MMIO_MACCTL);
}

/// C: phy_ac.c:3416
/// Write the chanspec the ucode reads out of shared memory, and the MAC's
/// width when it changed.
pub fn b43_phy_ac_write_chanspec(dev: &mut Dev) {
    let chandef = dev.conf.chandef;
    let spec = b43_phy_ac_chanspec(&chandef);
    let old = dev.phy.ac.chanspec;

    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_CHAN, spec);
    dev.phy.ac.chanspec = spec;

    if (spec ^ old) & B43_PHY_AC_CHANSPEC_BW_MASK != 0 {
        b43_mac_bw_set(dev, (spec & B43_PHY_AC_CHANSPEC_BW_MASK) as u32);
    }
}

/// C: phy_ac.c:3442
/// After rfseq_tbl_init: quiesce the unwired RX cores, lock the table-write
/// gate and write 0x01ec. Returns the lock's saved value.
pub fn b43_phy_ac_post_rfseq_misc_setup(dev: &mut Dev) -> u16 {
    // Diagnostic peek.
    b43_phy_read_log(dev, 0x000b);

    if (dev.phy.ac.coremask as u8).count_ones() != dev.phy.ac.num_cores as u32 {
        let coremask = dev.phy.ac.coremask as u8;
        b43_phy_ac_rxcore_setstate(dev, coremask);
    }

    let gate = b43_phy_ac_tbl_write_lock(dev);
    let v = if b43_current_band(dev) == NL80211_BAND_2GHZ { 0x0002 } else { 0x9c40 };
    b43_phy_write(dev, 0x01ec, v);
    gate
}

/// C: phy_ac.c:3476
/// Per-core radio setup, step 1.
pub fn b43_phy_ac_radio_percore_setup_1(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;

    b43_radio_maskset(dev, 0x0548, !0x0001, 0x0001);
    b43_radio_write(dev, 0x0549, 0x0000);
    b43_radio_write(dev, 0x054a, 0x0000);
    b43_radio_write(dev, 0x054b, 0x0000);
    b43_radio_write(dev, 0x054c, 0x0000);
    b43_radio_maskset(dev, 0x040b, !0x0001, 0x0000);

    for core in set_bits(dev.phy.ac.coremask, num_cores) {
        let stride = (core * 0x200) as u16;
        // 0x054b and 0x054c hold one byte per core.
        let sh_reg = (0x054b + core / 2) as u16;
        let sh_mask: u16 = if core & 1 != 0 { 0x00ff } else { 0xff00 };
        let sh_val: u16 = if core & 1 != 0 { 0x0001 } else { 0x0100 };

        b43_radio_maskset(dev, 0x001a + stride, !0x00f0, 0x0010);
        b43_radio_maskset(dev, 0x001a + stride, !0x0004, 0x0004);
        b43_radio_maskset(dev, sh_reg, !sh_mask, sh_val);
        b43_radio_maskset(dev, 0x001a + stride, !0x0300, 0x0000);
        b43_radio_maskset(dev, 0x0017 + stride, !0x0002, 0x0000);
        b43_radio_maskset(dev, 0x001f + stride, !0x0004, 0x0000);
        b43_radio_maskset(dev, 0x0170 + stride, !0x0100, 0x0100);
    }
}

/// C: phy_ac.c:3527
/// Coefficient bank init: one LUT per width plus the width's registers.
pub fn b43_phy_ac_coeff_bank_init(dev: &mut Dev) {
    static LUT_BW20: [u16; 21] = [
        0x0015, 0x0146, 0x0088, 0x0146, 0x076e, 0x01a8, 0x00a3, 0x00f4, 0x00a3, 0x0684, 0x00ad, 0x00e5,
        0x0068, 0x00e5, 0x06be, 0x019e, 0x0073, 0x00b2, 0x0073, 0x05fe, 0x00cc,
    ];
    static LUT_BW40: [u16; 21] = [
        0x000b, 0x0181, 0x005a, 0x0181, 0x0793, 0x01b7, 0x00c1, 0x0102, 0x00c1, 0x06c0, 0x00a9, 0x0162,
        0x0042, 0x0162, 0x075c, 0x01b3, 0x00b1, 0x00ed, 0x00b1, 0x0692, 0x00af,
    ];
    static LUT_BW80: [u16; 21] = [
        0x0005, 0x017a, 0x009e, 0x017a, 0x07ca, 0x01b2, 0x00bd, 0x0114, 0x00bd, 0x06d6, 0x00a2, 0x016c,
        0x006f, 0x016c, 0x0793, 0x01b2, 0x00b6, 0x00ff, 0x00b6, 0x06b4, 0x00a8,
    ];
    let bw = b43_ppr_bw(dev.conf.chandef.width);
    let lut: &[u16; 21] = if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80 {
        &LUT_BW80
    } else if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_40 {
        &LUT_BW40
    } else {
        &LUT_BW20
    };
    let num_cores = dev.phy.ac.num_cores as u32;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | 0,
        b"b43_phy_ac_coeff_bank_init",
    ) {
        return;
    }

    // 1. Bandwidth selector: the width index in 0x0076, BW20 bits at 20 MHz.
    {
        let idx = (b43_ppr_bw(dev.phy.ac.cal_width) + 1) as u16;
        let narrow: u16 = if idx == 1 { !0 } else { 0 };

        b43_phy_maskset(dev, 0x0076, !0x0007, idx);
        b43_phy_maskset(dev, B43_PHY_AC_CLASSCTL, !B43_PHY_AC_CLASSCTL_BW20, B43_PHY_AC_CLASSCTL_BW20 & narrow);
        b43_phy_maskset(dev, 0x0164, !0x0010, 0x0010 & narrow);
    }

    // 2. LUT 0x0180-0x0194: mask 0x001f on 0x0180, 0x07ff on the rest.
    b43_phy_maskset(dev, 0x0180, !0x001f, lut[0]);
    for i in 1..21u16 {
        b43_phy_maskset(dev, 0x0180 + i, !0x07ff, lut[i as usize]);
    }

    // 3. Extra register setup by bandwidth.
    b43_phy_maskset(dev, 0x01b5, !0x00ff, if bw == B43_PPR_BW_40 { 0x008b } else { 0x0097 });
    {
        let wide = bw != B43_PPR_BW_20 && b43_current_band(dev) != NL80211_BAND_2GHZ;

        b43_phy_maskset(dev, 0x0250, !0x00ff, if wide { 50 } else { 25 });
        b43_phy_maskset(dev, 0x0261, !0x0fff, if wide { 0x0028 } else { 0x0014 });
        b43_phy_maskset(dev, 0x0262, !0x0fff, if wide { 400 } else { 200 });
        b43_phy_maskset(dev, 0x0263, !0x0fff, if wide { 50 } else { 25 });
    }
    b43_phy_maskset(dev, 0x0312, !0x00ff, if bw == B43_PPR_BW_80 { 0x0009 } else { 0x0013 });
    b43_phy_maskset(dev, 0x0313, !0xff00, if bw == B43_PPR_BW_80 { 0x0900 } else { 0x1300 });

    // The 0x034d-0x0353 ladder with 0x028d and 0x04d7/0x04db.
    {
        static LO: [u16; 7] = [0x012c, 0x0145, 0x015e, 0x0177, 0x0320, 0x0384, 0x03b6];
        static HI: [u16; 7] = [0x001e, 0x0055, 0x0080, 0x00aa, 0x02bc, 0x0320, 0x0384];
        let use_hi = bw == B43_PPR_BW_80 && b43_current_band(dev) == NL80211_BAND_5GHZ;
        let ladder: &[u16; 7] = if use_hi { &HI } else { &LO };

        for i in 0..LO.len() {
            b43_phy_maskset(dev, 0x034d + i as u16, !0x1fff, ladder[i]);
        }
        b43_phy_write(dev, 0x028d, if use_hi { 0x090d } else { 0x0d11 });
        b43_phy_write(dev, 0x04d7, if use_hi { 0x2055 } else { 0x206a });
        b43_phy_write(dev, 0x04db, if use_hi { 0x2055 } else { 0x206a });
    }

    // 4. Per-core LUT 0x06ed/0x06ef, every silicon core.
    for core in 0..num_cores {
        let stride = (core * 0x200) as u16;

        b43_phy_maskset(dev, 0x06ed + stride, !0x00ff, if bw == B43_PPR_BW_20 { 0x000a } else { 0x0014 });
        b43_phy_maskset(
            dev,
            0x06ef + stride,
            !0x00ff,
            if bw == B43_PPR_BW_20 {
                0x0017
            } else if bw == B43_PPR_BW_40 {
                0x002a
            } else {
                0x0054
            },
        );
        b43_phy_maskset(
            dev,
            0x06ef + stride,
            !0xff00,
            if bw == B43_PPR_BW_20 {
                0x0e00
            } else if bw == B43_PPR_BW_40 {
                0x1600
            } else {
                0x2c00
            },
        );
    }

    // 5. Per-core 0x06ef[7:0], second write: 15 / 30 / 60.
    for core in 0..num_cores {
        let stride = (core * 0x200) as u16;

        b43_phy_maskset(dev, 0x06ef + stride, !0x00ff, (15u32 << bw) as u16);
    }
}
