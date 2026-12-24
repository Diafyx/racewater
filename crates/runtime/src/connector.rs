//! Sources and sinks, and the registry that makes them for a plan.
//!
//! The runtime does not know any connector. The caller passes a
//! [`ConnectorRegistry`] that maps a connector name, such as `datagen`, to
//! a factory, and the job asks it for one source or sink per node.

use std::collections::BTreeMap;
use std::error::Error;

use arrow_array::RecordBatch;
use racewater_plan::{NodeId, RowSchema};

use crate::env::{BoxFuture, Environment};

/// The error of a connector, in the connector's own type.
pub type BoxError = Box<dyn Error + Send + Sync + 'static>;

/// What a source or sink node of the plan says about its table.
#[derive(Debug, Clone, Copy)]
pub struct TableSpec<'a> {
    /// The node of the plan.
    pub node: NodeId,
    /// The full name of the table, such as
    /// `default_catalog.default_database.orders`.
    pub table: &'a str,
    /// The connector name, such as `datagen`.
    pub connector: &'a str,
    /// The table's other `WITH` options.
    pub options: &'a BTreeMap<String, String>,
    /// The columns of the table. A batch has them in this order, then the
    /// row kind column ([`racewater_plan::ROW_KIND_COLUMN`]).
    pub schema: &'a RowSchema,
}

/// Reads the rows of a table.
pub trait Source: Send {
    /// The next batch of rows, or `None` once a bounded input has ended.
    ///
    /// A batch has the columns of the table's schema, in order, then the
    /// row kind column: the Arrow schema [`RowSchema::arrow`] gives.
    ///
    /// # Errors
    ///
    /// Any error of the connector. It stops the job.
    fn next_batch(&mut self) -> BoxFuture<'_, Result<Option<RecordBatch>, BoxError>>;
}

/// Writes rows to a table.
pub trait Sink: Send {
    /// Writes one batch of rows. Its schema is the table's
    /// ([`RowSchema::arrow`]), and its rows come in the order the plan
    /// produced them.
    ///
    /// # Errors
    ///
    /// Any error of the connector. It stops the job.
    fn write(&mut self, batch: RecordBatch) -> BoxFuture<'_, Result<(), BoxError>>;

    /// Called once, after the last batch, when the input has ended. It is
    /// not called when the job stops on an error.
    ///
    /// # Errors
    ///
    /// Any error of the connector. It fails the job.
    fn finish(&mut self) -> BoxFuture<'_, Result<(), BoxError>>;
}

/// Makes the sources of one connector.
pub trait SourceFactory: Send + Sync {
    /// A source for the table of `spec`.
    ///
    /// # Errors
    ///
    /// The options do not fit the connector, or the source cannot start.
    fn create(&self, spec: TableSpec<'_>, env: &Environment) -> Result<Box<dyn Source>, BoxError>;
}

/// Makes the sinks of one connector.
pub trait SinkFactory: Send + Sync {
    /// A sink for the table of `spec`.
    ///
    /// # Errors
    ///
    /// The options do not fit the connector, or the sink cannot start.
    fn create(&self, spec: TableSpec<'_>, env: &Environment) -> Result<Box<dyn Sink>, BoxError>;
}

/// The connectors a job can use, by name.
#[derive(Default)]
pub struct ConnectorRegistry {
    sources: BTreeMap<String, Box<dyn SourceFactory>>,
    sinks: BTreeMap<String, Box<dyn SinkFactory>>,
}

impl ConnectorRegistry {
    /// A registry with no connectors.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the sources of connector `name` with `factory`, in place of
    /// any factory added for that name before.
    pub fn add_source(&mut self, name: impl Into<String>, factory: impl SourceFactory + 'static) {
        self.sources.insert(name.into(), Box::new(factory));
    }

    /// Makes the sinks of connector `name` with `factory`, in place of any
    /// factory added for that name before.
    pub fn add_sink(&mut self, name: impl Into<String>, factory: impl SinkFactory + 'static) {
        self.sinks.insert(name.into(), Box::new(factory));
    }

    /// The source factory of connector `name`, if one was added.
    #[must_use]
    pub fn source(&self, name: &str) -> Option<&dyn SourceFactory> {
        self.sources.get(name).map(AsRef::as_ref)
    }

    /// The sink factory of connector `name`, if one was added.
    #[must_use]
    pub fn sink(&self, name: &str) -> Option<&dyn SinkFactory> {
        self.sinks.get(name).map(AsRef::as_ref)
    }
}
