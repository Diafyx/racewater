//! The error of a connector option, option value or column that racewater
//! rejects.

use std::fmt;

/// Why racewater rejects a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Flink accepts it, but racewater does not support it yet, for example
    /// because Flink's result cannot be reproduced. Shown as
    /// `not supported yet: <reason>`.
    NotSupported,
    /// Flink rejects it too, when the table is created or when the job
    /// runs. Shown as the reason alone.
    Invalid,
}

/// A connector option, option value or column type that racewater rejects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

impl Error {
    /// Something Flink accepts and racewater does not support yet.
    pub(crate) fn not_supported(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::NotSupported,
            message: message.into(),
        }
    }

    /// Something Flink rejects too.
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Invalid,
            message: message.into(),
        }
    }

    /// Why the table is rejected.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The reason, without the `not supported yet:` start.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ErrorKind::NotSupported => write!(f, "not supported yet: {}", self.message),
            ErrorKind::Invalid => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::{Error, ErrorKind};

    #[test]
    fn not_supported_starts_with_not_supported_yet() {
        let error = Error::not_supported("option 'rows-per-second'");
        assert_eq!(
            error.to_string(),
            "not supported yet: option 'rows-per-second'"
        );
        assert_eq!(error.message(), "option 'rows-per-second'");
        assert_eq!(error.kind(), ErrorKind::NotSupported);
    }

    #[test]
    fn invalid_is_the_reason_alone() {
        let error = Error::invalid("a sequence without 'fields.a.start'");
        assert_eq!(error.to_string(), "a sequence without 'fields.a.start'");
        assert_eq!(error.message(), "a sequence without 'fields.a.start'");
        assert_eq!(error.kind(), ErrorKind::Invalid);
    }
}
