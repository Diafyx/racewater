//! Helpers that Flink's string functions share: result types, argument
//! checks, and positions counted as each function counts them.
//!
//! Flink keeps a string as UTF-8 bytes (`BinaryStringData`). Some of its
//! functions count positions in code points on those bytes (`CHAR_LENGTH`,
//! `SUBSTRING`, `POSITION`, `LOCATE` and others), and some turn the value
//! into a Java `String` first and count UTF-16 units (`OVERLAY`, and in the
//! other string families `REPLACE`, `REPEAT`, `SPLIT_INDEX` and the like).
//! The two differ only for characters outside the Basic Multilingual Plane,
//! such as most emoji, which are one code point but two UTF-16 units.
//!
//! - Code points: [`char_count`], [`byte_offset`], [`char_substring`] and
//!   [`index_of`], which follow `BinaryStringData.numChars`, `substring`
//!   and `indexOf`.
//! - UTF-16 units: [`utf16_units`] and [`from_utf16`], for functions that
//!   work on a Java `String`. A Java function can cut a character outside
//!   the Basic Multilingual Plane in two; [`from_utf16`] then stops with a
//!   not supported error, since what Flink stores for half a character is
//!   not checked.
//! - Result types: [`STRING`], [`to_varying`] (Calcite's `TO_VARYING`) and
//!   [`sum_type`] (Calcite's `DYADIC_STRING_SUM_PRECISION`, for `||` and
//!   `OVERLAY`).
//! - Argument checks: [`character`] and [`int_argument`].
//!
//! CHAR(n) values keep their trailing spaces: every helper counts them as
//! characters, as Flink's functions do.

use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{Error, Span};

use crate::error::EvalError;
use crate::rules;

/// `STRING`, the same type as `VARCHAR(2147483647)`: Calcite's
/// `ReturnTypes.explicit(SqlTypeName.VARCHAR)` has no length, and Flink's
/// type system gives a VARCHAR without one the largest length
/// (`FlinkTypeSystem.getDefaultPrecision`).
pub(crate) const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

/// Whether `data_type` is CHAR or VARCHAR: Calcite's CHARACTER family.
pub(crate) fn is_character(data_type: SqlType) -> bool {
    matches!(data_type, SqlType::Char(_) | SqlType::Varchar(_))
}

/// Checks that argument `position` (from 1) of `function` is a CHAR or
/// VARCHAR, as Calcite's `OperandTypes.CHARACTER` and `STRING` do (racewater
/// has no BINARY type).
///
/// # Errors
///
/// [`Invalid`](racewater_sql::ErrorKind::Invalid) for any other type:
/// Flink rejects it too, since its type coercion is off.
pub(crate) fn character(
    function: &str,
    position: usize,
    data_type: SqlType,
    span: Span,
) -> Result<(), Error> {
    if is_character(data_type) {
        Ok(())
    } else {
        Err(Error::invalid(
            span,
            format!("argument {position} of {function} must be CHAR or VARCHAR, not {data_type}"),
        ))
    }
}

/// Checks that argument `position` (from 1) of `function` is an integer
/// that Flink's generated Java passes as an `int`: TINYINT, SMALLINT or
/// INT.
///
/// Flink's operand rule takes the whole INTEGER family, BIGINT too, but the
/// Java method takes an `int`, and Java does not narrow a `long` to it
/// without a cast; what Flink does then is not checked. With
/// `other_numbers_unchecked`, a FLOAT, DOUBLE or DECIMAL is not checked
/// either (for `SUBSTRING`, where Calcite's own operator would take any
/// number).
///
/// # Errors
///
/// [`NotSupported`](racewater_sql::ErrorKind::NotSupported) for BIGINT,
/// and for the other numbers with `other_numbers_unchecked`;
/// [`Invalid`](racewater_sql::ErrorKind::Invalid) for every other type.
pub(crate) fn int_argument(
    function: &str,
    position: usize,
    data_type: SqlType,
    other_numbers_unchecked: bool,
    span: Span,
) -> Result<(), Error> {
    let other_number = matches!(
        data_type,
        SqlType::Float | SqlType::Double | SqlType::Decimal { .. }
    );
    match data_type {
        SqlType::TinyInt | SqlType::SmallInt | SqlType::Int => Ok(()),
        SqlType::BigInt => Err(Error::not_supported(
            span,
            format!(
                "a BIGINT as argument {position} of {function}: Flink's Java method takes an \
                 int, and what Flink does with a BIGINT is not checked yet"
            ),
        )),
        _ if other_number && other_numbers_unchecked => Err(Error::not_supported(
            span,
            format!(
                "a {data_type} as argument {position} of {function}: what Flink does with it is \
                 not checked yet"
            ),
        )),
        _ => Err(Error::invalid(
            span,
            format!("argument {position} of {function} must be an integer, not {data_type}"),
        )),
    }
}

/// Checks that argument `position` (from 1) of `function` is TINYINT,
/// SMALLINT, INT or BIGINT: Calcite's INTEGER family, for a Java method
/// that takes a `long`.
///
/// # Errors
///
/// [`Invalid`](racewater_sql::ErrorKind::Invalid) for any other type.
pub(crate) fn integer(
    function: &str,
    position: usize,
    data_type: SqlType,
    span: Span,
) -> Result<(), Error> {
    if rules::is_integer(data_type) {
        Ok(())
    } else {
        Err(Error::invalid(
            span,
            format!("argument {position} of {function} must be an integer, not {data_type}"),
        ))
    }
}

/// The length of a CHAR or VARCHAR; 0 for any other type.
pub(super) fn length(data_type: SqlType) -> u32 {
    match data_type {
        SqlType::Char(length) | SqlType::Varchar(length) => length,
        _ => 0,
    }
}

/// Calcite's `SqlTypeTransforms.TO_VARYING`: CHAR(n) becomes VARCHAR(n),
/// and every other type stays.
pub(crate) fn to_varying(data_type: SqlType) -> SqlType {
    match data_type {
        SqlType::Char(length) => SqlType::Varchar(length),
        other => other,
    }
}

/// The type of two strings put together, as Calcite's
/// `ReturnTypes.DYADIC_STRING_SUM_PRECISION` gives it, for `a || b` and
/// `OVERLAY`: VARCHAR if `right` is a VARCHAR, else the kind of `left`,
/// with the sum of the two lengths.
///
/// When the sum is above 2147483647, Calcite gives no length, which Flink's
/// type system makes the largest for VARCHAR, so the type is STRING. For
/// CHAR, Calcite's default length is 1, which is not checked yet.
///
/// Both types must be CHAR or VARCHAR.
///
/// # Errors
///
/// [`NotSupported`](racewater_sql::ErrorKind::NotSupported) for two CHARs
/// longer than 2147483647 together.
pub(crate) fn sum_type(left: SqlType, right: SqlType, span: Span) -> Result<SqlType, Error> {
    let varchar = matches!(right, SqlType::Varchar(_)) || matches!(left, SqlType::Varchar(_));
    let sum = u64::from(length(left)) + u64::from(length(right));
    match u32::try_from(sum) {
        Ok(sum) if sum <= MAX_LENGTH && varchar => Ok(SqlType::Varchar(sum)),
        Ok(sum) if sum <= MAX_LENGTH => Ok(SqlType::Char(sum)),
        _ if varchar => Ok(STRING),
        _ => Err(Error::not_supported(
            span,
            format!(
                "{left} and {right} together are longer than {MAX_LENGTH}: the type Flink gives \
                 them is not checked yet"
            ),
        )),
    }
}

/// The number of code points of `s`, as Flink's
/// `BinaryStringData.numChars` counts them.
pub(crate) fn char_count(s: &str) -> usize {
    s.chars().count()
}

/// The byte offset of code point `chars` of `s` (from 0), or the length of
/// `s` if it has no more code points.
pub(crate) fn byte_offset(s: &str, chars: usize) -> usize {
    s.char_indices()
        .nth(chars)
        .map_or(s.len(), |(offset, _)| offset)
}

/// Code points `begin` (inclusive) to `end` (exclusive) of `s`, both from
/// 0, as Flink's `BinaryStringData.substring` cuts them: the part past the
/// end of `s` is left out, and `end <= begin` gives the empty string.
pub(crate) fn char_substring(s: &str, begin: usize, end: usize) -> &str {
    if end <= begin {
        return "";
    }
    let start = byte_offset(s, begin);
    let rest = &s[start..];
    &rest[..byte_offset(rest, end - begin)]
}

/// Where `needle` first starts in `haystack` at or after code point `from`
/// (from 0), as a code point index, as Flink's `BinaryStringData.indexOf`
/// finds it; `None` if it does not occur there.
///
/// As in Flink, an empty `needle` is found at 0 whatever `from` is, and a
/// negative `from` searches from the start.
pub(crate) fn index_of(haystack: &str, needle: &str, from: i64) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    // A negative start searches from the start.
    let start = byte_offset(haystack, usize::try_from(from).unwrap_or(0));
    // UTF-8 is self-synchronizing: a match of whole characters starts at a
    // character, as Flink's byte comparison at each character does.
    haystack[start..]
        .find(needle)
        .map(|found| char_count(&haystack[..start + found]))
}

/// The UTF-16 units of `s`, as Java's `String` holds them.
pub(crate) fn utf16_units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The string of UTF-16 `units`, which a Java function computed.
///
/// # Errors
///
/// [`NotSupported`](crate::EvalErrorKind::NotSupported) if `function` cut a
/// character outside the Basic Multilingual Plane in two: what Flink
/// stores for half a character is not checked.
pub(crate) fn from_utf16(units: &[u16], function: &str) -> Result<String, EvalError> {
    String::from_utf16(units).map_err(|_| {
        EvalError::not_supported(format!(
            "{function} cuts a character outside the Basic Multilingual Plane in two, and what \
             Flink stores then is not checked yet"
        ))
    })
}
