//! The runtime of racewater: runs a physical plan ([`racewater_plan::Plan`])
//! in one process.
//!
//! [`Job::new`] makes a source or sink for each source and sink node with
//! the factories of a [`ConnectorRegistry`], which the caller fills: the
//! runtime knows no connector itself. [`Job::run`] (or
//! [`Job::run_blocking`]) then runs each node as a tokio task. The tasks
//! pass Arrow record batches over bounded channels; each batch ends with
//! the row kind column ([`racewater_plan::ROW_KIND_COLUMN`]). A filter
//! keeps the row kind of each row it keeps, and a project puts the row
//! kind column after the columns it computes. Filters and projects compute
//! their expressions with [`racewater_functions::evaluate`].
//!
//! With a parallelism of 1, which is all a plan has yet, the rows reach a
//! sink in the order its source read them. When every bounded input has
//! ended, each sink finishes and the job returns `Ok`. The first error of
//! any node stops the job: every other task is cancelled, and the caller
//! gets that error, with the node it comes from.
//!
//! Time and randomness come only from the job's [`Environment`] (ADR
//! 0005), so that tests and, later, a simulator can fix them. Clippy's
//! `disallowed_methods` and `disallowed_types` reject the direct calls.

mod connector;
mod env;
mod error;
mod job;

pub use connector::{
    BoxError, ConnectorRegistry, Sink, SinkFactory, Source, SourceFactory, TableSpec,
};
pub use env::{BoxFuture, Clock, Environment, ManualClock, Random, SeededRandom, SystemClock};
pub use error::RuntimeError;
pub use job::Job;
