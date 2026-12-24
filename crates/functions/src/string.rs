//! Flink's core string functions: `||`, `CONCAT`, `CONCAT_WS`,
//! `CHAR_LENGTH`, `UPPER`, `LOWER`, `INITCAP`, `SUBSTRING`, `LEFT`,
//! `RIGHT`, `POSITION`, `LOCATE`, `INSTR`, `TRIM`, `LTRIM`, `RTRIM`,
//! `BTRIM` and `OVERLAY`, with the result type Flink 2.3.1 gives each and
//! the result its Java code computes.
//!
//! The result types follow Calcite's and Flink's rules, cited at each
//! function in [`result_type`]. CHAR(n) values keep their trailing spaces:
//! `CHAR_LENGTH` counts them, `UPPER` keeps them, and `||` puts them in the
//! middle of the result, as in Flink.
//!
//! Positions count code points, except in `OVERLAY`, which works on a Java
//! `String` and counts UTF-16 units (see [`helpers`]).
//!
//! Flink computes a few forms in a way that differs from standard SQL, and
//! racewater copies such a form only once a recorded case shows what Flink
//! does. The cases in `compat/cases/string_*_quirks` show these, which
//! racewater copies: `SUBSTRING` from a position of 0 or below and with a
//! negative length (`NULL`), `LOCATE` from a position of 0 or below and of
//! an empty string from any position, `OVERLAY` from a position outside
//! the string, of a length of 0 or below, and from a position inside a
//! character outside the Basic Multilingual Plane, and the characters of
//! `TRIM` that are a `CONCAT` result starting with a space (only spaces
//! are trimmed then). What no case shows stops with a not supported
//! error; see [`trim_characters`], [`locate`] and [`overlay`].

use std::fmt;

use racewater_sql::ast::{Expr, Ident, Literal, TrimSide};
use racewater_sql::types::SqlType;
use racewater_sql::{Error, Span};

use crate::error::EvalError;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind as bind_expr};

mod case;
pub(crate) mod helpers;
#[cfg(test)]
mod tests;

use case::Case;
use helpers::{
    STRING, char_count, char_substring, character, from_utf16, index_of, int_argument, integer,
    is_character, sum_type, to_varying, utf16_units,
};

/// A core string function of Flink.
///
/// Each function keeps the name it was written with, for the plan's text:
/// `CHARACTER_LENGTH` is [`StringFunction::CharacterLength`], though it is
/// `CHAR_LENGTH` with another name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringFunction {
    /// `a || b`.
    ConcatOperator,
    /// `CONCAT(a, ...)`: `NULL` if any argument is.
    Concat,
    /// `CONCAT_WS(separator, a, ...)`: `NULL` if the separator is, and the
    /// other `NULL` arguments are left out.
    ConcatWs,
    /// `CHAR_LENGTH(s)`: the number of code points.
    CharLength,
    /// `CHARACTER_LENGTH(s)`, the same as `CHAR_LENGTH(s)`.
    CharacterLength,
    /// `UPPER(s)`.
    Upper,
    /// `LOWER(s)`.
    Lower,
    /// `INITCAP(s)`: each word starts with an upper case letter, where a
    /// word is a run of ASCII letters and digits.
    Initcap,
    /// `SUBSTRING(s FROM start [FOR length])`, also written
    /// `SUBSTRING(s, start [, length])`.
    Substring,
    /// `SUBSTR(s, start [, length])`.
    Substr,
    /// `LEFT(s, n)`.
    Left,
    /// `RIGHT(s, n)`.
    Right,
    /// `POSITION(needle IN haystack)`; the arguments are the needle and
    /// the haystack, in that order.
    Position,
    /// `LOCATE(needle, haystack [, from])`.
    Locate,
    /// `INSTR(haystack, needle)`.
    Instr,
    /// `TRIM([side] [characters] FROM s)`; the arguments are the string
    /// and the characters, in that order, and without characters it trims
    /// spaces.
    Trim(TrimSide),
    /// `LTRIM(s [, characters])`.
    Ltrim,
    /// `RTRIM(s [, characters])`.
    Rtrim,
    /// `BTRIM(s [, characters])`.
    Btrim,
    /// `OVERLAY(s PLACING replacement FROM start [FOR length])`.
    Overlay,
}

/// The functions written as plain calls, by the names Flink knows them
/// by, in upper case. The others have their own syntax.
const NAMES: [(&str, StringFunction); 15] = [
    ("CONCAT", StringFunction::Concat),
    ("CONCAT_WS", StringFunction::ConcatWs),
    ("CHAR_LENGTH", StringFunction::CharLength),
    ("CHARACTER_LENGTH", StringFunction::CharacterLength),
    ("UPPER", StringFunction::Upper),
    ("LOWER", StringFunction::Lower),
    ("INITCAP", StringFunction::Initcap),
    ("SUBSTR", StringFunction::Substr),
    ("LEFT", StringFunction::Left),
    ("RIGHT", StringFunction::Right),
    ("LOCATE", StringFunction::Locate),
    ("INSTR", StringFunction::Instr),
    ("LTRIM", StringFunction::Ltrim),
    ("RTRIM", StringFunction::Rtrim),
    ("BTRIM", StringFunction::Btrim),
];

impl StringFunction {
    /// The function's name in upper case, or `||`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ConcatOperator => "||",
            Self::Concat => "CONCAT",
            Self::ConcatWs => "CONCAT_WS",
            Self::CharLength => "CHAR_LENGTH",
            Self::CharacterLength => "CHARACTER_LENGTH",
            Self::Upper => "UPPER",
            Self::Lower => "LOWER",
            Self::Initcap => "INITCAP",
            Self::Substring => "SUBSTRING",
            Self::Substr => "SUBSTR",
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
            Self::Position => "POSITION",
            Self::Locate => "LOCATE",
            Self::Instr => "INSTR",
            Self::Trim(_) => "TRIM",
            Self::Ltrim => "LTRIM",
            Self::Rtrim => "RTRIM",
            Self::Btrim => "BTRIM",
            Self::Overlay => "OVERLAY",
        }
    }
}

impl fmt::Display for StringFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The typed call of the string function `name`, or `None` if no string
/// function has that name. Names are matched in any case, as Flink does;
/// a quoted name is not matched.
pub(crate) fn bind_function(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    let found = NAMES
        .iter()
        .find(|(n, _)| !name.quoted && name.value.eq_ignore_ascii_case(n));
    let Some(&(_, function)) = found else {
        return Ok(None);
    };
    let bound = args
        .iter()
        .map(|arg| bind_expr(arg, columns))
        .collect::<Result<Vec<_>, _>>()?;
    if matches!(
        function,
        StringFunction::Ltrim | StringFunction::Rtrim | StringFunction::Btrim
    ) && let (Some(characters), Some(typed)) = (args.get(1), bound.get(1))
    {
        trim_characters(function, characters, typed)?;
    }
    typed(function, bound, span).map(Some)
}

/// The typed form of `TRIM`, `POSITION`, `SUBSTRING` or `OVERLAY`.
pub(crate) fn bind_syntax(expr: &Expr, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    let (function, parts, span) = match expr {
        Expr::Trim {
            side,
            characters,
            expr,
            span,
        } => {
            let function = StringFunction::Trim(*side);
            let mut parts = vec![expr.as_ref()];
            parts.extend(characters.as_deref());
            (function, parts, *span)
        }
        Expr::Position {
            needle,
            haystack,
            span,
        } => (
            StringFunction::Position,
            vec![needle.as_ref(), haystack.as_ref()],
            *span,
        ),
        Expr::Substring {
            expr,
            start,
            length,
            span,
        } => {
            let mut parts = vec![expr.as_ref(), start.as_ref()];
            parts.extend(length.as_deref());
            (StringFunction::Substring, parts, *span)
        }
        Expr::Overlay {
            expr,
            replacement,
            start,
            length,
            span,
        } => {
            let mut parts = vec![expr.as_ref(), replacement.as_ref(), start.as_ref()];
            parts.extend(length.as_deref());
            (StringFunction::Overlay, parts, *span)
        }
        other => return Err(Error::not_supported(other.span(), "this expression")),
    };
    let args = parts
        .iter()
        .map(|part| bind_expr(part, columns))
        .collect::<Result<Vec<_>, _>>()?;
    if let (StringFunction::Trim(_), Some(characters), Some(typed)) =
        (function, parts.get(1), args.get(1))
    {
        trim_characters(function, characters, typed)?;
    }
    typed(function, args, span)
}

/// `left || right`.
pub(crate) fn concat_operator(
    left: TypedExpr,
    right: TypedExpr,
    span: Span,
) -> Result<TypedExpr, Error> {
    typed(StringFunction::ConcatOperator, vec![left, right], span)
}

fn typed(function: StringFunction, args: Vec<TypedExpr>, span: Span) -> Result<TypedExpr, Error> {
    let types: Vec<SqlType> = args.iter().map(|arg| arg.data_type).collect();
    let data_type = result_type(function, &types, span)?;
    Ok(TypedExpr {
        kind: ExprKind::String { function, args },
        data_type,
    })
}

/// Checks the characters that `TRIM`, `LTRIM`, `RTRIM` or `BTRIM` trims:
/// `characters` as written and `typed` as bound.
///
/// Flink's `BinaryStringDataUtil.isSpaceString` takes the characters for
/// one space, and trims only spaces, if they are a Java `String` equal to
/// `" "`, or, when they are UTF-8 bytes, if only their first byte is a
/// space. Which of the two a value is depends on how Flink made it.
/// `compat/cases/string_trim_quirks` shows both:
///
/// - a string literal is a Java `String`: `TRIM(BOTH ' x' FROM ...)`
///   trims a set of characters (one space trims spaces either way);
/// - a `CONCAT` result is bytes: `TRIM(BOTH CONCAT(' ', s) FROM ...)` and
///   `LTRIM(..., CONCAT(' ', s))` trim only spaces. racewater takes it only
///   when the `CONCAT` reads a column, since Flink may compute a constant
///   one while planning and make a literal of it.
///
/// `BTRIM` is a function class of its own in Flink, which no case shows
/// with such characters: it takes only literals that do not start with a
/// space, and one space. Every other form of characters is not supported.
fn trim_characters(
    function: StringFunction,
    characters: &Expr,
    typed: &TypedExpr,
) -> Result<(), Error> {
    let btrim = function == StringFunction::Btrim;
    match characters {
        Expr::Literal {
            value: Literal::String(text),
            ..
        } if !btrim || text == " " || !text.starts_with(' ') => Ok(()),
        Expr::Literal {
            value: Literal::String(_),
            span,
        } => Err(Error::not_supported(
            *span,
            "BTRIM with characters that start with a space: Flink may trim only spaces then, \
             which is not checked yet",
        )),
        _ if !btrim && is_concat_of_column(typed) => Ok(()),
        other => Err(Error::not_supported(
            other.span(),
            format!(
                "{function} with characters that are not a string literal{}: what Flink trims \
                 then is not checked yet",
                if btrim {
                    ""
                } else {
                    " or a CONCAT of a column"
                }
            ),
        )),
    }
}

/// Whether `typed` is a `CONCAT` call that reads a column: a value that
/// Flink's `BinaryStringDataUtil.concat` makes as UTF-8 bytes.
fn is_concat_of_column(typed: &TypedExpr) -> bool {
    matches!(
        typed.kind,
        ExprKind::String {
            function: StringFunction::Concat,
            ..
        }
    ) && typed.column_refs().next().is_some()
}

/// Checks that `function` takes `count` arguments: from `min` to `max`.
fn arity(
    function: StringFunction,
    count: usize,
    min: usize,
    max: usize,
    span: Span,
) -> Result<(), Error> {
    if (min..=max).contains(&count) {
        return Ok(());
    }
    let takes = if max == usize::MAX {
        format!("at least {min}")
    } else if min == max {
        min.to_string()
    } else {
        format!("{min} or {max}")
    };
    let noun = if min == 1 && max != 2 {
        "argument"
    } else {
        "arguments"
    };
    Err(Error::invalid(
        span,
        format!("{function} takes {takes} {noun}, not {count}"),
    ))
}

/// The result type of `function` with arguments of `types`, or why Flink
/// or racewater rejects them.
///
/// Flink's operand rules check type families only, with type coercion off,
/// so an argument of the wrong family is
/// [`Invalid`](racewater_sql::ErrorKind::Invalid). racewater has no
/// nullability in its types, so `TO_NULLABLE` and `FORCE_NULLABLE` change
/// nothing here.
fn result_type(function: StringFunction, types: &[SqlType], span: Span) -> Result<SqlType, Error> {
    let name = function.name();
    let all_character = |types: &[SqlType], from: usize| {
        types
            .iter()
            .enumerate()
            .try_for_each(|(i, t)| character(name, from + i, *t, span))
    };
    let first = types.first().copied().unwrap_or(STRING);
    match function {
        // Calcite's `SqlStdOperatorTable.CONCAT`: operands
        // `STRING_SAME_SAME`, result `DYADIC_STRING_SUM_PRECISION_NULLABLE`.
        StringFunction::ConcatOperator => {
            if !types.iter().all(|t| is_character(*t)) {
                let list: Vec<String> = types.iter().map(ToString::to_string).collect();
                return Err(Error::invalid(
                    span,
                    format!(
                        "|| takes CHAR or VARCHAR operands, not {}",
                        list.join(" and ")
                    ),
                ));
            }
            let second = types.get(1).copied().unwrap_or(STRING);
            sum_type(first, second, span)
        }
        // Flink's `CONCAT_FUNCTION` and `CONCAT_WS`: one or more CHARACTER
        // operands, result `explicit(VARCHAR)` (STRING), `TO_NULLABLE`.
        StringFunction::Concat | StringFunction::ConcatWs => {
            arity(function, types.len(), 1, usize::MAX, span)?;
            all_character(types, 1)?;
            Ok(STRING)
        }
        // Calcite's `CHAR_LENGTH`: CHARACTER, `INTEGER_NULLABLE`.
        StringFunction::CharLength | StringFunction::CharacterLength => {
            arity(function, types.len(), 1, 1, span)?;
            all_character(types, 1)?;
            Ok(SqlType::Int)
        }
        // Calcite's `UPPER`, `LOWER` and `INITCAP`: CHARACTER,
        // `ARG0_NULLABLE`, so CHAR(n) stays CHAR(n).
        StringFunction::Upper | StringFunction::Lower | StringFunction::Initcap => {
            arity(function, types.len(), 1, 1, span)?;
            all_character(types, 1)?;
            Ok(first)
        }
        // Flink's `SUBSTRING`, `SUBSTR`, `LEFT` and `RIGHT`: (CHARACTER,
        // INTEGER [, INTEGER]), result `ARG0_VARCHAR_FORCE_NULLABLE`, so
        // CHAR(n) becomes VARCHAR(n). The SUBSTRING syntax may also bind
        // Calcite's `SqlSubstringFunction`, which takes any number for the
        // positions.
        StringFunction::Substring
        | StringFunction::Substr
        | StringFunction::Left
        | StringFunction::Right => {
            let max = if matches!(function, StringFunction::Left | StringFunction::Right) {
                2
            } else {
                3
            };
            arity(function, types.len(), 2, max, span)?;
            character(name, 1, first, span)?;
            for (i, t) in types.iter().enumerate().skip(1) {
                int_argument(name, i + 1, *t, function == StringFunction::Substring, span)?;
            }
            Ok(to_varying(first))
        }
        // Calcite's `SqlPositionFunction`: `STRING_SAME_SAME`,
        // `INTEGER_NULLABLE`.
        StringFunction::Position => {
            all_character(types, 1)?;
            Ok(SqlType::Int)
        }
        // Flink's `LOCATE`: (CHARACTER, CHARACTER [, INTEGER]),
        // `INTEGER_NULLABLE`.
        StringFunction::Locate => {
            arity(function, types.len(), 2, 3, span)?;
            all_character(&types[..2], 1)?;
            if let Some(from) = types.get(2) {
                int_argument(name, 3, *from, false, span)?;
            }
            Ok(SqlType::Int)
        }
        // Flink's `INSTR` takes 2, 3 or 4 operands, but its documentation
        // shows only 2: the others are not supported.
        StringFunction::Instr => {
            if (3..=4).contains(&types.len()) {
                return Err(Error::not_supported(
                    span,
                    "INSTR with a start or an occurrence: Flink's documentation shows only \
                     INSTR(s, sub)",
                ));
            }
            arity(function, types.len(), 2, 2, span)?;
            all_character(types, 1)?;
            Ok(SqlType::Int)
        }
        // Calcite's `SqlTrimFunction` (`ARG2`, `TO_NULLABLE`, `TO_VARYING`)
        // and Flink's `LTRIM` and `RTRIM` (`ARG0`, `TO_NULLABLE`,
        // `TO_VARYING`): VARCHAR of the string's length.
        StringFunction::Trim(_) | StringFunction::Ltrim | StringFunction::Rtrim => {
            arity(function, types.len(), 1, 2, span)?;
            all_character(types, 1)?;
            Ok(to_varying(first))
        }
        // Flink's `BTRIM`: CHARACTER_STRING operands,
        // `nullableIfArgs(explicit(STRING))`.
        StringFunction::Btrim => {
            arity(function, types.len(), 1, 2, span)?;
            all_character(types, 1)?;
            Ok(STRING)
        }
        // Calcite's `SqlOverlayFunction`: (STRING, STRING, INTEGER
        // [, INTEGER]), `DYADIC_STRING_SUM_PRECISION_NULLABLE_VARYING`.
        // Flink's `SqlFunctionUtils.overlay` takes `long` positions.
        StringFunction::Overlay => {
            all_character(&types[..2], 1)?;
            for (i, t) in types.iter().enumerate().skip(2) {
                integer(name, i + 1, *t, span)?;
            }
            Ok(to_varying(sum_type(first, types[1], span)?))
        }
    }
}

/// Computes `function` of the arguments `operands` for the rows where
/// `active` is true; `args` holds each argument's values.
pub(crate) fn evaluate(
    function: StringFunction,
    operands: &[TypedExpr],
    args: &[Vec<Option<Value>>],
    active: &[bool],
) -> Result<Vec<Option<Value>>, EvalError> {
    let characters = match operands.get(1) {
        Some(typed) if is_concat_of_column(typed) => Characters::Bytes,
        _ => Characters::Text,
    };
    active
        .iter()
        .enumerate()
        .map(|(row, &on)| {
            if !on {
                return Ok(None);
            }
            let values: Vec<Option<&Value>> = args
                .iter()
                .map(|column| column.get(row).and_then(Option::as_ref))
                .collect();
            if function == StringFunction::ConcatWs {
                return Ok(concat_ws_nullable(&values).map(Value::String));
            }
            match values.into_iter().collect::<Option<Vec<&Value>>>() {
                Some(values) => compute(function, &values, characters),
                None => Ok(None),
            }
        })
        .collect()
}

/// How Flink holds the characters of a `TRIM`, `LTRIM` or `RTRIM` (see
/// [`trim_characters`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Characters {
    /// A Java `String`: a set of characters, also when it starts with a
    /// space.
    Text,
    /// UTF-8 bytes: only spaces are trimmed when the first byte is a space.
    Bytes,
}

/// The text of a string value; binding gives no other value here.
fn as_text(value: &Value) -> &str {
    match value {
        Value::String(s) => s,
        _ => "",
    }
}

/// The integer of an integer value; binding gives no other value here.
fn as_int(value: &Value) -> i64 {
    match value {
        Value::Integer(i) => *i,
        _ => 0,
    }
}

/// A count or index as an INT value.
fn int_value(n: usize) -> Value {
    Value::Integer(i64::try_from(n).unwrap_or(i64::MAX))
}

/// `function` on one row whose arguments are all not `NULL`; `None` is
/// `NULL`. `characters` says how Flink holds the characters of a trim.
fn compute(
    function: StringFunction,
    values: &[&Value],
    characters: Characters,
) -> Result<Option<Value>, EvalError> {
    let text = |i: usize| values.get(i).map_or("", |v| as_text(v));
    let int = |i: usize| values.get(i).map(|v| as_int(v));
    let s = text(0);
    let trimmed = |side| -> Result<Option<Value>, EvalError> {
        let set = trim_set(function, values.get(1).map(|v| as_text(v)), characters)?;
        Ok(Some(Value::String(trim(s, set, side))))
    };
    Ok(Some(match function {
        StringFunction::ConcatOperator | StringFunction::Concat => {
            Value::String(values.iter().map(|v| as_text(v)).collect())
        }
        StringFunction::ConcatWs => {
            Value::String(concat_ws(s, values.iter().skip(1).map(|v| as_text(v))))
        }
        StringFunction::CharLength | StringFunction::CharacterLength => int_value(char_count(s)),
        StringFunction::Upper => Value::String(case::convert(s, Case::Upper)?),
        StringFunction::Lower => Value::String(case::convert(s, Case::Lower)?),
        StringFunction::Initcap => Value::String(initcap(s)),
        StringFunction::Substring | StringFunction::Substr => {
            let length = int(2).unwrap_or(i32::MAX.into());
            return Ok(substring_sql(s, int(1).unwrap_or(1), length).map(Value::String));
        }
        StringFunction::Left => Value::String(left(s, int(1).unwrap_or(0))),
        StringFunction::Right => Value::String(right(s, int(1).unwrap_or(0))),
        StringFunction::Position => position(text(0), text(1)),
        StringFunction::Instr => position(text(1), text(0)),
        StringFunction::Locate => locate(text(0), text(1), int(2).unwrap_or(1))?,
        StringFunction::Trim(side) => return trimmed(side),
        StringFunction::Ltrim => return trimmed(TrimSide::Leading),
        StringFunction::Rtrim => return trimmed(TrimSide::Trailing),
        StringFunction::Btrim => return trimmed(TrimSide::Both),
        StringFunction::Overlay => Value::String(overlay(s, text(1), int(2).unwrap_or(1), int(3))?),
    }))
}

/// `CONCAT_WS` of one row: `NULL` if the separator is, and the other
/// `NULL` arguments left out (Flink's `BinaryStringDataUtil.concatWs`).
fn concat_ws_nullable(values: &[Option<&Value>]) -> Option<String> {
    let (separator, inputs) = values.split_first()?;
    let separator = as_text((*separator)?);
    Some(concat_ws(
        separator,
        inputs.iter().flatten().map(|v| as_text(v)),
    ))
}

/// The `inputs` with `separator` between each two.
fn concat_ws<'a>(separator: &str, inputs: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for (i, input) in inputs.enumerate() {
        if i > 0 {
            out.push_str(separator);
        }
        out.push_str(input);
    }
    out
}

/// Flink's `SqlFunctionUtils.initcap`: only ASCII letters and digits make
/// up words; the first letter of a word goes to upper case and the others
/// to lower case. Every other character, such as a space or a letter
/// outside ASCII, ends a word and is left as it is. Flink walks UTF-16
/// units, and both units of a character outside the Basic Multilingual
/// Plane end a word, the same as the character does here.
fn initcap(s: &str) -> String {
    let mut start = true;
    s.chars()
        .map(|c| {
            let word = c.is_ascii_alphanumeric();
            let out = if start {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            };
            start = !word;
            out
        })
        .collect()
}

/// `SUBSTRING(s FROM pos FOR length)` and `SUBSTR`: Flink's
/// `BinaryStringDataUtil.substringSQL(s, pos, length)`, in code points:
/// `None` (`NULL`) for a negative length; from `pos` (from 1) when it is
/// positive, from the start when it is 0, and counted from the end when it
/// is negative. `compat/cases/string_substring_quirks` shows each of these
/// (`FROM 0`, `-2`, `-5` and the lengths -2, -1 and 0).
fn substring_sql(s: &str, pos: i64, length: i64) -> Option<String> {
    if length < 0 {
        return None;
    }
    let count = i64::try_from(char_count(s)).unwrap_or(i64::MAX);
    let start = match pos {
        1.. => pos - 1,
        0 => 0,
        _ => count + pos,
    };
    if start < 0 || start >= count {
        return Some(String::new());
    }
    let end = if count - start < length {
        count
    } else {
        start + length
    };
    let index = |n: i64| usize::try_from(n).unwrap_or(0);
    Some(char_substring(s, index(start), index(end)).to_owned())
}

/// `LEFT(s, n)`, as Flink's `StringCallGen.generateLeft`: the empty string
/// for `n <= 0`.
fn left(s: &str, n: i64) -> String {
    if n <= 0 {
        String::new()
    } else {
        substring_sql(s, 1, n).unwrap_or_default()
    }
}

/// `RIGHT(s, n)`, as Flink's `StringCallGen.generateRight`: the empty
/// string for `n <= 0`, and all of `s` when `n` is at least its length.
fn right(s: &str, n: i64) -> String {
    if n <= 0 {
        String::new()
    } else if n >= i64::try_from(char_count(s)).unwrap_or(i64::MAX) {
        s.to_owned()
    } else {
        substring_sql(s, -n, i32::MAX.into()).unwrap_or_default()
    }
}

/// Where `needle` first starts in `haystack`, from 1, or 0: Flink's
/// `SqlFunctionUtils.position`. An empty needle is at 1.
fn position(needle: &str, haystack: &str) -> Value {
    int_value(index_of(haystack, needle, 0).map_or(0, |i| i + 1))
}

/// `LOCATE(needle, haystack, from)`: Flink's `SqlFunctionUtils.position`
/// from code point `from` (from 1). As `compat/cases/string_locate_quirks`
/// shows, a `from` of 0 or below searches from the start, and an empty
/// needle is at 1 whatever `from` is.
///
/// # Errors
///
/// `from` of -2147483648, for which Flink's `from - 1` wraps around in a
/// Java `int`: what it gives then is not checked yet.
fn locate(needle: &str, haystack: &str, from: i64) -> Result<Value, EvalError> {
    if from <= i64::from(i32::MIN) {
        return Err(EvalError::not_supported(format!(
            "LOCATE from position {from}: Flink's Java int wraps around then, which is not \
             checked yet"
        )));
    }
    Ok(int_value(
        index_of(haystack, needle, from - 1).map_or(0, |i| i + 1),
    ))
}

/// The characters that `function` trims, of the `given` ones held as
/// `held`: `None` trims spaces. Characters held as bytes whose first byte
/// is a space trim only spaces (Flink's `isSpaceString`, shown by
/// `compat/cases/string_trim_quirks`).
///
/// # Errors
///
/// Empty characters held as bytes: Flink's `isSpaceString` reads a byte
/// past their end, and what it finds there is not checked.
fn trim_set(
    function: StringFunction,
    given: Option<&str>,
    held: Characters,
) -> Result<Option<&str>, EvalError> {
    match (given, held) {
        (Some(""), Characters::Bytes) => Err(EvalError::not_supported(format!(
            "{function} with characters that are an empty CONCAT result: Flink reads a byte past \
             their end, which is not checked yet"
        ))),
        (Some(text), Characters::Bytes) if text.starts_with(' ') => Ok(None),
        _ => Ok(given),
    }
}

/// Flink's `BinaryStringDataUtil.trim`, `trimLeft` and `trimRight`: the
/// code points of `s` at `side` that occur anywhere in `characters` are
/// removed. Without characters, only spaces (U+0020) are.
fn trim(s: &str, characters: Option<&str>, side: TrimSide) -> String {
    let characters = characters.unwrap_or(" ");
    let remove = |c: char| characters.contains(c);
    let s = match side {
        TrimSide::Both | TrimSide::Leading => s.trim_start_matches(remove),
        TrimSide::Trailing => s,
    };
    let s = match side {
        TrimSide::Both | TrimSide::Trailing => s.trim_end_matches(remove),
        TrimSide::Leading => s,
    };
    s.to_owned()
}

/// `OVERLAY(s PLACING replacement FROM start [FOR length])`: Flink's
/// `SqlFunctionUtils.overlay`, in UTF-16 units. Without a length, the
/// length is the replacement's.
///
/// As `compat/cases/string_overlay_quirks` shows, a start of 0 or below or
/// past the end gives `s` unchanged, a length of 0 or below (also that of
/// an empty replacement without `FOR`) drops the rest of `s`, and a start
/// inside a character outside the Basic Multilingual Plane leaves half of
/// it, which Flink stores as `?` (see [`overlay_text`]).
///
/// # Errors
///
/// A length that is not a Java `int` (Flink casts it to one), a start and
/// length past what a Java `int` holds, and a cut that leaves the second
/// half of a character: none of them is checked yet.
fn overlay(
    s: &str,
    replacement: &str,
    start: i64,
    length: Option<i64>,
) -> Result<String, EvalError> {
    let text = s;
    let s = utf16_units(s);
    let replacement = utf16_units(replacement);
    let units = |v: &[u16]| i64::try_from(v.len()).unwrap_or(i64::MAX);
    let length = length.unwrap_or(units(&replacement));
    if start < 1 || start > units(&s) {
        return Ok(text.to_owned());
    }
    if i32::try_from(length).is_err() {
        return Err(EvalError::not_supported(format!(
            "OVERLAY of length {length}: Flink casts it to a Java int, which is not checked yet"
        )));
    }
    if start + length > i64::from(i32::MAX) {
        return Err(EvalError::not_supported(format!(
            "OVERLAY from position {start} of length {length}: past what Flink's Java int \
             holds"
        )));
    }
    // The start is from 1 to the length of `s`.
    let index = |n: i64| usize::try_from(n).unwrap_or(0);
    let start = index(start);
    let mut out = s[..start - 1].to_vec();
    out.extend_from_slice(&replacement);
    if length > 0 && start + index(length) <= s.len() {
        out.extend_from_slice(&s[start - 1 + index(length)..]);
    }
    overlay_text(&out)
}

/// The text of the UTF-16 `units` that `OVERLAY` computed. Flink stores the
/// first half of a character outside the Basic Multilingual Plane, left
/// alone, as `?`: `OVERLAY(CONCAT('a😀b', s) PLACING 'X' FROM 3)` gives
/// `a?Xb1` in `compat/cases/string_overlay_quirks`.
///
/// # Errors
///
/// [`NotSupported`](crate::EvalErrorKind::NotSupported) for the second
/// half of such a character left alone, which no case shows.
fn overlay_text(units: &[u16]) -> Result<String, EvalError> {
    let high = |unit: u16| (0xd800..0xdc00).contains(&unit);
    let low = |unit: u16| (0xdc00..0xe000).contains(&unit);
    let mut out = units.to_vec();
    let mut i = 0;
    while i < out.len() {
        if high(out[i]) {
            if out.get(i + 1).is_some_and(|&next| low(next)) {
                i += 1;
            } else {
                out[i] = u16::from(b'?');
            }
        }
        i += 1;
    }
    from_utf16(&out, "OVERLAY")
}

/// The call in one line: `(a || b)`, `POSITION(a IN b)`,
/// `SUBSTRING(s FROM a FOR b)`, `TRIM(BOTH 'x' FROM s)`,
/// `OVERLAY(s PLACING r FROM a FOR b)`, and `NAME(a, b)` for the others.
pub(crate) fn write_call(
    f: &mut fmt::Formatter<'_>,
    function: StringFunction,
    args: &[TypedExpr],
) -> fmt::Result {
    match (function, args) {
        (StringFunction::ConcatOperator, [left, right]) => write!(f, "({left} || {right})"),
        (StringFunction::Position, [needle, haystack]) => {
            write!(f, "POSITION({needle} IN {haystack})")
        }
        (StringFunction::Substring, [s, start, length @ ..]) => {
            write!(f, "SUBSTRING({s} FROM {start}")?;
            write_for(f, length)
        }
        (StringFunction::Trim(side), [s, characters @ ..]) => {
            let side = match side {
                TrimSide::Both => "BOTH",
                TrimSide::Leading => "LEADING",
                TrimSide::Trailing => "TRAILING",
            };
            write!(f, "TRIM({side} ")?;
            for characters in characters {
                write!(f, "{characters} ")?;
            }
            write!(f, "FROM {s})")
        }
        (StringFunction::Overlay, [s, replacement, start, length @ ..]) => {
            write!(f, "OVERLAY({s} PLACING {replacement} FROM {start}")?;
            write_for(f, length)
        }
        (function, args) => {
            write!(f, "{function}(")?;
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{arg}")?;
            }
            f.write_str(")")
        }
    }
}

/// ` FOR length` if there is a length, and the closing parenthesis.
fn write_for(f: &mut fmt::Formatter<'_>, length: &[TypedExpr]) -> fmt::Result {
    for length in length {
        write!(f, " FOR {length}")?;
    }
    f.write_str(")")
}
