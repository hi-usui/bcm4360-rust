// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 9347-20000).


use super::*;

/// C: phy_ac.c:9347
pub fn b43_phy_ac_wd_mode_next(dev: &mut Dev) -> bool {
    if !b43_mac_try_suspend(dev) {
        return false;
    }
    let mode = probe_mode_next(&mut dev.phy.ac);
    b43_phy_maskset(dev, 0x0520, !0x000c, mode);
    b43_mac_enable(dev);
    true
}

/// C: phy_ac.c:9381
pub fn b43_phy_ac_wd_sample_phase_opt(dev: &mut Dev, peek: bool, arm_tone: bool) -> bool {
    if peek && !b43_phy_ac_wd_peek(dev, arm_tone) {
        return false;
    }

    if !dev.phy.ac.noise_pending {
        b43_phy_ac_wd_stats_clear(dev);
        b43_phy_ac_noise_sample_request(dev);
    }
    b43_phy_ac_wd_mode_next(dev)
}

/// C: phy_ac.c:9428
pub fn b43_phy_ac_wd_stats_poll_opt(dev: &mut Dev, head_sweep: bool, ctr32_passes: u32) {
    static CTR32: [u16; 6] = [0x0768, 0x076c, 0x0770, 0x0774, 0x0778, 0x077c];

    if head_sweep {
        b43_phy_ac_wd_head_words(dev, false);
        b43_phy_ac_wd_flat_sweep(dev);
    }

    if ctr32_passes == 0 {
        return;
    }

    for _pass in 0..ctr32_passes {
        for &off in CTR32.iter() {
            b43_phy_ac_wd_shm_peek32(dev, off);
        }
    }

    b43_phy_ac_wd_shm_peek32(dev, 0x07e0);
    b43_phy_ac_wd_shm_peek32(dev, 0x07e4);
    b43_phy_ac_wd_shm_peek32(dev, 0x07dc);

    for off in (0x07d6u16..=0x07da).step_by(2) {
        b43_shm_read16(dev, B43_SHM_SHARED, off);
    }
    b43_shm_read16(dev, B43_SHM_SHARED, 0x015a);
    b43_shm_read16(dev, B43_SHM_SHARED, 0x014e);
}

/// C: phy_ac.c:9466
pub fn b43_phy_ac_wd_stats_tail(dev: &mut Dev) {
    let mut pwr = [0u32; B43_PHY_AC_MAX_CORES as usize];
    let mut noise = [0u16; B43_PHY_AC_MAX_CORES as usize];

    b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_JSSIAUX);
    for off in (0x0308u16..=0x0314).step_by(2) {
        let v = b43_shm_read16(dev, B43_SHM_SHARED, off);
        let core = ((off - 0x0308) / 4) as usize;

        if core >= B43_PHY_AC_MAX_CORES as usize {
            continue;
        }
        if off & 2 != 0 {
            pwr[core] |= (v as u32) << 16;
        } else {
            noise[core] = v;
            pwr[core] = noise[core] as u32;
        }
    }
    b43_phy_ac_crs_note_noise(dev, &noise);
    let cores = dev.phy.ac.num_cores as u32;
    b43_noise_pwr_report(dev, &pwr, cores);
}

/// C: phy_ac.c:9494
pub fn b43_phy_ac_wd_stats_poll(dev: &mut Dev) {
    b43_phy_ac_wd_stats_poll_opt(dev, true, 2);
}

/// C: phy_ac.c:9505
pub fn b43_phy_ac_temp_recal(dev: &mut Dev) -> bool {
    if !b43_phy_ac_temp_recal_due(dev) || !b43_phy_ac_may_calibrate_tx(dev) {
        return true;
    }
    hw_dbg!(
        "AC-PHY: {} deg C, calibrated at {}: calibrating\n",
        dev.phy.ac.temp,
        dev.phy.ac.temp_cal
    );
    if !b43_phy_ac_calibrate(dev) {
        return false;
    }
    dev.phy.ac.crs_update_pending = true;
    true
}

/// C: phy_ac.c:9536
pub fn b43_phy_ac_tempthresh(dev: &mut Dev) -> i32 {
    let t = dev.bus.sprom.tempthresh;
    let mut thresh: i32 = if t == 0 || t == 0xff { 150 } else { t as i32 };

    if dev.chip_id == 0x4360 {
        thresh = core::cmp::min(thresh, 120);
    }
    thresh
}

/// C: phy_ac.c:9546
pub fn b43_phy_ac_temps_hysteresis(dev: &mut Dev) -> i32 {
    let h = dev.bus.sprom.temps_hysteresis;

    if h == 0 || h == 0xf {
        5
    } else {
        h as i32
    }
}

/// C: phy_ac.c:9553
pub fn b43_phy_ac_temp_throttle(dev: &mut Dev) -> bool {
    let thresh = b43_phy_ac_tempthresh(dev);
    let mut throttle = dev.phy.ac.thermal_throttled;

    if !dev.phy.ac.temp_valid {
        return true;
    }
    let temp = dev.phy.ac.temp;
    if !throttle && temp >= thresh {
        throttle = true;
    } else if throttle && temp <= thresh - b43_phy_ac_temps_hysteresis(dev) {
        throttle = false;
    }
    if throttle == dev.phy.ac.thermal_throttled {
        return true;
    }

    if !b43_mac_try_suspend(dev) {
        return false;
    }
    if throttle {
        hw_warn!(
            "AC-PHY: {} deg C, threshold {}: TX on one chain\n",
            dev.phy.ac.temp,
            thresh
        );
    } else {
        hw_info!("AC-PHY: {} deg C: TX on every chain again\n", dev.phy.ac.temp);
    }
    dev.phy.ac.thermal_throttled = throttle;
    b43_phy_ac_bss_cc_update(dev, B43_PHY_AC_CHAIN_TXPWR);
    b43_phy_ac_chainmask_block(dev, B43_PHY_AC_CHAIN_TXPWR);
    b43_mac_enable(dev);
    true
}

/// C: phy_ac.c:9589
pub fn b43_phy_ac_wd_body(dev: &mut Dev, tempsense: bool, tail: bool) -> bool {
    b43_phy_ac_wd_stats_poll(dev);

    if tempsense {
        if !b43_mac_try_suspend(dev) {
            return false;
        }
        b43_phy_ac_tempsense(dev);
        b43_mac_enable(dev);
        if !b43_phy_ac_temp_recal(dev) {
            return false;
        }
        if !b43_phy_ac_temp_throttle(dev) {
            return false;
        }
    }

    if tail {
        b43_phy_ac_wd_stats_tail(dev);
    }
    true
}

/// C: phy_ac.c:9616
pub fn b43_phy_ac_temps_period(dev: &mut Dev) -> u32 {
    let p = dev.bus.sprom.temps_period;

    if p == 0 || p == 0xf {
        10
    } else {
        p as u32
    }
}

/// C: phy_ac.c:9634
pub fn b43_phy_ac_wd_region_dump(dev: &mut Dev) {
    for off in (0x00e0u16..=0x015e).step_by(2) {
        b43_shm_read16(dev, B43_SHM_SHARED, off);
    }
}

/// C: phy_ac.c:9669
pub fn b43_phy_ac_watchdog(dev: &mut Dev) {
    let k = dev.phy.ac.wd_switch_turns as u32;
    let mut half_turn = false;

    if k == 0 && dev.phy.ac.wd_entry_turn {
        b43_phy_ac_wd_head_words(dev, true);
        if !b43_phy_ac_wd_peek(dev, true) {
            return;
        }
        dev.phy.ac.wd_switch_turns = 1;
        dev.phy.ac.peek_skip_one = true;
        half_turn = true;
    } else if k == 0 {
        b43_phy_ac_wd_stats_poll(dev);
    } else {
        let mut peek = k != 2 && k != 3;

        if peek && dev.phy.ac.peek_skip_one {
            peek = false;
            dev.phy.ac.peek_skip_one = false;
        }
        if !b43_phy_ac_wd_sample_phase_opt(dev, peek, k == 1) {
            return;
        }

        if dev.phy.ac.wd_turns % 30 == 29 {
            b43_phy_ac_wd_region_dump(dev);
        }

        let turns = dev.phy.ac.wd_turns as u32;
        let tempsense =
            turns % b43_phy_ac_temps_period(dev) == b43_phy_ac_temps_period(dev).wrapping_sub(1);
        if !b43_phy_ac_wd_body(dev, tempsense, false) {
            return;
        }
    }

    if !half_turn {
        dev.phy.ac.wd_turns = dev.phy.ac.wd_turns.wrapping_add(1);
    }
    if dev.phy.ac.wd_switch_turns < 0xffff {
        dev.phy.ac.wd_switch_turns += 1;
    }
}

/// C: phy_ac.c:9741
pub fn b43_phy_ac_op_pwork_1sec(dev: &mut Dev) {
    const WANT: u16 = B43_PHY_AC_STATE_RX_WAITED | B43_PHY_AC_STATE_RX_OFDM;
    const FORBID: u16 =
        B43_PHY_AC_STATE_RX_CCK | B43_PHY_AC_STATE_CLIP_ALL_DIS | B43_PHY_AC_STATE_CCA_RESET;
    let sm = dev.phy.ac.status_mask;

    if sm & B43_PHY_AC_STATE_FAULTED != 0 {
        return;
    }
    if (sm & WANT) != WANT || (sm & FORBID) != 0 {
        return;
    }

    b43_phy_ac_watchdog(dev);
}

/// C: phy_ac.c:9777
pub fn b43_phy_ac_cal_restore(dev: &mut Dev, gate: u16) {
    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_cal_restore",
    ) {
        return;
    }

    // Block A
    let r040f = dev.phy.ac.cal_040f_saved;
    b43_phy_write(dev, 0x040f, r040f);
    b43_phy_ac_force_rf_sequence(dev, B43_PHY_AC_RF_SEQ_RST2RX);
    b43_phy_ac_tbl_write_unlock(dev, gate);

    // Block B
    let mut c: u32 = 0;
    while c < dev.phy.ac.num_cores as u32 {
        if dev.phy.ac.coremask & (1 << c) != 0 {
            let v = dev.phy.ac.txiqlo_res_cal[2 * c as usize].v;
            b43_actab_write_bulk_scoped(
                dev,
                B43_ACTAB_IQLOCAL as u16,
                (0x0060 + 4 * c) as u16,
                16,
                2,
                &v,
            );
        }
        c += 1;
    }

    // Block C
    b43_phy_ac_classctl_write_peeked(dev, false);
    b43_phy_ac_adc_hold(dev, true);
    b43_phy_ac_clip_det(dev, true);
    b43_phy_write(dev, 0x0339, 0x0fff);

    // Block D
    {
        static TBL_5F_VAL: u16 = 0xacdc;

        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, 0x005f, 16, 1, &TBL_5F_VAL);

        let mut c: u32 = 0;
        while c < dev.phy.ac.num_cores as u32 {
            if dev.phy.ac.coremask & (1 << c) != 0 {
                let ci = c as usize;
                let stride = (c * 0x200) as u16;

                let mut coef = [dev.phy.ac.txiqlo_coef[ci][0], dev.phy.ac.txiqlo_coef[ci][1]];
                b43_actab_read_bulk(
                    dev,
                    B43_ACTAB_IQLOCAL as u16,
                    (0x0060 + c * 4) as u16,
                    16,
                    2,
                    &mut coef,
                );
                dev.phy.ac.txiqlo_coef[ci][0] = coef[0];
                dev.phy.ac.txiqlo_coef[ci][1] = coef[1];
                b43_phy_ac_tbl_write_gate(dev, false);
                let mut coef2 = dev.phy.ac.txiqlo_coef[ci][2];
                b43_actab_read_bulk(
                    dev,
                    B43_ACTAB_IQLOCAL as u16,
                    (0x0062 + c * 4) as u16,
                    16,
                    1,
                    &mut coef2,
                );
                dev.phy.ac.txiqlo_coef[ci][2] = coef2;
                b43_phy_ac_tbl_write_gate(dev, false);

                dev.phy.ac.lo_dac[ci][0] = b43_radio_read(dev, 0x0002 + stride);
                dev.phy.ac.lo_dac[ci][1] = b43_radio_read(dev, 0x0003 + stride);
                dev.phy.ac.lo_dac[ci][2] = b43_radio_read(dev, 0x0004 + stride);
                dev.phy.ac.lo_dac[ci][3] = b43_radio_read(dev, 0x0005 + stride);

                b43_phy_read_log(dev, 0x06a0 + stride);
                b43_phy_read_log(dev, 0x06a1 + stride);
            }
            c += 1;
        }

        dev.phy.ac.iqlo_saved = true;
    }

    // Block E
    b43_phy_ac_afe_gain_regs_reemit(dev);

    b43_mac_enable(dev);
}

/// C: phy_ac.c:9897
pub fn b43_phy_ac_txiqlo_cal(dev: &mut Dev) {
    b43_phy_ac_txcal_setup(dev);
    b43_phy_ac_txcal_tone_play(dev, true);
    b43_phy_ac_txiqlo_run(dev);
    b43_phy_ac_txcal_tone_stop(dev);
}

/// C: phy_ac.c:9910
pub fn b43_phy_ac_txiq_cal(dev: &mut Dev) {
    b43_phy_ac_cal_chain_restore(dev, true);
    b43_phy_ac_txiq_setup(dev);
    b43_phy_ac_txcal_gain_load(dev);
    b43_phy_ac_txcal_tone_play(dev, false);
    b43_phy_ac_txiq_run(dev);
    b43_phy_ac_txcal_tone_stop(dev);
}

/// C: phy_ac.c:9927
pub fn b43_phy_ac_rxiqcal(dev: &mut Dev) -> u16 {
    let n = b43_phy_ac_meas_passes(dev);

    b43_phy_ac_cal_chain_restore(dev, false);
    b43_phy_ac_rxiqcal_setup(dev);
    let mut gate = b43_phy_ac_tbl_write_lock(dev);
    b43_phy_ac_rxgain_save(dev);
    b43_phy_ac_rxgain_set(dev);
    b43_phy_ac_tbl_write_unlock(dev, gate);
    b43_phy_ac_loopback_radio_setup(dev);
    b43_phy_ac_loopback_gain_search(dev);

    for pass in 0..n {
        b43_phy_ac_rxiqcal_tone_load(dev, B43_PHY_AC_TONE_STEPS[pass as usize]);
        b43_phy_ac_rxiqcal_tone_measure(dev);
    }

    b43_phy_ac_rxiqcal_coeffs_write(dev);
    b43_phy_ac_loopback_radio_restore(dev);
    gate = b43_phy_ac_tbl_write_lock(dev);
    b43_phy_ac_rxgain_restore(dev);
    gate
}

/// C: phy_ac.c:9961
pub fn b43_phy_ac_calibrate(dev: &mut Dev) -> bool {
    b43_phy_ac_cal_idle_tssi(dev);
    if !b43_phy_ac_cal_idle_tssi_suspended(dev) {
        return false;
    }
    b43_phy_ac_txiqlo_cal(dev);
    b43_phy_ac_loft_lut_fill(dev);
    b43_phy_ac_txcal_restore(dev);
    b43_phy_ac_txiq_cal(dev);
    b43_phy_ac_loft_lut_reset(dev);
    b43_phy_ac_txcal_restore(dev);
    let gate = b43_phy_ac_rxiqcal(dev);
    b43_phy_ac_cal_restore(dev, gate);
    b43_phy_ac_temp_cal_mark(&mut dev.phy.ac);
    b43_phy_ac_cal_readback(dev);
    true
}

/// C: phy_ac.c:9996
pub fn b43_phy_ac_radar_thresh(dev: &mut Dev) {
    b43_phy_maskset(dev, 0x02e4, !0x3f00, 0x0f00);
}

/// An entry of `b43_phy_ac_radar_block[]` (anonymous struct in phy_ac.c).
#[derive(Clone, Copy, Debug)]
pub struct PhyAcRadarBlock {
    pub reg: u16,
    pub on: u16,
    pub off: u16,
    pub bw_owned: bool,
}

/// C: phy_ac.c:10031 `b43_phy_ac_radar_block`
pub static B43_PHY_AC_RADAR_BLOCK: [PhyAcRadarBlock; 13] = [
    PhyAcRadarBlock { reg: 0x025b, on: 0x001f, off: 0x001f, bw_owned: false },
    PhyAcRadarBlock { reg: 0x0261, on: 0x0000, off: 0x0028, bw_owned: true },
    PhyAcRadarBlock { reg: 0x0262, on: 0x0320, off: 0x0190, bw_owned: true },
    PhyAcRadarBlock { reg: 0x0263, on: 0x0064, off: 0x0032, bw_owned: true },
    PhyAcRadarBlock { reg: 0x0250, on: 0xac64, off: 0xac32, bw_owned: true },
    PhyAcRadarBlock { reg: 0x0255, on: 0x06b8, off: 0x06a8, bw_owned: false },
    PhyAcRadarBlock { reg: 0x0256, on: 0x0030, off: 0x0040, bw_owned: false },
    PhyAcRadarBlock { reg: 0x025d, on: 0x0000, off: 0x0000, bw_owned: false },
    PhyAcRadarBlock { reg: 0x0259, on: 0x7f09, off: 0x7f09, bw_owned: false },
    PhyAcRadarBlock { reg: 0x025f, on: 0x5f88, off: 0x5f88, bw_owned: false },
    PhyAcRadarBlock { reg: 0x025c, on: 0x0001, off: 0x0000, bw_owned: false },
    PhyAcRadarBlock { reg: 0x0260, on: 0x3206, off: 0x3207, bw_owned: false },
    PhyAcRadarBlock { reg: 0x0264, on: 0x0141, off: 0x0040, bw_owned: false },
];
pub const B43_PHY_AC_RADAR_BLOCK_SHM: u32 = 10;
pub const B43_PHY_AC_RADAR_BLANK: u16 = 0x0030;

/// C: phy_ac.c:10055
pub fn b43_phy_ac_radar_on(dev: &mut Dev, i: u32) -> u16 {
    let k: u32 = 1 << b43_ppr_bw(dev.conf.chandef.width);
    let e = &B43_PHY_AC_RADAR_BLOCK[i as usize];

    match e.reg {
        0x025b => {
            if k == 4 {
                0x001f
            } else {
                (0x0008 * k) as u16
            }
        }
        0x0262 => (200 * k) as u16,
        0x0263 => (25 * k) as u16,
        0x0250 => (0xac00 | 25 * k) as u16,
        _ => e.on,
    }
}

/// C: phy_ac.c:10073
pub fn b43_phy_ac_radar_arm(dev: &mut Dev, on: bool) {
    if !on {
        b43_mhf_maskset(dev, 0, (!B43_HF_RADARW) as u16, 0);
        if !dev.phy.ac.radar_armed {
            return;
        }
        b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_RADAR, 0);
        for e in B43_PHY_AC_RADAR_BLOCK.iter() {
            if !e.bw_owned && (e.reg == 0x025b || e.on != e.off) {
                b43_phy_write(dev, e.reg, e.off);
            }
        }
        dev.phy.ac.radar_armed = false;
        return;
    }

    for i in 0..B43_PHY_AC_RADAR_BLOCK.len() as u32 {
        if i == B43_PHY_AC_RADAR_BLOCK_SHM {
            b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_RADAR, B43_PHY_AC_RADAR_BLANK);
        }
        let v = b43_phy_ac_radar_on(dev, i);
        b43_phy_write(dev, B43_PHY_AC_RADAR_BLOCK[i as usize].reg, v);
    }
    b43_mhf_maskset(dev, 0, (!B43_HF_RADARW) as u16, B43_HF_RADARW as u16);
    dev.phy.ac.radar_armed = true;
    // radar: not ported (b43_radar_reset(&ac->radar))
    dev.phy.ac.radar.shift = 2u32.wrapping_sub(b43_ppr_bw(dev.conf.chandef.width));
}

/// C: phy_ac.c:10124
pub fn b43_phy_ac_radar_fifo(dev: &mut Dev, fifo: u32, level: u16) {
    let n: u16 = core::cmp::min(level, B43_RADAR_FIFO_WORDS as u16);
    let port: u16 = if fifo != 0 { 0x0254 } else { 0x0253 };
    let mut w = [0u16; 4];

    for i in 0..n as u32 {
        w[(i % 4) as usize] = b43_phy_read(dev, port);
        if i % 4 == 3 {
            // radar: not ported (b43_radar_entry(&ac->radar, fifo, w))
        }
    }
}

/// C: phy_ac.c:10146
pub fn b43_phy_ac_cac_poll(dev: &mut Dev) -> bool {
    if !b43_phy_ac_chan_has_radar_duty(dev) {
        return false;
    }

    b43_mac_suspend(dev);
    let level0 = b43_phy_read_log(dev, 0x0251);
    let level1 = b43_phy_read_log(dev, 0x0252);
    b43_phy_ac_radar_fifo(dev, 0, level0);
    b43_phy_ac_radar_fifo(dev, 1, level1);
    b43_mac_enable(dev);

    if !dev.phy.ac.radar_armed {
        return false;
    }
    dev.phy.ac.radar.region = dev.radar_region as RadarRegion;
    // radar: not ported (t = b43_radar_match(&ac->radar)); no type matches.
    let t: Option<&'static str> = None;
    if let Some(name) = t {
        // radar: not ported (b43_radar_type_name(t))
        hw_info!("radar: {} pulses\n", name);
    }
    t.is_some()
}

/// C: phy_ac.c:10178
pub fn b43_phy_ac_radar_poll(dev: &mut Dev) -> bool {
    b43_phy_ac_cac_poll(dev) && dev.conf.radar_enabled
}

/// C: phy_ac.c:10203 (the Linux glue resolves the work item and holds wl->mutex)
pub fn b43_phy_ac_radar_work(dev: &mut Dev) {
    if b43_status(dev) == B43_STAT_STARTED && dev.radar_arm {
        if b43_phy_ac_radar_poll(dev) {
            // ieee80211_radar_detected(wl->hw, NULL)
            dev.radar_detected_pending = true;
        }
        // ieee80211_queue_delayed_work(wl->hw, &dev->phy.work,
        //                              msecs_to_jiffies(B43_RADAR_POLL_MS))
        dev.phy_work_pending = true;
    }
}

/// C: phy_ac.c:10237
pub fn b43_phy_ac_cac_arm(dev: &mut Dev) {
    if b43_phy_ac_may_calibrate_tx(dev) {
        return;
    }

    b43_phy_ac_radar_thresh(dev);
    b43_phy_ac_cac_poll(dev);
}

/// C: phy_ac.c:10252
pub fn b43_phy_ac_crs_block_e(dev: &mut Dev) {
    b43_mac_suspend(dev);

    let idx = b43_phy_ac_crs_index(dev, 0);
    b43_phy_ac_crs_write(dev, idx, true, true);

    b43_mac_enable(dev);
}

/// C: phy_ac.c:10287
pub fn b43_phy_ac_noise_sample_done(dev: &mut Dev) {
    b43_phy_ac_wd_stats_tail(dev);

    if dev.phy.ac.crs_update_pending || b43_phy_ac_crs_moved(dev) {
        dev.phy.ac.crs_update_pending = false;
        b43_phy_ac_crs_block_e(dev);
    }

    dev.phy.ac.noise_pending = false;
}

/// C: phy_ac.c:10312
pub fn b43_phy_ac_post_bringup_tail(dev: &mut Dev) {
    dev.phy.ac.probe_mode = if dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP != 0 {
        0x0000
    } else {
        0x0004
    };

    b43_mhf_maskset(dev, 0, !0x4000, 0);

    b43_phy_ac_cac_arm(dev);

    b43_shm_write16(dev, B43_SHM_SHARED, 0x0026, 0xffff);

    if b43_phy_ac_may_calibrate_tx(dev) {
        dev.phy.ac.crs_update_pending = true;
    }

    dev.phy.ac.wd_switch_turns = 0;
    dev.phy.ac.last_cal_channel = dev.phy.ac.cal_channel;
}

/// C: phy_ac.c:10379
pub fn b43_phy_ac_down(dev: &mut Dev) {
    b43_phy_ac_bss_cc_update(dev, B43_PHY_AC_CHAIN_SETUP);
    let phyctl1 = b43_phy_ac_beacon_phyctl1(dev, B43_PHY_AC_CHAIN_SETUP);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_BEACPWROFF_AC, phyctl1);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x00d0, 0x0000);
    b43_phy_ac_chainmask_block(dev, B43_PHY_AC_CHAIN_SETUP);
    b43_phy_ac_prb_rsp_rate_po(dev, B43_PHY_AC_CHAIN_SETUP);

    let gate = b43_phy_ac_tbl_write_lock(dev);
    let grp = dev.phy.ac.pa5g_grp as u32;
    b43_phy_ac_txpwrctrl_program(dev, grp);

    b43_phy_ac_tbl_write_unlock(dev, gate);
    b43_phy_ac_afe_gain_regs_reemit(dev);

    b43_mhf_maskset(dev, 0, !0x4000, 0);

    if dev.phy.ac.iqlo_saved {
        let mut c: u32 = 0;
        while c < dev.phy.ac.num_cores as u32 {
            if dev.phy.ac.coremask & (1 << c) != 0 {
                let ci = c as usize;
                let stride = (c * 0x200) as u16;
                let coef = dev.phy.ac.txiqlo_coef[ci];
                let lo_dac = dev.phy.ac.lo_dac[ci];
                let mut a: i16 = 0;
                let mut b: i16 = 0;

                b43_actab_write_bulk_scoped(
                    dev,
                    B43_ACTAB_IQLOCAL as u16,
                    (0x0060 + c * 4) as u16,
                    16,
                    2,
                    &coef[0..2],
                );
                b43_actab_write_bulk_scoped(
                    dev,
                    B43_ACTAB_IQLOCAL as u16,
                    (0x0062 + c * 4) as u16,
                    16,
                    1,
                    &coef[2],
                );
                b43_radio_write(dev, 0x0002 + stride, lo_dac[0]);
                b43_radio_write(dev, 0x0003 + stride, lo_dac[1]);
                b43_radio_write(dev, 0x0004 + stride, lo_dac[2]);
                b43_radio_write(dev, 0x0005 + stride, lo_dac[3]);

                b43_phy_ac_rxiqcal_solve(&mut dev.phy.ac.iq_acc[ci], &mut a, &mut b);
                b43_phy_write(dev, 0x06a0 + stride, (a & 0x03ff) as u16);
                b43_phy_write(dev, 0x06a1 + stride, (b & 0x03ff) as u16);
            }
            c += 1;
        }
    }

    b43_phy_ac_afe_arm(dev, B43_PHY_AC_AFE_OFF, 0x0000, 0x0001);
    b43_phy_ac_pmu_req(dev, true);
}

/// C: phy_ac.c:10496
pub fn b43_phy_ac_seccrs_mask(chanspec: u16) -> u16 {
    let sb = b43_phy_ac_chanspec_sb(chanspec) as u32;
    let half: u32 = match chanspec & B43_PHY_AC_CHANSPEC_BW_MASK {
        B43_PHY_AC_CHANSPEC_BW80 => 2,
        B43_PHY_AC_CHANSPEC_BW40 => 1,
        _ => return 0,
    };

    (genmask(half - 1, 0) << (if sb < half { half } else { 0 })) as u16
}

/// C: phy_ac.c:10513
pub fn b43_phy_ac_op_switch_channel(dev: &mut Dev, _new_channel: u32) -> i32 {
    let mut channel = dev.conf.chandef.chan;
    let chandef = dev.conf.chandef;
    let width = b43_phy_ac_width(&chandef);

    if dev.mac_suspended == 0 {
        b43_mac_suspend(dev);
    }

    hw_dbg!(
        "phy-ac: set_channel ch{} ({} MHz) start\n",
        channel.hw_value,
        channel.center_freq
    );

    if dev.phy.radio_ver != 0x2069 {
        return -ESRCH;
    }

    if dev.phy.radio_rev != 4 {
        return -ESRCH;
    }

    let freq: u16 = if width == NL80211_CHAN_WIDTH_20 {
        channel.center_freq
    } else {
        chandef.center_freq1 as u16
    };
    let e2069 = match b43_phy_ac_get_channeltab_e_r2069(dev, freq) {
        Some(e) => e,
        None => return -ESRCH,
    };

    if dev.chip_id != 0x4352 && dev.chip_id != 0x4360 {
        hw_warn!(
            "AC-PHY: chip 0x{:04x} not validated: the transcribed values are those of the 4352/4360\n",
            dev.chip_id
        );
        return -EOPNOTSUPP;
    }

    if dev.phy.ac.tuned
        && dev.phy.ac.cal_channel == channel.hw_value
        && dev.phy.ac.cal_width == width
        && dev.phy.ac.cac_pending == dev.cac_pending
        && dev.phy.ac.radar_armed == dev.radar_arm
    {
        return 0;
    }

    if dev.phy.ac.tuned {
        dev.bus.core_set_clockmode(dev.core, ClkMode::Fast);
    }

    if dev.phy.ac.chanspec != b43_phy_ac_chanspec(&chandef) {
        b43_phy_ac_write_chanspec(dev);
    }

    dev.phy.ac.cac_pending = dev.cac_pending;
    dev.phy.ac.tuned = false;
    dev.phy.ac.cal_channel = channel.hw_value;
    dev.phy.ac.cal_width = width;
    dev.phy.ac.cal_freq = freq;
    b43_phy_ac_crs_note_channel(dev);
    b43_phy_ac_txpwr_recalc(dev);

    if b43_phy_ac_require_failed(
        dev,
        0,
        B43_PHY_AC_STATE_MAC_EN | B43_PHY_AC_STATE_CCA_RESET,
        b"b43_phy_ac_op_switch_channel",
    ) {
        return -EINVAL;
    }

    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_PMU_REQ != 0 {
        b43_phy_ac_pmu_req(dev, false);
    }

    b43_phy_ac_channel_switch_prep(dev);

    b43_radio_2069_channel_setup(dev, e2069);
    b43_phy_ac_channel_setup(dev, e2069, &mut channel);

    b43_phy_ac_chan_tables(dev);

    // Noise-shaping tables
    {
        let t: &'static ActabNshp = if b43_current_band(dev) == NL80211_BAND_2GHZ {
            &B43_ACTAB_NSHP_2G
        } else {
            &B43_ACTAB_NSHP_5G
        };

        let saved = b43_phy_ac_tbl_write_lock(dev);

        let r016c = b43_phy_read(dev, 0x016c);
        b43_phy_maskset(dev, 0x016c, !0x0040, 0x0040);

        for core in 0..dev.phy.ac.num_cores as u32 {
            b43_actab_write_bulk(dev, 0x15, t.nvar_off[core as usize], 16, 5, &t.nvar);
        }

        b43_actab_write_bulk(dev, 0x0b, 0x0008, 16, 6, &B43_ACTAB_GLIM_A);
        b43_actab_write_bulk(dev, 0x0b, 0x0010, 16, 7, &B43_ACTAB_GLIM_B);

        let mut inner = b43_phy_ac_tbl_write_lock(dev);

        for core in 0..dev.phy.ac.num_cores as u32 {
            let ta = (0x44 + core * 0x20) as u16;
            let tb = (0x45 + core * 0x20) as u16;

            b43_actab_read_log(dev, 0x15u32, t.nvar_off[core as usize], 6);
            b43_actab_write_bulk(dev, ta, 0x0008, 16, 6, &t.a8);
            b43_actab_write_bulk(dev, tb, 0x0008, 16, 6, &t.b8);
        }

        b43_phy_ac_tbl_write_unlock(dev, inner);
        inner = b43_phy_ac_tbl_write_lock(dev);

        for core in 0..dev.phy.ac.num_cores as u32 {
            let ta = (0x44 + core * 0x20) as u16;
            let tb = (0x45 + core * 0x20) as u16;

            b43_actab_write_bulk(dev, ta, 0x0010, 16, 7, &t.a10);
            b43_actab_write_bulk(dev, tb, 0x0010, 16, 7, &t.b10);
        }

        b43_phy_ac_tbl_write_unlock(dev, inner);

        for core in 0..dev.phy.ac.num_cores as u32 {
            let ta = (0x44 + core * 0x20) as u16;
            let tb = (0x45 + core * 0x20) as u16;

            b43_phy_ac_rxgain_init(dev, core);

            b43_actab_read_log(dev, tb, 0x0000, 1);
            b43_actab_read_log(dev, tb, 0x0020, 10);
            b43_actab_read_log(dev, ta, 0x0060, 8);
            b43_actab_read_log(dev, ta, 0x0070, 8);
            b43_actab_read_log(dev, tb, 0x0060, 8);
            b43_actab_read_log(dev, tb, 0x0070, 8);
        }

        b43_phy_write(dev, 0x016c, r016c);
        b43_phy_ac_tbl_write_unlock(dev, saved);
    }

    b43_phy_ac_post_noise_shaping_rx_regprog(dev);

    b43_phy_read_log(dev, 0x06dc);
    b43_phy_read_log(dev, 0x06dd);
    b43_phy_maskset(dev, 0x0324, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x0330, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x0321, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x032d, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x032a, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x0336, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x0327, !0xff00, 0x3600);
    b43_phy_maskset(dev, 0x0333, !0xff00, 0x3600);

    b43_phy_write(dev, 0x0304, 0x4e51);
    b43_phy_write(dev, 0x0307, 0x4e51);
    b43_phy_write(dev, 0x030a, 0x4e51);
    b43_phy_write(dev, 0x030d, 0x4e51);

    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        b43_phy_write(dev, 0x0299, 0x4477);
        b43_phy_write(dev, 0x03c1, 0x0010);
    }

    b43_phy_ac_reset_cca(dev);
    udelay(dev, 1);

    b43_radio_2069_afecal(dev);

    b43_phy_ac_adc_reset(dev);
    b43_phy_ac_txpwrctrl_enable(dev);

    if b43_phy_ac_may_calibrate_tx(dev) {
        if b43_phy_ac_require_failed(
            dev,
            B43_PHY_AC_STATE_HELD,
            B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
            b"b43_phy_ac_op_switch_channel",
        ) {
            return -EINVAL;
        }
        b43_phy_ac_idle_tssi_meas(dev);

        udelay(dev, 35);

        b43_phy_write(dev, 0x0339, 0x0fff);
    }

    b43_phy_ac_shm_readback_block(dev);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_SPUWKUP, 512);
    b43_mhf_maskset(dev, 4, !0x0008, 0x0008);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_RFATT, 0x0480);
    b43_rate_dirmap_read(dev);
    b43_shm_read16(dev, B43_SHM_SHARED, B43_SHM_SH_KTP);
    b43_mhf_maskset(dev, 0, !0x4000, 0);
    b43_phy_ac_shm_mac_config_block(dev);
    b43_phy_ac_wd_stats_poll_opt(dev, false, 1);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x018a, 0xffce);
    b43_shm_write16(dev, B43_SHM_SHARED, 0x018c, 0xffba);
    b43_phy_ac_wd_stats_poll_opt(dev, true, 0);
    b43_phy_ac_chainmask_block(dev, B43_PHY_AC_CHAIN_SETUP);
    b43_phy_ac_prb_rsp_rate_po(dev, B43_PHY_AC_CHAIN_SETUP);
    let gate = b43_phy_ac_tbl_write_lock(dev);

    b43_phy_ac_txpwrctrl_setup(dev, channel.center_freq);

    b43_phy_ac_tbl_write_unlock(dev, gate);
    let gain_word = dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP == 0;
    b43_phy_ac_afe_gain_regs(dev, gain_word);
    b43_mhf_maskset(dev, 3, !0x0040, 0x0040);
    b43_ofdm_pctl1_update(dev);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_PRMAXTIME, 0x0000);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MBURST_TXOP, 0x2710);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_MIMO_MAXSYM, 0xffff);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_WATCHDOG_8TU, 0x000a);
    b43_phy_ac_chainmask_block(dev, B43_PHY_AC_CHAIN_SETUP);
    b43_phy_ac_basic_rate_map(dev);
    b43_mac_enable(dev);
    for off in (0x0300u16..=0x0306).step_by(2) {
        b43_shm_read16(dev, B43_SHM_SHARED, off);
    }
    b43_phy_ac_wd_stats_poll_opt(dev, true, 0);
    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP != 0 {
        b43_mhf_write(dev, 4);
    }
    let stale = (dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP) != 0
        && (dev.mhfs[1] & 0x0001) != 0;
    b43_mhf_maskset(dev, 1, !0x0001, 0x0001);
    if stale {
        b43_mhf_write(dev, 1);
    }
    b43_mac_suspend(dev);
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_AGING_THRSH, 0x0320);
    b43_mhf_maskset(dev, 3, !0x0020, 0x0020);
    b43_mac_enable(dev);
    dev.bus.core_set_clockmode(dev.core, ClkMode::Dynamic);
    let seccrs = b43_phy_ac_seccrs_mask(dev.phy.ac.chanspec);
    if seccrs != 0 {
        b43_write16(dev, 0x06c8, seccrs);
    }
    let ifs: u16 = if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_40 {
        0x0303
    } else {
        0x0f0f
    };
    b43_shm_write16(dev, B43_SHM_SHARED, B43_SHM_SH_IFSCTL1, ifs);
    b43_write16(dev, 0x06c6, ifs);
    b43_phy_maskset(dev, 0x0042, !0x8000, 0x8000);
    b43_mhf_maskset(dev, 1, !0x0020, 0x0020);
    b43_mac_suspend(dev);
    b43_phy_ac_wd_stats_poll_opt(dev, true, 0);
    b43_phy_ac_basic_rate_map(dev);

    dev.phy.ac.txpwr_adjust_due = true;
    dev.phy.ac.tuned = true;
    0
}

/// `struct b43_phy_ac_farrow_mode`: (D, M, K) of the Farrow ratio and
/// deltaphase, and the 0x0199/0x019c fields that go with them.
#[derive(Clone, Copy, Debug)]
pub struct PhyAcFarrowMode {
    pub div: u16,
    pub mul: u16,
    pub dphase_num: u64,
    pub mu: u16,
    pub cfg: u16,
}

/// C: phy_ac.c:11128 `b43_phy_ac_farrow_mode_20_40`
pub static B43_PHY_AC_FARROW_MODE_20_40: PhyAcFarrowMode =
    PhyAcFarrowMode { div: 60, mul: 1, dphase_num: 0x780000000, mu: 0x0027, cfg: 0x0f00 };

/// C: phy_ac.c:11133 `b43_phy_ac_farrow_mode_80`
pub static B43_PHY_AC_FARROW_MODE_80: PhyAcFarrowMode =
    PhyAcFarrowMode { div: 45, mul: 1, dphase_num: 0xb40000000, mu: 0x0004, cfg: 0x0b40 };

/// C: phy_ac.c:11138 `b43_phy_ac_farrow_mode_2g_20`
pub static B43_PHY_AC_FARROW_MODE_2G_20: PhyAcFarrowMode =
    PhyAcFarrowMode { div: 80, mul: 3, dphase_num: 0xa00000000, mu: 0x0027, cfg: 0x1400 };

/// C: phy_ac.c:11148
pub fn b43_phy_ac_farrow_setup(dev: &mut Dev, channel: &mut Channel) {
    let mut m: &'static PhyAcFarrowMode = &B43_PHY_AC_FARROW_MODE_20_40;
    let chandef = dev.conf.chandef;
    let width = b43_phy_ac_width(&chandef);
    let freq: u32;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | 0,
        b"b43_phy_ac_farrow_setup",
    ) {
        return;
    }

    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        m = &B43_PHY_AC_FARROW_MODE_2G_20;
    }

    if width == NL80211_CHAN_WIDTH_80 {
        m = &B43_PHY_AC_FARROW_MODE_80;
        freq = chandef.center_freq1;
    } else if width == NL80211_CHAN_WIDTH_40 {
        freq = chandef.center_freq1;
    } else {
        freq = channel.center_freq as u32;
    }

    // DIV_ROUND_CLOSEST (unsigned) and DIV_ROUND_CLOSEST_ULL
    let div = m.div as u32;
    let ratio: u32 = freq
        .wrapping_mul(m.mul as u32)
        .wrapping_mul(1u32 << 18)
        .wrapping_add(div / 2)
        / div;
    let d: u32 = (m.mul as u32).wrapping_mul(freq);
    let dphase: u32 = (m.dphase_num.wrapping_add((d / 2) as u64) / d as u64) as u32;
    let mu: u16 = (m.mu as u32 | (((ratio >> 24) & 0x3) << 7)) as u16;

    b43_phy_write(dev, 0x019a, (ratio & 0xffff) as u16);
    b43_phy_write(dev, 0x019b, ((ratio >> 16) & 0xff) as u16);
    b43_phy_write(dev, 0x019c, m.cfg);
    b43_phy_write(dev, 0x0199, mu);

    b43_phy_write(dev, 0x01a1, (ratio & 0xffff) as u16);
    b43_phy_write(dev, 0x01a2, ((ratio >> 16) & 0xff) as u16);
    b43_phy_write(dev, 0x01a3, m.cfg);
    b43_phy_write(dev, 0x01a0, mu);

    b43_phy_write(dev, 0x1603, (dphase & 0xffff) as u16);
    b43_phy_write(dev, 0x1602, (dphase >> 16) as u16);
    b43_phy_write(dev, 0x1607, (dphase & 0xffff) as u16);
    b43_phy_write(dev, 0x1606, (dphase >> 16) as u16);

    let core0 = b43_phy_read_log(dev, 0x0601);

    b43_phy_write(dev, 0x1601, core0);
}
