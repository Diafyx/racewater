//! The error of a statement that racewater cannot parse, does not support,
//! or rejects as Flink does.

use std::fmt;

use crate::span::Span;

/// Why a statement, or a part of one, stops.
///
/// racewater reports every statement it cannot read as not supported yet,
/// also when sqlparser fails on it: racewater cannot tell SQL that Flink
/// rejects from Flink SQL that it does not read yet. Only checks that
/// racewater makes itself, such as a table that already exists in the
/// catalog, say that the SQL is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    span: Span,
    message: String,
}

/// The kind of an [`Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// racewater does not support this part yet.
    NotSupported,
    /// Flink rejects this part too, for the reason in the message.
    Invalid,
}

impl Error {
    /// An error at `span` with the part that is not supported.
    #[must_use]
    pub fn not_supported(span: Span, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::NotSupported,
            span,
            message: message.into(),
        }
    }

    /// An error at `span` for SQL that Flink rejects too.
    #[must_use]
    pub fn invalid(span: Span, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Invalid,
            span,
            message: message.into(),
        }
    }

    /// Whether the part is not supported yet or rejected as Flink does.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Where in the SQL text the part is.
    #[must_use]
    pub fn span(&self) -> Span {
        self.span
    }

    /// What is not supported, or why it is rejected, without the position.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let start = self.span.start;
        match self.kind {
            ErrorKind::NotSupported => write!(
                f,
                "line {}, column {}: not supported yet: {}",
                start.line, start.column, self.message
            ),
            ErrorKind::Invalid => write!(
                f,
                "line {}, column {}: {}",
                start.line, start.column, self.message
            ),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::{Error, ErrorKind};
    use crate::span::{Location, Span};

    #[test]
    fn display_names_the_position() {
        let span = Span::new(Location::new(3, 7), Location::new(3, 12));
        let error = Error::not_supported(span, "WATERMARK");
        assert_eq!(
            error.to_string(),
            "line 3, column 7: not supported yet: WATERMARK"
        );
        assert_eq!(error.kind(), ErrorKind::NotSupported);
        assert_eq!(error.span(), span);
        assert_eq!(error.message(), "WATERMARK");
    }

    #[test]
    fn an_invalid_part_gives_only_the_reason() {
        let span = Span::new(Location::new(1, 14), Location::new(1, 15));
        let error = Error::invalid(span, "the table `t` already exists");
        assert_eq!(
            error.to_string(),
            "line 1, column 14: the table `t` already exists"
        );
        assert_eq!(error.kind(), ErrorKind::Invalid);
    }
}
