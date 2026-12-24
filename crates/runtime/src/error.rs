//! Why a job could not start or stopped.

use std::fmt;

use arrow_schema::ArrowError;
use racewater_functions::EvalError;
use racewater_plan::NodeId;

use crate::connector::BoxError;

/// Why a job could not start, or the first error that stopped it.
///
/// Every error but [`RuntimeError::Start`] names the node of the plan it
/// comes from, and that node's kind (`Source`, `Filter`, `Project` or
/// `Sink`).
#[derive(Debug)]
pub enum RuntimeError {
    /// No factory for the connector of a source or sink node was added to
    /// the registry.
    UnknownConnector {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The connector name.
        connector: String,
    },
    /// The connector of a source or sink node failed: it could not be
    /// made, could not read or write, or could not finish.
    Connector {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The connector's error.
        error: BoxError,
    },
    /// An expression of a filter or project node failed on a row, such as
    /// an integer division by zero, on which Flink fails the job too.
    Eval {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The error of the expression.
        error: EvalError,
    },
    /// A batch does not fit the schema the plan gives it, such as a batch
    /// from a source with other column types, or a `NULL` in a column that
    /// a sink table declares `NOT NULL`.
    Batch {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// Arrow's error.
        error: ArrowError,
    },
    /// The task of a node panicked.
    Panicked {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
    },
    /// The tokio runtime of [`Job::run_blocking`](crate::Job::run_blocking)
    /// could not start.
    Start(std::io::Error),
}

impl RuntimeError {
    /// The node of the plan the error comes from, if it comes from one.
    #[must_use]
    pub fn node(&self) -> Option<NodeId> {
        match self {
            Self::UnknownConnector { node, .. }
            | Self::Connector { node, .. }
            | Self::Eval { node, .. }
            | Self::Batch { node, .. }
            | Self::Panicked { node, .. } => Some(*node),
            Self::Start(_) => None,
        }
    }
}

/// The node and its kind, then the reason: `#1 Filter: the job fails, as
/// in Flink: division by zero`.
impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownConnector {
                node,
                kind,
                connector,
            } => write!(f, "{node} {kind}: there is no connector '{connector}'"),
            Self::Connector { node, kind, error } => write!(f, "{node} {kind}: {error}"),
            Self::Eval { node, kind, error } => write!(f, "{node} {kind}: {error}"),
            Self::Batch { node, kind, error } => {
                write!(f, "{node} {kind}: a batch does not fit the plan: {error}")
            }
            Self::Panicked { node, kind } => write!(f, "{node} {kind}: the task panicked"),
            Self::Start(error) => write!(f, "the runtime could not start: {error}"),
        }
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connector { error, .. } => Some(error.as_ref()),
            Self::Eval { error, .. } => Some(error),
            Self::Batch { error, .. } => Some(error),
            Self::Start(error) => Some(error),
            Self::UnknownConnector { .. } | Self::Panicked { .. } => None,
        }
    }
}
