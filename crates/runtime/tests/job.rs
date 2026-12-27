//! Jobs run end to end on hand-built plans, with test sources and sinks:
//! the rows and their kinds in order, the end of a bounded input, each
//! kind of error, and a job that reads time and randomness only through
//! its environment.

// A failure in a test is a panic.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arrow_array::cast::AsArray;
use arrow_array::types::{Int8Type, Int32Type};
use arrow_array::{Array, ArrayRef, Int8Array, Int32Array, Int64Array, RecordBatch};
use arrow_schema::{DataType as ArrowType, Field, Schema};
use racewater_functions::rules::{ArithmeticOp, ComparisonOp};
use racewater_functions::{EvalErrorKind, ExprKind, TypedExpr, Value};
use racewater_plan::{
    Column, NodeId, NodeKind, Plan, PlanBuilder, ROW_KIND_COLUMN, RowKind, RowSchema,
};
use racewater_runtime::{
    BoxError, BoxFuture, ConnectorRegistry, Environment, Job, ManualClock, RuntimeError,
    SeededRandom, Sink, SinkFactory, Source, SourceFactory, TableSpec,
};
use racewater_sql::types::SqlType;

// ---------------------------------------------------------------------------
// Batches

fn ints(values: &[Option<i32>]) -> ArrayRef {
    Arc::new(values.iter().copied().collect::<Int32Array>())
}

fn kinds(kinds: &[RowKind]) -> ArrayRef {
    Arc::new(
        kinds
            .iter()
            .map(|k| Some(k.to_byte()))
            .collect::<Int8Array>(),
    )
}

/// The columns of the test source: `id INT NOT NULL, x INT`.
fn input() -> RowSchema {
    RowSchema::new(vec![
        Column::new("id", SqlType::Int, false),
        Column::new("x", SqlType::Int, true),
    ])
}

/// A batch of [`input`] rows: `(kind, id, x)`.
fn batch(rows: &[(RowKind, i32, Option<i32>)]) -> RecordBatch {
    let ids: Vec<Option<i32>> = rows.iter().map(|r| Some(r.1)).collect();
    let xs: Vec<Option<i32>> = rows.iter().map(|r| r.2).collect();
    let row_kinds: Vec<RowKind> = rows.iter().map(|r| r.0).collect();
    RecordBatch::try_new(
        Arc::new(input().arrow()),
        vec![ints(&ids), ints(&xs), kinds(&row_kinds)],
    )
    .unwrap()
}

/// Each row as text: its kind, then its INT values.
fn rows(batches: &[RecordBatch]) -> Vec<String> {
    let mut rows = Vec::new();
    for batch in batches {
        let last = batch.num_columns() - 1;
        assert_eq!(batch.schema().field(last).name(), ROW_KIND_COLUMN);
        let row_kinds = batch.column(last).as_primitive::<Int8Type>();
        for r in 0..batch.num_rows() {
            let mut row = vec![RowKind::from_byte(row_kinds.value(r)).unwrap().to_string()];
            for c in 0..last {
                let column = batch.column(c).as_primitive::<Int32Type>();
                if column.is_null(r) {
                    row.push("NULL".to_owned());
                } else {
                    row.push(column.value(r).to_string());
                }
            }
            rows.push(row.join(" "));
        }
    }
    rows
}

// ---------------------------------------------------------------------------
// Test sources

/// What a test source does.
#[derive(Clone)]
enum Behavior {
    /// Gives these batches, then ends.
    Batches(Vec<RecordBatch>),
    /// Never gives a batch; sets the flag when dropped.
    Pending(Arc<AtomicBool>),
    /// Fails on the first read.
    Fails,
    /// Panics on the first read.
    Panics,
    /// Gives `n` batches of one row: the time after a sleep of one second,
    /// and a random value below 100.
    Clocked(usize),
}

struct TestSource {
    behavior: Behavior,
    queue: VecDeque<RecordBatch>,
    env: Environment,
}

impl Drop for TestSource {
    fn drop(&mut self) {
        if let Behavior::Pending(dropped) = &self.behavior {
            dropped.store(true, Ordering::SeqCst);
        }
    }
}

impl Source for TestSource {
    fn next_batch(&mut self) -> BoxFuture<'_, Result<Option<RecordBatch>, BoxError>> {
        Box::pin(async move {
            match &mut self.behavior {
                Behavior::Batches(_) => Ok(self.queue.pop_front()),
                Behavior::Pending(_) => std::future::pending().await,
                Behavior::Fails => Err("the source cannot read".into()),
                Behavior::Panics => panic!("the source panics"),
                Behavior::Clocked(left) => {
                    if *left == 0 {
                        return Ok(None);
                    }
                    *left -= 1;
                    self.env.clock().sleep(Duration::from_secs(1)).await;
                    let now = i32::try_from(self.env.clock().now_millis()).unwrap();
                    let random = i32::try_from(self.env.random().next_u64() % 100).unwrap();
                    Ok(Some(batch(&[(RowKind::Insert, now, Some(random))])))
                }
            }
        })
    }
}

struct TestSourceFactory(Behavior);

impl SourceFactory for TestSourceFactory {
    fn create(&self, spec: TableSpec<'_>, env: &Environment) -> Result<Box<dyn Source>, BoxError> {
        assert_eq!(spec.schema, &input());
        assert_eq!(spec.table, SOURCE_TABLE);
        let queue = match &self.0 {
            Behavior::Batches(batches) => batches.iter().cloned().collect(),
            _ => VecDeque::new(),
        };
        Ok(Box::new(TestSource {
            behavior: self.0.clone(),
            queue,
            env: env.clone(),
        }))
    }
}

/// A source whose batches have a BIGINT where the table has an INT.
struct WrongTypes;

impl Source for WrongTypes {
    fn next_batch(&mut self) -> BoxFuture<'_, Result<Option<RecordBatch>, BoxError>> {
        let schema = Schema::new(vec![
            Field::new("id", ArrowType::Int64, false),
            Field::new("x", ArrowType::Int32, true),
            Field::new(ROW_KIND_COLUMN, ArrowType::Int8, false),
        ]);
        let ids: ArrayRef = Arc::new([Some(1_i64)].into_iter().collect::<Int64Array>());
        let batch = RecordBatch::try_new(
            Arc::new(schema),
            vec![ids, ints(&[Some(1)]), kinds(&[RowKind::Insert])],
        );
        Box::pin(std::future::ready(Ok(Some(batch.unwrap()))))
    }
}

impl SourceFactory for WrongTypes {
    fn create(&self, _: TableSpec<'_>, _: &Environment) -> Result<Box<dyn Source>, BoxError> {
        Ok(Box::new(Self))
    }
}

/// A connector whose factory always fails.
struct CannotStart;

impl SourceFactory for CannotStart {
    fn create(&self, _: TableSpec<'_>, _: &Environment) -> Result<Box<dyn Source>, BoxError> {
        Err("no source today".into())
    }
}

impl SinkFactory for CannotStart {
    fn create(&self, _: TableSpec<'_>, _: &Environment) -> Result<Box<dyn Sink>, BoxError> {
        Err("no sink today".into())
    }
}

// ---------------------------------------------------------------------------
// Test sinks

/// What a collecting sink received.
#[derive(Default)]
struct Collected {
    batches: Vec<RecordBatch>,
    finished: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SinkMode {
    Collect,
    FailWrite,
    FailFinish,
}

struct TestSink {
    mode: SinkMode,
    collected: Arc<Mutex<Collected>>,
}

impl Sink for TestSink {
    fn write(&mut self, batch: RecordBatch) -> BoxFuture<'_, Result<(), BoxError>> {
        let result = if self.mode == SinkMode::FailWrite {
            Err("the sink cannot write".into())
        } else {
            self.collected.lock().unwrap().batches.push(batch);
            Ok(())
        };
        Box::pin(std::future::ready(result))
    }

    fn finish(&mut self) -> BoxFuture<'_, Result<(), BoxError>> {
        let result = if self.mode == SinkMode::FailFinish {
            Err("the sink cannot finish".into())
        } else {
            self.collected.lock().unwrap().finished = true;
            Ok(())
        };
        Box::pin(std::future::ready(result))
    }
}

struct TestSinkFactory {
    mode: SinkMode,
    collected: Arc<Mutex<Collected>>,
}

impl SinkFactory for TestSinkFactory {
    fn create(&self, spec: TableSpec<'_>, _: &Environment) -> Result<Box<dyn Sink>, BoxError> {
        assert!(spec.options.contains_key("path"));
        Ok(Box::new(TestSink {
            mode: self.mode,
            collected: Arc::clone(&self.collected),
        }))
    }
}

// ---------------------------------------------------------------------------
// Plans

const SOURCE_TABLE: &str = "default_catalog.default_database.src";

fn expr(kind: ExprKind, data_type: SqlType) -> TypedExpr {
    TypedExpr { kind, data_type }
}

fn column(index: usize) -> TypedExpr {
    expr(ExprKind::Column(index), SqlType::Int)
}

fn int(value: i64) -> TypedExpr {
    expr(ExprKind::Literal(Some(Value::Integer(value))), SqlType::Int)
}

fn arithmetic(op: ArithmeticOp, left: TypedExpr, right: TypedExpr) -> TypedExpr {
    expr(
        ExprKind::Arithmetic {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        SqlType::Int,
    )
}

/// `x > 10`.
fn x_above_ten() -> TypedExpr {
    expr(
        ExprKind::Comparison {
            op: ComparisonOp::Gt,
            left: Box::new(column(1)),
            right: Box::new(int(10)),
        },
        SqlType::Boolean,
    )
}

fn source(connector: &str) -> NodeKind {
    NodeKind::Source {
        table: SOURCE_TABLE.to_owned(),
        connector: connector.to_owned(),
        options: BTreeMap::new(),
        schema: input(),
    }
}

fn sink(connector: &str, schema: RowSchema) -> NodeKind {
    NodeKind::Sink {
        table: "default_catalog.default_database.out".to_owned(),
        connector: connector.to_owned(),
        options: BTreeMap::from([("path".to_owned(), "out".to_owned())]),
        schema,
    }
}

fn ints_schema(columns: &[(&str, bool)]) -> RowSchema {
    RowSchema::new(
        columns
            .iter()
            .map(|&(name, nullable)| Column::new(name, SqlType::Int, nullable))
            .collect(),
    )
}

/// `source -> sink`, the sink with `schema`.
fn copy(source_connector: &str, sink_connector: &str, schema: RowSchema) -> Plan {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(source_connector));
    let k = builder.add_node(sink(sink_connector, schema));
    builder.connect(s, k, input());
    builder.build().unwrap()
}

/// `source -> Filter(x > 10) -> Project(id, x * 2 AS y, y2) -> sink`,
/// where `y2` is `x / divisor`.
fn filter_project(source_connector: &str, divisor: i64) -> Plan {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(source_connector));
    let f = builder.add_node(NodeKind::Filter {
        predicate: x_above_ten(),
    });
    let p = builder.add_node(NodeKind::Project {
        columns: vec![
            ("id".to_owned(), column(0)),
            (
                "y".to_owned(),
                arithmetic(ArithmeticOp::Multiply, column(1), int(2)),
            ),
            (
                "z".to_owned(),
                arithmetic(ArithmeticOp::Divide, column(1), int(divisor)),
            ),
        ],
    });
    let projected = ints_schema(&[("id", false), ("y", true), ("z", true)]);
    let k = builder.add_node(sink("collect", projected.clone()));
    builder.connect(s, f, input());
    builder.connect(f, p, input());
    builder.connect(p, k, projected);
    builder.build().unwrap()
}

// ---------------------------------------------------------------------------
// Running

/// A registry with the test connectors; the sinks share `collected`.
fn registry(source: Behavior, collected: &Arc<Mutex<Collected>>) -> ConnectorRegistry {
    let mut registry = ConnectorRegistry::new();
    registry.add_source("test", TestSourceFactory(source));
    registry.add_source("wrong-types", WrongTypes);
    registry.add_source("cannot-start", CannotStart);
    for (name, mode) in [
        ("collect", SinkMode::Collect),
        ("fail-write", SinkMode::FailWrite),
        ("fail-finish", SinkMode::FailFinish),
    ] {
        registry.add_sink(
            name,
            TestSinkFactory {
                mode,
                collected: Arc::clone(collected),
            },
        );
    }
    registry.add_sink("cannot-start", CannotStart);
    registry
}

fn env() -> Environment {
    Environment::new(
        Arc::new(ManualClock::new(0)),
        Arc::new(SeededRandom::new(7)),
    )
}

/// Runs `plan` with a test source that behaves as `behavior`, and returns
/// the result and what the sinks received.
fn run(plan: Plan, behavior: Behavior) -> (Result<(), RuntimeError>, Collected) {
    let collected = Arc::new(Mutex::new(Collected::default()));
    let job = Job::new(plan, &registry(behavior, &collected), &env()).unwrap();
    let result = job.run_blocking();
    let collected = std::mem::take(&mut *collected.lock().unwrap());
    (result, collected)
}

fn start_error(plan: Plan) -> RuntimeError {
    let collected = Arc::new(Mutex::new(Collected::default()));
    let registry = registry(Behavior::Fails, &collected);
    Job::new(plan, &registry, &env()).err().unwrap()
}

fn three_batches() -> Behavior {
    use RowKind::{Delete, Insert, UpdateAfter, UpdateBefore};
    Behavior::Batches(vec![
        batch(&[
            (Insert, 1, Some(5)),
            (Insert, 2, Some(20)),
            (Insert, 3, None),
        ]),
        batch(&[]),
        batch(&[
            (UpdateBefore, 2, Some(20)),
            (UpdateAfter, 2, Some(30)),
            (Delete, 4, Some(11)),
            (Insert, 5, Some(-1)),
        ]),
    ])
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn rows_reach_the_sink_in_order_with_their_kinds() {
    let (result, collected) = run(filter_project("test", 3), three_batches());
    result.unwrap();
    assert!(collected.finished);
    assert_eq!(
        rows(&collected.batches),
        ["+I 2 40 6", "-U 2 40 6", "+U 2 60 10", "-D 4 22 3"]
    );
    // The sink gets the table's column names.
    let schema = collected.batches[0].schema();
    let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    assert_eq!(names, ["id", "y", "z", ROW_KIND_COLUMN]);
}

#[test]
fn a_sink_gets_every_row_as_the_source_reads_it() {
    let (result, collected) = run(
        copy("test", "collect", ints_schema(&[("a", true), ("b", true)])),
        three_batches(),
    );
    result.unwrap();
    assert!(collected.finished);
    assert_eq!(
        rows(&collected.batches),
        [
            "+I 1 5",
            "+I 2 20",
            "+I 3 NULL",
            "-U 2 20",
            "+U 2 30",
            "-D 4 11",
            "+I 5 -1"
        ]
    );
    assert_eq!(collected.batches[0].schema().field(0).name(), "a");
}

#[test]
fn a_source_can_feed_two_sinks() {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source("test"));
    let a = builder.add_node(sink("collect", input()));
    let b = builder.add_node(sink("collect", input()));
    builder.connect(s, a, input());
    builder.connect(s, b, input());
    let (result, collected) = run(builder.build().unwrap(), three_batches());
    result.unwrap();
    // Both sinks write to one list; each row comes twice.
    assert_eq!(rows(&collected.batches).len(), 14);
}

#[test]
fn an_empty_source_finishes_the_sink() {
    let (result, collected) = run(filter_project("test", 3), Behavior::Batches(Vec::new()));
    result.unwrap();
    assert!(collected.finished);
    assert_eq!(rows(&collected.batches), Vec::<String>::new());
}

#[test]
fn a_division_by_zero_stops_the_job_and_every_task() {
    // Two pipelines: one fails, the other waits on a source that never
    // ends, so the job ends only if its tasks are cancelled.
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source("test"));
    let p = builder.add_node(NodeKind::Project {
        columns: vec![(
            "z".to_owned(),
            arithmetic(ArithmeticOp::Divide, column(0), int(0)),
        )],
    });
    let k = builder.add_node(sink("collect", ints_schema(&[("z", true)])));
    let waiting = builder.add_node(source("pending"));
    let waiting_sink = builder.add_node(sink("collect", input()));
    builder.connect(s, p, input());
    builder.connect(p, k, ints_schema(&[("z", true)]));
    builder.connect(waiting, waiting_sink, input());
    let plan = builder.build().unwrap();

    let dropped = Arc::new(AtomicBool::new(false));
    let collected = Arc::new(Mutex::new(Collected::default()));
    let mut registry = registry(three_batches(), &collected);
    registry.add_source(
        "pending",
        TestSourceFactory(Behavior::Pending(Arc::clone(&dropped))),
    );
    let error = Job::new(plan, &registry, &env())
        .unwrap()
        .run_blocking()
        .unwrap_err();

    assert_eq!(error.node(), Some(p));
    let RuntimeError::Eval {
        kind, error: eval, ..
    } = &error
    else {
        panic!("{error}");
    };
    assert_eq!(*kind, "Project");
    assert_eq!(eval.kind(), EvalErrorKind::JobFails);
    assert!(std::error::Error::source(&error).is_some());
    assert!(
        error
            .to_string()
            .starts_with("#1 Project: the job fails, as in Flink: ")
    );
    assert!(dropped.load(Ordering::SeqCst));
    let collected = collected.lock().unwrap();
    assert!(!collected.finished);
    assert_eq!(rows(&collected.batches), Vec::<String>::new());
}

#[test]
fn an_error_in_a_filter_stops_the_job() {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source("test"));
    let f = builder.add_node(NodeKind::Filter {
        predicate: expr(
            ExprKind::Comparison {
                op: ComparisonOp::Gt,
                left: Box::new(arithmetic(ArithmeticOp::Modulo, column(0), int(0))),
                right: Box::new(int(1)),
            },
            SqlType::Boolean,
        ),
    });
    let k = builder.add_node(sink("collect", input()));
    builder.connect(s, f, input());
    builder.connect(f, k, input());
    let (result, collected) = run(builder.build().unwrap(), three_batches());
    let error = result.unwrap_err();
    assert_eq!(error.node(), Some(f));
    assert!(matches!(error, RuntimeError::Eval { kind: "Filter", .. }));
    assert!(!collected.finished);
}

#[test]
fn a_sink_that_cannot_write_stops_the_job() {
    let (result, collected) = run(copy("test", "fail-write", input()), three_batches());
    let error = result.unwrap_err();
    assert_eq!(error.node().map(NodeId::get), Some(1));
    assert_eq!(error.to_string(), "#1 Sink: the sink cannot write");
    assert!(!collected.finished);
}

#[test]
fn a_sink_that_cannot_finish_fails_the_job() {
    let (result, collected) = run(copy("test", "fail-finish", input()), three_batches());
    assert_eq!(
        result.unwrap_err().to_string(),
        "#1 Sink: the sink cannot finish"
    );
    assert_eq!(rows(&collected.batches).len(), 7);
}

#[test]
fn a_source_that_cannot_read_stops_the_job() {
    let (result, collected) = run(filter_project("test", 3), Behavior::Fails);
    let error = result.unwrap_err();
    assert_eq!(error.to_string(), "#0 Source: the source cannot read");
    assert!(matches!(
        error,
        RuntimeError::Connector { kind: "Source", .. }
    ));
    assert!(!collected.finished);
}

#[test]
fn a_panic_in_a_task_stops_the_job() {
    let (result, _) = run(filter_project("test", 3), Behavior::Panics);
    let error = result.unwrap_err();
    assert_eq!(error.to_string(), "#0 Source: the task panicked");
    assert!(matches!(
        error,
        RuntimeError::Panicked { kind: "Source", .. }
    ));
}

#[test]
fn a_batch_with_other_types_than_the_source_table_stops_the_job() {
    let (result, _) = run(copy("wrong-types", "collect", input()), three_batches());
    let error = result.unwrap_err();
    assert_eq!(error.node().map(NodeId::get), Some(0));
    assert!(matches!(error, RuntimeError::Batch { kind: "Source", .. }));
    assert!(
        error
            .to_string()
            .starts_with("#0 Source: a batch does not fit the plan: ")
    );
}

#[test]
fn a_null_in_a_not_null_sink_column_stops_the_job() {
    let (result, collected) = run(
        copy(
            "test",
            "collect",
            ints_schema(&[("id", false), ("x", false)]),
        ),
        three_batches(),
    );
    let error = result.unwrap_err();
    assert!(matches!(error, RuntimeError::Batch { kind: "Sink", .. }));
    assert!(!collected.finished);
}

#[test]
fn a_connector_missing_from_the_registry_is_an_error() {
    let error = start_error(copy("nope", "collect", input()));
    assert_eq!(error.to_string(), "#0 Source: there is no connector 'nope'");
    let error = start_error(copy("test", "nope", input()));
    assert_eq!(error.to_string(), "#1 Sink: there is no connector 'nope'");
    assert_eq!(error.node().map(NodeId::get), Some(1));
}

#[test]
fn a_factory_that_fails_is_an_error() {
    let error = start_error(copy("cannot-start", "collect", input()));
    assert_eq!(error.to_string(), "#0 Source: no source today");
    let error = start_error(copy("test", "cannot-start", input()));
    assert_eq!(error.to_string(), "#1 Sink: no sink today");
}

#[test]
fn time_and_randomness_come_from_the_environment() {
    let run_once = || {
        let collected = Arc::new(Mutex::new(Collected::default()));
        let env = Environment::new(
            Arc::new(ManualClock::new(5_000)),
            Arc::new(SeededRandom::new(42)),
        );
        let registry = registry(Behavior::Clocked(3), &collected);
        Job::new(copy("test", "collect", input()), &registry, &env)
            .unwrap()
            .run_blocking()
            .unwrap();
        rows(&collected.lock().unwrap().batches)
    };
    let first = run_once();
    // Each read sleeps one second of the manual clock.
    let times: Vec<&str> = first
        .iter()
        .map(|row| row.split(' ').nth(1).unwrap())
        .collect();
    assert_eq!(times, ["6000", "7000", "8000"]);
    assert_eq!(first, run_once());
}
