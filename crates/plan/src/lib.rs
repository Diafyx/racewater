//! The physical plan of racewater: what the planner produces and the
//! runtime runs.
//!
//! A [`Plan`] is a graph of numbered operator nodes ([`Node`]) joined by
//! edges ([`Edge`]). Each edge carries the schema of the rows on it
//! ([`RowSchema`]), with Flink's SQL types, and how rows are spread over the
//! parallel instances of the next node ([`Partitioning`]). A graph, rather
//! than a chain, lets joins and shuffles be added later without a rewrite
//! (DESIGN 5.6).
//!
//! Every batch of rows carries the kind of each row ([`RowKind`]: `+I`,
//! `-U`, `+U`, `-D`) as one extra column, after the columns of the schema
//! (DESIGN 5.3). [`RowSchema::arrow`] gives the Arrow schema of a batch,
//! with that column. v0.1.0 produces only `+I`. Its name,
//! [`ROW_KIND_COLUMN`] (`$row_kind`), is reserved: a plan with a column of
//! that name is rejected, so a Flink job with such a column, which Flink
//! runs, is not supported.
//!
//! A plan is made with a [`PlanBuilder`], whose [`PlanBuilder::build`]
//! checks that the plan is well formed. A [`Plan`] that exists has passed
//! those checks. Its [`Display`](std::fmt::Display) text lists one node per
//! line, in topological order, so tests can compare plans as text.

mod error;
mod explain;
mod plan;
mod schema;

pub use error::PlanError;
pub use plan::{Edge, Node, NodeId, NodeKind, Partitioning, Plan, PlanBuilder};
pub use schema::{Column, ROW_KIND_COLUMN, RowKind, RowSchema};
