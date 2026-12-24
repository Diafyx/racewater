//! The Flink SQL expressions of racewater, with Flink 2.3.1's exact rules.
//!
//! [`bind`] turns an expression of the syntax tree into a [`TypedExpr`]:
//! columns become indexes, literals get Flink's types, and each operator
//! gets its result type from [`rules`], or an error. An error says either
//! that Flink rejects the expression too, or that racewater does not follow
//! Flink there yet; nothing that racewater cannot compute as Flink does
//! gets through.
//!
//! [`evaluate`] computes a [`TypedExpr`] over an Arrow record batch. The
//! kernels are racewater's own, because Flink's rules differ from other
//! engines': integers wrap around on overflow, `/` of integers truncates,
//! DECIMAL results round half up and are `NULL` on overflow, and casts
//! follow Java. FLOAT and DOUBLE get text (in a cast to a string, or in a
//! cast to DECIMAL, which goes through Java's text) only where racewater's
//! text is known to be Java 17's: 0.001 <= |x| < 10^7, zeros, NaN and the
//! infinities. Other values stop with an error rather than give text that
//! may differ.
//!
//! A [`TypedExpr`] prints as one line (`(($0 + 1) > 10)`), and
//! [`TypedExpr::column_refs`] lists the columns it reads; a plan uses both.
//!
//! Supported: column references; literals; `+ - * / %` and unary `-`;
//! `= <> < <= > >=`; `AND`, `OR`, `NOT`; `IS [NOT] NULL`; `NULLIF`; and `CAST`
//! between BOOLEAN, TINYINT, SMALLINT, INT, BIGINT, FLOAT, DOUBLE, DECIMAL,
//! CHAR and VARCHAR; the core string functions of [`StringFunction`],
//! with `||`, `TRIM`, `POSITION`, `SUBSTRING` and `OVERLAY`; and the
//! pattern functions of [`PatternFunction`], with `LIKE` and `SIMILAR TO`,
//! whose patterns must be string literals.
//!
//! The parser also reads the special syntax of Flink's other built-in
//! functions (`CASE`, `IN`, `BETWEEN`,
//! `IS [NOT] DISTINCT FROM`, `IS [NOT] TRUE`/`FALSE`/`UNKNOWN` and
//! `TRY_CAST`). [`bind`] reports each of them as not supported yet, at its
//! position, until its function family is added.

mod decimal;
mod display;
mod error;
mod eval;
mod expr;
mod java;
mod pattern;
pub mod rules;
mod string;

pub use error::{EvalError, EvalErrorKind};
pub use eval::evaluate;
pub use expr::{ColumnLookup, Columns, ExprKind, TypedExpr, Value, bind};
pub use pattern::{PatternFunction, PatternMatcher};
pub use string::StringFunction;
