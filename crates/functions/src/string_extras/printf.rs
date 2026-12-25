//! `PRINTF(format, ...)`: Flink's `PrintfFunction`, which gives the format
//! and the arguments to Java's `java.util.Formatter` with `Locale.US`.
//!
//! racewater takes a small part of the format language, as Java's
//! documentation of `Formatter` describes it: text, `%%`, and `%s`, `%d`
//! and `%x` with an optional width and these flags:
//!
//! - `%s` of a string, an integer or a BOOLEAN: `-` (left justify);
//! - `%d` of an integer: `-`, `+` (sign of positive numbers too), space
//!   (a space before positive numbers) and `0` (zeros after the sign);
//! - `%x` of an integer, in lower case hexadecimal, negative numbers as the
//!   unsigned value of the type's bits: `-`, `#` (`0x` first) and `0`.
//!
//! `-` and `0` need a width and do not go together, nor do `+` and space,
//! as in Java. A `NULL` argument prints `null`, padded with spaces. Flink
//! passes its internal values: an `Integer` for an INT, a `Long` for a
//! BIGINT, and the like, and a string object whose `toString` is the text.
//!
//! Everything else, which Java either formats in ways not checked here or
//! fails on (Flink gives `NULL` then), is rejected while planning: other
//! conversions, precisions, argument indexes, the flags `,` and `(`, an
//! argument of another type, and fewer arguments than conversions. More
//! arguments than conversions are left out, as in Java.
//!
//! Every form here is checked against the Java of the pinned Flink image
//! (see [`super::java`]).

// The bits of Java's integer types are the point of the casts here.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use racewater_sql::types::SqlType;

use crate::error::EvalError;
use crate::expr::Value;
use crate::rules;
use crate::string::helpers::is_character;

/// The widest field racewater takes.
pub(super) const MAX_WIDTH: usize = 10_000;

/// A part of a format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Piece {
    /// Text that is copied, with `%%` as `%`.
    Text(String),
    /// A conversion of the next argument.
    Spec(Spec),
}

/// A conversion such as `%-5d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spec {
    /// `s`, `d` or `x`.
    pub(super) conversion: Conversion,
    /// The flags.
    pub(super) flags: Flags,
    /// The width; 0 for none.
    pub(super) width: usize,
}

/// The flags of a conversion. Each is on or off, as in Java.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Flags {
    /// `-`: left justify.
    pub(super) left: bool,
    /// `+`: a sign for positive numbers too.
    pub(super) plus: bool,
    /// Space: a space before positive numbers.
    pub(super) space: bool,
    /// `0`: zeros up to the width.
    pub(super) zero: bool,
    /// `#`: `0x` before hexadecimal.
    pub(super) alternate: bool,
}

/// The kind of a conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Conversion {
    /// `%s`.
    String,
    /// `%d`.
    Decimal,
    /// `%x`.
    Hex,
}

impl Conversion {
    fn letter(self) -> char {
        match self {
            Self::String => 's',
            Self::Decimal => 'd',
            Self::Hex => 'x',
        }
    }
}

/// The parts of `format`.
///
/// # Errors
///
/// Why racewater does not take the format, as text such as
/// `"the flag ','"`.
pub(super) fn parse(format: &str) -> Result<Vec<Piece>, String> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        let mut flags = Flags::default();
        while let Some(&f) = chars.peek() {
            let flag = match f {
                '-' => &mut flags.left,
                '+' => &mut flags.plus,
                ' ' => &mut flags.space,
                '0' => &mut flags.zero,
                '#' => &mut flags.alternate,
                ',' | '(' | '<' => return Err(format!("the flag {f:?}")),
                _ => break,
            };
            if *flag {
                return Err(format!("the flag {f:?} twice"));
            }
            *flag = true;
            chars.next();
        }
        let mut digits = String::new();
        while let Some(d) = chars.next_if(char::is_ascii_digit) {
            digits.push(d);
        }
        let width = if digits.is_empty() {
            0
        } else {
            digits
                .parse::<usize>()
                .ok()
                .filter(|w| *w <= MAX_WIDTH)
                .ok_or_else(|| format!("a width above {MAX_WIDTH}"))?
        };
        let conversion = match chars.next() {
            Some('%') if flags == Flags::default() && width == 0 => {
                text.push('%');
                continue;
            }
            Some('%') => return Err("a flag or a width with %%".to_owned()),
            Some('s') => Conversion::String,
            Some('d') => Conversion::Decimal,
            Some('x') => Conversion::Hex,
            Some('.') => return Err("a precision".to_owned()),
            Some('$') => return Err("an argument index".to_owned()),
            Some(other) => return Err(format!("the conversion {other:?}")),
            None => return Err("a % at the end".to_owned()),
        };
        check_flags(conversion, flags, width)?;
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
        }
        pieces.push(Piece::Spec(Spec {
            conversion,
            flags,
            width,
        }));
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// Checks the flags of a conversion as Java does, where Java would fail.
fn check_flags(conversion: Conversion, flags: Flags, width: usize) -> Result<(), String> {
    let letter = conversion.letter();
    let takes = match conversion {
        Conversion::String => !(flags.plus || flags.space || flags.zero || flags.alternate),
        Conversion::Decimal => !flags.alternate,
        Conversion::Hex => !(flags.plus || flags.space),
    };
    if !takes {
        return Err(format!("a flag that %{letter} does not take"));
    }
    if (flags.left || flags.zero) && width == 0 {
        return Err(format!("the flag - or 0 without a width in %{letter}"));
    }
    if flags.left && flags.zero {
        return Err("the flags - and 0 together".to_owned());
    }
    if flags.plus && flags.space {
        return Err("the flags + and space together".to_owned());
    }
    Ok(())
}

/// Checks the arguments of `types` against the conversions of `pieces`.
///
/// # Errors
///
/// Why racewater does not take them, as text such as
/// `"with %d of a STRING"`.
pub(super) fn check(pieces: &[Piece], types: &[SqlType]) -> Result<(), String> {
    let specs: Vec<&Spec> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Spec(spec) => Some(spec),
            Piece::Text(_) => None,
        })
        .collect();
    if types.len() < specs.len() {
        return Err(format!(
            "with {} arguments for {} conversions: Flink gives NULL then, which is not checked \
             yet",
            types.len(),
            specs.len()
        ));
    }
    for t in types {
        if !(is_character(*t) || rules::is_integer(*t) || *t == SqlType::Boolean) {
            return Err(format!("with an argument of type {t}"));
        }
    }
    for (spec, t) in specs.iter().zip(types) {
        if spec.conversion != Conversion::String && !rules::is_integer(*t) {
            return Err(format!("with %{} of a {t}", spec.conversion.letter()));
        }
    }
    Ok(())
}

/// The formatted text of one row: `values` are the arguments after the
/// format, of `types`.
///
/// # Errors
///
/// A `NULL` argument of a conversion with the flag `+`, space, `0` or `#`,
/// which is not checked yet.
pub(super) fn format(
    pieces: &[Piece],
    types: &[SqlType],
    values: &[Option<&Value>],
) -> Result<String, EvalError> {
    let mut out = String::new();
    let mut next = 0;
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Spec(spec) => {
                let value = values.get(next).copied().flatten();
                let data_type = types.get(next).copied().unwrap_or(SqlType::Int);
                next += 1;
                out.push_str(&spec.apply(value, data_type)?);
            }
        }
    }
    Ok(out)
}

impl Spec {
    /// `value` of type `data_type`, formatted.
    fn apply(&self, value: Option<&Value>, data_type: SqlType) -> Result<String, EvalError> {
        let flags = self.flags;
        let Some(value) = value else {
            if flags.plus || flags.space || flags.zero || flags.alternate {
                return Err(EvalError::not_supported(format!(
                    "PRINTF of NULL with %{} and the flag +, space, 0 or #: what Java prints \
                     then is not checked yet",
                    self.conversion.letter()
                )));
            }
            return Ok(self.justify("null".to_owned()));
        };
        let body = match (self.conversion, value) {
            (Conversion::String, Value::String(s)) => s.clone(),
            (Conversion::String, Value::Boolean(b)) => b.to_string(),
            (Conversion::String | Conversion::Decimal, Value::Integer(n)) => self.decimal(*n),
            (Conversion::Hex, Value::Integer(n)) => self.hex(*n, data_type),
            _ => {
                return Err(EvalError::not_supported(format!(
                    "PRINTF of a value that %{} does not take",
                    self.conversion.letter()
                )));
            }
        };
        Ok(self.justify(body))
    }

    /// `n` in decimal, with its sign and the zeros of the flag `0`.
    fn decimal(&self, n: i64) -> String {
        let sign = if n < 0 {
            "-"
        } else if self.flags.plus {
            "+"
        } else if self.flags.space {
            " "
        } else {
            ""
        };
        self.zeros(sign, &n.unsigned_abs().to_string())
    }

    /// `n` of type `data_type` in hexadecimal: a negative number is the
    /// unsigned value of the type's bits, as Java's documentation says.
    fn hex(&self, n: i64, data_type: SqlType) -> String {
        let bits = match data_type {
            SqlType::TinyInt => u64::from(n as u8),
            SqlType::SmallInt => u64::from(n as u16),
            SqlType::Int => u64::from(n as u32),
            _ => n as u64,
        };
        let prefix = if self.flags.alternate { "0x" } else { "" };
        self.zeros(prefix, &format!("{bits:x}"))
    }

    /// `prefix` and `digits`, with zeros between them up to the width when
    /// the flag `0` is given.
    fn zeros(&self, prefix: &str, digits: &str) -> String {
        let fill = if self.flags.zero {
            self.width.saturating_sub(prefix.len() + digits.len())
        } else {
            0
        };
        format!("{prefix}{}{digits}", "0".repeat(fill))
    }

    /// `body` padded with spaces up to the width, on the right with the
    /// flag `-` and else on the left. The width counts UTF-16 units, as a
    /// Java `String` does.
    fn justify(&self, body: String) -> String {
        let units: usize = body.chars().map(char::len_utf16).sum();
        let fill = " ".repeat(self.width.saturating_sub(units));
        if self.flags.left {
            body + &fill
        } else {
            fill + &body
        }
    }
}
