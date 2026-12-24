//! Flink's other string functions, written as plain calls: `LPAD`, `RPAD`,
//! `REPEAT`, `REPLACE`, `REVERSE`, `TRANSLATE`, `SPLIT_INDEX`, `ASCII`,
//! `CHR`, `STARTSWITH`, `ENDSWITH`, `ELT`, `IS_ALPHA`, `IS_DIGIT`,
//! `IS_DECIMAL`, `PARSE_URL`, `URL_ENCODE`, `URL_DECODE`, `INET_ATON`,
//! `INET_NTOA` and `PRINTF`, with the result type Flink 2.3.1 gives each and
//! the result its Java code computes.
//!
//! Sources followed (Flink tag `release-2.3.1`, commons-lang3 3.18.0, the
//! version Flink uses): `FlinkSqlOperatorTable` and
//! `BuiltInFunctionDefinitions` for the types; `StringCallGen` and
//! `SqlFunctionUtils` (`lpad`, `rpad`, `repeat`, `replace`, `splitIndex`,
//! `chr`, `isAlpha`, `isDigit`, `isDecimal`, `parseUrl`),
//! `BinaryStringDataUtil.reverse`, `EncodingUtils.repeat`, commons-lang3
//! `StringUtils` (`splitByWholeSeparatorPreserveAllTokens`,
//! `splitPreserveAllTokens`, `isAlpha`, `isNumeric`), and the runtime
//! classes `TranslateFunction`, `EltFunction`, `StartsWithFunction`,
//! `EndsWithFunction`, `UrlEncodeFunction`, `UrlDecodeFunction`,
//! `InetAtonFunction`, `InetNtoaFunction` and `PrintfFunction`. Java's own
//! behaviour comes from its public documentation only, and is checked
//! against the Java of the pinned Flink image in CI (see [`java`]).
//!
//! Positions and lengths count code points in `LPAD`, `RPAD`, `REVERSE`
//! and `TRANSLATE`, as Flink's code does; `REPLACE`, `REPEAT` and
//! `SPLIT_INDEX` work on whole strings, where the unit does not matter.
//! CHAR(n) values keep their trailing spaces, as everywhere.
//!
//! racewater copies a form whose Flink result looks like a quirk only once
//! a recorded case shows what Flink does. Until then it stops with a not
//! supported error, while planning where the form shows in the types, and
//! otherwise on the first row that needs it:
//!
//! - `LPAD` and `RPAD` with a negative length or an empty pad (Flink gives
//!   `NULL`, even where the type says NOT NULL);
//! - `REPLACE` of the empty string, and `SPLIT_INDEX` with an empty
//!   separator (which splits at whitespace);
//! - `ASCII` of a string that starts with a character outside ASCII (Flink
//!   gives a negative number), and `CHR` of a negative number;
//! - `ELT` with an index that is not an INT (Flink's `EltFunction` casts it
//!   to `Integer`), or a constant index other than a literal;
//! - `IS_DIGIT` and `IS_DECIMAL` of a `NULL` number (Flink's generated code
//!   passes a default value then), `IS_DECIMAL` of a DECIMAL, and text that
//!   Java's `Double.parseDouble` alone takes: spaces around it, `NaN`,
//!   `Infinity`, hexadecimal and a type suffix such as `1d`;
//! - `IS_ALPHA`, `IS_DIGIT` and `IS_DECIMAL` of text with a character of the
//!   Basic Multilingual Plane outside ASCII, which needs Java's Unicode
//!   tables;
//! - `URL_DECODE` of a `%` without two hexadecimal digits, or of bytes that
//!   are not UTF-8.
//!
//! `PRINTF` takes a format that is a string literal, with `%s`, `%d`, `%x`
//! and `%%`, the flags `-`, `+`, space, `0` and `#` where Java allows them,
//! and widths (see [`printf`]); `PARSE_URL` takes `http` and `https` URLs of
//! a plain form (see [`url`]). Both are not supported until the Java results
//! that check them are recorded.
//!
//! A result longer than [`MAX_RESULT`] characters stops with a not supported
//! error: Flink's Java runs out of memory or overflows an `int` somewhere
//! above it, at a point racewater cannot know.

use std::collections::HashMap;
use std::fmt;

use racewater_sql::ast::{Expr, Ident};
use racewater_sql::types::SqlType;
use racewater_sql::{Error, Span};

use crate::error::EvalError;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind as bind_expr};
use crate::rules;
use crate::string::helpers::{STRING, character, int_argument, integer, is_character, length};

mod java;
mod printf;
#[cfg(test)]
mod tests;
mod url;

/// The longest result, in UTF-16 units, that `LPAD`, `RPAD`, `REPEAT` and
/// `REPLACE` make.
pub(crate) const MAX_RESULT: usize = 1 << 24;

/// One of Flink's other string functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringExtraFunction {
    /// `LPAD(s, length, pad)`.
    Lpad,
    /// `RPAD(s, length, pad)`.
    Rpad,
    /// `REPEAT(s, n)`.
    Repeat,
    /// `REPLACE(s, from, to)`.
    Replace,
    /// `REVERSE(s)`.
    Reverse,
    /// `TRANSLATE(s, from, to)`.
    Translate,
    /// `SPLIT_INDEX(s, separator, index)`, where the separator is a string
    /// or the code of a character.
    SplitIndex,
    /// `ASCII(s)`.
    Ascii,
    /// `CHR(n)`.
    Chr,
    /// `STARTSWITH(s, prefix)`.
    StartsWith,
    /// `ENDSWITH(s, suffix)`.
    EndsWith,
    /// `ELT(index, e1, e2, ...)`.
    Elt,
    /// `IS_ALPHA(x)`.
    IsAlpha,
    /// `IS_DIGIT(x)`.
    IsDigit,
    /// `IS_DECIMAL(x)`.
    IsDecimal,
    /// `PARSE_URL(url, part [, key])`.
    ParseUrl,
    /// `URL_ENCODE(s)`.
    UrlEncode,
    /// `URL_DECODE(s)`.
    UrlDecode,
    /// `INET_ATON(s)`.
    InetAton,
    /// `INET_NTOA(n)`.
    InetNtoa,
    /// `PRINTF(format, ...)`.
    Printf,
}

/// Every function, for finding one by name.
const FUNCTIONS: [StringExtraFunction; 21] = [
    StringExtraFunction::Lpad,
    StringExtraFunction::Rpad,
    StringExtraFunction::Repeat,
    StringExtraFunction::Replace,
    StringExtraFunction::Reverse,
    StringExtraFunction::Translate,
    StringExtraFunction::SplitIndex,
    StringExtraFunction::Ascii,
    StringExtraFunction::Chr,
    StringExtraFunction::StartsWith,
    StringExtraFunction::EndsWith,
    StringExtraFunction::Elt,
    StringExtraFunction::IsAlpha,
    StringExtraFunction::IsDigit,
    StringExtraFunction::IsDecimal,
    StringExtraFunction::ParseUrl,
    StringExtraFunction::UrlEncode,
    StringExtraFunction::UrlDecode,
    StringExtraFunction::InetAton,
    StringExtraFunction::InetNtoa,
    StringExtraFunction::Printf,
];

impl StringExtraFunction {
    /// The function's name in upper case, as Flink knows it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Lpad => "LPAD",
            Self::Rpad => "RPAD",
            Self::Repeat => "REPEAT",
            Self::Replace => "REPLACE",
            Self::Reverse => "REVERSE",
            Self::Translate => "TRANSLATE",
            Self::SplitIndex => "SPLIT_INDEX",
            Self::Ascii => "ASCII",
            Self::Chr => "CHR",
            Self::StartsWith => "STARTSWITH",
            Self::EndsWith => "ENDSWITH",
            Self::Elt => "ELT",
            Self::IsAlpha => "IS_ALPHA",
            Self::IsDigit => "IS_DIGIT",
            Self::IsDecimal => "IS_DECIMAL",
            Self::ParseUrl => "PARSE_URL",
            Self::UrlEncode => "URL_ENCODE",
            Self::UrlDecode => "URL_DECODE",
            Self::InetAton => "INET_ATON",
            Self::InetNtoa => "INET_NTOA",
            Self::Printf => "PRINTF",
        }
    }
}

impl fmt::Display for StringExtraFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The typed call of the function `name`, or `None` if none of these
/// functions has that name. Names are matched in any case, as Flink does;
/// a quoted name is not matched.
pub(crate) fn bind_function(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    bind_with(name, args, span, columns, java::recorded())
}

/// [`bind_function`], with whether the Java results that check `PRINTF`
/// and `PARSE_URL` are recorded.
fn bind_with(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
    java_checked: bool,
) -> Result<Option<TypedExpr>, Error> {
    let found = FUNCTIONS
        .iter()
        .find(|f| !name.quoted && name.value.eq_ignore_ascii_case(f.name()));
    let Some(&function) = found else {
        return Ok(None);
    };
    let args = args
        .iter()
        .map(|arg| bind_expr(arg, columns))
        .collect::<Result<Vec<_>, _>>()?;
    let data_type = result_type(function, &args, span, java_checked)?;
    Ok(Some(TypedExpr {
        kind: ExprKind::StringExtra { function, args },
        data_type,
    }))
}

/// Checks that `function` takes `count` arguments: from `min` to `max`.
fn arity(name: &str, count: usize, min: usize, max: usize, span: Span) -> Result<(), Error> {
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
        format!("{name} takes {takes} {noun}, not {count}"),
    ))
}

/// The result type of `function` with the arguments `args`, or why Flink
/// or racewater rejects them. Flink checks type families only, with type
/// coercion off, so an argument of another family is
/// [`Invalid`](racewater_sql::ErrorKind::Invalid).
fn result_type(
    function: StringExtraFunction,
    args: &[TypedExpr],
    span: Span,
    java_checked: bool,
) -> Result<SqlType, Error> {
    let name = function.name();
    let types: Vec<SqlType> = args.iter().map(|arg| arg.data_type).collect();
    let all_character = |count: usize| {
        arity(name, types.len(), count, count, span)?;
        types
            .iter()
            .enumerate()
            .try_for_each(|(i, t)| character(name, i + 1, *t, span))
    };
    match function {
        // FlinkSqlOperatorTable: LPAD and RPAD take (CHARACTER, INTEGER,
        // CHARACTER), REPEAT (CHARACTER, INTEGER), all
        // `explicit(VARCHAR)` with `TO_NULLABLE`, which is STRING. The Java
        // methods take an `int` length.
        StringExtraFunction::Lpad | StringExtraFunction::Rpad | StringExtraFunction::Repeat => {
            let count = if function == StringExtraFunction::Repeat {
                2
            } else {
                3
            };
            arity(name, types.len(), count, count, span)?;
            character(name, 1, types[0], span)?;
            int_argument(name, 2, types[1], false, span)?;
            if let Some(pad) = types.get(2) {
                character(name, 3, *pad, span)?;
            }
            Ok(STRING)
        }
        // FlinkSqlOperatorTable: REPLACE takes three CHARACTER operands,
        // `explicit(VARCHAR)`; BuiltInFunctionDefinitions: TRANSLATE takes
        // three CHARACTER_STRING operands, `explicit(STRING())`.
        StringExtraFunction::Replace | StringExtraFunction::Translate => {
            all_character(3)?;
            Ok(STRING)
        }
        // FlinkSqlOperatorTable: REVERSE takes CHARACTER,
        // `VARCHAR_FORCE_NULLABLE`; BuiltInFunctionDefinitions: URL_ENCODE and
        // URL_DECODE take CHARACTER_STRING, `explicit(STRING())`.
        StringExtraFunction::Reverse
        | StringExtraFunction::UrlEncode
        | StringExtraFunction::UrlDecode => {
            all_character(1)?;
            Ok(STRING)
        }
        // FlinkSqlOperatorTable: SPLIT_INDEX takes (CHARACTER, INTEGER,
        // INTEGER) or (CHARACTER, CHARACTER, INTEGER),
        // `VARCHAR_FORCE_NULLABLE`; both `splitIndex` methods take `int`s.
        StringExtraFunction::SplitIndex => {
            arity(name, types.len(), 3, 3, span)?;
            character(name, 1, types[0], span)?;
            if !is_character(types[1]) {
                if !rules::is_integer(types[1]) {
                    return Err(Error::invalid(
                        span,
                        format!(
                            "argument 2 of {name} must be CHAR, VARCHAR or an integer, not {}",
                            types[1]
                        ),
                    ));
                }
                int_argument(name, 2, types[1], false, span)?;
            }
            int_argument(name, 3, types[2], false, span)?;
            Ok(STRING)
        }
        // FlinkSqlOperatorTable: ASCII takes CHARACTER, `INTEGER_NULLABLE`.
        StringExtraFunction::Ascii => {
            all_character(1)?;
            Ok(SqlType::Int)
        }
        // FlinkSqlOperatorTable: CHR takes the INTEGER family,
        // `VARCHAR_FORCE_NULLABLE`; `SqlFunctionUtils.chr` takes a `long`.
        // BuiltInFunctionDefinitions: INET_NTOA takes INTEGER_NUMERIC,
        // `explicit(STRING())`, and reads it as a `Number`.
        StringExtraFunction::Chr | StringExtraFunction::InetNtoa => {
            arity(name, types.len(), 1, 1, span)?;
            integer(name, 1, types[0], span)?;
            Ok(STRING)
        }
        // BuiltInFunctionDefinitions: STARTSWITH and ENDSWITH take two
        // CHARACTER_STRING (or two BINARY_STRING, which racewater does not
        // have), `nullableIfArgs(explicit(BOOLEAN()))`.
        StringExtraFunction::StartsWith | StringExtraFunction::EndsWith => {
            all_character(2)?;
            Ok(SqlType::Boolean)
        }
        StringExtraFunction::Elt => elt_type(args, span),
        StringExtraFunction::IsAlpha
        | StringExtraFunction::IsDigit
        | StringExtraFunction::IsDecimal => is_kind_type(function, &types, span),
        // FlinkSqlOperatorTable: PARSE_URL takes two or three CHARACTER
        // operands, `VARCHAR_FORCE_NULLABLE`.
        StringExtraFunction::ParseUrl => {
            arity(name, types.len(), 2, 3, span)?;
            types
                .iter()
                .enumerate()
                .try_for_each(|(i, t)| character(name, i + 1, *t, span))?;
            java_check(name, java_checked, span)?;
            Ok(STRING)
        }
        // BuiltInFunctionDefinitions: INET_ATON takes CHARACTER_STRING,
        // `explicit(BIGINT())`.
        StringExtraFunction::InetAton => {
            all_character(1)?;
            Ok(SqlType::BigInt)
        }
        StringExtraFunction::Printf => {
            printf_type(args, &types, span)?;
            java_check(name, java_checked, span)?;
            Ok(STRING)
        }
    }
}

/// The type of `IS_ALPHA`, `IS_DIGIT` or `IS_DECIMAL`.
///
/// `FlinkSqlOperatorTable`: each takes CHARACTER or NUMERIC, with the type
/// `ReturnTypes.BOOLEAN`. `IS_DECIMAL` of a DECIMAL gets a `DecimalData`,
/// which `SqlFunctionUtils.isDecimal` does not take for a number: not
/// supported until a recorded case shows it.
fn is_kind_type(
    function: StringExtraFunction,
    types: &[SqlType],
    span: Span,
) -> Result<SqlType, Error> {
    let name = function.name();
    arity(name, types.len(), 1, 1, span)?;
    let t = types[0];
    let number = rules::is_integer(t)
        || matches!(
            t,
            SqlType::Float | SqlType::Double | SqlType::Decimal { .. }
        );
    if !is_character(t) && !number {
        return Err(Error::invalid(
            span,
            format!("argument 1 of {name} must be a string or a number, not {t}"),
        ));
    }
    if function == StringExtraFunction::IsDecimal && matches!(t, SqlType::Decimal { .. }) {
        return Err(Error::not_supported(
            span,
            "IS_DECIMAL of a DECIMAL: Flink's isDecimal gets a DecimalData, which it does not \
             take for a number, and that is not checked yet",
        ));
    }
    Ok(SqlType::Boolean)
}

/// Checks a `PRINTF` call.
///
/// `BuiltInFunctionDefinitions`: PRINTF takes a `CHARACTER_STRING` format
/// and any arguments, with the type `explicit(STRING())`. racewater takes a
/// format that is a string literal, in the part of Java's format language
/// that [`printf`] reads, with arguments that fit its conversions.
fn printf_type(args: &[TypedExpr], types: &[SqlType], span: Span) -> Result<(), Error> {
    let name = StringExtraFunction::Printf.name();
    arity(name, types.len(), 1, usize::MAX, span)?;
    character(name, 1, types[0], span)?;
    let ExprKind::Literal(Some(Value::String(format))) = &args[0].kind else {
        return Err(Error::not_supported(
            span,
            "PRINTF with a format that is not a string literal",
        ));
    };
    let pieces = printf::parse(format).map_err(|why| {
        Error::not_supported(span, format!("PRINTF with the format {format:?}: {why}"))
    })?;
    printf::check(&pieces, &types[1..])
        .map_err(|why| Error::not_supported(span, format!("PRINTF {why}")))
}

/// Checks that the Java results that check `function` are recorded.
fn java_check(name: &str, java_checked: bool, span: Span) -> Result<(), Error> {
    if java_checked {
        Ok(())
    } else {
        Err(Error::not_supported(
            span,
            format!(
                "{name}: the Java results that check it are not recorded yet \
                 (crates/functions/src/string_extras/java17.txt)"
            ),
        ))
    }
}

/// The type of `ELT(index, e1, ...)`.
///
/// `BuiltInFunctionDefinitions`: the index is `INTEGER_NUMERIC` (a negative
/// literal fails), the others all `CHARACTER_STRING` (or all `BINARY_STRING`),
/// and the type is `forceNullable(commonRange(from(1)))`, which is
/// `LogicalTypeMerging.findCommonType` of the others: CHAR(n) if all are
/// CHAR(n), else VARCHAR of the longest.
///
/// `EltFunction` gets the index as a `Number` and casts it to `int`, which
/// works only for an `Integer`: an index that is not an INT is not
/// supported. A constant index other than a literal is not either, since
/// Flink rejects it when it is a negative literal after planning.
fn elt_type(args: &[TypedExpr], span: Span) -> Result<SqlType, Error> {
    let name = StringExtraFunction::Elt.name();
    arity(name, args.len(), 2, usize::MAX, span)?;
    let index = &args[0];
    if !rules::is_integer(index.data_type) {
        return Err(Error::invalid(
            span,
            format!(
                "argument 1 of ELT must be an integer, not {}",
                index.data_type
            ),
        ));
    }
    if index.data_type != SqlType::Int {
        return Err(Error::not_supported(
            span,
            format!(
                "ELT with a {} index: Flink's EltFunction casts the index to an Integer, and \
                 what it does with another type is not checked yet",
                index.data_type
            ),
        ));
    }
    let allowed = match &index.kind {
        ExprKind::Literal(Some(Value::Integer(i))) => *i >= 0,
        ExprKind::Literal(None) => true,
        _ => index.column_refs().next().is_some(),
    };
    if !allowed {
        return Err(Error::not_supported(
            span,
            "ELT with a constant index that is not a literal 0 or above: Flink rejects a \
             negative literal, and what it does with this one is not checked yet",
        ));
    }
    let types: Vec<SqlType> = args[1..].iter().map(|arg| arg.data_type).collect();
    for (i, t) in types.iter().enumerate() {
        character(name, i + 2, *t, span)?;
    }
    let first = types[0];
    if matches!(first, SqlType::Char(_)) && types.iter().all(|t| *t == first) {
        return Ok(first);
    }
    Ok(SqlType::Varchar(
        types.iter().map(|t| length(*t)).max().unwrap_or(0),
    ))
}

/// Computes `function` for the rows where `active` is true; `values` holds
/// each argument's values, and `args` the arguments themselves.
pub(crate) fn evaluate(
    function: StringExtraFunction,
    args: &[TypedExpr],
    values: &[Vec<Option<Value>>],
    active: &[bool],
) -> Result<Vec<Option<Value>>, EvalError> {
    let types: Vec<SqlType> = args.iter().map(|arg| arg.data_type).collect();
    let pieces = if function == StringExtraFunction::Printf {
        printf_pieces(args)?
    } else {
        Vec::new()
    };
    active
        .iter()
        .enumerate()
        .map(|(row, &on)| {
            if !on {
                return Ok(None);
            }
            let values: Vec<Option<&Value>> = values
                .iter()
                .map(|column| column.get(row).and_then(Option::as_ref))
                .collect();
            compute(function, &types, &values, &pieces)
        })
        .collect()
}

/// The parts of the format of a `PRINTF` call, which binding checked.
///
/// # Errors
///
/// A format that is not a string literal, or that racewater does not
/// take: binding rejects both, so neither comes here.
fn printf_pieces(args: &[TypedExpr]) -> Result<Vec<printf::Piece>, EvalError> {
    let Some(ExprKind::Literal(Some(Value::String(format)))) = args.first().map(|arg| &arg.kind)
    else {
        return Err(EvalError::not_supported(
            "PRINTF with a format that is not a string literal",
        ));
    };
    printf::parse(format).map_err(|why| {
        EvalError::not_supported(format!("PRINTF with the format {format:?}: {why}"))
    })
}

/// The text of a string value; binding gives no other value here.
fn text(value: Option<&Value>) -> &str {
    match value {
        Some(Value::String(s)) => s,
        _ => "",
    }
}

/// The integer of an integer value; binding gives no other value here.
fn int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Integer(i)) => *i,
        _ => 0,
    }
}

/// `function` on one row.
fn compute(
    function: StringExtraFunction,
    types: &[SqlType],
    values: &[Option<&Value>],
    pieces: &[printf::Piece],
) -> Result<Option<Value>, EvalError> {
    let at = |i: usize| values.get(i).copied().flatten();
    // The functions that take `NULL` arguments themselves.
    match function {
        StringExtraFunction::Translate => {
            return Ok(translate(at(0), at(1), at(2)));
        }
        StringExtraFunction::Elt => return Ok(elt(values)),
        StringExtraFunction::IsAlpha
        | StringExtraFunction::IsDigit
        | StringExtraFunction::IsDecimal => {
            return is_kind(function, types[0], at(0)).map(|b| Some(Value::Boolean(b)));
        }
        StringExtraFunction::Printf => {
            return printf::format(pieces, &types[1..], &values[1..])
                .map(|s| Some(Value::String(s)));
        }
        _ => {}
    }
    if values.iter().any(Option::is_none) {
        return Ok(None);
    }
    let string = |s: String| Ok(Some(Value::String(s)));
    let s = text(at(0));
    match function {
        StringExtraFunction::Lpad | StringExtraFunction::Rpad => {
            pad(function, s, int(at(1)), text(at(2))).and_then(string)
        }
        StringExtraFunction::Repeat => repeat(s, int(at(1))).and_then(string),
        StringExtraFunction::Replace => replace(s, text(at(1)), text(at(2))).and_then(string),
        StringExtraFunction::Reverse => string(s.chars().rev().collect()),
        StringExtraFunction::SplitIndex => {
            split_index(s, at(1), int(at(2))).map(|token| token.map(Value::String))
        }
        StringExtraFunction::Ascii => ascii(s).map(|n| Some(Value::Integer(n))),
        StringExtraFunction::Chr => chr(int(at(0))).and_then(string),
        StringExtraFunction::StartsWith => Ok(Some(Value::Boolean(s.starts_with(text(at(1)))))),
        StringExtraFunction::EndsWith => Ok(Some(Value::Boolean(s.ends_with(text(at(1)))))),
        StringExtraFunction::ParseUrl => {
            url::parse_url(s, text(at(1)), at(2).map(|key| text(Some(key))))
                .map(|part| part.map(Value::String))
        }
        StringExtraFunction::UrlEncode => string(url::encode(s)),
        StringExtraFunction::UrlDecode => url::decode(s).and_then(string),
        StringExtraFunction::InetAton => Ok(inet_aton(s).map(Value::Integer)),
        _ => Ok(inet_ntoa(int(at(0))).map(Value::String)),
    }
}

/// The length of `s` in UTF-16 units, as a Java `String` counts it.
fn units(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// A result of `units` UTF-16 units from `function`.
///
/// # Errors
///
/// [`NotSupported`](crate::EvalErrorKind::NotSupported) above
/// [`MAX_RESULT`].
fn check_size(function: StringExtraFunction, units: u128) -> Result<(), EvalError> {
    if units > MAX_RESULT as u128 {
        return Err(EvalError::not_supported(format!(
            "{function} with a result of {units} characters: past {MAX_RESULT}, where Flink's \
             Java may run out of memory"
        )));
    }
    Ok(())
}

/// `LPAD(s, length, pad)` or `RPAD(s, length, pad)`: Flink's
/// `SqlFunctionUtils.lpad` and `rpad`, in code points. `s` is cut to
/// `length` code points, and the pad, repeated and cut, fills the rest on
/// the left (`LPAD`) or the right (`RPAD`). A length of 0 gives the empty
/// string.
///
/// # Errors
///
/// A negative length or an empty pad, where Flink gives `NULL` (also when
/// the type is NOT NULL), which is not checked yet; and a result past
/// [`MAX_RESULT`].
fn pad(
    function: StringExtraFunction,
    s: &str,
    length: i64,
    pad: &str,
) -> Result<String, EvalError> {
    if length < 0 || pad.is_empty() {
        return Err(EvalError::not_supported(format!(
            "{function} with a negative length or an empty pad: Flink gives NULL, which is not \
             checked yet"
        )));
    }
    check_size(function, u128::from(length.unsigned_abs()))?;
    // At most MAX_RESULT.
    let length = usize::try_from(length).unwrap_or(0);
    let base: String = s.chars().take(length).collect();
    let fill: String = pad
        .chars()
        .cycle()
        .take(length - base.chars().count())
        .collect();
    Ok(if function == StringExtraFunction::Lpad {
        fill + &base
    } else {
        base + &fill
    })
}

/// `REPEAT(s, n)`: Flink's `EncodingUtils.repeat`, the empty string for
/// `n <= 0`.
///
/// # Errors
///
/// A result past [`MAX_RESULT`].
fn repeat(s: &str, n: i64) -> Result<String, EvalError> {
    let Ok(n) = usize::try_from(n) else {
        return Ok(String::new());
    };
    check_size(StringExtraFunction::Repeat, units(s) as u128 * n as u128)?;
    Ok(s.repeat(n))
}

/// `REPLACE(s, from, to)`: Java's `String.replace`, which replaces each
/// occurrence of `from`, from left to right and without overlaps.
///
/// # Errors
///
/// An empty `from`, where Java puts `to` between every two UTF-16 units,
/// which is not checked yet; and a result past [`MAX_RESULT`].
fn replace(s: &str, from: &str, to: &str) -> Result<String, EvalError> {
    if from.is_empty() {
        return Err(EvalError::not_supported(
            "REPLACE of the empty string: Java puts the replacement between every two \
             characters, which is not checked yet",
        ));
    }
    let count = s.matches(from).count() as u128;
    let size = units(s) as u128 - count * units(from) as u128 + count * units(to) as u128;
    check_size(StringExtraFunction::Replace, size)?;
    Ok(s.replace(from, to))
}

/// `TRANSLATE(s, from, to)`: Flink's `TranslateFunction`, in code points.
/// `NULL` if `s` is; `s` unchanged if it is empty, or `from` is `NULL` or
/// empty. Each code point of `from` maps to the code point of `to` at the
/// same place, or is removed when `to` is shorter (or `NULL`); the first
/// mapping of a code point wins.
fn translate(s: Option<&Value>, from: Option<&Value>, to: Option<&Value>) -> Option<Value> {
    let source = text(s);
    let from = text(from);
    if source.is_empty() || from.is_empty() {
        return s.cloned();
    }
    let mut to = text(to).chars();
    let mut map: HashMap<char, Option<char>> = HashMap::new();
    for c in from.chars() {
        let target = to.next();
        map.entry(c).or_insert(target);
    }
    Some(Value::String(
        source
            .chars()
            .filter_map(|c| map.get(&c).copied().unwrap_or(Some(c)))
            .collect(),
    ))
}

/// `SPLIT_INDEX(s, separator, index)`: Flink's
/// `SqlFunctionUtils.splitIndex`. The token at `index` (from 0) of `s` split
/// at each `separator`, with the empty tokens kept (commons-lang3's
/// `splitByWholeSeparatorPreserveAllTokens` and `splitPreserveAllTokens`);
/// `NULL` for a negative index, an index past the last token, an empty
/// `s`, and a character code outside 1 to 255.
///
/// # Errors
///
/// An empty separator, which splits at whitespace in Java's sense, which
/// is not checked yet.
fn split_index(
    s: &str,
    separator: Option<&Value>,
    index: i64,
) -> Result<Option<String>, EvalError> {
    let token = |pattern: &str| {
        usize::try_from(index)
            .ok()
            .filter(|_| !s.is_empty())
            .and_then(|index| s.split(pattern).nth(index))
            .map(str::to_owned)
    };
    match separator {
        Some(Value::Integer(code)) => Ok(u8::try_from(*code)
            .ok()
            .filter(|code| *code >= 1)
            .and_then(|code| token(char::from(code).encode_utf8(&mut [0; 4])))),
        other => {
            let separator = text(other);
            if index >= 0 && !s.is_empty() && separator.is_empty() {
                return Err(EvalError::not_supported(
                    "SPLIT_INDEX with an empty separator: Flink splits at whitespace then, \
                     which is not checked yet",
                ));
            }
            Ok(token(separator))
        }
    }
}

/// `ASCII(s)`: Flink's `StringCallGen.generateAscii`, the first UTF-8
/// byte, and 0 for the empty string.
///
/// # Errors
///
/// A string that starts with a character outside ASCII: Flink gives the
/// byte as a signed (negative) number, which is not checked yet.
fn ascii(s: &str) -> Result<i64, EvalError> {
    match s.bytes().next() {
        None => Ok(0),
        Some(b) if b.is_ascii() => Ok(i64::from(b)),
        Some(_) => Err(EvalError::not_supported(
            "ASCII of a string that starts with a character outside ASCII: Flink gives a \
             negative number, which is not checked yet",
        )),
    }
}

/// `CHR(n)`: Flink's `SqlFunctionUtils.chr`, the character whose code is
/// `n` modulo 256 (as documented): from U+0000 to U+00FF.
///
/// # Errors
///
/// A negative `n`, where Flink gives the empty string, which is not
/// checked yet.
fn chr(n: i64) -> Result<String, EvalError> {
    if n < 0 {
        return Err(EvalError::not_supported(format!(
            "CHR({n}): Flink gives the empty string for a negative number, which is not \
             checked yet"
        )));
    }
    Ok(char::from(n.to_le_bytes()[0]).to_string())
}

/// `ELT(index, e1, ...)`: Flink's `EltFunction`, the value at `index`
/// (from 1), or `NULL` if the index is `NULL` or outside the values.
fn elt(values: &[Option<&Value>]) -> Option<Value> {
    let index = values.first().copied().flatten()?;
    let index = usize::try_from(int(Some(index))).ok()?;
    let value = values.get(1..)?.get(index.checked_sub(1)?)?;
    value.cloned()
}

/// `IS_ALPHA`, `IS_DIGIT` or `IS_DECIMAL` of `value` of type `data_type`:
/// Flink's `SqlFunctionUtils.isAlpha`, `isDigit` and `isDecimal`, which get
/// the value as a Java object, a `String` (`NULL` too) for a string.
///
/// For a string: `NULL` and the empty string are FALSE; `IS_ALPHA` (commons
/// `StringUtils.isAlpha`) and `IS_DIGIT` (`StringUtils.isNumeric`) check
/// that each UTF-16 unit is a letter or a digit; `IS_DECIMAL` that Java's
/// `Integer.parseInt`, `Long.parseLong` or `Double.parseDouble` reads it.
/// For a number: `IS_ALPHA` is FALSE, `IS_DIGIT` TRUE for an integer type,
/// and `IS_DECIMAL` TRUE.
///
/// # Errors
///
/// A `NULL` number for `IS_DIGIT` and `IS_DECIMAL`, and the text forms
/// that the module documentation lists, which are not checked yet.
fn is_kind(
    function: StringExtraFunction,
    data_type: SqlType,
    value: Option<&Value>,
) -> Result<bool, EvalError> {
    if is_character(data_type) {
        let Some(value) = value else {
            return Ok(false);
        };
        let s = text(Some(value));
        return match function {
            StringExtraFunction::IsAlpha => each_unit(function, s, |c| c.is_ascii_alphabetic()),
            StringExtraFunction::IsDigit => each_unit(function, s, |c| c.is_ascii_digit()),
            _ => is_decimal(s),
        };
    }
    if function == StringExtraFunction::IsAlpha {
        return Ok(false);
    }
    if value.is_none() {
        return Err(EvalError::not_supported(format!(
            "{function} of a NULL number: Flink's generated code passes a default value then, \
             which is not checked yet"
        )));
    }
    Ok(function == StringExtraFunction::IsDecimal || rules::is_integer(data_type))
}

/// Whether `s` is not empty and each of its UTF-16 units passes Java's
/// test, which `ascii` gives for ASCII. A character outside the Basic
/// Multilingual Plane is two surrogate units, which pass no test.
///
/// # Errors
///
/// A character of the Basic Multilingual Plane outside ASCII, when no
/// other character decides the result: Java's test needs its Unicode
/// tables, which racewater does not have.
fn each_unit(
    function: StringExtraFunction,
    s: &str,
    ascii: impl Fn(char) -> bool,
) -> Result<bool, EvalError> {
    let mut unknown = false;
    for c in s.chars() {
        if c.is_ascii() {
            if !ascii(c) {
                return Ok(false);
            }
        } else if c.len_utf16() == 2 {
            return Ok(false);
        } else {
            unknown = true;
        }
    }
    if unknown {
        return Err(outside_ascii(function));
    }
    Ok(!s.is_empty())
}

/// The error for text that needs Java's Unicode tables.
fn outside_ascii(function: StringExtraFunction) -> EvalError {
    EvalError::not_supported(format!(
        "{function} of text with a character outside ASCII: Java's answer needs its Unicode \
         tables, which are not checked yet"
    ))
}

/// `IS_DECIMAL` of the string `s`: whether Java's `Integer.parseInt`,
/// `Long.parseLong` or `Double.parseDouble` reads it.
///
/// racewater takes ASCII text in the forms all three read alike: an
/// optional sign, then digits with an optional point, or a point and
/// digits, then an optional exponent (`1`, `-2.5`, `.5`, `1.`, `1e-3`).
/// Text in no form that `Double.parseDouble`'s documentation lists is
/// FALSE.
///
/// # Errors
///
/// Text that only `Double.parseDouble` reads, as the module documentation
/// lists, and text with a character of the Basic Multilingual Plane outside
/// ASCII (`Integer.parseInt` reads digits of other scripts).
fn is_decimal(s: &str) -> Result<bool, EvalError> {
    let quirk = || {
        Err(EvalError::not_supported(format!(
            "IS_DECIMAL of {s:?}: only Java's Double.parseDouble reads it, which is not \
             checked yet"
        )))
    };
    if !s.is_ascii() {
        // Java's parsers read ASCII signs, points and letters only, and a
        // surrogate unit is no digit.
        if s.chars().any(|c| c.len_utf16() == 2) {
            return Ok(false);
        }
        return Err(outside_ascii(StringExtraFunction::IsDecimal));
    }
    // Double.parseDouble removes what String.trim removes.
    if s.trim_matches(|c: char| c <= ' ') != s {
        return quirk();
    }
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    if body == "NaN" || body == "Infinity" || body.starts_with("0x") || body.starts_with("0X") {
        return quirk();
    }
    if plain_number(body) {
        return Ok(true);
    }
    if let Some(number) = body.strip_suffix(['f', 'F', 'd', 'D'])
        && plain_number(number)
    {
        return quirk();
    }
    Ok(false)
}

/// Whether `s` is digits with an optional point, or a point and digits,
/// then an optional exponent: `1`, `1.`, `1.5`, `.5`, `1e3`, `1.5E-3`.
fn plain_number(s: &str) -> bool {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(s);
    let mut rest = &s[whole..];
    let mut fraction = 0;
    if let Some(after) = rest.strip_prefix('.') {
        fraction = digits(after);
        rest = &after[fraction..];
    }
    if whole + fraction == 0 {
        return false;
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        return !exponent.is_empty() && digits(exponent) == exponent.len();
    }
    rest.is_empty()
}

/// `INET_ATON(s)`: Flink's `InetAtonFunction`. One to four parts of ASCII
/// digits, each at most 255 (leading zeros are decimal), split by `.`:
/// `a` is `a`, `a.b` is `a.0.0.b`, `a.b.c` is `a.b.0.c`. `NULL` for
/// anything else, the empty string too.
fn inet_aton(s: &str) -> Option<i64> {
    let mut parts = Vec::new();
    for part in s.split('.') {
        if parts.len() == 4 || part.is_empty() {
            return None;
        }
        let mut value: i64 = 0;
        for b in part.bytes() {
            if !b.is_ascii_digit() {
                return None;
            }
            value = value * 10 + i64::from(b - b'0');
            if value > 255 {
                return None;
            }
        }
        parts.push(value);
    }
    // The parts but the last fill the bytes from the top; the last one is
    // the lowest byte.
    let (last, rest) = parts.split_last()?;
    Some(
        rest.iter()
            .zip([24, 16, 8])
            .fold(*last, |value, (part, shift)| value | (part << shift)),
    )
}

/// `INET_NTOA(n)`: Flink's `InetNtoaFunction`, the four bytes of `n` in
/// dotted decimal, or `NULL` outside 0 to 4294967295.
fn inet_ntoa(number: i64) -> Option<String> {
    let [first, second, third, fourth] = u32::try_from(number).ok()?.to_be_bytes();
    Some(format!("{first}.{second}.{third}.{fourth}"))
}

/// The call in one line: `NAME(a, b)`.
pub(crate) fn write_call(
    f: &mut fmt::Formatter<'_>,
    function: StringExtraFunction,
    args: &[TypedExpr],
) -> fmt::Result {
    write!(f, "{function}(")?;
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{arg}")?;
    }
    f.write_str(")")
}
