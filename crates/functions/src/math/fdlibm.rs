//! Functions of fdlibm 5.3, the C math library of Sun Microsystems, written
//! again in Rust from fdlibm's C files (`e_exp.c`, `s_expm1.c`, `e_sinh.c`,
//! `e_cosh.c`, `s_tanh.c`, `e_atan2.c`), which carry this notice:
//!
//! ```text
//! Copyright (C) 1993, 2004 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunSoft, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ```
//!
//! Java 17's `Math.sinh`, `Math.cosh`, `Math.tanh` and `Math.atan2` give
//! the results of fdlibm, and the `libm` crate differs from fdlibm in the
//! last bit for some inputs of these. Each function here does the same
//! operations in the same order as fdlibm's C code, so the results are the
//! same bits. `atan` is the `libm` crate's, whose results matched Java's
//! `Math.atan` on every input of `compat/math/java17.txt`.

// The names are fdlibm's, so that the code can be read next to the C.
#![allow(clippy::many_single_char_names)]

/// The high 32 bits of `x`, C's `__HI(x)`.
fn high(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}

/// The low 32 bits of `x`, C's `__LO(x)`.
fn low(x: f64) -> u32 {
    x.to_bits() as u32
}

/// The DOUBLE with the high 32 bits `high` and the low 32 bits 0.
fn from_high(high: u32) -> f64 {
    f64::from_bits(u64::from(high) << 32)
}

/// `y` with `k` added to its exponent, C's `__HI(y) += (k << 20)`.
fn add_exponent(y: f64, k: i32) -> f64 {
    let high = high(y).wrapping_add_signed(k << 20);
    f64::from_bits((u64::from(high) << 32) | u64::from(low(y)))
}

const ONE: f64 = 1.0;
const HUGE: f64 = 1.0e300;
const TINY: f64 = 1.0e-300;
/// 2 ** -1000.
const TWO_M1000: f64 = f64::from_bits(0x0170_0000_0000_0000);
/// The largest `x` for which `exp(x)` is finite.
const O_THRESHOLD: f64 = f64::from_bits(0x4086_2E42_FEFA_39EF);
/// The smallest `x` for which `exp(x)` is not 0.
const U_THRESHOLD: f64 = f64::from_bits(0xC087_4910_D52D_3051);
const LN2_HI: f64 = f64::from_bits(0x3FE6_2E42_FEE0_0000);
const LN2_LO: f64 = f64::from_bits(0x3DEA_39EF_3579_3C76);
const INV_LN2: f64 = f64::from_bits(0x3FF7_1547_652B_82FE);

const P1: f64 = f64::from_bits(0x3FC5_5555_5555_553E);
const P2: f64 = f64::from_bits(0xBF66_C16C_16BE_BD93);
const P3: f64 = f64::from_bits(0x3F11_566A_AF25_DE2C);
const P4: f64 = f64::from_bits(0xBEBB_BD41_C5D2_6BF1);
const P5: f64 = f64::from_bits(0x3E66_3769_72BE_A4D0);

const Q1: f64 = f64::from_bits(0xBFA1_1111_1111_10F4);
const Q2: f64 = f64::from_bits(0x3F5A_01A0_19FE_5585);
const Q3: f64 = f64::from_bits(0xBF14_CE19_9EAA_DBB7);
const Q4: f64 = f64::from_bits(0x3ED0_CFCA_86E6_5239);
const Q5: f64 = f64::from_bits(0xBE8A_FDB7_6E09_C32D);

const PI_O_4: f64 = f64::from_bits(0x3FE9_21FB_5444_2D18);
const PI_O_2: f64 = f64::from_bits(0x3FF9_21FB_5444_2D18);
const PI: f64 = f64::from_bits(0x4009_21FB_5444_2D18);
const PI_LO: f64 = f64::from_bits(0x3CA1_A626_3314_5C07);

/// fdlibm's `__ieee754_exp(x)`.
pub(crate) fn exp(x: f64) -> f64 {
    let negative = high(x) >> 31 != 0;
    let hx = high(x) & 0x7fff_ffff;
    if hx >= 0x4086_2E42 {
        if hx >= 0x7ff0_0000 {
            if (hx & 0xfffff) | low(x) != 0 {
                return x + x;
            }
            return if negative { 0.0 } else { x };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWO_M1000 * TWO_M1000;
        }
    }
    let (x, hi, lo, k) = if hx > 0x3fd6_2e42 {
        let (hi, lo, k) = if hx < 0x3FF0_A2B2 {
            if negative {
                (x + LN2_HI, -LN2_LO, -1)
            } else {
                (x - LN2_HI, LN2_LO, 1)
            }
        } else {
            let k = (INV_LN2 * x + if negative { -0.5 } else { 0.5 }) as i32;
            let t = f64::from(k);
            (x - t * LN2_HI, t * LN2_LO, k)
        };
        (hi - lo, hi, lo, k)
    } else if hx < 0x3e30_0000 {
        // fdlibm tests `huge + x > one` to raise the inexact flag; it is
        // always true.
        return ONE + x;
    } else {
        (x, 0.0, 0.0, 0)
    };
    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return ONE - ((x * c) / (c - 2.0) - x);
    }
    let y = ONE - ((lo - (x * c) / (2.0 - c)) - hi);
    if k >= -1021 {
        add_exponent(y, k)
    } else {
        add_exponent(y, k + 1000) * TWO_M1000
    }
}

/// fdlibm's `expm1(x)`: `exp(x) - 1`.
pub(crate) fn expm1(x: f64) -> f64 {
    let negative = high(x) >> 31 != 0;
    let hx = high(x) & 0x7fff_ffff;
    if hx >= 0x4043_687A {
        if hx >= 0x4086_2E42 {
            if hx >= 0x7ff0_0000 {
                if (hx & 0xfffff) | low(x) != 0 {
                    return x + x;
                }
                return if negative { -1.0 } else { x };
            }
            if x > O_THRESHOLD {
                return HUGE * HUGE;
            }
        }
        if negative {
            // fdlibm tests `x + tiny < 0.0` to raise the inexact flag; it
            // is always true here.
            return TINY - ONE;
        }
    }
    let (x, c, k) = if hx > 0x3fd6_2e42 {
        let (hi, lo, k) = if hx < 0x3FF0_A2B2 {
            if negative {
                (x + LN2_HI, -LN2_LO, -1)
            } else {
                (x - LN2_HI, LN2_LO, 1)
            }
        } else {
            let k = (INV_LN2 * x + if negative { -0.5 } else { 0.5 }) as i32;
            let t = f64::from(k);
            (x - t * LN2_HI, t * LN2_LO, k)
        };
        let reduced = hi - lo;
        (reduced, (hi - reduced) - lo, k)
    } else if hx < 0x3c90_0000 {
        // fdlibm returns `x - ((huge + x) - (huge + x))`, which is `x`.
        return x;
    } else {
        (x, 0.0, 0)
    };
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = ONE + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let t = 3.0 - r1 * hfx;
    let e = hxs * ((r1 - t) / (6.0 - x * t));
    if k == 0 {
        return x - (x * e - hxs);
    }
    let e = (x * (e - c) - c) - hxs;
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        if x < -0.25 {
            return -2.0 * (e - (x + 0.5));
        }
        return ONE + 2.0 * (x - e);
    }
    if k <= -2 || k > 56 {
        let y = ONE - (e - x);
        return add_exponent(y, k) - ONE;
    }
    if k < 20 {
        // 1 - 2 ** -k.
        let t = from_high(0x3ff0_0000 - (0x0020_0000 >> k));
        add_exponent(t - (e - x), k)
    } else {
        // 2 ** -k.
        let t = from_high(((0x3ff - k) as u32) << 20);
        add_exponent(x - (e + t) + ONE, k)
    }
}

/// fdlibm's `__ieee754_sinh(x)`, Java 17's `Math.sinh`.
pub(crate) fn sinh(x: f64) -> f64 {
    const SHUGE: f64 = 1.0e307;
    let jx = high(x);
    let ix = jx & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        return x + x;
    }
    let h = if jx >> 31 != 0 { -0.5 } else { 0.5 };
    if ix < 0x4036_0000 {
        if ix < 0x3e30_0000 {
            // fdlibm tests `shuge + x > one` to raise the inexact flag; it
            // is always true.
            return x;
        }
        let t = expm1(x.abs());
        if ix < 0x3ff0_0000 {
            return h * (2.0 * t - t * t / (t + ONE));
        }
        return h * (t + t / (t + ONE));
    }
    if ix < 0x4086_2E42 {
        return h * exp(x.abs());
    }
    if ix < 0x4086_33CE || (ix == 0x4086_33CE && low(x) <= 0x8fb9_f87d) {
        let w = exp(0.5 * x.abs());
        let t = h * w;
        return t * w;
    }
    x * SHUGE
}

/// fdlibm's `__ieee754_cosh(x)`, Java 17's `Math.cosh`.
pub(crate) fn cosh(x: f64) -> f64 {
    const HALF: f64 = 0.5;
    let ix = high(x) & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        return x * x;
    }
    if ix < 0x3fd6_2e43 {
        let t = expm1(x.abs());
        let w = ONE + t;
        if ix < 0x3c80_0000 {
            return w;
        }
        return ONE + (t * t) / (w + w);
    }
    if ix < 0x4036_0000 {
        let t = exp(x.abs());
        return HALF * t + HALF / t;
    }
    if ix < 0x4086_2E42 {
        return HALF * exp(x.abs());
    }
    if ix < 0x4086_33CE || (ix == 0x4086_33CE && low(x) <= 0x8fb9_f87d) {
        let w = exp(HALF * x.abs());
        let t = HALF * w;
        return t * w;
    }
    HUGE * HUGE
}

/// fdlibm's `tanh(x)`, Java 17's `Math.tanh`.
pub(crate) fn tanh(x: f64) -> f64 {
    let jx = high(x);
    let ix = jx & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        if jx >> 31 == 0 {
            return ONE / x + ONE;
        }
        return ONE / x - ONE;
    }
    let z = if ix < 0x4036_0000 {
        if ix < 0x3c80_0000 {
            return x * (ONE + x);
        }
        if ix >= 0x3ff0_0000 {
            let t = expm1(2.0 * x.abs());
            ONE - 2.0 / (t + 2.0)
        } else {
            let t = expm1(-2.0 * x.abs());
            -t / (t + 2.0)
        }
    } else {
        ONE - TINY
    };
    if jx >> 31 == 0 { z } else { -z }
}

/// fdlibm's `__ieee754_atan2(y, x)`, Java 17's `Math.atan2`.
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if x.to_bits() == ONE.to_bits() {
        return libm::atan(y);
    }
    let (hx, hy) = (high(x), high(y));
    let (ix, iy) = (hx & 0x7fff_ffff, hy & 0x7fff_ffff);
    // 2 * sign(x) + sign(y).
    let m = (hy >> 31) | ((hx >> 30) & 2);
    if y == 0.0 {
        return match m {
            0 | 1 => y,
            2 => PI + TINY,
            _ => -PI - TINY,
        };
    }
    if x == 0.0 {
        return if m & 1 == 1 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }
    if x.is_infinite() {
        return if y.is_infinite() {
            match m {
                0 => PI_O_4 + TINY,
                1 => -PI_O_4 - TINY,
                2 => 3.0 * PI_O_4 + TINY,
                _ => -3.0 * PI_O_4 - TINY,
            }
        } else {
            match m {
                0 => 0.0,
                1 => -0.0,
                2 => PI + TINY,
                _ => -PI - TINY,
            }
        };
    }
    if y.is_infinite() {
        return if m & 1 == 1 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }
    let k = (iy as i32 - ix as i32) >> 20;
    let z = if k > 60 {
        PI_O_2 + 0.5 * PI_LO
    } else if m & 2 == 2 && k < -60 {
        0.0
    } else {
        libm::atan((y / x).abs())
    };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}
