//! Why a plan is not well formed.

use std::fmt;

use racewater_sql::types::SqlType;

use crate::plan::NodeId;
use crate::schema::{ROW_KIND_COLUMN, RowSchema};

/// Why [`PlanBuilder::build`](crate::PlanBuilder::build) rejects a plan.
///
/// Each error that is about one node names it, with its id and kind, such
/// as `#2 Filter`. These errors are mistakes of the planner, not of the
/// user's SQL, except [`PlanError::NotSupported`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// An edge names a node that this builder did not add.
    UnknownNode {
        /// The node.
        node: NodeId,
    },
    /// The plan has no source.
    NoSource,
    /// The plan has no sink.
    NoSink,
    /// The node has a parallelism of 0: no instance would run it.
    ZeroParallelism {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
    },
    /// The node asks for something racewater does not run yet, such as a
    /// parallelism above 1.
    NotSupported {
        /// The node.
        node: NodeId,
        /// Its kind, such as `Filter`.
        kind: &'static str,
        /// What is not supported.
        what: String,
    },
    /// A column of the node is named [`ROW_KIND_COLUMN`], which the row
    /// kind column of every batch uses.
    ReservedColumn {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
    },
    /// Two columns of the node have the same name.
    DuplicateColumn {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The name.
        name: String,
    },
    /// The node has the wrong number of inputs: none for a source, exactly
    /// one for every other node.
    Inputs {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// How many inputs it must have.
        expected: usize,
        /// How many it has.
        found: usize,
    },
    /// A sink has outputs.
    SinkOutputs {
        /// The sink.
        node: NodeId,
        /// How many outputs it has.
        found: usize,
    },
    /// A node that is not a sink has no output, so its rows go nowhere.
    NoOutput {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
    },
    /// The node is part of a cycle.
    Cycle {
        /// The node with the smallest id in the cycle, or fed by it.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
    },
    /// A filter's predicate is not BOOLEAN.
    NotBoolean {
        /// The filter.
        node: NodeId,
        /// The type of the predicate.
        found: SqlType,
    },
    /// An expression of the node reads a column that its input does not
    /// have.
    UnknownColumn {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The index of the column.
        index: usize,
        /// How many columns the input has.
        columns: usize,
    },
    /// An expression of the node reads a column with a type other than the
    /// column's type in the input.
    ColumnType {
        /// The node.
        node: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The index of the column.
        index: usize,
        /// The type of the column in the input.
        input: SqlType,
        /// The type the expression gives it.
        expr: SqlType,
    },
    /// The schema on an edge is not the one the node at its start produces.
    EdgeSchema {
        /// The node at the start of the edge.
        from: NodeId,
        /// Its kind.
        kind: &'static str,
        /// The node at the end of the edge.
        to: NodeId,
        /// The schema the node produces.
        expected: RowSchema,
        /// The schema on the edge.
        found: RowSchema,
    },
    /// The rows a sink receives do not have the types of its table, column
    /// by column.
    SinkSchema {
        /// The sink.
        node: NodeId,
        /// The schema of the sink's table.
        expected: RowSchema,
        /// The schema of its input.
        found: RowSchema,
    },
}

impl PlanError {
    /// The node the error is about, if it is about one. For
    /// [`PlanError::EdgeSchema`], the node at the start of the edge.
    #[must_use]
    pub fn node(&self) -> Option<NodeId> {
        match self {
            Self::NoSource | Self::NoSink => None,
            Self::UnknownNode { node }
            | Self::ZeroParallelism { node, .. }
            | Self::NotSupported { node, .. }
            | Self::ReservedColumn { node, .. }
            | Self::DuplicateColumn { node, .. }
            | Self::Inputs { node, .. }
            | Self::SinkOutputs { node, .. }
            | Self::NoOutput { node, .. }
            | Self::Cycle { node, .. }
            | Self::NotBoolean { node, .. }
            | Self::UnknownColumn { node, .. }
            | Self::ColumnType { node, .. }
            | Self::SinkSchema { node, .. } => Some(*node),
            Self::EdgeSchema { from, .. } => Some(*from),
        }
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNode { node } => {
                write!(f, "an edge names node {node}, which the plan does not have")
            }
            Self::NoSource => f.write_str("the plan has no source"),
            Self::NoSink => f.write_str("the plan has no sink"),
            Self::ZeroParallelism { node, kind } => write!(
                f,
                "{node} {kind}: a parallelism of 0 is not valid; it must be at least 1"
            ),
            Self::NotSupported { node, kind, what } => {
                write!(f, "{node} {kind}: {what} is not supported yet")
            }
            Self::ReservedColumn { node, kind } => write!(
                f,
                "{node} {kind}: the column name `{ROW_KIND_COLUMN}` is kept for the row kind"
            ),
            Self::DuplicateColumn { node, kind, name } => {
                write!(f, "{node} {kind}: more than one column is named `{name}`")
            }
            Self::Inputs {
                node,
                kind,
                expected,
                found,
            } => write!(
                f,
                "{node} {kind}: has {found} inputs, but must have {expected}"
            ),
            Self::SinkOutputs { node, found } => {
                write!(f, "{node} Sink: has {found} outputs, but a sink has none")
            }
            Self::NoOutput { node, kind } => {
                write!(f, "{node} {kind}: has no output, so its rows go nowhere")
            }
            Self::Cycle { node, kind } => write!(f, "{node} {kind}: is part of a cycle"),
            Self::NotBoolean { node, found } => {
                write!(f, "{node} Filter: the predicate is {found}, not BOOLEAN")
            }
            Self::UnknownColumn {
                node,
                kind,
                index,
                columns,
            } => write!(
                f,
                "{node} {kind}: reads column ${index}, but its input has {columns} columns"
            ),
            Self::ColumnType {
                node,
                kind,
                index,
                input,
                expr,
            } => write!(
                f,
                "{node} {kind}: reads column ${index} as {expr}, but it is {input}"
            ),
            Self::EdgeSchema {
                from,
                kind,
                to,
                expected,
                found,
            } => write!(
                f,
                "{from} {kind}: produces {expected}, but its edge to {to} has {found}"
            ),
            Self::SinkSchema {
                node,
                expected,
                found,
            } => write!(
                f,
                "{node} Sink: receives {found}, but its table has the types of {expected}"
            ),
        }
    }
}

impl std::error::Error for PlanError {}
