//! A job: one task per node of the plan, joined by bounded channels.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_array::cast::AsArray;
use arrow_schema::{ArrowError, SchemaRef};
use arrow_select::filter::filter_record_batch;
use racewater_functions::{EvalError, TypedExpr, evaluate};
use racewater_plan::{Column, NodeId, NodeKind, Plan, RowSchema};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::connector::{BoxError, ConnectorRegistry, Sink, Source, TableSpec};
use crate::env::Environment;
use crate::error::RuntimeError;

/// How many batches wait on a channel between two nodes before the node
/// that sends them waits too.
const CHANNEL_CAPACITY: usize = 16;

/// What a node sends to the next one.
enum Message {
    /// A batch of rows.
    Batch(RecordBatch),
    /// The input has ended: no batch follows.
    End,
}

/// Why the task of a node ended before the end of its input.
enum TaskEnd {
    /// The node failed, and the job stops with this error.
    Failed(RuntimeError),
    /// Another node stopped first: a channel closed without
    /// [`Message::End`], or the task was cancelled.
    Stopped,
}

/// A node, with all it needs to run.
enum Operator {
    Source {
        source: Box<dyn Source>,
        schema: SchemaRef,
    },
    Filter {
        predicate: TypedExpr,
    },
    Project {
        columns: Vec<TypedExpr>,
        schema: SchemaRef,
    },
    Sink {
        sink: Box<dyn Sink>,
        schema: SchemaRef,
    },
}

/// A plan ready to run in this process, with its sources and sinks made.
///
/// Each node runs as one tokio task. A node sends batches of rows to the
/// next over a bounded channel, so the rows of a node reach the next in
/// the order it sent them. When a bounded input ends, the end flows down
/// to the sinks, each sink finishes, and the job ends. The first error of
/// any node stops the job: the other tasks are cancelled and the error is
/// returned once every task has ended.
pub struct Job {
    plan: Plan,
    operators: Vec<Operator>,
}

impl Job {
    /// Makes the source or sink of each source or sink node with the
    /// factory of its connector in `registry`, which gets `env`.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::UnknownConnector`] for a connector that `registry`
    /// does not have, or [`RuntimeError::Connector`] when its factory
    /// fails; the first one, in the order of the node ids.
    pub fn new(
        plan: Plan,
        registry: &ConnectorRegistry,
        env: &Environment,
    ) -> Result<Self, RuntimeError> {
        let mut operators = Vec::with_capacity(plan.nodes().len());
        for node in plan.nodes() {
            let at = At {
                node: node.id,
                kind: node.kind.name(),
            };
            let operator = match &node.kind {
                NodeKind::Source {
                    table,
                    connector,
                    options,
                    schema,
                } => {
                    let factory = registry
                        .source(connector)
                        .ok_or_else(|| at.unknown(connector))?;
                    let spec = at.spec(table, connector, options, schema);
                    Operator::Source {
                        source: factory.create(spec, env).map_err(|e| at.failed(e))?,
                        schema: Arc::new(schema.arrow()),
                    }
                }
                NodeKind::Filter { predicate } => Operator::Filter {
                    predicate: predicate.clone(),
                },
                NodeKind::Project { columns } => Operator::Project {
                    schema: Arc::new(
                        RowSchema::new(
                            columns
                                .iter()
                                .map(|(name, expr)| Column::new(name, expr.data_type, true))
                                .collect(),
                        )
                        .arrow(),
                    ),
                    columns: columns.iter().map(|(_, expr)| expr.clone()).collect(),
                },
                NodeKind::Sink {
                    table,
                    connector,
                    options,
                    schema,
                } => {
                    let factory = registry
                        .sink(connector)
                        .ok_or_else(|| at.unknown(connector))?;
                    let spec = at.spec(table, connector, options, schema);
                    Operator::Sink {
                        sink: factory.create(spec, env).map_err(|e| at.failed(e))?,
                        schema: Arc::new(schema.arrow()),
                    }
                }
            };
            operators.push(operator);
        }
        Ok(Self { plan, operators })
    }

    /// Runs the job until every sink has finished, or until the first
    /// error. It must run inside a tokio runtime; a connector that waits
    /// through [`SystemClock`](crate::SystemClock) needs time enabled in
    /// it.
    ///
    /// # Errors
    ///
    /// The first error of any node. The other tasks are cancelled, and the
    /// sinks are not finished.
    pub async fn run(self) -> Result<(), RuntimeError> {
        let Self { plan, operators } = self;
        let mut inboxes = BTreeMap::new();
        let mut receivers = Vec::with_capacity(operators.len());
        for node in plan.nodes() {
            let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
            inboxes.insert(node.id, sender);
            receivers.push(receiver);
        }
        let mut tasks = JoinSet::new();
        let mut names = HashMap::new();
        for ((node, operator), input) in plan.nodes().iter().zip(operators).zip(receivers) {
            let at = At {
                node: node.id,
                kind: node.kind.name(),
            };
            let outputs = Outputs(
                plan.outputs(node.id)
                    .filter_map(|edge| inboxes.get(&edge.to).cloned())
                    .collect(),
            );
            let handle = match operator {
                Operator::Source { source, schema } => {
                    tasks.spawn(run_source(at, source, schema, outputs))
                }
                Operator::Filter { predicate } => {
                    tasks.spawn(transform(input, outputs, move |batch| {
                        filter(at, &predicate, &batch)
                    }))
                }
                Operator::Project { columns, schema } => {
                    tasks.spawn(transform(input, outputs, move |batch| {
                        project(at, &columns, &schema, &batch)
                    }))
                }
                Operator::Sink { sink, schema } => tasks.spawn(run_sink(at, sink, schema, input)),
            };
            names.insert(handle.id(), at);
        }
        // Each channel now closes when the node that sends on it ends.
        drop(inboxes);
        let mut first = None;
        while let Some(joined) = tasks.join_next().await {
            let ended = match joined {
                Ok(ended) => ended,
                Err(error) if error.is_cancelled() => Err(TaskEnd::Stopped),
                Err(error) => {
                    let at = names[&error.id()];
                    Err(TaskEnd::Failed(RuntimeError::Panicked {
                        node: at.node,
                        kind: at.kind,
                    }))
                }
            };
            if let Err(TaskEnd::Failed(error)) = ended {
                tasks.abort_all();
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Runs the job on a new single-threaded tokio runtime with time
    /// enabled, and waits for it: the form a command line tool needs.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Start`] if the runtime cannot start, or the error of
    /// [`Job::run`].
    pub fn run_blocking(self) -> Result<(), RuntimeError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(RuntimeError::Start)?;
        runtime.block_on(self.run())
    }
}

/// The node an error comes from.
#[derive(Debug, Clone, Copy)]
struct At {
    node: NodeId,
    kind: &'static str,
}

impl At {
    fn spec<'a>(
        self,
        table: &'a str,
        connector: &'a str,
        options: &'a BTreeMap<String, String>,
        schema: &'a RowSchema,
    ) -> TableSpec<'a> {
        TableSpec {
            node: self.node,
            table,
            connector,
            options,
            schema,
        }
    }

    fn unknown(self, connector: &str) -> RuntimeError {
        RuntimeError::UnknownConnector {
            node: self.node,
            kind: self.kind,
            connector: connector.to_owned(),
        }
    }

    fn failed(self, error: BoxError) -> RuntimeError {
        RuntimeError::Connector {
            node: self.node,
            kind: self.kind,
            error,
        }
    }

    fn connector(self, error: BoxError) -> TaskEnd {
        TaskEnd::Failed(self.failed(error))
    }

    fn eval(self, error: EvalError) -> TaskEnd {
        TaskEnd::Failed(RuntimeError::Eval {
            node: self.node,
            kind: self.kind,
            error,
        })
    }

    fn batch(self, error: ArrowError) -> TaskEnd {
        TaskEnd::Failed(RuntimeError::Batch {
            node: self.node,
            kind: self.kind,
            error,
        })
    }

    /// The columns of `batch` under `schema`, which Arrow checks: the
    /// number of columns, their types, and no `NULL` in a column that
    /// cannot hold one.
    fn fit(self, schema: &SchemaRef, batch: &RecordBatch) -> Result<RecordBatch, TaskEnd> {
        RecordBatch::try_new(Arc::clone(schema), batch.columns().to_vec())
            .map_err(|e| self.batch(e))
    }
}

/// The channels to the nodes that read a node's output.
struct Outputs(Vec<mpsc::Sender<Message>>);

impl Outputs {
    /// Sends `batch` to each output, in turn.
    async fn send(&self, batch: RecordBatch) -> Result<(), TaskEnd> {
        self.each(|| Message::Batch(batch.clone())).await
    }

    /// Tells each output that no batch follows.
    async fn end(&self) -> Result<(), TaskEnd> {
        self.each(|| Message::End).await
    }

    /// Sends a message made by `message` to each output, in turn.
    async fn each(&self, message: impl Fn() -> Message) -> Result<(), TaskEnd> {
        for output in &self.0 {
            output.send(message()).await.map_err(|_| TaskEnd::Stopped)?;
        }
        Ok(())
    }
}

/// Reads `source` to its end, sending each batch on, under the source's
/// schema.
async fn run_source(
    at: At,
    mut source: Box<dyn Source>,
    schema: SchemaRef,
    outputs: Outputs,
) -> Result<(), TaskEnd> {
    while let Some(batch) = source.next_batch().await.map_err(|e| at.connector(e))? {
        outputs.send(at.fit(&schema, &batch)?).await?;
    }
    outputs.end().await
}

/// Sends `f` of each batch of `input` on, until the input ends.
async fn transform(
    mut input: mpsc::Receiver<Message>,
    outputs: Outputs,
    mut f: impl FnMut(RecordBatch) -> Result<RecordBatch, TaskEnd> + Send,
) -> Result<(), TaskEnd> {
    while let Message::Batch(batch) = input.recv().await.ok_or(TaskEnd::Stopped)? {
        outputs.send(f(batch)?).await?;
    }
    outputs.end().await
}

/// Writes each batch of `input` to `sink`, under the sink table's schema,
/// and finishes the sink when the input ends.
async fn run_sink(
    at: At,
    mut sink: Box<dyn Sink>,
    schema: SchemaRef,
    mut input: mpsc::Receiver<Message>,
) -> Result<(), TaskEnd> {
    while let Message::Batch(batch) = input.recv().await.ok_or(TaskEnd::Stopped)? {
        let batch = at.fit(&schema, &batch)?;
        sink.write(batch).await.map_err(|e| at.connector(e))?;
    }
    sink.finish().await.map_err(|e| at.connector(e))
}

/// The rows of `batch` on which `predicate` is TRUE, with their row kinds.
fn filter(at: At, predicate: &TypedExpr, batch: &RecordBatch) -> Result<RecordBatch, TaskEnd> {
    let keep = evaluate(predicate, batch).map_err(|e| at.eval(e))?;
    // The plan checks that a predicate is BOOLEAN; a NULL drops the row.
    filter_record_batch(batch, keep.as_boolean()).map_err(|e| at.batch(e))
}

/// One column per expression of `columns`, then the row kinds of `batch`.
fn project(
    at: At,
    columns: &[TypedExpr],
    schema: &SchemaRef,
    batch: &RecordBatch,
) -> Result<RecordBatch, TaskEnd> {
    let mut arrays = columns
        .iter()
        .map(|expr| evaluate(expr, batch))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| at.eval(e))?;
    // Every batch ends with the row kind column (the source's schema
    // says so), so a batch has at least one column.
    arrays.push(Arc::clone(batch.column(batch.num_columns() - 1)));
    RecordBatch::try_new(Arc::clone(schema), arrays).map_err(|e| at.batch(e))
}
