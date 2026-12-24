//! Typed expressions, and binding a syntax tree expression to one.
//!
//! [`bind`] resolves the columns of an [`ast::Expr`], gives each literal
//! its Flink type, and checks each operator with the rules of
//! [`crate::rules`]. The result, a [`TypedExpr`], has its type on every
//! node, and [`crate::evaluate`] computes it over a batch of rows.

use racewater_sql::ast::{self, BinaryOp, Expr, Literal, UnaryOp};
use racewater_sql::types::{MAX_DECIMAL_PRECISION, SqlType};
use racewater_sql::{Error, Span};

use crate::conditional::{self, Conditional};
use crate::hash::HashFunction;
use crate::math::MathFunction;
use crate::rules::{self, ArithmeticOp, ComparisonOp};
use crate::string::StringFunction;

/// A value of a literal.
///
/// Integers of every width are `Integer`, and a DECIMAL is its unscaled
/// value: the type of the expression gives the width and the scale.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A BOOLEAN.
    Boolean(bool),
    /// A TINYINT, SMALLINT, INT or BIGINT.
    Integer(i64),
    /// A FLOAT.
    Float(f32),
    /// A DOUBLE.
    Double(f64),
    /// A DECIMAL, unscaled: `1.25` in `DECIMAL(5, 2)` is `125`.
    Decimal(i128),
    /// A CHAR or VARCHAR, with its padding.
    String(String),
}

/// An expression with the type of each of its parts.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedExpr {
    /// What the expression computes.
    pub kind: ExprKind,
    /// The type of its result.
    pub data_type: SqlType,
}

/// What a [`TypedExpr`] computes.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// The column at this index of the input rows.
    Column(usize),
    /// A literal; `None` is `NULL`.
    Literal(Option<Value>),
    /// `-x`.
    Negate(Box<TypedExpr>),
    /// `NOT x`.
    Not(Box<TypedExpr>),
    /// `x + y`, `x - y`, `x * y`, `x / y` or `x % y`.
    Arithmetic {
        /// The operator.
        op: ArithmeticOp,
        /// The left operand.
        left: Box<TypedExpr>,
        /// The right operand.
        right: Box<TypedExpr>,
    },
    /// `x = y`, `x <> y`, `x < y`, `x <= y`, `x > y` or `x >= y`.
    Comparison {
        /// The operator.
        op: ComparisonOp,
        /// The left operand.
        left: Box<TypedExpr>,
        /// The right operand.
        right: Box<TypedExpr>,
    },
    /// `x AND y`.
    And(Box<TypedExpr>, Box<TypedExpr>),
    /// `x OR y`.
    Or(Box<TypedExpr>, Box<TypedExpr>),
    /// `x IS NULL`, or `x IS NOT NULL` when `negated`.
    IsNull {
        /// The operand.
        expr: Box<TypedExpr>,
        /// `IS NOT NULL`.
        negated: bool,
    },
    /// `CAST(x AS type)`, to the type of this expression.
    Cast(Box<TypedExpr>),
    /// `NULLIF(x, y)`: `x`, or `NULL` where `x = y` is TRUE. Calcite
    /// rewrites it to `CASE x WHEN y THEN NULL ELSE x END`, of the type of
    /// `x`.
    NullIf(Box<TypedExpr>, Box<TypedExpr>),
    /// A conditional function or comparison form, such as `CASE` or
    /// `COALESCE`.
    Conditional(Conditional),
    /// A hashing or encoding function, such as `MD5(s)` or `SHA2(s, 256)`.
    Hash {
        /// The function.
        function: HashFunction,
        /// The operands, in order.
        args: Vec<TypedExpr>,
    },
    /// A math function, such as `ABS(x)` or `ROUND(x, 2)`.
    Math {
        /// The function.
        function: MathFunction,
        /// The operands, in order.
        args: Vec<TypedExpr>,
    },
    /// A string function, such as `UPPER(s)` or `a || b`.
    String {
        /// The function.
        function: StringFunction,
        /// The operands, in order.
        args: Vec<TypedExpr>,
    },
}

impl TypedExpr {
    fn new(kind: ExprKind, data_type: SqlType) -> Self {
        Self { kind, data_type }
    }

    /// Whether the expression reads no column.
    pub(crate) fn is_constant(&self) -> bool {
        self.column_refs().next().is_none()
    }

    /// Each column the expression reads, as its index in the input rows and
    /// the type the expression gives it, from left to right as written. A
    /// column read twice comes twice.
    ///
    /// A plan checks with it that the input has each column, with that
    /// type.
    pub fn column_refs(&self) -> impl Iterator<Item = (usize, SqlType)> + '_ {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            while let Some(expr) = stack.pop() {
                if let ExprKind::Column(index) = expr.kind {
                    return Some((index, expr.data_type));
                }
                stack.extend(expr.operands().into_iter().rev());
            }
            None
        })
    }

    /// The expressions this one computes from, in order.
    fn operands(&self) -> Vec<&TypedExpr> {
        match &self.kind {
            ExprKind::Column(_) | ExprKind::Literal(_) => Vec::new(),
            ExprKind::Negate(e)
            | ExprKind::Not(e)
            | ExprKind::Cast(e)
            | ExprKind::IsNull { expr: e, .. } => vec![e],
            ExprKind::Arithmetic { left, right, .. }
            | ExprKind::Comparison { left, right, .. }
            | ExprKind::And(left, right)
            | ExprKind::Or(left, right)
            | ExprKind::NullIf(left, right) => vec![left, right],
            ExprKind::Conditional(conditional) => conditional.operands(),
            ExprKind::Hash { args, .. }
            | ExprKind::Math { args, .. }
            | ExprKind::String { args, .. } => args.iter().collect(),
        }
    }
}

/// Where the columns an expression names are.
pub trait ColumnLookup {
    /// The index and type of the column `name`.
    ///
    /// # Errors
    ///
    /// A name that names no column, or more than one.
    fn lookup(&self, name: &ast::ObjectName) -> Result<(usize, SqlType), Error>;

    /// Whether the column at `index` comes straight from a column of a
    /// source table, so that Flink cannot fold it to a constant while
    /// planning. A subquery's column that is a constant, such as `1 AS n`
    /// in `(SELECT 1 AS n ...)`, is not: Flink merges the projections and
    /// sees a literal there. Rules that differ between a literal and a
    /// column, such as the length of `SHA2`, need this.
    fn is_source_column(&self, index: usize) -> bool;
}

/// The columns of one input, such as a table or a subquery, in order, with
/// the name the input may be qualified with.
///
/// Names are compared exactly, as Flink does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Columns {
    qualifier: Option<String>,
    entries: Vec<(String, SqlType)>,
    source: Vec<bool>,
}

impl Columns {
    /// The columns, as `(name, type)`, with no qualifier. No column is
    /// marked as a source column; see [`Columns::with_source_columns`].
    #[must_use]
    pub fn new(columns: Vec<(String, SqlType)>) -> Self {
        Self {
            qualifier: None,
            entries: columns,
            source: Vec::new(),
        }
    }

    /// The same columns, where the column at index `i` comes straight from
    /// a column of a source table when `source[i]` is true (see
    /// [`ColumnLookup::is_source_column`]). A column with no entry is not.
    ///
    /// The planner marks every column of a source table, and a subquery's
    /// column only when its expression is just a column that is marked in
    /// the subquery's own input. A column it does not mark is taken as one
    /// Flink may fold to a constant, which is the safe side.
    #[must_use]
    pub fn with_source_columns(mut self, source: Vec<bool>) -> Self {
        self.source = source;
        self
    }

    /// The same columns, which `qualifier.column` also names.
    #[must_use]
    pub fn with_qualifier(mut self, qualifier: impl Into<String>) -> Self {
        self.qualifier = Some(qualifier.into());
        self
    }
}

impl ColumnLookup for Columns {
    fn lookup(&self, name: &ast::ObjectName) -> Result<(usize, SqlType), Error> {
        let column = match name.parts.as_slice() {
            [column] => column,
            [table, column] => {
                if self.qualifier.as_deref() != Some(table.value.as_str()) {
                    return Err(Error::invalid(
                        name.span,
                        format!("no table or alias is named `{}`", table.value),
                    ));
                }
                column
            }
            _ => {
                return Err(Error::not_supported(
                    name.span,
                    "a column name of more than two parts",
                ));
            }
        };
        let mut found = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, (n, _))| *n == column.value);
        match (found.next(), found.next()) {
            (Some((index, (_, data_type))), None) => Ok((index, *data_type)),
            (None, _) => Err(Error::invalid(
                name.span,
                format!("no column is named `{}`", column.value),
            )),
            (Some(_), Some(_)) => Err(Error::invalid(
                name.span,
                format!("more than one column is named `{}`", column.value),
            )),
        }
    }

    fn is_source_column(&self, index: usize) -> bool {
        self.source.get(index).copied().unwrap_or(false)
    }
}

/// The typed expression of `expr`, with its columns found in `columns`.
///
/// # Errors
///
/// A column that does not exist, operands that Flink rejects, and every
/// part whose Flink behaviour racewater does not follow yet, such as a
/// call of a function racewater does not have, the special syntax of the
/// other built-in functions (`LIKE`, `SIMILAR TO` and the like),
/// `NULL` outside `CAST(NULL AS type)`, or a constant
/// expression that fails when computed (Flink computes those while
/// planning).
pub fn bind(expr: &Expr, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    let typed = match expr {
        Expr::Column(name) => {
            let (index, data_type) = columns.lookup(name)?;
            TypedExpr::new(ExprKind::Column(index), data_type)
        }
        Expr::Literal { value, span } => literal(value, *span)?,
        Expr::Unary { op, expr, span } => unary(*op, expr, *span, columns)?,
        Expr::Binary {
            left,
            op,
            right,
            span,
        } => binary(*op, bind(left, columns)?, bind(right, columns)?, *span)?,
        Expr::IsNull { expr, negated, .. } => TypedExpr::new(
            ExprKind::IsNull {
                expr: Box::new(bind(expr, columns)?),
                negated: *negated,
            },
            SqlType::Boolean,
        ),
        Expr::Cast {
            expr,
            data_type,
            span,
        } => {
            let to = SqlType::resolve(*data_type, *span)?;
            if let Expr::Literal {
                value: Literal::Null,
                ..
            } = expr.as_ref()
            {
                TypedExpr::new(ExprKind::Literal(None), to)
            } else {
                let operand = bind(expr, columns)?;
                rules::cast_type(operand.data_type, to, *span)?;
                if operand.data_type == to {
                    operand
                } else {
                    TypedExpr::new(ExprKind::Cast(Box::new(operand)), to)
                }
            }
        }
        Expr::Function { name, args, span } => {
            if !name.quoted && name.value.eq_ignore_ascii_case("NULLIF") {
                nullif(args, *span, columns)?
            } else if let Some(typed) = conditional::function(name, args, *span, columns)? {
                typed
            } else if let Some(typed) = crate::hash::bind(name, args, *span, columns)? {
                typed
            } else if let Some(typed) = crate::math::bind(name, args, *span, columns)? {
                typed
            } else if let Some(typed) = crate::string::bind_function(name, args, *span, columns)? {
                typed
            } else {
                return Err(Error::not_supported(
                    *span,
                    format!("the function {}", name.value),
                ));
            }
        }
        form @ (Expr::TryCast { .. }
        | Expr::Case { .. }
        | Expr::InList { .. }
        | Expr::Between { .. }
        | Expr::IsDistinctFrom { .. }
        | Expr::IsTruth { .. }) => conditional::bind_form(form, columns)?,
        // Each form below is not supported until its function family
        // lands; each family replaces its own arm.
        Expr::Like { span, .. } => return not_yet(*span, "LIKE"),
        Expr::SimilarTo { span, .. } => return not_yet(*span, "SIMILAR TO"),
        Expr::Trim { .. }
        | Expr::Position { .. }
        | Expr::Substring { .. }
        | Expr::Overlay { .. } => crate::string::bind_syntax(expr, columns)?,
    };
    check_constant(typed, expr.span())
}

/// `what` at `span` is not supported yet.
fn not_yet(span: Span, what: &str) -> Result<TypedExpr, Error> {
    Err(Error::not_supported(span, what))
}

/// Flink computes a constant expression while planning. When computing it
/// fails, what Flink does is not checked yet, so such an expression is not
/// supported.
fn check_constant(typed: TypedExpr, span: Span) -> Result<TypedExpr, Error> {
    let leaf = matches!(typed.kind, ExprKind::Column(_) | ExprKind::Literal(_));
    if !leaf
        && typed.is_constant()
        && let Err(error) = crate::eval::evaluate_rows(&typed, &[], 1)
    {
        return Err(Error::not_supported(
            span,
            format!(
                "a constant expression that fails ({}): Flink computes it while \
                 planning, and what it does then is not checked yet",
                error.message()
            ),
        ));
    }
    Ok(typed)
}

/// `NULLIF(a, b)`, as Flink takes it from Calcite: two operands that `=`
/// takes, and the type of `a`.
fn nullif(args: &[Expr], span: Span, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    let [value, other] = args else {
        return Err(Error::invalid(
            span,
            format!("NULLIF takes 2 arguments, not {}", args.len()),
        ));
    };
    let value = bind(value, columns)?;
    let other = bind(other, columns)?;
    rules::comparison_type(ComparisonOp::Eq, value.data_type, other.data_type, span)?;
    let data_type = value.data_type;
    Ok(TypedExpr::new(
        ExprKind::NullIf(Box::new(value), Box::new(other)),
        data_type,
    ))
}

fn unary(
    op: UnaryOp,
    operand: &Expr,
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<TypedExpr, Error> {
    match op {
        UnaryOp::Not => {
            let operand = bind(operand, columns)?;
            rules::boolean_operand("NOT", operand.data_type, span)?;
            Ok(TypedExpr::new(
                ExprKind::Not(Box::new(operand)),
                SqlType::Boolean,
            ))
        }
        UnaryOp::Minus => {
            let literal = matches!(operand, Expr::Literal { .. });
            let operand = bind(operand, columns)?;
            if literal && operand.kind == ExprKind::Literal(Some(Value::Integer(1 << 31))) {
                return Err(Error::not_supported(
                    span,
                    "-2147483648: whether Flink types it as INT or BIGINT is not checked yet",
                ));
            }
            let data_type = rules::negate_type(operand.data_type, span)?;
            Ok(TypedExpr::new(
                ExprKind::Negate(Box::new(operand)),
                data_type,
            ))
        }
        UnaryOp::Plus => Err(Error::not_supported(span, "unary +")),
    }
}

fn binary(op: BinaryOp, left: TypedExpr, right: TypedExpr, span: Span) -> Result<TypedExpr, Error> {
    let arithmetic = |op| {
        let data_type = rules::arithmetic_type(op, left.data_type, right.data_type, span)?;
        Ok::<_, Error>((op, data_type))
    };
    let comparison = |op| {
        rules::comparison_type(op, left.data_type, right.data_type, span)?;
        Ok::<_, Error>(op)
    };
    let kind = match op {
        BinaryOp::Plus => arithmetic(ArithmeticOp::Plus)?,
        BinaryOp::Minus => arithmetic(ArithmeticOp::Minus)?,
        BinaryOp::Multiply => arithmetic(ArithmeticOp::Multiply)?,
        BinaryOp::Divide => arithmetic(ArithmeticOp::Divide)?,
        BinaryOp::Modulo => arithmetic(ArithmeticOp::Modulo)?,
        BinaryOp::Eq
        | BinaryOp::NotEq
        | BinaryOp::Lt
        | BinaryOp::LtEq
        | BinaryOp::Gt
        | BinaryOp::GtEq => {
            let op = comparison(match op {
                BinaryOp::Eq => ComparisonOp::Eq,
                BinaryOp::NotEq => ComparisonOp::NotEq,
                BinaryOp::Lt => ComparisonOp::Lt,
                BinaryOp::LtEq => ComparisonOp::LtEq,
                BinaryOp::Gt => ComparisonOp::Gt,
                _ => ComparisonOp::GtEq,
            })?;
            let kind = ExprKind::Comparison {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
            return Ok(TypedExpr::new(kind, SqlType::Boolean));
        }
        BinaryOp::Concat => return crate::string::concat_operator(left, right, span),
        BinaryOp::And | BinaryOp::Or => {
            let name = if op == BinaryOp::And { "AND" } else { "OR" };
            rules::boolean_operand(name, left.data_type, span)?;
            rules::boolean_operand(name, right.data_type, span)?;
            let (left, right) = (Box::new(left), Box::new(right));
            let kind = if op == BinaryOp::And {
                ExprKind::And(left, right)
            } else {
                ExprKind::Or(left, right)
            };
            return Ok(TypedExpr::new(kind, SqlType::Boolean));
        }
    };
    let (op, data_type) = kind;
    Ok(TypedExpr::new(
        ExprKind::Arithmetic {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        data_type,
    ))
}

/// A literal with its Flink type: `TRUE` is BOOLEAN, `'abc'` is `CHAR(3)`,
/// and numbers as [`number`] says.
///
/// The length of a string literal is its length as a Java `String`, in
/// UTF-16 code units: Calcite types it in `SqlLiteral.createSqlType` as
/// `CHAR(string.getValue().length())`, where `getValue()` is the `String`
/// of the literal's `NlsString`. So a character outside the Basic
/// Multilingual Plane counts twice: U+1F600 followed by `a` is `CHAR(3)`.
fn literal(value: &Literal, span: Span) -> Result<TypedExpr, Error> {
    match value {
        Literal::Null => Err(Error::not_supported(
            span,
            "NULL without a type: write CAST(NULL AS type)",
        )),
        Literal::Boolean(b) => Ok(TypedExpr::new(
            ExprKind::Literal(Some(Value::Boolean(*b))),
            SqlType::Boolean,
        )),
        Literal::String(s) if s.is_empty() => Err(Error::not_supported(
            span,
            "the empty string '': Flink gives it a type of length 0",
        )),
        Literal::String(s) => Ok(TypedExpr::new(
            ExprKind::Literal(Some(Value::String(s.clone()))),
            SqlType::Char(u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX)),
        )),
        Literal::Number(text) => number(text, span),
    }
}

/// A number with its Flink type, as Calcite types it:
///
/// - `12`: INT, or BIGINT if it does not fit an INT.
/// - `1.25`: `DECIMAL(p, s)`, with `s` the digits after the point and `p`
///   all the digits written, so `0.105` is `DECIMAL(4, 3)`. `1.` is an
///   integer.
/// - `1e3`, `1.5E-2`: DOUBLE.
fn number(text: &str, span: Span) -> Result<TypedExpr, Error> {
    let literal = |value, data_type| Ok(TypedExpr::new(ExprKind::Literal(Some(value)), data_type));
    let not_supported = |why: &str| {
        Err(Error::not_supported(
            span,
            format!("the number {text}: {why}"),
        ))
    };
    if text.contains(['e', 'E']) {
        return match text.parse::<f64>() {
            Ok(value) if value.is_finite() => literal(Value::Double(value), SqlType::Double),
            Ok(_) => not_supported("it is beyond DOUBLE"),
            Err(_) => not_supported("it is not a number racewater reads"),
        };
    }
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = format!("{whole}{fraction}");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return not_supported("it is not a number racewater reads");
    }
    if fraction.is_empty() {
        let Ok(value) = whole.parse::<i64>() else {
            return not_supported(
                "it is beyond BIGINT, and what Flink does then is not checked yet",
            );
        };
        let data_type = if i32::try_from(value).is_ok() {
            SqlType::Int
        } else {
            SqlType::BigInt
        };
        return literal(Value::Integer(value), data_type);
    }
    // The text is ASCII, so its length counts the digits and the point.
    let precision = u8::try_from(text.len() - 1).unwrap_or(u8::MAX);
    if precision > MAX_DECIMAL_PRECISION {
        return not_supported("it has more than 38 digits");
    }
    let scale = u8::try_from(fraction.len()).unwrap_or(u8::MAX);
    // At most 38 digits, which always fit.
    let unscaled = digits.parse::<i128>().unwrap_or_default();
    literal(
        Value::Decimal(unscaled),
        SqlType::Decimal { precision, scale },
    )
}

#[cfg(test)]
mod tests {
    use racewater_sql::types::SqlType;
    use racewater_sql::{ErrorKind, Location, Span};

    use super::{ExprKind, Value, number};

    fn span() -> Span {
        Span::new(Location::new(1, 1), Location::new(1, 4))
    }

    #[test]
    fn numbers_take_calcites_types() {
        let typed = |text| number(text, span()).unwrap();
        assert_eq!(typed("1.").data_type, SqlType::Int);
        assert_eq!(typed("1.").kind, ExprKind::Literal(Some(Value::Integer(1))));
        assert_eq!(
            typed(".5").data_type,
            SqlType::Decimal {
                precision: 1,
                scale: 1
            }
        );
        assert_eq!(
            typed("00.50").data_type,
            SqlType::Decimal {
                precision: 4,
                scale: 2
            }
        );
        assert_eq!(
            typed("00.50").kind,
            ExprKind::Literal(Some(Value::Decimal(50)))
        );
        assert_eq!(
            typed("1.5E-2").kind,
            ExprKind::Literal(Some(Value::Double(0.015)))
        );
        assert_eq!(typed("9223372036854775807").data_type, SqlType::BigInt);
        assert_eq!(typed("2147483647").data_type, SqlType::Int);
    }

    #[test]
    fn text_that_is_not_a_number_is_not_supported() {
        for text in ["abc", "1e3e", "0x1F", "1.2.3", ".", "-1"] {
            let error = number(text, span()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotSupported, "{text}");
            assert!(error.message().starts_with(&format!("the number {text}: ")));
        }
    }
}
