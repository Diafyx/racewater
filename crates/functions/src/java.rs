//! Numbers as text, and text as numbers, the way Flink's Java code does it.
//! Public are FLOAT and DOUBLE as Java's `Float.toString` and
//! `Double.toString` write them ([`float_to_string`], [`double_to_string`]),
//! and DECIMAL as `BigDecimal.toString` writes it ([`decimal_to_string`]).
//!
//! A cast to a string and the print sink of `racewater-connectors` both use
//! this text. It is given
//! only where racewater is known to match Java 17, the Java of the Flink
//! 2.3.1 image: zero, NaN, the infinities, and values from `10^-3` up to
//! below `10^7`, which Java writes plainly. There, Java's digits equal the
//! shortest digits that read back as the same value, which Rust gives
//! (checked against Java 17 by `compat/floats/`). Outside, Java 17 writes
//! `d.dddE[-]n` with digits that are often not the shortest (JDK-4511638,
//! fixed in Java 19), so racewater gives no text.
//!
//! A value can lie exactly halfway between two shortest digit strings that
//! both read back as it: the FLOAT 473119.625 lies halfway between
//! `473119.62` and `473119.63`. Java 17 and Rust then sometimes pick
//! different strings (Java writes `473119.62`, Rust `473119.63`), so
//! racewater gives no text for such an exact tie, FLOAT or DOUBLE. When
//! more than one shortest string reads back but the value is not halfway
//! between two of them, both pick the nearest one, and racewater gives it.

use crate::error::EvalError;

/// The smallest absolute DOUBLE value that Java writes plainly, not as
/// `9.99E-4`.
const PLAIN_FROM: f64 = 1e-3;

/// The absolute DOUBLE value from which Java writes `1.0E7` and not plainly.
const PLAIN_TO: f64 = 1e7;

/// Digits after the point that give the exact decimal value of any f32 or
/// f64 in `{:e}` form: an f64 has at most 767 significant digits.
const EXACT_DIGITS: usize = 800;

/// Digits after the point that give the exact decimal value of any f32 or
/// f64 in plain form: the smallest f64 above zero is `2^-1074`.
const EXACT_FRACTION_DIGITS: usize = 1074;

/// Why racewater gives no FLOAT or DOUBLE text for a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoText {
    /// The value is outside `0.001 <= |x| < 10^7` and is not zero, NaN or
    /// an infinity: Java 17 writes it in scientific notation, often with
    /// digits that are not the shortest.
    OutsidePlainRange,
    /// The value lies exactly halfway between two shortest digit strings
    /// that both read back as it: Java 17 may pick the other one.
    ExactTie,
}

/// The text of `Float.toString(value)`: the shortest digits of the FLOAT,
/// not of the DOUBLE it widens to.
///
/// # Errors
///
/// A [`NoText`] if racewater cannot be sure to write the same text as Java
/// 17: a value outside `0.001 <= |x| < 10^7` other than zero, NaN and the
/// infinities, or an exact tie (see the [module docs](self)).
pub fn float_to_string(value: f32) -> Result<String, NoText> {
    if let Some(text) = special(value.into()) {
        return Ok(text);
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return Ok(format!("{sign}0.0"));
    }
    // The bounds as f32 values: 1e-3 as an f32 is a little above 1e-3, and
    // Java writes it as 0.001.
    let abs = value.abs();
    if !(1e-3_f32..1e7_f32).contains(&abs) {
        return Err(NoText::OutsidePlainRange);
    }
    let shortest = format!("{abs:e}");
    let tie = is_exact_tie(&shortest, &format!("{abs:.EXACT_DIGITS$e}"), |text| {
        text.parse::<f32>() == Ok(abs)
    });
    if tie {
        return Err(NoText::ExactTie);
    }
    Ok(layout(sign, &shortest))
}

/// The text of `Double.toString(value)`.
///
/// # Errors
///
/// A [`NoText`] if racewater cannot be sure to write the same text as Java
/// 17: a value outside `0.001 <= |x| < 10^7` other than zero, NaN and the
/// infinities, or an exact tie (see the [module docs](self)).
pub fn double_to_string(value: f64) -> Result<String, NoText> {
    if let Some(text) = special(value) {
        return Ok(text);
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return Ok(format!("{sign}0.0"));
    }
    let abs = value.abs();
    if !(PLAIN_FROM..PLAIN_TO).contains(&abs) {
        return Err(NoText::OutsidePlainRange);
    }
    let shortest = format!("{abs:e}");
    let tie = is_exact_tie(&shortest, &format!("{abs:.EXACT_DIGITS$e}"), |text| {
        text.parse::<f64>() == Ok(abs)
    });
    if tie {
        return Err(NoText::ExactTie);
    }
    Ok(layout(sign, &shortest))
}

/// The exact decimal value of a finite FLOAT or DOUBLE (an f32 widens to
/// the same value), plainly and without trailing zeros: the FLOAT tie
/// `473119.625`, the DOUBLE tie `8388608.0009765625`, `-2` for -2.0.
#[must_use]
pub fn exact_decimal(value: f64) -> String {
    let text = format!("{value:.EXACT_FRACTION_DIGITS$}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The error for a FLOAT or DOUBLE value that has no text: see
/// [`float_to_string`] and [`double_to_string`]. An exact tie is named with
/// its [`exact_decimal`] value, any other value with its own shortest
/// digits in `{:e}` form (a FLOAT's, not those of the DOUBLE it widens to).
pub(crate) fn unknown_text<T>(what: &str, value: T, why: NoText) -> EvalError
where
    T: Into<f64> + std::fmt::LowerExp,
{
    let message = match why {
        NoText::OutsidePlainRange => format!(
            "{what} {value:e}: Java 17 may print it with other digits than racewater \
             outside 0.001 <= |x| < 10^7"
        ),
        NoText::ExactTie => format!(
            "{what} {}: Java 17 may print it with other digits than racewater when it lies \
             exactly halfway between two shortest digit strings that both read back as it",
            exact_decimal(value.into())
        ),
    };
    EvalError::not_supported(message)
}

/// Whether a positive finite value lies exactly halfway between two strings
/// with its fewest significant digits that both read back as it.
///
/// `shortest` is the value's shortest digits in Rust's `{:e}` form,
/// `exact` its exact decimal value in `{:e}` form (trailing zeros allowed),
/// and `reads_back` whether a text such as `47311962e-2` reads back as the
/// value. Only digit strings are compared, so nothing is rounded: the value
/// is a tie when its exact digits are one more than the shortest ones and
/// end in 5, and the two strings around it both read back.
fn is_exact_tie(shortest: &str, exact: &str, reads_back: impl Fn(&str) -> bool) -> bool {
    let shortest_len = significant_digits(shortest).0.len();
    let (digits, exponent) = significant_digits(exact);
    if digits.len() != shortest_len + 1 || !digits.ends_with('5') {
        return false;
    }
    let low: u64 = digits[..shortest_len].parse().unwrap_or(0);
    let scale = i64::from(exponent) - i64::try_from(shortest_len).unwrap_or(0) + 1;
    reads_back(&format!("{low}e{scale}")) && reads_back(&format!("{}e{scale}", low + 1))
}

/// The significant digits of a number in `{:e}` form without trailing
/// zeros, and its exponent: `("125", 2)` for `1.2500e2`.
fn significant_digits(scientific: &str) -> (String, i32) {
    let (digits, exponent) = split_scientific(scientific);
    (digits.trim_end_matches('0').to_owned(), exponent)
}

/// The digits of `text`, Rust's `{:e}` form of a positive number such as
/// `1.25e-3`, without the point, and the exponent of the first digit.
fn split_scientific(text: &str) -> (String, i32) {
    let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
    (mantissa.replace('.', ""), exponent.parse().unwrap_or(0))
}

/// The sign, the shortest digits and the exponent of the first digit of a
/// finite `value`: `0.125` is `(false, "125", -1)`.
pub(crate) fn shortest_digits(value: f64) -> (bool, String, i32) {
    let (digits, exponent) = split_scientific(&format!("{:e}", value.abs()));
    (value.is_sign_negative(), digits, exponent)
}

/// Lays out the shortest digits of a number from `10^-3` up to below
/// `10^7`, given in Rust's `{:e}` form such as `1.25e-2`, plainly, as Java
/// does: `0.0125`, `100.0`, with at least one digit after the point.
fn layout(sign: &str, scientific: &str) -> String {
    let (digits, exponent) = split_scientific(scientific);
    if let Ok(whole_digits) = usize::try_from(exponent) {
        let whole_digits = whole_digits + 1;
        if digits.len() > whole_digits {
            let (whole, fraction) = digits.split_at(whole_digits);
            format!("{sign}{whole}.{fraction}")
        } else {
            format!("{sign}{digits:0<whole_digits$}.0")
        }
    } else {
        let zeros = "0".repeat(exponent.unsigned_abs() as usize - 1);
        format!("{sign}0.{zeros}{digits}")
    }
}

/// Java's text for NaN and the infinities; `None` for other values.
pub(crate) fn special(value: f64) -> Option<String> {
    if value.is_nan() {
        Some("NaN".to_owned())
    } else if value.is_infinite() {
        Some(if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned())
    } else {
        None
    }
}

/// The text of `BigDecimal.toString()` for the value `unscaled * 10^-scale`.
///
/// Plain, as `decimal_to_plain_string` gives it, when the scale is not negative
/// and the adjusted exponent is at least -6; otherwise scientific, such as
/// `0E-10` or `1.5E+3`.
#[must_use]
pub fn decimal_to_string(unscaled: i128, scale: i8) -> String {
    let coefficient = unscaled.unsigned_abs().to_string();
    let len = i32::try_from(coefficient.len()).unwrap_or(i32::MAX);
    let adjusted = len - 1 - i32::from(scale);
    if let Ok(scale) = u8::try_from(scale)
        && adjusted >= -6
    {
        return decimal_to_plain_string(unscaled, scale);
    }
    let sign = if unscaled < 0 { "-" } else { "" };
    let (first, rest) = coefficient.split_at(1);
    let point = if rest.is_empty() { "" } else { "." };
    // The adjusted exponent is never 0 here: either the scale is negative,
    // so it is positive, or it is below -6.
    let plus = if adjusted > 0 { "+" } else { "" };
    format!("{sign}{first}{point}{rest}E{plus}{adjusted}")
}

/// The text of `BigDecimal.toPlainString()` for the value
/// `unscaled * 10^-scale`: every digit of the scale, and no exponent. This
/// is the text of a DECIMAL in a cast to a string.
pub(crate) fn decimal_to_plain_string(unscaled: i128, scale: u8) -> String {
    let digits = unscaled.unsigned_abs().to_string();
    let sign = if unscaled < 0 { "-" } else { "" };
    let scale = usize::from(scale);
    if scale == 0 {
        return format!("{sign}{digits}");
    }
    let padded = format!("{digits:0>width$}", width = scale + 1);
    let (whole, fraction) = padded.split_at(padded.len() - scale);
    format!("{sign}{whole}.{fraction}")
}

/// Why text is not a FLOAT or DOUBLE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotANumber {
    /// Java does not read it either.
    Invalid,
    /// A hexadecimal number, which Java reads and racewater does not yet.
    Hexadecimal,
}

/// `text` as Java's `Double.parseDouble` and `Float.parseFloat` read it,
/// in the form Rust's parser reads: characters up to the space are skipped
/// around it, a `NaN` or `Infinity` may have a sign, and a decimal number
/// may end with `f`, `F`, `d` or `D`.
pub(crate) fn float_text(text: &str) -> Result<String, NotANumber> {
    let text = text.trim_matches(|c: char| c <= ' ');
    let (sign, body) = match text.as_bytes().first() {
        Some(b'-') => ("-", &text[1..]),
        Some(b'+') => ("", &text[1..]),
        _ => ("", text),
    };
    match body {
        "NaN" => return Ok("NaN".to_owned()),
        "Infinity" => return Ok(format!("{sign}inf")),
        _ => {}
    }
    if body.starts_with("0x") || body.starts_with("0X") {
        return Err(NotANumber::Hexadecimal);
    }
    let body = body.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(body);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let exponent_ok = exponent.is_none_or(|e| {
        let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
        !digits.is_empty() && all_digits(digits)
    });
    if whole.len() + fraction.len() == 0
        || !all_digits(whole)
        || !all_digits(fraction)
        || !exponent_ok
    {
        return Err(NotANumber::Invalid);
    }
    Ok(format!("{sign}{body}"))
}

/// `text` as an integer between `min` and `max`, as Flink's
/// `BinaryStringDataUtil.toLong` and `toInt` read it after cutting the
/// spaces around it: an optional sign, digits, and a fractional part that
/// is checked and dropped. `"1.9"` is 1, and `"."` is 0.
pub(crate) fn parse_integer(text: &str, min: i64, max: i64) -> Option<i64> {
    let bytes = text.trim_matches(' ').as_bytes();
    let (negative, start) = match bytes.first()? {
        b'-' => (true, 1),
        b'+' => (false, 1),
        _ => (false, 0),
    };
    if start == bytes.len() {
        return None;
    }
    let mut value = 0_i128;
    let mut rest = &bytes[start..];
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte == b'.' {
            break;
        }
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i128::from(byte - b'0');
        if value > i128::from(u64::MAX) {
            return None;
        }
    }
    if !rest.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value = i64::try_from(if negative { -value } else { value }).ok()?;
    (min..=max).contains(&value).then_some(value)
}

/// `text` as a BOOLEAN, as Flink's `BinaryStringDataUtil.toBoolean` reads
/// it: in any case, `t`, `true`, `y`, `yes` and `1` are true, and `f`,
/// `false`, `n`, `no` and `0` are false. Spaces are not skipped.
pub(crate) fn parse_boolean(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "t" | "true" | "y" | "yes" | "1" => Some(true),
        "f" | "false" | "n" | "no" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::error::EvalErrorKind;

    use super::{
        NoText, NotANumber, decimal_to_plain_string, decimal_to_string, double_to_string,
        exact_decimal, float_text, float_to_string, parse_boolean, parse_integer, shortest_digits,
        unknown_text,
    };

    /// The f64 next to `value`, towards zero (`-1`) or away from it (`1`).
    fn next_f64(value: f64, step: i64) -> f64 {
        f64::from_bits(value.to_bits().wrapping_add_signed(step))
    }

    fn next_f32(value: f32, step: i32) -> f32 {
        f32::from_bits(value.to_bits().wrapping_add_signed(step))
    }

    fn sign_text(sign: f64) -> &'static str {
        if sign < 0.0 { "-" } else { "" }
    }

    #[test]
    fn doubles_print_as_java_does() {
        let cases = [
            (1.0, "1.0"),
            (-2.0, "-2.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (0.5, "0.5"),
            (100.0, "100.0"),
            (123.456, "123.456"),
            (123_456.789, "123456.789"),
            (1_234_567.0, "1234567.0"),
            (9_999_999.0, "9999999.0"),
            (9_999_999.5, "9999999.5"),
            (-9_999_999.0, "-9999999.0"),
            (0.001, "0.001"),
            (-0.001, "-0.001"),
            (0.1, "0.1"),
            (0.012_5, "0.0125"),
            (f64::NAN, "NaN"),
            (-f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (0.333_333_333_333, "0.333333333333"),
        ];
        for (value, text) in cases {
            assert_eq!(double_to_string(value).unwrap(), text, "{value:?}");
        }
    }

    #[test]
    fn doubles_at_the_bounds_of_the_plain_range() {
        for sign in [1.0, -1.0] {
            let min = sign * 1e-3;
            assert_eq!(
                double_to_string(min).unwrap(),
                format!("{}0.001", sign_text(sign))
            );
            assert_eq!(
                double_to_string(next_f64(min, -1)),
                Err(NoText::OutsidePlainRange)
            );
            let below_end = next_f64(sign * 1e7, -1);
            assert_eq!(
                double_to_string(below_end).unwrap(),
                format!("{}9999999.999999998", sign_text(sign))
            );
            assert_eq!(double_to_string(sign * 1e7), Err(NoText::OutsidePlainRange));
        }
        for value in [0.000_99, 1e23, f64::MAX, f64::MIN_POSITIVE, 5e-324] {
            assert_eq!(
                double_to_string(value),
                Err(NoText::OutsidePlainRange),
                "{value:?}"
            );
        }
    }

    #[test]
    fn double_exact_ties_have_no_text() {
        // 2^23 + 2^-10 is 8388608.0009765625, halfway between
        // 8388608.000976562 and 8388608.000976563, which both read back.
        let tie = 8_388_608.0 + 2.0_f64.powi(-10);
        assert_eq!(double_to_string(tie), Err(NoText::ExactTie));
        assert_eq!(double_to_string(-tie), Err(NoText::ExactTie));
        // 2^22 + 2^-11 is 4194304.00048828125, two digits more than its
        // one shortest string, so it is no tie.
        let near_tie = 4_194_304.0 + 2.0_f64.powi(-11);
        assert_eq!(double_to_string(near_tie).unwrap(), "4194304.000488281");
        // 1.0000000000009094 up to 1.0000000000009096 read back as
        // 1 + 2^-40, which is nearest to 1.0000000000009095.
        let near = 1.0 + 2.0_f64.powi(-40);
        assert_eq!(double_to_string(near).unwrap(), "1.0000000000009095");
    }

    #[test]
    fn floats_print_their_own_digits() {
        let cases = [
            (0.1, "0.1"),
            (1.0, "1.0"),
            (-2.0, "-2.0"),
            (-32768.0, "-32768.0"),
            (-473_119.6, "-473119.6"),
            (9_999_998.0, "9999998.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (f32::NAN, "NaN"),
            (f32::INFINITY, "Infinity"),
            (f32::NEG_INFINITY, "-Infinity"),
        ];
        for (value, text) in cases {
            assert_eq!(float_to_string(value).unwrap(), text, "{value:?}");
        }
        assert_eq!(
            double_to_string(f64::from(0.1_f32)).unwrap(),
            "0.10000000149011612"
        );
    }

    #[test]
    fn floats_at_the_bounds_of_the_plain_range() {
        for sign in [1.0_f32, -1.0] {
            let text = sign_text(f64::from(sign));
            let min = sign * 1e-3;
            assert_eq!(float_to_string(min).unwrap(), format!("{text}0.001"));
            assert_eq!(
                float_to_string(next_f32(min, -1)),
                Err(NoText::OutsidePlainRange)
            );
            let below_end = next_f32(sign * 1e7, -1);
            assert_eq!(
                float_to_string(below_end).unwrap(),
                format!("{text}9999999.0")
            );
            assert_eq!(float_to_string(sign * 1e7), Err(NoText::OutsidePlainRange));
        }
        for value in [16_777_216.0, 1e-10, f32::MAX, f32::from_bits(1)] {
            assert_eq!(
                float_to_string(value),
                Err(NoText::OutsidePlainRange),
                "{value:?}"
            );
        }
    }

    #[test]
    fn float_exact_ties_have_no_text() {
        // 473119.625 lies halfway between 473119.62 and 473119.63, which
        // both read back as it; Java 17 writes 473119.62, Rust 473119.63.
        let tie = f32::from_bits(0x48e7_03f4);
        assert_eq!(f64::from(tie), 473_119.625);
        assert_eq!(float_to_string(tie), Err(NoText::ExactTie));
        assert_eq!(float_to_string(-tie), Err(NoText::ExactTie));
        assert_eq!(float_to_string(next_f32(tie, -1)).unwrap(), "473119.6");
        // 0.099999993, 0.099999994 and 0.099999995 all read back as the
        // f32 just below 0.1, but it is nearest to 0.099999994.
        let below = f32::from_bits(0x3dcc_cccc);
        assert_eq!(float_to_string(below).unwrap(), "0.099999994");
        assert_eq!(float_to_string(next_f32(1.0, -1)).unwrap(), "0.99999994");
    }

    #[test]
    fn the_error_says_why_there_is_no_text() {
        let error = unknown_text("the DOUBLE", 1e23, NoText::OutsidePlainRange);
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert_eq!(
            error.message(),
            "the DOUBLE 1e23: Java 17 may print it with other digits than racewater \
             outside 0.001 <= |x| < 10^7"
        );
        let below = f32::from_bits(0.001_f32.to_bits() - 1);
        assert_eq!(
            unknown_text("the FLOAT", below, NoText::OutsidePlainRange).message(),
            "the FLOAT 9.999999e-4: Java 17 may print it with other digits than racewater \
             outside 0.001 <= |x| < 10^7"
        );
        let error = unknown_text("the FLOAT", -f32::from_bits(0x48e7_03f4), NoText::ExactTie);
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert_eq!(
            error.message(),
            "the FLOAT -473119.625: Java 17 may print it with other digits than racewater \
             when it lies exactly halfway between two shortest digit strings that both read \
             back as it"
        );
    }

    #[test]
    fn exact_decimals_have_every_digit() {
        assert_eq!(
            exact_decimal(f64::from(f32::from_bits(0x48e7_03f4))),
            "473119.625"
        );
        assert_eq!(
            exact_decimal(8_388_608.0 + 2.0_f64.powi(-10)),
            "8388608.0009765625"
        );
        assert_eq!(
            exact_decimal(-0.1),
            "-0.1000000000000000055511151231257827021181583404541015625"
        );
        assert_eq!(exact_decimal(-2.0), "-2");
        assert_eq!(exact_decimal(1e23), "99999999999999991611392");
        assert_eq!(exact_decimal(5e-324).len(), 1076);
    }

    #[test]
    fn decimals_print_as_big_decimal_to_string() {
        assert_eq!(decimal_to_string(1, 0), "1");
        assert_eq!(decimal_to_string(-42, 0), "-42");
        assert_eq!(decimal_to_string(100, 2), "1.00");
        assert_eq!(decimal_to_string(-20, 1), "-2.0");
        assert_eq!(decimal_to_string(5, 2), "0.05");
        assert_eq!(decimal_to_string(-5, 1), "-0.5");
        assert_eq!(decimal_to_string(10, 7), "0.0000010");
        assert_eq!(decimal_to_string(1, 6), "0.000001");
        assert_eq!(decimal_to_string(0, 2), "0.00");
        assert_eq!(
            decimal_to_string(i128::MAX, 0),
            "170141183460469231731687303715884105727"
        );
        assert_eq!(decimal_to_string(0, 10), "0E-10");
        assert_eq!(decimal_to_string(1, 10), "1E-10");
        assert_eq!(decimal_to_string(-1, 7), "-1E-7");
        assert_eq!(decimal_to_string(15, 8), "1.5E-7");
        assert_eq!(decimal_to_string(15, -2), "1.5E+3");
        assert_eq!(decimal_to_string(1, -3), "1E+3");
        assert_eq!(
            decimal_to_string(i128::MIN, 0),
            "-170141183460469231731687303715884105728"
        );
    }

    #[test]
    fn plain_decimal_text_keeps_the_scale() {
        assert_eq!(decimal_to_plain_string(100, 2), "1.00");
        assert_eq!(decimal_to_plain_string(-5, 2), "-0.05");
        assert_eq!(decimal_to_plain_string(0, 3), "0.000");
        assert_eq!(decimal_to_plain_string(-42, 0), "-42");
        assert_eq!(
            decimal_to_plain_string(3_333_333_333_333, 13),
            "0.3333333333333"
        );
        assert_eq!(decimal_to_plain_string(1, 10), "0.0000000001");
    }

    #[test]
    fn shortest_digits_of_a_double() {
        assert_eq!(shortest_digits(0.125), (false, "125".to_owned(), -1));
        assert_eq!(shortest_digits(-1e10), (true, "1".to_owned(), 10));
        assert_eq!(shortest_digits(0.0), (false, "0".to_owned(), 0));
    }

    #[test]
    fn float_text_follows_java() {
        assert_eq!(float_text(" 1.5 "), Ok("1.5".to_owned()));
        assert_eq!(float_text("\t-1e2\n"), Ok("-1e2".to_owned()));
        assert_eq!(float_text("+.5"), Ok(".5".to_owned()));
        assert_eq!(float_text("1."), Ok("1.".to_owned()));
        assert_eq!(float_text("2.5f"), Ok("2.5".to_owned()));
        assert_eq!(float_text("1E+3D"), Ok("1E+3".to_owned()));
        assert_eq!(float_text("-NaN"), Ok("NaN".to_owned()));
        assert_eq!(float_text("-Infinity"), Ok("-inf".to_owned()));
        assert_eq!(float_text("Infinity"), Ok("inf".to_owned()));
        assert_eq!(float_text("0x1p3"), Err(NotANumber::Hexadecimal));
        for bad in [
            "", ".", "abc", "1e", "1e+", "inf", "nan", "1.2.3", "1 2", "--1", "1ex",
        ] {
            assert_eq!(float_text(bad), Err(NotANumber::Invalid), "{bad}");
        }
        for text in ["1.5", "-1e2", ".5", "1.", "1E+3", "NaN", "-inf"] {
            assert!(text.parse::<f64>().is_ok(), "{text}");
        }
    }

    #[test]
    fn integers_parse_as_flink_does() {
        let int = |text| parse_integer(text, i32::MIN.into(), i32::MAX.into());
        assert_eq!(int(" 12 "), Some(12));
        assert_eq!(int("-7"), Some(-7));
        assert_eq!(int("+7"), Some(7));
        assert_eq!(int("1.9"), Some(1));
        assert_eq!(int("-1.9"), Some(-1));
        assert_eq!(int("."), Some(0));
        assert_eq!(int("2147483647"), Some(2_147_483_647));
        assert_eq!(int("-2147483648"), Some(-2_147_483_648));
        for bad in [
            "",
            "   ",
            "-",
            "+",
            "1e2",
            "1.x",
            "\t1",
            "abc",
            "2147483648",
            "1 2",
        ] {
            assert_eq!(int(bad), None, "{bad}");
        }
        assert_eq!(
            parse_integer("99999999999999999999999", i64::MIN, i64::MAX),
            None
        );
        assert_eq!(
            parse_integer("-9223372036854775808", i64::MIN, i64::MAX),
            Some(i64::MIN)
        );
        assert_eq!(
            parse_integer("9223372036854775808", i64::MIN, i64::MAX),
            None
        );
    }

    #[test]
    fn booleans_parse_as_flink_does() {
        for text in ["t", "TRUE", "y", "Yes", "1"] {
            assert_eq!(parse_boolean(text), Some(true), "{text}");
        }
        for text in ["F", "false", "n", "NO", "0"] {
            assert_eq!(parse_boolean(text), Some(false), "{text}");
        }
        for text in [" true", "2", ""] {
            assert_eq!(parse_boolean(text), None, "{text}");
        }
    }
}
