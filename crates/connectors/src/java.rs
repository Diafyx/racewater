//! Numbers as Java's `toString` writes them, which is what Flink's print
//! sink shows.
//!
//! FLOAT and DOUBLE text is given only where racewater is known to match
//! Java 17, the Java of the Flink 2.3.1 image: zero, NaN, the infinities,
//! and values from `10^-3` up to below `10^7`, which Java writes plainly.
//! There, Java's digits equal the shortest digits that read back as the
//! same value, which Rust gives (checked by `compat/floats/`). Outside,
//! Java 17 writes `d.dddE[-]n` with digits that are often not the shortest,
//! so racewater gives no text.
//!
//! A value can lie exactly halfway between two shortest digit strings that
//! both read back as it: the f32 473119.625 lies halfway between
//! `473119.62` and `473119.63`. Java 17 and Rust then sometimes pick
//! different strings (Java writes `473119.62`, Rust `473119.63`), so
//! racewater gives no text for such an exact tie, FLOAT or DOUBLE. When
//! more than one shortest string reads back but the value is not halfway
//! between two of them, both pick the nearest one, and racewater prints it.

/// The smallest absolute DOUBLE value that Java writes plainly, not as
/// `9.99E-4`.
const PLAIN_MIN: f64 = 1e-3;

/// The absolute DOUBLE value from which Java writes `1.0E7` and not plainly.
const PLAIN_END: f64 = 1e7;

/// The text of `Float.toString(value)`, or `None` if racewater cannot be
/// sure to write the same text as Java 17.
pub(crate) fn float_to_string(value: f32) -> Option<String> {
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_nan() {
        Some("NaN".to_owned())
    } else if value.is_infinite() {
        Some(format!("{sign}Infinity"))
    } else if value == 0.0 {
        Some(format!("{sign}0.0"))
    } else {
        // The bounds as f32 values: 1e-3 as an f32 is a little above 1e-3,
        // and Java writes it as 0.001.
        let abs = value.abs();
        let shortest = format!("{abs:e}");
        let plain = (1e-3_f32..1e7_f32).contains(&abs);
        let tie = is_exact_tie(&shortest, &format!("{abs:.EXACT_DIGITS$e}"), |text| {
            text.parse::<f32>() == Ok(abs)
        });
        (plain && !tie).then(|| layout(sign, &shortest))
    }
}

/// The text of `Double.toString(value)`, or `None` if racewater cannot be
/// sure to write the same text as Java 17.
pub(crate) fn double_to_string(value: f64) -> Option<String> {
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_nan() {
        Some("NaN".to_owned())
    } else if value.is_infinite() {
        Some(format!("{sign}Infinity"))
    } else if value == 0.0 {
        Some(format!("{sign}0.0"))
    } else {
        let abs = value.abs();
        let shortest = format!("{abs:e}");
        let plain = (PLAIN_MIN..PLAIN_END).contains(&abs);
        let tie = is_exact_tie(&shortest, &format!("{abs:.EXACT_DIGITS$e}"), |text| {
            text.parse::<f64>() == Ok(abs)
        });
        (plain && !tie).then(|| layout(sign, &shortest))
    }
}

/// Digits after the point that give the exact decimal value of any f32 or
/// f64 in `{:e}` form: an f64 has at most 767 significant digits.
const EXACT_DIGITS: usize = 800;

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
    let scale = exponent - i64::try_from(shortest_len).unwrap_or(0) + 1;
    reads_back(&format!("{low}e{scale}")) && reads_back(&format!("{}e{scale}", low + 1))
}

/// The significant digits of a number in `{:e}` form without trailing
/// zeros, and its exponent: `("125", 2)` for `1.2500e2`.
fn significant_digits(scientific: &str) -> (String, i64) {
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    let digits = mantissa.replace('.', "").trim_end_matches('0').to_owned();
    (digits, exponent.parse().unwrap_or(0))
}

/// Lays out the shortest digits of a number from `10^-3` up to below
/// `10^7`, given in Rust's `{:e}` form such as `1.25e-2`, plainly, as Java
/// does: `0.0125`, `100.0`, with at least one digit after the point.
fn layout(sign: &str, scientific: &str) -> String {
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    let digits = mantissa.replace('.', "");
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let int_len = usize::try_from(exponent + 1).unwrap_or(0);
    if exponent < 0 {
        let zeros = "0".repeat(usize::try_from(-exponent - 1).unwrap_or(0));
        format!("{sign}0.{zeros}{digits}")
    } else if digits.len() <= int_len {
        let zeros = "0".repeat(int_len - digits.len());
        format!("{sign}{digits}{zeros}.0")
    } else {
        let (int, fraction) = digits.split_at(int_len);
        format!("{sign}{int}.{fraction}")
    }
}

/// The text of `BigDecimal.toString()` for the value `unscaled * 10^-scale`.
///
/// Plain when the scale is not negative and the adjusted exponent is at
/// least -6, otherwise scientific, such as `0E-10` or `1.5E+3`.
pub(crate) fn decimal_to_string(unscaled: i128, scale: i8) -> String {
    let sign = if unscaled < 0 { "-" } else { "" };
    let coefficient = unscaled.unsigned_abs().to_string();
    let len = i32::try_from(coefficient.len()).unwrap_or(i32::MAX);
    let scale = i32::from(scale);
    let adjusted = len - 1 - scale;
    if scale == 0 {
        format!("{sign}{coefficient}")
    } else if scale > 0 && adjusted >= -6 {
        if scale >= len {
            let zeros = "0".repeat(usize::try_from(scale - len).unwrap_or(0));
            format!("{sign}0.{zeros}{coefficient}")
        } else {
            let point = usize::try_from(len - scale).unwrap_or(0);
            let (int, fraction) = coefficient.split_at(point);
            format!("{sign}{int}.{fraction}")
        }
    } else {
        let (first, rest) = coefficient.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        // The adjusted exponent is never 0 here: either the scale is
        // negative, so it is positive, or it is below -6.
        let plus = if adjusted > 0 { "+" } else { "" };
        format!("{sign}{first}{point}{rest}E{plus}{adjusted}")
    }
}

#[cfg(test)]
mod tests {
    use super::{decimal_to_string, double_to_string, float_to_string};

    /// The f64 next to `value`, towards zero (`-1`) or away from it (`1`).
    fn next_f64(value: f64, step: i64) -> f64 {
        f64::from_bits(value.to_bits().wrapping_add_signed(step))
    }

    fn next_f32(value: f32, step: i32) -> f32 {
        f32::from_bits(value.to_bits().wrapping_add_signed(step))
    }

    #[test]
    fn double_special_values() {
        assert_eq!(double_to_string(f64::NAN).unwrap(), "NaN");
        assert_eq!(double_to_string(-f64::NAN).unwrap(), "NaN");
        assert_eq!(double_to_string(f64::INFINITY).unwrap(), "Infinity");
        assert_eq!(double_to_string(f64::NEG_INFINITY).unwrap(), "-Infinity");
        assert_eq!(double_to_string(0.0).unwrap(), "0.0");
        assert_eq!(double_to_string(-0.0).unwrap(), "-0.0");
    }

    #[test]
    fn double_plain_range() {
        assert_eq!(double_to_string(1.0).unwrap(), "1.0");
        assert_eq!(double_to_string(-2.0).unwrap(), "-2.0");
        assert_eq!(double_to_string(0.0125).unwrap(), "0.0125");
        assert_eq!(double_to_string(0.5).unwrap(), "0.5");
        assert_eq!(double_to_string(100.0).unwrap(), "100.0");
        assert_eq!(double_to_string(123.456).unwrap(), "123.456");
        assert_eq!(double_to_string(1_234_567.0).unwrap(), "1234567.0");
        assert_eq!(double_to_string(9_999_999.5).unwrap(), "9999999.5");
        assert_eq!(double_to_string(0.1).unwrap(), "0.1");
    }

    #[test]
    fn double_bounds() {
        for sign in [1.0, -1.0] {
            let min = sign * 1e-3;
            assert_eq!(
                double_to_string(min).unwrap(),
                format!("{}0.001", sign_text(sign))
            );
            assert_eq!(double_to_string(next_f64(min, -1)), None);
            let below_end = next_f64(sign * 1e7, -1);
            assert_eq!(
                double_to_string(below_end).unwrap(),
                format!("{}9999999.999999998", sign_text(sign))
            );
            assert_eq!(double_to_string(sign * 1e7), None);
        }
        assert_eq!(double_to_string(f64::MAX), None);
        assert_eq!(double_to_string(f64::MIN_POSITIVE), None);
        assert_eq!(double_to_string(5e-324), None);
    }

    fn sign_text(sign: f64) -> &'static str {
        if sign < 0.0 { "-" } else { "" }
    }

    #[test]
    fn float_values() {
        assert_eq!(float_to_string(f32::NAN).unwrap(), "NaN");
        assert_eq!(float_to_string(f32::INFINITY).unwrap(), "Infinity");
        assert_eq!(float_to_string(f32::NEG_INFINITY).unwrap(), "-Infinity");
        assert_eq!(float_to_string(0.0).unwrap(), "0.0");
        assert_eq!(float_to_string(-0.0).unwrap(), "-0.0");
        assert_eq!(float_to_string(1.0).unwrap(), "1.0");
        assert_eq!(float_to_string(-32768.0).unwrap(), "-32768.0");
        assert_eq!(float_to_string(0.1).unwrap(), "0.1");
        assert_eq!(float_to_string(-473_119.6).unwrap(), "-473119.6");
        assert_eq!(float_to_string(9_999_998.0).unwrap(), "9999998.0");
    }

    #[test]
    fn float_exact_ties() {
        // 473119.625 lies halfway between 473119.62 and 473119.63, which
        // both read back as it; Java 17 writes 473119.62, Rust 473119.63.
        let tie = f32::from_bits(0x48e7_03f4);
        assert_eq!(f64::from(tie), 473_119.625);
        assert_eq!(float_to_string(tie), None);
        assert_eq!(float_to_string(-tie), None);
        assert_eq!(float_to_string(next_f32(tie, -1)).unwrap(), "473119.6");
        // 0.099999993, 0.099999994 and 0.099999995 all read back as the
        // f32 just below 0.1, but it is nearest to 0.099999994.
        let below = f32::from_bits(0x3dcc_cccc);
        assert_eq!(float_to_string(below).unwrap(), "0.099999994");
        assert_eq!(float_to_string(next_f32(1.0, -1)).unwrap(), "0.99999994");
    }

    #[test]
    fn double_exact_ties() {
        // 2^23 + 2^-10 is 8388608.0009765625, halfway between
        // 8388608.000976562 and 8388608.000976563, which both read back.
        let tie = 8_388_608.0 + 2.0_f64.powi(-10);
        assert_eq!(double_to_string(tie), None);
        assert_eq!(double_to_string(-tie), None);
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
    fn float_bounds() {
        for sign in [1.0_f32, -1.0] {
            let text = sign_text(f64::from(sign));
            let min = sign * 1e-3;
            assert_eq!(float_to_string(min).unwrap(), format!("{text}0.001"));
            assert_eq!(float_to_string(next_f32(min, -1)), None);
            let below_end = next_f32(sign * 1e7, -1);
            assert_eq!(
                float_to_string(below_end).unwrap(),
                format!("{text}9999999.0")
            );
            assert_eq!(float_to_string(sign * 1e7), None);
        }
        assert_eq!(float_to_string(f32::MAX), None);
        assert_eq!(float_to_string(f32::from_bits(1)), None);
    }

    #[test]
    fn decimal_plain() {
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
    }

    #[test]
    fn decimal_scientific() {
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
}
