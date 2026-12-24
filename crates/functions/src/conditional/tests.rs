// Test code: a failure is a panic.
#![allow(clippy::unwrap_used)]

use racewater_sql::ast::{Expr, Ident, Literal, ObjectName};
use racewater_sql::types::SqlType;
use racewater_sql::{ErrorKind, Location, Span};

use super::{bind_form, case, function, in_list};
use crate::expr::{Columns, ExprKind, Value};

fn span() -> Span {
    Span::new(Location::new(1, 1), Location::new(1, 9))
}

fn columns() -> Columns {
    Columns::new(vec![("i".to_owned(), SqlType::Int)])
}

fn ident(name: &str) -> Ident {
    Ident {
        value: name.to_owned(),
        quoted: false,
        span: span(),
    }
}

fn column() -> Expr {
    Expr::Column(ObjectName {
        parts: vec![ident("i")],
        span: span(),
    })
}

fn one() -> Expr {
    Expr::Literal {
        value: Literal::Number("1".to_owned()),
        span: span(),
    }
}

// The parser never makes these trees; binding still answers.

#[test]
fn bind_form_binds_any_other_expression_as_usual() {
    let typed = bind_form(&column(), &columns()).unwrap();
    assert_eq!(typed.kind, ExprKind::Column(0));
    assert_eq!(typed.data_type, SqlType::Int);
}

#[test]
fn an_empty_in_list_is_invalid() {
    let error = in_list(&column(), &[], false, span(), &columns()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    assert_eq!(error.message(), "IN needs at least one value");
}

#[test]
fn functions_with_no_arguments_are_invalid() {
    for name in ["COALESCE", "GREATEST", "LEAST"] {
        let error = function(&ident(name), &[], span(), &columns()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid);
        assert_eq!(error.message(), format!("{name} takes at least 1 argument"));
    }
}

#[test]
fn case_with_only_else_is_the_else() {
    let typed = case(None, &[], Some(&one()), span(), &columns()).unwrap();
    assert_eq!(typed.data_type, SqlType::Int);
    let array = crate::eval::evaluate_rows(&typed, &[], 2).unwrap();
    assert_eq!(array.len(), 2);
    assert_eq!(
        crate::eval::compute(&typed, &[], &[true]).unwrap(),
        [Some(Value::Integer(1))]
    );
}
