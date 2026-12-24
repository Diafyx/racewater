//! The text, node and cause of each runtime error, and the registry.

// A failure in a test is a panic.
#![allow(clippy::unwrap_used)]

use std::error::Error;

use racewater_runtime::{ConnectorRegistry, RuntimeError};

#[test]
fn an_error_without_a_node_is_a_start_error() {
    let error = RuntimeError::Start(std::io::Error::other("no threads"));
    assert_eq!(error.node(), None);
    assert_eq!(error.to_string(), "the runtime could not start: no threads");
    assert_eq!(error.source().unwrap().to_string(), "no threads");
}

#[test]
fn only_errors_with_a_cause_have_a_source() {
    let unknown = RuntimeError::UnknownConnector {
        node: node(),
        kind: "Source",
        connector: "kafka".to_owned(),
    };
    assert!(unknown.source().is_none());
    let error = RuntimeError::Connector {
        node: node(),
        kind: "Sink",
        error: "disk full".into(),
    };
    assert_eq!(error.source().unwrap().to_string(), "disk full");
    let batch = RuntimeError::Batch {
        node: node(),
        kind: "Sink",
        error: arrow_schema::ArrowError::InvalidArgumentError("x".to_owned()),
    };
    assert!(batch.source().is_some());
    assert_eq!(
        batch.to_string(),
        "#0 Sink: a batch does not fit the plan: Invalid argument error: x"
    );
    let panicked = RuntimeError::Panicked {
        node: node(),
        kind: "Filter",
    };
    assert!(panicked.source().is_none());
}

#[test]
fn an_empty_registry_has_no_connector() {
    let registry = ConnectorRegistry::new();
    assert!(registry.source("datagen").is_none());
    assert!(registry.sink("print").is_none());
}

/// The id of the first node of a plan.
fn node() -> racewater_plan::NodeId {
    let mut builder = racewater_plan::PlanBuilder::new();
    builder.add_node(racewater_plan::NodeKind::Filter {
        predicate: racewater_functions::TypedExpr {
            kind: racewater_functions::ExprKind::Literal(None),
            data_type: racewater_sql::types::SqlType::Boolean,
        },
    })
}
