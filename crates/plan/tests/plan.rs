//! Plans built through the public API: a well formed plan and its text,
//! each reason a plan is rejected, the row kinds and the Arrow schema of a
//! batch.

// A failure in a test is a panic.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use arrow_schema::{DataType as ArrowType, Field, Schema};
use racewater_functions::rules::{ArithmeticOp, ComparisonOp};
use racewater_functions::{ExprKind, TypedExpr, Value};
use racewater_plan::{
    Column, NodeId, NodeKind, Partitioning, Plan, PlanBuilder, PlanError, ROW_KIND_COLUMN, RowKind,
    RowSchema,
};
use racewater_sql::types::SqlType;

const PRICE: SqlType = SqlType::Decimal {
    precision: 10,
    scale: 2,
};
const DOUBLED: SqlType = SqlType::Decimal {
    precision: 20,
    scale: 2,
};
const ORDERS: &str = "default_catalog.default_database.orders";
const OUT: &str = "default_catalog.default_database.out";

fn expr(kind: ExprKind, data_type: SqlType) -> TypedExpr {
    TypedExpr { kind, data_type }
}

fn column(index: usize, data_type: SqlType) -> TypedExpr {
    expr(ExprKind::Column(index), data_type)
}

fn int(value: i64) -> TypedExpr {
    expr(ExprKind::Literal(Some(Value::Integer(value))), SqlType::Int)
}

fn boxed(e: TypedExpr) -> Box<TypedExpr> {
    Box::new(e)
}

fn schema(columns: &[(&str, SqlType, bool)]) -> RowSchema {
    RowSchema::new(
        columns
            .iter()
            .map(|&(name, ty, nullable)| Column::new(name, ty, nullable))
            .collect(),
    )
}

fn orders() -> RowSchema {
    schema(&[("id", SqlType::Int, false), ("price", PRICE, true)])
}

fn source(schema: RowSchema) -> NodeKind {
    NodeKind::Source {
        table: ORDERS.to_owned(),
        connector: "datagen".to_owned(),
        options: BTreeMap::from([("number-of-rows".to_owned(), "10".to_owned())]),
        schema,
    }
}

fn sink(schema: RowSchema) -> NodeKind {
    NodeKind::Sink {
        table: OUT.to_owned(),
        connector: "print".to_owned(),
        options: BTreeMap::new(),
        schema,
    }
}

/// `price > 10`, over [`orders`].
fn price_above_ten() -> TypedExpr {
    expr(
        ExprKind::Comparison {
            op: ComparisonOp::Gt,
            left: boxed(column(1, PRICE)),
            right: boxed(int(10)),
        },
        SqlType::Boolean,
    )
}

/// `id, price * 2 AS double_price`, over [`orders`].
fn id_and_double_price() -> Vec<(String, TypedExpr)> {
    vec![
        ("id".to_owned(), column(0, SqlType::Int)),
        (
            "double_price".to_owned(),
            expr(
                ExprKind::Arithmetic {
                    op: ArithmeticOp::Multiply,
                    left: boxed(column(1, PRICE)),
                    right: boxed(int(2)),
                },
                DOUBLED,
            ),
        ),
    ]
}

fn projected() -> RowSchema {
    schema(&[("id", SqlType::Int, false), ("double_price", DOUBLED, true)])
}

/// The nodes of a datagen, filter, project, print plan, with no edges yet.
fn four_nodes(builder: &mut PlanBuilder) -> [NodeId; 4] {
    [
        builder.add_node(source(orders())),
        builder.add_node(NodeKind::Filter {
            predicate: price_above_ten(),
        }),
        builder.add_node(NodeKind::Project {
            columns: id_and_double_price(),
        }),
        builder.add_node(sink(schema(&[
            ("id", SqlType::Int, true),
            ("double_price", DOUBLED, true),
        ]))),
    ]
}

fn chain() -> PlanBuilder {
    let mut builder = PlanBuilder::new();
    let [s, f, p, k] = four_nodes(&mut builder);
    builder.connect(s, f, orders());
    builder.connect(f, p, orders());
    builder.connect(p, k, projected());
    builder
}

fn rejected(builder: PlanBuilder) -> PlanError {
    builder.build().unwrap_err()
}

/// Checks the error's text and the node it names.
fn check(error: &PlanError, node: Option<u32>, text: &str) {
    assert_eq!(error.to_string(), text);
    assert_eq!(error.node().map(NodeId::get), node);
}

#[test]
fn a_datagen_filter_project_print_plan_is_built() {
    let plan = chain().build().unwrap();
    assert_eq!(
        plan.to_string(),
        "#0 Source datagen default_catalog.default_database.orders \
         [id INT NOT NULL, price DECIMAL(10, 2)] {number-of-rows=10}\n\
         #1 Filter ($1 > 10) <- #0\n\
         #2 Project [id = $0, double_price = ($1 * 2)] <- #1\n\
         #3 Sink print default_catalog.default_database.out \
         [id INT, double_price DECIMAL(20, 2)] <- #2\n"
    );
    let ids: Vec<u32> = plan.topological_order().iter().map(|id| id.get()).collect();
    assert_eq!(ids, [0, 1, 2, 3]);
    assert_eq!(plan.nodes().len(), 4);
    assert_eq!(plan.edges().len(), 3);
    for (i, node) in plan.nodes().iter().enumerate() {
        assert_eq!(node.id.get() as usize, i);
        assert_eq!(node.parallelism, 1);
        assert_eq!(plan.node(node.id), Some(node));
    }
    let filter = plan.nodes()[1].id;
    assert_eq!(filter.to_string(), "#1");
    assert_eq!(plan.node(filter).unwrap().kind.name(), "Filter");
    let input: Vec<_> = plan.inputs(filter).collect();
    assert_eq!(input.len(), 1);
    assert_eq!(input[0].from.get(), 0);
    assert_eq!(input[0].schema, orders());
    assert_eq!(input[0].partitioning, Partitioning::Forward);
    let output: Vec<_> = plan.outputs(filter).collect();
    assert_eq!(output.len(), 1);
    assert_eq!(output[0].to.get(), 2);
    let mut other = PlanBuilder::new();
    four_nodes(&mut other);
    let missing = other.add_node(source(orders()));
    assert_eq!(plan.node(missing), None);
}

#[test]
fn nodes_come_in_topological_order_smallest_id_first() {
    // The sink is added first, and a second branch reads the same source.
    let mut builder = PlanBuilder::new();
    let k = builder.add_node(sink(orders()));
    let s = builder.add_node(source(orders()));
    let k2 = builder.add_node(sink(orders()));
    builder.connect(s, k2, orders());
    builder.connect(s, k, orders());
    let plan = builder.build().unwrap();
    let ids: Vec<u32> = plan.topological_order().iter().map(|id| id.get()).collect();
    assert_eq!(ids, [1, 0, 2]);
    assert!(plan.to_string().starts_with("#1 Source"));
    assert!(plan.to_string().ends_with(
        "#2 Sink print default_catalog.default_database.out \
         [id INT NOT NULL, price DECIMAL(10, 2)] <- #1\n"
    ));
}

#[test]
fn a_project_may_make_its_columns_not_null_and_a_sink_takes_other_names() {
    let mut builder = PlanBuilder::new();
    let [s, f, p, k] = four_nodes(&mut builder);
    builder.connect(s, f, orders());
    builder.connect(f, p, orders());
    builder.connect(
        p,
        k,
        schema(&[
            ("id", SqlType::Int, false),
            ("double_price", DOUBLED, false),
        ]),
    );
    assert!(builder.build().is_ok());

    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let k = builder.add_node(sink(schema(&[
        ("a", SqlType::Int, true),
        ("b", PRICE, false),
    ])));
    builder.connect(s, k, orders());
    assert!(builder.build().is_ok());
}

#[test]
fn row_kinds_have_flink_bytes_and_short_strings() {
    let expected = [(0, "+I"), (1, "-U"), (2, "+U"), (3, "-D")];
    for (kind, (byte, text)) in RowKind::ALL.into_iter().zip(expected) {
        assert_eq!(kind.to_byte(), byte);
        assert_eq!(RowKind::from_byte(byte), Some(kind));
        assert_eq!(kind.short_string(), text);
        assert_eq!(kind.to_string(), text);
    }
    assert_eq!(RowKind::from_byte(4), None);
    assert_eq!(RowKind::from_byte(-1), None);
}

#[test]
fn a_batch_has_the_row_kind_column_last() {
    let schema = schema(&[
        ("id", SqlType::Int, false),
        ("price", PRICE, true),
        ("name", SqlType::Char(3), true),
    ]);
    assert_eq!(
        schema.arrow(),
        Schema::new(vec![
            Field::new("id", ArrowType::Int32, false),
            Field::new("price", ArrowType::Decimal128(10, 2), true),
            Field::new("name", ArrowType::Utf8, true),
            Field::new(ROW_KIND_COLUMN, ArrowType::Int8, false),
        ])
    );
    assert_eq!(
        RowSchema::default().arrow(),
        Schema::new(vec![Field::new("$row_kind", ArrowType::Int8, false)])
    );
    assert_eq!(RowSchema::default().to_string(), "[]");
}

#[test]
fn an_edge_to_a_node_of_another_builder_is_rejected() {
    let mut builder = chain();
    let mut other = PlanBuilder::new();
    four_nodes(&mut other);
    let stranger = other.add_node(source(orders()));
    builder.connect(stranger, stranger, orders());
    check(
        &rejected(builder),
        Some(4),
        "an edge names node #4, which the plan does not have",
    );
    let mut builder = chain();
    builder.connect(chain_ids()[0], stranger, orders());
    check(
        &rejected(builder),
        Some(4),
        "an edge names node #4, which the plan does not have",
    );
}

#[test]
fn a_plan_without_a_source_or_a_sink_is_rejected() {
    let mut builder = PlanBuilder::new();
    builder.add_node(sink(orders()));
    check(&rejected(builder), None, "the plan has no source");
    let mut builder = PlanBuilder::new();
    builder.add_node(source(orders()));
    check(&rejected(builder), None, "the plan has no sink");
    check(
        &rejected(PlanBuilder::new()),
        None,
        "the plan has no source",
    );
}

#[test]
fn a_parallelism_other_than_one_is_rejected() {
    let mut builder = chain();
    builder.add_node_with_parallelism(sink(orders()), 2);
    check(
        &rejected(builder),
        Some(4),
        "#4 Sink: a parallelism of 2 is not supported yet",
    );
    let mut builder = PlanBuilder::new();
    builder.add_node_with_parallelism(source(orders()), 0);
    check(
        &rejected(builder),
        Some(0),
        "#0 Source: a parallelism of 0 is not valid; it must be at least 1",
    );
}

#[test]
fn reserved_and_duplicate_column_names_are_rejected() {
    let mut builder = PlanBuilder::new();
    builder.add_node(source(schema(&[(ROW_KIND_COLUMN, SqlType::Int, true)])));
    check(
        &rejected(builder),
        Some(0),
        "#0 Source: the column name `$row_kind` is kept for the row kind",
    );
    let mut builder = PlanBuilder::new();
    builder.add_node(NodeKind::Project {
        columns: vec![("a".to_owned(), int(1)), ("a".to_owned(), int(2))],
    });
    check(
        &rejected(builder),
        Some(0),
        "#0 Project: more than one column is named `a`",
    );
    let mut builder = PlanBuilder::new();
    builder.add_node(sink(schema(&[
        ("x", SqlType::Int, true),
        ("x", SqlType::Int, true),
    ])));
    check(
        &rejected(builder),
        Some(0),
        "#0 Sink: more than one column is named `x`",
    );
}

#[test]
fn each_node_must_have_its_inputs_and_outputs() {
    // A source with an input.
    let mut builder = chain();
    builder.connect(chain_ids()[1], chain_ids()[0], orders());
    check(
        &rejected(builder),
        Some(0),
        "#0 Source: has 1 inputs, but must have 0",
    );
    // A filter with no input.
    let mut builder = PlanBuilder::new();
    let [s, _, p, k] = four_nodes(&mut builder);
    builder.connect(s, p, orders());
    builder.connect(p, k, projected());
    check(
        &rejected(builder),
        Some(1),
        "#1 Filter: has 0 inputs, but must have 1",
    );
    // A sink with two inputs.
    let mut builder = chain();
    builder.connect(chain_ids()[0], chain_ids()[3], orders());
    check(
        &rejected(builder),
        Some(3),
        "#3 Sink: has 2 inputs, but must have 1",
    );
    // A sink with an output.
    let mut builder = chain();
    let k2 = builder.add_node(sink(projected()));
    builder.connect(chain_ids()[3], k2, projected());
    check(
        &rejected(builder),
        Some(3),
        "#3 Sink: has 1 outputs, but a sink has none",
    );
    // A source that feeds nothing.
    let mut builder = chain();
    builder.add_node(source(orders()));
    check(
        &rejected(builder),
        Some(4),
        "#4 Source: has no output, so its rows go nowhere",
    );
}

/// The ids [`chain`] gives its nodes.
fn chain_ids() -> [NodeId; 4] {
    four_nodes(&mut PlanBuilder::new())
}

#[test]
fn a_cycle_is_rejected() {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let k = builder.add_node(sink(orders()));
    let a = builder.add_node(NodeKind::Filter {
        predicate: price_above_ten(),
    });
    let b = builder.add_node(NodeKind::Filter {
        predicate: price_above_ten(),
    });
    builder.connect(s, k, orders());
    builder.connect(a, b, orders());
    builder.connect(b, a, orders());
    check(&rejected(builder), Some(2), "#2 Filter: is part of a cycle");
}

#[test]
fn a_filter_predicate_must_be_boolean() {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let f = builder.add_node(NodeKind::Filter {
        predicate: column(0, SqlType::Int),
    });
    let k = builder.add_node(sink(orders()));
    builder.connect(s, f, orders());
    builder.connect(f, k, orders());
    check(
        &rejected(builder),
        Some(1),
        "#1 Filter: the predicate is INT, not BOOLEAN",
    );
}

/// A source of [`orders`], then a project of `columns`, then a sink of what
/// the project gives.
fn project(columns: Vec<(String, TypedExpr)>, output: RowSchema) -> PlanBuilder {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let p = builder.add_node(NodeKind::Project { columns });
    let k = builder.add_node(sink(output.clone()));
    builder.connect(s, p, orders());
    builder.connect(p, k, output);
    builder
}

#[test]
fn an_expression_must_read_columns_its_input_has() {
    let builder = project(
        vec![("x".to_owned(), column(2, SqlType::Int))],
        schema(&[("x", SqlType::Int, true)]),
    );
    check(
        &rejected(builder),
        Some(1),
        "#1 Project: reads column $2, but its input has 2 columns",
    );
    let builder = project(
        vec![("x".to_owned(), column(1, SqlType::Int))],
        schema(&[("x", SqlType::Int, true)]),
    );
    check(
        &rejected(builder),
        Some(1),
        "#1 Project: reads column $1 as INT, but it is DECIMAL(10, 2)",
    );
}

#[test]
fn an_edge_must_carry_what_its_node_produces() {
    // A source whose edge drops a column.
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let k = builder.add_node(sink(schema(&[("id", SqlType::Int, false)])));
    builder.connect(s, k, schema(&[("id", SqlType::Int, false)]));
    check(
        &rejected(builder),
        Some(0),
        "#0 Source: produces [id INT NOT NULL, price DECIMAL(10, 2)], \
         but its edge to #1 has [id INT NOT NULL]",
    );
    // A filter whose edge changes the nullability.
    let mut builder = PlanBuilder::new();
    let [s, f, p, k] = four_nodes(&mut builder);
    builder.connect(s, f, orders());
    builder.connect(
        f,
        p,
        schema(&[("id", SqlType::Int, true), ("price", PRICE, true)]),
    );
    builder.connect(p, k, projected());
    check(
        &rejected(builder),
        Some(1),
        "#1 Filter: produces [id INT NOT NULL, price DECIMAL(10, 2)], \
         but its edge to #2 has [id INT, price DECIMAL(10, 2)]",
    );
    // A project whose edge renames a column.
    let builder = project(
        id_and_double_price(),
        schema(&[("id", SqlType::Int, false), ("total", DOUBLED, true)]),
    );
    check(
        &rejected(builder),
        Some(1),
        "#1 Project: produces [id INT NOT NULL, double_price DECIMAL(20, 2)], \
         but its edge to #2 has [id INT NOT NULL, total DECIMAL(20, 2)]",
    );
    // A project whose edge has fewer columns.
    let builder = project(
        id_and_double_price(),
        schema(&[("id", SqlType::Int, false)]),
    );
    check(
        &rejected(builder),
        Some(1),
        "#1 Project: produces [id INT NOT NULL, double_price DECIMAL(20, 2)], \
         but its edge to #2 has [id INT NOT NULL]",
    );
}

#[test]
fn a_sink_must_receive_the_types_of_its_table() {
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let k = builder.add_node(sink(schema(&[
        ("id", SqlType::BigInt, true),
        ("price", PRICE, true),
    ])));
    builder.connect(s, k, orders());
    check(
        &rejected(builder),
        Some(1),
        "#1 Sink: receives [id INT NOT NULL, price DECIMAL(10, 2)], \
         but its table has the types of [id BIGINT, price DECIMAL(10, 2)]",
    );
    let mut builder = PlanBuilder::new();
    let s = builder.add_node(source(orders()));
    let k = builder.add_node(sink(schema(&[("id", SqlType::Int, false)])));
    builder.connect(s, k, orders());
    check(
        &rejected(builder),
        Some(1),
        "#1 Sink: receives [id INT NOT NULL, price DECIMAL(10, 2)], \
         but its table has the types of [id INT NOT NULL]",
    );
}

#[test]
fn a_plan_error_is_an_error() {
    let error: Box<dyn std::error::Error> = Box::new(PlanError::NoSink);
    assert_eq!(error.to_string(), "the plan has no sink");
    let plan: Result<Plan, _> = chain().build();
    assert!(plan.is_ok());
}
