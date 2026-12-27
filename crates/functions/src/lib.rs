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
//! infinities, but not a value exactly halfway between two shortest digit
//! strings. Other values stop with an error rather than give text that may
//! differ. [`java`] gives this text, which the print sink uses too.
//!
//! A [`TypedExpr`] prints as one line (`(($0 + 1) > 10)`), and
//! [`TypedExpr::column_refs`] lists the columns it reads; a plan uses both.
//!
//! Supported: column references; literals; `+ - * / %` and unary `-`;
//! `= <> < <= > >=`; `AND`, `OR`, `NOT`; `IS [NOT] NULL`; `NULLIF`; `CAST`
//! and `TRY_CAST` between BOOLEAN, TINYINT, SMALLINT, INT, BIGINT, FLOAT,
//! DOUBLE, DECIMAL, CHAR and VARCHAR; the conditional functions and
//! comparison forms of [`Conditional`]: `CASE`, `IF`, `COALESCE`, `IFNULL`,
//! `GREATEST`, `LEAST`, `[NOT] IN`, `[NOT] BETWEEN [SYMMETRIC]`,
//! `IS [NOT] DISTINCT FROM` and `IS [NOT] TRUE`/`FALSE`/`UNKNOWN`; the
//! hashing and encoding functions of [`HashFunction`]; the math functions of
//! [`MathFunction`], with `MOD`, `PI()` and `E()`; and the core string
//! functions of [`StringFunction`], with `||`, `TRIM`, `POSITION`,
//! `SUBSTRING` and `OVERLAY`.
//!
//! The parser also reads the special syntax of Flink's other built-in
//! functions (`LIKE` and `SIMILAR TO`). [`bind`] reports each of them as not
//! supported yet, at its position, until its function family is added.

mod conditional;
mod decimal;
mod display;
mod error;
mod eval;
mod expr;
mod hash;
pub mod java;
mod math;
pub mod rules;
mod string;

pub use conditional::Conditional;
pub use error::{EvalError, EvalErrorKind};
pub use eval::evaluate;
pub use expr::{ColumnLookup, Columns, ExprKind, TypedExpr, Value, bind};
pub use hash::HashFunction;
pub use math::MathFunction;
pub use string::StringFunction;
