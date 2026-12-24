//! Computing a typed expression over a batch of rows.
//!
//! Each node reads its operands' values from Arrow arrays, computes row by
//! row with Flink's rules, and the result is built into an Arrow array of
//! the expression's type.
//!
//! As in Flink's generated code, an operator with a `NULL` operand gives
//! `NULL` without computing, and the right side of `AND` (`OR`) is not
//! computed for rows where the left side is FALSE (TRUE): a division by
//! zero there does not fail the job.

// Java's casts between number types are the point of the kernels here.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

use std::cmp::Ordering;
use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::types::{
    ArrowPrimitiveType, Decimal128Type, Float32Type, Float64Type, Int8Type, Int16Type, Int32Type,
    Int64Type,
};
use arrow_array::{
    Array, ArrayRef, BooleanArray, Decimal128Array, Float32Array, Float64Array, Int8Array,
    Int16Array, Int32Array, Int64Array, RecordBatch, StringArray,
};
use racewater_sql::types::SqlType;

use crate::decimal;
use crate::error::EvalError;
use crate::expr::{ExprKind, TypedExpr, Value};
use crate::java;
use crate::rules::{self, ArithmeticOp, ComparisonOp};

/// The values of one column, `None` for `NULL`.
type Values = Vec<Option<Value>>;

/// Computes `expr` for each row of `batch`.
///
/// Rows should be filtered before the expressions of the select list are
/// computed: Flink computes the select list only for the rows that pass
/// `WHERE`, so an error in a row that `WHERE` drops does not fail the job.
///
/// # Errors
///
/// A row on which Flink fails the job, such as an integer division by
/// zero; a value whose Flink behaviour racewater does not follow yet; or a
/// batch whose columns do not have the types the expression was bound with.
pub fn evaluate(expr: &TypedExpr, batch: &RecordBatch) -> Result<ArrayRef, EvalError> {
    evaluate_rows(expr, batch.columns(), batch.num_rows())
}

/// Computes `expr` for `rows` rows of `columns`.
pub(crate) fn evaluate_rows(
    expr: &TypedExpr,
    columns: &[ArrayRef],
    rows: usize,
) -> Result<ArrayRef, EvalError> {
    let values = compute(expr, columns, &vec![true; rows])?;
    Ok(build(expr.data_type, &values))
}

/// The values of `expr` for the rows where `active` is true; the others are
/// `NULL` and not computed.
pub(crate) fn compute(
    expr: &TypedExpr,
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Values, EvalError> {
    let data_type = expr.data_type;
    match &expr.kind {
        ExprKind::Column(index) => {
            let array = columns
                .get(*index)
                .ok_or_else(|| EvalError::bad_input(format!("there is no column {index}")))?;
            if *array.data_type() != data_type.arrow() || array.len() != active.len() {
                return Err(EvalError::bad_input(format!(
                    "column {index} is {} with {} rows, not {} with {} rows",
                    array.data_type(),
                    array.len(),
                    data_type.arrow(),
                    active.len()
                )));
            }
            Ok(read(array, data_type))
        }
        ExprKind::Literal(value) => Ok(vec![value.clone(); active.len()]),
        ExprKind::Negate(operand) => {
            let values = compute(operand, columns, active)?;
            Ok(values
                .into_iter()
                .map(|v| v.map(|v| negate(v, data_type)))
                .collect())
        }
        ExprKind::Not(operand) => {
            let values = compute(operand, columns, active)?;
            Ok(values
                .iter()
                .map(|v| boolean(v.as_ref()).map(|b| Value::Boolean(!b)))
                .collect())
        }
        ExprKind::Arithmetic { op, left, right } => {
            let l = compute(left, columns, active)?;
            let r = compute(right, columns, active)?;
            each_row(active, &l, &r, |a, b| {
                arithmetic(*op, (a, left.data_type), (b, right.data_type), data_type)
            })
        }
        ExprKind::Comparison { op, left, right } => {
            let l = compute(left, columns, active)?;
            let r = compute(right, columns, active)?;
            each_row(active, &l, &r, |a, b| {
                let order = if matches!(op, ComparisonOp::Eq | ComparisonOp::NotEq) {
                    compare_equal((a, left.data_type), (b, right.data_type))
                } else {
                    compare((a, left.data_type), (b, right.data_type))
                };
                Ok(Some(Value::Boolean(holds(*op, order))))
            })
        }
        ExprKind::And(left, right) => logic(left, right, columns, active, false),
        ExprKind::Or(left, right) => logic(left, right, columns, active, true),
        ExprKind::IsNull { expr, negated } => {
            let values = compute(expr, columns, active)?;
            Ok(values
                .iter()
                .map(|v| Some(Value::Boolean(v.is_none() != *negated)))
                .collect())
        }
        ExprKind::NullIf(value, other) => {
            let a = compute(value, columns, active)?;
            let b = compute(other, columns, active)?;
            Ok(a.into_iter()
                .zip(&b)
                .map(|(x, y)| {
                    let equal = match (&x, y) {
                        (Some(x), Some(y)) => {
                            compare_equal((x, value.data_type), (y, other.data_type))
                                == Some(Ordering::Equal)
                        }
                        _ => false,
                    };
                    if equal { None } else { x }
                })
                .collect())
        }
        ExprKind::Conditional(conditional) => {
            crate::conditional::compute(conditional, data_type, columns, active)
        }
        ExprKind::Cast(operand) => {
            let values = compute(operand, columns, active)?;
            values
                .iter()
                .zip(active)
                .map(|(v, &on)| match v {
                    Some(v) if on => cast(v, operand.data_type, data_type),
                    _ => Ok(None),
                })
                .collect()
        }
        ExprKind::Hash { function, args } => {
            crate::hash::evaluate(*function, &typed_values(args, columns, active)?, active)
        }
        ExprKind::Math { function, args } => crate::math::evaluate(
            *function,
            &typed_values(args, columns, active)?,
            data_type,
            active,
        ),
        ExprKind::String { function, args } => {
            crate::string::evaluate(*function, args, &values(args, columns, active)?, active)
        }
    }
}

/// The values of each of `args` with its type.
fn typed_values(
    args: &[TypedExpr],
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Vec<(Values, SqlType)>, EvalError> {
    let values = values(args, columns, active)?;
    Ok(values
        .into_iter()
        .zip(args.iter().map(|a| a.data_type))
        .collect())
}

/// The values of each of `args`, as [`compute`] gives them.
fn values(
    args: &[TypedExpr],
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Vec<Values>, EvalError> {
    args.iter()
        .map(|arg| compute(arg, columns, active))
        .collect()
}

/// `f` on each active row where both operands are not `NULL`.
fn each_row(
    active: &[bool],
    left: &[Option<Value>],
    right: &[Option<Value>],
    f: impl Fn(&Value, &Value) -> Result<Option<Value>, EvalError>,
) -> Result<Values, EvalError> {
    active
        .iter()
        .zip(left.iter().zip(right))
        .map(|(&on, pair)| match pair {
            (Some(a), Some(b)) if on => f(a, b),
            _ => Ok(None),
        })
        .collect()
}

/// `AND` (`decided_by` FALSE) or `OR` (`decided_by` TRUE) with three-valued
/// logic: the right side is computed only where the left side does not
/// decide the result.
fn logic(
    left: &TypedExpr,
    right: &TypedExpr,
    columns: &[ArrayRef],
    active: &[bool],
    decided_by: bool,
) -> Result<Values, EvalError> {
    let l = compute(left, columns, active)?;
    let right_active: Vec<bool> = active
        .iter()
        .zip(&l)
        .map(|(&on, v)| on && boolean(v.as_ref()) != Some(decided_by))
        .collect();
    let r = compute(right, columns, &right_active)?;
    Ok(l.iter()
        .zip(&r)
        .map(|(a, b)| match (boolean(a.as_ref()), boolean(b.as_ref())) {
            (Some(a), _) if a == decided_by => Some(Value::Boolean(decided_by)),
            (_, Some(b)) if b == decided_by => Some(Value::Boolean(decided_by)),
            (Some(_), Some(_)) => Some(Value::Boolean(!decided_by)),
            _ => None,
        })
        .collect())
}

fn boolean(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Boolean(b)) => Some(*b),
        _ => None,
    }
}

fn read(array: &ArrayRef, data_type: SqlType) -> Values {
    match data_type {
        SqlType::Boolean => {
            let array = array.as_boolean();
            (0..array.len())
                .map(|i| array.is_valid(i).then(|| Value::Boolean(array.value(i))))
                .collect()
        }
        SqlType::TinyInt => primitive::<Int8Type>(array, |v| Value::Integer(v.into())),
        SqlType::SmallInt => primitive::<Int16Type>(array, |v| Value::Integer(v.into())),
        SqlType::Int => primitive::<Int32Type>(array, |v| Value::Integer(v.into())),
        SqlType::BigInt => primitive::<Int64Type>(array, Value::Integer),
        SqlType::Float => primitive::<Float32Type>(array, Value::Float),
        SqlType::Double => primitive::<Float64Type>(array, Value::Double),
        SqlType::Decimal { .. } => primitive::<Decimal128Type>(array, Value::Decimal),
        SqlType::Char(_) | SqlType::Varchar(_) => {
            let array = array.as_string::<i32>();
            (0..array.len())
                .map(|i| {
                    array
                        .is_valid(i)
                        .then(|| Value::String(array.value(i).to_owned()))
                })
                .collect()
        }
    }
}

fn primitive<T: ArrowPrimitiveType>(
    array: &ArrayRef,
    value: impl Fn(T::Native) -> Value,
) -> Values {
    let array = array.as_primitive::<T>();
    (0..array.len())
        .map(|i| array.is_valid(i).then(|| value(array.value(i))))
        .collect()
}

fn build(data_type: SqlType, values: &[Option<Value>]) -> ArrayRef {
    let integers = || {
        values.iter().map(|v| match v {
            Some(Value::Integer(i)) => Some(*i),
            _ => None,
        })
    };
    match data_type {
        SqlType::Boolean => Arc::new(
            values
                .iter()
                .map(|v| boolean(v.as_ref()))
                .collect::<BooleanArray>(),
        ),
        SqlType::TinyInt => Arc::new(
            integers()
                .map(|v| v.map(|i| i as i8))
                .collect::<Int8Array>(),
        ),
        SqlType::SmallInt => Arc::new(
            integers()
                .map(|v| v.map(|i| i as i16))
                .collect::<Int16Array>(),
        ),
        SqlType::Int => Arc::new(
            integers()
                .map(|v| v.map(|i| i as i32))
                .collect::<Int32Array>(),
        ),
        SqlType::BigInt => Arc::new(integers().collect::<Int64Array>()),
        SqlType::Float => Arc::new(
            values
                .iter()
                .map(|v| match v {
                    Some(Value::Float(f)) => Some(*f),
                    _ => None,
                })
                .collect::<Float32Array>(),
        ),
        SqlType::Double => Arc::new(
            values
                .iter()
                .map(|v| match v {
                    Some(Value::Double(d)) => Some(*d),
                    _ => None,
                })
                .collect::<Float64Array>(),
        ),
        SqlType::Decimal { .. } => Arc::new(
            values
                .iter()
                .map(|v| match v {
                    Some(Value::Decimal(d)) => Some(*d),
                    _ => None,
                })
                .collect::<Decimal128Array>()
                .with_data_type(data_type.arrow()),
        ),
        SqlType::Char(_) | SqlType::Varchar(_) => Arc::new(
            values
                .iter()
                .map(|v| match v {
                    Some(Value::String(s)) => Some(s.as_str()),
                    _ => None,
                })
                .collect::<StringArray>(),
        ),
    }
}

/// `value` cut to the width of the integer type, as Java's casts do.
fn wrap(value: i64, data_type: SqlType) -> i64 {
    match data_type {
        SqlType::TinyInt => (value as i8).into(),
        SqlType::SmallInt => (value as i16).into(),
        SqlType::Int => (value as i32).into(),
        _ => value,
    }
}

fn scale(data_type: SqlType) -> u8 {
    match data_type {
        SqlType::Decimal { scale, .. } => scale,
        _ => 0,
    }
}

fn precision(data_type: SqlType) -> u8 {
    match data_type {
        SqlType::Decimal { precision, .. } => precision,
        _ => 0,
    }
}

fn as_i64(value: &Value, data_type: SqlType) -> i64 {
    match value {
        Value::Integer(i) => *i,
        Value::Decimal(d) => decimal::truncate(*d, scale(data_type)),
        Value::Boolean(b) => (*b).into(),
        Value::Float(f) => f64::from(*f) as i64,
        Value::Double(d) => *d as i64,
        Value::String(_) => 0,
    }
}

pub(crate) fn as_f64(value: &Value, data_type: SqlType) -> f64 {
    match value {
        Value::Integer(i) => *i as f64,
        Value::Float(f) => f64::from(*f),
        Value::Double(d) => *d,
        Value::Decimal(d) => decimal::to_f64(*d, precision(data_type), scale(data_type)),
        Value::Boolean(b) => f64::from(u8::from(*b)),
        Value::String(_) => f64::NAN,
    }
}

fn as_f32(value: &Value, data_type: SqlType) -> f32 {
    match value {
        Value::Integer(i) => *i as f32,
        Value::Float(f) => *f,
        Value::Boolean(b) => f32::from(u8::from(*b)),
        other => as_f64(other, data_type) as f32,
    }
}

/// An exact number as a DECIMAL: its unscaled value and its scale.
fn as_decimal(value: &Value, data_type: SqlType) -> (i128, u8) {
    match value {
        Value::Decimal(d) => (*d, scale(data_type)),
        other => (as_i64(other, data_type).into(), 0),
    }
}

fn negate(value: Value, data_type: SqlType) -> Value {
    match value {
        Value::Integer(i) => Value::Integer(wrap(i.wrapping_neg(), data_type)),
        Value::Float(f) => Value::Float(-f),
        Value::Double(d) => Value::Double(-d),
        Value::Decimal(d) => Value::Decimal(-d),
        other => other,
    }
}

fn integer_division_by_zero(op: ArithmeticOp) -> EvalError {
    EvalError::job_fails(format!(
        "integer {} by zero (java.lang.ArithmeticException: / by zero)",
        if op == ArithmeticOp::Divide {
            "division"
        } else {
            "modulo"
        }
    ))
}

/// One row of `left op right`, of type `result`. Each operand comes with
/// its type.
fn arithmetic(
    op: ArithmeticOp,
    left: (&Value, SqlType),
    right: (&Value, SqlType),
    result: SqlType,
) -> Result<Option<Value>, EvalError> {
    let value = match result {
        SqlType::Float => {
            let (a, b) = (as_f32(left.0, left.1), as_f32(right.0, right.1));
            Value::Float(match op {
                ArithmeticOp::Plus => a + b,
                ArithmeticOp::Minus => a - b,
                ArithmeticOp::Multiply => a * b,
                ArithmeticOp::Divide => a / b,
                ArithmeticOp::Modulo => a % b,
            })
        }
        SqlType::Double => {
            let (a, b) = (as_f64(left.0, left.1), as_f64(right.0, right.1));
            Value::Double(match op {
                ArithmeticOp::Plus => a + b,
                ArithmeticOp::Minus => a - b,
                ArithmeticOp::Multiply => a * b,
                ArithmeticOp::Divide => a / b,
                ArithmeticOp::Modulo => a % b,
            })
        }
        SqlType::Decimal { precision, scale } => {
            let (a, b) = (as_decimal(left.0, left.1), as_decimal(right.0, right.1));
            let value = match op {
                ArithmeticOp::Plus => decimal::add(a, b, precision, scale),
                ArithmeticOp::Minus => decimal::subtract(a, b, precision, scale),
                ArithmeticOp::Multiply => decimal::multiply(a, b, precision, scale),
                ArithmeticOp::Divide => decimal::divide(a, b, precision, scale)?,
                ArithmeticOp::Modulo => decimal::remainder(a, b, precision, scale)?,
            };
            return Ok(value.map(Value::Decimal));
        }
        _ => {
            // Integers, computed on 64 bits and cut to the result's width:
            // the same bits as Java's arithmetic on the narrower type.
            let (a, b) = (as_i64(left.0, left.1), as_i64(right.0, right.1));
            let value = match op {
                ArithmeticOp::Plus => a.wrapping_add(b),
                ArithmeticOp::Minus => a.wrapping_sub(b),
                ArithmeticOp::Multiply => a.wrapping_mul(b),
                ArithmeticOp::Divide | ArithmeticOp::Modulo if b == 0 => {
                    return Err(integer_division_by_zero(op));
                }
                ArithmeticOp::Divide => a.wrapping_div(b),
                ArithmeticOp::Modulo => a.wrapping_rem(b),
            };
            Value::Integer(wrap(value, result))
        }
    };
    Ok(Some(value))
}

/// Java's `Double.compare`: `-0.0` is below `0.0`, and NaN equals NaN and
/// is above everything else.
pub(crate) fn java_double_compare(a: f64, b: f64) -> Ordering {
    let bits = |x: f64| {
        if x.is_nan() {
            0x7ff8_0000_0000_0000_i64
        } else {
            x.to_bits() as i64
        }
    };
    a.partial_cmp(&b)
        .filter(|order| order.is_ne())
        .unwrap_or_else(|| bits(a).cmp(&bits(b)))
}

/// The order of two values for `=` and `<>`, each with its type; `None`
/// when one is NaN.
///
/// Flink casts both operands of `=` and `<>` to their common type first
/// (Calcite's `LEAST_RESTRICTIVE` consistency): with a FLOAT or DOUBLE that
/// type is [`rules::approximate_common_type`], and the two values compare
/// as IEEE numbers, so `-0.0 = 0.0` and NaN equals nothing, also next to a
/// DECIMAL. A DOUBLE next to a FLOAT on its left is cast to FLOAT (the case
/// `compare_approximate_and_decimal`: `CAST(x / 10 AS FLOAT) = x / 10` is
/// TRUE). Other operands compare as [`compare`] does.
pub(crate) fn compare_equal(left: (&Value, SqlType), right: (&Value, SqlType)) -> Option<Ordering> {
    let approximate = |t| matches!(t, SqlType::Float | SqlType::Double);
    if approximate(left.1) || approximate(right.1) {
        match rules::approximate_common_type(left.1, right.1) {
            SqlType::Float => as_f32(left.0, left.1).partial_cmp(&as_f32(right.0, right.1)),
            _ => as_f64(left.0, left.1).partial_cmp(&as_f64(right.0, right.1)),
        }
    } else {
        compare(left, right)
    }
}

/// The order of two values for `<`, `<=`, `>` and `>=`, each with its
/// type; `None` when one is NaN in an IEEE comparison.
///
/// Flink adds no cast here: a DECIMAL with a FLOAT or DOUBLE goes through
/// `DecimalDataUtils.compare`, which is Java's `Double.compare` (`0.0` is
/// above `-0.0`, NaN above everything), and other numbers compare with
/// Java's promotion to the wider type.
pub(crate) fn compare(left: (&Value, SqlType), right: (&Value, SqlType)) -> Option<Ordering> {
    let decimal = |t| matches!(t, SqlType::Decimal { .. });
    let approximate = |t| matches!(t, SqlType::Float | SqlType::Double);
    match (left.0, right.0) {
        (Value::Boolean(a), Value::Boolean(b)) => Some(a.cmp(b)),
        (Value::String(a), Value::String(b)) => Some(a.as_bytes().cmp(b.as_bytes())),
        _ if decimal(left.1) || decimal(right.1) => {
            if approximate(left.1) || approximate(right.1) {
                Some(java_double_compare(
                    as_f64(left.0, left.1),
                    as_f64(right.0, right.1),
                ))
            } else {
                Some(decimal::compare(
                    as_decimal(left.0, left.1),
                    as_decimal(right.0, right.1),
                ))
            }
        }
        _ if left.1 == SqlType::Double || right.1 == SqlType::Double => {
            as_f64(left.0, left.1).partial_cmp(&as_f64(right.0, right.1))
        }
        _ if left.1 == SqlType::Float || right.1 == SqlType::Float => {
            as_f32(left.0, left.1).partial_cmp(&as_f32(right.0, right.1))
        }
        _ => Some(as_i64(left.0, left.1).cmp(&as_i64(right.0, right.1))),
    }
}

fn holds(op: ComparisonOp, order: Option<Ordering>) -> bool {
    match op {
        ComparisonOp::Eq => order == Some(Ordering::Equal),
        ComparisonOp::NotEq => order != Some(Ordering::Equal),
        ComparisonOp::Lt => order == Some(Ordering::Less),
        ComparisonOp::LtEq => matches!(order, Some(Ordering::Less | Ordering::Equal)),
        ComparisonOp::Gt => order == Some(Ordering::Greater),
        ComparisonOp::GtEq => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
    }
}

/// `CAST(value AS to)` for a value of type `from`; `None` is `NULL`.
pub(crate) fn cast(value: &Value, from: SqlType, to: SqlType) -> Result<Option<Value>, EvalError> {
    let value = match to {
        SqlType::Boolean => Value::Boolean(match value {
            Value::String(s) => java::parse_boolean(s).ok_or_else(|| {
                EvalError::job_fails(format!(
                    "CAST of '{s}' to BOOLEAN (org.apache.flink.table.api.TableException)"
                ))
            })?,
            other => as_i64(other, from) != 0,
        }),
        SqlType::TinyInt | SqlType::SmallInt | SqlType::Int | SqlType::BigInt => {
            Value::Integer(wrap(to_integer(value, from, to)?, to))
        }
        SqlType::Float => Value::Float(match value {
            Value::String(s) => parse_float(s, "FLOAT")?,
            other => as_f32(other, from),
        }),
        SqlType::Double => Value::Double(match value {
            Value::String(s) => parse_float(s, "DOUBLE")?,
            other => as_f64(other, from),
        }),
        SqlType::Decimal { precision, scale } => {
            let unscaled = match value {
                Value::Float(f) => decimal::from_f64(f64::from(*f), precision, scale)?,
                Value::Double(d) => decimal::from_f64(*d, precision, scale)?,
                Value::String(s) => Some(decimal::parse(s, precision, scale)?),
                other => {
                    let (unscaled, from_scale) = as_decimal(other, from);
                    decimal::rescale(unscaled, from_scale, precision, scale)
                }
            };
            return Ok(unscaled.map(Value::Decimal));
        }
        SqlType::Char(length) | SqlType::Varchar(length) => {
            let text = text(value, from)?;
            // Both lengths are at most 2^31 - 1. Flink cuts and pads in
            // characters (code points), not in the UTF-16 units that give a
            // literal its length: `CharVarCharTrimPadCastRule` compares
            // `BinaryStringData.numChars()` with the length and cuts with
            // `substring`, which both step over whole UTF-8 characters.
            let length = length as usize;
            let mut text: String = if text.chars().count() > length {
                text.chars().take(length).collect()
            } else {
                text
            };
            if matches!(to, SqlType::Char(_)) {
                text = format!("{text:<length$}");
            }
            Value::String(text)
        }
    };
    Ok(Some(value))
}

/// An integer of type `to` from a value of type `from`, before it is cut to
/// the width of `to`.
fn to_integer(value: &Value, from: SqlType, to: SqlType) -> Result<i64, EvalError> {
    Ok(match value {
        // Java casts a FLOAT or DOUBLE to BIGINT or INT with saturation, and
        // to SMALLINT or TINYINT through INT.
        Value::Float(_) | Value::Double(_) => {
            let x = as_f64(value, from);
            if to == SqlType::BigInt {
                x as i64
            } else {
                (x as i32).into()
            }
        }
        Value::String(s) => {
            let (min, max) = match to {
                SqlType::TinyInt => (i8::MIN.into(), i8::MAX.into()),
                SqlType::SmallInt => (i16::MIN.into(), i16::MAX.into()),
                SqlType::Int => (i32::MIN.into(), i32::MAX.into()),
                _ => (i64::MIN, i64::MAX),
            };
            java::parse_integer(s, min, max).ok_or_else(|| {
                EvalError::job_fails(format!(
                    "CAST of '{s}' to {to} (java.lang.NumberFormatException)"
                ))
            })?
        }
        other => as_i64(other, from),
    })
}

fn parse_float<T: std::str::FromStr>(text: &str, to: &str) -> Result<T, EvalError> {
    let invalid = || {
        EvalError::job_fails(format!(
            "CAST of '{text}' to {to} (java.lang.NumberFormatException)"
        ))
    };
    match java::float_text(text) {
        Ok(number) => number.parse().map_err(|_| invalid()),
        Err(java::NotANumber::Invalid) => Err(invalid()),
        Err(java::NotANumber::Hexadecimal) => Err(EvalError::not_supported(format!(
            "CAST of the hexadecimal number '{text}' to {to}"
        ))),
    }
}

/// The text of a value, as Java's `String.valueOf` gives it; BOOLEAN is
/// `TRUE` or `FALSE`.
///
/// # Errors
///
/// A FLOAT or DOUBLE whose Java 17 text may differ from racewater's.
fn text(value: &Value, data_type: SqlType) -> Result<String, EvalError> {
    Ok(match value {
        Value::Boolean(true) => "TRUE".to_owned(),
        Value::Boolean(false) => "FALSE".to_owned(),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => {
            java::float_to_string(*f).map_err(|why| java::unknown_text("the FLOAT", *f, why))?
        }
        Value::Double(d) => {
            java::double_to_string(*d).map_err(|why| java::unknown_text("the DOUBLE", *d, why))?
        }
        Value::Decimal(d) => java::decimal_to_plain_string(*d, scale(data_type)),
        Value::String(s) => s.clone(),
    })
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use racewater_sql::types::SqlType;

    use super::{
        Value, arithmetic, as_f64, as_i64, build, java_double_compare, negate, precision, read,
        scale,
    };
    use crate::rules::ArithmeticOp;

    // Binding never gives these operands; the kernels still answer.
    #[test]
    fn operands_binding_never_gives() {
        assert_eq!(as_i64(&Value::Float(2.7), SqlType::Float), 2);
        assert_eq!(as_i64(&Value::Double(-2.7), SqlType::Double), -2);
        assert_eq!(as_i64(&Value::String("1".to_owned()), SqlType::Char(1)), 0);
        assert!(as_f64(&Value::String("1".to_owned()), SqlType::Char(1)).is_nan());
        assert_eq!(
            negate(Value::Boolean(true), SqlType::Boolean),
            Value::Boolean(true)
        );
        assert_eq!(scale(SqlType::Int), 0);
        assert_eq!(precision(SqlType::Int), 0);
        let float = |op| {
            arithmetic(
                op,
                (&Value::Float(7.5), SqlType::Float),
                (&Value::Float(2.0), SqlType::Float),
                SqlType::Float,
            )
        };
        assert_eq!(float(ArithmeticOp::Modulo), Ok(Some(Value::Float(1.5))));
        assert_eq!(float(ArithmeticOp::Minus), Ok(Some(Value::Float(5.5))));
        assert_eq!(float(ArithmeticOp::Divide), Ok(Some(Value::Float(3.75))));
        let double = |op| {
            arithmetic(
                op,
                (&Value::Double(7.5), SqlType::Double),
                (&Value::Double(2.0), SqlType::Double),
                SqlType::Double,
            )
        };
        assert_eq!(double(ArithmeticOp::Modulo), Ok(Some(Value::Double(1.5))));
        assert_eq!(double(ArithmeticOp::Plus), Ok(Some(Value::Double(9.5))));
    }

    #[test]
    fn java_double_compare_orders_nan_and_zeros() {
        assert_eq!(java_double_compare(f64::NAN, f64::NAN), Ordering::Equal);
        assert_eq!(
            java_double_compare(f64::NAN, f64::INFINITY),
            Ordering::Greater
        );
        assert_eq!(java_double_compare(-0.0, 0.0), Ordering::Less);
        assert_eq!(java_double_compare(1.0, 2.0), Ordering::Less);
        assert_eq!(java_double_compare(2.0, 2.0), Ordering::Equal);
    }

    #[test]
    fn built_arrays_read_back() {
        let types = [
            (SqlType::Boolean, Value::Boolean(true)),
            (SqlType::TinyInt, Value::Integer(-1)),
            (SqlType::SmallInt, Value::Integer(300)),
            (SqlType::Int, Value::Integer(70_000)),
            (SqlType::BigInt, Value::Integer(i64::MIN)),
            (SqlType::Float, Value::Float(0.5)),
            (SqlType::Double, Value::Double(0.25)),
            (
                SqlType::Decimal {
                    precision: 38,
                    scale: 4,
                },
                Value::Decimal(-12_345),
            ),
            (SqlType::Char(2), Value::String("a ".to_owned())),
            (SqlType::Varchar(9), Value::String("abc".to_owned())),
        ];
        for (data_type, value) in types {
            let values = vec![Some(value), None];
            let array = build(data_type, &values);
            assert_eq!(*array.data_type(), data_type.arrow());
            assert_eq!(read(&array, data_type), values, "{data_type}");
        }
    }
}
