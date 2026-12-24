//! racewater's syntax tree: only the SQL that racewater supports, each node
//! with its span (ADR 0007).
//!
//! Names keep the case they were written in, and literals keep their text:
//! the catalog and the planner give them their meaning.

use crate::span::Span;

/// A statement racewater supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// `CREATE [TEMPORARY] TABLE`.
    CreateTable(CreateTable),
    /// `INSERT INTO ... SELECT`.
    Insert(Insert),
    /// `SET 'key' = 'value'`.
    Set(Set),
}

impl Statement {
    /// The whole statement, without the `;` that ends it.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::CreateTable(s) => s.span,
            Self::Insert(s) => s.span,
            Self::Set(s) => s.span,
        }
    }
}

/// A name, as written. A quoted name keeps its exact text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    /// The name without quotes.
    pub value: String,
    /// Whether it was quoted with backticks.
    pub quoted: bool,
    /// Where it is.
    pub span: Span,
}

/// A name with parts separated by dots, such as `catalog.db.table`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectName {
    /// The parts, from the outermost.
    pub parts: Vec<Ident>,
    /// The whole name.
    pub span: Span,
}

/// `CREATE [TEMPORARY] TABLE [IF NOT EXISTS] name (columns) WITH (options)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateTable {
    /// `TEMPORARY` was given.
    pub temporary: bool,
    /// `IF NOT EXISTS` was given.
    pub if_not_exists: bool,
    /// The table's name.
    pub name: ObjectName,
    /// The physical columns, in order.
    pub columns: Vec<ColumnDef>,
    /// The `WITH` options, in order.
    pub options: Vec<TableOption>,
    /// The whole statement.
    pub span: Span,
}

/// A physical column: `name type [NOT NULL]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDef {
    /// The column's name.
    pub name: Ident,
    /// Its type.
    pub data_type: DataType,
    /// `NOT NULL` was given.
    pub not_null: bool,
    /// The whole column definition.
    pub span: Span,
}

/// A `WITH` option: `'key' = 'value'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableOption {
    /// The key, without quotes.
    pub key: String,
    /// The value, without quotes.
    pub value: String,
    /// The whole option.
    pub span: Span,
}

/// A type as written, for the types v0.1.0 supports. Lengths and precisions
/// that were left out are `None`; the catalog applies Flink's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    /// `BOOLEAN`.
    Boolean,
    /// `TINYINT`.
    TinyInt,
    /// `SMALLINT`.
    SmallInt,
    /// `INT` or `INTEGER`.
    Int,
    /// `BIGINT`.
    BigInt,
    /// `FLOAT`.
    Float,
    /// `DOUBLE` or `DOUBLE PRECISION`.
    Double,
    /// `DECIMAL`, `DEC` or `NUMERIC`, with precision and scale.
    Decimal {
        /// The precision.
        precision: Option<u64>,
        /// The scale.
        scale: Option<u64>,
    },
    /// `CHAR(n)`.
    Char(Option<u64>),
    /// `VARCHAR(n)`.
    Varchar(Option<u64>),
    /// `STRING`.
    String,
}

/// `INSERT INTO table SELECT ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insert {
    /// The table written to.
    pub table: ObjectName,
    /// The query whose rows are written.
    pub query: Box<Select>,
    /// The whole statement.
    pub span: Span,
}

/// `SET 'key' = 'value'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    /// The key, without quotes.
    pub key: String,
    /// The value, without quotes.
    pub value: String,
    /// The whole statement.
    pub span: Span,
}

/// `SELECT items FROM table [WHERE condition]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Select {
    /// The select list.
    pub items: Vec<SelectItem>,
    /// The `FROM` table or subquery.
    pub from: TableRef,
    /// The `WHERE` condition.
    pub filter: Option<Expr>,
    /// The whole query.
    pub span: Span,
}

/// An item of the select list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectItem {
    /// `*`.
    Wildcard(Span),
    /// An expression, with `AS alias` if given.
    Expr {
        /// The expression.
        expr: Expr,
        /// The alias.
        alias: Option<Ident>,
    },
}

/// What a query reads from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableRef {
    /// A table, with `AS alias` if given.
    Table {
        /// The table's name.
        name: ObjectName,
        /// The alias.
        alias: Option<Ident>,
        /// The table reference.
        span: Span,
    },
    /// `(SELECT ...)`, with `AS alias` if given.
    Subquery {
        /// The query.
        query: Box<Select>,
        /// The alias.
        alias: Option<Ident>,
        /// The subquery with its parentheses and alias.
        span: Span,
    },
}

/// An expression. Parentheses leave no node: the tree's shape keeps the
/// grouping.
///
/// The span of each node covers all of its text, keywords and parentheses
/// included, but not parentheses written around the whole node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// A column, maybe qualified by a table: `price` or `o.price`.
    Column(ObjectName),
    /// A literal.
    Literal {
        /// The value.
        value: Literal,
        /// The literal.
        span: Span,
    },
    /// `NOT x`, `-x` or `+x`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        expr: Box<Expr>,
        /// The whole expression.
        span: Span,
    },
    /// `x op y`.
    Binary {
        /// The left operand.
        left: Box<Expr>,
        /// The operator.
        op: BinaryOp,
        /// The right operand.
        right: Box<Expr>,
        /// The whole expression.
        span: Span,
    },
    /// `x IS [NOT] NULL`.
    IsNull {
        /// The operand.
        expr: Box<Expr>,
        /// `IS NOT NULL`.
        negated: bool,
        /// The whole expression.
        span: Span,
    },
    /// `CAST(x AS type)`.
    Cast {
        /// The operand.
        expr: Box<Expr>,
        /// The target type.
        data_type: DataType,
        /// The whole expression.
        span: Span,
    },
    /// `TRY_CAST(x AS type)`: a `CAST` that gives `NULL` where the cast
    /// fails.
    TryCast {
        /// The operand.
        expr: Box<Expr>,
        /// The target type.
        data_type: DataType,
        /// The whole expression.
        span: Span,
    },
    /// A function call with plain arguments, such as `NULLIF(a, b)`.
    /// `CEIL(x)`, `CEILING(x)` and `FLOOR(x)` are calls too.
    Function {
        /// The function's name.
        name: Ident,
        /// The arguments, in order.
        args: Vec<Expr>,
        /// The whole call.
        span: Span,
    },
    /// `CASE [operand] WHEN ... THEN ... [ELSE ...] END`.
    ///
    /// With an operand (the simple form), each `WHEN` holds a value that
    /// the operand is compared with; without one (the searched form), each
    /// `WHEN` holds a condition.
    Case {
        /// The operand of the simple form.
        operand: Option<Box<Expr>>,
        /// The `WHEN` clauses, in order; at least one.
        whens: Vec<When>,
        /// The `ELSE` result.
        else_result: Option<Box<Expr>>,
        /// From `CASE` to `END`.
        span: Span,
    },
    /// `x [NOT] LIKE pattern [ESCAPE escape]`.
    Like {
        /// The string matched.
        expr: Box<Expr>,
        /// The pattern.
        pattern: Box<Expr>,
        /// The `ESCAPE` character.
        escape: Option<Box<Expr>>,
        /// `NOT LIKE`.
        negated: bool,
        /// The whole expression.
        span: Span,
    },
    /// `x [NOT] SIMILAR TO pattern [ESCAPE escape]`.
    SimilarTo {
        /// The string matched.
        expr: Box<Expr>,
        /// The pattern.
        pattern: Box<Expr>,
        /// The `ESCAPE` character.
        escape: Option<Box<Expr>>,
        /// `NOT SIMILAR TO`.
        negated: bool,
        /// The whole expression.
        span: Span,
    },
    /// `x [NOT] IN (a, b, ...)`, with a list of values.
    InList {
        /// The value looked for.
        expr: Box<Expr>,
        /// The values in the parentheses, in order; at least one.
        list: Vec<Expr>,
        /// `NOT IN`.
        negated: bool,
        /// From `x` to the closing parenthesis.
        span: Span,
    },
    /// `x [NOT] BETWEEN [ASYMMETRIC | SYMMETRIC] low AND high`.
    Between {
        /// The value checked.
        expr: Box<Expr>,
        /// The lower bound.
        low: Box<Expr>,
        /// The upper bound.
        high: Box<Expr>,
        /// `NOT BETWEEN`.
        negated: bool,
        /// `SYMMETRIC`: the bounds may come in either order. `ASYMMETRIC`
        /// is the default and is `false`, as when neither is written.
        symmetric: bool,
        /// The whole expression.
        span: Span,
    },
    /// `x IS [NOT] DISTINCT FROM y`.
    IsDistinctFrom {
        /// The left operand.
        left: Box<Expr>,
        /// The right operand.
        right: Box<Expr>,
        /// `IS NOT DISTINCT FROM`.
        negated: bool,
        /// The whole expression.
        span: Span,
    },
    /// `x IS [NOT] TRUE`, `x IS [NOT] FALSE` or `x IS [NOT] UNKNOWN`.
    IsTruth {
        /// The operand.
        expr: Box<Expr>,
        /// The truth value after `IS [NOT]`.
        value: Truth,
        /// `IS NOT`.
        negated: bool,
        /// The whole expression.
        span: Span,
    },
    /// `TRIM([BOTH | LEADING | TRAILING] [characters] FROM x)` or `TRIM(x)`.
    Trim {
        /// The side trimmed: `BOTH` when none is written.
        side: TrimSide,
        /// The characters trimmed; `None` when none are written, which
        /// trims spaces.
        characters: Option<Box<Expr>>,
        /// The string trimmed.
        expr: Box<Expr>,
        /// From `TRIM` to the closing parenthesis.
        span: Span,
    },
    /// `POSITION(needle IN haystack)`.
    Position {
        /// The string looked for.
        needle: Box<Expr>,
        /// The string looked in.
        haystack: Box<Expr>,
        /// From `POSITION` to the closing parenthesis.
        span: Span,
    },
    /// `SUBSTRING(x FROM start [FOR length])`, also written
    /// `SUBSTRING(x, start [, length])`.
    Substring {
        /// The string.
        expr: Box<Expr>,
        /// Where the part starts, from 1.
        start: Box<Expr>,
        /// How long the part is.
        length: Option<Box<Expr>>,
        /// From `SUBSTRING` to the closing parenthesis.
        span: Span,
    },
    /// `OVERLAY(x PLACING replacement FROM start [FOR length])`.
    Overlay {
        /// The string.
        expr: Box<Expr>,
        /// The string put in.
        replacement: Box<Expr>,
        /// Where the replaced part starts, from 1.
        start: Box<Expr>,
        /// How long the replaced part is.
        length: Option<Box<Expr>>,
        /// From `OVERLAY` to the closing parenthesis.
        span: Span,
    },
}

impl Expr {
    /// The whole expression.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Column(name) => name.span,
            Self::Literal { span, .. }
            | Self::Unary { span, .. }
            | Self::Binary { span, .. }
            | Self::IsNull { span, .. }
            | Self::Cast { span, .. }
            | Self::TryCast { span, .. }
            | Self::Function { span, .. }
            | Self::Case { span, .. }
            | Self::Like { span, .. }
            | Self::SimilarTo { span, .. }
            | Self::InList { span, .. }
            | Self::Between { span, .. }
            | Self::IsDistinctFrom { span, .. }
            | Self::IsTruth { span, .. }
            | Self::Trim { span, .. }
            | Self::Position { span, .. }
            | Self::Substring { span, .. }
            | Self::Overlay { span, .. } => *span,
        }
    }
}

/// A `WHEN ... THEN ...` clause of a [`Expr::Case`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct When {
    /// The value compared with the operand, or the condition.
    pub condition: Expr,
    /// The result when it matches.
    pub result: Expr,
    /// From `WHEN` to the end of the result.
    pub span: Span,
}

/// The truth value of an [`Expr::IsTruth`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truth {
    /// `TRUE`.
    True,
    /// `FALSE`.
    False,
    /// `UNKNOWN`: the BOOLEAN is `NULL`.
    Unknown,
}

/// The side an [`Expr::Trim`] trims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimSide {
    /// `BOTH`, the default.
    Both,
    /// `LEADING`.
    Leading,
    /// `TRAILING`.
    Trailing,
}

/// A literal, with its text for numbers and strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// `NULL`.
    Null,
    /// `TRUE` or `FALSE`.
    Boolean(bool),
    /// A number as written, such as `10`, `0.105` or `1e3`.
    Number(String),
    /// A string in single quotes, without the quotes.
    String(String),
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// `NOT`.
    Not,
    /// `-`.
    Minus,
    /// `+`.
    Plus,
}

/// A binary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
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
    /// `AND`.
    And,
    /// `OR`.
    Or,
    /// `||`, string concatenation.
    Concat,
}
