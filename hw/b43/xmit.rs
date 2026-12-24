// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `xmit.c` for the AC microcode (rev 784): the rate,
//! airtime and PLCP helpers with the `rates.h` and `xmit.h` inlines, the TX
//! descriptor (`b43_generate_txhdr_ac()`), the RX header (`b43_rx()`) and
//! the TX status (`b43_handle_txstatus()`).


use super::*;

/// `enum b43_tx_enc`
pub const B43_TX_CCK: TxEnc = 0;
pub const B43_TX_OFDM: TxEnc = 1;
pub const B43_TX_HT: TxEnc = 2;
pub const B43_TX_VHT: TxEnc = 3;


/// `enum rate_info_flags` / `enum rate_info_bw` (cfg80211.h)
const RATE_INFO_FLAGS_MCS: u32 = 1 << 0;
const RATE_INFO_FLAGS_VHT_MCS: u32 = 1 << 1;
const RATE_INFO_FLAGS_SHORT_GI: u32 = 1 << 2;

/// `struct rate_info`, the fields `cfg80211_calculate_bitrate()` reads for
/// HT and VHT.
#[derive(Clone, Copy, Default)]
pub struct RateInfo {
    pub flags: u32,
    pub mcs: u8,
    pub nss: u8,
    pub bw: u8,
}

/// `OFDM(_bpscs, _num, _den, _modul, _legacy)`
const fn ofdm(bpscs: u8, num: u8, den: u8, modul: u32, crate_: u32, legacy: u32) -> OfdmRate {
    OfdmRate { bpscs, num, den, legacy: legacy as u8, phy_ctl1: (modul | crate_) as u16 }
}

/// `b43_ofdm_rates`
pub static B43_OFDM_RATES: [OfdmRate; 11] = [
    ofdm(1, 1, 2, B43_TXH_PHY1_MODUL_BPSK, B43_TXH_PHY1_CRATE_1_2, B43_OFDM_RATE_6MB),
    ofdm(1, 3, 4, B43_TXH_PHY1_MODUL_BPSK, B43_TXH_PHY1_CRATE_3_4, B43_OFDM_RATE_9MB),
    ofdm(2, 1, 2, B43_TXH_PHY1_MODUL_QPSK, B43_TXH_PHY1_CRATE_1_2, B43_OFDM_RATE_12MB),
    ofdm(2, 3, 4, B43_TXH_PHY1_MODUL_QPSK, B43_TXH_PHY1_CRATE_3_4, B43_OFDM_RATE_18MB),
    ofdm(4, 1, 2, B43_TXH_PHY1_MODUL_QAM16, B43_TXH_PHY1_CRATE_1_2, B43_OFDM_RATE_24MB),
    ofdm(4, 3, 4, B43_TXH_PHY1_MODUL_QAM16, B43_TXH_PHY1_CRATE_3_4, B43_OFDM_RATE_36MB),
    ofdm(6, 2, 3, B43_TXH_PHY1_MODUL_QAM64, B43_TXH_PHY1_CRATE_2_3, B43_OFDM_RATE_48MB),
    ofdm(6, 3, 4, B43_TXH_PHY1_MODUL_QAM64, B43_TXH_PHY1_CRATE_3_4, B43_OFDM_RATE_54MB),
    ofdm(6, 5, 6, B43_TXH_PHY1_MODUL_QAM64, B43_TXH_PHY1_CRATE_5_6, B43_OFDM_RATE_54MB),
    ofdm(8, 3, 4, B43_TXH_PHY1_MODUL_QAM256, B43_TXH_PHY1_CRATE_3_4, B43_OFDM_RATE_54MB),
    ofdm(8, 5, 6, B43_TXH_PHY1_MODUL_QAM256, B43_TXH_PHY1_CRATE_5_6, B43_OFDM_RATE_54MB),
];

/// `B43_OFDM_LEGACY_RATES`
pub const B43_OFDM_LEGACY_RATES: usize = 8;

/// `b43_mcs_ofdm_rates`: the rows of HT MCS 0-7 and VHT MCS 0-9.
pub static B43_MCS_OFDM_RATES: [u8; 10] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10];

/// `b43_cck_rates`
pub static B43_CCK_RATES: [u8; 4] = [
    B43_CCK_RATE_1MB as u8,
    B43_CCK_RATE_2MB as u8,
    B43_CCK_RATE_5MB as u8,
    B43_CCK_RATE_11MB as u8,
];

/// `b43_plcp_get_ratecode_cck` (rates.h)
pub fn b43_plcp_get_ratecode_cck(bitrate: u8) -> u8 {
    match bitrate as u32 {
        B43_CCK_RATE_1MB => 0x0A,
        B43_CCK_RATE_2MB => 0x14,
        B43_CCK_RATE_5MB => 0x37,
        B43_CCK_RATE_11MB => 0x6E,
        _ => {
            warn_on(true);
            0
        }
    }
}

/// `b43_plcp_get_ratecode_ofdm` (rates.h)
pub fn b43_plcp_get_ratecode_ofdm(bitrate: u8) -> u8 {
    match bitrate as u32 {
        B43_OFDM_RATE_6MB => 0xB,
        B43_OFDM_RATE_9MB => 0xF,
        B43_OFDM_RATE_12MB => 0xA,
        B43_OFDM_RATE_18MB => 0xE,
        B43_OFDM_RATE_24MB => 0x9,
        B43_OFDM_RATE_36MB => 0xD,
        B43_OFDM_RATE_48MB => 0x8,
        B43_OFDM_RATE_54MB => 0xC,
        _ => {
            warn_on(true);
            0
        }
    }
}

/// `b43_kidx_to_fw` (xmit.h)
pub fn b43_kidx_to_fw(dev: &Dev, raw_kidx: u8) -> u8 {
    if dev.fw_layout.new_kidx_api {
        raw_kidx
    } else if raw_kidx >= 4 {
        raw_kidx - 4
    } else {
        raw_kidx
    }
}

/// `b43_sec_algo_fw` (xmit.h)
pub fn b43_sec_algo_fw(dev: &Dev, algorithm: u8) -> u8 {
    // [NONE] 0, [WEP40] 1, [TKIP] 2, [AES] 5, [WEP104] 3, [AES_LEGACY] 4
    static D11: [u8; 6] = [0, 1, 2, 5, 3, 4];

    if !dev.fw_layout.sec_algo_d11 || algorithm as usize >= D11.len() {
        return algorithm;
    }
    D11[algorithm as usize]
}

/// `b43_kidx_to_raw` (xmit.h)
pub fn b43_kidx_to_raw(dev: &Dev, firmware_kidx: u8) -> u8 {
    if dev.fw_layout.new_kidx_api {
        firmware_kidx
    } else {
        firmware_kidx.wrapping_add(4)
    }
}

/// `DIV_ROUND_UP` on unsigned ints, wrapping as C does; a zero divisor
/// (which the C callers never pass) gives 0.
fn div_up(n: u32, d: u32) -> u32 {
    n.wrapping_add(d).wrapping_sub(1).checked_div(d).unwrap_or(0)
}

/// Index of a legacy OFDM rate's row in `B43_OFDM_RATES` (`b43_ofdm_rate()`
/// minus `b43_ofdm_rates`).
fn b43_ofdm_rate_index(rate: u8) -> usize {
    for i in 0..B43_OFDM_LEGACY_RATES {
        if B43_OFDM_RATES[i].legacy == rate {
            return i;
        }
    }
    warn_on(true);
    0
}

/// C: xmit.c:92 — a legacy OFDM rate, B43_OFDM_RATE_* (never `None`).
pub fn b43_ofdm_rate(rate: u8) -> Option<&'static OfdmRate> {
    Some(&B43_OFDM_RATES[b43_ofdm_rate_index(rate)])
}

/// C: xmit.c:104 — the OFDM rate of an HT MCS within its stream, or of a
/// VHT MCS (`None` past the table, which C would read beyond).
pub fn b43_mcs_ofdm_rate(mcs: u8) -> Option<&'static OfdmRate> {
    B43_MCS_OFDM_RATES.get(mcs as usize).map(|&row| &B43_OFDM_RATES[row as usize])
}

/// C: xmit.c:110 — data bits per symbol on `nsd` subcarriers, `nss` streams.
pub fn b43_ofdm_ndbps(r: &OfdmRate, nsd: u32, nss: u32) -> u32 {
    nsd.wrapping_mul(nss)
        .wrapping_mul(r.bpscs as u32)
        .wrapping_mul(r.num as u32)
        .checked_div(r.den as u32)
        .unwrap_or(0)
}

/// C: xmit.c:122
pub fn b43_cck_rate_idx(rate: u8) -> u32 {
    for (i, &r) in B43_CCK_RATES.iter().enumerate() {
        if r == rate {
            return i as u32;
        }
    }
    warn_on(true);
    0
}

/// C: xmit.c:146 — the bitrate index of a CCK PLCP header.
pub fn b43_plcp_get_bitrate_idx_cck(plcp: &mut PlcpHdr6) -> i32 {
    for (i, &r) in B43_CCK_RATES.iter().enumerate() {
        if b43_plcp_get_ratecode_cck(r) == plcp.raw[0] {
            return i as i32;
        }
    }
    -1
}

/// C: xmit.c:157 — the bitrate index of an OFDM PLCP header.
pub fn b43_plcp_get_bitrate_idx_ofdm(plcp: &mut PlcpHdr6, ghz5: bool) -> i32 {
    // For 2 GHz band first OFDM rate is at index 4
    let base: i32 = if ghz5 { 0 } else { B43_CCK_RATES.len() as i32 };

    for i in 0..B43_OFDM_LEGACY_RATES {
        if b43_plcp_get_ratecode_ofdm(B43_OFDM_RATES[i].legacy) == (plcp.raw[0] & 0xF) {
            return base + i as i32;
        }
    }
    -1
}

/// C: xmit.c:170
pub fn b43_generate_plcp_hdr(plcp: &mut PlcpHdr4, octets: u16, bitrate: u8) {
    if b43_is_ofdm_rate(bitrate as i32) {
        let mut d: u32 = b43_plcp_get_ratecode_ofdm(bitrate) as u32;
        warn_on(octets & 0xF000 != 0);
        d |= (octets as u32) << 5;
        plcp.raw = d.to_le_bytes();
    } else {
        // A CCK rate here, never 0.
        let bits = (octets as u32) * 16;
        let mut plen: u32 = bits / bitrate as u32;
        if bits % bitrate as u32 > 0 {
            plen += 1;
            if bitrate as u32 == B43_CCK_RATE_11MB && ((octets as u32) * 8 % 11) < 4 {
                plcp.raw[1] = 0x84;
            } else {
                plcp.raw[1] = 0x04;
            }
        } else {
            plcp.raw[1] = 0x04;
        }
        let data = u32::from_le_bytes(plcp.raw) | (plen << 16);
        plcp.raw = data.to_le_bytes();
        plcp.raw[0] = b43_plcp_get_ratecode_cck(bitrate);
    }
}

/// `b43_generate_plcp_hdr((struct b43_plcp_hdr4 *)plcp6, ...)`: the first
/// four bytes of a six-byte header.
fn b43_generate_plcp_hdr6(plcp: &mut PlcpHdr6, octets: u16, bitrate: u8) {
    let mut p4 = PlcpHdr4 { raw: [plcp.raw[0], plcp.raw[1], plcp.raw[2], plcp.raw[3]] };
    b43_generate_plcp_hdr(&mut p4, octets, bitrate);
    for i in 0..4 {
        plcp.raw[i] = p4.raw[i];
    }
}

/// C: xmit.c:225 — a legacy rate, B43_*_RATE_*.
pub fn b43_tx_rate_legacy(r: &mut TxRate, rate: u8, short_preamble: bool) {
    *r = TxRate::default();
    r.rate = rate;
    r.nss = 1;
    if b43_is_ofdm_rate(rate as i32) {
        r.enc = B43_TX_OFDM;
        r.ofdm = b43_ofdm_rate(rate);
    } else {
        r.enc = B43_TX_CCK;
        r.short_preamble = short_preamble && rate as u32 != B43_CCK_RATE_1MB;
    }
}

/// `r->ofdm` of a rate past CCK (never NULL there in C).
fn tx_rate_ofdm(r: &TxRate) -> &'static OfdmRate {
    match r.ofdm {
        Some(o) => o,
        None => &B43_OFDM_RATES[0],
    }
}

/// C: xmit.c:386 — data bits per symbol.
pub fn b43_tx_ndbps(r: &TxRate) -> u32 {
    static NSD: [u8; 3] = [52, 108, 234];

    if r.enc == B43_TX_OFDM {
        return b43_ofdm_ndbps(tx_rate_ofdm(r), 48, 1);
    }
    let nsd = NSD.get(r.bw as usize).copied().unwrap_or(0);
    b43_ofdm_ndbps(tx_rate_ofdm(r), nsd as u32, r.nss as u32)
}

/// `b43_tx_ht_periods`: the data of an HT rate in 4 us periods.
pub fn b43_tx_ht_periods(r: &TxRate, octets: u32) -> u32 {
    let m: u32 = if r.stbc { 2 } else { 1 };
    let symbols = m.wrapping_mul(div_up(
        16u32.wrapping_add(octets.wrapping_mul(8)).wrapping_add(6),
        m.wrapping_mul(b43_tx_ndbps(r)),
    ));

    if r.sgi {
        div_up(symbols.wrapping_mul(9), 10)
    } else {
        symbols
    }
}

/// `b43_tx_ht_ltfs`: one HT-LTF per space-time stream, four for three.
pub fn b43_tx_ht_ltfs(r: &TxRate) -> u32 {
    let nsts = r.nss as u32 + r.stbc as u32;

    if nsts == 3 {
        4
    } else {
        nsts
    }
}

/// C: xmit.c:421 — mixed-mode L-SIG length.
pub fn b43_tx_lsig_len(r: &TxRate, octets: u32) -> u32 {
    b43_tx_ht_periods(r, octets)
        .wrapping_add(b43_tx_ht_ltfs(r))
        .wrapping_add(3)
        .wrapping_mul(3)
        .wrapping_sub(3)
}

/// C: xmit.c:430 — airtime of a legacy or HT rate, FCS included, no SIFS.
pub fn b43_tx_airtime(r: &TxRate, octets: u32, gmode: bool) -> u32 {
    let ext: u32 = if gmode { 6 } else { 0 };

    match r.enc {
        B43_TX_CCK => {
            let preamble: u32 = if r.short_preamble { 96 } else { 192 };
            preamble.wrapping_add(div_up(octets.wrapping_mul(16), r.rate as u32))
        }
        B43_TX_OFDM => 20u32
            .wrapping_add(
                div_up(16u32.wrapping_add(octets.wrapping_mul(8)).wrapping_add(6), b43_tx_ndbps(r)).wrapping_mul(4),
            )
            .wrapping_add(ext),
        _ => 36u32
            .wrapping_add(b43_tx_ht_ltfs(r).wrapping_sub(1).wrapping_mul(4))
            .wrapping_add(b43_tx_ht_periods(r, octets).wrapping_mul(4))
            .wrapping_add(ext),
    }
}

/// C: xmit.c:448 — airtime of `octets` at a legacy OFDM rate at 5 GHz.
pub fn b43_ofdm_airtime(rate: u8, octets: u32) -> u16 {
    let mut r = TxRate::default();

    b43_tx_rate_legacy(&mut r, rate, false);
    b43_tx_airtime(&r, octets, false) as u16
}

/// `b43_tx_sig`: the HT-SIG's first four bytes, or VHT-SIG-A1 and A2.
pub fn b43_tx_sig(r: &TxRate, len: u32, aggregation: bool, sig: &mut [u8; 6]) {
    if r.enc == B43_TX_HT {
        sig[0] = r.rate | if r.bw != 0 { 0x80 } else { 0 };
        let l = (len as u16).to_le_bytes();
        sig[1] = l[0];
        sig[2] = l[1];
        sig[3] = 0x07
            | if aggregation { 0x08 } else { 0 }
            | if r.stbc { 0x10 } else { 0 }
            | if r.ldpc { 0x40 } else { 0 }
            | if r.sgi { 0x80 } else { 0 };
        return;
    }
    let a1: u32 = r.bw as u32 | (1 << 2) | (63 << 4) | ((r.nss as u32).wrapping_sub(1) << 10) | (1 << 23);
    let a2: u32 = (if r.sgi { 1 << 0 } else { 0 }) | (if r.ldpc { 1 << 2 } else { 0 }) | ((r.rate as u32) << 4) | (1 << 9);
    sig[0] = a1 as u8;
    sig[1] = (a1 >> 8) as u8;
    sig[2] = (a1 >> 16) as u8;
    sig[3] = a2 as u8;
    sig[4] = (a2 >> 8) as u8;
    sig[5] = (a2 >> 16) as u8;
}

/// C: xmit.c:505 — the rate a frame at `rate` is answered at.
pub fn b43_response_rate(sband: &SupportedBand, basic_rates: u32, rate: u8) -> u8 {
    let mut response: u8 = 0;

    for (i, br) in sband.bitrates.iter().enumerate() {
        let candidate = br.hw_value as u8;

        if basic_rates & 1u32.checked_shl(i as u32).unwrap_or(0) != 0
            && b43_is_ofdm_rate(candidate as i32) == b43_is_ofdm_rate(rate as i32)
            && candidate <= rate
            && candidate > response
        {
            response = candidate;
        }
    }
    if response != 0 {
        return response;
    }
    if b43_is_cck_rate(rate as i32) {
        return rate;
    }
    if rate as u32 >= B43_OFDM_RATE_24MB {
        return B43_OFDM_RATE_24MB as u8;
    }
    if rate as u32 >= B43_OFDM_RATE_12MB {
        return B43_OFDM_RATE_12MB as u8;
    }
    B43_OFDM_RATE_6MB as u8
}

/// `b43_generate_tx_phy_ctl1`: PHY control word 1 of the pre-AC header. The
/// HT-PHY's power offset (`b43_txhdr_ht_po()`) is not ported: the BCM4360
/// has an AC-PHY.
pub fn b43_generate_tx_phy_ctl1(dev: &mut Dev, r: &TxRate) -> u16 {
    let mut control: u16;

    // On a 40 MHz channel, send 20 MHz frames on the control channel.
    if !b43_is_40mhz(dev) {
        control = B43_TXH_PHY1_BW_20 as u16;
    } else if r.bw != 0 && r.enc == B43_TX_HT {
        control = B43_TXH_PHY1_BW_40 as u16;
    } else if r.bw != 0 && r.enc == B43_TX_OFDM {
        control = B43_TXH_PHY1_BW_40DUP as u16;
    } else if dev.conf.chandef.chan.center_freq as u32 > dev.conf.chandef.center_freq1 {
        control = B43_TXH_PHY1_BW_20U as u16;
    } else {
        control = B43_TXH_PHY1_BW_20 as u16;
    }

    match r.enc {
        B43_TX_CCK => {
            if dev.phy.r#type as u32 == B43_PHYTYPE_LP {
                control |= b43_cck_rate_idx(r.rate) as u16;
            } else if dev.phy.r#type as u32 == B43_PHYTYPE_LCN {
                control |= field_prep(B43_TXH_PHY1_MODUL, b43_cck_rate_idx(r.rate)) as u16;
            }
            control
        }
        B43_TX_OFDM => control | tx_rate_ofdm(r).phy_ctl1 | B43_TXH_PHY1_MODE_SISO as u16,
        _ => {
            control |= tx_rate_ofdm(r).phy_ctl1;
            if r.nss > 1 {
                return control
                    | B43_TXH_PHY1_MODE_SDM as u16
                    | field_prep(B43_TXH_PHY1_NSS, (r.nss - 1) as u32) as u16;
            }
            if r.stbc {
                return control | B43_TXH_PHY1_MODE_STBC as u16;
            }
            if dev.txchain.count_ones() == 1 {
                return control | B43_TXH_PHY1_MODE_SISO as u16;
            }
            control | B43_TXH_PHY1_MODE_CDD as u16
        }
    }
}

/// C: xmit.c:700 — PHY control word 1 of a legacy rate the microcode sends.
pub fn b43_legacy_phy_ctl1(dev: &mut Dev, rate: u8) -> u16 {
    let mut r = TxRate::default();

    b43_tx_rate_legacy(&mut r, rate, false);
    b43_generate_tx_phy_ctl1(dev, &r)
}

/// C: xmit.c:749 — index of a legacy rate in PHY TX control word 2.
pub fn b43_txhdr_ac_rate_idx(rate: u8) -> u16 {
    if b43_is_cck_rate(rate as i32) {
        return b43_cck_rate_idx(rate) as u16;
    }
    b43_ofdm_rate_index(rate) as u16
}

/// C: xmit.c:817 — word 0's core mask of a rate class.
pub fn b43_txhdr_ac_cores(ac: &PhyAc, class: PhyAcTxcore) -> u16 {
    let txcore = ac.txcore.get(class as usize).copied().unwrap_or(0);
    let cores: u64 = if txcore != 0 { txcore as u64 } else { ac.coremask };

    field_prep(B43_TXH_AC_PHY0_CORES, cores as u32) as u16
}

/// C: xmit.c:828 — word 1's subband: the primary 20 MHz within `bw`.
pub fn b43_txhdr_ac_subband(ac: &PhyAc, bw: u32) -> u16 {
    b43_phy_ac_chanspec_sb(ac.chanspec).checked_shr(bw).unwrap_or(0)
}

/// C: xmit.c:838 — the rates on one stream, under thermal throttling.
pub fn b43_txhdr_ac_one_stream(rates: &mut [Ieee80211TxRate]) {
    let mut i = 0;

    while i < IEEE80211_TX_MAX_RATES && i < rates.len() && rates[i].idx >= 0 {
        let r = &mut rates[i];
        // ieee80211_rate_get_vht_mcs()
        let mcs = (r.idx & 0xF) as u8;

        if r.flags & IEEE80211_TX_RC_VHT_MCS != 0 {
            // ieee80211_rate_set_vht(r, mcs, 1)
            let nss: u8 = 1;
            warn_on(mcs & !0xF != 0);
            warn_on((nss - 1) & !0x7 != 0);
            r.idx = (((nss - 1) << 4) | mcs) as i8;
        } else if r.flags & IEEE80211_TX_RC_MCS != 0 {
            r.idx %= 8;
        }
        i += 1;
    }
}

/// C: xmit.c:854 — one legacy rate block on the primary 20 MHz.
pub fn b43_txhdr_ac_legacy(ac: &PhyAc, r: &mut TxhdrAcRate, rate: u8, short_preamble: bool, len: u32) {
    let ofdm = b43_is_ofdm_rate(rate as i32);
    let mut phy0: u16;

    phy0 = if ofdm { B43_TXH_PHY_ENC_OFDM as u16 } else { B43_TXH_PHY_ENC_CCK as u16 };
    phy0 |= B43_TXH_AC_PHY0_NON_SOUNDING as u16;
    phy0 |= b43_txhdr_ac_cores(ac, if ofdm { B43_PHY_AC_TXCORE_OFDM } else { B43_PHY_AC_TXCORE_CCK });
    if short_preamble {
        phy0 |= B43_TXH_AC_PHY0_SHORT_PREAMBLE as u16;
    }
    r.phy_ctl[0] = phy0;
    let po: u16 = if ofdm {
        ac.rate_po_ofdm.get(b43_txhdr_ac_rate_idx(rate) as usize).copied().unwrap_or(0)
    } else {
        ac.rate_po_cck
    };
    r.phy_ctl[1] = (po & B43_TXH_AC_PHY1_TXPWR_OFFSET as u16) | b43_txhdr_ac_subband(ac, 0);
    r.phy_ctl[2] = b43_txhdr_ac_rate_idx(rate);
    b43_generate_plcp_hdr6(&mut r.plcp, len as u16, rate);
    r.tx_rate = rate as u16;
}

/// `ac->rate_po_vht[bw][mcs]`
fn rate_po_vht(ac: &PhyAc, bw: usize, mcs: usize) -> u16 {
    ac.rate_po_vht.get(bw).and_then(|row| row.get(mcs)).copied().unwrap_or(0)
}

/// `b43_txhdr_ac_ht`: one HT rate block.
fn b43_txhdr_ac_ht(ac: &PhyAc, r: &mut TxhdrAcRate, t: &TxRate, len: u32) {
    let bw = t.bw as u32;
    let mcs = t.rate;
    let sgi = t.sgi;
    let ri = RateInfo {
        flags: RATE_INFO_FLAGS_MCS | if sgi { RATE_INFO_FLAGS_SHORT_GI } else { 0 },
        mcs,
        nss: 0,
        bw: if bw != 0 { RATE_INFO_BW_40 } else { RATE_INFO_BW_20 },
    };
    let phy0: u16 = B43_TXH_PHY_ENC_HT as u16
        | B43_TXH_AC_PHY0_NON_SOUNDING as u16
        | b43_txhdr_ac_cores(ac, B43_PHY_AC_TXCORE_NSTS1 + mcs as u32 / 8)
        | field_prep(B43_TXH_AC_PHY0_BW, bw) as u16;

    r.phy_ctl[0] = phy0;
    r.phy_ctl[1] = (rate_po_vht(ac, bw as usize, (mcs % 8) as usize) & B43_TXH_AC_PHY1_TXPWR_OFFSET as u16)
        | b43_txhdr_ac_subband(ac, bw);
    r.phy_ctl[2] = mcs as u16;

    b43_tx_sig(t, len, false, &mut r.plcp.raw);
    r.tx_rate = (cfg80211_calculate_bitrate(&ri) / 5) as u16;
}

/// `b43_txhdr_ac_vht`: one VHT rate block.
fn b43_txhdr_ac_vht(ac: &PhyAc, r: &mut TxhdrAcRate, t: &TxRate) {
    static RATE_BW: [u8; 3] = [RATE_INFO_BW_20, RATE_INFO_BW_40, RATE_INFO_BW_80];
    let bw = t.bw as u32;
    let mcs = t.rate;
    let nss = t.nss;
    let sgi = t.sgi;
    let ri = RateInfo {
        flags: RATE_INFO_FLAGS_VHT_MCS | if sgi { RATE_INFO_FLAGS_SHORT_GI } else { 0 },
        mcs,
        nss,
        bw: RATE_BW.get(bw as usize).copied().unwrap_or(RATE_INFO_BW_20),
    };
    let phy1: u16 = rate_po_vht(ac, bw as usize, mcs as usize) & B43_TXH_AC_PHY1_TXPWR_OFFSET as u16;
    let phy0: u16 = B43_TXH_PHY_ENC_VHT as u16
        | B43_TXH_AC_PHY0_NON_SOUNDING as u16
        | b43_txhdr_ac_cores(ac, (B43_PHY_AC_TXCORE_NSTS1 + nss as u32).wrapping_sub(1))
        | field_prep(B43_TXH_AC_PHY0_BW, bw) as u16;

    r.phy_ctl[0] = phy0;
    r.phy_ctl[1] = phy1 | b43_txhdr_ac_subband(ac, bw);
    r.phy_ctl[2] = (mcs as u16 & B43_TXH_AC_PHY2_VHT_MCS as u16)
        | field_prep(B43_TXH_AC_PHY2_VHT_NSS, (nss as u32).wrapping_sub(1)) as u16;

    b43_tx_sig(t, 0, false, &mut r.plcp.raw);
    r.fbw_info = 0x0300;
    r.tx_rate = (cfg80211_calculate_bitrate(&ri) / 5) as u16;
}

/// C: xmit.c:1013 — one rate block from one of the frame's rates.
pub fn b43_txhdr_ac_block(ac: &PhyAc, r: &mut TxhdrAcRate, t: &TxRate, len: u32) {
    if t.enc == B43_TX_VHT {
        b43_txhdr_ac_vht(ac, r, t);
    } else if t.enc == B43_TX_HT {
        b43_txhdr_ac_ht(ac, r, t, len);
    } else {
        b43_txhdr_ac_legacy(ac, r, t.rate, t.short_preamble, len);
    }
}

/// `cfg80211_calculate_bitrate_ht()` (net/wireless/util.c), 100 kb/s units.
fn cfg80211_calculate_bitrate_ht(rate: &RateInfo) -> u32 {
    // the formula below does only work for MCS values smaller than 32
    if warn_on(rate.mcs >= 32) {
        return 0;
    }
    let modulation = (rate.mcs & 7) as i32;
    let streams = ((rate.mcs >> 3) + 1) as i32;
    let mut bitrate: i32 = if rate.bw == RATE_INFO_BW_40 { 13500000 } else { 6500000 };

    if modulation < 4 {
        bitrate *= modulation + 1;
    } else if modulation == 4 {
        bitrate *= modulation + 2;
    } else {
        bitrate *= modulation + 3;
    }
    bitrate *= streams;
    if rate.flags & RATE_INFO_FLAGS_SHORT_GI != 0 {
        bitrate = (bitrate / 9) * 10;
    }
    // do NOT round down here
    ((bitrate + 50000) / 100000) as u32
}

/// `cfg80211_calculate_bitrate_vht()` (net/wireless/util.c), 100 kb/s units.
fn cfg80211_calculate_bitrate_vht(rate: &RateInfo) -> u32 {
    static BASE: [[u32; 12]; 4] = [
        [
            6500000, 13000000, 19500000, 26000000, 39000000, 52000000, 58500000, 65000000, 78000000,
            // not in the spec, but some devices use this:
            86700000, 97500000, 108300000,
        ],
        [
            13500000, 27000000, 40500000, 54000000, 81000000, 108000000, 121500000, 135000000, 162000000,
            180000000, 202500000, 225000000,
        ],
        [
            29300000, 58500000, 87800000, 117000000, 175500000, 234000000, 263300000, 292500000, 351000000,
            390000000, 438800000, 487500000,
        ],
        [
            58500000, 117000000, 175500000, 234000000, 351000000, 468000000, 526500000, 585000000, 702000000,
            780000000, 877500000, 975000000,
        ],
    ];
    let idx: usize;

    if rate.mcs > 11 {
        warn_on(true);
        return 0;
    }
    match rate.bw {
        RATE_INFO_BW_160 => idx = 3,
        RATE_INFO_BW_80 => idx = 2,
        RATE_INFO_BW_40 => idx = 1,
        RATE_INFO_BW_20 => idx = 0,
        _ => {
            warn_on(true);
            return 0;
        }
    }
    let mut bitrate: u32 = BASE[idx][rate.mcs as usize];
    bitrate = bitrate.wrapping_mul(rate.nss as u32);
    if rate.flags & RATE_INFO_FLAGS_SHORT_GI != 0 {
        bitrate = (bitrate / 9).wrapping_mul(10);
    }
    // do NOT round down here
    bitrate.wrapping_add(50000) / 100000
}

/// `cfg80211_calculate_bitrate()` for the HT and VHT rates the AC header
/// carries; other kinds give `rate->legacy`, 0 here.
pub fn cfg80211_calculate_bitrate(rate: &RateInfo) -> u32 {
    if rate.flags & RATE_INFO_FLAGS_MCS != 0 {
        return cfg80211_calculate_bitrate_ht(rate);
    }
    if rate.flags & RATE_INFO_FLAGS_VHT_MCS != 0 {
        return cfg80211_calculate_bitrate_vht(rate);
    }
    0
}

// ---------------------------------------------------------------------------
// Frame paths
// ---------------------------------------------------------------------------

const B43_TXST_SUPP_NONE: u8 = 0;
const B43_TXST_SUPP_PMQ: u8 = 1;
const B43_TXST_SUPP_FLUSH: u8 = 2;

/// `B43_RATE_TO_BASE100KBPS(rate)`
const fn rate_ent(id: u32, flags: u32) -> Rate {
    Rate { bitrate: (id * 5) as u16, hw_value: id as u16, flags }
}
/// `IEEE80211_RATE_SHORT_PREAMBLE`
pub const IEEE80211_RATE_SHORT_PREAMBLE: u32 = 1 << 0;

/// `__b43_ratetable`: `b43_g_ratetable` is all of it, `b43_a_ratetable`
/// from the fifth entry on.
pub static B43_RATETABLE: [Rate; 12] = [
    rate_ent(B43_CCK_RATE_1MB, 0),
    rate_ent(B43_CCK_RATE_2MB, IEEE80211_RATE_SHORT_PREAMBLE),
    rate_ent(B43_CCK_RATE_5MB, IEEE80211_RATE_SHORT_PREAMBLE),
    rate_ent(B43_CCK_RATE_11MB, IEEE80211_RATE_SHORT_PREAMBLE),
    rate_ent(B43_OFDM_RATE_6MB, 0),
    rate_ent(B43_OFDM_RATE_9MB, 0),
    rate_ent(B43_OFDM_RATE_12MB, 0),
    rate_ent(B43_OFDM_RATE_18MB, 0),
    rate_ent(B43_OFDM_RATE_24MB, 0),
    rate_ent(B43_OFDM_RATE_36MB, 0),
    rate_ent(B43_OFDM_RATE_48MB, 0),
    rate_ent(B43_OFDM_RATE_54MB, 0),
];

/// The legacy rates of a band, as `wiphy->bands[band]->bitrates`.
pub fn b43_band_rates(band: Nl80211Band) -> &'static [Rate] {
    if band == NL80211_BAND_2GHZ {
        &B43_RATETABLE[..]
    } else {
        &B43_RATETABLE[4..]
    }
}

// ---------------------------------------------------------------------------
// ieee80211.h helpers on a frame's bytes
// ---------------------------------------------------------------------------

pub fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

const IEEE80211_FCTL_FTYPE: u16 = 0x000c;
const IEEE80211_FCTL_STYPE: u16 = 0x00f0;
const IEEE80211_FCTL_TODS: u16 = 0x0100;
const IEEE80211_FCTL_FROMDS: u16 = 0x0200;
const IEEE80211_FCTL_ORDER: u16 = 0x8000;
const IEEE80211_FTYPE_MGMT: u16 = 0x0000;
const IEEE80211_FTYPE_CTL: u16 = 0x0004;
const IEEE80211_FTYPE_DATA: u16 = 0x0008;
const IEEE80211_STYPE_BEACON: u16 = 0x0080;
const IEEE80211_STYPE_QOS_DATA: u16 = 0x0080;
const IEEE80211_STYPE_QOS_NULLFUNC: u16 = 0x00c0;
const IEEE80211_STYPE_CTS: u16 = 0x00c0;
const IEEE80211_STYPE_ACK: u16 = 0x00d0;

pub fn ieee80211_is_data_qos(fc: u16) -> bool {
    fc & (IEEE80211_FCTL_FTYPE | IEEE80211_STYPE_QOS_DATA) == (IEEE80211_FTYPE_DATA | IEEE80211_STYPE_QOS_DATA)
}
pub fn ieee80211_is_qos_nullfunc(fc: u16) -> bool {
    fc & (IEEE80211_FCTL_FTYPE | IEEE80211_FCTL_STYPE) == (IEEE80211_FTYPE_DATA | IEEE80211_STYPE_QOS_NULLFUNC)
}
pub fn ieee80211_is_beacon(fc: u16) -> bool {
    fc & (IEEE80211_FCTL_FTYPE | IEEE80211_FCTL_STYPE) == (IEEE80211_FTYPE_MGMT | IEEE80211_STYPE_BEACON)
}
pub fn ieee80211_is_ctl(fc: u16) -> bool {
    fc & IEEE80211_FCTL_FTYPE == IEEE80211_FTYPE_CTL
}
pub fn ieee80211_is_data(fc: u16) -> bool {
    fc & IEEE80211_FCTL_FTYPE == IEEE80211_FTYPE_DATA
}
fn ieee80211_has_a4(fc: u16) -> bool {
    fc & (IEEE80211_FCTL_TODS | IEEE80211_FCTL_FROMDS) == (IEEE80211_FCTL_TODS | IEEE80211_FCTL_FROMDS)
}
fn ieee80211_has_order(fc: u16) -> bool {
    fc & IEEE80211_FCTL_ORDER != 0
}

/// `ieee80211_hdrlen()`
pub fn ieee80211_hdrlen(fc: u16) -> u32 {
    let mut hdrlen = 24;
    if ieee80211_is_ctl(fc) {
        // cts/ack: 10, the other control frames 16
        let st = fc & IEEE80211_FCTL_STYPE;
        return if st == IEEE80211_STYPE_CTS || st == IEEE80211_STYPE_ACK { 10 } else { 16 };
    }
    if ieee80211_is_data(fc) {
        if ieee80211_has_a4(fc) {
            hdrlen = 30;
        }
        if ieee80211_is_data_qos(fc) {
            hdrlen += 2;
            if ieee80211_has_order(fc) {
                hdrlen += 4;
            }
        }
    }
    hdrlen
}

/// `ieee80211_get_tid()` of a QoS data frame.
pub fn ieee80211_get_tid(frame: &[u8]) -> u8 {
    let fc = le16(frame, 0);
    let off = if ieee80211_has_a4(fc) { 30 } else { 24 };
    frame.get(off).copied().unwrap_or(0) & 0x0f
}

// ---------------------------------------------------------------------------
// TX descriptor
// ---------------------------------------------------------------------------

/// `size_t b43_txhdr_size(dev)`
pub fn b43_txhdr_size(dev: &Dev) -> usize {
    dev.fw_layout.hdr.tx_len as usize
}

/// `struct b43_txhdr_ac`, fields in CPU order; `write_to()` lays it out.
#[derive(Clone, Copy, Default, Debug)]
pub struct TxhdrAc {
    pub toe: [u8; 4],
    pub tso_info: u16,
    pub mac_ctl_lo: u16,
    pub mac_ctl_hi: u16,
    pub chanspec: u16,
    pub iv_offset: u8,
    pub pkt_cache_len: u8,
    pub frame_len: u16,
    pub cookie: u16,
    pub seq: u16,
    pub tstamp: u16,
    pub tx_status: u16,
    pub rate: [TxhdrAcRate; 4],
    pub cipher_bss: u8,
    pub key_idx: u8,
    pub mpdu_max: u8,
    pub mpdu_max_fb: u8,
    pub ampdu_dur: u16,
    pub ba_win: u8,
    pub max_agg_len: u8,
    pub tkip_p1k: [u8; 10],
    pub tsc_pn: [u8; 6],
}

impl TxhdrAc {
    /// The 128 little-endian bytes the microcode reads.
    pub fn write_to(&self, b: &mut [u8]) {
        fn w16(b: &mut [u8], o: usize, v: u16) {
            b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        }
        b[0..4].copy_from_slice(&self.toe);
        w16(b, 4, self.tso_info);
        w16(b, 6, self.mac_ctl_lo);
        w16(b, 8, self.mac_ctl_hi);
        w16(b, 10, self.chanspec);
        b[12] = self.iv_offset;
        b[13] = self.pkt_cache_len;
        w16(b, 14, self.frame_len);
        w16(b, 16, self.cookie);
        w16(b, 18, self.seq);
        w16(b, 20, self.tstamp);
        w16(b, 22, self.tx_status);
        for (i, r) in self.rate.iter().enumerate() {
            let o = 24 + i * 20;
            w16(b, o, r.phy_ctl[0]);
            w16(b, o + 2, r.phy_ctl[1]);
            w16(b, o + 4, r.phy_ctl[2]);
            b[o + 6..o + 12].copy_from_slice(&r.plcp.raw);
            w16(b, o + 12, r.fbw_info);
            w16(b, o + 14, r.tx_rate);
            w16(b, o + 16, r.rts_cts_ctl);
            w16(b, o + 18, r.bfm0);
        }
        b[104] = self.cipher_bss;
        b[105] = self.key_idx;
        b[106] = self.mpdu_max;
        b[107] = self.mpdu_max_fb;
        w16(b, 108, self.ampdu_dur);
        b[110] = self.ba_win;
        b[111] = self.max_agg_len;
        b[112..122].copy_from_slice(&self.tkip_p1k);
        b[122..128].copy_from_slice(&self.tsc_pn);
    }
}

/// `struct b43_txhdr_ctl`
#[derive(Clone, Copy, Default)]
struct TxhdrCtl {
    ack: bool,
    hwseq: bool,
    first_frag: bool,
    long_frame: bool,
    cts: bool,
    rts: bool,
    rts_rate: u8,
}

/// C: xmit.c:771
fn b43_txhdr_ctl_get(dev: &Dev, fc: u16, info: &mut TxInfo) -> TxhdrCtl {
    let mut c = TxhdrCtl::default();
    let rates = &mut info.rates;
    c.ack = info.flags & IEEE80211_TX_CTL_NO_ACK == 0;
    c.hwseq = info.flags & IEEE80211_TX_CTL_ASSIGN_SEQ != 0 || ieee80211_is_qos_nullfunc(fc);
    c.first_frag = info.flags & IEEE80211_TX_CTL_FIRST_FRAGMENT != 0;
    c.long_frame = rates[0].flags & IEEE80211_TX_RC_USE_RTS_CTS != 0
        || rates[0].count <= dev.conf.long_frame_max_tx_count;
    rates[0].count = if c.long_frame { B43_LONG_FALLBACK_LIMIT } else { B43_SHORT_FALLBACK_LIMIT } as u8;
    c.cts = rates[0].flags & IEEE80211_TX_RC_USE_CTS_PROTECT != 0;
    c.rts = !c.cts && rates[0].flags & IEEE80211_TX_RC_USE_RTS_CTS != 0;
    c.rts_rate = B43_CCK_RATE_1MB as u8;
    if c.rts || c.cts {
        if let Some(r) = info.rts_cts_rate {
            c.rts_rate = r as u8;
        }
    }
    c
}

/// `ieee80211_rate_get_vht_mcs()`
pub fn ieee80211_rate_get_vht_mcs(t: &Ieee80211TxRate) -> u8 {
    t.idx as u8 & 0xF
}

/// `ieee80211_rate_get_vht_nss()`
pub fn ieee80211_rate_get_vht_nss(t: &Ieee80211TxRate) -> u8 {
    ((t.idx as u8) >> 4) + 1
}

/// `ieee80211_rate_set_vht()`
pub fn ieee80211_rate_set_vht(t: &mut Ieee80211TxRate, mcs: u8, nss: u8) {
    warn_on(mcs & !0xF != 0);
    warn_on(nss.wrapping_sub(1) & !0x7 != 0);
    t.idx = ((nss.wrapping_sub(1) << 4) | mcs) as i8;
}

/// The band of `info`, if registered (`dev->wl->hw->wiphy->bands[band]`).
fn b43_tx_band(dev: &Dev, band: Nl80211Band) -> Option<&BandCap> {
    dev.band_cap.get(band as usize).filter(|b| b.present)
}

/// C: xmit.c:240 — whether `t` is an HT MCS on the streams of the band's TX
/// MCS set.
fn b43_tx_ht_ok(band: &BandCap, t: &Ieee80211TxRate) -> bool {
    let mcs = &band.ht_cap;
    let nss = t.idx as u32 / 8 + 1;

    if mcs.tx_params & IEEE80211_HT_MCS_TX_DEFINED == 0 || t.idx > 31 {
        return false;
    }
    if mcs.tx_params & IEEE80211_HT_MCS_TX_RX_DIFF != 0
        && nss > field_get(IEEE80211_HT_MCS_TX_MAX_STREAMS_MASK as u32, mcs.tx_params as u32) + 1
    {
        return false;
    }
    mcs.rx_mask[t.idx as usize / 8] & (1 << (t.idx % 8)) != 0
}

/// C: xmit.c:261 — whether `t` is a VHT MCS 0-9 at 20, 40 or 80 MHz on a
/// stream count the band's TX map has.
fn b43_tx_vht_ok(band: &BandCap, t: &Ieee80211TxRate) -> bool {
    let nss = ieee80211_rate_get_vht_nss(t) as u32;

    if !band.vht_cap.vht_supported {
        return false;
    }
    let map = band.vht_cap.tx_mcs_map;
    (map >> (2 * (nss - 1))) & 3 != IEEE80211_VHT_MCS_NOT_SUPPORTED
        && ieee80211_rate_get_vht_mcs(t) <= 9
        && t.flags & IEEE80211_TX_RC_160_MHZ_WIDTH == 0
}

/// C: xmit.c:277 — the width mac80211 asks for, as `TxRate::bw`.
fn b43_tx_rate_bw(t: &Ieee80211TxRate) -> u8 {
    if t.flags & IEEE80211_TX_RC_80_MHZ_WIDTH != 0 {
        return 2;
    }
    if t.flags & IEEE80211_TX_RC_40_MHZ_WIDTH != 0 {
        return 1;
    }
    0
}

/// C: xmit.c:287 — the channel's width, as `TxRate::bw`.
fn b43_tx_chan_bw(dev: &Dev) -> u8 {
    match dev.conf.chandef.width {
        NL80211_CHAN_WIDTH_40 => 1,
        NL80211_CHAN_WIDTH_80 => 2,
        _ => 0,
    }
}

/// C: xmit.c:304 — `t` of `info` as the device sends it; false when the
/// header cannot carry it.
fn b43_tx_rate_get(dev: &Dev, info: &TxInfo, t: &Ieee80211TxRate, r: &mut TxRate) -> bool {
    let fh = dev.fw_layout.hdr;
    let Some(band) = b43_tx_band(dev, info.band) else {
        return false;
    };

    if t.idx < 0 {
        return false;
    }
    if t.flags & (IEEE80211_TX_RC_MCS | IEEE80211_TX_RC_VHT_MCS) == 0 {
        let rates = b43_band_rates(info.band);
        if t.idx as usize >= rates.len() {
            return false;
        }
        b43_tx_rate_legacy(r, rates[t.idx as usize].hw_value as u8, t.flags & IEEE80211_TX_RC_USE_SHORT_PREAMBLE != 0);
        return true;
    }

    *r = TxRate::default();
    r.bw = core::cmp::min(b43_tx_rate_bw(t), b43_tx_chan_bw(dev));
    if t.flags & IEEE80211_TX_RC_VHT_MCS != 0 {
        if !b43_tx_vht_ok(band, t) {
            return false;
        }
        r.enc = B43_TX_VHT;
        r.rate = ieee80211_rate_get_vht_mcs(t);
        r.nss = ieee80211_rate_get_vht_nss(t);
        // VHT-MCS table exceptions for the AC PHY's 1-3 streams. The
        // channel or thermal throttling can narrow a valid rate.
        if (r.bw == 0 && r.nss <= 2 && r.rate == 9) || (r.bw == 2 && r.nss == 3 && r.rate == 6) {
            r.rate -= 1;
        }
        r.ofdm = b43_mcs_ofdm_rate(r.rate);
    } else {
        if !b43_tx_ht_ok(band, t) {
            return false;
        }
        r.enc = B43_TX_HT;
        r.rate = t.idx as u8;
        r.nss = t.idx as u8 / 8 + 1;
        r.ofdm = b43_mcs_ofdm_rate(t.idx as u8 % 8);
    }
    r.sgi = t.flags & IEEE80211_TX_RC_SHORT_GI != 0;
    // The AC header has no STBC (b43_ac_hdr_784's tx_stbc).
    r.stbc = false;
    r.ldpc = fh.tx_ldpc && info.flags & IEEE80211_TX_CTL_LDPC != 0;
    true
}

/// C: xmit.c:388 — whether the TX header can carry the frame's rates.
pub fn b43_tx_rates_ok(dev: &Dev, info: &TxInfo) -> bool {
    let mut r = TxRate::default();

    if !b43_tx_rate_get(dev, info, &info.rates[0], &mut r) {
        return false;
    }
    dev.fw_layout.hdr.tx_rates_cut || info.rates[1].idx < 0 || b43_tx_rate_get(dev, info, &info.rates[1], &mut r)
}

/// C: xmit.c:495 — the legacy rate an MCS's response goes at, or a legacy
/// rate's own.
fn b43_tx_ref_rate(r: &TxRate) -> u8 {
    if r.enc == B43_TX_HT || r.enc == B43_TX_VHT {
        r.ofdm.map_or(r.rate, |o| o.legacy)
    } else {
        r.rate
    }
}

/// `ieee80211_frame_duration()` (net/mac80211/util.c): the airtime of `len`
/// bytes and an FCS at `rate` (100 kb/s) and SIFS, in us.
pub fn ieee80211_frame_duration(band: Nl80211Band, len: u32, rate: u32, erp: bool, short_preamble: bool) -> u32 {
    if band == NL80211_BAND_5GHZ || erp {
        // OFDM: SIFS and signal extension, the preamble, the SIGNAL and
        // the symbols.
        16 + 16 + 4 + 4 * div_round_up((16 + 8 * (len + 4) + 6) * 10, 4 * rate)
    } else {
        // DSSS: SIFS, the preamble and PLCP header, the data.
        10 + if short_preamble { 72 + 24 } else { 144 + 48 } + div_round_up(8 * (len + 4) * 10, rate)
    }
}

/// C: xmit.c:974 — the Duration of a unicast frame sent at an MCS: SIFS
/// and the ACK at the highest basic rate not above the MCS's non-HT
/// reference rate `ref_rate`.
// glue: ieee80211_generic_frame_duration() takes ERP timing for the rates
// cfg80211 marks IEEE80211_RATE_ERP_G, the 2.4 GHz OFDM ones, in a BSS that
// operates in 11g mode, which a BSS that sends an MCS does.
fn b43_txhdr_ac_mcs_duration(dev: &Dev, frame: &mut [u8], info: &TxInfo, ref_rate: u8) {
    let fc = le16(frame, 0);
    let sband = b43_band_rates(info.band);

    if !info.vif
        || b43_tx_band(dev, info.band).is_none()
        || sband.is_empty()
        || ieee80211_is_ctl(fc)
        || fc & IEEE80211_FCTL_MOREFRAGS != 0
        || frame[4] & 0x01 != 0
        || info.flags & IEEE80211_TX_CTL_NO_ACK != 0
    {
        return;
    }

    let mut ack: Option<&Rate> = None;
    for (i, rate) in sband.iter().enumerate() {
        if dev.vif.basic_rates & (1 << i) == 0 || rate.bitrate as u32 > ref_rate as u32 * 5 {
            continue;
        }
        if ack.map_or(true, |a| rate.bitrate > a.bitrate) {
            ack = Some(rate);
        }
    }
    let ack = ack.unwrap_or(&sband[0]);

    let mut dur: u32 = if info.band == NL80211_BAND_5GHZ { 16 } else { 10 };
    let erp = b43_is_ofdm_rate(ack.hw_value as i32);
    dur += ieee80211_frame_duration(info.band, 10 + FCS_LEN, ack.bitrate as u32, erp, dev.vif.use_short_preamble);
    frame[2..4].copy_from_slice(&(dur as u16).to_le_bytes());
}

/// C: xmit.c:1099 — the aggregation fields of an MPDU of a block ack
/// session; false outside one.
fn b43_txhdr_ac_ampdu(dev: &Dev, txhdr: &mut TxhdrAc, info: &TxInfo, frame: &[u8]) -> bool {
    let fc = le16(frame, 0);
    let (mut win, mut exp, mut density) = (0u32, 0u32, 0u32);

    if !info.vif || !ieee80211_is_data_qos(fc) {
        return false;
    }
    if let Some(sta) = b43_sta_find(dev, &frame[4..10]) {
        win = sta.ampdu_win[ieee80211_get_tid(frame) as usize] as u32;
        exp = sta.ampdu_exp as u32;
        density = sta.ampdu_density as u32;
    }
    if win == 0 {
        return false;
    }

    txhdr.mpdu_max = core::cmp::min(win, 32) as u8;
    txhdr.mpdu_max_fb = txhdr.mpdu_max;
    density = core::cmp::max(density, IEEE80211_HT_MPDU_DENSITY_8 as u32);
    txhdr.ampdu_dur = (field_prep(B43_TXH_AC_AMPDU_MAX_DUR, 0x152) | (density & B43_TXH_AC_AMPDU_DENSITY)) as u16;
    txhdr.ba_win = (win - 1) as u8;
    txhdr.max_agg_len = (IEEE80211_HT_MAX_AMPDU_FACTOR as u32 + exp) as u8;
    true
}

/// C: xmit.c:1157. `frame` is the 802.11 frame without FCS, whose
/// Duration an MCS's sets; `info.rates` are updated as mac80211's are (the
/// glue writes them back).
pub fn b43_generate_txhdr_ac(dev: &mut Dev, txhdr: &mut TxhdrAc, frame: &mut [u8], info: &mut TxInfo, cookie: u16) -> i32 {
    // A control frame (a BlockAckReq: 20 bytes) has no sequence control.
    if frame.len() < 10 {
        return -EINVAL;
    }
    let fc = le16(frame, 0);
    let mut len = frame.len() as u32 + FCS_LEN;
    let c = b43_txhdr_ctl_get(dev, fc, info);
    if info.hw_key {
        len += info.icv_len as u32;
    }
    if dev.phy.ac.thermal_throttled {
        b43_txhdr_ac_one_stream(&mut info.rates);
    }
    let mut t = [TxRate::default(); B43_TXH_AC_RATES as usize];
    let r0 = info.rates[0];
    if !b43_tx_rate_get(dev, info, &r0, &mut t[0]) {
        return -EINVAL;
    }
    let mut n = 1;
    while n < B43_TXH_AC_RATES as usize {
        let rn = info.rates[n];
        if rn.count == 0 || !b43_tx_rate_get(dev, info, &rn, &mut t[n]) || (t[0].enc == B43_TX_VHT && t[n].enc != B43_TX_VHT) {
            break;
        }
        n += 1;
    }
    for i in n..IEEE80211_TX_MAX_RATES {
        info.rates[i].idx = -1;
    }
    *txhdr = TxhdrAc::default();
    txhdr.toe[0] = 0x02;
    txhdr.toe[2] = 0x02;
    let (mut mac_lo, mut mac_hi, mut rts) = (0u16, 0u16, 0u16);
    if c.ack {
        mac_lo |= B43_TXH_AC_MAC_IACK as u16;
    }
    if c.hwseq {
        mac_lo |= B43_TXH_AC_MAC_ASEQ as u16;
    }
    if c.first_frag {
        mac_lo |= B43_TXH_AC_MAC_STMSDU as u16;
    }
    if c.long_frame {
        mac_lo |= B43_TXH_AC_MAC_LFRM as u16;
    }
    if n == 1 {
        mac_hi |= B43_TXH_AC_MAC_FIX_RATE as u16;
    }
    // IEEE80211_TX_CTL_AMPDU stays only on an MPDU sent as one.
    if info.flags & IEEE80211_TX_CTL_AMPDU != 0 && b43_txhdr_ac_ampdu(dev, txhdr, info, frame) {
        mac_lo |= B43_TXH_AC_MAC_AMPDU as u16;
    } else {
        info.flags &= !IEEE80211_TX_CTL_AMPDU;
    }
    if t[0].enc == B43_TX_VHT && mac_lo & B43_TXH_AC_MAC_AMPDU as u16 == 0 {
        mac_hi |= B43_TXH_AC_MAC_SVHT as u16;
    }
    txhdr.mac_ctl_lo = mac_lo;
    txhdr.mac_ctl_hi = mac_hi;
    txhdr.chanspec = dev.phy.ac.chanspec;
    txhdr.iv_offset = ieee80211_hdrlen(fc) as u8;
    txhdr.frame_len = len as u16;
    if info.hw_key {
        let kidx = info.hw_key_idx;
        let algorithm = dev.key.get(kidx as usize).map_or(B43_SEC_ALGO_NONE, |k| k.algorithm);
        let cipher = b43_sec_algo_fw(dev, algorithm);

        txhdr.cipher_bss = field_prep(B43_TXH_AC_CIPHER, cipher as u32) as u8;
        txhdr.key_idx = b43_kidx_to_fw(dev, kidx);
    }
    txhdr.cookie = cookie;
    txhdr.seq = if frame.len() >= 24 { le16(frame, 22) } else { 0 };
    for i in 0..n {
        let ti = t[i];
        b43_txhdr_ac_block(&dev.phy.ac, &mut txhdr.rate[i], &ti, len);
        if ti.enc == B43_TX_VHT {
            // TX status uses the rate chain left in the frame.
            let r = &mut info.rates[i];
            ieee80211_rate_set_vht(r, ti.rate, ti.nss);
            if ti.bw < 2 {
                r.flags &= !IEEE80211_TX_RC_80_MHZ_WIDTH;
            }
            if ti.bw == 0 {
                r.flags &= !IEEE80211_TX_RC_40_MHZ_WIDTH;
            } else if ti.bw == 1 {
                r.flags |= IEEE80211_TX_RC_40_MHZ_WIDTH;
            }
        }
    }
    if t[0].enc == B43_TX_HT || t[0].enc == B43_TX_VHT {
        b43_txhdr_ac_mcs_duration(dev, frame, info, b43_tx_ref_rate(&t[n - 1]));
    }
    if c.rts || c.cts {
        rts |= if c.cts { B43_TXH_AC_RTS_USE_CTS } else { B43_TXH_AC_RTS_USE_RTS } as u16;
        let code = if !b43_is_cck_rate(c.rts_rate as i32) {
            rts |= B43_TXH_AC_RTS_FT_OFDM as u16;
            b43_plcp_get_ratecode_ofdm(c.rts_rate)
        } else {
            b43_plcp_get_ratecode_cck(c.rts_rate)
        };
        rts |= field_prep(B43_TXH_AC_RTS_RATE, code as u32) as u16;
    }
    for i in 0..n {
        txhdr.rate[i].rts_cts_ctl = rts;
    }
    txhdr.rate[n - 1].rts_cts_ctl |= B43_TXH_AC_RTS_LAST_RATE as u16;
    0
}

// ---------------------------------------------------------------------------
// RX
// ---------------------------------------------------------------------------

/// `RX_ENC_FLAG_STBC_SHIFT`
const RX_ENC_FLAG_STBC_SHIFT: u8 = 4;

/// C: xmit.c:1867 — the rate of an HT frame from its HT-SIG `p`: the MCS,
/// or -1 for the reserved MCS 77-127, which only a damaged HT-SIG gives.
fn b43_rx_rate_ht(p: &[u8; 6], status: &mut RxStatus) -> i32 {
    if p[0] & 0x7f > 76 {
        return -1;
    }

    status.encoding = RX_ENC_HT;
    if p[0] & 0x80 != 0 {
        status.bw = RATE_INFO_BW_40;
    }
    if p[3] & 0x80 != 0 {
        status.enc_flags |= RX_ENC_FLAG_SHORT_GI;
    }
    if p[3] & 0x40 != 0 {
        status.enc_flags |= RX_ENC_FLAG_LDPC;
    }
    status.enc_flags |= ((p[3] >> 4) & 0x3) << RX_ENC_FLAG_STBC_SHIFT;
    (p[0] & 0x7f) as i32
}

/// C: xmit.c:1883
fn b43_rx_rate_ac(plcp: &mut PlcpHdr6, phystat0: u16, rx_5ghz: bool, status: &mut RxStatus) -> i32 {
    let p = plcp.raw;

    match phystat0 as u32 & B43_RX_PHYST0_FTYPE {
        B43_RX_PHYST0_HT => b43_rx_rate_ht(&p, status),
        B43_RX_PHYST0_VHT => {
            // VHT-SIG-A1 and A2
            let a1 = u32::from_le_bytes([p[0], p[1], p[2], 0]);
            let a2 = u32::from_le_bytes([p[3], p[4], p[5], 0]);
            let mcs = ((a2 >> 4) & 0xf) as u8;
            if mcs > 9 {
                return -1;
            }
            status.encoding = RX_ENC_VHT;
            match a1 & 0x3 {
                1 => status.bw = RATE_INFO_BW_40,
                2 => status.bw = RATE_INFO_BW_80,
                3 => status.bw = RATE_INFO_BW_160,
                _ => {}
            }
            let mut nsts = (((a1 >> 10) & 0x7) + 1) as u8;
            if a1 & 0x8 != 0 {
                status.enc_flags |= 1 << RX_ENC_FLAG_STBC_SHIFT;
                nsts /= 2;
            }
            status.nss = core::cmp::max(nsts, 1);
            if a2 & 0x1 != 0 {
                status.enc_flags |= RX_ENC_FLAG_SHORT_GI;
            }
            if a2 & 0x4 != 0 {
                status.enc_flags |= RX_ENC_FLAG_LDPC;
            }
            mcs as i32
        }
        B43_RX_PHYST0_OFDM => b43_plcp_get_bitrate_idx_ofdm(plcp, rx_5ghz),
        _ => b43_plcp_get_bitrate_idx_cck(plcp),
    }
}

/// What `b43_rx_amsdu()` leaves to deliver.
enum RxAmsduStep {
    /// Nothing yet, or the A-MSDU was dropped.
    Pending,
    /// The piece, under the header in `dev.rx_amsdu.hdr`.
    Single,
    /// The whole A-MSDU in `dev.rx_amsdu.buf`, under `dev.rx_amsdu.hdr`.
    Complete,
}

/// C: xmit.c:1989, for the AC cores: an A-MSDU comes in pieces, each in a
/// buffer of its own with the A-MSDU bit and its place in the aggregation
/// type; put together they are the MPDU as it was sent, which goes on under
/// the first piece's receive header. A piece in error spoils it.
fn b43_rx_amsdu(dev: &mut Dev, rxhdr: &[u8], data: &[u8]) -> RxAmsduStep {
    let mut macstat = le32(rxhdr, 16);
    let ty = field_get(B43_RX_MAC_AGGTYPE, macstat);
    let err = B43_RX_MAC_FCSERR | B43_RX_MAC_DECERR;

    if ty == B43_RX_AGG_FIRST || ty == B43_RX_AGG_SINGLE {
        dev.rx_amsdu.active = false;
        dev.rx_amsdu.len = 0;
        dev.rx_amsdu.hdr[..rxhdr.len()].copy_from_slice(rxhdr);
        macstat &= !(B43_RX_MAC_AMSDU | B43_RX_MAC_AGGTYPE);
        dev.rx_amsdu.hdr[16..20].copy_from_slice(&macstat.to_le_bytes());
        if ty == B43_RX_AGG_SINGLE {
            return RxAmsduStep::Single;
        }
        if dev.rx_amsdu.buf.is_none() {
            match dev.bus.io.dma_alloc(B43_RX_AMSDU_MAX) {
                Some(m) => dev.rx_amsdu.buf = m,
                None => return RxAmsduStep::Pending,
            }
        }
        if data.len() > B43_RX_AMSDU_MAX {
            return RxAmsduStep::Pending;
        }
        let mut m = dev.rx_amsdu.buf;
        m.bytes_mut(0, data.len()).copy_from_slice(data);
        dev.rx_amsdu.len = data.len();
        dev.rx_amsdu.active = true;
        dev.rx_amsdu.err = 0;
        return RxAmsduStep::Pending;
    }

    if !dev.rx_amsdu.active {
        return RxAmsduStep::Pending;
    }
    dev.rx_amsdu.err |= macstat & err;
    let len = dev.rx_amsdu.len;
    if len + data.len() > B43_RX_AMSDU_MAX {
        hw_dbg!("RX: Dropping incomplete A-MSDU\n");
        dev.rx_amsdu.active = false;
        return RxAmsduStep::Pending;
    }
    let mut m = dev.rx_amsdu.buf;
    m.bytes_mut(len, data.len()).copy_from_slice(data);
    dev.rx_amsdu.len = len + data.len();
    if ty != B43_RX_AGG_LAST {
        return RxAmsduStep::Pending;
    }

    dev.rx_amsdu.active = false;
    let macstat = le32(&dev.rx_amsdu.hdr, 16) | dev.rx_amsdu.err;
    dev.rx_amsdu.hdr[16..20].copy_from_slice(&macstat.to_le_bytes());
    RxAmsduStep::Complete
}

/// C: xmit.c:2071 — the A-MSDU being put together goes, and its buffer.
pub fn b43_rx_amsdu_free(dev: &mut Dev) {
    dev.rx_amsdu.active = false;
    dev.rx_amsdu.len = 0;
    if !dev.rx_amsdu.buf.is_none() {
        let m = dev.rx_amsdu.buf;
        dev.bus.io.dma_free(m);
        dev.rx_amsdu.buf = DmaMem::NONE;
    }
}

/// C: xmit.c:2078. `buf` is the RX buffer: the microcode's RX header
/// (`frameoffset` bytes, `struct b43_rxhdr_fw4` first), then the PLCP
/// header, padding and the frame with its FCS.
pub fn b43_rx(dev: &mut Dev, buf: &[u8]) {
    let fo = dev.fw_layout.hdr.rx_frame_offset as usize;
    if buf.len() < fo {
        return;
    }
    let (rxhdr, data) = buf.split_at(fo);

    if dev.fw_layout.hdr.rx_amsdu && le32(rxhdr, 16) & B43_RX_MAC_AMSDU != 0 {
        match b43_rx_amsdu(dev, rxhdr, data) {
            RxAmsduStep::Pending => {}
            RxAmsduStep::Single => {
                let hdr = dev.rx_amsdu.hdr;
                b43_rx_frame(dev, &hdr[..fo], data);
            }
            RxAmsduStep::Complete => {
                let hdr = dev.rx_amsdu.hdr;
                let m = dev.rx_amsdu.buf;
                let len = dev.rx_amsdu.len;
                b43_rx_frame(dev, &hdr[..fo], m.bytes(0, len));
            }
        }
        return;
    }
    b43_rx_frame(dev, rxhdr, data);
}

/// The rest of b43_rx(): one MPDU under its receive header.
fn b43_rx_frame(dev: &mut Dev, rxhdr: &[u8], data: &[u8]) {
    let mut status = RxStatus::default();

    let phystat0 = le16(rxhdr, 4);
    let macstat = le32(rxhdr, 16);
    let mactime = le16(rxhdr, 20);
    let rx_5ghz = b43_current_band(dev) == NL80211_BAND_5GHZ;

    if macstat & B43_RX_MAC_FCSERR != 0 {
        status.flag |= RX_FLAG_FAILED_FCS_CRC;
    }
    if phystat0 as u32 & (B43_RX_PHYST0_PLCPHCF | B43_RX_PHYST0_PLCPFV) != 0 {
        status.flag |= RX_FLAG_FAILED_PLCP_CRC;
    }
    if phystat0 as u32 & B43_RX_PHYST0_SHORTPRMBL != 0 {
        status.enc_flags |= RX_ENC_FLAG_SHORTPRE;
    }
    if macstat & B43_RX_MAC_DECERR != 0 && macstat & B43_RX_MAC_DEC != 0 {
        return drop_frame(dev);
    }
    if macstat & B43_RX_MAC_AMSDU != 0 {
        return drop_frame(dev);
    }
    let padding = if macstat & B43_RX_MAC_PADDING != 0 { 2 } else { 0 };
    if data.len() < B43_DMA_RX_MIN_FRAME_LEN as usize + padding {
        hw_dbg!("RX: Packet size underrun\n");
        return drop_frame(dev);
    }
    let mut plcp = PlcpHdr6::default();
    plcp.raw.copy_from_slice(&data[padding..padding + 6]);
    let frame = &data[padding + 6..];
    let fc = le16(frame, 0);

    if macstat & B43_RX_MAC_DEC != 0 {
        // The microcode's key index is not the driver's.
        let keyidx = b43_kidx_to_raw(dev, field_get(B43_RX_MAC_KEYIDX, macstat) as u8) as usize;
        if warn_on(keyidx >= dev.key.len()) {
            return drop_frame(dev);
        }
        if dev.key[keyidx].algorithm != B43_SEC_ALGO_NONE {
            let wlhdr_len = ieee80211_hdrlen(fc) as usize;
            if frame.len() < wlhdr_len + 3 {
                hw_dbg!("RX: Packet size underrun (3)\n");
                return drop_frame(dev);
            }
            status.flag |= RX_FLAG_DECRYPTED;
        }
    }

    // The power of each core in dBm, bytes 9 and 10 of the header, -128 on
    // a core that did not receive.
    let pwr = [rxhdr[9] as i8, rxhdr[10] as i8];
    if pwr[0] == -128 && pwr[1] == -128 {
        status.flag |= RX_FLAG_NO_SIGNAL_VAL;
    } else if pwr[0] == -128 {
        status.signal = pwr[1];
    } else if pwr[1] == -128 {
        status.signal = pwr[0];
    } else {
        status.signal = core::cmp::max(pwr[0], pwr[1]);
    }

    let rate_idx = b43_rx_rate_ac(&mut plcp, phystat0, rx_5ghz, &mut status);
    if rate_idx == -1 && (dev.filter_flags & FIF_PLCPFAIL == 0 || status.flag & RX_FLAG_FAILED_PLCP_CRC == 0) {
        return drop_frame(dev);
    }
    status.rate_idx = rate_idx as u8;
    status.antenna = (phystat0 as u32 & B43_RX_PHYST0_ANT != 0) as u8;

    if ieee80211_is_beacon(fc) || dev.radiotap_enabled {
        let mut tsf = 0u64;
        b43_tsf_read(dev, &mut tsf);
        let low_mactime_now = tsf as u16;
        status.mactime = (tsf & !0xFFFF) + mactime as u64;
        if low_mactime_now <= mactime {
            status.mactime = status.mactime.wrapping_sub(0x10000);
        }
        status.flag |= RX_FLAG_MACTIME_START;
    }

    status.band = b43_current_band(dev);
    status.freq = dev.conf.chandef.chan.center_freq;
    dev.bus.io.rx_deliver(frame, &status);
}

fn drop_frame(dev: &mut Dev) {
    dev.rx_ht_valid = false;
}

/// C: xmit.c:2405 — a TX status whose cookie matches no queue, as the words
/// it came in.
pub fn b43_txstatus_dump(dev: &Dev, status: &Txstatus) {
    let w = status.raw;

    if !dev.fw_layout.hdr.txstatus_raw {
        return;
    }
    hw_warn!(
        "TX status {:08x} {:08x} {:08x} {:08x} / {:08x} {:08x} {:08x} {:08x}\n",
        w[0],
        w[1],
        w[2],
        w[3],
        w[4],
        w[5],
        w[6],
        w[7]
    );
}

// ---------------------------------------------------------------------------
// TX status
// ---------------------------------------------------------------------------

/// C: xmit.c:2417
pub fn b43_handle_txstatus(dev: &mut Dev, status: &Txstatus) {
    if status.for_ampdu != 0 {
        return;
    }
    if status.intermediate != 0 {
        return;
    }
    if dev.fw_layout.hdr.txstatus_raw
        && status.supp_reason != B43_TXST_SUPP_NONE
        && status.supp_reason != B43_TXST_SUPP_PMQ
        && status.supp_reason != B43_TXST_SUPP_FLUSH
    {
        hw_warn!(
            "TX suppressed: reason {}, cookie 0x{:04x}, status {:08x}\n",
            status.supp_reason,
            status.cookie,
            status.raw[0]
        );
    }
    if status.phy_stat != 0 {
        hw_warn!("PHY TX error 0x{:04x}, cookie 0x{:04x}, seq 0x{:04x}\n", status.phy_stat, status.cookie, status.seq);
    }
    b43_dma_handle_txstatus(dev, status);
    b43_phy_txpower_check(dev, 0);
}

/// C: xmit.c:2524
pub fn b43_fill_txstatus_report(_dev: &mut Dev, report: &mut TxInfo, status: &Txstatus) -> bool {
    let mut frame_success = true;
    // ieee80211_tx_info_clear_status()
    for r in report.rates.iter_mut() {
        r.count = 0;
    }
    report.ampdu_len = 0;
    report.ampdu_ack_len = 0;
    report.flags &= !(IEEE80211_TX_STAT_ACK | IEEE80211_TX_STAT_AMPDU | IEEE80211_TX_STAT_TX_FILTERED);
    if status.acked != 0 {
        report.flags |= IEEE80211_TX_STAT_ACK;
    } else if report.flags & IEEE80211_TX_CTL_NO_ACK == 0 {
        frame_success = false;
    }
    b43_fill_txstatus_rates_ac(report, status);
    frame_success
}

/// C: xmit.c:2468 — whether an MPDU of an A-MPDU status was acknowledged:
/// the block ack came and has its bit, counted from the first MPDU's
/// sequence number. `seq_ctrl` is the MPDU's.
pub fn b43_txstatus_mpdu_acked(status: &Txstatus, seq_ctrl: u16) -> bool {
    let sn = (seq_ctrl & 0xFFF0) >> 4;
    let off = sn.wrapping_sub(status.ba_ssn) & 0xFFF;

    status.acked != 0 && off < 64 && status.ba_bitmap & (1u64 << off) != 0
}

/// C: xmit.c:2495 — the attempts at each rate block; an A-MPDU's are its
/// MPDUs', divided among them, and its last MPDU carries the A-MPDU's
/// figures for rate control.
fn b43_fill_txstatus_rates_ac(report: &mut TxInfo, status: &Txstatus) {
    let mut mpdus: u32 = 1;
    let mut n = 0;

    if report.flags & IEEE80211_TX_CTL_AMPDU != 0 {
        mpdus = core::cmp::max(status.mpdus as u32, 1);
        if status.mpdu_index as u32 + 1 == mpdus {
            report.flags |= IEEE80211_TX_STAT_AMPDU;
            report.ampdu_len = mpdus as u8;
            report.ampdu_ack_len = if mpdus > 1 { mpdus.saturating_sub(status.mpdus_lost as u32) as u8 } else { status.acked };
        }
    }

    while n < 4 && report.rates[n].idx >= 0 {
        n += 1;
    }
    if n <= 1 {
        report.rates[0].count = div_round_up(status.frame_count as u32, mpdus) as u8;
        return;
    }
    for i in 0..n {
        report.rates[i].count = div_round_up(status.rate_tries[i] as u32, mpdus) as u8;
    }
}
