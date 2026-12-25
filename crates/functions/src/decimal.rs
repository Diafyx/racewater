//! DECIMAL arithmetic as Flink does it with `java.math.BigDecimal`.
//!
//! A DECIMAL value is its unscaled integer, an `i128`, with the scale of its
//! type: `1.25` in `DECIMAL(5, 2)` is `125`. Results are computed exactly,
//! then rounded to the result's scale with `HALF_UP` (halves away from
//! zero), as `DecimalData.fromBigDecimal` does; a result with more digits
//! than the result's precision is `None`, which is SQL `NULL` in Flink.

// The casts here move between integer widths on purpose: each is checked
// or bounded by the code around it.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::cmp::Ordering;

use crate::error::EvalError;

/// The precision of the intermediate quotient of a DECIMAL division:
/// Flink divides with `new MathContext(38, HALF_UP)`.
const DIVIDE_DIGITS: u32 = 38;

/// An unsigned integer of any size: 64-bit limbs, the lowest first, with no
/// zero limb at the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Big(Vec<u64>);

impl Big {
    fn zero() -> Self {
        Self(Vec::new())
    }

    fn from_u128(value: u128) -> Self {
        let mut big = Self(vec![value as u64, (value >> 64) as u64]);
        big.trim();
        big
    }

    fn pow10(exponent: u32) -> Self {
        let mut big = Self::from_u128(1);
        big.mul_pow10(exponent);
        big
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    fn mul_small(&mut self, factor: u64) {
        let mut carry = 0_u128;
        for limb in &mut self.0 {
            let product = u128::from(*limb) * u128::from(factor) + carry;
            *limb = product as u64;
            carry = product >> 64;
        }
        if carry > 0 {
            self.0.push(carry as u64);
        }
        self.trim();
    }

    fn add_small(&mut self, addend: u64) {
        self.add_assign(&Self::from_u128(addend.into()));
    }

    fn mul_pow10(&mut self, mut exponent: u32) {
        while exponent > 0 {
            let step = exponent.min(19);
            self.mul_small(10_u64.pow(step));
            exponent -= step;
        }
    }

    fn mul(&self, other: &Self) -> Self {
        let mut limbs = vec![0_u64; self.0.len() + other.0.len()];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0_u128;
            for (j, &b) in other.0.iter().enumerate() {
                let sum = u128::from(a) * u128::from(b) + u128::from(limbs[i + j]) + carry;
                limbs[i + j] = sum as u64;
                carry = sum >> 64;
            }
            limbs[i + other.0.len()] = carry as u64;
        }
        let mut big = Self(limbs);
        big.trim();
        big
    }

    fn add_assign(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        let mut carry = 0_u128;
        for (i, limb) in self.0.iter_mut().enumerate() {
            let sum = u128::from(*limb) + u128::from(other.0.get(i).copied().unwrap_or(0)) + carry;
            *limb = sum as u64;
            carry = sum >> 64;
        }
        if carry > 0 {
            self.0.push(carry as u64);
        }
    }

    /// `self - other`, for `self >= other`.
    fn sub(&self, other: &Self) -> Self {
        let mut limbs = self.0.clone();
        let mut borrow = false;
        for (i, limb) in limbs.iter_mut().enumerate() {
            let (value, under) = limb.overflowing_sub(other.0.get(i).copied().unwrap_or(0));
            let (value, under_borrow) = value.overflowing_sub(u64::from(borrow));
            *limb = value;
            borrow = under || under_borrow;
        }
        let mut big = Self(limbs);
        big.trim();
        big
    }

    fn bit(&self, index: usize) -> bool {
        (self.0[index / 64] >> (index % 64)) & 1 == 1
    }

    fn shift_in(&mut self, bit: bool) {
        let mut carry = u64::from(bit);
        for limb in &mut self.0 {
            let top = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = top;
        }
        if carry > 0 {
            self.0.push(carry);
        }
    }

    /// The quotient and remainder of `self / divisor`, for a divisor that
    /// is not zero.
    fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        let mut quotient = Self(vec![0; self.0.len()]);
        let mut remainder = Self::zero();
        for index in (0..self.0.len() * 64).rev() {
            remainder.shift_in(self.bit(index));
            if remainder >= *divisor {
                remainder = remainder.sub(divisor);
                quotient.0[index / 64] |= 1 << (index % 64);
            }
        }
        quotient.trim();
        (quotient, remainder)
    }

    /// The number of decimal digits; 0 for zero.
    fn digits(&self) -> u32 {
        let mut digits = 0;
        let mut power = Self::from_u128(1);
        while power <= *self {
            power.mul_small(10);
            digits += 1;
        }
        digits
    }

    fn to_u128(&self) -> Option<u128> {
        match self.0.as_slice() {
            [] => Some(0),
            [low] => Some(u128::from(*low)),
            [low, high] => Some(u128::from(*low) | (u128::from(*high) << 64)),
            _ => None,
        }
    }

    fn from_digits(digits: &str) -> Self {
        let mut big = Self::zero();
        for digit in digits.bytes() {
            big.mul_small(10);
            big.add_small(u64::from(digit - b'0'));
        }
        big
    }
}

impl Ord for Big {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A signed value of any size: its sign and its magnitude.
fn split(value: i128) -> (bool, Big) {
    (value < 0, Big::from_u128(value.unsigned_abs()))
}

/// `|value| * 10^exponent`.
fn scaled(value: i128, exponent: u8) -> Big {
    let mut big = Big::from_u128(value.unsigned_abs());
    big.mul_pow10(exponent.into());
    big
}

/// The value `magnitude * 10^-scale` with the sign, rounded `HALF_UP` to
/// `scale_to` digits after the point, or `None` when it has more than
/// `precision` digits then.
fn finish(negative: bool, magnitude: Big, scale: i64, precision: u8, scale_to: u8) -> Option<i128> {
    let target = i64::from(scale_to);
    let magnitude = if magnitude.is_zero() {
        magnitude
    } else if scale <= target {
        let up = target - scale;
        if up > 2 * i64::from(DIVIDE_DIGITS) {
            return None;
        }
        let mut magnitude = magnitude;
        magnitude.mul_pow10(up as u32);
        magnitude
    } else {
        let down = scale - target;
        if down > i64::from(magnitude.digits()) {
            // Less than a tenth of the last digit kept: rounds to zero.
            Big::zero()
        } else {
            let unit = Big::pow10(down as u32);
            let (mut quotient, remainder) = magnitude.div_rem(&unit);
            let mut twice = remainder;
            twice.mul_small(2);
            if twice >= unit {
                quotient.add_small(1);
            }
            quotient
        }
    };
    if magnitude.digits() > u32::from(precision) {
        return None;
    }
    // At most 38 digits, so below 2^127.
    let value = magnitude.to_u128()? as i128;
    Some(if negative { -value } else { value })
}

/// `value` of scale `scale` as `DECIMAL(precision, scale_to)`: a DECIMAL to
/// DECIMAL cast, or an integer (scale 0) to DECIMAL.
pub(crate) fn rescale(value: i128, scale: u8, precision: u8, scale_to: u8) -> Option<i128> {
    let (negative, magnitude) = split(value);
    finish(negative, magnitude, scale.into(), precision, scale_to)
}

/// `a + b`, each with its scale, as `DECIMAL(precision, scale_to)`.
pub(crate) fn add(a: (i128, u8), b: (i128, u8), precision: u8, scale_to: u8) -> Option<i128> {
    let scale = a.1.max(b.1);
    let left = scaled(a.0, scale - a.1);
    let right = scaled(b.0, scale - b.1);
    let (negative, magnitude) = match (a.0 < 0, b.0 < 0) {
        (same_a, same_b) if same_a == same_b => {
            let mut sum = left;
            sum.add_assign(&right);
            (same_a, sum)
        }
        (negative_a, _) => {
            if left >= right {
                (negative_a, left.sub(&right))
            } else {
                (!negative_a, right.sub(&left))
            }
        }
    };
    finish(negative, magnitude, scale.into(), precision, scale_to)
}

/// `a - b`, each with its scale, as `DECIMAL(precision, scale_to)`.
pub(crate) fn subtract(a: (i128, u8), b: (i128, u8), precision: u8, scale_to: u8) -> Option<i128> {
    // An unscaled value has at most 38 digits, so it can be negated.
    add(a, (-b.0, b.1), precision, scale_to)
}

/// `a * b`, each with its scale, as `DECIMAL(precision, scale_to)`.
pub(crate) fn multiply(a: (i128, u8), b: (i128, u8), precision: u8, scale_to: u8) -> Option<i128> {
    let product = split(a.0).1.mul(&split(b.0).1);
    let negative = (a.0 < 0) != (b.0 < 0);
    finish(
        negative,
        product,
        i64::from(a.1) + i64::from(b.1),
        precision,
        scale_to,
    )
}

/// `a / b`, each with its scale, as `DECIMAL(precision, scale_to)`.
///
/// Flink first rounds the quotient to 38 significant digits, then to the
/// result's scale, both `HALF_UP`.
///
/// # Errors
///
/// A division by zero, which fails the job in Flink.
pub(crate) fn divide(
    a: (i128, u8),
    b: (i128, u8),
    precision: u8,
    scale_to: u8,
) -> Result<Option<i128>, EvalError> {
    if b.0 == 0 {
        return Err(EvalError::job_fails(
            "DECIMAL division by zero (java.lang.ArithmeticException)",
        ));
    }
    if a.0 == 0 {
        return Ok(Some(0));
    }
    let (negative_a, dividend) = split(a.0);
    let (negative_b, divisor) = split(b.0);
    // Enough digits that the quotient has at least 40, so rounding it to
    // 38 sees the first digit it drops.
    let shift = (40 + i64::from(divisor.digits()) - i64::from(dividend.digits())).max(0);
    let mut numerator = dividend;
    numerator.mul_pow10(shift as u32);
    let (quotient, _) = numerator.div_rem(&divisor);
    let drop = quotient.digits() - DIVIDE_DIGITS;
    let unit = Big::pow10(drop);
    let (mut rounded, remainder) = quotient.div_rem(&unit);
    let mut twice = remainder;
    twice.mul_small(2);
    if twice >= unit {
        rounded.add_small(1);
    }
    // a / b = (A / B) * 10^(b.scale - a.scale), and the quotient holds
    // A * 10^shift / B without its last `drop` digits.
    let scale = shift + i64::from(a.1) - i64::from(b.1) - i64::from(drop);
    Ok(finish(
        negative_a != negative_b,
        rounded,
        scale,
        precision,
        scale_to,
    ))
}

/// `a % b`, each with its scale, as `DECIMAL(precision, scale_to)`. The
/// sign is the sign of `a`.
///
/// # Errors
///
/// A division by zero, and an integer quotient of more than 38 digits,
/// which `BigDecimal.remainder` cannot compute with 38 digits: both fail
/// the job in Flink.
pub(crate) fn remainder(
    a: (i128, u8),
    b: (i128, u8),
    precision: u8,
    scale_to: u8,
) -> Result<Option<i128>, EvalError> {
    if b.0 == 0 {
        return Err(EvalError::job_fails(
            "DECIMAL modulo by zero (java.lang.ArithmeticException)",
        ));
    }
    let scale = a.1.max(b.1);
    let (quotient, rest) = scaled(a.0, scale - a.1).div_rem(&scaled(b.0, scale - b.1));
    if quotient.digits() > DIVIDE_DIGITS {
        return Err(EvalError::job_fails(
            "DECIMAL modulo whose quotient has more than 38 digits \
             (java.lang.ArithmeticException: Division impossible)",
        ));
    }
    Ok(finish(a.0 < 0, rest, scale.into(), precision, scale_to))
}

/// Compares two DECIMAL values, each with its scale, exactly.
pub(crate) fn compare(a: (i128, u8), b: (i128, u8)) -> Ordering {
    let scale = a.1.max(b.1);
    let left = scaled(a.0, scale - a.1);
    let right = scaled(b.0, scale - b.1);
    match (a.0 < 0, b.0 < 0) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => left.cmp(&right),
        (true, true) => right.cmp(&left),
    }
}

/// The largest precision of a DECIMAL that Flink keeps in a `long`
/// (`DecimalData.MAX_COMPACT_PRECISION`).
const MAX_COMPACT_PRECISION: u8 = 18;

/// A DECIMAL of type `DECIMAL(precision, scale)` as an `f64`, as Flink's
/// `DecimalDataUtils.doubleValue` computes it (release-2.3.1,
/// `flink-table/flink-table-runtime/src/main/java/org/apache/flink/table/data/DecimalDataUtils.java`):
///
/// - precision up to 18 (`isCompact`): `((double) longVal) / POW10[scale]`,
///   two roundings: the unscaled `long` to the nearest `double`, then the
///   division by `10^scale` (exact as a `double` up to `10^18`);
/// - a larger precision: `BigDecimal.doubleValue`, the nearest `double` of
///   the exact value.
///
/// Every DECIMAL to FLOAT or DOUBLE conversion goes through it: casts,
/// comparisons with FLOAT or DOUBLE, and arithmetic with them.
pub(crate) fn to_f64(value: i128, precision: u8, scale: u8) -> f64 {
    if precision <= MAX_COMPACT_PRECISION {
        // A compact value has at most 18 digits, so it fits an i64; the
        // casts round to nearest, ties to even, as Java's do.
        #[allow(clippy::cast_precision_loss)] // Java's (double) long
        let unscaled = value as i64 as f64;
        #[allow(clippy::cast_precision_loss)] // 10^18 and below are exact
        let divisor = 10_i64.pow(u32::from(scale.min(MAX_COMPACT_PRECISION))) as f64;
        unscaled / divisor
    } else {
        // Rust's parser rounds correctly, as Java does.
        format!("{value}e-{scale}").parse().unwrap_or(f64::NAN)
    }
}

/// The integer part, toward zero, as its lowest 64 bits: Flink's
/// `setScale(0, DOWN).longValue()`.
pub(crate) fn truncate(value: i128, scale: u8) -> i64 {
    // The scale is at most 38, so 10^scale fits.
    (value / 10_i128.pow(scale.into())) as i64
}

/// A FLOAT or DOUBLE as `DECIMAL(precision, scale_to)`, as Flink's
/// `BigDecimal.valueOf(double)`: from the shortest digits that give the
/// value back.
///
/// # Errors
///
/// NaN and the infinities: Java throws for them, and what Flink does then
/// is not checked yet. Values outside 0.001 <= |x| < 10^7, other than zero,
/// and exact ties: Java 17's digits may differ from the shortest (see
/// [`crate::java`]).
pub(crate) fn from_f64(value: f64, precision: u8, scale_to: u8) -> Result<Option<i128>, EvalError> {
    if !value.is_finite() {
        return Err(EvalError::not_supported(format!(
            "CAST of {} to DECIMAL",
            crate::java::special(value).unwrap_or_default()
        )));
    }
    // Flink takes the digits of Double.toString.
    if let Err(why) = crate::java::double_to_string(value) {
        return Err(crate::java::unknown_text(
            "CAST to DECIMAL of the DOUBLE",
            value,
            why,
        ));
    }
    let (negative, digits, exponent) = crate::java::shortest_digits(value);
    // value = digits * 10^(exponent - (len - 1))
    let scale = i64::try_from(digits.len()).unwrap_or(i64::MAX) - 1 - i64::from(exponent);
    Ok(finish(
        negative,
        Big::from_digits(&digits),
        scale,
        precision,
        scale_to,
    ))
}

/// A string as `DECIMAL(precision, scale_to)`, as Flink's
/// `BinaryStringDataUtil.toDecimal`: blanks and control characters around
/// the number are skipped, an exponent is allowed, and the value is rounded
/// `HALF_UP`.
///
/// # Errors
///
/// Text that is not a number, and a value with too many digits: both fail
/// the job in Flink (`NumberFormatException`).
pub(crate) fn parse(text: &str, precision: u8, scale_to: u8) -> Result<i128, EvalError> {
    let fail = || {
        EvalError::job_fails(format!(
            "CAST of '{text}' to DECIMAL({precision}, {scale_to}) (java.lang.NumberFormatException)"
        ))
    };
    let number = text.trim_matches(|c: char| c <= ' ' || c == '\u{7f}');
    let (negative, rest) = match number.as_bytes().first() {
        Some(b'-') => (true, &number[1..]),
        Some(b'+') => (false, &number[1..]),
        _ => (false, number),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(at) => (&rest[..at], Some(&rest[at + 1..])),
        None => (rest, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() + fraction.len() == 0 || !all_digits(whole) || !all_digits(fraction) {
        return Err(fail());
    }
    let exponent: i64 = match exponent {
        None => 0,
        Some(e) => {
            let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
            if digits.is_empty() || !all_digits(digits) {
                return Err(fail());
            }
            // A longer exponent is far outside any DECIMAL: keep its sign.
            let magnitude: i64 = digits.parse().unwrap_or(1_000_000);
            if e.starts_with('-') {
                -magnitude
            } else {
                magnitude
            }
        }
    };
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    let scale = i64::try_from(fraction.len()).unwrap_or(i64::MAX) - exponent;
    finish(
        negative,
        Big::from_digits(digits),
        scale,
        precision,
        scale_to,
    )
    .ok_or_else(fail)
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::{
        Big, add, compare, divide, from_f64, multiply, parse, remainder, rescale, subtract, to_f64,
        truncate,
    };
    use crate::error::EvalErrorKind;

    const MAX38: i128 = 99_999_999_999_999_999_999_999_999_999_999_999_999;

    #[test]
    fn big_integers_compute_exactly() {
        let a = Big::from_u128(u128::MAX);
        let product = a.mul(&a);
        assert_eq!(product.0.len(), 4);
        let (quotient, rest) = product.div_rem(&a);
        assert_eq!(quotient, a);
        assert!(rest.is_zero());
        assert_eq!(Big::pow10(40).digits(), 41);
        assert_eq!(Big::zero().digits(), 0);
        assert_eq!(Big::pow10(40).to_u128(), None);
        assert_eq!(Big::zero().to_u128(), Some(0));
        assert_eq!(Big::from_u128(7).to_u128(), Some(7));
        let big = Big::pow10(30);
        assert_eq!(big.sub(&Big::from_u128(1)).digits(), 30);
        let mut sum = Big::from_u128(u128::MAX);
        sum.add_small(1);
        assert_eq!(sum.0, vec![0, 0, 1]);
        assert_eq!(Big::from_digits("00123").to_u128(), Some(123));
        assert!(Big::from_u128(2) > Big::from_u128(1));
        assert_eq!(
            Big::from_u128(5).partial_cmp(&Big::from_u128(5)),
            Some(Ordering::Equal)
        );
    }

    #[test]
    fn rounding_is_half_up_and_overflow_is_none() {
        // 0.125 to two digits: 0.13, and -0.125: -0.13.
        assert_eq!(rescale(125, 3, 5, 2), Some(13));
        assert_eq!(rescale(-125, 3, 5, 2), Some(-13));
        assert_eq!(rescale(124, 3, 5, 2), Some(12));
        // 2.5 to no digits: 3.
        assert_eq!(rescale(25, 1, 2, 0), Some(3));
        assert_eq!(rescale(-25, 1, 2, 0), Some(-3));
        // Scale up.
        assert_eq!(rescale(7, 0, 5, 2), Some(700));
        // 1000 does not fit DECIMAL(4, 1).
        assert_eq!(rescale(1000, 0, 4, 1), None);
        assert_eq!(rescale(999, 0, 4, 1), Some(9990));
        assert_eq!(rescale(0, 0, 1, 0), Some(0));
        // Far below the last digit kept.
        assert_eq!(rescale(4, 38, 38, 0), Some(0));
        // 0.5 at the edge: exactly as many digits dropped as there are.
        assert_eq!(rescale(5, 1, 1, 0), Some(1));
        // Scaling up very far overflows.
        assert_eq!(super::finish(false, Big::from_u128(1), -100, 38, 0), None);
        assert_eq!(rescale(MAX38, 0, 38, 0), Some(MAX38));
        assert_eq!(rescale(MAX38, 0, 38, 1), None);
    }

    #[test]
    fn addition_and_subtraction() {
        // 1.00 + 0.105 as DECIMAL(12, 3).
        assert_eq!(add((100, 2), (105, 3), 12, 3), Some(1105));
        assert_eq!(add((-100, 2), (105, 3), 12, 3), Some(-895));
        assert_eq!(add((100, 2), (-105, 3), 12, 3), Some(895));
        assert_eq!(add((-100, 2), (-105, 3), 12, 3), Some(-1105));
        // -0.105 + 1.00 = 0.895: the operand of the larger scale first.
        assert_eq!(add((-105, 3), (100, 2), 12, 3), Some(895));
        assert_eq!(add((105, 3), (-100, 2), 12, 3), Some(-895));
        // -0.105 + 0.100 = -0.005, with equal scales.
        assert_eq!(add((-105, 3), (100, 3), 12, 3), Some(-5));
        // Equal magnitudes of both signs give zero.
        assert_eq!(add((-100, 2), (1, 0), 12, 2), Some(0));
        assert_eq!(subtract((100, 2), (10, 0), 13, 2), Some(-900));
        assert_eq!(
            subtract((-5, 2), (-2_147_483_648, 0), 13, 2),
            Some(214_748_364_795)
        );
        assert_eq!(
            subtract((125, 2), (2_147_483_647, 0), 13, 2),
            Some(-214_748_364_575)
        );
        // A borrow across the 64-bit limbs: 2^64 - 0.01.
        let limb = i128::from(u64::MAX) + 1;
        assert_eq!(subtract((limb, 0), (1, 2), 38, 2), Some(limb * 100 - 1));
        assert_eq!(subtract((1, 2), (limb, 0), 38, 2), Some(1 - limb * 100));
        assert_eq!(add((MAX38, 0), (1, 0), 38, 0), None);
        assert_eq!(add((MAX38, 0), (-1, 0), 38, 0), Some(MAX38 - 1));
    }

    #[test]
    fn multiplication() {
        assert_eq!(multiply((100, 2), (125, 2), 14, 4), Some(12500));
        assert_eq!(multiply((-100, 2), (125, 2), 14, 4), Some(-12500));
        assert_eq!(multiply((MAX38, 0), (2, 0), 38, 0), None);
        assert_eq!(multiply((MAX38, 0), (-1, 0), 38, 0), Some(-MAX38));
        // A product rounded to fewer digits: 0.15 * 0.5 = 0.075 -> 0.08.
        assert_eq!(multiply((15, 2), (5, 1), 5, 2), Some(8));
    }

    #[test]
    fn division_rounds_twice() {
        // 1.00 / 3 as DECIMAL(21, 13).
        assert_eq!(
            divide((100, 2), (3, 0), 21, 13),
            Ok(Some(3_333_333_333_333))
        );
        assert_eq!(
            divide((200, 2), (3, 0), 21, 13),
            Ok(Some(6_666_666_666_667))
        );
        assert_eq!(
            divide((-200, 2), (3, 0), 21, 13),
            Ok(Some(-6_666_666_666_667))
        );
        assert_eq!(
            divide((200, 2), (-3, 0), 21, 13),
            Ok(Some(-6_666_666_666_667))
        );
        assert_eq!(divide((0, 2), (3, 0), 21, 13), Ok(Some(0)));
        // 1 / 6 as DECIMAL(38, 10).
        assert_eq!(
            divide((10_000_000_000, 10), (6, 0), 38, 10),
            Ok(Some(1_666_666_667))
        );
        // An exact quotient.
        assert_eq!(divide((1, 0), (8, 0), 10, 3), Ok(Some(125)));
        // A huge quotient that does not fit.
        assert_eq!(divide((MAX38, 0), (1, 38), 38, 0), Ok(None));
        // 10^38 has 39 digits.
        assert_eq!(divide((MAX38, 0), (MAX38, 38), 38, 0), Ok(None));
        // A quotient of exactly 38 digits.
        assert_eq!(
            divide((MAX38, 0), (3, 0), 38, 0),
            Ok(Some(33_333_333_333_333_333_333_333_333_333_333_333_333))
        );
        let error = divide((1, 0), (0, 0), 10, 0).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::JobFails);
    }

    #[test]
    fn remainder_keeps_the_sign_of_the_dividend() {
        // 2.500 % 1.5 = 1.000 as DECIMAL(4, 3).
        assert_eq!(remainder((2500, 3), (15, 1), 4, 3), Ok(Some(1000)));
        assert_eq!(remainder((-2500, 3), (15, 1), 4, 3), Ok(Some(-1000)));
        assert_eq!(remainder((2500, 3), (-15, 1), 4, 3), Ok(Some(1000)));
        assert_eq!(
            remainder((1, 0), (0, 0), 4, 3).unwrap_err().kind(),
            EvalErrorKind::JobFails
        );
        assert_eq!(
            remainder((MAX38, 0), (1, 38), 38, 38).unwrap_err().kind(),
            EvalErrorKind::JobFails
        );
    }

    #[test]
    fn comparison_is_exact() {
        assert_eq!(compare((100, 2), (1, 0)), Ordering::Equal);
        assert_eq!(compare((-1, 0), (1, 0)), Ordering::Less);
        assert_eq!(compare((1, 0), (-1, 0)), Ordering::Greater);
        assert_eq!(compare((-150, 2), (-1, 0)), Ordering::Less);
        assert_eq!(compare((150, 2), (1, 0)), Ordering::Greater);
        assert_eq!(compare((0, 0), (0, 5)), Ordering::Equal);
    }

    #[test]
    fn conversions() {
        assert!((to_f64(125, 3, 2) - 1.25).abs() < f64::EPSILON);
        assert!((to_f64(-125, 38, 2) + 1.25).abs() < f64::EPSILON);
        assert_eq!(truncate(-199, 2), -1);
        assert_eq!(truncate(199, 2), 1);
        // The lowest 64 bits of a value beyond BIGINT.
        assert_eq!(truncate(i128::from(u64::MAX) + 2, 0), 1);
        assert_eq!(from_f64(0.125, 5, 2), Ok(Some(13)));
        assert_eq!(from_f64(-0.125, 5, 2), Ok(Some(-13)));
        assert_eq!(from_f64(1e6, 5, 2), Ok(None));
        assert_eq!(from_f64(-9_999_999.5, 10, 0), Ok(Some(-10_000_000)));
        let error = from_f64(1e10, 15, 2).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert!(
            error
                .message()
                .starts_with("CAST to DECIMAL of the DOUBLE 1e10")
        );
        assert!(from_f64(0.000_9, 5, 4).is_err());
        assert_eq!(from_f64(0.001, 5, 4), Ok(Some(10)));
        assert_eq!(from_f64(0.0, 5, 2), Ok(Some(0)));
        assert_eq!(from_f64(0.1, 38, 20), Ok(Some(10_i128.pow(19))));
        let error = from_f64(f64::NAN, 5, 2).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert_eq!(error.message(), "CAST of NaN to DECIMAL");
    }

    #[test]
    fn decimal_to_double_rounds_twice_when_compact() {
        // 2^53 + 1 does not fit a double: as a long it becomes 2^53 (ties to
        // even), and 2^53 / 100 rounds to 90071992547409.921875. The exact
        // value 90071992547409.93 is nearest to 90071992547409.9375.
        // Doubles there are multiples of 1/64: .921875 is 59/64, .9375 60/64.
        let unscaled = (1_i128 << 53) + 1;
        let twice = 5_764_607_523_034_235.0 / 64.0;
        let nearest = 5_764_607_523_034_236.0 / 64.0;
        assert_eq!(to_f64(unscaled, 18, 2), twice);
        assert_eq!(to_f64(-unscaled, 18, 2), -twice);
        assert_eq!(to_f64(unscaled, 19, 2), nearest);
        assert_eq!(to_f64(-unscaled, 38, 2), -nearest);
        assert_eq!(
            to_f64(unscaled, 38, 2),
            "90071992547409.93".parse::<f64>().unwrap_or_default()
        );
        // Below 2^53 both give the nearest double.
        assert_eq!(to_f64(1, 18, 1), 0.1);
        assert_eq!(to_f64(1, 19, 1), 0.1);
        // The largest compact values and scales: 10^18 - 1 as a double is
        // 10^18.
        assert_eq!(to_f64(999_999_999_999_999_999, 18, 18), 1.0);
        assert_eq!(to_f64(999_999_999_999_999_999, 18, 0), 1e18);
        assert_eq!(to_f64(0, 18, 5), 0.0);
    }

    #[test]
    fn strings_parse_as_flink_does() {
        assert_eq!(parse(" 2.5 ", 3, 0), Ok(3));
        assert_eq!(parse("\t-2.5\n", 3, 0), Ok(-3));
        assert_eq!(parse("0.125", 3, 2), Ok(13));
        assert_eq!(parse("+1e2", 5, 1), Ok(1000));
        assert_eq!(parse("1E-2", 5, 2), Ok(1));
        assert_eq!(parse("1.", 5, 0), Ok(1));
        assert_eq!(parse(".5", 5, 1), Ok(5));
        assert_eq!(parse("1e-999999999999999999999", 5, 1), Ok(0));
        for bad in ["", "-", "abc", "1.2.3", "1e", "1e+", "1ex", "1 2", "1000"] {
            let error = parse(bad, 3, 0).unwrap_err();
            assert_eq!(error.kind(), EvalErrorKind::JobFails, "{bad}");
        }
        assert!(parse("1e999999999999999999999", 5, 1).is_err());
    }
}
