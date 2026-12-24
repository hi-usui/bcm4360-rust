// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 7464-9346).


use super::*;
use core::cmp::min;

/// `find_next_bit(&addr, size, offset)` on a one-word bitmap.
fn find_next_bit(addr: u64, size: u32, offset: u32) -> u32 {
    let mut b = offset;
    while b < size && b < 64 {
        if (addr >> b) & 1 != 0 {
            return b;
        }
        b += 1;
    }
    size
}

/// `B43_PHY_AC_REQUIRE_HELD(dev, forbid)` (phy_ac.h): true when the caller
/// must return.
fn require_held(dev: &mut Dev, forbid: u16, func: &[u8]) -> bool {
    b43_phy_ac_require_failed(dev, B43_PHY_AC_STATE_HELD, B43_PHY_AC_STATE_HELD_FORBID | forbid, func)
}

/// `read_poll_timeout_atomic(b43_phy_read, v, !(v & mask), 1, 1000, false,
/// dev, reg)`: true on timeout.
fn phy_poll_clear(dev: &mut Dev, reg: u16, mask: u16) -> bool {
    !poll_atomic(dev, 1, 1000, false, |d| b43_phy_read(d, reg), |v| v & mask == 0).0
}

/// C: phy_ac.c:7464
pub fn b43_phy_ac_txcal_tone_stop(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txcal_tone_stop") {
        return;
    }

    b43_phy_read_log(dev, 0x0464);
    b43_phy_mask(dev, 0x0382, !0x8000u16);
    b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !0x0004u16);
    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let v = dev.phy.ac.bbmult_cal[core as usize];
        b43_phy_ac_bbmult_write(dev, core, &[v]);
    }
    b43_phy_ac_cca_pulse(dev);
    b43_phy_write(dev, 0x0382, 0x0000);
    b43_phy_force_clock(dev, false);
}

/// C: phy_ac.c:7498
pub fn b43_phy_ac_txcal_tone_play(dev: &mut Dev, lo: bool) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txcal_tone_play") {
        return;
    }

    static ZERO: [u16; 2] = [0; 2];

    b43_phy_force_clock(dev, true);
    b43_phy_write(dev, 0x0382, 0x8a09);

    for c in 0..dev.phy.ac.num_cores as u32 {
        let base = (0x40 + c * 0x08) as u16;

        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, base, 16, 2, &ZERO);
        if !lo {
            continue;
        }
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, base + 3, 16, 1, &ZERO);
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, base + 4, 16, 1, &ZERO);
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, base + 5, 16, 1, &ZERO);
    }

    b43_phy_ac_tone_table_write(dev, B43_PHY_AC_DDS_TONE_AMP, 1);
    b43_phy_ac_bbmult_peek(dev);
    let nsamp = b43_phy_ac_tone_nsamp(dev);
    b43_phy_ac_run_samples(dev, nsamp, true);
    udelay(dev, 5);

    for c in 0..dev.phy.ac.num_cores as u32 {
        let st = (c * 0x200) as u16;

        b43_phy_maskset(dev, 0x073a + st, !0x0100u16, 0);
        b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + st, !0x0400u16, 0x0400);
    }

    b43_phy_ac_gain_ladder_write(dev, 0);
}

/// C: phy_ac.c:7539
pub fn b43_phy_ac_txiqlo_res_store(dev: &mut Dev, off: u16, v: &[u16], n: u8) {
    static WANTED: [u16; 6] = [0x40, 0x43, 0x48, 0x4b, 0x50, 0x53];

    for i in 0..WANTED.len() {
        if WANTED[i] != off {
            continue;
        }
        let res = &mut dev.phy.ac.txiqlo_res[i];
        res.off = off;
        res.n = n;
        res.v[0] = v[0];
        if n > 1 {
            res.v[1] = v[1];
        }
        return;
    }
}

/// C: phy_ac.c:7585
pub fn b43_phy_ac_txiqlo_cmd(dev: &mut Dev, cmd: u16, core_off: u16, pre_clear_offs: &[u16], n_pre_clear: u8, rd_off: u16, rw_len: u8, wr_off: u16) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txiqlo_cmd") {
        return;
    }

    static ZERO: u16 = 0;
    let mut result = [0u16; 2];

    let bw = b43_ppr_bw(dev.phy.ac.cal_width);
    b43_phy_write(dev, 0x0381, (0x7976 + 0x11 * bw) as u16);
    for i in 0..n_pre_clear as usize {
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, pre_clear_offs[i], 16, 1, &ZERO);
    }
    b43_phy_write(dev, 0x0383, 0x003d);
    b43_phy_write(dev, 0x0380, cmd);

    if phy_poll_clear(dev, 0x0380, 0x8000) {
        hw_err!("AC-PHY: TX IQ/LO cal busy timeout (0x0380 stuck, cmd=0x{:04x})\n", cmd);
    }

    b43_radio_read_log(dev, 0x0144 + core_off);
    b43_actab_read_bulk(dev, B43_ACTAB_IQLOCAL as u16, rd_off, 16, rw_len as usize, &mut result);
    b43_phy_ac_tbl_write_gate(dev, false);
    b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, wr_off, 16, rw_len as usize, &result);
    b43_phy_ac_txiqlo_res_store(dev, wr_off, &result, rw_len);
}

/// The anonymous struct of `b43_phy_ac_txiqlo_cmds[]`: the result is read at
/// 0x80 + 7 * core + k and committed at 0x40 + 8 * core + k.
#[derive(Clone, Copy, Debug)]
pub struct PhyAcTxiqloCmd {
    pub cmd: u16,
    pub k: u8,
    pub len: u8,
    pub n_clr: u8,
}

/// C: phy_ac.c:7639 `b43_phy_ac_txiqlo_cmds`
pub static B43_PHY_AC_TXIQLO_CMDS: [PhyAcTxiqloCmd; 6] = [
    PhyAcTxiqloCmd { cmd: 0x0434, k: 5, len: 1, n_clr: 2 },
    PhyAcTxiqloCmd { cmd: 0x0334, k: 4, len: 1, n_clr: 1 },
    PhyAcTxiqloCmd { cmd: 0x0084, k: 0, len: 2, n_clr: 0 },
    PhyAcTxiqloCmd { cmd: 0x0267, k: 3, len: 1, n_clr: 0 },
    PhyAcTxiqloCmd { cmd: 0x0056, k: 0, len: 2, n_clr: 0 },
    PhyAcTxiqloCmd { cmd: 0x0234, k: 3, len: 1, n_clr: 0 },
];

/// C: phy_ac.c:7662
pub fn b43_phy_ac_txiqlo_run(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txiqlo_run") {
        return;
    }

    for core in 0..B43_PHY_AC_MAX_CORES as u32 {
        let clr: [u16; 2] = [(0x43 + 8 * core) as u16, (0x44 + 8 * core) as u16];

        if core == 1 || (core == 2 && (dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP) != 0) {
            b43_phy_ac_gain_ladder_write(dev, core);
        }

        for i in 0..B43_PHY_AC_TXIQLO_CMDS.len() {
            let k = B43_PHY_AC_TXIQLO_CMDS[i].k as u32;

            b43_phy_ac_txiqlo_cmd(
                dev,
                (((0x8 + core) << 12) | B43_PHY_AC_TXIQLO_CMDS[i].cmd as u32) as u16,
                (core * 0x200) as u16,
                &clr,
                B43_PHY_AC_TXIQLO_CMDS[i].n_clr,
                (0x80 + 7 * core + k) as u16,
                B43_PHY_AC_TXIQLO_CMDS[i].len,
                (0x40 + 8 * core + k) as u16,
            );
        }
    }

    for i in 0..dev.phy.ac.txiqlo_res.len() {
        let v = dev.phy.ac.txiqlo_res[i].v;
        let n = dev.phy.ac.txiqlo_res[i].n;
        let off = (0x60 + 2 * i) as u16;

        if n == 0 {
            continue;
        }
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, off, 16, n as usize, &v);
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, off + 0x10, 16, n as usize, &v);
    }

    dev.phy.ac.txiqlo_res_cal = dev.phy.ac.txiqlo_res;
}

/// C: phy_ac.c:7719
pub fn b43_phy_ac_loft_add(a: u16, b: u16) -> u16 {
    (((((a >> 8) as u32 + (b >> 8) as u32) & 0xff) << 8) | ((a as u32 + b as u32) & 0xff)) as u16
}

/// C: phy_ac.c:7752
pub fn b43_phy_ac_loft_lut_base(dev: &mut Dev, core: u32, off: u32) -> u16 {
    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        return 0x0000;
    }
    let freq = (5000 + 5 * dev.phy.ac.cal_channel as u32) as u16;
    let grp = b43_phy_ac_pa5g_group(dev, freq);

    if core == 0 {
        return 0x0000;
    }
    if core == 1 {
        if grp < 3 {
            return 0x0000;
        }
        return if off <= 0x1a { 0xf6fb } else { 0xec00 };
    }
    if grp < 2 {
        return if off <= 0x20 { 0xf8fc } else { 0xf6f2 };
    }
    if off <= 0x1c {
        0xfafb
    } else {
        0xf6f6
    }
}

/// C: phy_ac.c:7785
pub fn b43_phy_ac_loft_lut_fill(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loft_lut_fill") {
        return;
    }

    let mut lo = [0u16; 3];

    for core in 0..dev.phy.ac.num_cores as usize {
        lo[core] = dev.phy.ac.txiqlo_res[2 * core + 1].v[0];
    }

    for i in 0..0x80u32 {
        for core in 0..dev.phy.ac.num_cores as u32 {
            let base = b43_phy_ac_loft_lut_base(dev, core, i);
            let v = b43_phy_ac_loft_add(lo[core as usize], base);

            b43_actab_write_bulk_scoped(dev, B43_ACTAB_LOFT(core), i as u16, 16, 1, &v);
        }
    }
}

/// C: phy_ac.c:7817
pub fn b43_phy_ac_txcal_restore(dev: &mut Dev) {
    b43_phy_ac_txpwr_by_index(dev, B43_PHY_AC_TXPWR_INDEX_DEFAULT as u8);
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txcal_restore") {
        return;
    }

    static GAIN_CFG: [u16; 16] = [
        0x073e, 0x0721, 0x0729, 0x0720, 0x0728, 0x0724, 0x0736, 0x0723,
        0x0735, 0x0737, 0x0738, 0x0727, 0x073c, 0x0725, 0x0739, 0x073a,
    ];

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;

        for k in 0..GAIN_CFG.len() {
            let v = dev.phy.ac.rfctrl_saved[core as usize][(GAIN_CFG[k] - 0x0720) as usize];
            b43_phy_write(dev, GAIN_CFG[k] + stride, v);
        }
    }

    let gate = dev.phy.ac.cal_gate_saved;
    b43_phy_write(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, gate);
    let r040f = dev.phy.ac.cal_040f_saved;
    b43_phy_write(dev, 0x040f, r040f);
    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:7860
pub fn b43_phy_ac_cal_chain_restore(dev: &mut Dev, with_tune: bool) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_cal_chain_restore") {
        return;
    }

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;

        for k in 0..B43_PHY_AC_CHAIN_RANGE_REGS.len() {
            let v = dev.phy.ac.chain_range_saved[core as usize][k];
            b43_radio_write(dev, B43_PHY_AC_CHAIN_RANGE_REGS[k] + stride, v);
        }
    }

    b43_phy_ac_classctl_write(dev, true);
    b43_phy_ac_classctl_write_peeked(dev, false);

    b43_phy_ac_adc_hold(dev, true);
    b43_phy_ac_clip_det(dev, true);

    b43_phy_write(dev, 0x0339, 0x0fff);

    for core in 0..dev.phy.ac.num_cores as u32 {
        let v = dev.phy.ac.r0678_txcal[core as usize];
        b43_phy_write(dev, (0x0678 + core * 0x200) as u16, v);
    }

    if with_tune {
        b43_phy_ac_read_chain_gaincurves(dev);

        for core in 0..dev.phy.ac.num_cores as u32 {
            let reg = (0x0678 + core * 0x200) as u16;

            let v = b43_phy_read(dev, reg);
            dev.phy.ac.r0678_rxgain[core as usize] = v;
            b43_phy_maskset(dev, reg, !0x0001u16, 0);
        }
    }

    b43_phy_ac_rx_gate_with_adc_hold(dev, true);

    b43_phy_write(dev, 0x0339, 0x0000);

    b43_phy_ac_cca_pulse(dev);

    if !with_tune {
        return;
    }

    b43_phy_read_log(dev, B43_PHY_AC_CLASSCTL);
    b43_phy_ac_classctl_write_peeked(dev, true);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        b43_phy_ac_cal_radio_setup(dev, core);
    }
}

/// C: phy_ac.c:7946
pub fn b43_phy_ac_rxgain_perchan_tail(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;
    let coremask = dev.phy.ac.coremask as u8;

    let mut s739 = [0u16; 3];
    let mut s73a = [0u16; 3];
    let mut s725 = [0u16; 3];

    for c in set_bits(dev.phy.ac.coremask, num_cores as u8) {
        let s = (c * 0x200) as u16;
        let c = c as usize;

        s739[c] = b43_phy_read_log(dev, B43_PHY_AC_AFE_C1_OVER + s);
        b43_phy_write(dev, B43_PHY_AC_AFE_C1_OVER + s, s739[c] | 0x0080);
        s73a[c] = b43_phy_read_log(dev, 0x073a + s);
        b43_phy_write(dev, 0x073a + s, s73a[c]);
        s725[c] = b43_phy_read_log(dev, B43_PHY_AC_AFE_C1 + s);
        b43_phy_write(dev, B43_PHY_AC_AFE_C1 + s, s725[c] | 0x0004);
    }

    for c in (0..num_cores).rev() {
        let s = (c * 0x200) as u16;

        if ((coremask as u32) >> c) & 1 == 0 {
            continue;
        }

        b43_phy_write(dev, B43_PHY_AC_AFE_C1 + s, s725[c as usize]);
        b43_phy_write(dev, 0x073a + s, s73a[c as usize]);
        b43_phy_write(dev, B43_PHY_AC_AFE_C1_OVER + s, s739[c as usize]);
    }
}

/// C: phy_ac.c:7989
pub fn b43_phy_ac_txiq_setup(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txiq_setup") {
        return;
    }

    let gate = b43_phy_read(dev, B43_PHY_AC_REG_TBL_WRITE_GATE);
    dev.phy.ac.cal_gate_saved = gate;
    b43_phy_ac_cal_040f_save(dev);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        b43_phy_ac_cal_rfctrl_core(dev, (core * 0x200) as u16, 0x022a);
    }

    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0040u16, 0x0040);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0080u16, 0x0080);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0100u16, 0x0100);

    b43_phy_ac_rxgain_perchan_tail(dev);
}

/// C: phy_ac.c:8028
pub fn b43_phy_ac_tx_gain_bbmult_load(dev: &mut Dev) {
    let gate = b43_phy_ac_tbl_write_lock(dev);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let lo = (0x0063 + 4 * core) as u16;
        let hi = (0x0073 + 4 * core) as u16;

        for i in 0..3u32 {
            b43_actab_read_log(dev, B43_ACTAB_RFSEQ, (0x0100 + core + 3 * i) as u16, 1);
        }
        for i in 0..3u32 {
            let v = dev.phy.ac.gaincurve_coeff[core as usize][i as usize];
            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0100 + core + 3 * i) as u16, 16, 1, &v);
        }

        let mut saved = dev.phy.ac.bbmult_saved[core as usize];
        b43_actab_read_bulk(dev, B43_ACTAB_IQLOCAL as u16, lo, 16, 1, &mut saved);
        dev.phy.ac.bbmult_saved[core as usize] = saved;
        let inner = b43_phy_ac_tbl_write_lock(dev);
        let v = dev.phy.ac.bbmult_cal[core as usize];
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, lo, 16, 1, &v);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, hi, 16, 1, &v);
        b43_phy_ac_tbl_write_unlock(dev, inner);
    }

    b43_phy_ac_tbl_write_unlock(dev, gate);
}

/// C: phy_ac.c:8065
pub fn b43_phy_ac_txcal_gain_load(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txcal_gain_load") {
        return;
    }

    b43_phy_ac_tx_gain_bbmult_load(dev);
}

/// C: phy_ac.c:8083
pub fn b43_phy_ac_txiq_run(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_txiq_run") {
        return;
    }

    static CMDS: [u16; 2] = [0x0084, 0x0056];

    for core in 0..B43_PHY_AC_MAX_CORES as u32 {
        for i in 0..CMDS.len() {
            b43_phy_ac_txiqlo_cmd(
                dev,
                (((0x8 + core) << 12) | CMDS[i] as u32) as u16,
                (core * 0x200) as u16,
                &[],
                0,
                (0x80 + 7 * core) as u16,
                2,
                (0x40 + 8 * core) as u16,
            );
        }
        if dev.phy.ac.coremask & !(genmask(core, 0) as u64) != 0 {
            b43_phy_ac_gain_ladder_write(dev, core + 1);
        }
    }
}

/// C: phy_ac.c:8110
pub fn b43_phy_ac_loft_lut_reset(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loft_lut_reset") {
        return;
    }

    for off in 0..128u32 {
        for core in 0..dev.phy.ac.num_cores as u32 {
            let v = b43_phy_ac_loft_lut_base(dev, core, off);

            b43_actab_write_bulk_scoped(dev, B43_ACTAB_LOFT(core), off as u16, 16, 1, &v);
        }
    }
}

/// C: phy_ac.c:8136
pub fn b43_phy_ac_rxiqcal_setup(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxiqcal_setup") {
        return;
    }

    b43_phy_ac_force_rf_sequence(dev, B43_PHY_AC_RF_SEQ_RST2RX);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        b43_phy_write(dev, (0x06a0 + c * 0x200) as u16, 0x0000);
        b43_phy_write(dev, (0x06a1 + c * 0x200) as u16, 0x0000);
    }

    b43_phy_maskset(dev, 0x0211, !0x0001u16, 0);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let off = (0x0060 + 4 * c) as u16;

        b43_actab_read_log(dev, B43_ACTAB_IQLOCAL, off, 2);
        b43_phy_ac_tbl_write_gate(dev, false);
        let v = dev.phy.ac.txiqlo_res[2 * c as usize].v;
        b43_actab_write_bulk_scoped(dev, B43_ACTAB_IQLOCAL as u16, off, 16, 2, &v);
    }
}

/// C: phy_ac.c:8174 `b43_phy_ac_rxgain_cfg_regs`
pub static B43_PHY_AC_RXGAIN_CFG_REGS: [u16; 25] = [
    0x0720, 0x0721, 0x0722, 0x0723, 0x0724, 0x0725, 0x0726, 0x0727,
    0x0728, 0x0729, 0x0732, 0x0733, 0x0730, 0x0731, 0x0734, 0x0735,
    0x0737, 0x0738, 0x0736, 0x0739, 0x073a, 0x073b, 0x073c, 0x073d,
    0x0747,
];

/// C: phy_ac.c:8181
pub fn b43_phy_ac_rxgain_cfg_saved(ac: &PhyAc, core: u32, reg: u16) -> u16 {
    if reg == 0x073e {
        return ac.rxgain_cfg_saved[core as usize][25];
    }
    for i in 0..B43_PHY_AC_RXGAIN_CFG_REGS.len() {
        if B43_PHY_AC_RXGAIN_CFG_REGS[i] == reg {
            return ac.rxgain_cfg_saved[core as usize][i];
        }
    }
    warn_on(true);
    0
}

/// C: phy_ac.c:8202
pub fn b43_phy_ac_rxgain_save(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxgain_save") {
        return;
    }

    static BBMULT_OFF: [u16; B43_PHY_AC_MAX_CORES as usize] = [0x0063, 0x0067, 0x006b];

    b43_phy_ac_cal_040f_save(dev);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;
        let c = core as usize;

        for i in 0..B43_PHY_AC_RXGAIN_CFG_REGS.len() {
            let v = b43_phy_read_log(dev, B43_PHY_AC_RXGAIN_CFG_REGS[i] + stride);
            dev.phy.ac.rxgain_cfg_saved[c][i] = v;
        }

        b43_actab_read_log(dev, B43_ACTAB_IQLOCAL, BBMULT_OFF[c], 1);

        for i in 0..3u32 {
            let mut v = dev.phy.ac.rfseq_gain_saved[c][i as usize];
            b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0100 + core + i * 3) as u16, 16, 1, &mut v);
            dev.phy.ac.rfseq_gain_saved[c][i as usize] = v;
        }

        let v = b43_phy_read_log(dev, 0x073e + stride);
        dev.phy.ac.rxgain_cfg_saved[c][25] = v;
    }
}

/// C: phy_ac.c:8246
pub fn b43_phy_ac_rxgain_set(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxgain_set") {
        return;
    }

    // struct mod_op
    #[derive(Clone, Copy)]
    struct ModOp {
        reg: u16,
        mask: u16,
        val: u16,
        bw_step: u16,
        from: u8,
    }
    static PHASE1: [ModOp; 52] = [
        ModOp { reg: 0x073e, mask: 0x0010, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073e, mask: 0x0020, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073e, mask: 0x1000, val: 0x1000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073a, mask: 0x0007, val: 0x0000, bw_step: 0, from: B2J_73A_07 },
        ModOp { reg: 0x0725, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0739, mask: 0x007e, val: 0x0000, bw_step: 0, from: B2J_739_7E },
        ModOp { reg: 0x0725, mask: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073a, mask: 0x0008, val: 0x0000, bw_step: 0, from: B2J_73A_08 },
        ModOp { reg: 0x0725, mask: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073a, mask: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0725, mask: 0x0080, val: 0x0080, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x073a, mask: 0x0060, val: 0x0000, bw_step: 0, from: B2J_73A_60 },
        ModOp { reg: 0x0725, mask: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0020, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0040, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x1000, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x1000, val: 0x1000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0xe000, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x2000, val: 0x2000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0728, mask: 0x3800, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x4000, val: 0x4000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0400, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0400, val: 0x0400, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0728, mask: 0x0002, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0720, mask: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0200, val: 0x0200, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0200, val: 0x0200, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0040, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0040, val: 0x0040, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0100, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0010, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0200, val: 0x0200, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0200, val: 0x0200, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0008, val: 0x0008, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0008, val: 0x0008, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0080, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0080, val: 0x0080, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0004, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0004, val: 0x0004, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0002, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0002, val: 0x0002, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0736, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0724, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
    ];
    static PHASE2: [ModOp; 12] = [
        ModOp { reg: 0x0735, mask: 0x0700, val: 0x0000, bw_step: 0x0100, from: B2J_LIT },
        ModOp { reg: 0x0723, mask: 0x0008, val: 0x0008, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0735, mask: 0x3800, val: 0x0000, bw_step: 0x0800, from: B2J_LIT },
        ModOp { reg: 0x0723, mask: 0x0010, val: 0x0010, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0737, mask: 0x00ff, val: 0x0000, bw_step: 0, from: B2J_LPF },
        ModOp { reg: 0x0723, mask: 0x0200, val: 0x0200, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0735, mask: 0x4000, val: 0x0000, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0723, mask: 0x0020, val: 0x0020, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0735, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0723, mask: 0x0001, val: 0x0001, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0729, mask: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
        ModOp { reg: 0x0721, mask: 0x0100, val: 0x0100, bw_step: 0, from: B2J_LIT },
    ];
    let g = b43_phy_ac_rxgain_bw(dev);
    let bw = b43_ppr_bw(dev.phy.ac.cal_width);
    let mut lpf: u16 = 0;

    let v = b43_phy_read_log(dev, B43_PHY_AC_RF_SEQ_MODE);
    dev.phy.ac.rfseq_mode_saved = v;
    let coremask = dev.phy.ac.coremask as u16;
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x0007u16, coremask);
    b43_phy_maskset(dev, B43_PHY_AC_RF_SEQ_MODE, !0x7000u16, 0x0000);

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;

        for i in 0..PHASE1.len() {
            let val = b43_phy_ac_rxgain_field(g, PHASE1[i].from, PHASE1[i].val);
            b43_phy_maskset(dev, PHASE1[i].reg + stride, !PHASE1[i].mask, val);
        }

        b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, B43_PHY_AC_RXLPF_LO_CELL[bw as usize][core as usize], 16, 1, &mut lpf);

        for i in 0..PHASE2.len() {
            let val = if PHASE2[i].from == B2J_LPF {
                (lpf >> 6) & 0xff
            } else {
                (PHASE2[i].val as u32 + PHASE2[i].bw_step as u32 * bw) as u16
            };

            b43_phy_maskset(dev, PHASE2[i].reg + stride, !PHASE2[i].mask, val);
        }

        b43_phy_read_log(dev, 0x0678 + stride);
        b43_phy_maskset(dev, 0x0678 + stride, !0x0001u16, 0);
    }
}

/// C: phy_ac.c:8340 `b43_phy_ac_iqcal_radio_regs`
pub static B43_PHY_AC_IQCAL_RADIO_REGS: [u16; 6] = [0x0020, 0x0021, 0x0022, 0x0023, 0x003a, 0x003d];

/// `struct b43_phy_ac_rad_mod_op`
#[derive(Clone, Copy, Debug)]
pub struct PhyAcRadModOp {
    pub reg: u16,
    pub mask: u16,
    pub val: u16,
}

/// C: phy_ac.c:8354 `b43_phy_ac_iqcal_config_5g`
pub static B43_PHY_AC_IQCAL_CONFIG_5G: [PhyAcRadModOp; 10] = [
    PhyAcRadModOp { reg: 0x0023, mask: 0x0100, val: 0x0000 },
    PhyAcRadModOp { reg: 0x003d, mask: 0x0010, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0023, mask: 0x0020, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0023, mask: 0x0040, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0021, mask: 0x0020, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0021, mask: 0x0004, val: 0x0004 },
    PhyAcRadModOp { reg: 0x0023, mask: 0x0001, val: 0x0001 },
    PhyAcRadModOp { reg: 0x0023, mask: 0x0200, val: 0x0200 },
    PhyAcRadModOp { reg: 0x0021, mask: 0x0003, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0023, mask: 0x0006, val: 0x0000 },
];

/// C: phy_ac.c:8375 `b43_phy_ac_iqcal_config_2g`
pub static B43_PHY_AC_IQCAL_CONFIG_2G: [PhyAcRadModOp; 10] = [
    PhyAcRadModOp { reg: 0x0022, mask: 0x0100, val: 0x0000 },
    PhyAcRadModOp { reg: 0x003a, mask: 0x0010, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0022, mask: 0x0020, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0022, mask: 0x0040, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0020, mask: 0x0020, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0020, mask: 0x0004, val: 0x0004 },
    PhyAcRadModOp { reg: 0x0022, mask: 0x0200, val: 0x0200 },
    PhyAcRadModOp { reg: 0x0022, mask: 0x0080, val: 0x0080 },
    PhyAcRadModOp { reg: 0x0020, mask: 0x0003, val: 0x0000 },
    PhyAcRadModOp { reg: 0x0022, mask: 0x0006, val: 0x0000 },
];

/// C: phy_ac.c:8397
pub fn b43_phy_ac_loopback_radio_setup(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loopback_radio_setup") {
        return;
    }

    let configs: &[PhyAcRadModOp; 10] = if b43_current_band(dev) == NL80211_BAND_2GHZ {
        &B43_PHY_AC_IQCAL_CONFIG_2G
    } else {
        &B43_PHY_AC_IQCAL_CONFIG_5G
    };

    for core in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;
        let c = core as usize;

        for i in 0..B43_PHY_AC_IQCAL_RADIO_REGS.len() {
            let v = b43_radio_read(dev, B43_PHY_AC_IQCAL_RADIO_REGS[i] + stride);
            dev.phy.ac.iqcal_radio_saved[c][i] = v;
        }

        for i in 0..B43_PHY_AC_IQCAL_RADIO_REGS.len() {
            b43_radio_write(dev, B43_PHY_AC_IQCAL_RADIO_REGS[i] + stride, 0);
        }

        for i in 0..B43_PHY_AC_IQCAL_CONFIG_5G.len() {
            b43_radio_maskset(dev, configs[i].reg + stride, !configs[i].mask, configs[i].val);
        }
    }
}

/// C: phy_ac.c:8441
pub fn b43_phy_ac_loopback_gain_apply(dev: &mut Dev, with_peek_preamble: bool, core_mask: u8, r734_vals: &[u16]) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loopback_gain_apply") {
        return;
    }

    let band_2g = b43_current_band(dev) == NL80211_BAND_2GHZ;
    let r730: u16 = if band_2g { 0x0080 } else { 0x00b0 };
    let r731: u16 = if band_2g { 0x0000 } else { 0x0004 };
    let txgain_entry: u16 = if band_2g { 0x000a } else { 0x0000 };

    if with_peek_preamble {
        b43_phy_read_log(dev, 0x06dc);
        b43_phy_read_log(dev, 0x08dc);
        b43_phy_read_log(dev, 0x0adc);
    }

    for core in 0..dev.phy.ac.num_cores as u32 {
        let stride = (core * 0x200) as u16;
        let mut gc = PhyAcGaincurve::default();

        if (core_mask as u32) & (1u32 << core) == 0 {
            continue;
        }

        b43_phy_write(dev, 0x0730 + stride, r730);
        b43_phy_write(dev, 0x0731 + stride, r731);
        b43_phy_write(dev, 0x0734 + stride, r734_vals[core as usize]);

        b43_phy_maskset(dev, 0x0722 + stride, !0x0002u16, 0x0002);
        b43_phy_maskset(dev, 0x0722 + stride, !0x0004u16, 0x0004);
        b43_phy_maskset(dev, 0x0722 + stride, !0x0008u16, 0x0008);

        let gate = b43_phy_ac_tbl_write_lock(dev);

        b43_phy_ac_read_gaincurve(dev, txgain_entry, &mut gc);
        dev.phy.ac.bbmult_meas = gc.bbmult as u16;
        let bbmult_val: u16 = gc.bbmult as u16;

        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0100 + core) as u16, 16, 1, &gc.coeff[0]);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0103 + core) as u16, 16, 1, &gc.coeff[1]);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0106 + core) as u16, 16, 1, &gc.coeff[2]);

        let inner = b43_phy_ac_tbl_write_lock(dev);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + core * 4) as u16, 16, 1, &bbmult_val);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0073 + core * 4) as u16, 16, 1, &bbmult_val);
        b43_phy_ac_tbl_write_unlock(dev, inner);

        b43_phy_ac_tbl_write_unlock(dev, gate);
    }
}

/// C: phy_ac.c:8517
pub fn b43_phy_ac_rx_tone_play(dev: &mut Dev) {
    b43_phy_ac_bbmult_peek(dev);

    b43_phy_ac_cca_pulse(dev);

    let nsamp = b43_phy_ac_tone_nsamp(dev);
    b43_phy_ac_run_samples(dev, nsamp, false);

    b43_phy_ac_rxgain_perchan_tail(dev);
}

/// C: phy_ac.c:8538
pub fn b43_phy_ac_iqest_wait(dev: &mut Dev) {
    if phy_poll_clear(dev, 0x0270, 0x0001) {
        hw_err!("AC-PHY: IQ estimator busy timeout (0x0270 stuck)\n");
    }
}

/// C: phy_ac.c:8555
pub fn b43_phy_ac_loopback_gain_measure(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loopback_gain_measure") {
        return;
    }

    b43_phy_ac_rx_tone_play(dev);

    b43_phy_write(dev, 0x0272, 0x0400);
    b43_phy_maskset(dev, 0x0271, !0x00ffu16, 0x0020);
    b43_phy_maskset(dev, 0x0270, !0x0002u16, 0);
    b43_phy_maskset(dev, 0x0270, !0x0001u16, 0x0001);
    b43_phy_ac_iqest_wait(dev);
    b43_phy_read_log(dev, 0x0270);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        b43_phy_ac_iq_acc_peek(dev, c, false);
    }

    b43_phy_read_log(dev, 0x0464);
    b43_phy_set(dev, B43_PHY_AC_SAMP_PLAY_CTL, B43_PHY_AC_SAMP_PLAY_STOP);
    b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !0x0004u16);
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let v = dev.phy.ac.bbmult_meas;
        b43_phy_ac_bbmult_write(dev, c, &[v]);
    }

    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:8598
pub fn rxiqcal_meas_gain_prog_poll(dev: &mut Dev, others: u64) {
    let mut n: usize = 0;
    let mut order = [0u8; B43_PHY_AC_MAX_CORES as usize];
    let mut saved = [[0u16; 4]; B43_PHY_AC_MAX_CORES as usize];

    for core in set_bits(others, dev.phy.ac.num_cores) {
        let stride = (core * 0x200) as u16;

        saved[n][0] = b43_phy_read_log(dev, 0x0720 + stride);
        saved[n][1] = b43_phy_read_log(dev, 0x0728 + stride);
        saved[n][2] = b43_phy_read_log(dev, 0x0721 + stride);
        saved[n][3] = b43_phy_read_log(dev, 0x0729 + stride);
        order[n] = core as u8;
        n += 1;

        b43_phy_maskset(dev, 0x0720 + stride, !0x0001u16, 0x0001);
        b43_phy_maskset(dev, 0x0728 + stride, !0x0001u16, 0);
        b43_phy_maskset(dev, 0x0721 + stride, !0x0004u16, 0x0004);
        b43_phy_maskset(dev, 0x0729 + stride, !0x0002u16, 0);
    }

    b43_phy_maskset(dev, 0x0270, !0x0001u16, 0x0001);

    b43_phy_ac_iqest_wait(dev);

    while n > 0 {
        n -= 1;
        let stride = (order[n] as u32 * 0x200) as u16;

        b43_phy_write(dev, 0x0729 + stride, saved[n][3]);
        b43_phy_write(dev, 0x0721 + stride, saved[n][2]);
        b43_phy_write(dev, 0x0728 + stride, saved[n][1]);
        b43_phy_write(dev, 0x0720 + stride, saved[n][0]);
    }

    b43_phy_read_log(dev, 0x0270);
}

pub const B43_PHY_AC_LOOPBACK_PWR_LO: u32 = 0x0b57;
pub const B43_PHY_AC_LOOPBACK_PWR_HI: u32 = 0x169e;
pub const B43_PHY_AC_LOOPBACK_IDX_5G: u32 = 4;
pub const B43_PHY_AC_LOOPBACK_IDX_2G: u32 = 0;
pub const B43_PHY_AC_LOOPBACK_IDX_MAX: u32 = 7;
pub const B43_PHY_AC_LOOPBACK_REG: u16 = 0x0734;

/// C: phy_ac.c:8671
pub fn b43_phy_ac_loopback_steps(from: u32, to: u32) -> u32 {
    let mut from = from;
    let mut n: u32 = 0;

    if from == 0 {
        return B43_PHY_AC_LOOPBACK_IDX_MAX;
    }
    while from < to {
        from <<= 1;
        n = n.wrapping_add(1);
    }
    n
}

/// C: phy_ac.c:8689
pub fn b43_phy_ac_loopback_step(dev: &mut Dev, core: u32, up: bool, idx: &mut u8) -> bool {
    if core >= B43_PHY_AC_MAX_CORES as u32 {
        return true;
    }
    let acc = &dev.phy.ac.iq_acc[core as usize];
    let pwr = b43_tone_pwr(acc.ii[0], acc.qq[0], 1024);

    if !up && pwr > B43_PHY_AC_LOOPBACK_PWR_HI && *idx != 0 {
        let n = b43_phy_ac_loopback_steps(B43_PHY_AC_LOOPBACK_PWR_HI, pwr);
        *idx = idx.wrapping_sub(min(n, (*idx as u32 + 1) / 2) as u8);
        return false;
    }
    if up && pwr < B43_PHY_AC_LOOPBACK_PWR_LO && (*idx as u32) < B43_PHY_AC_LOOPBACK_IDX_MAX {
        let n = b43_phy_ac_loopback_steps(pwr, B43_PHY_AC_LOOPBACK_PWR_LO);
        *idx = min((*idx as u32).wrapping_add(n), B43_PHY_AC_LOOPBACK_IDX_MAX) as u8;
        return false;
    }
    true
}

/// C: phy_ac.c:8739
pub fn b43_phy_ac_loopback_gain_search(dev: &mut Dev) {
    static UNWIRED_SCHED: [u16; 3] = [4, 1, 0];
    let up = b43_current_band(dev) == NL80211_BAND_2GHZ;
    let mut searching: u64 = dev.phy.ac.coremask;
    let unwired: u64 = ((1u64 << dev.phy.ac.num_cores) - 1) & !dev.phy.ac.coremask;
    let mut r734 = [0u16; B43_PHY_AC_MAX_CORES as usize];
    let mut idx = [0u8; B43_PHY_AC_MAX_CORES as usize];
    let mut round: u32 = 0;

    for c in 0..B43_PHY_AC_MAX_CORES as usize {
        idx[c] = (if up { B43_PHY_AC_LOOPBACK_IDX_2G } else { B43_PHY_AC_LOOPBACK_IDX_5G }) as u8;
    }

    while searching != 0 {
        let mut mask = searching as u8;

        if round >= 8 {
            hw_err!("AC-PHY: loopback gain search did not converge\n");
            break;
        }

        for c in set_bits(searching, dev.phy.ac.num_cores) {
            r734[c as usize] = idx[c as usize] as u16;
        }
        if (round as usize) < UNWIRED_SCHED.len() {
            mask |= unwired as u8;
            for c in set_bits(unwired, dev.phy.ac.num_cores) {
                r734[c as usize] = UNWIRED_SCHED[round as usize];
            }
        }

        b43_phy_ac_loopback_gain_apply(dev, round == 0, mask, &r734);
        b43_phy_ac_rxiqcal_tone_load(dev, 1);
        b43_phy_ac_loopback_gain_measure(dev);

        for c in set_bits(searching, dev.phy.ac.num_cores) {
            if b43_phy_ac_loopback_step(dev, c, up, &mut idx[c as usize]) {
                searching &= !(1u64 << c);
            }
        }
        round += 1;
    }
}

/// C: phy_ac.c:8800
pub fn b43_phy_ac_iq_acc_peek(dev: &mut Dev, core: u32, measurement: bool) {
    let stride = core.wrapping_mul(0x200) as u16;

    let ii_hi = b43_phy_read_log(dev, 0x06c3u16.wrapping_add(stride));
    let ii_lo = b43_phy_read_log(dev, 0x06c2u16.wrapping_add(stride));
    let qq_hi = b43_phy_read_log(dev, 0x06c5u16.wrapping_add(stride));
    let qq_lo = b43_phy_read_log(dev, 0x06c4u16.wrapping_add(stride));
    let iq_hi = b43_phy_read_log(dev, 0x06c1u16.wrapping_add(stride));
    let iq_lo = b43_phy_read_log(dev, 0x06c0u16.wrapping_add(stride));

    if core >= B43_PHY_AC_MAX_CORES as u32 {
        return;
    }
    let acc = &mut dev.phy.ac.iq_acc[core as usize];

    let iq = ((((iq_hi as u32) << 16) | iq_lo as u32) as i32) as i64;
    if measurement && !acc.measuring {
        acc.measuring = true;
        acc.rounds = 0;
        acc.solved = false;
    } else if !measurement {
        acc.measuring = false;
    }

    let mut i = B43_PHY_AC_IQ_ROUNDS as usize - 1;
    while i > 0 {
        acc.ii[i] = acc.ii[i - 1];
        acc.qq[i] = acc.qq[i - 1];
        acc.iq[i] = acc.iq[i - 1];
        i -= 1;
    }
    acc.ii[0] = ((ii_hi as u32) << 16) | ii_lo as u32;
    acc.qq[0] = ((qq_hi as u32) << 16) | qq_lo as u32;
    acc.iq[0] = iq as i32;
    acc.rounds = acc.rounds.wrapping_add(1);
}

/// C: phy_ac.c:8841
pub fn rxiqcal_meas_peek_c0_c5(dev: &mut Dev, core: u32) {
    b43_phy_ac_iq_acc_peek(dev, core, true);
}

/// C: phy_ac.c:8850
pub fn rxiqcal_meas_setup(dev: &mut Dev) {
    let v: u16 = if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80 { 0x3000 } else { 0x4000 };
    b43_phy_write(dev, 0x0272, v);
    b43_phy_maskset(dev, 0x0271, !0x00ffu16, 0x0020);
    b43_phy_maskset(dev, 0x0270, !0x0002u16, 0);
}

/// C: phy_ac.c:8860
pub fn rxiqcal_meas_arm_all(dev: &mut Dev, measurement: bool) {
    b43_phy_maskset(dev, 0x0270, !0x0001u16, 0x0001);
    b43_phy_ac_iqest_wait(dev);
    b43_phy_read_log(dev, 0x0270);
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let s = (c * 0x200) as u16;

        if measurement {
            b43_phy_ac_iq_acc_peek(dev, c, true);
            continue;
        }
        b43_phy_read_log(dev, 0x06c3 + s);
        b43_phy_read_log(dev, 0x06c2 + s);
        b43_phy_read_log(dev, 0x06c5 + s);
        b43_phy_read_log(dev, 0x06c4 + s);
        b43_phy_read_log(dev, 0x06c1 + s);
        b43_phy_read_log(dev, 0x06c0 + s);
    }
}

/// C: phy_ac.c:8890
pub fn b43_phy_ac_rxiqcal_tone_measure(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxiqcal_tone_measure") {
        return;
    }

    b43_phy_ac_rx_tone_play(dev);

    rxiqcal_meas_setup(dev);

    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        rxiqcal_meas_arm_all(dev, true);
        b43_phy_ac_loopback_radio_restore(dev);
        b43_phy_ac_rxgain_perchan_tail(dev);
        rxiqcal_meas_setup(dev);
        rxiqcal_meas_arm_all(dev, false);
        b43_phy_ac_loopback_radio_setup(dev);
    } else {
        for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
            let others = dev.phy.ac.coremask & !(1u64 << c);
            rxiqcal_meas_gain_prog_poll(dev, others);
            rxiqcal_meas_peek_c0_c5(dev, c);
        }
    }

    b43_phy_read_log(dev, 0x0464);
    b43_phy_set(dev, B43_PHY_AC_SAMP_PLAY_CTL, B43_PHY_AC_SAMP_PLAY_STOP);
    b43_phy_mask(dev, B43_PHY_AC_SAMP_PLAY_CTL, !0x0004u16);
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let v = dev.phy.ac.bbmult_meas;
        b43_phy_ac_bbmult_write(dev, c, &[v]);
    }

    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:8955
pub fn b43_phy_ac_rxiqcal_solve(acc: &mut PhyAcIqAcc, a_out: &mut i16, b_out: &mut i16) {
    let mut mag_sum: i64 = 0;
    let mut ang_sum: i64 = 0;

    if acc.solved {
        *a_out = acc.a;
        *b_out = acc.b;
        return;
    }
    if acc.rounds < 2 {
        *a_out = 0;
        *b_out = 0;
        return;
    }

    let nr = if acc.rounds < B43_PHY_AC_IQ_ROUNDS as u32 { acc.rounds } else { B43_PHY_AC_IQ_ROUNDS as u32 };
    for r in 0..nr as usize {
        let mut tone_angle: i32 = 0;
        let mut tone_mag: u32 = 0;

        if acc.ii[r] == 0 {
            *a_out = 0;
            *b_out = 0;
            return;
        }
        b43_iq_mismatch(acc.iq[r], acc.ii[r], acc.qq[r], &mut tone_angle, &mut tone_mag);
        ang_sum += tone_angle as i64;
        mag_sum += tone_mag as i64;
    }

    let mag = b43_div_near(mag_sum, nr as i64);
    let angle = b43_div_near(ang_sum, nr as i64);
    b43_rx_iq_comp_mismatch(angle, mag as u32, &mut acc.a, &mut acc.b);
    acc.solved = true;
    *a_out = acc.a;
    *b_out = acc.b;
}

/// C: phy_ac.c:9027 `b43_phy_ac_bw80_fir`
pub static B43_PHY_AC_BW80_FIR: [[i16; 11]; 5] = [
    [0, 0, 0, 0, 0, 0x0400, 0, 0, 0, 0, 0],
    [12, -15, 20, -30, 61, 0x0400, -60, 30, -20, 15, -12],
    [24, -30, 41, -61, 122, 0x0400, -120, 60, -40, 30, -24],
    [37, -46, 61, -92, 184, 0x0400, -180, 91, -60, 45, -36],
    [42, -52, 70, -105, 211, 0x0400, -206, 103, -69, 52, -42],
];

/// C: phy_ac.c:9036 `b43_phy_ac_bw80_fir_edge`
pub static B43_PHY_AC_BW80_FIR_EDGE: [i16; 4] = [15, 40, 61, 87];

/// C: phy_ac.c:9042
pub fn b43_phy_ac_iq_slope10(acc: &PhyAcIqAcc, n: u32) -> i32 {
    let mut num: i64 = 0;
    let mut den: i64 = 0;

    for j in 0..n {
        let k: i32 = B43_PHY_AC_TONE_STEPS[(n - 1 - j) as usize];
        let ii: i64 = acc.ii[j as usize] as i64;

        if ii == 0 {
            return 0;
        }
        let a16: i64 = (-((acc.iq[j as usize] as i64) << 26)).wrapping_div(ii);
        num = num.wrapping_add((k as i64).wrapping_mul(a16));
        den = den.wrapping_add(k.wrapping_mul(k) as i64);
    }
    if den == 0 {
        return 0;
    }
    num.wrapping_mul(10).wrapping_div(den << 16) as i32
}

/// C: phy_ac.c:9065
pub fn b43_phy_ac_rxiqcal_fir_write(dev: &mut Dev) {
    let n = b43_phy_ac_meas_passes(dev);

    if dev.phy.ac.cal_width != NL80211_CHAN_WIDTH_80 {
        return;
    }

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (c * 0x200) as u16;
        let acc = &dev.phy.ac.iq_acc[c as usize];
        let s: i32 = if acc.rounds >= n { b43_phy_ac_iq_slope10(acc, n) } else { 0 };
        let mut row: usize = 0;

        while row < B43_PHY_AC_BW80_FIR_EDGE.len() && s.wrapping_abs() >= B43_PHY_AC_BW80_FIR_EDGE[row] as i32 {
            row += 1;
        }

        b43_phy_maskset(dev, 0x0210, !0x0007u16, 0x0004);
        b43_phy_maskset(dev, 0x0211, !0x0004u16, 0);
        b43_phy_maskset(dev, 0x0211, !0x0002u16, 0);
        b43_phy_maskset(dev, 0x0212, !0x000fu16, 0x000a);
        let tap = &B43_PHY_AC_BW80_FIR[row];
        for i in 0..11u32 {
            let t = tap[(if s < 0 { 10 - i } else { i }) as usize];
            b43_phy_write(dev, (0x06a4 + stride as u32 + i) as u16, t as u16);
        }
    }
    b43_phy_maskset(dev, 0x0211, !0x0001u16, 0x0001);
}

/// C: phy_ac.c:9107
pub fn b43_phy_ac_rxiqcal_coeffs_write(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxiqcal_coeffs_write") {
        return;
    }

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (c * 0x200) as u16;
        let mut a: i16 = 0;
        let mut b: i16 = 0;

        b43_phy_ac_rxiqcal_solve(&mut dev.phy.ac.iq_acc[c as usize], &mut a, &mut b);
        b43_phy_write(dev, 0x06a0 + stride, (a & 0x03ff) as u16);
        b43_phy_write(dev, 0x06a1 + stride, (b & 0x03ff) as u16);
    }

    b43_phy_ac_rxiqcal_fir_write(dev);
}

/// C: phy_ac.c:9135
pub fn b43_phy_ac_loopback_radio_restore(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_loopback_radio_restore") {
        return;
    }

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (c * 0x200) as u16;

        for i in 0..B43_PHY_AC_IQCAL_RADIO_REGS.len() {
            let v = dev.phy.ac.iqcal_radio_saved[c as usize][i];
            b43_radio_write(dev, B43_PHY_AC_IQCAL_RADIO_REGS[i] + stride, v);
        }
    }
}

/// C: phy_ac.c:9161
pub fn b43_phy_ac_rxgain_restore(dev: &mut Dev) {
    if require_held(dev, B43_PHY_AC_STATE_MAC_EN, b"b43_phy_ac_rxgain_restore") {
        return;
    }

    let mut bbmult_val: u16;

    static RESET_REGS: [u16; 27] = [
        0x073e, 0x0678, 0x0720, 0x0721, 0x0722, 0x0723, 0x0724, 0x0725,
        0x0727, 0x0726, 0x0728, 0x0729, 0x0732, 0x0733, 0x0730, 0x0731,
        0x0734, 0x0735, 0x0737, 0x0738, 0x0736, 0x0739, 0x073a, 0x073b,
        0x073c, 0x073d, 0x0747,
    ];

    let mode = dev.phy.ac.rfseq_mode_saved;
    b43_phy_write(dev, B43_PHY_AC_RF_SEQ_MODE, mode);

    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        let stride = (c * 0x200) as u16;
        let ci = c as usize;
        let mut gc = PhyAcGaincurve::default();

        for i in 0..3u32 {
            let v = dev.phy.ac.rfseq_gain_saved[ci][i as usize];
            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0100 + c + i * 3) as u16, 16, 1, &v);
        }

        let outer = b43_phy_ac_tbl_write_lock(dev);

        b43_phy_ac_read_gaincurve(dev, 0x0040, &mut gc);
        bbmult_val = gc.bbmult as u16;

        for i in 0..3u32 {
            let v = dev.phy.ac.rfseq_gain_saved[ci][i as usize];
            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, (0x0100 + c + i * 3) as u16, 16, 1, &v);
        }

        let mut inner = b43_phy_ac_tbl_write_lock(dev);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + c * 4) as u16, 16, 1, &bbmult_val);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0073 + c * 4) as u16, 16, 1, &bbmult_val);
        b43_phy_ac_tbl_write_unlock(dev, inner);
        b43_phy_ac_tbl_write_unlock(dev, outer);

        inner = b43_phy_ac_tbl_write_lock(dev);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0063 + c * 4) as u16, 16, 1, &bbmult_val);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, (0x0073 + c * 4) as u16, 16, 1, &bbmult_val);
        b43_phy_ac_tbl_write_unlock(dev, inner);

        for i in 0..RESET_REGS.len() {
            let v = if RESET_REGS[i] == 0x0678 {
                dev.phy.ac.r0678_rxgain[ci]
            } else {
                b43_phy_ac_rxgain_cfg_saved(&dev.phy.ac, c, RESET_REGS[i])
            };
            b43_phy_write(dev, RESET_REGS[i] + stride, v);
        }
    }
}

/// C: phy_ac.c:9241 `b43_phy_ac_probe_chain_regs`
pub static B43_PHY_AC_PROBE_CHAIN_REGS: [[u16; 4]; B43_PHY_AC_MAX_CORES as usize] = [
    [0x07af, 0x07b3, 0x07ab, 0x07b1],
    [0x09af, 0x09b3, 0x09ab, 0x09b1],
    [0x0baf, 0x0bab, 0x0bb3, 0x0bb1],
];

/// C: phy_ac.c:9247 `b43_phy_ac_probe_tail_regs`
pub static B43_PHY_AC_PROBE_TAIL_REGS: [u16; 4] = [0x0523, 0x0529, 0x0528, 0x0527];

/// C: phy_ac.c:9256
pub fn b43_phy_ac_probe_peek(dev: &mut Dev) {
    for c in set_bits(dev.phy.ac.coremask, dev.phy.ac.num_cores) {
        for k in 0..B43_PHY_AC_PROBE_CHAIN_REGS[0].len() {
            b43_phy_read_log(dev, B43_PHY_AC_PROBE_CHAIN_REGS[c as usize][k]);
        }
    }
    for k in 0..B43_PHY_AC_PROBE_TAIL_REGS.len() {
        b43_phy_read_log(dev, B43_PHY_AC_PROBE_TAIL_REGS[k]);
    }
}

/// C: phy_ac.c:9273
pub fn probe_mode_next(ac: &mut PhyAc) -> u16 {
    let cur = ac.probe_mode;
    let mut c = find_next_bit(ac.coremask, ac.num_cores as u32, (cur >> 2) as u32 + 1);

    if c >= ac.num_cores as u32 {
        c = find_next_bit(ac.coremask, ac.num_cores as u32, 0);
    }
    ac.probe_mode = (c << 2) as u16;
    cur
}

/// C: phy_ac.c:9290
pub fn b43_phy_ac_wd_shm_peek32(dev: &mut Dev, lo_off: u16) {
    b43_shm_read16(dev, B43_SHM_SHARED, lo_off.wrapping_add(2));
    b43_shm_read16(dev, B43_SHM_SHARED, lo_off);
    b43_shm_read16(dev, B43_SHM_SHARED, lo_off.wrapping_add(2));
}

/// C: phy_ac.c:9306
pub fn b43_phy_ac_wd_stats_clear(dev: &mut Dev) {
    let mut off: u16 = 0x0308;

    while off <= 0x0312 {
        b43_shm_write16(dev, B43_SHM_SHARED, off, 0);
        off += 2;
    }
}

/// C: phy_ac.c:9319
pub fn b43_phy_ac_noise_sample_request(dev: &mut Dev) {
    b43_write32(dev, B43_MMIO_MACCMD, B43_MACCMD_BGNOISE);
    dev.phy.ac.noise_pending = true;
}

/// C: phy_ac.c:9333
pub fn b43_phy_ac_wd_peek(dev: &mut Dev, arm_tone: bool) -> bool {
    if !b43_mac_try_suspend(dev) {
        return false;
    }
    b43_phy_ac_probe_peek(dev);
    if arm_tone {
        b43_phy_write(dev, 0x0554, 0x0bb8);
        b43_phy_write(dev, 0x0555, 0x0bb8);
    }
    b43_mac_enable(dev);
    true
}
