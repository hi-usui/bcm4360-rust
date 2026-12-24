// SPDX-License-Identifier: GPL-2.0
//! SPROM CRC check and the revision 11 extractor of `bcma-next/sprom.c`.

use super::regs::*;
use super::sprom_types::*;
use crate::hw::util::field_get;

const fn spoff(offset: u32) -> usize {
    (offset / 2) as usize
}

static CRC8_TABLE: [u8; 256] = [
    0x00, 0xF7, 0xB9, 0x4E, 0x25, 0xD2, 0x9C, 0x6B, 0x4A, 0xBD, 0xF3, 0x04, 0x6F, 0x98, 0xD6, 0x21,
    0x94, 0x63, 0x2D, 0xDA, 0xB1, 0x46, 0x08, 0xFF, 0xDE, 0x29, 0x67, 0x90, 0xFB, 0x0C, 0x42, 0xB5,
    0x7F, 0x88, 0xC6, 0x31, 0x5A, 0xAD, 0xE3, 0x14, 0x35, 0xC2, 0x8C, 0x7B, 0x10, 0xE7, 0xA9, 0x5E,
    0xEB, 0x1C, 0x52, 0xA5, 0xCE, 0x39, 0x77, 0x80, 0xA1, 0x56, 0x18, 0xEF, 0x84, 0x73, 0x3D, 0xCA,
    0xFE, 0x09, 0x47, 0xB0, 0xDB, 0x2C, 0x62, 0x95, 0xB4, 0x43, 0x0D, 0xFA, 0x91, 0x66, 0x28, 0xDF,
    0x6A, 0x9D, 0xD3, 0x24, 0x4F, 0xB8, 0xF6, 0x01, 0x20, 0xD7, 0x99, 0x6E, 0x05, 0xF2, 0xBC, 0x4B,
    0x81, 0x76, 0x38, 0xCF, 0xA4, 0x53, 0x1D, 0xEA, 0xCB, 0x3C, 0x72, 0x85, 0xEE, 0x19, 0x57, 0xA0,
    0x15, 0xE2, 0xAC, 0x5B, 0x30, 0xC7, 0x89, 0x7E, 0x5F, 0xA8, 0xE6, 0x11, 0x7A, 0x8D, 0xC3, 0x34,
    0xAB, 0x5C, 0x12, 0xE5, 0x8E, 0x79, 0x37, 0xC0, 0xE1, 0x16, 0x58, 0xAF, 0xC4, 0x33, 0x7D, 0x8A,
    0x3F, 0xC8, 0x86, 0x71, 0x1A, 0xED, 0xA3, 0x54, 0x75, 0x82, 0xCC, 0x3B, 0x50, 0xA7, 0xE9, 0x1E,
    0xD4, 0x23, 0x6D, 0x9A, 0xF1, 0x06, 0x48, 0xBF, 0x9E, 0x69, 0x27, 0xD0, 0xBB, 0x4C, 0x02, 0xF5,
    0x40, 0xB7, 0xF9, 0x0E, 0x65, 0x92, 0xDC, 0x2B, 0x0A, 0xFD, 0xB3, 0x44, 0x2F, 0xD8, 0x96, 0x61,
    0x55, 0xA2, 0xEC, 0x1B, 0x70, 0x87, 0xC9, 0x3E, 0x1F, 0xE8, 0xA6, 0x51, 0x3A, 0xCD, 0x83, 0x74,
    0xC1, 0x36, 0x78, 0x8F, 0xE4, 0x13, 0x5D, 0xAA, 0x8B, 0x7C, 0x32, 0xC5, 0xAE, 0x59, 0x17, 0xE0,
    0x2A, 0xDD, 0x93, 0x64, 0x0F, 0xF8, 0xB6, 0x41, 0x60, 0x97, 0xD9, 0x2E, 0x45, 0xB2, 0xFC, 0x0B,
    0xBE, 0x49, 0x07, 0xF0, 0x9B, 0x6C, 0x22, 0xD5, 0xF4, 0x03, 0x4D, 0xBA, 0xD1, 0x26, 0x68, 0x9F,
];

fn crc8(crc: u8, data: u8) -> u8 {
    CRC8_TABLE[(crc ^ data) as usize]
}

fn sprom_crc(sprom: &[u16]) -> u8 {
    let words = sprom.len();
    let mut crc = 0xFFu8;
    for &w in &sprom[..words - 1] {
        crc = crc8(crc, (w & 0x00FF) as u8);
        crc = crc8(crc, ((w & 0xFF00) >> 8) as u8);
    }
    crc = crc8(crc, (sprom[words - 1] & 0x00FF) as u8);
    crc ^ 0xFF
}

/// `bcmn_sprom_check_crc`
pub fn check_crc(sprom: &[u16]) -> Result<(), i32> {
    let crc = sprom_crc(sprom);
    let expected = field_get(SSBN_SPROM_REVISION_CRC as u32, sprom[sprom.len() - 1] as u32) as u8;
    if crc != expected {
        return Err(super::errno_proto());
    }
    Ok(())
}

/// `ssbn_sprom_antgain_qdb`
pub fn antgain_qdb(raw: u8) -> i8 {
    let gain = (((raw & 0x3f) << 2) as i8) >> 2;
    4i8.wrapping_mul(gain).wrapping_add((raw >> 6) as i8)
}

fn unpack_rxgains(out: &mut SpromRxgains, chain: usize, packed: u8) {
    out.trelnabyp[chain] = (packed >> 7) & 0x01;
    out.triso[chain] = (packed >> 3) & 0x0f;
    out.elnagain[chain] = packed & 0x07;
}

/// `bcmn_sprom_extract_r11`
pub fn extract_r11(sp: &mut Sprom, sprom: &[u16]) {
    let pwr_info_offset: [u16; 3] =
        [SSBN_SPROM11_PWR_INFO_CORE0 as u16, SSBN_SPROM11_PWR_INFO_CORE1 as u16, SSBN_SPROM11_PWR_INFO_CORE2 as u16];
    sp.rxgainerr2ga = [-1; 3];
    for i in 0..3 {
        let v = sprom[spoff(SSBN_SPROM11_IL0MAC) + i];
        sp.il0mac[i * 2] = (v >> 8) as u8;
        sp.il0mac[i * 2 + 1] = v as u8;
    }
    sp.board_rev = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM8_BOARDREV)] as u32) as _;
    sp.board_type = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM1_SPID)] as u32) as _;
    sp.boardflags_lo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM8_BFLLO)] as u32) as _;
    sp.boardflags_hi = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM8_BFLHI)] as u32) as _;
    sp.boardflags2_lo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM8_BFL2LO)] as u32) as _;
    sp.boardflags2_hi = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM8_BFL2HI)] as u32) as _;
    sp.boardflags3 = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_BFL3)] as u32) | ((sprom[spoff(SSBN_SPROM11_BFL3) + 1] as u32) << 16)) as _;
    sp.alpha2[0] = field_get(0xff00 as u32, sprom[spoff(SSBN_SPROM11_CCODE)] as u32) as _;
    sp.alpha2[1] = field_get(0x00ff as u32, sprom[spoff(SSBN_SPROM11_CCODE)] as u32) as _;
    sp.gpio0 = field_get(SSBN_SPROM8_GPIOA_P0 as u32, sprom[spoff(SSBN_SPROM11_GPIOA)] as u32) as _;
    sp.gpio1 = field_get(SSBN_SPROM8_GPIOA_P1 as u32, sprom[spoff(SSBN_SPROM11_GPIOA)] as u32) as _;
    sp.gpio2 = field_get(SSBN_SPROM8_GPIOB_P2 as u32, sprom[spoff(SSBN_SPROM11_GPIOB)] as u32) as _;
    sp.gpio3 = field_get(SSBN_SPROM8_GPIOB_P3 as u32, sprom[spoff(SSBN_SPROM11_GPIOB)] as u32) as _;
    sp.ant_available_a = field_get(SSBN_SPROM8_ANTAVAIL_A as u32, sprom[spoff(SSBN_SPROM11_ANTAVAIL)] as u32) as _;
    sp.ant_available_bg = field_get(SSBN_SPROM8_ANTAVAIL_BG as u32, sprom[spoff(SSBN_SPROM11_ANTAVAIL)] as u32) as _;
    sp.txchain = field_get(SSBN_SPROM8_TXRXC_TXCHAIN as u32, sprom[spoff(SSBN_SPROM11_TXRXC)] as u32) as _;
    sp.rxchain = field_get(SSBN_SPROM8_TXRXC_RXCHAIN as u32, sprom[spoff(SSBN_SPROM11_TXRXC)] as u32) as _;
    sp.antswitch = field_get(SSBN_SPROM8_TXRXC_SWITCH as u32, sprom[spoff(SSBN_SPROM11_TXRXC)] as u32) as _;
    sp.subband5gver = field_get(0x00ff as u32, sprom[spoff(SSBN_SPROM11_SUBBAND5GVER)] as u32) as _;
    sp.tssiposslope2g = field_get(SSBN_SPROM11_FEM_TSSIPOSSLOPE as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.epagain2g = field_get(SSBN_SPROM11_FEM_EPAGAIN as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.pdgain2g = field_get(SSBN_SPROM11_FEM_PDGAIN as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.tworangetssi2g = field_get(SSBN_SPROM11_FEM_TWORANGETSSI as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.papdcap2g = field_get(SSBN_SPROM11_FEM_PAPDCAP as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.femctrl = field_get(SSBN_SPROM11_FEM_CTRL as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG1)] as u32) as _;
    sp.tssiposslope5g = field_get(SSBN_SPROM11_FEM_TSSIPOSSLOPE as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.epagain5g = field_get(SSBN_SPROM11_FEM_EPAGAIN as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.pdgain5g = field_get(SSBN_SPROM11_FEM_PDGAIN as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.tworangetssi5g = field_get(SSBN_SPROM11_FEM_TWORANGETSSI as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.papdcap5g = field_get(SSBN_SPROM11_FEM_PAPDCAP as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.gainctrlsph = field_get(SSBN_SPROM11_FEM_GAINCTRLSPH as u32, sprom[spoff(SSBN_SPROM11_FEM_CFG2)] as u32) as _;
    sp.tssifloor2g = field_get(SSBN_SPROM11_TSSIFLOOR_MASK as u32, sprom[spoff(SSBN_SPROM11_TSSIFLOOR_2G)] as u32) as _;
    for i in 0..4usize {
        sp.tssifloor5g[i] = field_get(SSBN_SPROM11_TSSIFLOOR_MASK as u32, sprom[spoff(SSBN_SPROM11_TSSIFLOOR_5GL + i as u32 * 2)] as u32) as _;
    }
    for (i, &base) in pwr_info_offset.iter().enumerate() {
        let base = base as u32;
        let p = &mut sp.core_pwr_info[i];
        p.maxp2ga = (sprom[spoff(base + SSBN_SPROM11_PWR_MAXP2GA)] & 0xff) as u8;
        for j in 0..3 {
            p.pa2ga[j] = sprom[spoff(base + SSBN_SPROM11_PWR_PA2GA) + j];
        }
        let v = sprom[spoff(base + SSBN_SPROM11_PWR_MAXP5GA)];
        p.maxp5ga[0] = (v & 0xff) as u8;
        p.maxp5ga[1] = ((v >> 8) & 0xff) as u8;
        let v = sprom[spoff(base + SSBN_SPROM11_PWR_MAXP5GA) + 1];
        p.maxp5ga[2] = (v & 0xff) as u8;
        p.maxp5ga[3] = ((v >> 8) & 0xff) as u8;
        for j in 0..12 {
            p.pa5ga[j] = sprom[spoff(base + SSBN_SPROM11_PWR_PA5GA) + j];
        }
        let v = sprom[spoff(base + SSBN_SPROM11_PWR_RXGAINS0)];
        unpack_rxgains(&mut sp.rxgains_5gm, i, (v & 0xff) as u8);
        unpack_rxgains(&mut sp.rxgains_5gh, i, ((v >> 8) & 0xff) as u8);
        let v = sprom[spoff(base + SSBN_SPROM11_PWR_RXGAINS1)];
        unpack_rxgains(&mut sp.rxgains_2g, i, (v & 0xff) as u8);
        unpack_rxgains(&mut sp.rxgains_5gl, i, ((v >> 8) & 0xff) as u8);
    }
    sp.rpcal2g = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_RPCAL_2G)] as u32) as _;
    sp.rpcal5gb[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_RPCAL_5GL)] as u32) as _;
    sp.rpcal5gb[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_RPCAL_5GM)] as u32) as _;
    sp.rpcal5gb[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_RPCAL_5GH)] as u32) as _;
    sp.rpcal5gb[3] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_RPCAL_5GU)] as u32) as _;
    sp.pdoffset2g40ma[0] = field_get(SSBN_SPROM11_PDOFFSET2G40M_MA0 as u32, sprom[spoff(SSBN_SPROM11_PDOFFSET2G40M)] as u32) as _;
    sp.pdoffset2g40ma[1] = field_get(SSBN_SPROM11_PDOFFSET2G40M_MA1 as u32, sprom[spoff(SSBN_SPROM11_PDOFFSET2G40M)] as u32) as _;
    sp.pdoffset2g40ma[2] = field_get(SSBN_SPROM11_PDOFFSET2G40M_MA2 as u32, sprom[spoff(SSBN_SPROM11_PDOFFSET2G40M)] as u32) as _;
    sp.pdoffset2g40mvalid = field_get(SSBN_SPROM11_PDOFFSET2G40M_VALID as u32, sprom[spoff(SSBN_SPROM11_PDOFFSET2G40M)] as u32) as _;
    for i in 0..3 {
        sp.pdoffset40ma[i] = sprom[spoff(SSBN_SPROM11_PDOFFSET40MA) + i];
        sp.pdoffset80ma[i] = sprom[spoff(SSBN_SPROM11_PDOFFSET80MA) + i];
    }
    sp.cckbw202gpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_CCKBW202GPO)] as u32) as _;
    sp.cckbw20ul2gpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_CCKBW20UL2GPO)] as u32) as _;
    sp.mcsbw202gpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW202GPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW202GPO) + 1] as u32) << 16)) as _;
    sp.mcsbw402gpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW402GPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW402GPO) + 1] as u32) << 16)) as _;
    sp.dot11agofdmhrbw202gpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_DOT11AGOFDMHRBW202GPO)] as u32) as _;
    sp.ofdmlrbw202gpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_OFDMLRBW202GPO)] as u32) as _;
    sp.mcsbw205glpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW205GLPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW205GLPO) + 1] as u32) << 16)) as _;
    sp.mcsbw405glpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW405GLPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW405GLPO) + 1] as u32) << 16)) as _;
    sp.mcsbw805glpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW805GLPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW805GLPO) + 1] as u32) << 16)) as _;
    sp.mcsbw205gmpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW205GMPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW205GMPO) + 1] as u32) << 16)) as _;
    sp.mcsbw405gmpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW405GMPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW405GMPO) + 1] as u32) << 16)) as _;
    sp.mcsbw805gmpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW805GMPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW805GMPO) + 1] as u32) << 16)) as _;
    sp.mcsbw205ghpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW205GHPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW205GHPO) + 1] as u32) << 16)) as _;
    sp.mcsbw405ghpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW405GHPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW405GHPO) + 1] as u32) << 16)) as _;
    sp.mcsbw805ghpo = field_get(0xFFFFFFFF as u32, (sprom[spoff(SSBN_SPROM11_MCSBW805GHPO)] as u32) | ((sprom[spoff(SSBN_SPROM11_MCSBW805GHPO) + 1] as u32) << 16)) as _;
    sp.mcslr5gpo[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_MCSLR5GLPO)] as u32) as _;
    sp.mcslr5gpo[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_MCSLR5GMPO)] as u32) as _;
    sp.mcslr5gpo[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_MCSLR5GHPO)] as u32) as _;
    sp.sb20in40hrpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN40HRPO)] as u32) as _;
    sp.sb20in40lrpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN40LRPO)] as u32) as _;
    sp.sb20in80and160hr5gpo[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160HR5GLPO)] as u32) as _;
    sp.sb20in80and160hr5gpo[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160HR5GMPO)] as u32) as _;
    sp.sb20in80and160hr5gpo[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160HR5GHPO)] as u32) as _;
    sp.sb20in80and160lr5gpo[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160LR5GLPO)] as u32) as _;
    sp.sb20in80and160lr5gpo[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160LR5GMPO)] as u32) as _;
    sp.sb20in80and160lr5gpo[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB20IN80AND160LR5GHPO)] as u32) as _;
    sp.sb40and80hr5gpo[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80HR5GLPO)] as u32) as _;
    sp.sb40and80hr5gpo[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80HR5GMPO)] as u32) as _;
    sp.sb40and80hr5gpo[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80HR5GHPO)] as u32) as _;
    sp.sb40and80lr5gpo[0] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80LR5GLPO)] as u32) as _;
    sp.sb40and80lr5gpo[1] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80LR5GMPO)] as u32) as _;
    sp.sb40and80lr5gpo[2] = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_SB40AND80LR5GHPO)] as u32) as _;
    sp.dot11agduphrpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_DOT11AGDUPHRPO)] as u32) as _;
    sp.dot11agduplrpo = field_get(0xFFFF as u32, sprom[spoff(SSBN_SPROM11_DOT11AGDUPLRPO)] as u32) as _;
    sp.tempthresh = field_get(SSBN_SPROM8_THERMAL_TRESH as u32, sprom[spoff(SSBN_SPROM11_THERMAL)] as u32) as _;
    sp.tempoffset = field_get(SSBN_SPROM8_THERMAL_OFFSET as u32, sprom[spoff(SSBN_SPROM11_THERMAL)] as u32) as _;
    sp.rawtempsense = field_get(SSBN_SPROM8_RAWTS_RAWTEMP as u32, sprom[spoff(SSBN_SPROM11_RAWTS)] as u32) as _;
    sp.measpower = field_get(SSBN_SPROM8_RAWTS_MEASPOWER as u32, sprom[spoff(SSBN_SPROM11_RAWTS)] as u32) as _;
    sp.tempsense_slope = field_get(SSBN_SPROM8_OPT_CORRX_TEMP_SLOPE as u32, sprom[spoff(SSBN_SPROM11_OPT_CORRX)] as u32) as _;
    sp.tempcorrx = field_get(SSBN_SPROM8_OPT_CORRX_TEMPCORRX as u32, sprom[spoff(SSBN_SPROM11_OPT_CORRX)] as u32) as _;
    sp.tempsense_option = field_get(SSBN_SPROM8_OPT_CORRX_TEMP_OPTION as u32, sprom[spoff(SSBN_SPROM11_OPT_CORRX)] as u32) as _;
    sp.phycal_tempdelta = field_get(SSBN_SPROM8_TEMPDELTA_PHYCAL as u32, sprom[spoff(SSBN_SPROM11_TEMPDELTA)] as u32) as _;
    sp.temps_period = field_get(SSBN_SPROM8_TEMPDELTA_PERIOD as u32, sprom[spoff(SSBN_SPROM11_TEMPDELTA)] as u32) as _;
    sp.temps_hysteresis = field_get(SSBN_SPROM8_TEMPDELTA_HYSTERESIS as u32, sprom[spoff(SSBN_SPROM11_TEMPDELTA)] as u32) as _;
    sp.antenna_gain_qdb[0] = antgain_qdb((sprom[spoff(SSBN_SPROM11_AGBG10)] & 0xff) as u8);
    sp.antenna_gain_qdb[1] = antgain_qdb((sprom[spoff(SSBN_SPROM11_AGBG2A0)] >> 8) as u8);
}
