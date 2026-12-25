//! Flink's conditional functions and comparison forms: `CASE`, `IF`,
//! `COALESCE`, `IFNULL`, `GREATEST`, `LEAST`, `[NOT] IN`, `[NOT] BETWEEN`,
//! `IS [NOT] DISTINCT FROM`, `IS [NOT] TRUE | FALSE | UNKNOWN` and
//! `TRY_CAST`.
//!
//! # Result types
//!
//! Flink finds the common type of several values in two ways, and each
//! function uses one of them:
//!
//! - `CASE` and `IF` use Calcite's least restrictive type
//!   (`SqlTypeFactoryImpl.leastRestrictive`, Flink's copy).
//! - `COALESCE`, `IFNULL`, `GREATEST` and `LEAST` are Flink functions whose
//!   type is Flink's common type (`LogicalTypeMerging.findCommonType`).
//!
//! Both give the wider integer for two integers; for a DECIMAL and another
//! exact number, the DECIMAL that holds the whole digits and the scale of
//! both (an integer counts as `DECIMAL(3|5|10|19, 0)`), cut to 38 digits;
//! DOUBLE for a DECIMAL and a DOUBLE; FLOAT or DOUBLE for an integer and a
//! FLOAT or DOUBLE; for strings, `CHAR(n)` when all are `CHAR(n)` of one
//! length, else `VARCHAR` of the longest length. Where the two ways give a
//! type that depends on the order of the values: Calcite keeps the first
//! of FLOAT and DOUBLE, as it gives both a precision of 15, and racewater
//! does the same; Flink keeps FLOAT for DECIMAL then FLOAT, which racewater
//! does not follow yet. Values of
//! different kinds (a number and a string, say) are not supported: Flink
//! may find a type by a cast there, which is not checked.
//!
//! # What is computed
//!
//! As in Flink's generated code, `CASE` and `IF` compute a result only for
//! the rows that choose it, so an error in a branch a row does not take
//! does not fail the job. `COALESCE`, `IFNULL`, `GREATEST` and `LEAST` are
//! Flink functions that receive all their arguments computed, so an error
//! in any argument fails the job. Flink drops the arguments of `COALESCE`
//! after the first one that can never be `NULL`, which racewater cannot
//! tell, so an argument that fails on a row where an earlier one is not
//! `NULL` is not supported.
//!
//! `IN` and `BETWEEN` become the comparisons Calcite turns them into:
//! `x IN (a, b)` is `x = a OR x = b`, and `x BETWEEN a AND b` is
//! `x >= a AND x <= b`.

use std::cmp::Ordering;
use std::fmt;

use arrow_array::ArrayRef;
use racewater_sql::ast::{self, Expr, Ident, Literal, Truth, When};
use racewater_sql::types::{MAX_DECIMAL_PRECISION, SqlType};
use racewater_sql::{Error, Span};

use crate::error::{EvalError, EvalErrorKind};
use crate::eval;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind};
use crate::rules::{self, ComparisonOp};

#[cfg(test)]
mod tests;

/// The values of one column, `None` for `NULL`.
type Values = Vec<Option<Value>>;

/// A conditional function or comparison form, the part of
/// [`ExprKind::Conditional`].
///
/// Each part is already of the type the function takes it with; the result
/// is of the type of the [`TypedExpr`] that holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Conditional {
    /// `CASE WHEN c THEN r ... ELSE e END`: the result of the first
    /// condition that is TRUE, else `e`. A simple `CASE x WHEN v ...` has
    /// the conditions `x = v`, and no `ELSE` is `ELSE NULL`.
    Case {
        /// Each condition with its result, in order.
        whens: Vec<(TypedExpr, TypedExpr)>,
        /// The result when no condition is TRUE.
        else_result: Box<TypedExpr>,
    },
    /// `IF(c, a, b)`: `a` where `c` is TRUE, else `b`.
    If {
        /// The condition.
        condition: Box<TypedExpr>,
        /// The result where the condition is TRUE.
        then: Box<TypedExpr>,
        /// The result where the condition is FALSE or `NULL`.
        otherwise: Box<TypedExpr>,
    },
    /// `COALESCE(a, b, ...)`: the first argument that is not `NULL`.
    Coalesce(Vec<TypedExpr>),
    /// `IFNULL(a, b)`: `a`, or `b` where `a` is `NULL`.
    IfNull(Box<TypedExpr>, Box<TypedExpr>),
    /// `GREATEST(a, b, ...)`: the largest argument, or `NULL` if one is.
    Greatest(Vec<TypedExpr>),
    /// `LEAST(a, b, ...)`: the smallest argument, or `NULL` if one is.
    Least(Vec<TypedExpr>),
    /// `x IS [NOT] DISTINCT FROM y`: `x <> y`, where `NULL` equals `NULL`
    /// only; never `NULL`.
    IsDistinctFrom {
        /// The left operand.
        left: Box<TypedExpr>,
        /// The right operand.
        right: Box<TypedExpr>,
        /// `IS NOT DISTINCT FROM`.
        negated: bool,
    },
    /// `x IS [NOT] TRUE` or `x IS [NOT] FALSE`; never `NULL`.
    /// `x IS [NOT] UNKNOWN` is [`ExprKind::IsNull`].
    IsBoolean {
        /// The operand, a BOOLEAN.
        expr: Box<TypedExpr>,
        /// TRUE for `IS TRUE`, FALSE for `IS FALSE`.
        value: bool,
        /// `IS NOT`.
        negated: bool,
    },
    /// `TRY_CAST(x AS type)`, to the type of the expression: a `CAST` that
    /// gives `NULL` where Flink's cast throws.
    TryCast(Box<TypedExpr>),
}

impl Conditional {
    /// The expressions it computes from, in order.
    pub(crate) fn operands(&self) -> Vec<&TypedExpr> {
        match self {
            Self::Case { whens, else_result } => whens
                .iter()
                .flat_map(|(condition, result)| [condition, result])
                .chain([else_result.as_ref()])
                .collect(),
            Self::If {
                condition,
                then,
                otherwise,
            } => vec![condition, then, otherwise],
            Self::Coalesce(args) | Self::Greatest(args) | Self::Least(args) => {
                args.iter().collect()
            }
            Self::IfNull(left, right) | Self::IsDistinctFrom { left, right, .. } => {
                vec![left, right]
            }
            Self::IsBoolean { expr, .. } | Self::TryCast(expr) => vec![expr],
        }
    }
}

fn typed(conditional: Conditional, data_type: SqlType) -> TypedExpr {
    TypedExpr {
        kind: ExprKind::Conditional(conditional),
        data_type,
    }
}

fn boxed(expr: TypedExpr) -> Box<TypedExpr> {
    Box::new(expr)
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Which of Flink's two ways of finding a common type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Merge {
    /// Calcite's `leastRestrictive`, for `CASE` and `IF`.
    Calcite,
    /// Flink's `LogicalTypeMerging.findCommonType`, for `COALESCE`,
    /// `IFNULL`, `GREATEST` and `LEAST`.
    Flink,
}

fn is_integer(ty: SqlType) -> bool {
    rules::is_integer(ty)
}

fn is_decimal(ty: SqlType) -> bool {
    matches!(ty, SqlType::Decimal { .. })
}

fn is_approximate(ty: SqlType) -> bool {
    matches!(ty, SqlType::Float | SqlType::Double)
}

fn is_numeric(ty: SqlType) -> bool {
    is_integer(ty) || is_decimal(ty) || is_approximate(ty)
}

fn is_string(ty: SqlType) -> bool {
    matches!(ty, SqlType::Char(_) | SqlType::Varchar(_))
}

/// The precision and scale of an exact type, with an integer as the
/// DECIMAL that holds all its values.
fn decimal_parts(ty: SqlType) -> (u8, u8) {
    match ty {
        SqlType::TinyInt => (3, 0),
        SqlType::SmallInt => (5, 0),
        SqlType::Int => (10, 0),
        SqlType::Decimal { precision, scale } => (precision, scale),
        _ => (19, 0),
    }
}

/// The common type of `types`, as `merge` finds it. `what` names the
/// function in messages.
fn common_type(what: &str, types: &[SqlType], merge: Merge, span: Span) -> Result<SqlType, Error> {
    let mut result = types[0];
    for &ty in types {
        result = merge_two(what, result, ty, merge, span)?;
    }
    Ok(result)
}

fn merge_two(
    what: &str,
    result: SqlType,
    ty: SqlType,
    merge: Merge,
    span: Span,
) -> Result<SqlType, Error> {
    match (result, ty) {
        _ if result == ty => Ok(result),
        // Both ways: CHAR of one length stays CHAR (equal types, above),
        // anything else becomes VARCHAR of the longest length (Flink sets
        // `shouldConvertRaggedUnionTypesToVarying`).
        (SqlType::Char(a) | SqlType::Varchar(a), SqlType::Char(b) | SqlType::Varchar(b)) => {
            Ok(SqlType::Varchar(a.max(b)))
        }
        _ if is_numeric(result) && is_numeric(ty) => merge_numbers(what, result, ty, merge, span),
        _ => Err(Error::not_supported(
            span,
            format!(
                "{what} of {result} and {ty}: whether Flink finds a common type by a cast \
                 is not checked yet"
            ),
        )),
    }
}

fn merge_numbers(
    what: &str,
    result: SqlType,
    ty: SqlType,
    merge: Merge,
    span: Span,
) -> Result<SqlType, Error> {
    let quirk = |why: &str| {
        Err(Error::not_supported(
            span,
            format!("{what} of {result} and {ty}: {why}, which is not checked yet"),
        ))
    };
    match (is_approximate(result), is_approximate(ty)) {
        (false, false) if is_integer(result) && is_integer(ty) => {
            Ok(if decimal_parts(ty).0 > decimal_parts(result).0 {
                ty
            } else {
                result
            })
        }
        (false, false) => {
            let (p1, s1) = decimal_parts(result);
            let (p2, s2) = decimal_parts(ty);
            let whole = (p1 - s1).max(p2 - s2).min(MAX_DECIMAL_PRECISION);
            let scale = s1.max(s2).min(MAX_DECIMAL_PRECISION - whole);
            Ok(SqlType::Decimal {
                precision: whole + scale,
                scale,
            })
        }
        (true, false) => Ok(if is_decimal(ty) {
            SqlType::Double
        } else {
            result
        }),
        (false, true) => match merge {
            Merge::Calcite if is_decimal(result) => Ok(SqlType::Double),
            Merge::Flink if is_decimal(result) && ty == SqlType::Float => {
                quirk("Flink's common type is FLOAT here")
            }
            _ => Ok(ty),
        },
        // Calcite gives FLOAT and DOUBLE the same precision, so it keeps
        // the first: FLOAT then DOUBLE is FLOAT (Flink's recorded
        // `FLOAT + DOUBLE`, typed by the same rule, is FLOAT).
        (true, true) => Ok(match merge {
            Merge::Calcite => result,
            Merge::Flink => SqlType::Double,
        }),
    }
}

/// Checks that `condition` is a BOOLEAN.
fn boolean_condition(what: &str, condition: &TypedExpr, span: Span) -> Result<(), Error> {
    if condition.data_type == SqlType::Boolean {
        Ok(())
    } else {
        Err(Error::invalid(
            span,
            format!(
                "{what} takes a BOOLEAN condition, not {}",
                condition.data_type
            ),
        ))
    }
}

/// `left op right`, with the rules of the comparison operators.
fn comparison(
    op: ComparisonOp,
    left: &TypedExpr,
    right: &TypedExpr,
    span: Span,
) -> Result<TypedExpr, Error> {
    rules::comparison_type(op, left.data_type, right.data_type, span)?;
    Ok(TypedExpr {
        kind: ExprKind::Comparison {
            op,
            left: boxed(left.clone()),
            right: boxed(right.clone()),
        },
        data_type: SqlType::Boolean,
    })
}

fn logic(and: bool, left: TypedExpr, right: TypedExpr) -> TypedExpr {
    let (left, right) = (boxed(left), boxed(right));
    TypedExpr {
        kind: if and {
            ExprKind::And(left, right)
        } else {
            ExprKind::Or(left, right)
        },
        data_type: SqlType::Boolean,
    }
}

fn not(expr: TypedExpr) -> TypedExpr {
    TypedExpr {
        kind: ExprKind::Not(boxed(expr)),
        data_type: SqlType::Boolean,
    }
}

// ---------------------------------------------------------------------------
// Binding
// ---------------------------------------------------------------------------

/// `expr`, one of the forms here (`TRY_CAST`, `CASE`, `IN`, `BETWEEN`,
/// `IS [NOT] DISTINCT FROM`, `IS [NOT] TRUE | FALSE | UNKNOWN`); any other
/// expression is bound as usual.
pub(crate) fn bind_form(expr: &Expr, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    match expr {
        Expr::TryCast {
            expr,
            data_type,
            span,
        } => try_cast(expr, *data_type, *span, columns),
        Expr::Case {
            operand,
            whens,
            else_result,
            span,
        } => case(
            operand.as_deref(),
            whens,
            else_result.as_deref(),
            *span,
            columns,
        ),
        Expr::InList {
            expr,
            list,
            negated,
            span,
        } => in_list(expr, list, *negated, *span, columns),
        Expr::Between {
            expr,
            low,
            high,
            negated,
            symmetric,
            span,
        } => between(expr, low, high, *negated, *symmetric, *span, columns),
        Expr::IsDistinctFrom {
            left,
            right,
            negated,
            span,
        } => is_distinct_from(left, right, *negated, *span, columns),
        Expr::IsTruth {
            expr,
            value,
            negated,
            span,
        } => is_truth(expr, *value, *negated, *span, columns),
        other => bind(other, columns),
    }
}

/// `TRY_CAST(operand AS written)`: the rules of `CAST`.
fn try_cast(
    operand: &Expr,
    written: ast::DataType,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let to = SqlType::resolve(written, span)?;
    let operand = bind(operand, columns)?;
    rules::cast_type(operand.data_type, to, span)?;
    if operand.data_type == to {
        return Ok(operand);
    }
    Ok(typed(Conditional::TryCast(boxed(operand)), to))
}

/// A result of `CASE`: `None` for a `NULL` without a type, which takes the
/// type of the others.
fn case_result(expr: &Expr, columns: &dyn ColumnLookup) -> Result<Option<TypedExpr>, Error> {
    if let Expr::Literal {
        value: Literal::Null,
        ..
    } = expr
    {
        Ok(None)
    } else {
        bind(expr, columns).map(Some)
    }
}

/// `CASE [operand] WHEN ... THEN ... [ELSE ...] END`, typed as Calcite's
/// `SqlCaseOperator` does: the least restrictive type of the results.
fn case(
    operand: Option<&Expr>,
    whens: &[When],
    else_result: Option<&Expr>,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let operand = operand.map(|operand| bind(operand, columns)).transpose()?;
    let mut conditions = Vec::new();
    let mut results = Vec::new();
    for when in whens {
        let condition = bind(&when.condition, columns)?;
        // Calcite writes `CASE x WHEN v` as `CASE WHEN x = v`.
        let condition = if let Some(value) = &operand {
            comparison(ComparisonOp::Eq, value, &condition, when.span)?
        } else {
            boolean_condition("CASE WHEN", &condition, when.condition.span())?;
            condition
        };
        conditions.push(condition);
        results.push(case_result(&when.result, columns)?);
    }
    let else_result = match else_result {
        Some(expr) => case_result(expr, columns)?,
        None => None,
    };
    let types: Vec<SqlType> = results
        .iter()
        .chain([&else_result])
        .flatten()
        .map(|result| result.data_type)
        .collect();
    if types.is_empty() {
        return Err(Error::invalid(
            span,
            "CASE needs a THEN or ELSE result that is not NULL",
        ));
    }
    let data_type = common_type("CASE", &types, Merge::Calcite, span)?;
    let null = || TypedExpr {
        kind: ExprKind::Literal(None),
        data_type,
    };
    let whens = conditions
        .into_iter()
        .zip(results)
        .map(|(condition, result)| (condition, result.unwrap_or_else(null)))
        .collect();
    let else_result = boxed(else_result.unwrap_or_else(null));
    Ok(typed(Conditional::Case { whens, else_result }, data_type))
}

/// `x [NOT] IN (a, b, ...)`, as Calcite's `convertInToOr` writes it:
/// `x = a OR x = b ...`, under `NOT` for `NOT IN`.
///
/// Calcite casts each value to the type of `x` first, unless it has the
/// same type name. Where the cast keeps every value, the value is compared
/// as it is; the casts of an exact number to an integer and of a DOUBLE to
/// a FLOAT are made as `CAST` makes them (recorded: `i IN (1.5)` matches 1,
/// `CAST(i AS TINYINT) IN (257)` matches 1). Other casts are not followed.
fn in_list(
    value: &Expr,
    list: &[Expr],
    negated: bool,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let value = bind(value, columns)?;
    let items = list
        .iter()
        .map(|item| bind(item, columns))
        .collect::<Result<Vec<_>, _>>()?;
    let types: Vec<SqlType> = items.iter().map(|item| item.data_type).collect();
    if types.is_empty() {
        return Err(Error::invalid(span, "IN needs at least one value"));
    }
    // Calcite checks that the values have a common type.
    common_type("IN", &types, Merge::Calcite, span)?;
    let mut any: Option<TypedExpr> = None;
    for item in items {
        // The operands must be ones `=` takes before the cast too.
        let equals = comparison(ComparisonOp::Eq, &value, &item, span)?;
        let (from, to) = (item.data_type, value.data_type);
        let equals = if cast_keeps_values(from, to) {
            equals
        } else if (is_integer(to) && (is_integer(from) || is_decimal(from)))
            || (from == SqlType::Double && to == SqlType::Float)
        {
            let cast = TypedExpr {
                kind: ExprKind::Cast(boxed(item)),
                data_type: to,
            };
            comparison(ComparisonOp::Eq, &value, &cast, span)?
        } else {
            return Err(Error::not_supported(
                span,
                format!(
                    "{to} IN a list with a value of {from}: Flink first casts the value to \
                     {to}, which racewater does not follow yet"
                ),
            ));
        };
        any = Some(match any {
            Some(any) => logic(false, any, equals),
            None => equals,
        });
    }
    // The list is not empty, so `any` is a comparison.
    let any = any.unwrap_or(value);
    Ok(if negated { not(any) } else { any })
}

/// Whether Calcite's cast of an `IN` value of type `from` to the type `to`
/// of the value looked for gives a comparison with the same result as
/// without it: no cast (same type name, or a CHAR value for a VARCHAR), or
/// a cast that keeps every value.
fn cast_keeps_values(from: SqlType, to: SqlType) -> bool {
    let small_integer = matches!(from, SqlType::TinyInt | SqlType::SmallInt);
    std::mem::discriminant(&from) == std::mem::discriminant(&to)
        || matches!((from, to), (SqlType::Char(_), SqlType::Varchar(_)))
        || (is_integer(from) && is_integer(to) && decimal_parts(from).0 <= decimal_parts(to).0)
        || (to == SqlType::Double
            && (small_integer || matches!(from, SqlType::Int | SqlType::Float)))
        || (to == SqlType::Float && small_integer)
}

/// `x [NOT] BETWEEN [ASYMMETRIC | SYMMETRIC] low AND high`, as Calcite's
/// `convertBetween` writes it: `x >= low AND x <= high`, `OR`
/// `x >= high AND x <= low` for SYMMETRIC, under `NOT` for `NOT BETWEEN`.
fn between(
    value: &Expr,
    low: &Expr,
    high: &Expr,
    negated: bool,
    symmetric: bool,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let value = bind(value, columns)?;
    let low = bind(low, columns)?;
    let high = bind(high, columns)?;
    let within = |low: &TypedExpr, high: &TypedExpr| {
        Ok::<_, Error>(logic(
            true,
            comparison(ComparisonOp::GtEq, &value, low, span)?,
            comparison(ComparisonOp::LtEq, &value, high, span)?,
        ))
    };
    let mut result = within(&low, &high)?;
    if symmetric {
        result = logic(false, result, within(&high, &low)?);
    }
    Ok(if negated { not(result) } else { result })
}

/// `left IS [NOT] DISTINCT FROM right`: operands that `=` takes.
fn is_distinct_from(
    left: &Expr,
    right: &Expr,
    negated: bool,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let left = bind(left, columns)?;
    let right = bind(right, columns)?;
    rules::comparison_type(ComparisonOp::Eq, left.data_type, right.data_type, span)?;
    Ok(typed(
        Conditional::IsDistinctFrom {
            left: boxed(left),
            right: boxed(right),
            negated,
        },
        SqlType::Boolean,
    ))
}

/// `x IS [NOT] TRUE | FALSE | UNKNOWN`, of a BOOLEAN `x`. `IS UNKNOWN` is
/// `IS NULL`, as in Calcite.
fn is_truth(
    operand: &Expr,
    value: Truth,
    negated: bool,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    let operand = bind(operand, columns)?;
    let name = match value {
        Truth::True => "TRUE",
        Truth::False => "FALSE",
        Truth::Unknown => "UNKNOWN",
    };
    if operand.data_type != SqlType::Boolean {
        let not = if negated { " NOT" } else { "" };
        return Err(Error::invalid(
            span,
            format!(
                "IS{not} {name} takes a BOOLEAN operand, not {}",
                operand.data_type
            ),
        ));
    }
    let expr = boxed(operand);
    let kind = match value {
        Truth::Unknown => ExprKind::IsNull { expr, negated },
        _ => ExprKind::Conditional(Conditional::IsBoolean {
            expr,
            value: value == Truth::True,
            negated,
        }),
    };
    Ok(TypedExpr {
        kind,
        data_type: SqlType::Boolean,
    })
}

/// The call `name(args)`, if it is one of the functions here.
///
/// # Errors
///
/// The errors of binding the function; `TYPEOF` is not supported.
pub(crate) fn function(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    if name.quoted {
        return Ok(None);
    }
    let upper = name.value.to_ascii_uppercase();
    let at_least_one = |what: &str| -> Result<Vec<TypedExpr>, Error> {
        if args.is_empty() {
            Err(Error::invalid(
                span,
                format!("{what} takes at least 1 argument"),
            ))
        } else {
            args.iter().map(|arg| bind(arg, columns)).collect()
        }
    };
    let typed_expr = match upper.as_str() {
        "IF" => if_function(args, span, columns)?,
        "COALESCE" => {
            let args: Vec<TypedExpr> = at_least_one("COALESCE")?;
            let types: Vec<SqlType> = args.iter().map(|arg| arg.data_type).collect();
            let data_type = common_type("COALESCE", &types, Merge::Flink, span)?;
            typed(Conditional::Coalesce(args), data_type)
        }
        "IFNULL" => if_null(args, span, columns)?,
        "GREATEST" | "LEAST" => {
            let args: Vec<TypedExpr> = at_least_one(&upper)?;
            for arg in &args[1..] {
                rules::comparison_type(ComparisonOp::Eq, args[0].data_type, arg.data_type, span)?;
            }
            let types: Vec<SqlType> = args.iter().map(|arg| arg.data_type).collect();
            let data_type = common_type(&upper, &types, Merge::Flink, span)?;
            if upper == "GREATEST" {
                typed(Conditional::Greatest(args), data_type)
            } else {
                typed(Conditional::Least(args), data_type)
            }
        }
        "TYPEOF" => {
            return Err(Error::not_supported(
                span,
                "TYPEOF: its text says whether the type can hold NULL, which racewater \
                 does not track yet",
            ));
        }
        _ => return Ok(None),
    };
    Ok(Some(typed_expr))
}

fn argument_count(what: &str, args: &[Expr], count: usize, span: Span) -> Result<(), Error> {
    if args.len() == count {
        Ok(())
    } else {
        Err(Error::invalid(
            span,
            format!("{what} takes {count} arguments, not {}", args.len()),
        ))
    }
}

/// `IF(condition, a, b)`, as Flink's `FlinkSqlOperatorTable.IF`: a BOOLEAN
/// condition, then two numbers, two strings or two BOOLEANs; numbers and
/// strings get their least restrictive type.
fn if_function(args: &[Expr], span: Span, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    argument_count("IF", args, 3, span)?;
    let condition = bind(&args[0], columns)?;
    let then = bind(&args[1], columns)?;
    let otherwise = bind(&args[2], columns)?;
    boolean_condition("IF", &condition, span)?;
    let (a, b) = (then.data_type, otherwise.data_type);
    let data_type = if (is_numeric(a) && is_numeric(b)) || (is_string(a) && is_string(b)) {
        common_type("IF", &[a, b], Merge::Calcite, span)?
    } else if a == SqlType::Boolean && b == SqlType::Boolean {
        a
    } else {
        return Err(Error::invalid(
            span,
            format!(
                "IF takes two numbers, two strings or two BOOLEANs after the condition, \
                 not {a} and {b}"
            ),
        ));
    };
    Ok(typed(
        Conditional::If {
            condition: boxed(condition),
            then: boxed(then),
            otherwise: boxed(otherwise),
        },
        data_type,
    ))
}

/// `IFNULL(input, replacement)`. Flink's type is the input's when the
/// input can never be `NULL`, else the common type; racewater does not
/// know which, so only the case where both are the input's type is
/// supported.
fn if_null(args: &[Expr], span: Span, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    argument_count("IFNULL", args, 2, span)?;
    let input = bind(&args[0], columns)?;
    let replacement = bind(&args[1], columns)?;
    let (a, b) = (input.data_type, replacement.data_type);
    let data_type = common_type("IFNULL", &[a, b], Merge::Flink, span)?;
    if data_type != a {
        return Err(Error::not_supported(
            span,
            format!(
                "IFNULL of {a} and {b}: Flink's type is {a} or {data_type}, as the first \
                 argument can be NULL or not, which racewater does not track yet"
            ),
        ));
    }
    Ok(typed(
        Conditional::IfNull(boxed(input), boxed(replacement)),
        data_type,
    ))
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// The text of `conditional`, of type `data_type`, as a plan prints it.
pub(crate) fn fmt(
    conditional: &Conditional,
    data_type: SqlType,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    let not = |negated: bool| if negated { " NOT" } else { "" };
    match conditional {
        Conditional::Case { whens, else_result } => {
            f.write_str("CASE")?;
            for (condition, result) in whens {
                write!(f, " WHEN {condition} THEN {result}")?;
            }
            write!(f, " ELSE {else_result} END")
        }
        Conditional::If {
            condition,
            then,
            otherwise,
        } => write!(f, "IF({condition}, {then}, {otherwise})"),
        Conditional::Coalesce(args) => call(f, "COALESCE", args),
        Conditional::IfNull(input, replacement) => write!(f, "IFNULL({input}, {replacement})"),
        Conditional::Greatest(args) => call(f, "GREATEST", args),
        Conditional::Least(args) => call(f, "LEAST", args),
        Conditional::IsDistinctFrom {
            left,
            right,
            negated,
        } => write!(f, "({left} IS{} DISTINCT FROM {right})", not(*negated)),
        Conditional::IsBoolean {
            expr,
            value,
            negated,
        } => {
            let value = if *value { "TRUE" } else { "FALSE" };
            write!(f, "({expr} IS{} {value})", not(*negated))
        }
        Conditional::TryCast(expr) => write!(f, "TRY_CAST({expr} AS {data_type})"),
    }
}

fn call(f: &mut fmt::Formatter<'_>, name: &str, args: &[TypedExpr]) -> fmt::Result {
    write!(f, "{name}(")?;
    for (i, arg) in args.iter().enumerate() {
        let comma = if i == 0 { "" } else { ", " };
        write!(f, "{comma}{arg}")?;
    }
    f.write_str(")")
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

/// The values of `conditional`, of type `data_type`, for the rows where
/// `active` is true; the others are `NULL`.
pub(crate) fn compute(
    conditional: &Conditional,
    data_type: SqlType,
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Values, EvalError> {
    match conditional {
        Conditional::Case { whens, else_result } => choose(
            whens.iter().map(|(condition, result)| (condition, result)),
            else_result,
            data_type,
            columns,
            active,
        ),
        Conditional::If {
            condition,
            then,
            otherwise,
        } => choose(
            [(condition.as_ref(), then.as_ref())].into_iter(),
            otherwise,
            data_type,
            columns,
            active,
        ),
        Conditional::Coalesce(args) => coalesce(args, data_type, columns, active),
        Conditional::IfNull(input, replacement) => {
            let inputs = eval::compute(input, columns, active)?;
            let replacements = eval::compute(replacement, columns, active)?;
            each_active(
                active,
                inputs.into_iter().zip(replacements),
                |(a, b)| match a {
                    Some(a) => Ok(Some(a)),
                    None => convert(b, replacement.data_type, data_type),
                },
            )
        }
        Conditional::Greatest(args) => extreme(args, Ordering::Less, data_type, columns, active),
        Conditional::Least(args) => extreme(args, Ordering::Greater, data_type, columns, active),
        Conditional::IsDistinctFrom {
            left,
            right,
            negated,
        } => {
            let l = eval::compute(left, columns, active)?;
            let r = eval::compute(right, columns, active)?;
            each_active(active, l.into_iter().zip(r), |pair| {
                let distinct = match pair {
                    (Some(a), Some(b)) => {
                        eval::compare_equal((&a, left.data_type), (&b, right.data_type))
                            != Some(Ordering::Equal)
                    }
                    (None, None) => false,
                    _ => true,
                };
                Ok(Some(Value::Boolean(distinct != *negated)))
            })
        }
        Conditional::IsBoolean {
            expr,
            value,
            negated,
        } => {
            let values = eval::compute(expr, columns, active)?;
            each_active(active, values.into_iter(), |v| {
                let holds = v == Some(Value::Boolean(*value));
                Ok(Some(Value::Boolean(holds != *negated)))
            })
        }
        Conditional::TryCast(operand) => {
            let values = eval::compute(operand, columns, active)?;
            each_active(active, values.into_iter(), |v| {
                match convert(v, operand.data_type, data_type) {
                    // Flink catches what its cast throws.
                    Err(error) if error.kind() == EvalErrorKind::JobFails => Ok(None),
                    other => other,
                }
            })
        }
    }
}

/// `f` of each item for the active rows; `NULL` for the others.
fn each_active<T>(
    active: &[bool],
    items: impl Iterator<Item = T>,
    mut f: impl FnMut(T) -> Result<Option<Value>, EvalError>,
) -> Result<Values, EvalError> {
    active
        .iter()
        .zip(items)
        .map(|(&on, item)| if on { f(item) } else { Ok(None) })
        .collect()
}

/// `value` of type `from` as a value of type `to`, with Flink's casts.
fn convert(value: Option<Value>, from: SqlType, to: SqlType) -> Result<Option<Value>, EvalError> {
    match value {
        Some(value) if from != to => eval::cast(&value, from, to),
        other => Ok(other),
    }
}

/// `CASE WHEN ... ELSE otherwise END` of type `data_type`: each condition
/// is computed for the rows no earlier condition took, each result for the
/// rows its condition takes, and `otherwise` for the rows left.
fn choose<'a>(
    whens: impl Iterator<Item = (&'a TypedExpr, &'a TypedExpr)>,
    otherwise: &TypedExpr,
    data_type: SqlType,
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Values, EvalError> {
    let mut result = vec![None; active.len()];
    let mut open = active.to_vec();
    for (condition, value) in whens {
        let conditions = eval::compute(condition, columns, &open)?;
        let taken: Vec<bool> = open
            .iter()
            .zip(&conditions)
            .map(|(&on, c)| on && *c == Some(Value::Boolean(true)))
            .collect();
        fill(&mut result, value, &taken, data_type, columns)?;
        for (open, taken) in open.iter_mut().zip(&taken) {
            *open &= !taken;
        }
    }
    fill(&mut result, otherwise, &open, data_type, columns)?;
    Ok(result)
}

/// Computes `value` for the rows in `rows`, and puts it there in `result`,
/// as `data_type`.
fn fill(
    result: &mut [Option<Value>],
    value: &TypedExpr,
    rows: &[bool],
    data_type: SqlType,
    columns: &[ArrayRef],
) -> Result<(), EvalError> {
    let values = eval::compute(value, columns, rows)?;
    for ((slot, v), &on) in result.iter_mut().zip(values).zip(rows) {
        if on {
            *slot = convert(v, value.data_type, data_type)?;
        }
    }
    Ok(())
}

/// `COALESCE(args)` of type `data_type`.
///
/// Each argument is computed for the rows where every earlier one is
/// `NULL`, where an error fails the job as in Flink. It is also computed
/// for the other rows, as Flink does unless it dropped the argument while
/// planning; an error there is not supported.
fn coalesce(
    args: &[TypedExpr],
    data_type: SqlType,
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Values, EvalError> {
    let mut result = vec![None; active.len()];
    let mut open = active.to_vec();
    let mut decided = vec![false; active.len()];
    for arg in args {
        let values = eval::compute(arg, columns, &open)?;
        eval::compute(arg, columns, &decided).map_err(|error| {
            if error.kind() == EvalErrorKind::JobFails {
                EvalError::not_supported(format!(
                    "COALESCE with an argument that fails ({}) on a row where an earlier \
                     argument is not NULL: Flink drops the arguments after the first one \
                     that can never be NULL, which racewater does not track yet",
                    error.message()
                ))
            } else {
                error
            }
        })?;
        for (row, value) in values.into_iter().enumerate() {
            if open[row] && value.is_some() {
                result[row] = convert(value, arg.data_type, data_type)?;
                open[row] = false;
                decided[row] = true;
            }
        }
    }
    Ok(result)
}

/// `GREATEST(args)` (`replace_when` [`Ordering::Less`]) or `LEAST(args)`
/// ([`Ordering::Greater`]) of type `data_type`, as Flink's
/// `generateGreatestLeast`: every argument is computed, `NULL` if one is
/// `NULL`, and the values are compared in `data_type` with Java's
/// `compareTo` (NaN above everything, `-0.0` below `0.0`). Of equal values,
/// the first is kept.
fn extreme(
    args: &[TypedExpr],
    replace_when: Ordering,
    data_type: SqlType,
    columns: &[ArrayRef],
    active: &[bool],
) -> Result<Values, EvalError> {
    let values = args
        .iter()
        .map(|arg| eval::compute(arg, columns, active))
        .collect::<Result<Vec<_>, _>>()?;
    each_active(active, 0..active.len(), |row| {
        let mut best: Option<Value> = None;
        for (arg, column) in args.iter().zip(&values) {
            let value = convert(column[row].clone(), arg.data_type, data_type)?;
            let Some(value) = value else {
                return Ok(None);
            };
            best = match best {
                Some(best) if java_compare(&best, &value, data_type) != replace_when => Some(best),
                _ => Some(value),
            };
        }
        Ok(best)
    })
}

/// Java's `compareTo` of two values of type `data_type`.
fn java_compare(a: &Value, b: &Value, data_type: SqlType) -> Ordering {
    if is_approximate(data_type) {
        eval::java_double_compare(eval::as_f64(a, data_type), eval::as_f64(b, data_type))
    } else {
        eval::compare((a, data_type), (b, data_type)).unwrap_or(Ordering::Equal)
    }
}
