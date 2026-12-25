//! The error of a statement that racewater cannot parse or does not support.

use std::fmt;

use crate::span::Span;

/// A statement, or a part of one, that racewater does not support yet.
///
/// racewater reports every statement it cannot read this way, also when
/// sqlparser fails on it. racewater cannot tell SQL that Flink rejects from
/// Flink SQL that it does not read yet, so it never claims the SQL is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    span: Span,
    message: String,
}

impl Error {
    /// An error at `span` with the part that is not supported.
    pub(crate) fn not_supported(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }

    /// Where in the SQL text the unsupported part is.
    #[must_use]
    pub fn span(&self) -> Span {
        self.span
    }

    /// What is not supported, without the position.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: not supported yet: {}",
            self.span.start.line, self.span.start.column, self.message
        )
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::Error;
    use crate::span::{Location, Span};

    #[test]
    fn display_names_the_position() {
        let span = Span::new(Location::new(3, 7), Location::new(3, 12));
        let error = Error::not_supported(span, "WATERMARK");
        assert_eq!(
            error.to_string(),
            "line 3, column 7: not supported yet: WATERMARK"
        );
        assert_eq!(error.span(), span);
        assert_eq!(error.message(), "WATERMARK");
    }
}
