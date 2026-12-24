// SPDX-License-Identifier: GPL-2.0
//! Port of b43-next `calibrate.c`.


use super::*;

pub static B43_TXCAL_LADDER_LO: [[u8; 2]; 18] = [[3, 0], [4, 0], [6, 0], [9, 0], [13, 0], [18, 0], [25, 0], [25, 1], [25, 2], [25, 3], [25, 4], [25, 5], [25, 6], [25, 7], [35, 7], [50, 7], [71, 7], [100, 7]];
pub static B43_TXCAL_LADDER_IQ: [[u8; 2]; 18] = [[3, 0], [4, 0], [6, 0], [9, 0], [13, 0], [18, 0], [25, 0], [35, 0], [50, 0], [71, 0], [100, 0], [100, 1], [100, 2], [100, 3], [100, 4], [100, 5], [100, 6], [100, 7]];
pub static B43_CORDIC_ATAN: [i32; 18] = [2949120, 1740967, 919879, 466945, 234379, 117304, 58666, 29335, 14668, 7334, 3667, 1833, 917, 458, 229, 115, 57, 29];


/// `enum b43_rx_iq_comp` (calibrate.h)
pub const B43_RX_IQ_COMP_OK: RxIqComp = 0;
/// I and Q powers under 2
pub const B43_RX_IQ_COMP_LOW_PWR: RxIqComp = 1;
/// no divisor for a
pub const B43_RX_IQ_COMP_NO_A: RxIqComp = 2;
/// no divisor for b
pub const B43_RX_IQ_COMP_NO_B: RxIqComp = 3;

/// `B43_TXCAL_LADDER_STEPS` (calibrate.h)
pub const B43_TXCAL_LADDER_STEPS: u32 = 18;

const B43_RXCAL_GAIN_THRESH_PWR: u32 = 10000;

const B43_CORDIC_GAIN: i32 = 39797;
const B43_CORDIC_ITER: usize = 18;

/// `b43_tone_rot()` (calibrate.h): degrees Q16 per sample of a tone of
/// `freq` kHz at `rate` MHz.
pub fn b43_tone_rot(freq: u32, rate: u32) -> i32 {
    (((freq.wrapping_mul(36) / rate) << 16) / 100) as i32
}

/// `b43_tone_pack10()` (calibrate.h): I and Q, 10 bits each.
pub fn b43_tone_pack10(s: CordicIq) -> u32 {
    (((s.i & 0x3ff) << 10) | (s.q & 0x3ff)) as u32
}

/// `CORDIC_FLOAT()` with C's wrapping negation.
const fn cordic_float_w(x: i32) -> i32 {
    if x >= 0 {
        ((x >> (CORDIC_PRECISION_SHIFT - 1)) + 1) >> 1
    } else {
        (((x.wrapping_neg() >> (CORDIC_PRECISION_SHIFT - 1)) + 1) >> 1).wrapping_neg()
    }
}

/// Linux `fls()`
const fn fls(x: u32) -> u32 {
    32 - x.leading_zeros()
}

/// C: calibrate.c:13
pub fn b43_tone_pwr(ii: u32, qq: u32, samps: u32) -> u32 {
    (ii.wrapping_add(samps / 2) / samps).wrapping_add(qq.wrapping_add(samps / 2) / samps)
}

/// C: calibrate.c:19 — number of bits of the magnitude of a value, 0 for 0.
pub fn b43_nbits(value: i32) -> u8 {
    let abs_val = value.wrapping_abs();
    let mut nbits: u8 = 0;

    while (abs_val >> nbits) > 0 {
        nbits += 1;
    }

    nbits
}

/// C: calibrate.c:36
pub fn b43_rx_iq_comp(iq: i32, ii: u32, qq: u32, a_out: &mut i32, b_out: &mut i32) -> RxIqComp {
    let iq_nbits: i32;
    let qq_nbits: i32;
    let arsh: i32;
    let brsh: i32;
    let mut a: i32;
    let mut b: i32;
    let mut tmp: i32;

    if ii.wrapping_add(qq) < 2 {
        return B43_RX_IQ_COMP_LOW_PWR;
    }

    iq_nbits = b43_nbits(iq) as i32;
    qq_nbits = b43_nbits(qq as i32) as i32;

    arsh = 10 - (30 - iq_nbits);
    let iq_sh = iq.wrapping_shl((30 - iq_nbits) as u32).wrapping_neg();
    if arsh >= 0 {
        a = (iq_sh as u32).wrapping_add(ii >> (1 + arsh)) as i32;
        tmp = (ii >> arsh) as i32;
    } else {
        a = (iq_sh as u32).wrapping_add(ii << (-1 - arsh)) as i32;
        tmp = (ii << -arsh) as i32;
    }
    if tmp == 0 {
        return B43_RX_IQ_COMP_NO_A;
    }
    a = a.wrapping_div(tmp);

    brsh = qq_nbits - 31 + 20;
    b = (qq << (31 - qq_nbits)) as i32;
    if brsh >= 0 {
        tmp = (ii >> brsh) as i32;
    } else {
        tmp = (ii << -brsh) as i32;
    }
    if tmp == 0 {
        return B43_RX_IQ_COMP_NO_B;
    }
    b = b.wrapping_div(tmp);
    b = b.wrapping_sub(a.wrapping_mul(a));
    b = (int_sqrt((b as i64 as u64).wrapping_mul(4)) as i32).wrapping_add(1) / 2;
    b = b.wrapping_sub(1 << 10);

    *a_out = a;
    *b_out = b;
    B43_RX_IQ_COMP_OK
}

/// C: calibrate.c:80
pub fn b43_rxcal_gain_init(g: &mut RxcalGain, idx: i32, max: i32) {
    *g = RxcalGain { idx, max, ..RxcalGain::default() };
}

/// C: calibrate.c:86 — one measurement of gain `g.idx`: true when `g.optim`
/// is found.
pub fn b43_rxcal_gain_step(g: &mut RxcalGain, pwr: u32) -> bool {
    let above = pwr > B43_RXCAL_GAIN_THRESH_PWR;
    let mut done = false;

    if g.dirn == 0 {
        g.dirn = if above { -1 } else { 1 };
        g.prev = g.idx;
        g.idx = g.idx.wrapping_add(g.dirn);
    } else if g.dirn > 0 && above {
        done = true;
        g.optim_pwr = g.prev_pwr;
        g.optim = g.prev;
    } else if g.dirn < 0 && !above {
        done = true;
        g.optim_pwr = pwr;
        g.optim = g.idx;
    } else {
        g.prev = g.idx;
        g.idx = g.idx.wrapping_add(g.dirn);
    }

    if g.idx < 0 || g.idx > g.max {
        done = true;
        g.optim_pwr = pwr;
        g.optim = g.prev;
    } else {
        g.prev_pwr = pwr;
    }
    done
}

/// C: calibrate.c:119
pub fn b43_rxcal_gain_delta(g: &RxcalGain) -> i32 {
    13 - b43_nbits(g.optim_pwr as i32) as i32
}

/// C: calibrate.c:125
pub fn b43_rxcal_gain_biq1(biq0: u16, biq1: u16, delta: i32) -> u16 {
    let fine = (biq1 as i32).wrapping_add(delta);

    if fine.wrapping_add(biq0 as i32) > 10 {
        return (10 - biq0 as i32) as u16;
    }
    core::cmp::max(fine, 0) as u16
}

/// C: calibrate.c:147
pub fn b43_txcal_ladder(i: u32, bbmult: u16, lo: &mut u16, iq: &mut u16) {
    let i = i as usize;
    let lo_gain = (B43_TXCAL_LADDER_LO[i][0] as i32 * bbmult as i32 / 100) as u16;
    let iq_gain = (B43_TXCAL_LADDER_IQ[i][0] as i32 * bbmult as i32 / 100) as u16;

    *lo = ((lo_gain & 0xff) << 8) | B43_TXCAL_LADDER_LO[i][1] as u16;
    *iq = ((iq_gain & 0xff) << 8) | B43_TXCAL_LADDER_IQ[i][1] as u16;
}

/// C: calibrate.c:174 — angle in degrees Q16 -> (cos, sin) in Q16.
pub fn b43_cordic_rotate(theta: i32, cos_out: &mut i32, sin_out: &mut i32) {
    let mut i: i32 = B43_CORDIC_GAIN;
    let mut q: i32 = 0;
    let mut angle: i32 = 0;
    let mut t: i32;

    for k in 0..B43_CORDIC_ITER {
        if theta > angle {
            t = i.wrapping_sub(q >> k);
            q = q.wrapping_add(i >> k);
            angle = angle.wrapping_add(B43_CORDIC_ATAN[k]);
        } else {
            t = i.wrapping_add(q >> k);
            q = q.wrapping_sub(i >> k);
            angle = angle.wrapping_sub(B43_CORDIC_ATAN[k]);
        }
        i = t;
    }
    *cos_out = i;
    *sin_out = q;
}

/// C: calibrate.c:200 — sample of a tone at `angle` (degrees Q16).
pub fn b43_tone_sample(angle: i32, amp: u16) -> CordicIq {
    let sign: i32 = if angle < 0 { -1 } else { 1 };
    let mut a: i32 = amp as i32;
    let mut s = CordicIq::default();
    let mut angle = angle;

    angle = (angle.wrapping_add(cordic_fixed(180).wrapping_mul(sign)) % cordic_fixed(360))
        .wrapping_sub(cordic_fixed(180).wrapping_mul(sign));
    if cordic_float_w(angle) > 90 {
        angle = angle.wrapping_sub(cordic_fixed(180));
        a = a.wrapping_neg();
    } else if cordic_float_w(angle) < -90 {
        angle = angle.wrapping_add(cordic_fixed(180));
        a = a.wrapping_neg();
    }
    b43_cordic_rotate(angle, &mut s.i, &mut s.q);
    s.i = cordic_float_w(s.i.wrapping_mul(a));
    s.q = cordic_float_w(s.q.wrapping_mul(a));
    s
}

/// C: calibrate.c:222 — vector (x, y), x > 0 -> its angle in degrees Q16.
pub fn b43_cordic_vector(y: i32, x: i32) -> i32 {
    let mut angle: i32 = 0;
    let mut ty: i32;
    let mut tx: i32;
    let mut y = y.wrapping_shl(4);
    let mut x = x.wrapping_shl(4);

    for k in 0..B43_CORDIC_ITER {
        ty = y >> k;
        tx = x >> k;
        if y >= 0 {
            angle = angle.wrapping_add(B43_CORDIC_ATAN[k]);
            y = y.wrapping_sub(tx);
            x = x.wrapping_add(ty);
        } else {
            angle = angle.wrapping_sub(B43_CORDIC_ATAN[k]);
            y = y.wrapping_add(tx);
            x = x.wrapping_sub(ty);
        }
    }
    angle
}

/// C: calibrate.c:246 — square root rounded to nearest.
pub fn b43_sqrt_near(v: u64) -> u32 {
    let r = int_sqrt(v) as u32;

    if v.wrapping_sub((r as u64).wrapping_mul(r as u64)) > r as u64 {
        r.wrapping_add(1)
    } else {
        r
    }
}

/// C: calibrate.c:255 — division rounded half away from zero.
pub fn b43_div_near(num: i64, den: i64) -> i32 {
    num.wrapping_add(if num > 0 { den >> 1 } else { (den >> 1).wrapping_neg() }).wrapping_div(den) as i32
}

/// C: calibrate.c:274 — one tone's IQ mismatch: angle in degrees Q16, gain
/// ratio 2^10 * sqrt(qq / ii).
pub fn b43_iq_mismatch(iq: i32, ii: u32, qq: u32, angle_out: &mut i32, mag_out: &mut u32) {
    let nb_iq: u32 = fls(iq.wrapping_abs() as u32);
    let nb_max: u32 = fls(ii | qq);
    let mut nb: u32;
    let mut num: i64;
    let mut den: i64;
    let prod: i64;
    let sin_q16: i32;
    let half: i32;
    let cos_q16: i32;
    let d: i32;

    if nb_max < 31 {
        prod = (b43_sqrt_near((qq as u64) << (30 - nb_max)) as i64)
            .wrapping_mul(b43_sqrt_near((ii as u64) << (30 - nb_max)) as i64);
    } else {
        prod = (b43_sqrt_near((qq >> (nb_max - 30)) as u64) as i64)
            .wrapping_mul(b43_sqrt_near((ii >> (nb_max - 30)) as u64) as i64);
    }
    num = (iq.wrapping_neg() as i64).wrapping_shl(30u32.wrapping_sub(nb_iq));
    if nb_iq + 16 < nb_max {
        den = prod.wrapping_shl(nb_max - nb_iq - 16);
    } else {
        den = prod.wrapping_shr(nb_iq + 16 - nb_max);
    }
    sin_q16 = if den != 0 { b43_div_near(num, den) } else { 0 };
    half = sin_q16 >> 1;
    cos_q16 = (b43_sqrt_near((1i64 << 30).wrapping_sub((half as i64).wrapping_mul(half as i64)) as u64) << 1) as i32;
    *angle_out = b43_cordic_vector(sin_q16, cos_q16);

    d = qq.wrapping_sub(ii) as i32;
    nb = fls(d.wrapping_abs() as u32);
    nb += nb & 1;
    num = (d as i64).wrapping_shl(30u32.wrapping_sub(nb));
    den = (if nb >= 11 { (ii >> (nb - 10)) as u64 } else { (ii as u64) << (10 - nb) }) as i64;
    *mag_out = if den != 0 {
        b43_sqrt_near(b43_div_near(num, den).wrapping_add(1 << 20) as i64 as u64)
    } else {
        1 << 10
    };
}

/// C: calibrate.c:312 — RX I/Q compensation (a, b) of a mismatch.
pub fn b43_rx_iq_comp_mismatch(angle: i32, mag: u32, a_out: &mut i16, b_out: &mut i16) {
    let mut cos_q16: i32 = 0;
    let mut sin_q16: i32 = 0;

    b43_cordic_rotate(angle, &mut cos_q16, &mut sin_q16);
    *a_out = ((mag as i64).wrapping_mul(sin_q16 as i64).wrapping_add(1 << 15) >> 16) as i16;
    *b_out = (((mag as i64).wrapping_mul(cos_q16 as i64).wrapping_add(1 << 15) >> 16) - (1 << 10)) as i16;
}
