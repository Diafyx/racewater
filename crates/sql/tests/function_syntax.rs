//! The special syntax of Flink's built-in functions: the exact tree of each
//! form, with its spans, and the forms Flink does not accept.
//!
//! Each expression is written on line 2 of its statement, so a column in a
//! span is the position in the expression's text.

use racewater_sql::ast::{
    BinaryOp, DataType, Expr, Ident, Literal, ObjectName, SelectItem, Statement, TrimSide, Truth,
    UnaryOp, When,
};
use racewater_sql::{ErrorKind, Location, Span, parse};

fn statement(sql: &str) -> String {
    format!("INSERT INTO s SELECT\n{sql}\nFROM t")
}

fn expr(sql: &str) -> Expr {
    let parsed = parse(&statement(sql))
        .pop()
        .unwrap_or_else(|| panic!("{sql}: no statement"));
    let Ok(Statement::Insert(insert)) = parsed else {
        panic!("{sql}: {parsed:?}");
    };
    match insert.query.items.into_iter().next() {
        Some(SelectItem::Expr { expr, .. }) => expr,
        other => panic!("{sql}: {other:?}"),
    }
}

/// The message and the position of the error that `sql` gives.
fn error(sql: &str) -> (String, Location) {
    let parsed = parse(&statement(sql))
        .pop()
        .unwrap_or_else(|| panic!("{sql}: no statement"));
    let Err(error) = parsed else {
        panic!("{sql} parsed: {parsed:?}");
    };
    assert_eq!(error.kind(), ErrorKind::NotSupported, "{sql}");
    (error.message().to_owned(), error.span().start)
}

fn at(start: u64, end: u64) -> Span {
    Span::new(Location::new(2, start), Location::new(2, end))
}

fn ident(name: &str, start: u64) -> Ident {
    Ident {
        value: name.to_owned(),
        quoted: false,
        span: at(start, start + name.len() as u64),
    }
}

fn col(name: &str, start: u64) -> Expr {
    let ident = ident(name, start);
    Expr::Column(ObjectName {
        span: ident.span,
        parts: vec![ident],
    })
}

fn boxed_col(name: &str, start: u64) -> Box<Expr> {
    Box::new(col(name, start))
}

fn num(text: &str, start: u64) -> Expr {
    Expr::Literal {
        value: Literal::Number(text.to_owned()),
        span: at(start, start + text.len() as u64),
    }
}

fn boxed_num(text: &str, start: u64) -> Box<Expr> {
    Box::new(num(text, start))
}

/// A string literal; `start` is the position of its opening quote.
fn string(text: &str, start: u64) -> Expr {
    Expr::Literal {
        value: Literal::String(text.to_owned()),
        span: at(start, start + text.len() as u64 + 2),
    }
}

fn boxed_string(text: &str, start: u64) -> Box<Expr> {
    Box::new(string(text, start))
}

#[test]
fn simple_case() {
    assert_eq!(
        expr("CASE a WHEN 1 THEN 'x' WHEN 2 THEN 'y' ELSE 'z' END"),
        Expr::Case {
            operand: Some(boxed_col("a", 6)),
            whens: vec![
                When {
                    condition: num("1", 13),
                    result: string("x", 20),
                    span: at(8, 23),
                },
                When {
                    condition: num("2", 29),
                    result: string("y", 36),
                    span: at(24, 39),
                },
            ],
            else_result: Some(boxed_string("z", 45)),
            span: at(1, 52),
        }
    );
}

#[test]
fn searched_case() {
    assert_eq!(
        expr("CASE WHEN (a > 1) THEN -a END"),
        Expr::Case {
            operand: None,
            whens: vec![When {
                condition: Expr::Binary {
                    left: boxed_col("a", 12),
                    op: BinaryOp::Gt,
                    right: boxed_num("1", 16),
                    span: at(12, 17),
                },
                result: Expr::Unary {
                    op: UnaryOp::Minus,
                    expr: boxed_col("a", 25),
                    span: at(24, 26),
                },
                span: at(6, 26),
            }],
            else_result: None,
            span: at(1, 30),
        }
    );
}

#[test]
fn like_and_similar_to() {
    assert_eq!(
        expr("a NOT LIKE 'x!%' ESCAPE '!'"),
        Expr::Like {
            expr: boxed_col("a", 1),
            pattern: boxed_string("x!%", 12),
            escape: Some(boxed_string("!", 25)),
            negated: true,
            span: at(1, 28),
        }
    );
    assert_eq!(
        expr("a LIKE 'x'"),
        Expr::Like {
            expr: boxed_col("a", 1),
            pattern: boxed_string("x", 8),
            escape: None,
            negated: false,
            span: at(1, 11),
        }
    );
    assert_eq!(
        expr("a SIMILAR TO 'x' ESCAPE '!'"),
        Expr::SimilarTo {
            expr: boxed_col("a", 1),
            pattern: boxed_string("x", 14),
            escape: Some(boxed_string("!", 25)),
            negated: false,
            span: at(1, 28),
        }
    );
    assert_eq!(
        expr("a NOT SIMILAR TO 'x'"),
        Expr::SimilarTo {
            expr: boxed_col("a", 1),
            pattern: boxed_string("x", 18),
            escape: None,
            negated: true,
            span: at(1, 21),
        }
    );
}

#[test]
fn in_a_list() {
    assert_eq!(
        expr("a NOT IN (1, (2))"),
        Expr::InList {
            expr: boxed_col("a", 1),
            list: vec![num("1", 11), num("2", 15)],
            negated: true,
            span: at(1, 18),
        }
    );
    assert_eq!(
        expr("a IN (1)"),
        Expr::InList {
            expr: boxed_col("a", 1),
            list: vec![num("1", 7)],
            negated: false,
            span: at(1, 9),
        }
    );
}

#[test]
fn between_with_and_without_symmetric() {
    let between = |sql, negated, symmetric, low, high, end| {
        assert_eq!(
            expr(sql),
            Expr::Between {
                expr: boxed_col("a", 1),
                low: boxed_num("1", low),
                high: boxed_num("2", high),
                negated,
                symmetric,
                span: at(1, end),
            },
            "{sql}"
        );
    };
    between("a BETWEEN 1 AND 2", false, false, 11, 17, 18);
    between("a NOT BETWEEN 1 AND 2", true, false, 15, 21, 22);
    between("a BETWEEN SYMMETRIC 1 AND 2", false, true, 21, 27, 28);
    between("a NOT BETWEEN SYMMETRIC 1 AND 2", true, true, 25, 31, 32);
    between("a BETWEEN ASYMMETRIC 1 AND 2", false, false, 22, 28, 29);
    between("a NOT BETWEEN ASYMMETRIC 1 AND 2", true, false, 26, 32, 33);
    // The bounds bind as tightly as after a plain BETWEEN.
    let Expr::Binary {
        left,
        op: BinaryOp::And,
        right,
        ..
    } = expr("a between symmetric 1 AND 2 + 1 AND b")
    else {
        panic!("not an AND");
    };
    assert!(matches!(
        *left,
        Expr::Between {
            symmetric: true,
            ..
        }
    ));
    assert_eq!(*right, col("b", 37));
}

#[test]
fn is_distinct_from_and_truth_values() {
    assert_eq!(
        expr("a IS NOT DISTINCT FROM (b)"),
        Expr::IsDistinctFrom {
            left: boxed_col("a", 1),
            right: boxed_col("b", 25),
            negated: true,
            span: at(1, 27),
        }
    );
    assert_eq!(
        expr("a IS DISTINCT FROM b"),
        Expr::IsDistinctFrom {
            left: boxed_col("a", 1),
            right: boxed_col("b", 20),
            negated: false,
            span: at(1, 21),
        }
    );
    for (sql, value, negated) in [
        ("a IS TRUE", Truth::True, false),
        ("a IS NOT TRUE", Truth::True, true),
        ("a IS FALSE", Truth::False, false),
        ("a IS NOT FALSE", Truth::False, true),
        ("a IS UNKNOWN", Truth::Unknown, false),
        ("a IS NOT UNKNOWN", Truth::Unknown, true),
    ] {
        assert_eq!(
            expr(sql),
            Expr::IsTruth {
                expr: boxed_col("a", 1),
                value,
                negated,
                span: at(1, sql.len() as u64 + 1),
            },
            "{sql}"
        );
    }
}

#[test]
fn trim_in_each_form() {
    let trim = |sql: &str, side, characters, expr_at| {
        assert_eq!(
            expr(sql),
            Expr::Trim {
                side,
                characters,
                expr: boxed_col("s", expr_at),
                span: at(1, sql.len() as u64 + 1),
            },
            "{sql}"
        );
    };
    trim("TRIM(s)", TrimSide::Both, None, 6);
    trim("trim(LEADING s)", TrimSide::Leading, None, 14);
    trim(
        "TRIM(TRAILING 'x' FROM s)",
        TrimSide::Trailing,
        Some(boxed_string("x", 15)),
        24,
    );
    trim("TRIM(BOTH FROM s)", TrimSide::Both, None, 16);
    trim(
        "TRIM('x' FROM s)",
        TrimSide::Both,
        Some(boxed_string("x", 6)),
        15,
    );
    trim(
        "TRIM(BOTH ' ' FROM s)",
        TrimSide::Both,
        Some(boxed_string(" ", 11)),
        20,
    );
}

#[test]
fn position_substring_and_overlay() {
    assert_eq!(
        expr("POSITION('b' IN s)"),
        Expr::Position {
            needle: boxed_string("b", 10),
            haystack: boxed_col("s", 17),
            span: at(1, 19),
        }
    );
    assert_eq!(
        expr("SUBSTRING(s FROM 2 FOR 3)"),
        Expr::Substring {
            expr: boxed_col("s", 11),
            start: boxed_num("2", 18),
            length: Some(boxed_num("3", 24)),
            span: at(1, 26),
        }
    );
    assert_eq!(
        expr("SUBSTRING(s, 2)"),
        Expr::Substring {
            expr: boxed_col("s", 11),
            start: boxed_num("2", 14),
            length: None,
            span: at(1, 16),
        }
    );
    assert_eq!(
        expr("OVERLAY(s PLACING 'x' FROM 2 FOR 1)"),
        Expr::Overlay {
            expr: boxed_col("s", 9),
            replacement: boxed_string("x", 19),
            start: boxed_num("2", 28),
            length: Some(boxed_num("1", 34)),
            span: at(1, 36),
        }
    );
    assert_eq!(
        expr("OVERLAY(s PLACING 'x' FROM 2)"),
        Expr::Overlay {
            expr: boxed_col("s", 9),
            replacement: boxed_string("x", 19),
            start: boxed_num("2", 28),
            length: None,
            span: at(1, 30),
        }
    );
}

#[test]
fn plain_calls() {
    let call = |sql: &str, name: &str, args: Vec<Expr>| {
        assert_eq!(
            expr(sql),
            Expr::Function {
                name: ident(name, 1),
                args,
                span: at(1, sql.len() as u64 + 1),
            },
            "{sql}"
        );
    };
    call("CEIL(d)", "CEIL", vec![col("d", 6)]);
    call("ceil(d)", "ceil", vec![col("d", 6)]);
    call("FLOOR(d)", "FLOOR", vec![col("d", 7)]);
    call("floor(d)", "floor", vec![col("d", 7)]);
    // Nested: the inner call spans its own text only.
    call(
        "CEIL(FLOOR(d) + 1)",
        "CEIL",
        vec![Expr::Binary {
            left: Box::new(Expr::Function {
                name: ident("FLOOR", 6),
                args: vec![col("d", 12)],
                span: at(6, 14),
            }),
            op: BinaryOp::Plus,
            right: boxed_num("1", 17),
            span: at(6, 18),
        }],
    );
    call("CEILING(d)", "CEILING", vec![col("d", 9)]);
    call(
        "SUBSTR(s, 2, 3)",
        "SUBSTR",
        vec![col("s", 8), num("2", 11), num("3", 14)],
    );
    call("NULLIF(a, (b))", "NULLIF", vec![col("a", 8), col("b", 12)]);
    // A quoted TRIM is a name, not the keyword.
    let Expr::Function { name, .. } = expr("`TRIM`(s)") else {
        panic!("not a call");
    };
    assert!(name.quoted);
}

#[test]
fn try_cast() {
    assert_eq!(
        expr("TRY_CAST(a AS INT)"),
        Expr::TryCast {
            expr: boxed_col("a", 10),
            data_type: DataType::Int,
            span: at(1, 19),
        }
    );
}

#[test]
fn concatenation() {
    assert_eq!(
        expr("a || 'b'"),
        Expr::Binary {
            left: boxed_col("a", 1),
            op: BinaryOp::Concat,
            right: boxed_string("b", 6),
            span: at(1, 9),
        }
    );
}

#[test]
fn spans_cover_keywords_and_parentheses() {
    assert_eq!(expr("NOT a").span(), at(1, 6));
    assert_eq!(expr("-(a)").span(), at(1, 5));
    assert_eq!(expr("(a + 1) * 2").span(), at(1, 12));
    assert_eq!(expr("CAST(a AS INT)").span(), at(1, 15));
    assert_eq!(expr("a IS NOT NULL").span(), at(1, 14));
    assert_eq!(expr("a IS NULL").span(), at(1, 10));
    // Parentheses around the whole node are not its own.
    assert_eq!(expr("((a || b))").span(), at(3, 9));
}

#[test]
fn rejected_forms_inside_case_and_in_lists() {
    for sql in [
        "CASE WHEN a LIKE ANY ('x') THEN 1 END",
        "CASE WHEN TRUE THEN a LIKE ANY ('x') END",
        "b IN (a LIKE ANY ('x'))",
        "b IN (1, a LIKE ANY ('x'))",
    ] {
        assert_eq!(error(sql).0, "LIKE ANY", "{sql}");
    }
}

#[test]
fn forms_flink_does_not_take() {
    for (sql, message, column) in [
        ("a LIKE ANY ('x')", "LIKE ANY", 1),
        ("a ILIKE 'x'", "the expression a ILIKE 'x'", 1),
        (
            "POSITION('a' || 'b' IN s)",
            "POSITION with an operator before IN: Flink takes it only in parentheses",
            10,
        ),
        (
            "POSITION('a', s)",
            "POSITION(a, b): Flink writes POSITION(a IN b)",
            1,
        ),
        (
            "OVERLAY(s, 'x', 2)",
            "OVERLAY(s, r, n): Flink writes OVERLAY(s PLACING r FROM n)",
            1,
        ),
        (
            "SUBSTRING(s)",
            "SUBSTRING without a start: Flink writes SUBSTRING(x FROM start)",
            11,
        ),
        ("CEIL(d TO DAY)", "CEIL or FLOOR with a unit or a scale", 1),
        ("FLOOR(d TO DAY)", "CEIL or FLOOR with a unit or a scale", 1),
        ("CEIL(d, 2)", "CEIL or FLOOR with a unit or a scale", 1),
        ("floor(d, 2)", "CEIL or FLOOR with a unit or a scale", 1),
    ] {
        let (found, start) = error(sql);
        assert_eq!(found, message, "{sql}");
        assert_eq!(start, Location::new(2, column), "{sql}");
    }
    // Forms sqlparser does not read: Flink rejects them too, or they are
    // in the later work of the notes.
    for sql in [
        "TRIM(FROM s)",
        "TRIM(BOTH)",
        "TRIM(s, 'x')",
        "SUBSTR(s FROM 2)",
        "a BETWEEN SYMMETRIC 1",
        "POSITION('a' IN s FROM 2)",
        "CASE a WHEN 1, 2 THEN 3 END",
    ] {
        let (found, _) = error(sql);
        assert!(
            found.starts_with("racewater cannot parse this statement"),
            "{sql}: {found}"
        );
    }
    // Subqueries in IN are not supported yet.
    let (found, _) = error("a IN (SELECT b FROM u)");
    assert!(found.starts_with("the expression a IN (SELECT"), "{found}");
    // sqlparser rejects an empty list, and the converter would too.
    let (found, _) = error("a IN ()");
    assert_ne!(found, "");
    // In parentheses, POSITION takes an operator.
    assert!(matches!(
        expr("POSITION(('a' || 'b') IN s)"),
        Expr::Position { .. }
    ));
}

#[test]
fn every_form_spans_its_whole_text() {
    for sql in [
        "CASE WHEN a THEN 1 ELSE 2 END",
        "a NOT LIKE 'x' ESCAPE '!'",
        "a SIMILAR TO 'x'",
        "a IN (1, 2)",
        "a BETWEEN SYMMETRIC 1 AND 2",
        "a IS DISTINCT FROM b",
        "a IS NOT UNKNOWN",
        "TRIM(BOTH 'x' FROM s)",
        "POSITION('b' IN s)",
        "SUBSTRING(s FROM 1 FOR 2)",
        "OVERLAY(s PLACING 'x' FROM 1)",
        "FLOOR(d)",
        "ceil(d)",
        "CEIL(FLOOR(d) + 1)",
        "a || b",
        "TRY_CAST(a AS DOUBLE)",
    ] {
        assert_eq!(expr(sql).span(), at(1, sql.len() as u64 + 1), "{sql}");
    }
}
