// SPDX-License-Identifier: GPL-2.0
//! Small helpers for C-faithful arithmetic and logging.

/// `pr_info`-style logging through the platform.
#[macro_export]
macro_rules! hw_info { ($($a:tt)*) => { $crate::platform::log($crate::platform::Level::Info, format_args!($($a)*)) } }
/// `pr_warn`-style logging through the platform.
#[macro_export]
macro_rules! hw_warn { ($($a:tt)*) => { $crate::platform::log($crate::platform::Level::Warn, format_args!($($a)*)) } }
/// `pr_err`-style logging through the platform.
#[macro_export]
macro_rules! hw_err { ($($a:tt)*) => { $crate::platform::log($crate::platform::Level::Err, format_args!($($a)*)) } }
/// `pr_debug`-style logging through the platform (the `debug` parameter).
#[macro_export]
macro_rules! hw_dbg { ($($a:tt)*) => { $crate::platform::log($crate::platform::Level::Debug, format_args!($($a)*)) } }

/// `WARN_ON(cond)`: logs and returns the condition.
#[track_caller]
pub fn warn_on(cond: bool) -> bool {
    if cond {
        let loc = core::panic::Location::caller();
        crate::platform::log(
            crate::platform::Level::Warn,
            format_args!("WARN_ON at {}:{}\n", loc.file(), loc.line()),
        );
    }
    cond
}

pub const fn genmask(h: u32, l: u32) -> u32 {
    ((!0u32) >> (31 - h)) & ((!0u32) << l)
}

/// `FIELD_GET(mask, v)` for a contiguous, non-zero mask.
pub const fn field_get(mask: u32, v: u32) -> u32 {
    (v & mask) >> mask.trailing_zeros()
}

/// `FIELD_PREP(mask, v)` for a contiguous, non-zero mask.
pub const fn field_prep(mask: u32, v: u32) -> u32 {
    (v << mask.trailing_zeros()) & mask
}

pub const fn field_get16(mask: u16, v: u16) -> u16 {
    (v & mask) >> mask.trailing_zeros()
}

pub const fn field_prep16(mask: u16, v: u16) -> u16 {
    (v << mask.trailing_zeros()) & mask
}

pub const fn bit(n: u32) -> u32 {
    1 << n
}

/// Linux `DIV_ROUND_UP` for unsigned values.
pub const fn div_round_up(n: u32, d: u32) -> u32 {
    (n + d - 1) / d
}

/// Linux `DIV_ROUND_CLOSEST` for signed values (as the kernel macro does:
/// the divisor is assumed positive).
pub const fn div_round_closest(x: i32, d: i32) -> i32 {
    if (x > 0) == (d > 0) || x == 0 {
        (x + d / 2) / d
    } else {
        (x - d / 2) / d
    }
}

/// Linux `DIV_ROUND_CLOSEST` for unsigned values.
pub const fn div_round_closest_u(x: u32, d: u32) -> u32 {
    (x + d / 2) / d
}

/// `clamp_val`
pub fn clamp<T: PartialOrd>(v: T, lo: T, hi: T) -> T {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Linux `sign_extend32(value, index)`: sign-extend from bit `index`.
pub const fn sign_extend32(value: u32, index: u32) -> i32 {
    let shift = 31 - index;
    ((value << shift) as i32) >> shift
}

/// Linux `int_sqrt` (64-bit argument variant used by `int_sqrt64`).
pub fn int_sqrt(x: u64) -> u64 {
    if x <= 1 {
        return x;
    }
    let mut m: u64 = 1u64 << ((63 - x.leading_zeros()) & !1);
    let mut y: u64 = 0;
    let mut x = x;
    while m != 0 {
        let b = y + m;
        y >>= 1;
        if x >= b {
            x -= b;
            y += m;
        }
        m >>= 2;
    }
    y
}

/// Linux `lib/math/cordic.c`, `struct cordic_iq`.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct CordicIq {
    pub i: i32,
    pub q: i32,
}

pub const CORDIC_ANGLE_GEN: i32 = 39797;
pub const CORDIC_PRECISION_SHIFT: u32 = 16;
pub const CORDIC_NUM_ITER: usize = CORDIC_PRECISION_SHIFT as usize + 2;
const CORDIC_ARCTAN: [i32; 18] = [
    2949120, 1740967, 919879, 466945, 234379, 117304, 58666, 29335, 14668, 7334, 3667, 1833,
    917, 458, 229, 115, 57, 29,
];

pub const fn cordic_fixed(x: i32) -> i32 {
    x << CORDIC_PRECISION_SHIFT
}

pub const fn cordic_float(x: i32) -> i32 {
    if x >= 0 {
        ((x >> (CORDIC_PRECISION_SHIFT - 1)) + 1) >> 1
    } else {
        -(((-x >> (CORDIC_PRECISION_SHIFT - 1)) + 1) >> 1)
    }
}

/// Linux `cordic_calc_iq(theta)`; theta in degrees.
pub fn cordic_calc_iq(theta: i32) -> CordicIq {
    let mut coord = CordicIq { i: CORDIC_ANGLE_GEN, q: 0 };
    let mut angle = 0i32;
    let mut signx = 1;
    let mut theta = cordic_fixed(theta);
    let signtheta = if theta < 0 { -1 } else { 1 };
    theta = ((theta + cordic_fixed(180) * signtheta) % cordic_fixed(360)) - cordic_fixed(180) * signtheta;
    if cordic_float(theta) > 90 {
        theta -= cordic_fixed(180);
        signx = -1;
    } else if cordic_float(theta) < -90 {
        theta += cordic_fixed(180);
        signx = -1;
    }
    for iter in 0..CORDIC_NUM_ITER {
        let valtmp;
        if theta > angle {
            valtmp = coord.i - (coord.q >> iter);
            coord.q += coord.i >> iter;
            angle += CORDIC_ARCTAN[iter];
        } else {
            valtmp = coord.i + (coord.q >> iter);
            coord.q -= coord.i >> iter;
            angle -= CORDIC_ARCTAN[iter];
        }
        coord.i = valtmp;
    }
    coord.i *= signx;
    coord.q *= signx;
    coord
}

/// Linux errno values (positive; functions return them negated as in C).
pub const ENOENT: i32 = 2;
pub const ESRCH: i32 = 3;
pub const EIO: i32 = 5;
pub const ENXIO: i32 = 6;
pub const ENOMEM: i32 = 12;
pub const EBUSY: i32 = 16;
pub const ENODEV: i32 = 19;
pub const EINVAL: i32 = 22;
pub const ENOSPC: i32 = 28;
pub const ESPIPE: i32 = 29;
pub const EPROTO: i32 = 71;
pub const EILSEQ: i32 = 84;
pub const EOPNOTSUPP: i32 = 95;
pub const ETIMEDOUT: i32 = 110;

/// `hweight8(w)`: the set bits of the low byte.
pub fn hweight8(w: u32) -> u32 {
    (w as u8).count_ones()
}

/// `for_each_set_bit(b, &mask, size)`
pub fn set_bits(mask: u64, size: impl Into<u32>) -> impl Iterator<Item = u32> {
    (0..size.into().min(u64::BITS)).filter(move |&b| (mask >> b) & 1 != 0)
}
