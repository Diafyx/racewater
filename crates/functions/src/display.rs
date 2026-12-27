//! The text of a typed expression, as a plan prints it.

use std::fmt;

use racewater_sql::types::SqlType;

use crate::expr::{ExprKind, TypedExpr, Value};

/// The expression in one line: `$i` for column `i` of the input, every
/// operator in parentheses, as in `(($0 + 1) > 10)`, `CAST(x AS T)`,
/// `NULLIF(a, b)`, `ROUND(a, b)` and the other math functions, the string
/// functions (as in `UPPER($0)`, `($0 || 'x')` and `TRIM(BOTH FROM $0)`), and
/// `CAST(NULL AS T)` for a `NULL` literal. A string is
/// in single quotes, with `''` for a quote; a DECIMAL has its scale.
impl fmt::Display for TypedExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ExprKind::Column(index) => write!(f, "${index}"),
            ExprKind::Literal(None) => write!(f, "CAST(NULL AS {})", self.data_type),
            ExprKind::Literal(Some(value)) => literal(f, value, self.data_type),
            ExprKind::Negate(e) => write!(f, "(-{e})"),
            ExprKind::Not(e) => write!(f, "(NOT {e})"),
            ExprKind::Arithmetic { op, left, right } => write!(f, "({left} {op} {right})"),
            ExprKind::Comparison { op, left, right } => write!(f, "({left} {op} {right})"),
            ExprKind::And(left, right) => write!(f, "({left} AND {right})"),
            ExprKind::Or(left, right) => write!(f, "({left} OR {right})"),
            ExprKind::IsNull { expr, negated } => {
                let not = if *negated { " NOT" } else { "" };
                write!(f, "({expr} IS{not} NULL)")
            }
            ExprKind::Cast(e) => write!(f, "CAST({e} AS {})", self.data_type),
            ExprKind::NullIf(left, right) => write!(f, "NULLIF({left}, {right})"),
            ExprKind::Conditional(conditional) => {
                crate::conditional::fmt(conditional, self.data_type, f)
            }
            ExprKind::Hash { function, args } => crate::hash::write_call(f, *function, args),
            ExprKind::Math { function, args } => crate::math::write_call(f, *function, args),
            ExprKind::String { function, args } => crate::string::write_call(f, *function, args),
        }
    }
}

fn literal(f: &mut fmt::Formatter<'_>, value: &Value, ty: SqlType) -> fmt::Result {
    match value {
        Value::Boolean(true) => f.write_str("TRUE"),
        Value::Boolean(false) => f.write_str("FALSE"),
        Value::Integer(v) => write!(f, "{v}"),
        Value::Float(v) => write!(f, "{v:?}"),
        Value::Double(v) => write!(f, "{v:?}"),
        Value::Decimal(unscaled) => {
            let scale = match ty {
                SqlType::Decimal { scale, .. } => usize::from(scale),
                _ => 0,
            };
            let digits = format!("{:0>width$}", unscaled.unsigned_abs(), width = scale + 1);
            let (whole, fraction) = digits.split_at(digits.len() - scale);
            let sign = if *unscaled < 0 { "-" } else { "" };
            let point = if scale > 0 { "." } else { "" };
            write!(f, "{sign}{whole}{point}{fraction}")
        }
        Value::String(s) => write!(f, "'{}'", s.replace('\'', "''")),
    }
}
