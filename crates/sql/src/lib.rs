//! The Flink SQL parser of racewater.
//!
//! [`parse`] reads a SQL file, such as a Flink SQL job, statement by
//! statement. Each statement becomes racewater's own syntax tree
//! ([`ast::Statement`]), or an [`Error`] that names the part racewater does
//! not support yet and where it is.
//!
//! The parsing is done by [sqlparser-rs] with [`FlinkDialect`], and the
//! result is converted to racewater's tree, which holds only what racewater
//! supports (ADR 0007).
//!
//! [`catalog::Catalog`] keeps the tables that `CREATE TABLE` statements
//! create, with the Arrow type of each column ([`types::SqlType`]).
//!
//! [sqlparser-rs]: https://github.com/apache/datafusion-sqlparser-rs

pub mod ast;
pub mod catalog;
mod convert;
mod dialect;
mod error;
mod span;
mod split;
mod tokens;
pub mod types;

pub use dialect::FlinkDialect;
pub use error::{Error, ErrorKind};
pub use span::{Location, Span};

/// Parses every statement in `sql`, in order.
///
/// Statements are separated by `;`. Empty statements and comments are
/// skipped. Each statement gives its tree, or the error that stops it; an
/// error in one statement does not stop the others. A file that cannot be
/// split into statements at all, such as one with a string that is never
/// closed, gives a single error.
#[must_use]
pub fn parse(sql: &str) -> Vec<Result<ast::Statement, Error>> {
    split::parse_statements(sql)
        .into_iter()
        .map(|parsed| {
            parsed
                .and_then(|(statement, span, tokens)| convert::statement(&statement, span, &tokens))
        })
        .collect()
}
