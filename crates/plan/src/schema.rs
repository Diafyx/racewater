//! The rows on an edge: their columns, with Flink's types, and their kind.

use std::fmt;

use arrow_schema::{DataType as ArrowType, Field, Schema};
use racewater_sql::types::SqlType;

/// The name of the column that holds the [`RowKind`] of each row of a
/// batch. It is the last column of every batch.
///
/// No column of a [`RowSchema`] in a plan may have this name; the
/// [`PlanBuilder`](crate::PlanBuilder) rejects one that does.
pub const ROW_KIND_COLUMN: &str = "$row_kind";

/// The kind of a row in a changelog, as Flink's `RowKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RowKind {
    /// `+I`: a new row.
    Insert,
    /// `-U`: the old content of an updated row.
    UpdateBefore,
    /// `+U`: the new content of an updated row.
    UpdateAfter,
    /// `-D`: a removed row.
    Delete,
}

impl RowKind {
    /// Every kind, in the order of their byte values.
    pub const ALL: [Self; 4] = [
        Self::Insert,
        Self::UpdateBefore,
        Self::UpdateAfter,
        Self::Delete,
    ];

    /// The byte value Flink gives the kind, which the row kind column holds:
    /// 0 to 3.
    #[must_use]
    pub const fn to_byte(self) -> i8 {
        match self {
            Self::Insert => 0,
            Self::UpdateBefore => 1,
            Self::UpdateAfter => 2,
            Self::Delete => 3,
        }
    }

    /// The kind of the byte value `byte`, if it is one.
    #[must_use]
    pub const fn from_byte(byte: i8) -> Option<Self> {
        match byte {
            0 => Some(Self::Insert),
            1 => Some(Self::UpdateBefore),
            2 => Some(Self::UpdateAfter),
            3 => Some(Self::Delete),
            _ => None,
        }
    }

    /// The short string Flink prints for the kind: `+I`, `-U`, `+U` or `-D`.
    #[must_use]
    pub const fn short_string(self) -> &'static str {
        match self {
            Self::Insert => "+I",
            Self::UpdateBefore => "-U",
            Self::UpdateAfter => "+U",
            Self::Delete => "-D",
        }
    }
}

/// The short string, as [`RowKind::short_string`].
impl fmt::Display for RowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short_string())
    }
}

/// A column of the rows on an edge, or of a table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Column {
    /// The name.
    pub name: String,
    /// The Flink type.
    pub ty: SqlType,
    /// Whether the column can hold `NULL`.
    pub nullable: bool,
}

impl Column {
    /// A column named `name`, of type `ty`, that can hold `NULL` when
    /// `nullable`.
    #[must_use]
    pub fn new(name: impl Into<String>, ty: SqlType, nullable: bool) -> Self {
        Self {
            name: name.into(),
            ty,
            nullable,
        }
    }
}

/// The name and type, with `NOT NULL` when the column cannot hold `NULL`:
/// `id INT NOT NULL`.
impl fmt::Display for Column {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name, self.ty)?;
        if !self.nullable {
            f.write_str(" NOT NULL")?;
        }
        Ok(())
    }
}

/// The columns of a row, in order, with Flink's types.
///
/// Flink's types say more than Arrow's: CHAR and VARCHAR are both Arrow
/// `Utf8`, for example, and the print sink prints them differently. The
/// row kind column is not one of these columns; [`RowSchema::arrow`] adds
/// it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RowSchema {
    /// The columns, in order.
    pub columns: Vec<Column>,
}

impl RowSchema {
    /// A schema with `columns`, in order.
    #[must_use]
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns }
    }

    /// The Arrow schema of a batch of these rows: one field per column, in
    /// order, then the row kind column, [`ROW_KIND_COLUMN`], a non-null
    /// `Int8` that holds [`RowKind::to_byte`].
    ///
    /// The row kind column is last, so column `i` of the schema is column
    /// `i` of the batch, as the expressions of the plan number them.
    #[must_use]
    pub fn arrow(&self) -> Schema {
        Schema::new(
            self.columns
                .iter()
                .map(|c| Field::new(&c.name, c.ty.arrow(), c.nullable))
                .chain([Field::new(ROW_KIND_COLUMN, ArrowType::Int8, false)])
                .collect::<Vec<_>>(),
        )
    }

    /// Whether `other` has the same number of columns, with the same types
    /// in the same order. Names and nullability are not compared.
    pub(crate) fn same_types(&self, other: &Self) -> bool {
        self.columns.len() == other.columns.len()
            && self
                .columns
                .iter()
                .zip(&other.columns)
                .all(|(a, b)| a.ty == b.ty)
    }
}

/// The columns in brackets: `[id INT NOT NULL, price DECIMAL(10, 2)]`.
impl fmt::Display for RowSchema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, column) in self.columns.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{column}")?;
        }
        f.write_str("]")
    }
}
