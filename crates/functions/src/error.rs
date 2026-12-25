//! The error of evaluating an expression over a batch of rows.

use std::fmt;

/// Why an expression has no result for a batch.
///
/// Errors found while binding an expression, before any row is read, are
/// [`racewater_sql::Error`]s instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalError {
    kind: EvalErrorKind,
    message: String,
}

/// The kind of an [`EvalError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalErrorKind {
    /// Flink fails the job on this row too, for the reason in the message,
    /// such as an integer division by zero.
    JobFails,
    /// A value that racewater does not handle yet, because what Flink does
    /// with it is not known.
    NotSupported,
    /// The batch does not fit the expression, such as a column of another
    /// Arrow type than the expression was bound with.
    BadInput,
}

impl EvalError {
    /// The job fails, as in Flink, for the reason in `message`.
    pub(crate) fn job_fails(message: impl Into<String>) -> Self {
        Self {
            kind: EvalErrorKind::JobFails,
            message: message.into(),
        }
    }

    /// The value in `message` is not supported yet.
    pub(crate) fn not_supported(message: impl Into<String>) -> Self {
        Self {
            kind: EvalErrorKind::NotSupported,
            message: message.into(),
        }
    }

    /// The batch does not fit the expression.
    pub(crate) fn bad_input(message: impl Into<String>) -> Self {
        Self {
            kind: EvalErrorKind::BadInput,
            message: message.into(),
        }
    }

    /// What kind of error this is.
    #[must_use]
    pub fn kind(&self) -> EvalErrorKind {
        self.kind
    }

    /// The reason, without the kind.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            EvalErrorKind::JobFails => write!(f, "the job fails, as in Flink: {}", self.message),
            EvalErrorKind::NotSupported => write!(f, "not supported yet: {}", self.message),
            EvalErrorKind::BadInput => write!(f, "the input does not fit: {}", self.message),
        }
    }
}

impl std::error::Error for EvalError {}

#[cfg(test)]
mod tests {
    use super::{EvalError, EvalErrorKind};

    #[test]
    fn each_kind_says_what_it_is() {
        let error = EvalError::job_fails("division by zero");
        assert_eq!(error.kind(), EvalErrorKind::JobFails);
        assert_eq!(error.message(), "division by zero");
        assert_eq!(
            error.to_string(),
            "the job fails, as in Flink: division by zero"
        );
        let error = EvalError::not_supported("NaN to DECIMAL");
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert_eq!(error.to_string(), "not supported yet: NaN to DECIMAL");
        let error = EvalError::bad_input("column 0");
        assert_eq!(error.kind(), EvalErrorKind::BadInput);
        assert_eq!(error.to_string(), "the input does not fit: column 0");
    }
}
