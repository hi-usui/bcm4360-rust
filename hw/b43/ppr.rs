// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `ppr.c`.


use super::*;

use core::cmp::{max, min};

/// `B43_PPR_G_CCK`: the group of the CCK rates.
const B43_PPR_G_CCK: u32 = 0;
/// `B43_PPR_G_OFDM(bw, mode)`
#[allow(non_snake_case)]
const fn B43_PPR_G_OFDM(bw: u32, mode: u32) -> u32 {
    1 + bw * B43_PPR_OFDM_MODES + mode
}
/// `B43_PPR_G_MCS(bw, mode)`
#[allow(non_snake_case)]
const fn B43_PPR_G_MCS(bw: u32, mode: u32) -> u32 {
    B43_PPR_G_OFDM(B43_PPR_BW_NUM, 0) + bw * B43_PPR_MODE_NUM + mode
}
/// `B43_PPR_GROUPS`
const B43_PPR_GROUPS: u32 = B43_PPR_G_MCS(B43_PPR_BW_NUM, 0);

/// `ppr_for_each_entry(ppr, g, i, n)`: `$i` runs over the `all` index of
/// every entry of every loaded group `$g`.
macro_rules! ppr_for_each_entry {
    ($ppr:expr, |$g:ident, $i:ident| $body:block) => {
        for $g in 0..B43_PPR_GROUPS {
            let mut n: u32 = 0;
            let mut $i: u32 = b43_ppr_group($ppr, $g, &mut n);
            while n != 0 {
                $body
                $i += 1;
                n -= 1;
            }
        }
    };
}

/// C: ppr.c:26
pub fn b43_ppr_group(ppr: &Ppr, g: u32, len: &mut u32) -> u32 {
    *len = 0;
    if ppr.loaded & (1 << g) == 0 {
        return 0;
    }
    if g == B43_PPR_G_CCK {
        *len = B43_PPR_CCK_RATES;
        return Ppr::cck_idx(0) as u32;
    }
    if g < B43_PPR_G_MCS(0, 0) {
        *len = B43_PPR_OFDM_RATES;
        return Ppr::ofdm_idx(0, 0, 0) as u32 + (g - B43_PPR_G_OFDM(0, 0)) * B43_PPR_OFDM_RATES;
    }
    *len = ppr.mcs_num as u32;
    Ppr::mcs_idx(0, 0, 0) as u32 + (g - B43_PPR_G_MCS(0, 0)) * B43_PPR_MCS_RATES
}

/// C: ppr.c:47
pub fn b43_ppr_group_bw(g: u32) -> i32 {
    if g == B43_PPR_G_CCK {
        return -1;
    }
    if g < B43_PPR_G_MCS(0, 0) {
        return ((g - B43_PPR_G_OFDM(0, 0)) / B43_PPR_OFDM_MODES) as i32;
    }
    ((g - B43_PPR_G_MCS(0, 0)) / B43_PPR_MODE_NUM) as i32
}

/// C: ppr.c:60
pub fn b43_ppr_clear(ppr: &mut Ppr) {
    *ppr = Ppr::zeroed();
}

/// C: ppr.c:69
pub fn b43_ppr_add(ppr: &mut Ppr, diff: i32) {
    ppr_for_each_entry!(ppr, |g, i| {
        ppr.all[i as usize] = clamp((ppr.all[i as usize] as i32).wrapping_add(diff), 0, 127) as u8;
    });
}

/// C: ppr.c:77
pub fn b43_ppr_apply_max(ppr: &mut Ppr, max: u8) {
    ppr_for_each_entry!(ppr, |g, i| {
        ppr.all[i as usize] = min(ppr.all[i as usize], max);
    });
}

/// C: ppr.c:85
pub fn b43_ppr_cap(rates: &mut [u8], n: u32, max: u8) {
    for i in 0..n as usize {
        rates[i] = min(rates[i], max);
    }
}

/// C: ppr.c:93
pub fn b43_ppr_cap_cck(ppr: &mut Ppr, max: u8) {
    let s = Ppr::cck_idx(0);
    b43_ppr_cap(&mut ppr.all[s..s + B43_PPR_CCK_RATES as usize], B43_PPR_CCK_RATES, max);
}

/// C: ppr.c:98
pub fn b43_ppr_cap_ofdm(ppr: &mut Ppr, bw: PprBw, mode: PprMode, max: u8) {
    let s = Ppr::ofdm_idx(bw as usize, mode as usize, 0);
    b43_ppr_cap(&mut ppr.all[s..s + B43_PPR_OFDM_RATES as usize], B43_PPR_OFDM_RATES, max);
}

/// C: ppr.c:104
pub fn b43_ppr_cap_mcs(ppr: &mut Ppr, bw: PprBw, mode: PprMode, max: u8) {
    let s = Ppr::mcs_idx(bw as usize, mode as usize, 0);
    b43_ppr_cap(&mut ppr.all[s..s + B43_PPR_MCS_RATES as usize], B43_PPR_MCS_RATES, max);
}

/// C: ppr.c:110
pub fn b43_ppr_apply_min(ppr: &mut Ppr, min: u8) {
    ppr_for_each_entry!(ppr, |g, i| {
        ppr.all[i as usize] = max(ppr.all[i as usize], min);
    });
}

/// C: ppr.c:118
pub fn b43_ppr_get_max(ppr: &Ppr) -> u8 {
    let mut res: u8 = 0;

    ppr_for_each_entry!(ppr, |g, i| {
        res = max(ppr.all[i as usize], res);
    });

    res
}

/// C: ppr.c:130 — the lowest power of the rates loaded, 0 for none.
pub fn b43_ppr_get_min(ppr: &Ppr) -> u8 {
    let mut res: u8 = u8::MAX;

    ppr_for_each_entry!(ppr, |g, i| {
        if ppr.all[i as usize] != 0 {
            res = min(ppr.all[i as usize], res);
        }
    });

    if res == u8::MAX { 0 } else { res }
}

/// C: ppr.c:142
pub fn b43_ppr_get_bw_max(ppr: &Ppr, bw: PprBw) -> u8 {
    let mut res: u8 = 0;

    ppr_for_each_entry!(ppr, |g, i| {
        if b43_ppr_group_bw(g) as u32 == bw {
            res = max(ppr.all[i as usize], res);
        }
    });

    res
}

/// C: ppr.c:154
pub fn b43_ppr_dist(ppr: &Ppr, target: u8, dist: &mut Ppr) {
    for i in 0..B43_PPR_ENTRIES as usize {
        dist.all[i] = max(target as i32 - ppr.all[i] as i32, 0) as u8;
    }
    dist.loaded = ppr.loaded;
    dist.mcs_num = ppr.mcs_num;
}

/// C: ppr.c:165 — the lowest power of the rates loaded of @bw, CCK left
/// out, 0 for none.
pub fn b43_ppr_get_bw_min(ppr: &Ppr, bw: PprBw) -> u8 {
    let mut res: u8 = u8::MAX;

    ppr_for_each_entry!(ppr, |g, i| {
        if b43_ppr_group_bw(g) as u32 == bw && ppr.all[i as usize] != 0 {
            res = min(ppr.all[i as usize], res);
        }
    });

    if res == u8::MAX { 0 } else { res }
}

/// C: ppr.c:177
pub fn b43_ppr_has_cck(ppr: &Ppr) -> bool {
    ppr.loaded & (1 << B43_PPR_G_CCK) != 0
}

/// C: ppr.c:182
pub fn b43_ppr_get_cck(ppr: &Ppr, rate: u32) -> u8 {
    if warn_on(rate >= B43_PPR_CCK_RATES) {
        return 0;
    }
    ppr.cck(rate as usize)
}

/// C: ppr.c:189
pub fn b43_ppr_get_ofdm(ppr: &Ppr, bw: PprBw, mode: PprMode, rate: u32) -> u8 {
    if warn_on(bw >= B43_PPR_BW_NUM || mode >= B43_PPR_OFDM_MODES || rate >= B43_PPR_OFDM_RATES) {
        return 0;
    }
    ppr.ofdm(bw as usize, mode as usize, rate as usize)
}

/// C: ppr.c:198
pub fn b43_ppr_get_mcs(ppr: &Ppr, bw: PprBw, mode: PprMode, mcs: u32) -> u8 {
    if warn_on(bw >= B43_PPR_BW_NUM || mode >= B43_PPR_MODE_NUM || mcs >= B43_PPR_MCS_RATES) {
        return 0;
    }
    ppr.mcs(bw as usize, mode as usize, mcs as usize)
}

/// C: ppr.c:207
pub fn b43_ppr_bw(width: Nl80211ChanWidth) -> PprBw {
    match width {
        NL80211_CHAN_WIDTH_80 => B43_PPR_BW_80,
        NL80211_CHAN_WIDTH_40 => B43_PPR_BW_40,
        _ => B43_PPR_BW_20,
    }
}

/// C: ppr.c:219
pub fn b43_ppr_locale_limit(rows: &[PprLocale], n: u32, chan: u16) -> u8 {
    for i in 0..n as usize {
        if chan >= rows[i].first as u16 && chan <= rows[i].last as u16 {
            return rows[i].limit;
        }
    }
    0
}

/// C: ppr.c:230
pub fn b43_ppr_band(chan: &Channel, band: &mut Band) -> bool {
    let freq: u16 = chan.center_freq;

    if chan.band == NL80211_BAND_2GHZ {
        *band = B43_BAND_2G;
    } else if freq >= 4900 && freq < 5100 {
        *band = B43_BAND_5G_LO;
    } else if freq >= 5100 && freq < 5500 {
        *band = B43_BAND_5G_MI;
    } else if freq >= 5500 {
        *band = B43_BAND_5G_HI;
    } else {
        return false;
    }
    true
}

/// C: ppr.c:251 — nibble @i of a word of nibbles, 0 in an unprogrammed
/// (all ones) 16-bit half.
pub fn b43_ppr_nibble(po: u32, i: u32) -> u8 {
    if ((po >> (16 * (i / 4))) & 0xffff) == 0xffff {
        return 0;
    }
    ((po >> (4 * i)) & 0xf) as u8
}

/// C: ppr.c:259
pub fn b43_ppr_off(po: u32, i: u32) -> u8 {
    b43_ppr_nibble(po, i) * 2
}

/// C: ppr.c:265
pub fn b43_ppr_sub(maxp: u8, off: u8) -> u8 {
    if off > maxp { 0 } else { maxp - off }
}

/// C: ppr.c:270
pub fn b43_ppr_load_cck(ppr: &mut Ppr, maxp: u8, po: u16) {
    for i in 0..B43_PPR_CCK_RATES {
        *ppr.cck_mut(i as usize) = b43_ppr_sub(maxp, b43_ppr_off(po as u32, i));
    }
    ppr.loaded |= 1 << B43_PPR_G_CCK;
}

/// C: ppr.c:279 — marks the group loaded and returns the index of its row
/// (`ppr->ofdm[bw][mode]`) in `ppr.all`.
pub fn b43_ppr_load_ofdm(ppr: &mut Ppr, bw: PprBw, mode: PprMode) -> usize {
    ppr.loaded |= 1 << B43_PPR_G_OFDM(bw, mode);
    Ppr::ofdm_idx(bw as usize, mode as usize, 0)
}

/// C: ppr.c:286 — marks the group loaded and returns the index of its row
/// (`ppr->mcs[bw][mode]`) in `ppr.all`.
pub fn b43_ppr_load_mcs(ppr: &mut Ppr, bw: PprBw, mode: PprMode) -> usize {
    ppr.loaded |= 1 << B43_PPR_G_MCS(bw, mode);
    Ppr::mcs_idx(bw as usize, mode as usize, 0)
}

/// C: ppr.c:293
pub fn b43_ppr_load_sprom_legacy(ppr: &mut Ppr, sprom: &Sprom, band: Band, flags: u32) -> u8 {
    let maxp: u8;
    let ofdm_po: u32;
    let mcs_po: &[u16];

    b43_ppr_clear(ppr);

    match band {
        B43_BAND_2G => {
            maxp = sprom.maxpwr_bg;
            ofdm_po = sprom.ofdm2gpo;
            mcs_po = &sprom.mcs2gpo;
        }
        B43_BAND_5G_LO => {
            maxp = sprom.maxpwr_al;
            ofdm_po = sprom.ofdm5glpo;
            mcs_po = &sprom.mcs5glpo;
        }
        B43_BAND_5G_MI => {
            maxp = sprom.maxpwr_a;
            ofdm_po = sprom.ofdm5gpo;
            mcs_po = &sprom.mcs5gpo;
        }
        B43_BAND_5G_HI => {
            maxp = sprom.maxpwr_ah;
            ofdm_po = sprom.ofdm5ghpo;
            mcs_po = &sprom.mcs5ghpo;
        }
        _ => {
            warn_on(true);
            return 0;
        }
    }

    if band == B43_BAND_2G {
        b43_ppr_load_cck(ppr, maxp, sprom.cck2gpo);
    }
    let opo = (flags & B43_PPR_LEGACY_OPO) != 0
        && band == B43_BAND_2G
        && (sprom.cck2gpo == 0 || sprom.cck2gpo == 0xFFFF);
    let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_20, B43_PPR_SISO);
    for i in 0..B43_PPR_OFDM_RATES {
        ppr.all[ofdm + i as usize] =
            b43_ppr_sub(maxp, if opo { sprom.opo } else { b43_ppr_off(ofdm_po, i) });
    }

    if flags & B43_PPR_LEGACY_MCS != 0 {
        ppr.mcs_num = 8;
        let mcs = b43_ppr_load_mcs(ppr, B43_PPR_BW_20, B43_PPR_SISO);
        for i in 0..8u32 {
            ppr.all[mcs + i as usize] =
                b43_ppr_sub(maxp, b43_ppr_off(mcs_po[(i / 4) as usize] as u32, i % 4));
        }
    }

    maxp
}

/// C: ppr.c:351
pub fn b43_ppr_sprom_r8_maxpwr(sprom: &Sprom, band: Band, coremask: u8) -> u8 {
    let mut found = false;
    let mut maxp: u8 = 0xff;

    for c in 0..sprom.core_pwr_info.len() {
        if (coremask as u32) & (1 << c) == 0 {
            continue;
        }
        let pi = &sprom.core_pwr_info[c];
        let p = match band {
            B43_BAND_2G => pi.maxpwr_2g,
            B43_BAND_5G_LO => pi.maxpwr_5gl,
            B43_BAND_5G_MI => pi.maxpwr_5g,
            B43_BAND_5G_HI => pi.maxpwr_5gh,
            _ => {
                warn_on(true);
                return 0;
            }
        };
        maxp = min(maxp, p);
        found = true;
    }

    if found { maxp } else { 0 }
}

/// C: ppr.c:387 — brcmsmac's power estimate of TSSI index @idx, at least -8.
pub fn b43_ppr_est_pwr(a1: i16, b0: i16, b1: i16, idx: u32) -> i32 {
    let num: i32 = 32i32.wrapping_mul((16 * b0 as i32).wrapping_add((b1 as i32).wrapping_mul(idx as i32)));
    let mut den: i32 = 32768i32.wrapping_add((a1 as i32).wrapping_mul(idx as i32));

    if den == 0 {
        den = 1;
    }
    max(num.wrapping_add(den / 2).wrapping_div(den), -8)
}

/// C: ppr.c:397
pub fn b43_ppr_sprom_r8_pa(sprom: &Sprom, core: u32, band: Band) -> &[u16] {
    let pi = &sprom.core_pwr_info[core as usize];

    match band {
        B43_BAND_5G_LO => &pi.pa_5gl,
        B43_BAND_5G_MI => &pi.pa_5g,
        B43_BAND_5G_HI => &pi.pa_5gh,
        _ => &pi.pa_2g,
    }
}

/// C: ppr.c:418 — one MCS mode at @bw from two words of mcs*po, less
/// @extra half dB on every rate.
pub fn b43_ppr_load_r8_mcs(ppr: &mut Ppr, bw: PprBw, mode: PprMode, maxp: u8, po: &[u16], extra: u8) {
    let mcs = b43_ppr_load_mcs(ppr, bw, mode);

    for i in 0..8u32 {
        ppr.all[mcs + i as usize] = b43_ppr_sub(
            b43_ppr_sub(maxp, b43_ppr_off(po[(i / 4) as usize] as u32, i % 4)),
            (extra as i32 * 2) as u8,
        );
    }
}

/// C: ppr.c:431
pub fn b43_ppr_load_sprom_r8(ppr: &mut Ppr, sprom: &Sprom, band: Band, coremask: u8, cdd_stbc_po: bool) -> u8 {
    static MCS_FROM_OFDM: [u8; 8] = [0, 2, 3, 4, 5, 6, 7, 7];
    static OFDM_FROM_CDD_MCS: [u8; 8] = [0, 0, 1, 2, 3, 4, 5, 6];
    let maxp = b43_ppr_sprom_r8_maxpwr(sprom, band, coremask);
    let mut cdd_po: u8 = 0;
    let mut stbc_po: u8 = 0;
    let ofdm_po: u32;
    let mcs_po: &[u16];
    let nib: u32;

    b43_ppr_clear(ppr);

    match band {
        B43_BAND_2G => {
            ofdm_po = sprom.ofdm2gpo;
            mcs_po = &sprom.mcs2gpo;
            nib = 0;
        }
        B43_BAND_5G_LO => {
            ofdm_po = sprom.ofdm5glpo;
            mcs_po = &sprom.mcs5glpo;
            nib = 2;
        }
        B43_BAND_5G_MI => {
            ofdm_po = sprom.ofdm5gpo;
            mcs_po = &sprom.mcs5gpo;
            nib = 1;
        }
        B43_BAND_5G_HI => {
            ofdm_po = sprom.ofdm5ghpo;
            mcs_po = &sprom.mcs5ghpo;
            nib = 3;
        }
        _ => {
            warn_on(true);
            return 0;
        }
    }

    if band == B43_BAND_2G {
        b43_ppr_load_cck(ppr, maxp, sprom.cck2gpo);
    }

    let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_20, B43_PPR_SISO);
    for i in 0..B43_PPR_OFDM_RATES {
        ppr.all[ofdm + i as usize] = b43_ppr_sub(maxp, b43_ppr_off(ofdm_po, i));
    }

    ppr.mcs_num = 8;
    let mcs = b43_ppr_load_mcs(ppr, B43_PPR_BW_20, B43_PPR_SISO);
    for i in 0..8 {
        ppr.all[mcs + i] = ppr.all[ofdm + MCS_FROM_OFDM[i] as usize];
    }

    if cdd_stbc_po {
        cdd_po = b43_ppr_nibble(sprom.cddpo as u32, nib);
        stbc_po = b43_ppr_nibble(sprom.stbcpo as u32, nib);
    }
    b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_20, B43_PPR_CDD, maxp, &mcs_po[0..], cdd_po);
    b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_20, B43_PPR_STBC, maxp, &mcs_po[0..], stbc_po);
    b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_20, B43_PPR_SDM, maxp, &mcs_po[2..], 0);

    let cdd = Ppr::mcs_idx(B43_PPR_BW_20 as usize, B43_PPR_CDD as usize, 0);
    let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_20, B43_PPR_CDD);
    for i in 0..B43_PPR_OFDM_RATES as usize {
        ppr.all[ofdm + i] = ppr.all[cdd + OFDM_FROM_CDD_MCS[i] as usize];
    }

    maxp
}

/// C: ppr.c:502
pub fn b43_ppr_load_sprom_r8_40(ppr: &mut Ppr, sprom: &Sprom, band: Band, maxp: u8, mcs40po: bool, bw40po: bool) {
    static BAND_NIB: [u8; B43_BAND_NUM as usize] = [0, 2, 1, 3];
    static OFDM_FROM_MCS: [u8; 8] = [0, 0, 1, 2, 3, 4, 5, 6];
    let mcs_po: [&[u16]; B43_BAND_NUM as usize] =
        [&sprom.mcs2gpo, &sprom.mcs5glpo, &sprom.mcs5gpo, &sprom.mcs5ghpo];

    if warn_on(band >= B43_BAND_NUM) {
        return;
    }
    let nib = BAND_NIB[band as usize] as u32;

    if mcs40po {
        let po = mcs_po[band as usize];
        b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_40, B43_PPR_SISO, maxp, &po[4..], 0);
        b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_40, B43_PPR_CDD, maxp, &po[4..], b43_ppr_nibble(sprom.cddpo as u32, nib));
        b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_40, B43_PPR_STBC, maxp, &po[4..], b43_ppr_nibble(sprom.stbcpo as u32, nib));
        b43_ppr_load_r8_mcs(ppr, B43_PPR_BW_40, B43_PPR_SDM, maxp, &po[6..], 0);
        for mode in B43_PPR_SISO..B43_PPR_OFDM_MODES {
            let mcs = Ppr::mcs_idx(B43_PPR_BW_40 as usize, mode as usize, 0);
            let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_40, mode);
            for i in 0..B43_PPR_OFDM_RATES as usize {
                ppr.all[ofdm + i] = ppr.all[mcs + OFDM_FROM_MCS[i] as usize];
            }
        }
    } else {
        for mode in B43_PPR_SISO..B43_PPR_OFDM_MODES {
            let dst = b43_ppr_load_ofdm(ppr, B43_PPR_BW_40, mode);
            let src = Ppr::ofdm_idx(B43_PPR_BW_20 as usize, mode as usize, 0);
            ppr.all.copy_within(src..src + B43_PPR_OFDM_RATES as usize, dst);
        }
        for mode in B43_PPR_SISO..B43_PPR_MODE_NUM {
            let dst = b43_ppr_load_mcs(ppr, B43_PPR_BW_40, mode);
            let src = Ppr::mcs_idx(B43_PPR_BW_20 as usize, mode as usize, 0);
            ppr.all.copy_within(src..src + B43_PPR_MCS_RATES as usize, dst);
        }
    }

    if !bw40po {
        return;
    }
    let po = b43_ppr_off(sprom.bw40po as u32, nib);
    for mode in B43_PPR_SISO..B43_PPR_OFDM_MODES {
        let ofdm = Ppr::ofdm_idx(B43_PPR_BW_40 as usize, mode as usize, 0);
        for i in 0..B43_PPR_OFDM_RATES as usize {
            ppr.all[ofdm + i] = b43_ppr_sub(ppr.all[ofdm + i], po);
        }
    }
    for mode in B43_PPR_SISO..B43_PPR_MODE_NUM {
        let mcs = Ppr::mcs_idx(B43_PPR_BW_40 as usize, mode as usize, 0);
        for i in 0..8 {
            ppr.all[mcs + i] = b43_ppr_sub(ppr.all[mcs + i], po);
        }
    }
}

/// C: ppr.c:574
pub fn b43_ppr_load_sprom_r9(ppr: &mut Ppr, sprom: &Sprom, band: Band, coremask: u8) -> u8 {
    let maxp = b43_ppr_sprom_r8_maxpwr(sprom, band, coremask);
    let ofdm_po: u32;
    let mcs_po: u32;

    b43_ppr_clear(ppr);

    match band {
        B43_BAND_2G => {
            ofdm_po = sprom.legofdmbw202gpo;
            mcs_po = sprom.mcsbw202gpo;
        }
        B43_BAND_5G_LO => {
            ofdm_po = sprom.legofdmbw205glpo;
            mcs_po = sprom.mcsbw205glpo;
        }
        B43_BAND_5G_MI => {
            ofdm_po = sprom.legofdmbw205gmpo;
            mcs_po = sprom.mcsbw205gmpo;
        }
        B43_BAND_5G_HI => {
            ofdm_po = sprom.legofdmbw205ghpo;
            mcs_po = sprom.mcsbw205ghpo;
        }
        _ => {
            warn_on(true);
            return 0;
        }
    }

    if band == B43_BAND_2G {
        b43_ppr_load_cck(ppr, maxp, sprom.cckbw202gpo);
    }

    for mode in B43_PPR_SISO..B43_PPR_OFDM_MODES {
        let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_20, mode);
        for i in 0..B43_PPR_OFDM_RATES {
            ppr.all[ofdm + i as usize] = b43_ppr_sub(maxp, b43_ppr_off(ofdm_po, i));
        }
    }

    ppr.mcs_num = 8;
    for mode in B43_PPR_SISO..B43_PPR_MODE_NUM {
        let mcs = b43_ppr_load_mcs(ppr, B43_PPR_BW_20, mode);
        for i in 0..8u32 {
            ppr.all[mcs + i as usize] = b43_ppr_sub(maxp, b43_ppr_off(mcs_po, i));
        }
    }

    maxp
}

/// C: ppr.c:631
pub fn b43_ppr_load_sprom_r9_40(ppr: &mut Ppr, sprom: &Sprom, band: Band, maxp: u8) {
    static OFDM_FROM_MCS: [u8; B43_PPR_OFDM_RATES as usize] = [0, 0, 1, 2, 3, 4, 5, 6];
    let po: [u32; B43_BAND_NUM as usize] =
        [sprom.mcsbw402gpo, sprom.mcsbw405glpo, sprom.mcsbw405gmpo, sprom.mcsbw405ghpo];

    if warn_on(band >= B43_BAND_NUM) {
        return;
    }

    for mode in B43_PPR_SISO..B43_PPR_MODE_NUM {
        let mcs = b43_ppr_load_mcs(ppr, B43_PPR_BW_40, mode);
        for i in 0..8u32 {
            ppr.all[mcs + i as usize] = b43_ppr_sub(maxp, b43_ppr_off(po[band as usize], i));
        }
    }
    for mode in B43_PPR_SISO..B43_PPR_OFDM_MODES {
        let mcs = Ppr::mcs_idx(B43_PPR_BW_40 as usize, mode as usize, 0);
        let ofdm = b43_ppr_load_ofdm(ppr, B43_PPR_BW_40, mode);
        for i in 0..B43_PPR_OFDM_RATES as usize {
            ppr.all[ofdm + i] = ppr.all[mcs + OFDM_FROM_MCS[i] as usize];
        }
    }
}

/// `b43_ppr_r11_ofdm_group`: the SROM rev 11 rate group of each OFDM rate.
pub static B43_PPR_R11_OFDM_GROUP: [u8; B43_PPR_OFDM_RATES as usize] = [0, 0, 0, 0, 1, 2, 3, 4];

/// `b43_ppr_r11_mcs_group`: the SROM rev 11 rate group of each MCS.
pub static B43_PPR_R11_MCS_GROUP: [u8; B43_PPR_MCS_RATES as usize] = [0, 0, 0, 1, 2, 3, 4, 5, 6, 7];

/// C: ppr.c:722 — the maxp5ga[] sub-band of a primary channel.
pub fn b43_ppr_sprom_r11_subband(chan: u16, width: Nl80211ChanWidth) -> u32 {
    let freq: u16 = (5000 + 5 * chan as i32) as u16;
    let first: u16 = if width == NL80211_CHAN_WIDTH_40 { 5250 } else { 5210 };

    if freq < first {
        return 0;
    }
    if freq < 5500 {
        return 1;
    }
    if freq < 5745 {
        return 2;
    }
    3
}

/// C: ppr.c:742 — the l/m/h band of the mcsbw*po words, by channel number.
pub fn b43_ppr_r11_po_band(chan: u16) -> u32 {
    if chan < 52 {
        return 0;
    }
    if chan < 100 {
        return 1;
    }
    2
}

/// C: ppr.c:751
pub fn b43_ppr_r11_is_2g(chan: u16) -> bool {
    chan <= 14
}

/// C: ppr.c:760 — the rows @width loads from @top less each group's
/// nibble, and on 2.4 GHz the CCK rates less theirs.
pub fn b43_ppr_r11_fill(ppr: &mut Ppr, sprom: &Sprom, chan: u16, width: Nl80211ChanWidth, top: u8) {
    let po: [[u32; B43_PPR_BW_NUM as usize]; 3] = [
        [sprom.mcsbw205glpo, sprom.mcsbw405glpo, sprom.mcsbw805glpo],
        [sprom.mcsbw205gmpo, sprom.mcsbw405gmpo, sprom.mcsbw805gmpo],
        [sprom.mcsbw205ghpo, sprom.mcsbw405ghpo, sprom.mcsbw805ghpo],
    ];
    let po2g: [u32; B43_PPR_BW_NUM as usize] = [sprom.mcsbw202gpo, sprom.mcsbw402gpo, 0];
    let g = b43_ppr_r11_is_2g(chan);
    let rowpo: &[u32; B43_PPR_BW_NUM as usize] =
        if g { &po2g } else { &po[b43_ppr_r11_po_band(chan) as usize] };
    let last = b43_ppr_bw(width);

    b43_ppr_clear(ppr);
    ppr.mcs_num = B43_PPR_MCS_RATES as u8;

    if g {
        b43_ppr_load_cck(ppr, top, sprom.cckbw202gpo);
    }
    for bw in B43_PPR_BW_20..=last {
        let ofdm = b43_ppr_load_ofdm(ppr, bw, B43_PPR_SISO);
        for i in 0..B43_PPR_OFDM_RATES as usize {
            ppr.all[ofdm + i] =
                b43_ppr_sub(top, b43_ppr_off(rowpo[bw as usize], B43_PPR_R11_OFDM_GROUP[i] as u32));
        }
        let mcs = b43_ppr_load_mcs(ppr, bw, B43_PPR_SISO);
        for i in 0..B43_PPR_MCS_RATES as usize {
            ppr.all[mcs + i] =
                b43_ppr_sub(top, b43_ppr_off(rowpo[bw as usize], B43_PPR_R11_MCS_GROUP[i] as u32));
        }
    }
}

/// C: ppr.c:798
pub fn b43_ppr_load_sprom_r11(ppr: &mut Ppr, sprom: &Sprom, coremask: u8, num_cores: u32, chan: u16, width: Nl80211ChanWidth, ceiling: u8) -> u8 {
    let sb = b43_ppr_sprom_r11_subband(chan, width);
    let mut maxp: u8 = 0xff;

    for c in 0..num_cores {
        if c as usize >= sprom.core_pwr_info.len() {
            break;
        }
        if (coremask as u32) & (1 << c) == 0 {
            continue;
        }
        let pi = &sprom.core_pwr_info[c as usize];
        maxp = min(maxp, if b43_ppr_r11_is_2g(chan) { pi.maxp2ga } else { pi.maxp5ga[sb as usize] });
    }
    if maxp == 0xff {
        maxp = 0;
    }

    b43_ppr_r11_fill(ppr, sprom, chan, width, maxp);
    if ceiling != 0 {
        b43_ppr_apply_max(ppr, ceiling);
    }
    maxp
}

/// C: ppr.c:848 — the rate spacing of the channel's SROM table, filled from
/// the top of the scale.
pub fn b43_ppr_load_sprom_r11_spacing(ppr: &mut Ppr, sprom: &Sprom, chan: u16, width: Nl80211ChanWidth) {
    b43_ppr_r11_fill(ppr, sprom, chan, width, 0x7f);
}

/// C: ppr.c:863
pub fn b43_ppr_sprom_r11_has_subband_po(sprom: &Sprom) -> bool {
    if sprom.sb20in40hrpo != 0
        || sprom.sb20in40lrpo != 0
        || sprom.dot11agduphrpo != 0
        || sprom.dot11agduplrpo != 0
    {
        return true;
    }
    for i in 0..3 {
        if sprom.mcslr5gpo[i] != 0
            || sprom.sb20in80and160hr5gpo[i] != 0
            || sprom.sb20in80and160lr5gpo[i] != 0
            || sprom.sb40and80hr5gpo[i] != 0
            || sprom.sb40and80lr5gpo[i] != 0
        {
            return true;
        }
    }
    false
}
