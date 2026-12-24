//! Numbers as text, and text as numbers, the way Flink's Java code does it.
//!
//! FLOAT and DOUBLE text follows the layout of Java's `Float.toString` and
//! `Double.toString` with the shortest digits that give the value back.
//! Flink 2.3.1 runs on Java 17, whose algorithm sometimes prints other
//! digits (JDK-4511638, fixed in Java 19). A check with the Java 17 of
//! Flink's image found no difference for 0.001 <= |x| < 10^7, where Java
//! prints no exponent, and differences outside it (such as `1.0E23`, which
//! Java 17 prints as `9.999999999999999E22`). So racewater gives text only
//! for that range, zeros, NaN and the infinities, and an error otherwise.

use crate::error::EvalError;

/// The smallest magnitude Java prints without an exponent.
const PLAIN_FROM: f64 = 1e-3;

/// The magnitude from which Java prints an exponent.
const PLAIN_TO: f64 = 1e7;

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

/// Whether Java 17's text for `value`, a DOUBLE or a widened FLOAT, is
/// known to be racewater's: zeros, NaN, the infinities, and
/// 0.001 <= |x| < 10^7.
pub(crate) fn text_is_known(value: f64) -> bool {
    value == 0.0 || !value.is_finite() || (PLAIN_FROM..PLAIN_TO).contains(&value.abs())
}

/// The error for a value whose Java 17 text may differ from racewater's.
pub(crate) fn unknown_text(what: &str, value: f64) -> EvalError {
    EvalError::not_supported(format!(
        "{what} {value:e}: Java 17 may print it with other digits than racewater \
         outside 0.001 <= |x| < 10^7"
    ))
}

/// Java's plain layout, for an exponent from -3 to 6: always a digit after
/// the point.
fn plain(negative: bool, digits: &str, exponent: i32) -> String {
    let sign = if negative { "-" } else { "" };
    if digits == "0" {
        return format!("{sign}0.0");
    }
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

/// `value` as Java's `Double.toString` prints it.
///
/// # Errors
///
/// A value whose Java 17 text may differ: see [`text_is_known`].
pub(crate) fn double_to_string(value: f64) -> Result<String, EvalError> {
    if !text_is_known(value) {
        return Err(unknown_text("the DOUBLE", value));
    }
    if let Some(text) = special(value) {
        return Ok(text);
    }
    let (negative, digits, exponent) = shortest_digits(value);
    Ok(plain(negative, &digits, exponent))
}

/// `value` as Java's `Float.toString` prints it: the shortest digits of the
/// FLOAT, not of the DOUBLE it widens to.
///
/// # Errors
///
/// A value whose Java 17 text may differ: see [`text_is_known`].
pub(crate) fn float_to_string(value: f32) -> Result<String, EvalError> {
    let wide = f64::from(value);
    if !text_is_known(wide) {
        return Err(unknown_text("the FLOAT", wide));
    }
    if let Some(text) = special(wide) {
        return Ok(text);
    }
    let (digits, exponent) = split_scientific(&format!("{:e}", value.abs()));
    Ok(plain(value.is_sign_negative(), &digits, exponent))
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
        NotANumber, double_to_string, float_text, float_to_string, parse_boolean, parse_integer,
        shortest_digits,
    };

    #[test]
    fn doubles_print_as_java_does() {
        let cases = [
            (1.0, "1.0"),
            (-2.0, "-2.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (100.0, "100.0"),
            (123_456.789, "123456.789"),
            (9_999_999.0, "9999999.0"),
            (9_999_999.999_999_998, "9999999.999999998"),
            (-9_999_999.0, "-9999999.0"),
            (0.001, "0.001"),
            (-0.001, "-0.001"),
            (0.1, "0.1"),
            (0.012_5, "0.0125"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (0.333_333_333_333, "0.333333333333"),
        ];
        for (value, text) in cases {
            assert_eq!(double_to_string(value).unwrap(), text, "{value:?}");
        }
    }

    #[test]
    fn doubles_outside_the_plain_range_have_no_text() {
        let below = f64::from_bits(0.001_f64.to_bits() - 1);
        for value in [1e7, -1e7, below, -below, 0.000_99, 1e23, f64::MAX, 4.9e-324] {
            let error = double_to_string(value).unwrap_err();
            assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{value:?}");
            assert!(error.message().starts_with("the DOUBLE "), "{error}");
        }
        assert_eq!(
            double_to_string(1e23).unwrap_err().message(),
            "the DOUBLE 1e23: Java 17 may print it with other digits than racewater \
             outside 0.001 <= |x| < 10^7"
        );
    }

    #[test]
    fn floats_print_their_own_digits() {
        assert_eq!(float_to_string(0.1).unwrap(), "0.1");
        assert_eq!(float_to_string(-2.0).unwrap(), "-2.0");
        assert_eq!(float_to_string(0.001).unwrap(), "0.001");
        assert_eq!(float_to_string(-0.001).unwrap(), "-0.001");
        assert_eq!(float_to_string(9_999_999.0).unwrap(), "9999999.0");
        assert_eq!(float_to_string(-0.0).unwrap(), "-0.0");
        assert_eq!(float_to_string(f32::NAN).unwrap(), "NaN");
        assert_eq!(float_to_string(f32::INFINITY).unwrap(), "Infinity");
        assert_eq!(float_to_string(f32::NEG_INFINITY).unwrap(), "-Infinity");
        assert_eq!(
            double_to_string(f64::from(0.1_f32)).unwrap(),
            "0.10000000149011612"
        );
        let below = f32::from_bits(0.001_f32.to_bits() - 1);
        for value in [1e7_f32, -1e7, below, -below, 16_777_216.0, 1e-10] {
            let error = float_to_string(value).unwrap_err();
            assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{value:?}");
            assert!(error.message().starts_with("the FLOAT "), "{error}");
        }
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
