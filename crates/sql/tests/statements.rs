//! The statements racewater supports, and the errors for what it does not.

use racewater_sql::ast::{
    BinaryOp, DataType, Expr, Literal, SelectItem, Statement, TableRef, UnaryOp,
};
use racewater_sql::{Location, Span, parse};

fn one(sql: &str) -> Statement {
    let mut results = parse(sql);
    assert_eq!(results.len(), 1, "{sql}");
    results.remove(0).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn error(sql: &str) -> String {
    let mut results = parse(sql);
    assert_eq!(results.len(), 1, "{sql}");
    match results.remove(0) {
        Ok(statement) => panic!("{sql} parsed: {statement:?}"),
        Err(e) => e.message().to_owned(),
    }
}

fn assert_error(sql: &str, start: &str) {
    let message = error(sql);
    assert!(message.starts_with(start), "{sql}: {message}");
}

fn select(sql: &str) -> racewater_sql::ast::Select {
    match one(&format!("INSERT INTO sink {sql}")) {
        Statement::Insert(insert) => *insert.query,
        other => panic!("{other:?}"),
    }
}

fn item(sql: &str) -> Expr {
    match select(&format!("SELECT {sql} FROM t")).items.remove(0) {
        SelectItem::Expr { expr, .. } => expr,
        SelectItem::Wildcard(_) => panic!("{sql}"),
    }
}

fn number(text: &str) -> Literal {
    Literal::Number(text.to_owned())
}

#[test]
fn create_table_with_every_v010_type() {
    let sql = "CREATE TEMPORARY TABLE IF NOT EXISTS cat.db.`My Table` (
  b BOOLEAN, t TINYINT, s SMALLINT, i INT, j INTEGER NOT NULL, l BIGINT NULL,
  f FLOAT, d DOUBLE, dp DOUBLE PRECISION, d1 DECIMAL, d2 DECIMAL(10), d3 DECIMAL(10, 2),
  d4 DEC(5, 1), d5 NUMERIC(7, 3), c CHAR, c5 CHAR(5), v VARCHAR, v9 VARCHAR(9), st STRING
) WITH ('connector' = 'datagen', 'number-of-rows' = '10')";
    let Statement::CreateTable(table) = one(sql) else {
        panic!("not a CREATE TABLE");
    };
    assert!(table.temporary && table.if_not_exists);
    let name: Vec<(&str, bool)> = table
        .name
        .parts
        .iter()
        .map(|p| (p.value.as_str(), p.quoted))
        .collect();
    assert_eq!(name, [("cat", false), ("db", false), ("My Table", true)]);
    let types: Vec<DataType> = table.columns.iter().map(|c| c.data_type).collect();
    let decimal = |precision, scale| DataType::Decimal { precision, scale };
    assert_eq!(
        types,
        [
            DataType::Boolean,
            DataType::TinyInt,
            DataType::SmallInt,
            DataType::Int,
            DataType::Int,
            DataType::BigInt,
            DataType::Float,
            DataType::Double,
            DataType::Double,
            decimal(None, None),
            decimal(Some(10), None),
            decimal(Some(10), Some(2)),
            decimal(Some(5), Some(1)),
            decimal(Some(7), Some(3)),
            DataType::Char(None),
            DataType::Char(Some(5)),
            DataType::Varchar(None),
            DataType::Varchar(Some(9)),
            DataType::String,
        ]
    );
    let not_null: Vec<&str> = table
        .columns
        .iter()
        .filter(|c| c.not_null)
        .map(|c| c.name.value.as_str())
        .collect();
    assert_eq!(not_null, ["j"]);
    let options: Vec<(&str, &str)> = table
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.value.as_str()))
        .collect();
    assert_eq!(
        options,
        [("connector", "datagen"), ("number-of-rows", "10")]
    );
    assert_eq!(table.span.start, Location::new(1, 1));
    assert_eq!(table.columns[0].name.span.start, Location::new(2, 3));
}

#[test]
fn create_table_without_options() {
    let Statement::CreateTable(table) = one("CREATE TABLE t (a INT)") else {
        panic!("not a CREATE TABLE");
    };
    assert!(!table.temporary && !table.if_not_exists && table.options.is_empty());
}

#[test]
fn set_takes_quoted_key_and_value() {
    let Statement::Set(set) = one("SET 'table.dml-sync' = 'true'") else {
        panic!("not a SET");
    };
    assert_eq!(
        (set.key.as_str(), set.value.as_str()),
        ("table.dml-sync", "true")
    );
    assert_eq!(
        set.span,
        Span::new(Location::new(1, 1), Location::new(1, 30))
    );
}

#[test]
fn insert_from_a_subquery_with_a_filter() {
    let query =
        select("SELECT *, o.id AS key FROM (SELECT id FROM orders AS o) AS sub WHERE key <> 2");
    assert!(matches!(query.items[0], SelectItem::Wildcard(_)));
    let SelectItem::Expr { expr, alias } = &query.items[1] else {
        panic!("not an expression");
    };
    assert_eq!(alias.as_ref().map(|a| a.value.as_str()), Some("key"));
    let Expr::Column(column) = expr else {
        panic!("not a column");
    };
    assert_eq!(column.parts.len(), 2);
    let TableRef::Subquery {
        query: inner,
        alias,
        ..
    } = &query.from
    else {
        panic!("not a subquery");
    };
    assert_eq!(alias.as_ref().map(|a| a.value.as_str()), Some("sub"));
    let TableRef::Table { name, alias, .. } = &inner.from else {
        panic!("not a table");
    };
    assert_eq!(name.parts[0].value, "orders");
    assert_eq!(alias.as_ref().map(|a| a.value.as_str()), Some("o"));
    assert!(matches!(
        query.filter,
        Some(Expr::Binary {
            op: BinaryOp::NotEq,
            ..
        })
    ));
    // A query in parentheses is the same query.
    let SelectItem::Expr {
        expr: Expr::Column(column),
        ..
    } = &select("(SELECT a FROM t)").items[0]
    else {
        panic!("not a column");
    };
    assert_eq!(column.parts[0].value, "a");
}

#[test]
fn literals() {
    let literal = |sql| match item(sql) {
        Expr::Literal { value, .. } => value,
        other => panic!("{sql}: {other:?}"),
    };
    assert_eq!(literal("NULL"), Literal::Null);
    assert_eq!(literal("TRUE"), Literal::Boolean(true));
    assert_eq!(literal("FALSE"), Literal::Boolean(false));
    assert_eq!(literal("0.105"), number("0.105"));
    assert_eq!(literal("'it''s'"), Literal::String("it's".to_owned()));
}

#[test]
fn operators() {
    let binary = |sql| match item(sql) {
        Expr::Binary { op, .. } => op,
        other => panic!("{sql}: {other:?}"),
    };
    for (sql, op) in [
        ("a + 1", BinaryOp::Plus),
        ("a - 1", BinaryOp::Minus),
        ("a * 1", BinaryOp::Multiply),
        ("a / 1", BinaryOp::Divide),
        ("a % 1", BinaryOp::Modulo),
        ("a = 1", BinaryOp::Eq),
        ("a <> 1", BinaryOp::NotEq),
        ("a < 1", BinaryOp::Lt),
        ("a <= 1", BinaryOp::LtEq),
        ("a > 1", BinaryOp::Gt),
        ("a >= 1", BinaryOp::GtEq),
        ("a AND b", BinaryOp::And),
        ("a OR b", BinaryOp::Or),
    ] {
        assert_eq!(binary(sql), op, "{sql}");
    }
    let unary = |sql| match item(sql) {
        Expr::Unary { op, .. } => op,
        other => panic!("{sql}: {other:?}"),
    };
    assert_eq!(unary("NOT a"), UnaryOp::Not);
    assert_eq!(unary("-a"), UnaryOp::Minus);
    assert_eq!(unary("+a"), UnaryOp::Plus);
    // Parentheses leave no node.
    let Expr::Binary { left, .. } = item("(a + 1) * 2") else {
        panic!("not a binary expression");
    };
    assert!(matches!(
        *left,
        Expr::Binary {
            op: BinaryOp::Plus,
            ..
        }
    ));
}

#[test]
fn null_checks_casts_and_functions() {
    assert!(matches!(
        item("a IS NULL"),
        Expr::IsNull { negated: false, .. }
    ));
    assert!(matches!(
        item("a IS NOT NULL"),
        Expr::IsNull { negated: true, .. }
    ));
    assert!(matches!(
        item("CAST(a AS DECIMAL(10, 2))"),
        Expr::Cast {
            data_type: DataType::Decimal {
                precision: Some(10),
                scale: Some(2)
            },
            ..
        }
    ));
    let Expr::Function { name, args, span } = item("NULLIF(a % 3, 0)") else {
        panic!("not a function");
    };
    assert_eq!(name.value, "NULLIF");
    assert_eq!(args.len(), 2);
    assert_eq!(span.start, Location::new(1, 25));
}

#[test]
fn expression_spans_point_into_the_text() {
    let expr = item("a +\n  b");
    assert_eq!(expr.span().start, Location::new(1, 25));
    let Expr::Binary { right, .. } = expr else {
        panic!("not a binary expression");
    };
    assert_eq!(right.span().start, Location::new(2, 3));
}

#[test]
fn other_statements_are_not_supported() {
    assert_error("SHOW TABLES", "this statement: SHOW TABLES");
    assert_error(
        "CREATE VIEW v AS SELECT a FROM t",
        "this statement: CREATE VIEW v ...",
    );
}

#[test]
fn create_table_forms_that_are_not_supported() {
    assert_error(
        "CREATE OR REPLACE TABLE t (a INT)",
        "this form of CREATE TABLE",
    );
    assert_error(
        "CREATE TABLE t AS SELECT a FROM s",
        "CREATE TABLE ... AS SELECT",
    );
    assert_error(
        "CREATE TABLE t (a INT, PRIMARY KEY (a) NOT ENFORCED)",
        "the constraint PRIMARY KEY",
    );
    assert_error(
        "CREATE TABLE t (a INT, d STRING) PARTITIONED BY (d)",
        "PARTITIONED BY",
    );
    assert_error(
        "CREATE TABLE t (a INT DEFAULT 1)",
        "the column option DEFAULT 1",
    );
    assert_error("CREATE TABLE t (a TIMESTAMP(3))", "the type TIMESTAMP(3)");
    assert_error("CREATE TABLE t (a INT(5))", "the type INT(5)");
    assert_error(
        "CREATE TABLE t (a INT) WITH (connector = 'x')",
        "the key connector: Flink option keys",
    );
    assert_error(
        "CREATE TABLE t (a INT) WITH ('rows' = 10)",
        "the value 10: Flink option values",
    );
}

#[test]
fn insert_forms_that_are_not_supported() {
    assert_error(
        "INSERT INTO t (a) SELECT a FROM s",
        "a column list in INSERT",
    );
    assert_error("INSERT INTO t VALUES (1)", "this query: VALUES (1)");
}

#[test]
fn set_forms_that_are_not_supported() {
    assert_error("SET a = 'b'", "the key a: Flink option keys");
    assert_error("SET 'a' = 1", "the value 1: Flink option values");
    assert_error("SET 'a' = 'b', 'c' = 'd'", "SET with more than one value");
}

#[test]
fn query_forms_that_are_not_supported() {
    for (sql, start) in [
        (
            "WITH x AS (SELECT a FROM s) SELECT a FROM x",
            "WITH in a query",
        ),
        ("SELECT a FROM s ORDER BY a", "ORDER BY"),
        ("SELECT a FROM s LIMIT 1", "LIMIT"),
        (
            "SELECT a FROM s UNION ALL SELECT a FROM s",
            "this query: SELECT a FROM ...",
        ),
        ("SELECT DISTINCT a FROM s", "DISTINCT"),
        ("SELECT a FROM s GROUP BY a", "GROUP BY"),
        ("SELECT 1", "SELECT without FROM"),
        ("SELECT a FROM s, u", "more than one table in FROM"),
        ("SELECT a FROM s JOIN u ON s.a = u.a", "JOIN"),
        ("SELECT s.* FROM s", "the select item s.*"),
        ("SELECT a FROM s AS x (b)", "this table alias"),
        ("SELECT a FROM f(1)", "the table reference f(1)"),
        ("SELECT a FROM LATERAL (SELECT a FROM s)", "LATERAL"),
    ] {
        assert_error(&format!("INSERT INTO t {sql}"), start);
    }
}

#[test]
fn expressions_that_are_not_supported() {
    for (sql, start) in [
        ("a || b", "the expression a || b"),
        ("a BETWEEN 1 AND 2", "the expression a BETWEEN 1 AND 2"),
        ("TRY_CAST(a AS INT)", "the expression TRY_CAST(a AS INT)"),
        ("a::INT", "the expression a::INT"),
        ("CAST(a AS TIMESTAMP)", "the type TIMESTAMP"),
        ("COUNT(DISTINCT a)", "this function call"),
        ("COUNT(a) OVER ()", "this function call"),
        ("COUNT(*)", "this function argument"),
        ("x.f(a)", "this function name"),
        ("CURRENT_TIMESTAMP", "this function call"),
    ] {
        assert_error(&format!("INSERT INTO t SELECT {sql} FROM s"), start);
    }
}

#[test]
fn names_are_quoted_with_backticks_only() {
    assert!(matches!(item("`a b`"), Expr::Column(_)));
    // Flink reads "a" as neither a name nor a string.
    let message = error("INSERT INTO t SELECT \"a\" FROM s");
    assert!(message.contains("\"a\""), "{message}");
}

#[test]
fn errors_point_at_the_unsupported_part() {
    let results = parse("CREATE TABLE t (\n  a INT,\n  b TIMESTAMP(3)\n)");
    let error = results[0].clone().unwrap_err();
    assert_eq!(error.message(), "the type TIMESTAMP(3)");
    assert_eq!(error.span().start, Location::new(3, 3));
}
