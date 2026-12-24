// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `phy_ac.c` (lines 3721-5597).


use super::*;
use core::cmp::min;

// ---------------------------------------------------------------------------
// Tables, types and #defines of phy_ac.c lines 3721-5597.
// ---------------------------------------------------------------------------

/// `b43_phy_ac_rxlpf_lo_cell`: the low word of the RX-LPF cell in table 7,
/// by operating width (20, 40, 80 MHz) and core.
pub static B43_PHY_AC_RXLPF_LO_CELL: [[u16; 3]; 3] = [[0x140, 0x150, 0x160], [0x141, 0x151, 0x161], [0x441, 0x443, 0x445]];

/// `B43_BFL3_AVVIM`
pub const B43_BFL3_AVVIM: u32 = 0x40000000;

/// `b43_phy_ac_avvmid_set`: [pdgain][band][av/vmid][core]
pub static B43_PHY_AC_AVVMID_SET: [[[[u8; 3]; 2]; 5]; 24] = [
    // 0
    [
        [[2, 1, 2], [107, 150, 110]],
        [[2, 2, 1], [157, 153, 160]],
        [[2, 2, 1], [157, 153, 161]],
        [[2, 2, 0], [157, 153, 186]],
        [[2, 2, 0], [157, 153, 187]],
    ],
    // 1
    [
        [[1, 0, 1], [159, 174, 161]],
        [[1, 0, 1], [160, 185, 156]],
        [[1, 0, 1], [163, 185, 162]],
        [[1, 0, 1], [169, 187, 167]],
        [[1, 0, 1], [152, 188, 160]],
    ],
    // 2
    [
        [[1, 1, 1], [159, 166, 166]],
        [[2, 2, 4], [140, 151, 100]],
        [[2, 2, 3], [143, 153, 116]],
        [[2, 2, 2], [143, 153, 140]],
        [[2, 2, 2], [145, 160, 154]],
    ],
    // 3
    [
        [[1, 1, 2], [130, 131, 106]],
        [[1, 1, 2], [130, 131, 106]],
        [[1, 1, 2], [128, 127, 97]],
        [[0, 1, 3], [159, 137, 75]],
        [[0, 0, 3], [164, 162, 76]],
    ],
    // 4
    [
        [[1, 1, 1], [156, 160, 158]],
        [[1, 1, 1], [156, 160, 158]],
        [[1, 1, 1], [156, 160, 158]],
        [[1, 1, 1], [156, 160, 158]],
        [[1, 1, 1], [156, 160, 158]],
    ],
    // 5
    [
        [[2, 2, 2], [104, 108, 106]],
        [[2, 2, 2], [104, 108, 106]],
        [[2, 2, 2], [104, 108, 106]],
        [[2, 2, 2], [104, 108, 106]],
        [[2, 2, 2], [104, 108, 106]],
    ],
    // 6
    [
        [[2, 0, 2], [102, 170, 104]],
        [[3, 4, 3], [82, 102, 82]],
        [[1, 3, 1], [134, 122, 136]],
        [[1, 3, 1], [134, 124, 136]],
        [[2, 3, 2], [104, 122, 108]],
    ],
    // 7
    [
        [[0, 0, 0], [180, 180, 180]],
        [[0, 0, 0], [180, 180, 180]],
        [[0, 0, 0], [180, 180, 180]],
        [[0, 0, 0], [180, 180, 180]],
        [[0, 0, 0], [180, 180, 180]],
    ],
    // 8
    [
        [[2, 1, 2], [102, 138, 104]],
        [[3, 5, 3], [82, 100, 82]],
        [[1, 4, 1], [134, 116, 136]],
        [[1, 3, 1], [134, 136, 136]],
        [[2, 3, 2], [104, 136, 108]],
    ],
    // 9
    [
        [[3, 2, 3], [90, 106, 86]],
        [[3, 1, 3], [90, 158, 90]],
        [[2, 1, 2], [114, 158, 112]],
        [[2, 1, 1], [116, 158, 142]],
        [[2, 1, 1], [116, 158, 142]],
    ],
    // 10
    [
        [[2, 2, 2], [152, 156, 156]],
        [[2, 2, 2], [152, 156, 156]],
        [[2, 2, 2], [152, 156, 156]],
        [[2, 2, 2], [152, 156, 156]],
        [[2, 2, 2], [152, 156, 156]],
    ],
    // 11
    [
        [[1, 1, 1], [134, 134, 134]],
        [[1, 1, 1], [136, 136, 136]],
        [[1, 1, 1], [136, 136, 136]],
        [[1, 1, 1], [136, 136, 136]],
        [[1, 1, 1], [136, 136, 136]],
    ],
    // 12
    [
        [[3, 3, 3], [90, 92, 86]],
        [[3, 3, 3], [90, 86, 90]],
        [[2, 3, 2], [114, 86, 112]],
        [[2, 2, 1], [116, 109, 142]],
        [[2, 2, 1], [116, 110, 142]],
    ],
    // 13
    [
        [[2, 2, 2], [112, 114, 112]],
        [[2, 2, 2], [114, 114, 114]],
        [[2, 2, 2], [114, 114, 114]],
        [[2, 2, 2], [113, 114, 112]],
        [[2, 2, 2], [113, 114, 112]],
    ],
    // 14
    [
        [[1, 1, 1], [134, 134, 134]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
    ],
    // 15
    [
        [[0, 0, 0], [172, 172, 172]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
    ],
    // 16
    [
        [[3, 2, 3], [90, 106, 86]],
        [[3, 0, 3], [90, 186, 90]],
        [[2, 0, 2], [114, 186, 112]],
        [[2, 0, 1], [116, 186, 142]],
        [[2, 0, 1], [116, 186, 142]],
    ],
    // 17
    [
        [[4, 4, 4], [50, 45, 50]],
        [[3, 3, 3], [82, 82, 82]],
        [[3, 3, 3], [82, 82, 82]],
        [[3, 3, 3], [82, 82, 82]],
        [[3, 3, 3], [82, 82, 82]],
    ],
    // 18
    [
        [[5, 5, 5], [61, 61, 61]],
        [[2, 2, 2], [122, 122, 122]],
        [[2, 2, 2], [122, 122, 122]],
        [[2, 2, 2], [122, 122, 122]],
        [[2, 2, 2], [122, 122, 122]],
    ],
    // 19
    [
        [[2, 2, 2], [152, 156, 156]],
        [[1, 1, 1], [165, 165, 165]],
        [[1, 1, 1], [160, 160, 160]],
        [[1, 1, 1], [152, 150, 160]],
        [[1, 1, 1], [152, 150, 160]],
    ],
    // 20
    [
        [[3, 3, 3], [108, 108, 108]],
        [[1, 1, 1], [160, 160, 160]],
        [[1, 1, 1], [160, 160, 160]],
        [[1, 1, 1], [160, 160, 160]],
        [[1, 1, 1], [160, 160, 160]],
    ],
    // 21
    [
        [[2, 2, 2], [110, 110, 110]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
        [[0, 0, 0], [168, 168, 168]],
    ],
    // 22
    [
        [[6, 6, 6], [40, 40, 40]],
        [[2, 2, 1], [115, 115, 142]],
        [[1, 2, 1], [142, 115, 142]],
        [[1, 1, 1], [142, 142, 142]],
        [[1, 1, 1], [142, 142, 142]],
    ],
    // 23
    [
        [[1, 1, 1], [156, 160, 158]],
        [[6, 6, 6], [47, 45, 48]],
        [[1, 1, 1], [147, 146, 148]],
        [[1, 1, 1], [146, 146, 152]],
        [[1, 1, 1], [146, 146, 152]],
    ],
];

/// `B43_PHY_AC_TBL11_*`
pub const B43_PHY_AC_TBL11_FILL_OFF: u32 = 12;
pub const B43_PHY_AC_TBL11_FILL_LEN: u32 = 448;
pub const B43_PHY_AC_TBL11_TAIL_LEN: u32 = 4;

/// `b43_phy_ac_sin512_q`: round(512 * sin(k * 2 pi / 256)) for k = 0..63.
pub static B43_PHY_AC_SIN512_Q: [u16; 64] = [
    0, 13, 25, 38, 50, 63, 75, 88, 100, 112, 124, 137, 149,
    161, 172, 184, 196, 207, 219, 230, 241, 252, 263, 274, 284, 295,
    305, 315, 325, 334, 344, 353, 362, 371, 379, 388, 396, 404, 411,
    419, 426, 433, 439, 445, 452, 457, 463, 468, 473, 478, 482, 486,
    490, 493, 497, 500, 502, 504, 506, 508, 510, 511, 511, 512,
];

/// `ac_lna1_2g`, `ac_lna2_2g_gm2`, `ac_lna1_5g`, `ac_lna2_5g` of wlD6220.o.
pub static B43_PHY_AC_LNA1_2G: [i8; 6] = [-10, -1, 6, 12, 18, 25];
pub static B43_PHY_AC_LNA2_2G: [i8; 7] = [-12, -8, -4, -1, 2, 5, 9];
pub static B43_PHY_AC_LNA1_5G: [i8; 6] = [-7, -2, 4, 10, 16, 23];
pub static B43_PHY_AC_LNA2_5G: [i8; 7] = [-11, -8, -5, -2, 2, 5, 9];

/// `b43_phy_ac_agc_2g`
pub static B43_PHY_AC_AGC_2G: PhyAcAgcBand = PhyAcAgcBand {
    lna1: &B43_PHY_AC_LNA1_2G,
    lna2: &B43_PHY_AC_LNA2_2G,
    lna2_min: 3,
    cap: [42, 42],
    total: [67, 46],
    md: 40,
    lo: 26,
    r#move: false,
};

/// `b43_phy_ac_agc_5g`
pub static B43_PHY_AC_AGC_5G: PhyAcAgcBand = PhyAcAgcBand {
    lna1: &B43_PHY_AC_LNA1_5G,
    lna2: &B43_PHY_AC_LNA2_5G,
    lna2_min: 0,
    cap: [47, 41],
    total: [63, 42],
    md: 37,
    lo: 22,
    r#move: true,
};

/// `struct b43_phy_ac_agc_ee`
#[derive(Clone, Copy, Debug)]
pub struct PhyAcAgcEe {
    pub elnagain: u8,
    pub triso: u8,
    pub trelnabyp: u8,
    pub ee: u8,
}

/// `b43_phy_ac_agc_ee_2g`
pub static B43_PHY_AC_AGC_EE_2G: [PhyAcAgcEe; 9] = [
    PhyAcAgcEe { elnagain: 6, triso: 13, trelnabyp: 1, ee: 0xa },
    PhyAcAgcEe { elnagain: 6, triso: 13, trelnabyp: 0, ee: 0xa },
    PhyAcAgcEe { elnagain: 6, triso: 7, trelnabyp: 1, ee: 0x9 },
    PhyAcAgcEe { elnagain: 6, triso: 3, trelnabyp: 1, ee: 0x9 },
    PhyAcAgcEe { elnagain: 7, triso: 13, trelnabyp: 1, ee: 0x9 },
    PhyAcAgcEe { elnagain: 3, triso: 13, trelnabyp: 1, ee: 0xa },
    PhyAcAgcEe { elnagain: 3, triso: 7, trelnabyp: 1, ee: 0x6 },
    PhyAcAgcEe { elnagain: 0, triso: 15, trelnabyp: 1, ee: 0x6 },
    PhyAcAgcEe { elnagain: 4, triso: 7, trelnabyp: 1, ee: 0x9 },
];

/// `b43_phy_ac_rxgain_regs`: the RX gain-control registers a core saves and
/// restores around a measurement.
pub static B43_PHY_AC_RXGAIN_REGS: [u16; 14] = [0x073e, 0x0727, 0x073c, 0x0721, 0x0729, 0x0720, 0x0728, 0x0724, 0x0736, 0x0725, 0x0739, 0x073a, 0x0722, 0x0734];

/// `b43_phy_ac_rxgain_bw_tab`: 20, 40, 80 MHz.
pub static B43_PHY_AC_RXGAIN_BW_TAB: [PhyAcRxgainBw; 3] = [
    PhyAcRxgainBw { f73a_07: 0x0003, f739_7e: 0x007a, f73a_08: 0x0000, f73a_60: 0x0040 },
    PhyAcRxgainBw { f73a_07: 0x0002, f739_7e: 0x007a, f73a_08: 0x0000, f73a_60: 0x0000 },
    PhyAcRxgainBw { f73a_07: 0x0000, f739_7e: 0x007e, f73a_08: 0x0008, f73a_60: 0x0000 },
];

/// `b43_phy_ac_adc_hi` / `b43_phy_ac_adc_lo`: per-core ADC registers.
pub static B43_PHY_AC_ADC_HI: [u16; 8] = [0x33a, 0x33b, 0x33e, 0x33f, 0x342, 0x343, 0x346, 0x347];
pub static B43_PHY_AC_ADC_LO: [u16; 8] = [0x33c, 0x33d, 0x340, 0x341, 0x344, 0x345, 0x348, 0x349];

/// `b43_phy_ac_crs_regs`: CRS clip-detector thresholds.
pub static B43_PHY_AC_CRS_REGS: [u16; 8] = [0x0324, 0x0330, 0x0321, 0x032d, 0x032a, 0x0336, 0x0327, 0x0333];

/// `b43_phy_ac_crs_ladder`: CRS min-power ladder, BW20/BW40/BW80.
pub static B43_PHY_AC_CRS_LADDER: [[u8; 15]; 3] = [
    [45, 48, 51, 53, 54, 57, 60, 63, 66, 68, 70, 72, 75, 78, 80],
    [44, 46, 48, 50, 52, 54, 56, 58, 60, 63, 66, 69, 71, 74, 76],
    [41, 44, 46, 48, 50, 52, 55, 57, 60, 63, 65, 68, 70, 72, 74],
];

/// `b43_phy_ac_crs_noise_th`, `_idx`, `_anchor`
pub static B43_PHY_AC_CRS_NOISE_TH: [u16; 5] = [1024, 1536, 2048, 3072, 4096];
pub static B43_PHY_AC_CRS_NOISE_IDX: [u8; 6] = [0, 1, 3, 4, 6, 7];
pub static B43_PHY_AC_CRS_NOISE_ANCHOR: [u8; 3] = [0, 2, 2];

/// `B43_PHY_AC_CRS_HYST`
pub const B43_PHY_AC_CRS_HYST: i32 = 3;

/// `for_each_set_bit(core, &dev->phy.ac->coremask, ...)`: whether `core`'s
/// bit of the coremask is set.
fn coremask_has(dev: &Dev, core: u32) -> bool {
    core < u64::BITS && (dev.phy.ac.coremask >> core) & 1 != 0
}

/// C: phy_ac.c:3721
/// Power-detector setup; `full` adds 0x0358-0x035a.
pub fn b43_phy_ac_set_pdet_on_reset(dev: &mut Dev, full: bool) {
    b43_phy_set(dev, 0x0550, 0x0ffd);
    b43_phy_maskset(dev, 0x0551, !0x000f, 0x000f);
    b43_phy_maskset(dev, 0x0551, !0x00f0, 0x00f0);
    b43_phy_write(dev, 0x0552, 0x0001);
    b43_phy_write(dev, 0x0553, 0x0001);
    b43_phy_write(dev, 0x0554, 0x03e8);
    b43_phy_write(dev, 0x0555, 0x03e8);
    b43_phy_write(dev, 0x0556, 0x01f4);
    b43_phy_write(dev, 0x0557, 0x01f4);
    b43_phy_write(dev, 0x0558, 0xb8d8);
    b43_phy_write(dev, 0x0559, 0x0005);
    if !full {
        return;
    }
    b43_phy_write(dev, 0x0358, 0xc07f);
    b43_phy_write(dev, 0x0359, 0x0064);
    b43_phy_write(dev, 0x035a, 0x0064);
}

/// C: phy_ac.c:3773
/// Analog reset-time sub-setups; takes the outer gate the caller releases.
pub fn b43_phy_ac_analog_on_reset(dev: &mut Dev, saved_outer_out: &mut u16) {
    let num_cores = dev.phy.ac.num_cores as u32;
    let mut saved: u16;

    b43_phy_ac_set_pdet_on_reset(dev, true);

    *saved_outer_out = b43_phy_ac_tbl_write_lock(dev);

    b43_phy_ac_set_regtbl_on_femctrl(dev);

    let lpf_cap0 = dev.phy.ac.lpf_cap0 as i32;
    let lpf_cap1 = dev.phy.ac.lpf_cap1 as i32;
    b43_phy_ac_set_analog_tx_lpf(dev, 0x1ff, -1, -1, -1, lpf_cap0, lpf_cap1, 0xffffffff);

    // TX AFE dacbuf cap
    {
        static BASE: [u16; 3] = [0x3f0, 0x60, 0xd0];
        static ADD: [u8; 9] = [0xb, 0xb, 0xc, 0xc, 0xe, 0xe, 0xf, 0xf, 0xa];
        static SHIFT: [u8; 9] = [0, 6, 0, 6, 0, 6, 0, 6, 0];

        saved = b43_phy_ac_tbl_write_lock(dev);
        for core in 0..num_cores {
            if !coremask_has(dev, core) {
                continue;
            }
            for stage in 0..9usize {
                let off: u16 = BASE[core as usize] + ADD[stage] as u16;
                let mut cur: u16 = 0;

                b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off, 16, 1, &mut cur);
                let field: u16 = ((cur >> SHIFT[stage]) & 0x20) | dev.phy.ac.dacbuf_cap as u16;
                let out: u16 = if SHIFT[stage] == 0 {
                    field | (cur & 0xfc0)
                } else {
                    (field << 6) | (cur & 0x3f)
                };

                b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off, 16, 1, &out);
            }
        }
        b43_phy_ac_tbl_write_unlock(dev, saved);
    }

    // RX-LPF
    {
        static HI_OFF: [[u16; 3]; 3] = [
            [0x360, 0x370, 0x380],
            [0x361, 0x371, 0x381],
            [0x440, 0x442, 0x444],
        ];
        static RX_K: [u16; 3] = [221, 215, 215];

        for stage in 0..3usize {
            saved = b43_phy_ac_tbl_write_lock(dev);
            for core in 0..num_cores {
                if !coremask_has(dev, core) {
                    continue;
                }
                let off_lo: u16 = B43_PHY_AC_RXLPF_LO_CELL[stage][core as usize];
                let off_hi: u16 = HI_OFF[stage][core as usize];
                let mut lo: u16 = 0;
                let mut hi: u16 = 0;
                let mut v: u32;

                b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off_lo, 16, 1, &mut lo);
                b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off_hi, 16, 1, &mut hi);
                v = ((hi as u32) << 16) | lo as u32;
                v = (v & 0x1ffc03f)
                    | ((((dev.phy.ac.lpf_cap0 as u32) * RX_K[stage] as u32) >> 8) << 6);
                v = (v & 0x1ffff) | ((dev.phy.ac.lpf_cap1 as u32) << 17);
                lo = v as u16;
                hi = ((v >> 16) as u16) & 0x1ff;

                b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off_lo, 16, 1, &lo);
                b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off_hi, 16, 1, &hi);
            }
            b43_phy_ac_tbl_write_unlock(dev, saved);
        }
    }
}

/// C: phy_ac.c:3893
/// RF sequencer command tables (table 7) and the spexp TXV (table 0x10).
pub fn b43_phy_ac_rfseq_tbl_init(dev: &mut Dev) {
    static SPEXP_PAD: u16 = 0x0020;
    static SPEXP_OFF: [u16; 6] = [0x3c6, 0x3c7, 0x3d6, 0x3d7, 0x3e6, 0x3e7];
    let rfseq = B43_ACTAB_RFSEQ as u16;

    b43_actab_write_bulk(dev, rfseq, 0x020, 16, 16, &B43_ACTAB_RFSEQ_RESET2RX_CMD);
    b43_actab_write_bulk(dev, rfseq, 0x090, 16, 16, &B43_ACTAB_RFSEQ_RESET2RX_DLY);
    b43_actab_write_bulk(dev, rfseq, 0x121, 16, 2, &B43_ACTAB_RFSEQ_UPDL_LPF_HPC);
    b43_actab_write_bulk(dev, rfseq, 0x131, 16, 2, &B43_ACTAB_RFSEQ_UPDL_LPF_HPC);
    b43_actab_write_bulk(dev, rfseq, 0x124, 16, 2, &B43_ACTAB_RFSEQ_UPDL_TIA_HPC);
    b43_actab_write_bulk(dev, rfseq, 0x137, 16, 2, &B43_ACTAB_RFSEQ_UPDL_TIA_HPC);
    b43_actab_write_bulk(dev, rfseq, 0x000, 16, 16, &B43_ACTAB_RFSEQ_RX2TX_CMD);
    b43_actab_write_bulk(dev, rfseq, 0x010, 16, 16, &B43_ACTAB_RFSEQ_TX2RX_CMD);

    for i in 0..SPEXP_OFF.len() {
        b43_actab_write_bulk(dev, rfseq, SPEXP_OFF[i], 16, 1, &SPEXP_PAD);
    }

    b43_actab_write_bulk(dev, 0x10, 0x4c4, 32, 243, &B43_ACTAB_TXV_FOR_SPEXP);
}

/// C: phy_ac.c:3924
/// Reset-time PHY register block (includes the CCA reset).
pub fn b43_phy_ac_set_reg_on_reset(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u16;

    let gate_prep = dev.phy.ac.gate_prep_saved & B43_PHY_AC_RF_SEQ_OVERRIDE_GATE;
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !B43_PHY_AC_RF_SEQ_OVERRIDE_GATE, gate_prep);
    b43_phy_set(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, 0x01c0);
    b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x0200, 0x0200);
    if dev.phy.rev == 1 {
        b43_phy_maskset(dev, B43_PHY_AC_REG_TBL_WRITE_GATE, !0x003c, 0x0010);
    }
    b43_phy_write(dev, 0x01f2, 0x00c8);
    if dev.phy.rev == 1 {
        b43_phy_write(dev, 0x0026, 0x0092);
    }
    b43_phy_write(dev, 0x0025, 0x0030);

    b43_phy_maskset(dev, 0x040f, !0x0200, 0);

    b43_phy_maskset(dev, 0x02f1, !0x0020, 0);
    b43_phy_maskset(dev, 0x02ed, !0x0020, 0);
    b43_phy_maskset(dev, 0x02f9, !0x0020, 0);
    b43_phy_maskset(dev, 0x02f5, !0x0020, 0);
    b43_phy_maskset(dev, 0x02ef, !0x00ff, 0x0055);
    b43_phy_maskset(dev, 0x02eb, !0x00ff, 0x0055);
    b43_phy_maskset(dev, 0x02f7, !0x00ff, 0x0055);
    b43_phy_maskset(dev, 0x02f3, !0x00ff, 0x0055);

    b43_phy_write(dev, B43_PHY_AC_RFCTL1, 0x0000);
    if dev.phy.rev == 1 {
        b43_phy_maskset(dev, 0x01ca, !0x1000, 0);
    }

    b43_phy_ac_reset_cca(dev);

    b43_phy_maskset(dev, 0x0072, !0x0004, 0x0004);
    b43_phy_maskset(dev, 0x01b0, !0x0020, 0);
    b43_phy_maskset(dev, 0x01b1, !0x1000, 0x1000);
    b43_phy_maskset(dev, 0x01b6, !0x8000, 0);

    for c in 0..num_cores {
        b43_phy_maskset(dev, 0x0690 + c * 0x0200, !0x0200, 0x0200);
        b43_phy_maskset(dev, 0x0690 + c * 0x0200, !0x0400, 0x0400);
    }

    b43_phy_write(dev, 0x01e6, 0x0030);
}

/// C: phy_ac.c:4179
/// The AvVmid cell `(Vmid << 3) | Av` of chain `core` for RFSEQ 0x03cd.
pub fn b43_phy_ac_avvmid_cell(dev: &mut Dev, core: u32, band2g: bool, grp: u32) -> u16 {
    let sprom = &dev.bus.sprom;
    let band = (if band2g { 0 } else { 1 + grp }) as usize;
    let pdgain: u8 = if band2g { sprom.pdgain2g } else { sprom.pdgain5g };
    let av: u8;
    let vmid: u8;

    if (sprom.boardflags3 & B43_BFL3_AVVIM) != 0 && (sprom.avvmid_valid as u32 & (1u32 << core)) != 0 {
        av = sprom.avvmid[core as usize][band][0];
        vmid = sprom.avvmid[core as usize][band][1];
    } else if (pdgain as usize) < B43_PHY_AC_AVVMID_SET.len() {
        av = B43_PHY_AC_AVVMID_SET[pdgain as usize][band][0][core as usize];
        vmid = B43_PHY_AC_AVVMID_SET[pdgain as usize][band][1][core as usize];
    } else {
        hw_warn!(
            "AC-PHY: pdgain{}={} has no AvVmid default set and the board gives none; chain {} left at reset\n",
            if band2g { "2g" } else { "5g" },
            pdgain,
            core
        );
        return 0x0c02;
    }
    (((vmid as u32) << 3) | (av as u32 & 0x7)) as u16
}

/// C: phy_ac.c:4208
/// PHY side of the channel setup.
pub fn b43_phy_ac_channel_setup(dev: &mut Dev, e: &PhyAcChanneltabERadio2069, new_channel: &mut Channel) {
    let mut gate: u16;
    let inner: u16;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_AFE_OFF,
        b"b43_phy_ac_channel_setup",
    ) {
        return;
    }

    // `e` is a reference: the C `!e` early return cannot be taken.

    b43_phy_ac_set_reg_on_reset(dev);

    b43_phy_maskset(dev, 0x02d1, !0x00f0, 0x0040);
    b43_phy_maskset(dev, 0x02d1, !0x0f00, 0x0400);
    b43_phy_maskset(dev, 0x02d2, !0x00f0, 0x0040);
    b43_phy_maskset(dev, 0x02d2, !0x0f00, 0x0400);

    b43_radio_2069_afe_lpf_stage(dev, 0x0000);

    {
        let mut saved_outer: u16 = 0;

        b43_phy_ac_analog_on_reset(dev, &mut saved_outer);
        b43_phy_ac_rfseq_tbl_init(dev);

        b43_phy_ac_tbl_write_unlock(dev, saved_outer);
    }

    gate = b43_phy_ac_post_rfseq_misc_setup(dev);

    let txgain = b43_actab_get_tx_gain_table(dev);
    b43_actab_write_bulk(dev, B43_ACTAB_TXGAIN as u16, 0x0000, 48, 128, txgain);

    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            if !coremask_has(dev, core) {
                continue;
            }
            let stride = (core * 0x200) as u16;

            b43_phy_maskset(dev, 0x0072, !0x0004, 0x0004);
            b43_phy_maskset(dev, 0x0727 + stride, !0x0004, 0x0004);
            b43_phy_maskset(dev, 0x073c + stride, !0x0010, 0x0000);
        }
    }

    b43_phy_ac_radio_percore_setup_1(dev);

    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            let stride = (core * 0x200) as u16;

            b43_phy_maskset(dev, 0x0728 + stride, !0x3800, 0x0800);
            b43_phy_maskset(dev, 0x0721 + stride, !0x4000, 0x4000);
        }
    }

    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            let phy_stride = (core * 0x200) as u16;
            let rad_stride = (core * 0x200) as u16;

            b43_phy_maskset(dev, 0x0729 + phy_stride, !0x1000, 0x1000);
            b43_phy_maskset(dev, 0x0721 + phy_stride, !0x1000, 0x1000);
            b43_radio_maskset(dev, 0x0033 + rad_stride, !0xf000, 0x4000);
        }
    }

    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            if !coremask_has(dev, core) {
                continue;
            }
            let tbl_off = (0x0060 + core * 4) as u16;
            let rad_stride = (core * 0x200) as u16;
            let phy_stride = (core * 0x200) as u16;

            b43_actab_zerofill(dev, B43_ACTAB_IQLOCAL as u16, tbl_off, 16, 2);
            b43_actab_zerofill(dev, B43_ACTAB_IQLOCAL as u16, tbl_off.wrapping_add(2), 16, 1);
            b43_radio_write(dev, 0x0002 + rad_stride, 0);
            b43_radio_write(dev, 0x0003 + rad_stride, 0);
            b43_radio_write(dev, 0x0004 + rad_stride, 0);
            b43_radio_write(dev, 0x0005 + rad_stride, 0);
            b43_phy_write(dev, 0x06a0 + phy_stride, 0);
            b43_phy_write(dev, 0x06a1 + phy_stride, 0);
        }
    }

    b43_phy_ac_tbl_write_unlock(dev, gate);
    gate = b43_phy_ac_tbl_write_lock(dev);
    b43_phy_ac_coeff_bank_init(dev);

    // Second pass of set_analog_tx_lpf, stage 8 only, nested lock.
    inner = b43_phy_ac_tbl_write_lock(dev);
    {
        static STAGE8_BASE: [u16; 3] = [0x00db, 0x0123, 0x016b];
        let base: u16 = STAGE8_BASE[b43_ppr_bw(dev.phy.ac.cal_width) as usize];
        let lpf_cap0 = dev.phy.ac.lpf_cap0 as i32;

        b43_phy_ac_set_analog_tx_lpf_locked(
            dev,
            0x100,
            (base & 7) as i32,
            ((base >> 6) & 7) as i32,
            ((base >> 3) & 7) as i32,
            lpf_cap0,
            lpf_cap0,
            0xffffffff,
        );
    }
    b43_phy_ac_tbl_write_unlock(dev, inner);

    b43_phy_ac_rx_evm_shaping_override(dev);

    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            if !coremask_has(dev, core) {
                continue;
            }
            let stride = (core * 0x200) as u16;

            b43_phy_maskset(dev, 0x073a + stride, !0x0080, 0x0080);
            b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + stride, !0x0200, 0x0200);
        }
    }

    {
        let num_cores = dev.phy.ac.num_cores as u32;
        let wide = dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_80;
        let cmd_tbl: &[[u16; 8]; 3] = &B43_ACTAB_RFSEQ_2_CMD[wide as usize];
        let dly_tbl: &[[u16; 8]; 3] = &B43_ACTAB_RFSEQ_2_DLY[wide as usize];

        // At 80 MHz: three 48-bit cells of table 0x14 first.
        if wide {
            static T14_BW80: [[u16; 3]; 3] = [
                [0x0fd2, 0x0096, 0x0000],
                [0x0fc2, 0x0086, 0x0000],
                [0x0fd2, 0x0086, 0x0000],
            ];

            for k in 0..T14_BW80.len() {
                b43_actab_write_bulk(dev, 0x0014, 0x0030 + k as u16, 48, 1, &T14_BW80[k]);
            }
        }

        let mut core: u32 = 0;
        while core < num_cores && core < 3 {
            let cmd_off = (0x0030 + core * 0x10) as u16;
            let dly_off = (0x00a0 + core * 0x10) as u16;

            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, cmd_off, 16, 8, &cmd_tbl[core as usize]);
            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, dly_off, 16, 8, &dly_tbl[core as usize]);
            core += 1;
        }
    }

    if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 {
        b43_phy_write(dev, 0x0197, 0x0014);
        b43_phy_write(dev, 0x0198, 0x0010);
    } else {
        b43_phy_write(dev, 0x0197, 0x001e);
        b43_phy_write(dev, 0x0198, 0x0014);
    }
    b43_phy_ac_tbl_write_unlock(dev, gate);

    b43_phy_maskset(dev, 0x0410, !0x0008, 0x0000);
    b43_phy_maskset(dev, 0x0410, !0x0380, 0x0000);
    {
        let num_cores = dev.phy.ac.num_cores as u32;

        for core in 0..num_cores {
            let stride = (core * 0x200) as u16;

            b43_phy_maskset(dev, 0x073a + stride, !0x0008, 0x0000);
            b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + stride, !0x0040, 0x0000);
            b43_phy_maskset(dev, 0x073a + stride, !0x0010, 0x0000);
            b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + stride, !0x0080, 0x0000);
            b43_phy_maskset(dev, 0x073a + stride, !0x0007, 0x0000);
            b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + stride, !0x0020, 0x0000);
        }
    }

    b43_phy_ac_farrow_setup(dev, new_channel);

    gate = b43_phy_ac_tbl_write_lock(dev);

    // AvVmid of each wired chain into RFSEQ 0x03cd + 0x10 * core.
    {
        let grp = b43_phy_ac_pa5g_group(dev, new_channel.center_freq);
        let num_cores = dev.phy.ac.num_cores as u32;

        for c in 0..num_cores {
            if !coremask_has(dev, c) {
                continue;
            }
            let off = (0x03cd + 0x10 * c) as u16;
            let val = b43_phy_ac_avvmid_cell(dev, c, new_channel.band == NL80211_BAND_2GHZ, grp);

            // b43_actab_read_log(dev, B43_ACTAB_RFSEQ, off, 1)
            {
                let mut buf = [0u16; B43_ACTAB_READ_LOG_MAX as usize];
                let n: usize = 1;

                if !warn_on(n > buf.len()) {
                    b43_actab_read_bulk(dev, B43_ACTAB_RFSEQ as u16, off, 16, n, &mut buf);
                }
            }
            b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, off, 16, 1, &val);
        }
    }

    b43_phy_ac_tbl_write_unlock(dev, gate);

    for i in 0..6usize {
        b43_phy_write(dev, B43_PHY_AC_BW1A + i as u16, e.phy_bw[i]);
    }

    b43_phy_ac_chanspec_tail(dev);
}

/// C: phy_ac.c:4536
/// The SROM rpcal word of the current sub-band.
pub fn b43_phy_ac_rpcal(dev: &mut Dev) -> u16 {
    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        return dev.bus.sprom.rpcal2g;
    }
    let cal_freq = dev.phy.ac.cal_freq;
    let grp = b43_phy_ac_pa5g_group(dev, cal_freq);
    dev.bus.sprom.rpcal5gb[grp as usize]
}

/// C: phy_ac.c:4550
/// One rpcal byte as a 24-bit coefficient.
pub fn b43_phy_ac_rpcal_coeff(v: u8) -> u32 {
    let k = (v & 0x3f) as usize;
    let a = B43_PHY_AC_SIN512_Q[63 - k] as i16;
    let b = B43_PHY_AC_SIN512_Q[k] as i16;
    let i: i16;
    let q: i16;

    match v >> 6 {
        0 => {
            i = a;
            q = -b;
        }
        1 => {
            i = -b;
            q = -a;
        }
        2 => {
            i = -a;
            q = b;
        }
        _ => {
            i = b;
            q = a;
        }
    }
    (1u32 << 22) | (((q as i32 & 0x7ff) as u32) << 11) | ((i as i32 & 0x7ff) as u32)
}

/// C: phy_ac.c:4578
/// The 48-bit fill cell of table 0x11 from the sub-band's rpcal word.
pub fn b43_phy_ac_tbl11_fill(dev: &mut Dev, cell: &mut [u16]) {
    let rpcal = b43_phy_ac_rpcal(dev);
    let v: u64 = b43_phy_ac_rpcal_coeff((rpcal & 0xff) as u8) as u64
        | ((b43_phy_ac_rpcal_coeff((rpcal >> 8) as u8) as u64) << 24);

    cell[0] = v as u16;
    cell[1] = (v >> 16) as u16;
    cell[2] = (v >> 32) as u16;
}

/// C: phy_ac.c:4602
/// Per-channel load of table 0x11 (only where the SROM carries rpcal).
pub fn b43_phy_ac_chan_tables(dev: &mut Dev) {
    let saved: u16;
    let mut fill = [0u16; 3];

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_chan_tables",
    ) {
        return;
    }

    {
        let sp = &dev.bus.sprom;

        if sp.rpcal2g == 0
            && sp.rpcal5gb[0] == 0
            && sp.rpcal5gb[1] == 0
            && sp.rpcal5gb[2] == 0
            && sp.rpcal5gb[3] == 0
        {
            return;
        }
    }

    b43_phy_ac_tbl11_fill(dev, &mut fill);

    saved = b43_phy_ac_tbl_write_lock(dev);
    for k in 0..B43_ACTAB_TBL11_HEAD.len() {
        b43_actab_write_bulk(dev, 0x11, k as u16, 48, 1, &B43_ACTAB_TBL11_HEAD[k]);
    }
    for k in 0..B43_PHY_AC_TBL11_FILL_LEN {
        b43_actab_write_bulk(dev, 0x11, (B43_PHY_AC_TBL11_FILL_OFF + k) as u16, 48, 1, &fill);
    }
    for k in 0..B43_PHY_AC_TBL11_TAIL_LEN {
        b43_actab_zerofill(
            dev,
            0x11,
            (B43_PHY_AC_TBL11_FILL_OFF + B43_PHY_AC_TBL11_FILL_LEN + k) as u16,
            48,
            1,
        );
    }
    b43_phy_ac_tbl_write_unlock(dev, saved);
}

/// C: phy_ac.c:4654
/// rx_evm_shaping override in table 0x04.
pub fn b43_phy_ac_rx_evm_shaping_override(dev: &mut Dev) {
    static NARROW_LO: [u16; 3] = [0x0008, 0x0006, 0x0004];
    static NARROW_HI: [u16; 3] = [0x0004, 0x0006, 0x0008];
    static WIDE: [u16; 3] = [0x0000, 0x0000, 0x0000];
    let narrow = dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20;
    let blk_lo: &[u16; 3] = if narrow { &NARROW_LO } else { &WIDE };
    let blk_hi: &[u16; 3] = if narrow { &NARROW_HI } else { &WIDE };

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | 0,
        b"b43_phy_ac_rx_evm_shaping_override",
    ) {
        return;
    }

    b43_actab_write_bulk(dev, 0x04, 0x0001, 16, 3, blk_lo);
    b43_actab_write_bulk(dev, 0x04, 0x003d, 16, 3, blk_hi);
}

/// C: phy_ac.c:4684
/// The rx gain fields a core takes on the current channel (by value).
pub fn b43_phy_ac_rxgains(dev: &mut Dev, core: u32) -> SpromRxgains {
    let sprom = &dev.bus.sprom;
    let gh = &sprom.rxgains_5gh;
    let c = core as usize;

    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        return sprom.rxgains_2g;
    }
    if dev.conf.chandef.chan.hw_value < 100
        || (gh.elnagain[c] == 7 && gh.triso[c] == 15 && gh.trelnabyp[c] == 1)
    {
        return sprom.rxgains_5gl;
    }
    *gh
}

/// C: phy_ac.c:4786
/// The highest front end (eLNA + LNA1 + LNA2) not above `cap`.
pub fn b43_phy_ac_agc_front(b: &PhyAcAgcBand, elna: i32, cap: i32, lna2_max: i32, g: &mut PhyAcGain) {
    let mut l1: i32 = 5;

    while l1 >= 0 {
        let mut l2: i32 = lna2_max;

        while l2 >= b.lna2_min as i32 {
            if (elna + b.lna1[l1 as usize] as i32 + b.lna2[l2 as usize] as i32) <= cap {
                g.lna1 = l1 as u8;
                g.lna2 = l2 as u8;
                return;
            }
            l2 -= 1;
        }
        l1 -= 1;
    }
    g.lna1 = 0;
    g.lna2 = b.lna2_min;
}

/// C: phy_ac.c:4806
/// Whole biquad steps from the front end of `g` up to `total`.
pub fn b43_phy_ac_agc_steps(b: &PhyAcAgcBand, elna: i32, total: i32, g: &PhyAcGain) -> u32 {
    let rest: i32 = total - elna - b.lna1[g.lna1 as usize] as i32 - b.lna2[g.lna2 as usize] as i32;

    if rest > 0 {
        (rest / 3) as u32
    } else {
        0
    }
}

/// C: phy_ac.c:4815
/// LNA1 at the top, LNA2 lowered below `total`, then biq0 and biq1.
pub fn b43_phy_ac_agc_clip(b: &PhyAcAgcBand, elna: i32, total: i32, lna2_max: i32, g: &mut PhyAcGain) {
    let n: u32;
    let mut l2: i32;

    g.lna1 = 5;
    g.lna2 = 0;
    l2 = lna2_max;
    while l2 >= 0 {
        if (elna + b.lna1[5] as i32 + b.lna2[l2 as usize] as i32) < total {
            g.lna2 = l2 as u8;
            break;
        }
        l2 -= 1;
    }
    n = b43_phy_ac_agc_steps(b, elna, total, g);
    g.biq0 = min(n, 7) as u8;
    g.biq1 = min(n - g.biq0 as u32, 7) as u8;
}

/// C: phy_ac.c:4840
/// The core's five RX gain settings, in register order.
pub fn b43_phy_ac_agc_settings(dev: &mut Dev, core: u32, g: &mut [PhyAcGain]) -> &'static PhyAcAgcBand {
    let band_2g = b43_current_band(dev) == NL80211_BAND_2GHZ;
    let b: &'static PhyAcAgcBand = if band_2g { &B43_PHY_AC_AGC_2G } else { &B43_PHY_AC_AGC_5G };
    let rx = b43_phy_ac_rxgains(dev, core);
    let c = core as usize;
    let elna: i32 = 2 * (rx.elnagain[c] as i32 + 3);
    let md: i32 = 2 * rx.triso[c] as i32 + b.md as i32;
    let lo: i32 = 2 * rx.triso[c] as i32 + b.lo as i32;
    let lna2_max: i32 = if band_2g && rx.elnagain[c] != 0 { 4 } else { 6 };
    let mut n: u32;

    for i in 0..2usize {
        b43_phy_ac_agc_front(b, elna, b.cap[i] as i32, lna2_max, &mut g[i]);
        n = b43_phy_ac_agc_steps(b, elna, b.total[i] as i32, &g[i]);
        if i == 0 {
            g[i].biq1 = min(n, 6) as u8;
            g[i].biq0 = min(n - g[i].biq1 as u32, 7) as u8;
        } else {
            g[i].biq0 = min(n, 7) as u8;
            g[i].biq1 = min(n - g[i].biq0 as u32, 7) as u8;
        }
    }
    b43_phy_ac_agc_clip(b, elna, md, lna2_max, &mut g[2]);
    b43_phy_ac_agc_clip(b, elna, lo, lna2_max, &mut g[3]);
    g[4] = g[3];
    b
}

/// C: phy_ac.c:4891
/// The 0x06ee field of a core.
pub fn b43_phy_ac_agc_ee(dev: &mut Dev, core: u32) -> u16 {
    let rx = &dev.bus.sprom.rxgains_2g;
    let c = core as usize;

    if b43_current_band(dev) == NL80211_BAND_2GHZ {
        for i in 0..B43_PHY_AC_AGC_EE_2G.len() {
            let e = &B43_PHY_AC_AGC_EE_2G[i];

            if e.elnagain == rx.elnagain[c] && e.triso == rx.triso[c] && e.trelnabyp == rx.trelnabyp[c] {
                return e.ee as u16;
            }
        }
    }
    (if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 { 0x1 } else { 0x2 }) | 0x8
}

/// C: phy_ac.c:4921
/// Per-core body of the post-noise-shaping block.
pub fn b43_phy_ac_post_noise_shaping_rx_regprog_core(dev: &mut Dev, core: u32) {
    let mut g = [PhyAcGain::default(); 5];
    let b = b43_phy_ac_agc_settings(dev, core, &mut g);
    let stride = (core * 0x200) as u16;
    let tbl_off = (0x00f9 + core) as u16;
    let tbl_val: u16 = ((g[0].biq1 as u32) << 13
        | (g[0].biq0 as u32) << 10
        | 2 << 6
        | (g[0].lna2 as u32) << 3
        | g[0].lna1 as u32) as u16;
    let mut w = [0u16; 10];

    for i in 0..5usize {
        w[2 * i] = (0x0100 | (g[i].lna2 as u32) << 4 | (g[i].lna1 as u32) << 1) as u16;
        w[2 * i + 1] = ((g[i].biq1 as u32) << 8 | (g[i].biq0 as u32) << 4 | (if i < 2 { 0x4 } else { 0x8 })) as u16;
    }

    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_write(dev, 0x06dc + stride, w[0]);
    b43_phy_write(dev, 0x06dd + stride, w[1]);

    b43_actab_write_bulk_scoped(dev, B43_ACTAB_RFSEQ as u16, tbl_off, 16, 1, &tbl_val);

    // Five groups: clear bit 1 of 0x06e3, then two writes.
    b43_phy_maskset(dev, 0x06e3 + stride, !0x0002, 0x0000);
    b43_phy_write(dev, 0x06de + stride, w[2]);
    b43_phy_write(dev, 0x06df + stride, w[3]);
    b43_phy_maskset(dev, 0x06e3 + stride, !0x0002, 0x0000);
    b43_phy_write(dev, 0x06e0 + stride, w[4]);
    b43_phy_write(dev, 0x06e1 + stride, w[5]);
    b43_phy_maskset(dev, 0x06e3 + stride, !0x0002, 0x0000);
    b43_phy_write(dev, 0x06e4 + stride, w[8]);
    b43_phy_write(dev, 0x06e5 + stride, w[9]);
    b43_phy_maskset(dev, 0x06e3 + stride, !0x0002, 0x0000);
    b43_phy_write(dev, 0x06e2 + stride, w[6]);
    b43_phy_write(dev, 0x06e3 + stride, w[7]);
    b43_phy_maskset(dev, 0x06e3 + stride, !0x0002, 0x0000);

    // Five peeks of 0x06dc, three of 0x06dd.
    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_read_log(dev, 0x06dc + stride);
    b43_phy_read_log(dev, 0x06dd + stride);
    b43_phy_read_log(dev, 0x06dd + stride);
    b43_phy_read_log(dev, 0x06dd + stride);

    if b.r#move && g[0].biq0 != 0 {
        b43_phy_maskset(dev, 0x06dd + stride, !0x00f0, ((g[0].biq0 as u32 - 1) << 4) as u16);
        b43_phy_maskset(dev, 0x06dd + stride, !0x0f00, ((g[0].biq1 as u32 + 1) << 8) as u16);
    }

    let ee = b43_phy_ac_agc_ee(dev, core);
    b43_phy_maskset(dev, 0x06ee + stride, !0x0003, ee & 0x0003);
}

/// C: phy_ac.c:4993
/// Core transition of the post-noise-shaping block.
pub fn b43_phy_ac_post_noise_shaping_core_transition(dev: &mut Dev, core: u32) {
    let stride = (core * 0x200) as u16;

    if b43_current_band(dev) == NL80211_BAND_2GHZ && dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 {
        b43_radio_maskset(dev, 0x0045 + stride, !0x0340, 0x0040);
    } else if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 {
        b43_radio_maskset(dev, 0x0045 + stride, !0x0300, 0x0300);
    } else {
        b43_radio_maskset(dev, 0x0045 + stride, !0x0040, 0x0000);
    }
    b43_phy_read_log(dev, 0x06dc + stride);
    let ee = b43_phy_ac_agc_ee(dev, core);
    b43_phy_maskset(dev, 0x06ee + stride, !0x000c, ee & 0x000c);
    if b43_current_band(dev) == NL80211_BAND_2GHZ && dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 {
        b43_radio_maskset(dev, 0x0033 + stride, !0x00f0, 0x0060);
    } else {
        let v: u16 = if dev.phy.ac.cal_width == NL80211_CHAN_WIDTH_20 { 0x0080 } else { 0x00c0 };
        b43_radio_maskset(dev, 0x0033 + stride, !0x00f0, v);
    }
}

/// C: phy_ac.c:5039
/// Post-noise-shaping block: body and transition for every silicon core.
pub fn b43_phy_ac_post_noise_shaping_rx_regprog(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | 0,
        b"b43_phy_ac_post_noise_shaping_rx_regprog",
    ) {
        return;
    }

    for core in 0..num_cores {
        b43_phy_ac_post_noise_shaping_rx_regprog_core(dev, core);
        b43_phy_ac_post_noise_shaping_core_transition(dev, core);
    }
}

/// C: phy_ac.c:5081
/// The width-dependent fields of the RX gain block.
pub fn b43_phy_ac_rxgain_bw(dev: &mut Dev) -> &'static PhyAcRxgainBw {
    &B43_PHY_AC_RXGAIN_BW_TAB[b43_ppr_bw(dev.phy.ac.cal_width) as usize]
}

/// C: phy_ac.c:5101
/// Program one chain's RX gain-control block, saving the registers first.
pub fn b43_phy_ac_rx_gain_regs_program(dev: &mut Dev, core: u32) {
    let s = (core * 0x200) as u16;
    let g = b43_phy_ac_rxgain_bw(dev);
    let c = core as usize;
    let mut v: u16;

    v = b43_phy_read_log(dev, B43_PHY_AC_RXGAIN_REGS[0] + s);
    dev.phy.ac.rxgain_saved[c][0] = v;
    b43_phy_write(dev, 0x073e + s, 0x0440);
    for i in 1..B43_PHY_AC_RXGAIN_REGS.len() {
        v = b43_phy_read_log(dev, B43_PHY_AC_RXGAIN_REGS[i] + s);
        dev.phy.ac.rxgain_saved[c][i] = v;
    }

    b43_phy_maskset(dev, 0x0727 + s, !0x0002, 0x0002);
    b43_phy_maskset(dev, 0x073c + s, !0x000e, 0x0002);
    b43_phy_maskset(dev, 0x0727 + s, !0x0001, 0x0001);
    b43_phy_maskset(dev, 0x073c + s, !0x0001, 0x0001);
    b43_phy_maskset(dev, 0x0721 + s, !0x0100, 0x0100);
    b43_phy_maskset(dev, 0x0729 + s, !0x0100, 0x0000);
    b43_phy_maskset(dev, 0x0720 + s, !0x0020, 0x0020);
    b43_phy_maskset(dev, 0x0728 + s, !0x0020, 0x0020);
    b43_phy_maskset(dev, 0x0720 + s, !0x0040, 0x0040);
    b43_phy_maskset(dev, 0x0728 + s, !0x0040, 0x0000);
    b43_phy_maskset(dev, 0x0720 + s, !0x0010, 0x0010);
    b43_phy_maskset(dev, 0x0728 + s, !0x0010, 0x0010);
    b43_phy_write(dev, 0x0736 + s, 0x0154);
    b43_phy_write(dev, 0x0724 + s, 0x03ff);
    b43_phy_maskset(dev, 0x073a + s, !0x0007, g.f73a_07);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + s, !0x0020, 0x0020);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1_OVER + s, !0x007e, g.f739_7e);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + s, !0x0002, 0x0002);
    b43_phy_maskset(dev, 0x073a + s, !0x0008, g.f73a_08);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + s, !0x0040, 0x0040);
    b43_phy_maskset(dev, 0x073a + s, !0x0010, 0x0010);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + s, !0x0080, 0x0080);
    b43_phy_maskset(dev, 0x073a + s, !0x0060, g.f73a_60);
    b43_phy_maskset(dev, B43_PHY_AC_AFE_C1 + s, !0x0100, 0x0100);
    b43_phy_maskset(dev, 0x0734 + s, !0x0007, 0x0000);
    b43_phy_maskset(dev, 0x0722 + s, !0x0004, 0x0004);
}

/// C: phy_ac.c:5181
/// One cell of the gain curve (table 0x0020) and its coefficient cells.
pub fn b43_phy_ac_read_gaincurve(dev: &mut Dev, offset: u16, gc: &mut PhyAcGaincurve) {
    let mut cell = [0u16; 3];
    let packed: u32;

    b43_actab_read_bulk(dev, B43_ACTAB_TXGAIN as u16, offset, 48, 1, &mut cell);
    packed = ((cell[2] as u32) << 16) | cell[1] as u32;

    gc.bbmult = (cell[0] & 0xff) as u8;
    gc.coeff[0] = ((packed & 0xff) << 8) as u16;
    gc.coeff[1] = ((packed >> 8) & 0xffff) as u16;
    gc.coeff[2] = (packed >> 24) as u16;
}

/// C: phy_ac.c:5205
/// Whether chain `c` is calibrated with chain 0's settings.
pub fn b43_phy_ac_cal_like_chain0(dev: &mut Dev, c: u32) -> bool {
    c == 0 || (c == 2 && dev.phy.ac.pa5g_grp == 3)
}

/// C: phy_ac.c:5214
/// The GAINCTRLBBMULT entry of a chain's TX cal.
pub fn b43_phy_ac_gaincurve_off(dev: &mut Dev, c: u32) -> u16 {
    if b43_phy_ac_cal_like_chain0(dev, c) {
        0x0014
    } else {
        0x001e
    }
}

/// C: phy_ac.c:5223
/// Read each wired chain's gain-curve entry, unlocking after each read.
pub fn b43_phy_ac_read_chain_gaincurves(dev: &mut Dev) {
    let mut gc = PhyAcGaincurve::default();
    let num_cores = dev.phy.ac.num_cores as u32;

    for c in 0..num_cores {
        if !coremask_has(dev, c) {
            continue;
        }
        let off = b43_phy_ac_gaincurve_off(dev, c);
        b43_phy_ac_read_gaincurve(dev, off, &mut gc);
        dev.phy.ac.bbmult_cal[c as usize] = gc.bbmult as u16;
        for i in 0..gc.coeff.len() {
            dev.phy.ac.gaincurve_coeff[c as usize][i] = gc.coeff[i];
        }
        b43_phy_ac_tbl_write_gate(dev, false);
    }
}

/// C: phy_ac.c:5245
/// ADC reset: per active core, the gain curve at 0x40 into tables 7 and 0xc.
pub fn b43_phy_ac_adc_reset(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u32;

    if b43_phy_ac_require_failed(
        dev,
        B43_PHY_AC_STATE_HELD,
        B43_PHY_AC_STATE_HELD_FORBID | B43_PHY_AC_STATE_MAC_EN,
        b"b43_phy_ac_adc_reset",
    ) {
        return;
    }

    for c in 0..num_cores {
        if !coremask_has(dev, c) {
            continue;
        }
        let mut gc = PhyAcGaincurve::default();
        let bbmult: u16;
        let saved: u16;
        let inner: u16;
        let c16 = c as u16;

        saved = b43_phy_ac_tbl_write_lock(dev);

        b43_phy_ac_read_gaincurve(dev, 0x40, &mut gc);
        bbmult = gc.bbmult as u16;

        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, 0x100 + c16, 16, 1, &gc.coeff[0]);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, 0x103 + c16, 16, 1, &gc.coeff[1]);
        b43_actab_write_bulk(dev, B43_ACTAB_RFSEQ as u16, 0x106 + c16, 16, 1, &gc.coeff[2]);

        inner = b43_phy_ac_tbl_write_lock(dev);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, 0x63 + c16 * 4, 16, 1, &bbmult);
        b43_actab_write_bulk(dev, B43_ACTAB_IQLOCAL as u16, 0x73 + c16 * 4, 16, 1, &bbmult);
        b43_phy_ac_tbl_write_unlock(dev, inner);

        b43_phy_ac_tbl_write_unlock(dev, saved);
    }
}

/// C: phy_ac.c:5303
/// TX power-control enable, the second PHY phase of the setup.
pub fn b43_phy_ac_txpwrctrl_enable(dev: &mut Dev) {
    let num_cores = dev.phy.ac.num_cores as u16;

    b43_phy_read_log(dev, 0x0070);
    b43_phy_maskset(dev, 0x0070, !0xe000, 0x0000);
    b43_phy_write(dev, 0x1641, 0x7f18);
    b43_phy_maskset(dev, 0x0070, !0xe000, 0xe000);

    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP == 0 {
        for c in 0..num_cores {
            if !coremask_has(dev, c as u32) {
                continue;
            }
            b43_phy_maskset(dev, 0x0644 + c * 0x200, !0x007f, 0x0014);
        }
    }

    for c in 0..num_cores {
        if !coremask_has(dev, c as u32) {
            continue;
        }
        b43_phy_maskset(dev, 0x0678 + c * 0x200, !0x0004, 0x0000);
    }

    // PLL lock check: read_poll_timeout_atomic(b43_radio_read, stat,
    // stat & 0x0100, 10, 1000, true, dev, 0x090b)
    {
        let (_, stat) = poll_atomic(dev, 10, 1000, true, |d| b43_radio_read(d, 0x090b), |s| s & 0x0100 != 0);
        if stat & 0x0100 == 0 {
            hw_warn!("radio 2069: PLL lock timeout (0x90b=0x{:04x})\n", stat);
        }
    }

    b43_phy_ac_cca_pulse(dev);

    b43_phy_ac_rx_gate_with_adc_hold(dev, false);

    b43_phy_write(dev, 0x0339, 0x0fff);
    let radar_arm = dev.radar_arm;
    b43_phy_ac_radar_arm(dev, radar_arm);

    for i in 0..8usize {
        b43_phy_write(dev, B43_PHY_AC_ADC_HI[i], 0x03ac);
    }
    for i in 0..8usize {
        b43_phy_write(dev, B43_PHY_AC_ADC_LO[i], 0x032c);
    }
    if dev.phy.ac.status_mask & B43_PHY_AC_STATE_FIRST_BRINGUP == 0 {
        for i in 0..8usize {
            b43_phy_write(dev, B43_PHY_AC_ADC_HI[i], 0x03bf);
        }
        for i in 0..8usize {
            b43_phy_write(dev, B43_PHY_AC_ADC_LO[i], 0x0340);
        }
    }

    b43_phy_maskset(dev, 0x016e, !0x0002, 0x0002);
    b43_phy_maskset(dev, 0x016e, !0x0001, 0x0001);
    b43_phy_maskset(dev, 0x016e, !0x0010, 0x0010);
    b43_phy_write(dev, 0x016f, 0x07d0);
    b43_phy_write(dev, 0x0170, 0x07d0);

    if !b43_phy_ac_may_calibrate_tx(dev) {
        return;
    }

    b43_phy_ac_rx_gate_with_adc_hold(dev, true);
    b43_phy_write(dev, 0x0339, 0x0000);

    b43_phy_ac_cca_pulse(dev);
}

/// C: phy_ac.c:5424
/// Low byte of the eight CRS clip-detector threshold registers.
pub fn b43_phy_ac_crs_regs_write(dev: &mut Dev, val: u16) {
    for i in 0..B43_PHY_AC_CRS_REGS.len() {
        b43_phy_maskset(dev, B43_PHY_AC_CRS_REGS[i], !0x00ff, val);
    }

    dev.phy.ac.crs_low = val;
}

/// C: phy_ac.c:5488
/// Fold one latch of the noise window into the per-chain rings.
pub fn b43_phy_ac_crs_note_noise(dev: &mut Dev, sample: &[u16]) {
    let bw = b43_ppr_bw(dev.phy.ac.cal_width) as usize;
    let slot = dev.phy.ac.crs_ring_head as usize;
    let num_cores = dev.phy.ac.num_cores as u32;
    let ring_size = dev.phy.ac.crs_ring[0].len();

    for core in 0..num_cores {
        if !coremask_has(dev, core) {
            continue;
        }
        let n: u32 = (sample[core as usize] as u32) >> bw;
        let mut v: usize = 0;

        while v < B43_PHY_AC_CRS_NOISE_TH.len() && n >= B43_PHY_AC_CRS_NOISE_TH[v] as u32 {
            v += 1;
        }

        dev.phy.ac.crs_ring[core as usize][slot] =
            B43_PHY_AC_CRS_NOISE_IDX[v].wrapping_add(B43_PHY_AC_CRS_NOISE_ANCHOR[bw]);
    }

    dev.phy.ac.crs_ring_head = ((slot + 1) % ring_size) as u8;
    if (dev.phy.ac.crs_ring_len as usize) < ring_size {
        dev.phy.ac.crs_ring_len += 1;
    }
}

/// C: phy_ac.c:5523
/// Empty the noise rings when the sub-band changes.
pub fn b43_phy_ac_crs_note_channel(dev: &mut Dev) {
    let cal_freq = dev.phy.ac.cal_freq;
    let sb = b43_phy_ac_pa5g_group(dev, cal_freq) as u8;

    if sb != dev.phy.ac.crs_subband {
        dev.phy.ac.crs_subband = sb;
        dev.phy.ac.crs_ring_len = 0;
        dev.phy.ac.crs_ring_head = 0;
    }
}

/// C: phy_ac.c:5539
/// Ladder index in force for `core`: the ceiling of its ring's mean.
pub fn b43_phy_ac_crs_index(dev: &mut Dev, core: u32) -> u32 {
    let ac = &dev.phy.ac;
    let mut sum: u32 = 0;

    if ac.crs_ring_len == 0 {
        return 0;
    }

    for i in 0..ac.crs_ring_len as usize {
        sum += ac.crs_ring[core as usize][i] as u32;
    }

    div_round_up(sum, ac.crs_ring_len as u32)
}

/// C: phy_ac.c:5558
/// Record what a CRS write left on the hardware.
pub fn b43_phy_ac_crs_note_prog(dev: &mut Dev, idx0: u32) {
    dev.phy.ac.crs_prog[0] = idx0 as u8;
    for core in 1..B43_PHY_AC_MAX_CORES as u32 {
        let v = if dev.phy.ac.crs_ring_len != 0 {
            b43_phy_ac_crs_index(dev, core)
        } else {
            idx0
        };
        dev.phy.ac.crs_prog[core as usize] = v as u8;
    }
}

/// C: phy_ac.c:5581
/// Whether a noise latch moves some chain's CRS index enough to rewrite.
pub fn b43_phy_ac_crs_moved(dev: &mut Dev) -> bool {
    let num_cores = dev.phy.ac.num_cores as u32;

    if dev.phy.ac.crs_ring_len == 0 {
        return false;
    }

    for core in 0..num_cores {
        if !coremask_has(dev, core) {
            continue;
        }
        let d: i32 = b43_phy_ac_crs_index(dev, core) as i32 - dev.phy.ac.crs_prog[core as usize] as i32;

        if d.abs() >= B43_PHY_AC_CRS_HYST {
            return true;
        }
    }
    false
}
