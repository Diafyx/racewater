//! The result type of each operator, as Flink 2.3.1 derives it, and the
//! operand types it rejects.
//!
//! Each rule takes the operand types and the span of the expression, and
//! gives the result type or the error: [`ErrorKind::Invalid`] where Flink
//! rejects the expression while planning, and [`ErrorKind::NotSupported`]
//! where racewater does not follow Flink yet, because what Flink does has
//! not been checked.
//!
//! [`ErrorKind::Invalid`]: racewater_sql::ErrorKind::Invalid
//! [`ErrorKind::NotSupported`]: racewater_sql::ErrorKind::NotSupported

use std::fmt;

use racewater_sql::types::{MAX_DECIMAL_PRECISION, SqlType};
use racewater_sql::{Error, Span};

/// The scale that a DECIMAL result keeps at least when its precision is cut
/// to 38: `MINIMUM_ADJUSTED_SCALE` of Flink's `LogicalTypeMerging`.
const MINIMUM_ADJUSTED_SCALE: u32 = 6;

/// The largest precision of a DECIMAL that a BIGINT holds whatever its
/// value.
const BIGINT_DECIMAL_DIGITS: u8 = 18;

/// An arithmetic operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithmeticOp {
    /// `+`.
    Plus,
    /// `-`.
    Minus,
    /// `*`.
    Multiply,
    /// `/`.
    Divide,
    /// `%`.
    Modulo,
}

/// The operator as written.
impl fmt::Display for ArithmeticOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Modulo => "%",
        })
    }
}

/// A comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonOp {
    /// `=`.
    Eq,
    /// `<>`.
    NotEq,
    /// `<`.
    Lt,
    /// `<=`.
    LtEq,
    /// `>`.
    Gt,
    /// `>=`.
    GtEq,
}

/// The operator as written.
impl fmt::Display for ComparisonOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Eq => "=",
            Self::NotEq => "<>",
            Self::Lt => "<",
            Self::LtEq => "<=",
            Self::Gt => ">",
            Self::GtEq => ">=",
        })
    }
}

pub(crate) fn is_integer(ty: SqlType) -> bool {
    matches!(
        ty,
        SqlType::TinyInt | SqlType::SmallInt | SqlType::Int | SqlType::BigInt
    )
}

fn is_decimal(ty: SqlType) -> bool {
    matches!(ty, SqlType::Decimal { .. })
}

fn is_approximate(ty: SqlType) -> bool {
    matches!(ty, SqlType::Float | SqlType::Double)
}

fn is_exact(ty: SqlType) -> bool {
    is_integer(ty) || is_decimal(ty)
}

fn is_numeric(ty: SqlType) -> bool {
    is_exact(ty) || is_approximate(ty)
}

fn is_string(ty: SqlType) -> bool {
    matches!(ty, SqlType::Char(_) | SqlType::Varchar(_))
}

/// The DECIMAL precision and scale of an exact type: an integer type counts
/// as the DECIMAL that holds all its values.
fn decimal_parts(ty: SqlType) -> (u32, u32) {
    match ty {
        SqlType::TinyInt => (3, 0),
        SqlType::SmallInt => (5, 0),
        SqlType::Int => (10, 0),
        SqlType::Decimal { precision, scale } => (precision.into(), scale.into()),
        _ => (19, 0),
    }
}

/// `DECIMAL(precision, scale)`, with the precision cut to 38 as Flink's
/// `LogicalTypeMerging.adjustPrecisionScale` does: the digits before the
/// point are kept first, but at least 6 digits after it (or all of them,
/// if fewer).
fn adjusted_decimal(precision: u32, scale: u32) -> SqlType {
    let max = u32::from(MAX_DECIMAL_PRECISION);
    let (precision, scale) = if precision <= max {
        (precision, scale)
    } else {
        let whole_digits = precision - scale;
        let scale = max
            .saturating_sub(whole_digits)
            .max(scale.min(MINIMUM_ADJUSTED_SCALE));
        (max, scale)
    };
    // Both are at most 38 here.
    SqlType::Decimal {
        precision: u8::try_from(precision).unwrap_or(MAX_DECIMAL_PRECISION),
        scale: u8::try_from(scale).unwrap_or(MAX_DECIMAL_PRECISION),
    }
}

/// The integer type of more digits.
fn wider_integer(left: SqlType, right: SqlType) -> SqlType {
    if decimal_parts(left).0 >= decimal_parts(right).0 {
        left
    } else {
        right
    }
}

/// The common type of two numbers of which at least one is FLOAT or
/// DOUBLE, as Calcite's `SqlTypeFactoryImpl.leastRestrictiveSqlType` (in
/// Flink's copy) gives it: DOUBLE if either is DECIMAL; else the left
/// operand's type if it is FLOAT or DOUBLE, else the right one's.
///
/// Calcite gives FLOAT and DOUBLE the same precision, 15
/// (`RelDataTypeSystemImpl.getDefaultPrecision`), and keeps the first type
/// unless the next one has a larger precision, so `FLOAT + DOUBLE` is
/// FLOAT and `DOUBLE + FLOAT` is DOUBLE. The case `arithmetic_mixed_types`
/// shows it: `CAST(0.1 AS FLOAT) + CAST(-1 AS DOUBLE)` prints `-0.9`.
pub(crate) fn approximate_common_type(left: SqlType, right: SqlType) -> SqlType {
    if is_decimal(left) || is_decimal(right) {
        SqlType::Double
    } else if is_approximate(left) {
        left
    } else {
        right
    }
}

/// The type of `left op right`.
///
/// - Two integers: `%` gives the right operand's type; the others give the
///   wider type (`INT + BIGINT` is `BIGINT`, `TINYINT + TINYINT` is
///   `TINYINT`).
/// - FLOAT or DOUBLE with any number: DOUBLE if either is DECIMAL; else
///   the left operand's type if it is FLOAT or DOUBLE, else the right
///   one's (`FLOAT + DOUBLE` is FLOAT, `DOUBLE + FLOAT` is DOUBLE).
/// - DECIMAL with DECIMAL or an integer: Flink's DECIMAL rules, with an
///   integer counting as `DECIMAL(3|5|10|19, 0)`. `%` of two operands with
///   scale 0 gives the right operand's type.
///
/// # Errors
///
/// `%` of a FLOAT, DOUBLE or non-number, which Flink rejects; the other
/// operators on a non-number, which racewater does not check against Flink
/// yet; and `DECIMAL(p, 0) % integer` with p above 18, where Flink turns
/// the DECIMAL into a BIGINT, which racewater does not follow yet.
pub fn arithmetic_type(
    op: ArithmeticOp,
    left: SqlType,
    right: SqlType,
    span: Span,
) -> Result<SqlType, Error> {
    if op == ArithmeticOp::Modulo && !(is_exact(left) && is_exact(right)) {
        return Err(Error::invalid(
            span,
            format!(
                "% takes exact numbers (TINYINT, SMALLINT, INT, BIGINT or DECIMAL), \
                 not {left} and {right}"
            ),
        ));
    }
    if !(is_numeric(left) && is_numeric(right)) {
        return Err(Error::not_supported(
            span,
            format!("{op} on {left} and {right}"),
        ));
    }
    if is_integer(left) && is_integer(right) {
        return Ok(if op == ArithmeticOp::Modulo {
            right
        } else {
            wider_integer(left, right)
        });
    }
    if is_approximate(left) || is_approximate(right) {
        return Ok(approximate_common_type(left, right));
    }
    let (p1, s1) = decimal_parts(left);
    let (p2, s2) = decimal_parts(right);
    let (precision, scale) = match op {
        ArithmeticOp::Plus | ArithmeticOp::Minus => {
            let scale = s1.max(s2);
            ((p1 - s1).max(p2 - s2) + scale + 1, scale)
        }
        ArithmeticOp::Multiply => (p1 + p2 + 1, s1 + s2),
        ArithmeticOp::Divide => {
            let scale = MINIMUM_ADJUSTED_SCALE.max(s1 + p2 + 1);
            (p1 - s1 + s2 + scale, scale)
        }
        ArithmeticOp::Modulo => {
            if s1 == 0 && s2 == 0 {
                if is_integer(right) && p1 > u32::from(BIGINT_DECIMAL_DIGITS) {
                    return Err(Error::not_supported(
                        span,
                        format!(
                            "{left} % {right}: Flink computes it as BIGINT, which may not \
                             hold the value"
                        ),
                    ));
                }
                return Ok(right);
            }
            let scale = s1.max(s2);
            ((p1 - s1).min(p2 - s2) + scale, scale)
        }
    };
    Ok(adjusted_decimal(precision, scale))
}

/// The type of `-operand`: the operand's type.
///
/// # Errors
///
/// A non-number, which racewater does not check against Flink yet.
pub fn negate_type(operand: SqlType, span: Span) -> Result<SqlType, Error> {
    if is_numeric(operand) {
        Ok(operand)
    } else {
        Err(Error::not_supported(span, format!("- on {operand}")))
    }
}

/// The type of `left op right`, a comparison: BOOLEAN.
///
/// Numbers compare with numbers, BOOLEAN with BOOLEAN, and strings with
/// strings, byte by byte, with the trailing spaces of a CHAR counted (the
/// cases `compare_char_varchar` and `compare_char_varchar_more`:
/// `CAST('1' AS CHAR(3)) = '1'` is FALSE).
///
/// `=` and `<>` cast both operands to their common type first (Calcite's
/// `COMPARABLE_UNORDERED_COMPARABLE_UNORDERED` checker has the consistency
/// `LEAST_RESTRICTIVE`); `<`, `<=`, `>` and `>=` do not (`COMPARE`, and all
/// numbers are one family).
///
/// # Errors
///
/// - BOOLEAN with a number, which Flink rejects.
/// - A string with a number or a BOOLEAN. Flink's code rejects it while
///   planning, but that is not checked yet.
/// - `=` or `<>` of two exact numbers, one a DECIMAL, whose common DECIMAL
///   type needs more than 38 digits: Flink casts both to a type with fewer
///   digits after the point, which racewater does not follow yet.
pub fn comparison_type(
    op: ComparisonOp,
    left: SqlType,
    right: SqlType,
    span: Span,
) -> Result<SqlType, Error> {
    let equality = matches!(op, ComparisonOp::Eq | ComparisonOp::NotEq);
    match (left, right) {
        (SqlType::Boolean, SqlType::Boolean) => Ok(SqlType::Boolean),
        _ if is_string(left) && is_string(right) => Ok(SqlType::Boolean),
        _ if is_numeric(left) && is_numeric(right) => {
            if equality
                && (is_decimal(left) || is_decimal(right))
                && is_exact(left)
                && is_exact(right)
            {
                let (p1, s1) = decimal_parts(left);
                let (p2, s2) = decimal_parts(right);
                let digits = (p1 - s1).max(p2 - s2) + s1.max(s2);
                if digits > u32::from(MAX_DECIMAL_PRECISION) {
                    return Err(Error::not_supported(
                        span,
                        format!(
                            "{left} {op} {right}: Flink compares them as a DECIMAL of \
                             {digits} digits cut to 38, which racewater does not follow yet"
                        ),
                    ));
                }
            }
            Ok(SqlType::Boolean)
        }
        _ if is_string(left) || is_string(right) => Err(Error::not_supported(
            span,
            format!("{left} {op} {right}: write a CAST to compare a string with another type"),
        )),
        _ => Err(Error::invalid(
            span,
            format!("cannot compare {left} with {right}"),
        )),
    }
}

/// Checks that the operand of `AND`, `OR` or `NOT` is a BOOLEAN.
///
/// # Errors
///
/// Any other type, which Flink rejects.
pub fn boolean_operand(operator: &str, operand: SqlType, span: Span) -> Result<(), Error> {
    if operand == SqlType::Boolean {
        Ok(())
    } else {
        Err(Error::invalid(
            span,
            format!("{operator} takes BOOLEAN operands, not {operand}"),
        ))
    }
}

/// The type of `CAST(x AS to)`, for `x` of type `from`: `to`.
///
/// # Errors
///
/// FLOAT, DOUBLE or DECIMAL to BOOLEAN, and BOOLEAN to DECIMAL: whether
/// Flink takes them is not checked yet.
pub fn cast_type(from: SqlType, to: SqlType, span: Span) -> Result<SqlType, Error> {
    let unchecked = match to {
        SqlType::Boolean => is_approximate(from) || is_decimal(from),
        SqlType::Decimal { .. } => from == SqlType::Boolean,
        _ => false,
    };
    if unchecked {
        Err(Error::not_supported(
            span,
            format!("CAST from {from} to {to}"),
        ))
    } else {
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use racewater_sql::types::{MAX_LENGTH, SqlType};
    use racewater_sql::{ErrorKind, Location, Span};

    use super::{
        ArithmeticOp, ComparisonOp, arithmetic_type, boolean_operand, cast_type, comparison_type,
        negate_type,
    };

    const TINYINT: SqlType = SqlType::TinyInt;
    const SMALLINT: SqlType = SqlType::SmallInt;
    const INT: SqlType = SqlType::Int;
    const BIGINT: SqlType = SqlType::BigInt;
    const FLOAT: SqlType = SqlType::Float;
    const DOUBLE: SqlType = SqlType::Double;
    const BOOLEAN: SqlType = SqlType::Boolean;
    const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

    fn span() -> Span {
        Span::new(Location::new(1, 8), Location::new(1, 13))
    }

    fn dec(precision: u8, scale: u8) -> SqlType {
        SqlType::Decimal { precision, scale }
    }

    fn arith(op: ArithmeticOp, left: SqlType, right: SqlType) -> SqlType {
        arithmetic_type(op, left, right, span()).unwrap()
    }

    fn arith_error(op: ArithmeticOp, left: SqlType, right: SqlType) -> (ErrorKind, String) {
        let error = arithmetic_type(op, left, right, span()).unwrap_err();
        assert_eq!(error.span(), span());
        (error.kind(), error.message().to_owned())
    }

    #[test]
    fn operators_print_as_written() {
        let ops = [
            ArithmeticOp::Plus,
            ArithmeticOp::Minus,
            ArithmeticOp::Multiply,
            ArithmeticOp::Divide,
            ArithmeticOp::Modulo,
        ];
        let text: Vec<String> = ops.iter().map(ToString::to_string).collect();
        assert_eq!(text, ["+", "-", "*", "/", "%"]);
        let ops = [
            ComparisonOp::Eq,
            ComparisonOp::NotEq,
            ComparisonOp::Lt,
            ComparisonOp::LtEq,
            ComparisonOp::Gt,
            ComparisonOp::GtEq,
        ];
        let text: Vec<String> = ops.iter().map(ToString::to_string).collect();
        assert_eq!(text, ["=", "<>", "<", "<=", ">", ">="]);
    }

    #[test]
    fn integers_take_the_wider_type_and_modulo_the_right_one() {
        use ArithmeticOp::{Divide, Minus, Modulo, Multiply, Plus};
        assert_eq!(arith(Plus, TINYINT, TINYINT), TINYINT);
        assert_eq!(arith(Plus, INT, BIGINT), BIGINT);
        assert_eq!(arith(Minus, BIGINT, SMALLINT), BIGINT);
        assert_eq!(arith(Multiply, SMALLINT, TINYINT), SMALLINT);
        assert_eq!(arith(Divide, INT, INT), INT);
        assert_eq!(arith(Modulo, BIGINT, INT), INT);
        assert_eq!(arith(Modulo, TINYINT, INT), INT);
        assert_eq!(arith(Modulo, INT, TINYINT), TINYINT);
    }

    #[test]
    fn approximate_numbers_win() {
        use ArithmeticOp::{Divide, Minus, Multiply, Plus};
        assert_eq!(arith(Plus, INT, FLOAT), FLOAT);
        assert_eq!(arith(Plus, BIGINT, FLOAT), FLOAT);
        assert_eq!(arith(Plus, FLOAT, FLOAT), FLOAT);
        // FLOAT and DOUBLE have the same precision in Calcite: the left
        // operand's type wins (the case arithmetic_mixed_types).
        assert_eq!(arith(Plus, FLOAT, DOUBLE), FLOAT);
        assert_eq!(arith(Multiply, FLOAT, DOUBLE), FLOAT);
        assert_eq!(arith(Plus, DOUBLE, FLOAT), DOUBLE);
        assert_eq!(arith(Divide, DOUBLE, INT), DOUBLE);
        assert_eq!(arith(Minus, BIGINT, DOUBLE), DOUBLE);
        assert_eq!(arith(Plus, dec(5, 2), FLOAT), DOUBLE);
        assert_eq!(arith(Plus, FLOAT, dec(5, 2)), DOUBLE);
        assert_eq!(arith(Plus, DOUBLE, dec(5, 2)), DOUBLE);
    }

    #[test]
    fn decimal_rules_follow_flink() {
        use ArithmeticOp::{Divide, Minus, Modulo, Multiply, Plus};
        // The recorded case project_decimal_arithmetic.
        assert_eq!(arith(Plus, dec(10, 2), dec(4, 3)), dec(12, 3));
        assert_eq!(arith(Minus, dec(10, 2), INT), dec(13, 2));
        assert_eq!(arith(Multiply, dec(10, 2), dec(3, 2)), dec(14, 4));
        assert_eq!(arith(Divide, dec(10, 2), INT), dec(21, 13));
        // Division keeps at least 6 digits after the point.
        assert_eq!(arith(Divide, dec(5, 0), dec(2, 0)), dec(11, 6));
        assert_eq!(arith(Divide, INT, dec(5, 0)), dec(16, 6));
        // Modulo.
        assert_eq!(arith(Modulo, dec(8, 3), dec(2, 1)), dec(4, 3));
        assert_eq!(arith(Modulo, dec(5, 0), INT), INT);
        assert_eq!(arith(Modulo, INT, dec(5, 0)), dec(5, 0));
        assert_eq!(arith(Modulo, dec(18, 0), BIGINT), BIGINT);
        assert_eq!(arith(Modulo, dec(20, 0), dec(5, 0)), dec(5, 0));
        assert_eq!(arith(Modulo, dec(5, 2), INT), dec(5, 2));
        // Precision above 38 is cut, keeping digits before the point.
        assert_eq!(arith(Plus, dec(38, 0), dec(38, 0)), dec(38, 0));
        assert_eq!(arith(Multiply, dec(38, 0), dec(38, 0)), dec(38, 0));
        assert_eq!(arith(Multiply, dec(20, 10), dec(20, 10)), dec(38, 17));
        assert_eq!(arith(Divide, dec(38, 10), dec(5, 0)), dec(38, 10));
        assert_eq!(arith(Multiply, dec(38, 38), dec(38, 38)), dec(38, 37));
        // At least 6 digits after the point, or the scale if smaller.
        assert_eq!(arith(Multiply, dec(38, 2), dec(38, 2)), dec(38, 4));
        assert_eq!(arith(Divide, dec(38, 0), dec(38, 0)), dec(38, 6));
        assert_eq!(arith(Plus, dec(38, 10), BIGINT), dec(38, 9));
    }

    #[test]
    fn wrong_operands_are_rejected() {
        use ArithmeticOp::{Modulo, Plus};
        let (kind, message) = arith_error(Modulo, DOUBLE, INT);
        assert_eq!(kind, ErrorKind::Invalid);
        assert_eq!(
            message,
            "% takes exact numbers (TINYINT, SMALLINT, INT, BIGINT or DECIMAL), not DOUBLE and INT"
        );
        assert_eq!(arith_error(Modulo, INT, FLOAT).0, ErrorKind::Invalid);
        assert_eq!(arith_error(Modulo, STRING, INT).0, ErrorKind::Invalid);
        assert_eq!(
            arith_error(Plus, STRING, INT),
            (ErrorKind::NotSupported, "+ on STRING and INT".to_owned())
        );
        assert_eq!(arith_error(Plus, INT, BOOLEAN).0, ErrorKind::NotSupported);
        let (kind, message) = arith_error(Modulo, dec(19, 0), INT);
        assert_eq!(kind, ErrorKind::NotSupported);
        assert!(message.starts_with("DECIMAL(19, 0) % INT"), "{message}");
    }

    #[test]
    fn negation_keeps_the_type() {
        assert_eq!(negate_type(TINYINT, span()), Ok(TINYINT));
        assert_eq!(negate_type(dec(5, 2), span()), Ok(dec(5, 2)));
        let error = negate_type(STRING, span()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotSupported);
        assert_eq!(error.message(), "- on STRING");
    }

    #[test]
    fn comparisons() {
        let ok = |l, r| comparison_type(ComparisonOp::Lt, l, r, span()) == Ok(BOOLEAN);
        let kind = |l, r| {
            comparison_type(ComparisonOp::Eq, l, r, span())
                .unwrap_err()
                .kind()
        };
        assert!(ok(INT, dec(5, 2)));
        assert!(ok(dec(5, 2), DOUBLE));
        assert!(ok(TINYINT, FLOAT));
        assert!(ok(BOOLEAN, BOOLEAN));
        assert!(ok(STRING, SqlType::Varchar(3)));
        assert!(ok(SqlType::Char(3), SqlType::Char(3)));
        // CHAR with VARCHAR and CHAR of two lengths, in any order and with
        // any operator (the cases compare_char_varchar and _more).
        let any = |op, l, r| comparison_type(op, l, r, span()) == Ok(BOOLEAN);
        for op in [ComparisonOp::Eq, ComparisonOp::NotEq] {
            assert!(any(op, SqlType::Char(3), SqlType::Char(5)));
            assert!(any(op, SqlType::Char(1), STRING));
        }
        for op in [
            ComparisonOp::Lt,
            ComparisonOp::LtEq,
            ComparisonOp::Gt,
            ComparisonOp::GtEq,
        ] {
            assert!(any(op, SqlType::Char(3), SqlType::Varchar(5)));
            assert!(any(op, STRING, SqlType::Char(1)));
            // Bytes with their trailing spaces (compare_char_varchar_more).
            assert!(any(op, SqlType::Char(3), SqlType::Char(5)));
        }
        // `=` casts both to the common DECIMAL, which must fit 38 digits.
        assert!(any(ComparisonOp::Eq, dec(38, 10), BIGINT));
        assert!(any(ComparisonOp::Lt, dec(38, 0), dec(38, 38)));
        assert!(any(ComparisonOp::Eq, dec(38, 0), DOUBLE));
        assert!(any(ComparisonOp::Eq, INT, BIGINT));
        let error =
            comparison_type(ComparisonOp::NotEq, dec(38, 0), dec(38, 38), span()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotSupported);
        assert_eq!(
            error.message(),
            "DECIMAL(38, 0) <> DECIMAL(38, 38): Flink compares them as a DECIMAL of 76 digits \
             cut to 38, which racewater does not follow yet"
        );
        assert_eq!(kind(dec(38, 10), dec(30, 0)), ErrorKind::NotSupported);
        assert!(any(ComparisonOp::Eq, dec(38, 10), dec(28, 0)));
        assert_eq!(kind(STRING, INT), ErrorKind::NotSupported);
        assert_eq!(kind(BOOLEAN, SqlType::Char(1)), ErrorKind::NotSupported);
        assert_eq!(kind(BOOLEAN, INT), ErrorKind::Invalid);
        let error = comparison_type(ComparisonOp::Eq, INT, BOOLEAN, span()).unwrap_err();
        assert_eq!(error.message(), "cannot compare INT with BOOLEAN");
        let error = comparison_type(ComparisonOp::NotEq, STRING, INT, span()).unwrap_err();
        assert_eq!(
            error.message(),
            "STRING <> INT: write a CAST to compare a string with another type"
        );
    }

    #[test]
    fn logic_takes_booleans() {
        assert_eq!(boolean_operand("AND", BOOLEAN, span()), Ok(()));
        let error = boolean_operand("NOT", INT, span()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid);
        assert_eq!(error.message(), "NOT takes BOOLEAN operands, not INT");
    }

    #[test]
    fn casts() {
        for to in [BOOLEAN, TINYINT, BIGINT, FLOAT, DOUBLE, dec(5, 1), STRING] {
            assert_eq!(cast_type(INT, to, span()), Ok(to));
            assert_eq!(cast_type(STRING, to, span()), Ok(to));
        }
        assert_eq!(cast_type(BOOLEAN, INT, span()), Ok(INT));
        assert_eq!(cast_type(BOOLEAN, DOUBLE, span()), Ok(DOUBLE));
        for from in [FLOAT, DOUBLE, dec(5, 1)] {
            let error = cast_type(from, BOOLEAN, span()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotSupported);
        }
        let error = cast_type(BOOLEAN, dec(5, 1), span()).unwrap_err();
        assert_eq!(error.message(), "CAST from BOOLEAN to DECIMAL(5, 1)");
    }
}
