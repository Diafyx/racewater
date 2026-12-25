//! Flink's math functions: `ABS`, `POWER`, `SQRT`, `ROUND` and the other
//! functions of Flink's list of arithmetic functions, with the result type
//! Flink 2.3.1 gives each and the result its Java code computes.
//!
//! Flink picks the Java method by the type of the operands: `ABS` of an INT
//! is Java's `abs(int)`, so `ABS` of the smallest INT is that INT again;
//! `SIN` of any number is `Math.sin` of a DOUBLE; a DECIMAL becomes a
//! DOUBLE as Flink's `DecimalDataUtils.doubleValue` does it. `SQRT(x)` is
//! `POWER(x, 0.5)` in Flink, so `SQRT(-0.0)` is `0.0`.
//!
//! The floating point functions (`EXP`, `LN`, `SIN`, `POWER` and the others
//! of [`MathFunction::uses_java_math`]) call `java.lang.Math`, whose results
//! may differ from other math libraries in the last bit. racewater computes
//! `SINH`, `COSH`, `TANH` and `ATAN2` as fdlibm does (Java 17 gives fdlibm's
//! results for these), and the others with the `libm` crate, a port of the
//! FreeBSD math library. The `java-math` CI job records Java's results on
//! many inputs in `compat/math/java17.txt` (see `compat/math/README.md`),
//! and a test compares racewater's with them. Only the functions in
//! [`JAVA_CHECKED`], whose results matched Java's bit for bit on every
//! input, are supported: `POWER`, `EXP`, `LN`, `LOG`, `LOG10`, `LOG2`,
//! `SIN`, `COS`, `TAN` and `COT` are not, because Java 17 computes them
//! with its own code, which gives other last bits than `libm` on some
//! inputs.
//!
//! `RAND`, `RAND_INTEGER` and `UUID` are not supported: their results are
//! random, so no recording can check them.

// Java's casts between number types are the point of the kernels here.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::fmt;

use racewater_sql::ast::{Expr, Ident, Literal, UnaryOp};
use racewater_sql::types::{MAX_DECIMAL_PRECISION, MAX_LENGTH, SqlType};
use racewater_sql::{Error, Span};

use crate::decimal;
use crate::error::EvalError;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind as bind_expr};
use crate::java;
use crate::rules::{self, ArithmeticOp};

mod fdlibm;
#[cfg(test)]
mod tests;

/// A math function of Flink.
///
/// `CEILING` is [`MathFunction::Ceil`], and `LOG` with one argument is
/// [`MathFunction::Ln`], as in Flink. `MOD(a, b)` is `a % b`, `PI()` and
/// `E()` are DOUBLE literals: they have no function of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathFunction {
    /// `ABS(x)`.
    Abs,
    /// `POWER(x, y)`.
    Power,
    /// `SQRT(x)`, which Flink computes as `POWER(x, 0.5)`.
    Sqrt,
    /// `EXP(x)`.
    Exp,
    /// `LN(x)`, and `LOG(x)`.
    Ln,
    /// `LOG10(x)`.
    Log10,
    /// `LOG2(x)`: `LN(x) / LN(2)`.
    Log2,
    /// `LOG(base, x)`: `LN(x) / LN(base)`.
    Log,
    /// `CEIL(x)` and `CEILING(x)`.
    Ceil,
    /// `FLOOR(x)`.
    Floor,
    /// `SIN(x)`.
    Sin,
    /// `COS(x)`.
    Cos,
    /// `TAN(x)`.
    Tan,
    /// `COT(x)`: `1 / TAN(x)`.
    Cot,
    /// `ASIN(x)`.
    Asin,
    /// `ACOS(x)`.
    Acos,
    /// `ATAN(x)`.
    Atan,
    /// `ATAN2(y, x)`.
    Atan2,
    /// `SINH(x)`.
    Sinh,
    /// `COSH(x)`.
    Cosh,
    /// `TANH(x)`.
    Tanh,
    /// `DEGREES(x)`.
    Degrees,
    /// `RADIANS(x)`.
    Radians,
    /// `SIGN(x)`.
    Sign,
    /// `ROUND(x)` and `ROUND(x, digits)`.
    Round,
    /// `TRUNCATE(x)` and `TRUNCATE(x, digits)`.
    Truncate,
    /// `BIN(x)`: the binary digits of a BIGINT.
    Bin,
    /// `HEX(x)` of an integer: the hexadecimal digits of a BIGINT.
    Hex,
}

/// Each function by the names Flink knows it by, in upper case.
const NAMES: [(&str, MathFunction); 29] = [
    ("ABS", MathFunction::Abs),
    ("POWER", MathFunction::Power),
    ("SQRT", MathFunction::Sqrt),
    ("EXP", MathFunction::Exp),
    ("LN", MathFunction::Ln),
    ("LOG10", MathFunction::Log10),
    ("LOG2", MathFunction::Log2),
    ("LOG", MathFunction::Log),
    ("CEIL", MathFunction::Ceil),
    ("CEILING", MathFunction::Ceil),
    ("FLOOR", MathFunction::Floor),
    ("SIN", MathFunction::Sin),
    ("COS", MathFunction::Cos),
    ("TAN", MathFunction::Tan),
    ("COT", MathFunction::Cot),
    ("ASIN", MathFunction::Asin),
    ("ACOS", MathFunction::Acos),
    ("ATAN", MathFunction::Atan),
    ("ATAN2", MathFunction::Atan2),
    ("SINH", MathFunction::Sinh),
    ("COSH", MathFunction::Cosh),
    ("TANH", MathFunction::Tanh),
    ("DEGREES", MathFunction::Degrees),
    ("RADIANS", MathFunction::Radians),
    ("SIGN", MathFunction::Sign),
    ("ROUND", MathFunction::Round),
    ("TRUNCATE", MathFunction::Truncate),
    ("BIN", MathFunction::Bin),
    ("HEX", MathFunction::Hex),
];

/// The floating point functions whose results matched Java's bit for bit
/// on every input of `compat/math/java17.txt`. A function of
/// [`MathFunction::uses_java_math`] that is not here is not supported.
pub(crate) const JAVA_CHECKED: [MathFunction; 10] = [
    MathFunction::Sqrt,
    MathFunction::Asin,
    MathFunction::Acos,
    MathFunction::Atan,
    MathFunction::Atan2,
    MathFunction::Sinh,
    MathFunction::Cosh,
    MathFunction::Tanh,
    MathFunction::Degrees,
    MathFunction::Radians,
];

/// `180 / PI`, by which Java's `Math.toDegrees` multiplies.
const RADIANS_TO_DEGREES: f64 = 180.0 / std::f64::consts::PI;

/// `PI / 180`, by which Java's `Math.toRadians` multiplies.
const DEGREES_TO_RADIANS: f64 = std::f64::consts::PI / 180.0;

/// The largest precision of a DECIMAL that Flink keeps in a `long`: its
/// `doubleValue` divides that `long` by a power of ten.
const COMPACT_DECIMAL_DIGITS: u8 = 18;

/// The magnitude from which a DOUBLE does not fit Flink's
/// `DECIMAL(38, 18)`, through which `TRUNCATE` goes.
const TRUNCATE_LIMIT: f64 = 1e20;

/// The scale of the `DECIMAL(38, 18)` through which `TRUNCATE` of a FLOAT
/// or DOUBLE goes.
const TRUNCATE_SCALE: i64 = 18;

impl MathFunction {
    /// The function's name in SQL, in upper case: `CEIL` for `CEILING`.
    #[must_use]
    pub fn name(self) -> &'static str {
        NAMES
            .iter()
            .find(|(_, f)| *f == self)
            .map_or("", |(name, _)| name)
    }

    /// Whether Flink computes the function with `java.lang.Math` on
    /// DOUBLE values, whose results racewater must check against Java's.
    #[must_use]
    pub fn uses_java_math(self) -> bool {
        matches!(
            self,
            Self::Power
                | Self::Sqrt
                | Self::Exp
                | Self::Ln
                | Self::Log10
                | Self::Log2
                | Self::Log
                | Self::Sin
                | Self::Cos
                | Self::Tan
                | Self::Cot
                | Self::Asin
                | Self::Acos
                | Self::Atan
                | Self::Atan2
                | Self::Sinh
                | Self::Cosh
                | Self::Tanh
                | Self::Degrees
                | Self::Radians
        )
    }
}

/// The function's name in SQL, in upper case.
impl fmt::Display for MathFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Writes `NAME(arg, arg)`.
pub(crate) fn write_call(
    f: &mut fmt::Formatter<'_>,
    function: MathFunction,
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

fn is_integer(ty: SqlType) -> bool {
    rules::is_integer(ty)
}

fn is_numeric(ty: SqlType) -> bool {
    is_integer(ty)
        || matches!(
            ty,
            SqlType::Float | SqlType::Double | SqlType::Decimal { .. }
        )
}

fn is_string(ty: SqlType) -> bool {
    matches!(ty, SqlType::Char(_) | SqlType::Varchar(_))
}

/// The typed call of a math function, or `None` when `name` is not one.
///
/// # Errors
///
/// What Flink rejects, such as a wrong number of arguments or a string
/// argument, and what racewater does not follow yet, such as `RAND` or a
/// floating point function whose results are not checked against Java.
pub(crate) fn bind(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    if name.quoted {
        return Ok(None);
    }
    let upper = name.value.to_ascii_uppercase();
    let function = match upper.as_str() {
        "RAND" | "RAND_INTEGER" | "UUID" => {
            return Err(Error::not_supported(
                span,
                format!(
                    "{upper}: its results are random, so no recording of Flink can \
                     check them"
                ),
            ));
        }
        "PI" | "E" => {
            arity(&upper, args, &[0], span)?;
            let value = if upper == "PI" {
                std::f64::consts::PI
            } else {
                std::f64::consts::E
            };
            return Ok(Some(TypedExpr {
                kind: ExprKind::Literal(Some(Value::Double(value))),
                data_type: SqlType::Double,
            }));
        }
        "MOD" => {
            arity(&upper, args, &[2], span)?;
            let left = bind_expr(&args[0], columns)?;
            let right = bind_expr(&args[1], columns)?;
            let data_type = rules::arithmetic_type(
                ArithmeticOp::Modulo,
                left.data_type,
                right.data_type,
                span,
            )?;
            return Ok(Some(TypedExpr {
                kind: ExprKind::Arithmetic {
                    op: ArithmeticOp::Modulo,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                data_type,
            }));
        }
        other => match NAMES.iter().find(|(n, _)| *n == other) {
            Some((_, function)) => *function,
            None => return Ok(None),
        },
    };
    let counts: &[usize] = match function {
        MathFunction::Power | MathFunction::Atan2 => &[2],
        MathFunction::Log | MathFunction::Round | MathFunction::Truncate => &[1, 2],
        _ => &[1],
    };
    arity(&upper, args, counts, span)?;
    let function = if function == MathFunction::Log && args.len() == 1 {
        MathFunction::Ln
    } else {
        function
    };
    let bound = args
        .iter()
        .map(|arg| bind_expr(arg, columns))
        .collect::<Result<Vec<_>, _>>()?;
    let types: Vec<SqlType> = bound.iter().map(|arg| arg.data_type).collect();
    let digits = match args.get(1) {
        Some(arg) => integer_literal(arg),
        None => Some(0),
    };
    let data_type = result_type(function, &types, digits, &JAVA_CHECKED, span)?;
    Ok(Some(TypedExpr {
        kind: ExprKind::Math {
            function,
            args: bound,
        },
        data_type,
    }))
}

/// Checks that the call has one of `counts` arguments.
fn arity(name: &str, args: &[Expr], counts: &[usize], span: Span) -> Result<(), Error> {
    if counts.contains(&args.len()) {
        return Ok(());
    }
    let noun = if counts == [1] {
        "argument"
    } else {
        "arguments"
    };
    let counts: Vec<String> = counts.iter().map(ToString::to_string).collect();
    Err(Error::invalid(
        span,
        format!(
            "{name} takes {} {noun}, not {}",
            counts.join(" or "),
            args.len()
        ),
    ))
}

/// The value of an integer literal such as `2` or `-2`, which Calcite reads
/// while planning; `None` for any other expression.
fn integer_literal(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Literal {
            value: Literal::Number(text),
            ..
        } => text.parse().ok(),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr,
            ..
        } => integer_literal(expr).map(i64::wrapping_neg),
        _ => None,
    }
}

/// The type of `function` on operands of `types`, as Flink derives it.
/// `digits` is the value of the second operand of `ROUND` and `TRUNCATE`,
/// when it is a literal (0 when there is none), and `checked` the
/// floating point functions whose results match Java's.
fn result_type(
    function: MathFunction,
    types: &[SqlType],
    digits: Option<i64>,
    checked: &[MathFunction],
    span: Span,
) -> Result<SqlType, Error> {
    let first = types[0];
    let numeric = |ty: SqlType| {
        if is_numeric(ty) {
            Ok(())
        } else {
            Err(Error::invalid(
                span,
                format!("{function} takes numbers, not {ty}"),
            ))
        }
    };
    let not_supported = |why: &str| {
        Err(Error::not_supported(
            span,
            format!("{function} of {}: {why}", list(types)),
        ))
    };
    if function.uses_java_math() {
        for ty in types {
            numeric(*ty)?;
        }
        if !checked.contains(&function) {
            return not_supported(
                "racewater's results differ from Java's Math, which Flink uses, in \
                 the last bit on some inputs",
            );
        }
        let decimal = |ty| matches!(ty, SqlType::Decimal { .. });
        if function == MathFunction::Atan2 && decimal(first) != decimal(types[1]) {
            return not_supported(
                "Flink has no method for a DECIMAL with another type, and what it \
                 does then is not checked yet",
            );
        }
        return Ok(SqlType::Double);
    }
    match function {
        MathFunction::Bin | MathFunction::Hex => {
            if is_integer(first) {
                Ok(SqlType::Varchar(MAX_LENGTH))
            } else if function == MathFunction::Hex && is_string(first) {
                not_supported("HEX of a string is not supported yet")
            } else {
                Err(Error::invalid(
                    span,
                    format!("{function} takes an integer, not {first}"),
                ))
            }
        }
        MathFunction::Ceil | MathFunction::Floor => {
            numeric(first)?;
            Ok(match first {
                SqlType::Decimal { precision, .. } => SqlType::Decimal {
                    precision,
                    scale: 0,
                },
                other => other,
            })
        }
        MathFunction::Sign => {
            numeric(first)?;
            match first {
                SqlType::TinyInt | SqlType::SmallInt => not_supported(
                    "Flink has no method of this type, and what it does then is not \
                     checked yet",
                ),
                SqlType::Decimal { precision, scale } if precision == scale => not_supported(
                    "the result 1 has more digits than the type, and what Flink does \
                     then is not checked yet",
                ),
                other => Ok(other),
            }
        }
        MathFunction::Round | MathFunction::Truncate => {
            numeric(first)?;
            round_type(function, types, digits, span)
        }
        // ABS, the only function left.
        _ => {
            numeric(first)?;
            Ok(first)
        }
    }
}

/// The type of `ROUND` or `TRUNCATE` of a number of type `types[0]`, with
/// `types[1]`, if any, the type of the digits, and `digits` their value
/// when they are a literal.
fn round_type(
    function: MathFunction,
    types: &[SqlType],
    digits: Option<i64>,
    span: Span,
) -> Result<SqlType, Error> {
    let first = types[0];
    let not_supported = |why: &str| {
        Err(Error::not_supported(
            span,
            format!("{function} of {}: {why}", list(types)),
        ))
    };
    if function == MathFunction::Truncate && matches!(first, SqlType::TinyInt | SqlType::SmallInt) {
        return not_supported(
            "Flink has no method of this type, and what it does then is not checked yet",
        );
    }
    match types.get(1) {
        None | Some(SqlType::TinyInt | SqlType::SmallInt | SqlType::Int) => {}
        Some(SqlType::BigInt) => {
            return not_supported(
                "Flink has no method for BIGINT digits, and what it does then is not \
                 checked yet",
            );
        }
        Some(other) => {
            return Err(Error::invalid(
                span,
                format!("{function} takes an integer number of digits, not {other}"),
            ));
        }
    }
    match (first, digits) {
        (SqlType::Decimal { precision, scale }, Some(digits)) => {
            Ok(round_decimal_type(precision, scale, digits))
        }
        (SqlType::Decimal { .. }, None) => not_supported(
            "the digits of a DECIMAL must be a literal: Flink's result type then \
             differs from its values",
        ),
        (other, _) => Ok(other),
    }
}

fn list(types: &[SqlType]) -> String {
    types
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The type of `ROUND` and `TRUNCATE` of a `DECIMAL(precision, scale)` to
/// `digits` digits after the point, as Flink's
/// `LogicalTypeMerging.findRoundDecimalType` gives it.
fn round_decimal_type(precision: u8, scale: u8, digits: i64) -> SqlType {
    let (p, s) = (i64::from(precision), i64::from(scale));
    let (precision, scale) = if digits >= s {
        (p, s)
    } else if digits < 0 {
        ((1 + p - s).min(i64::from(MAX_DECIMAL_PRECISION)), 0)
    } else {
        (1 + p - s + digits, digits)
    };
    // Each is at most 38 here.
    SqlType::Decimal {
        precision: precision as u8,
        scale: scale as u8,
    }
}

/// The values of `function` for the rows where `active` is true, from the
/// values of its operands, each with its type. A row with a `NULL` operand
/// is `NULL`.
pub(crate) fn evaluate(
    function: MathFunction,
    args: &[(Vec<Option<Value>>, SqlType)],
    result: SqlType,
    active: &[bool],
) -> Result<Vec<Option<Value>>, EvalError> {
    active
        .iter()
        .enumerate()
        .map(|(row, &on)| {
            let mut values = Vec::with_capacity(args.len());
            for (column, ty) in args {
                match &column[row] {
                    Some(value) if on => values.push((value, *ty)),
                    _ => return Ok(None),
                }
            }
            compute(function, &values, result)
        })
        .collect()
}

/// One row of `function`, of type `result`.
fn compute(
    function: MathFunction,
    args: &[(&Value, SqlType)],
    result: SqlType,
) -> Result<Option<Value>, EvalError> {
    let (value, ty) = args[0];
    if function.uses_java_math() {
        let x = java_f64(value, ty);
        let y = args.get(1).map_or(0.0, |(v, t)| java_f64(v, *t));
        return Ok(Some(Value::Double(java_double(function, x, y))));
    }
    let digits = args.get(1).map_or(0, |(v, _)| integer(v));
    Ok(Some(match (function, value) {
        (MathFunction::Abs, Value::Integer(i)) => Value::Integer(wrap(i.wrapping_abs(), result)),
        (MathFunction::Abs, Value::Float(f)) => Value::Float(f.abs()),
        (MathFunction::Abs, Value::Double(d)) => Value::Double(d.abs()),
        (MathFunction::Abs, Value::Decimal(d)) => Value::Decimal(d.abs()),
        (MathFunction::Sign, Value::Integer(i)) => Value::Integer(i.signum()),
        (MathFunction::Sign, Value::Float(f)) => Value::Float(java_signum(f64::from(*f)) as f32),
        (MathFunction::Sign, Value::Double(d)) => Value::Double(java_signum(*d)),
        (MathFunction::Sign, Value::Decimal(d)) => {
            Value::Decimal(d.signum() * 10_i128.pow(scale(ty).into()))
        }
        (MathFunction::Ceil | MathFunction::Floor, Value::Float(f)) => {
            Value::Float(if function == MathFunction::Ceil {
                f.ceil()
            } else {
                f.floor()
            })
        }
        (MathFunction::Ceil | MathFunction::Floor, Value::Double(d)) => {
            Value::Double(if function == MathFunction::Ceil {
                d.ceil()
            } else {
                d.floor()
            })
        }
        (MathFunction::Ceil | MathFunction::Floor, Value::Decimal(d)) => {
            let unit = 10_i128.pow(scale(ty).into());
            Value::Decimal(if function == MathFunction::Ceil {
                -(-d).div_euclid(unit)
            } else {
                d.div_euclid(unit)
            })
        }
        (MathFunction::Round | MathFunction::Truncate, _) => {
            let mode = if function == MathFunction::Round {
                Mode::HalfUp
            } else {
                Mode::Down
            };
            return round(function, mode, (value, ty), digits, result);
        }
        (MathFunction::Bin, Value::Integer(i)) => Value::String(format!("{:b}", *i as u64)),
        (MathFunction::Hex, Value::Integer(i)) => Value::String(format!("{:X}", *i as u64)),
        // Integers for CEIL and FLOOR, and what binding never gives: the
        // value is kept.
        (_, other) => other.clone(),
    }))
}

/// An integer operand, such as the digits of `ROUND`.
fn integer(value: &Value) -> i64 {
    match value {
        Value::Integer(i) => *i,
        _ => 0,
    }
}

fn scale(ty: SqlType) -> u8 {
    match ty {
        SqlType::Decimal { scale, .. } => scale,
        _ => 0,
    }
}

/// `value` cut to the width of the integer type, as Java's casts do.
fn wrap(value: i64, ty: SqlType) -> i64 {
    match ty {
        SqlType::TinyInt => (value as i8).into(),
        SqlType::SmallInt => (value as i16).into(),
        SqlType::Int => (value as i32).into(),
        _ => value,
    }
}

/// A number as the DOUBLE that Java gives the method: integers and FLOAT
/// widen, and a DECIMAL becomes a DOUBLE as Flink's
/// `DecimalDataUtils.doubleValue` computes it.
fn java_f64(value: &Value, ty: SqlType) -> f64 {
    match value {
        Value::Integer(i) => *i as f64,
        Value::Float(f) => f64::from(*f),
        Value::Double(d) => *d,
        Value::Decimal(d) => decimal_f64(*d, ty),
        Value::Boolean(_) | Value::String(_) => f64::NAN,
    }
}

/// Flink's `DecimalDataUtils.doubleValue`: a DECIMAL of up to 18 digits is
/// a `long`, which Flink turns into a DOUBLE and divides by the power of
/// ten of its scale (two roundings when the `long` has more than 53 bits);
/// a larger one gives the nearest DOUBLE.
fn decimal_f64(unscaled: i128, ty: SqlType) -> f64 {
    match ty {
        SqlType::Decimal { precision, scale } if precision <= COMPACT_DECIMAL_DIGITS => {
            // Up to 18 digits: both fit an i64, and 10^18 is exact as a DOUBLE.
            (unscaled as i64) as f64 / 10_i64.pow(scale.into()) as f64
        }
        _ => decimal::to_f64(unscaled, scale(ty)),
    }
}

/// `function` of `x` (and `y`, for the functions of two operands), with
/// the operations of Flink's Java code: `y` is the second operand as
/// written in SQL, so `ATAN2(x, y)` and `LOG(x, y)` take `x` as the `y` of
/// `atan2` and as the base.
pub(crate) fn java_double(function: MathFunction, x: f64, y: f64) -> f64 {
    match function {
        MathFunction::Power => java_pow(x, y),
        MathFunction::Sqrt => sqrt_as_power(x),
        MathFunction::Exp => libm::exp(x),
        MathFunction::Ln => libm::log(x),
        MathFunction::Log10 => libm::log10(x),
        MathFunction::Log2 => libm::log(x) / libm::log(2.0),
        MathFunction::Log => libm::log(y) / libm::log(x),
        MathFunction::Sin => libm::sin(x),
        MathFunction::Cos => libm::cos(x),
        MathFunction::Tan => libm::tan(x),
        MathFunction::Cot => 1.0 / libm::tan(x),
        MathFunction::Asin => libm::asin(x),
        MathFunction::Acos => libm::acos(x),
        MathFunction::Atan => libm::atan(x),
        MathFunction::Atan2 => fdlibm::atan2(x, y),
        MathFunction::Sinh => fdlibm::sinh(x),
        MathFunction::Cosh => fdlibm::cosh(x),
        MathFunction::Tanh => fdlibm::tanh(x),
        MathFunction::Degrees => x * RADIANS_TO_DEGREES,
        MathFunction::Radians => x * DEGREES_TO_RADIANS,
        // Not a function of Java's Math.
        _ => f64::NAN,
    }
}

/// Java's `Math.pow`, which differs from C's `pow` in two cases its
/// documentation names: a NaN exponent gives NaN (C gives 1 for `1 ** NaN`),
/// and 1 or -1 to an infinite power is NaN (C gives 1).
fn java_pow(x: f64, y: f64) -> f64 {
    if y.is_nan() || (x.abs().to_bits() == 1.0_f64.to_bits() && y.is_infinite()) {
        f64::NAN
    } else {
        libm::pow(x, y)
    }
}

/// Java's `Math.pow(x, 0.5)`: the square root, except that both zeros give
/// `0.0` and `-Infinity` gives `Infinity`.
fn sqrt_as_power(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else if x == f64::NEG_INFINITY {
        f64::INFINITY
    } else {
        x.sqrt()
    }
}

/// Java's `Math.signum`: zeros and NaN are kept, others give 1 with the
/// sign.
fn java_signum(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        x
    } else {
        1.0_f64.copysign(x)
    }
}

/// How `ROUND` and `TRUNCATE` drop digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Java's `RoundingMode.HALF_UP`: halves away from zero.
    HalfUp,
    /// Java's `RoundingMode.DOWN`: toward zero.
    Down,
}

/// `value / 10^digits`, rounded to an integer with `mode`.
fn shift_down(value: i128, digits: u64, mode: Mode) -> i128 {
    // Every value here is below 10^38 in magnitude, so dropping 39 digits
    // or more leaves less than a half.
    let Some(unit) = u32::try_from(digits)
        .ok()
        .and_then(|d| 10_u128.checked_pow(d))
    else {
        return 0;
    };
    let magnitude = value.unsigned_abs();
    let (mut quotient, remainder) = (magnitude / unit, magnitude % unit);
    if mode == Mode::HalfUp && remainder >= unit - remainder {
        quotient += 1;
    }
    // At most the magnitude, which came from an i128.
    let quotient = quotient as i128;
    if value < 0 { -quotient } else { quotient }
}

/// `unscaled * 10^-scale` rounded with `mode` to `digits` digits after the
/// point (before it, for negative `digits`): the unscaled result and its
/// scale. A value with no more digits than that is kept.
fn round_scaled(unscaled: i128, scale: i64, digits: i64, mode: Mode) -> (i128, i64) {
    if digits >= scale {
        return (unscaled, scale);
    }
    // `scale - digits` is positive: a scale is at most 40 and `digits`
    // comes from an INT.
    let dropped = (scale - digits) as u64;
    (shift_down(unscaled, dropped, mode), digits)
}

/// `value * 10^digits`, or `None` when it does not fit.
fn scale_up(value: i128, digits: i64) -> Option<i128> {
    if value == 0 {
        return Some(0);
    }
    let digits = u32::try_from(digits).ok()?;
    10_i128.checked_pow(digits)?.checked_mul(value)
}

/// `ROUND` or `TRUNCATE` (by `mode`) of `value` of type `ty` to `digits`
/// digits after the point, of type `result`.
fn round(
    function: MathFunction,
    mode: Mode,
    (value, ty): (&Value, SqlType),
    digits: i64,
    result: SqlType,
) -> Result<Option<Value>, EvalError> {
    Ok(Some(match value {
        // `BigDecimal.valueOf(x)`, rounded, then cut to the width of the
        // type, as `intValue()` and the like do.
        Value::Integer(i) => {
            let (quotient, scale) = round_scaled((*i).into(), 0, digits, mode);
            let rounded = scale_up(quotient, -scale).unwrap_or_default();
            Value::Integer(wrap(rounded as i64, result))
        }
        Value::Decimal(d) => {
            return Ok(round_decimal(*d, scale(ty), digits, mode, result).map(Value::Decimal));
        }
        Value::Double(x) => {
            let text = round_double(function, mode, *x, digits)?;
            Value::Double(text.parse().unwrap_or(f64::NAN))
        }
        Value::Float(x) => {
            let text = round_double(function, mode, f64::from(*x), digits)?;
            // `ROUND` reads the digits as a FLOAT; `TRUNCATE` reads them as
            // a DOUBLE and casts that to FLOAT.
            Value::Float(if mode == Mode::HalfUp {
                text.parse().unwrap_or(f32::NAN)
            } else {
                text.parse::<f64>().unwrap_or(f64::NAN) as f32
            })
        }
        other => other.clone(),
    }))
}

/// Flink's `DecimalDataUtils.sround` (`HALF_UP`) and
/// `SqlFunctionUtils.struncate` (`DOWN`) of a DECIMAL: a value with no more
/// digits than `digits` after the point is kept; else the rounded value
/// has the type of `result`, or is `None` (`NULL`) when it does not fit it.
fn round_decimal(
    unscaled: i128,
    scale: u8,
    digits: i64,
    mode: Mode,
    result: SqlType,
) -> Option<i128> {
    let scale = i64::from(scale);
    if digits >= scale {
        return Some(unscaled);
    }
    let SqlType::Decimal {
        precision,
        scale: result_scale,
    } = result
    else {
        return None;
    };
    let (quotient, digits) = round_scaled(unscaled, scale, digits, mode);
    let value = scale_up(quotient, i64::from(result_scale) - digits)?;
    let limit = 10_i128.pow(precision.into());
    (value.unsigned_abs() < limit.unsigned_abs()).then_some(value)
}

/// The digits of `ROUND` (`HALF_UP`) or `TRUNCATE` (`DOWN`) of a DOUBLE,
/// as Flink's `SqlFunctionUtils` computes them from
/// `BigDecimal.valueOf(x)`, as text that Rust's parser reads.
///
/// `TRUNCATE` goes through `DECIMAL(38, 18)` first, rounding to 18 digits
/// after the point.
///
/// # Errors
///
/// NaN and the infinities, and for `TRUNCATE` a value that does not fit
/// `DECIMAL(38, 18)`: Flink fails the job. A value whose Java 17 text may
/// differ from racewater's (see [`crate::java`]): not supported.
fn round_double(
    function: MathFunction,
    mode: Mode,
    x: f64,
    digits: i64,
) -> Result<String, EvalError> {
    if !x.is_finite() {
        return Err(EvalError::job_fails(format!(
            "{function} of {} (java.lang.NumberFormatException)",
            java::special(x).unwrap_or_default()
        )));
    }
    if mode == Mode::Down && x.abs() >= TRUNCATE_LIMIT {
        return Err(EvalError::job_fails(format!(
            "{function} of {x:e}, which does not fit DECIMAL(38, 18) \
             (java.lang.NullPointerException)"
        )));
    }
    if !java::text_is_known(x) {
        return Err(java::unknown_text(&format!("{function} of"), x));
    }
    let (negative, text, exponent) = java::shortest_digits(x);
    // At most 17 digits, which fit.
    let magnitude: i128 = text.parse().unwrap_or_default();
    let unscaled = if negative { -magnitude } else { magnitude };
    // The value is `unscaled * 10^-scale`; below 10^7, so a negative scale
    // turns into digits.
    let scale = text.len() as i64 - 1 - i64::from(exponent);
    let (unscaled, scale) = if scale < 0 {
        (scale_up(unscaled, -scale).unwrap_or_default(), 0)
    } else {
        (unscaled, scale)
    };
    let (unscaled, scale) = if mode == Mode::Down {
        let (unscaled, scale) = round_scaled(unscaled, scale, TRUNCATE_SCALE, Mode::HalfUp);
        if digits < TRUNCATE_SCALE {
            round_scaled(unscaled, scale, digits, mode)
        } else {
            (unscaled, scale)
        }
    } else {
        round_scaled(unscaled, scale, digits, mode)
    };
    Ok(format!("{unscaled}e{}", -scale))
}
