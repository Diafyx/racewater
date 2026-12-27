//! The core string functions written in SQL: result types, values over a
//! batch with ASCII, characters outside the Basic Multilingual Plane, CHAR
//! padding, empty strings and NULLs, the forms racewater rejects, and the
//! text of each call in a plan. Each value is read through
//! `CAST(x AS STRING)`.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Decimal128Array, Float64Array, Int8Array, Int32Array,
    Int64Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement, TrimSide};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{
    Columns, EvalErrorKind, ExprKind, StringFunction, TypedExpr, bind, evaluate,
};

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

const DEC: SqlType = SqlType::Decimal {
    precision: 5,
    scale: 2,
};

/// ASCII text, text with characters outside ASCII, a padded CHAR(5), and
/// numbers, in four rows: the third row is all NULL, and the fourth has
/// the empty string.
fn columns() -> Columns {
    Columns::new(
        [
            ("a", STRING),
            ("u", STRING),
            ("c", SqlType::Char(5)),
            ("i", SqlType::Int),
            ("t", SqlType::TinyInt),
            ("l", SqlType::BigInt),
            ("d", SqlType::Double),
            ("b", SqlType::Boolean),
            ("m", DEC),
        ]
        .into_iter()
        .map(|(n, t)| (n.to_owned(), t))
        .collect(),
    )
}

fn batch() -> RecordBatch {
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter([
            Some("Hello World"),
            Some(" MiXeD a1B "),
            None,
            Some(""),
        ])),
        Arc::new(StringArray::from_iter([
            Some("a\u{1f600}b"),
            Some("\u{e9}"),
            None,
            Some("\u{1f600}"),
        ])),
        Arc::new(StringArray::from_iter([
            Some("ab   "),
            Some("1    "),
            None,
            Some("     "),
        ])),
        Arc::new(Int32Array::from_iter([Some(2), Some(-1), None, Some(0)])),
        Arc::new(Int8Array::from_iter([Some(1), Some(5), None, Some(3)])),
        Arc::new(Int64Array::from_iter([
            Some(i64::MAX),
            Some(1),
            None,
            Some(1),
        ])),
        Arc::new(Float64Array::from_iter([Some(1.0), None, None, None])),
        Arc::new(BooleanArray::from_iter([Some(true), None, None, None])),
        Arc::new(
            Decimal128Array::from_iter([Some(100), None, None, None]).with_data_type(DEC.arrow()),
        ),
    ];
    let fields: Vec<Field> = ["a", "u", "c", "i", "t", "l", "d", "b", "m"]
        .iter()
        .zip(&arrays)
        .map(|(name, array)| Field::new(*name, array.data_type().clone(), true))
        .collect();
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays).unwrap()
}

/// The expression of `SELECT <sql> FROM src`.
fn expr(sql: &str) -> Expr {
    let statement = parse(&format!("INSERT INTO out SELECT {sql} FROM src"))
        .pop()
        .unwrap()
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
    let mut found = None;
    if let Statement::Insert(insert) = statement
        && let Some(SelectItem::Expr { expr, .. }) = insert.query.items.into_iter().next()
    {
        found = Some(expr);
    }
    found.expect(sql)
}

fn typed(sql: &str) -> TypedExpr {
    bind(&expr(sql), &columns()).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn bind_error(sql: &str) -> (ErrorKind, String) {
    let error = bind(&expr(sql), &columns()).expect_err(sql);
    (error.kind(), error.message().to_owned())
}

/// The value of `sql` for each row, as `CAST(x AS STRING)` gives it.
fn run(sql: &str) -> Vec<String> {
    let text = TypedExpr {
        kind: ExprKind::Cast(Box::new(typed(sql))),
        data_type: STRING,
    };
    let array = evaluate(&text, &batch()).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let array = array.as_string::<i32>();
    (0..array.len())
        .map(|i| {
            if array.is_null(i) {
                "null".to_owned()
            } else {
                array.value(i).to_owned()
            }
        })
        .collect()
}

fn eval_error(sql: &str) -> (EvalErrorKind, String) {
    let error = evaluate(&typed(sql), &batch()).expect_err(sql);
    (error.kind(), error.message().to_owned())
}

#[track_caller]
fn check(sql: &str, data_type: SqlType, expected: [&str; 4]) {
    assert_eq!(typed(sql).data_type, data_type, "{sql}");
    assert_eq!(run(sql), expected, "{sql}");
}

#[track_caller]
fn rejected(kind: ErrorKind, cases: &[(&str, &str)]) {
    for (sql, message) in cases {
        assert_eq!(bind_error(sql), (kind, (*message).to_owned()), "{sql}");
    }
}

#[track_caller]
fn fails_at_run_time(sql: &str, message: &str) {
    let (kind, text) = eval_error(sql);
    assert_eq!(kind, EvalErrorKind::NotSupported, "{sql}");
    assert!(text.starts_with(message), "{sql}: {text}");
}

#[test]
fn concat_operator_adds_the_lengths() {
    check(
        "a || c",
        STRING,
        ["Hello Worldab   ", " MiXeD a1B 1    ", "null", "     "],
    );
    check(
        "c || c",
        SqlType::Char(10),
        ["ab   ab   ", "1    1    ", "null", "          "],
    );
    check(
        "c || CAST(a AS VARCHAR(3))",
        SqlType::Varchar(8),
        ["ab   Hel", "1     Mi", "null", "     "],
    );
    check(
        "CAST(a AS VARCHAR(3)) || c",
        SqlType::Varchar(8),
        ["Helab   ", " Mi1    ", "null", "     "],
    );
    check(
        "'ab' || 'c'",
        SqlType::Char(3),
        ["abc", "abc", "abc", "abc"],
    );
    rejected(
        ErrorKind::Invalid,
        &[(
            "a || 1",
            "|| takes CHAR or VARCHAR operands, not STRING and INT",
        )],
    );
    assert_eq!(
        bind_error("CAST(c AS CHAR(2147483647)) || c").0,
        ErrorKind::NotSupported
    );
}

#[test]
fn concat_and_concat_ws() {
    check(
        "CONCAT(a, c, 'x')",
        STRING,
        ["Hello Worldab   x", " MiXeD a1B 1    x", "null", "     x"],
    );
    check(
        "concat(a)",
        STRING,
        ["Hello World", " MiXeD a1B ", "null", ""],
    );
    check(
        "CONCAT_WS('-', a, CAST(NULL AS STRING), c)",
        STRING,
        ["Hello World-ab   ", " MiXeD a1B -1    ", "", "-     "],
    );
    check(
        "CONCAT_WS(a, 'x', 'y')",
        STRING,
        ["xHello Worldy", "x MiXeD a1B y", "null", "xy"],
    );
    check("CONCAT_WS('-')", STRING, ["", "", "", ""]);
    rejected(
        ErrorKind::Invalid,
        &[
            ("CONCAT()", "CONCAT takes at least 1 argument, not 0"),
            (
                "CONCAT(a, 1)",
                "argument 2 of CONCAT must be CHAR or VARCHAR, not INT",
            ),
            (
                "CONCAT_WS(i, a)",
                "argument 1 of CONCAT_WS must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
}

#[test]
fn char_length_counts_code_points_and_padding() {
    check("CHAR_LENGTH(a)", SqlType::Int, ["11", "11", "null", "0"]);
    check("CHARACTER_LENGTH(c)", SqlType::Int, ["5", "5", "null", "5"]);
    check("CHAR_LENGTH(u)", SqlType::Int, ["3", "1", "null", "1"]);
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "CHAR_LENGTH(i)",
                "argument 1 of CHAR_LENGTH must be CHAR or VARCHAR, not INT",
            ),
            ("CHAR_LENGTH(a, a)", "CHAR_LENGTH takes 1 argument, not 2"),
        ],
    );
}

#[test]
fn upper_lower_and_initcap() {
    check(
        "UPPER(a)",
        STRING,
        ["HELLO WORLD", " MIXED A1B ", "null", ""],
    );
    check(
        "lower(a)",
        STRING,
        ["hello world", " mixed a1b ", "null", ""],
    );
    check(
        "UPPER(c)",
        SqlType::Char(5),
        ["AB   ", "1    ", "null", "     "],
    );
    check(
        "INITCAP(a)",
        STRING,
        ["Hello World", " Mixed A1b ", "null", ""],
    );
    check(
        "INITCAP(u)",
        STRING,
        ["A\u{1f600}B", "\u{e9}", "null", "\u{1f600}"],
    );
    check(
        "INITCAP(c)",
        SqlType::Char(5),
        ["Ab   ", "1    ", "null", "     "],
    );
    // Outside ASCII, with the table of Java's results.
    check(
        "UPPER(u)",
        STRING,
        ["A\u{1f600}B", "\u{c9}", "null", "\u{1f600}"],
    );
    check(
        "LOWER(CAST('\u{39f}\u{394}\u{39f}\u{3a3}' AS VARCHAR(10)))",
        SqlType::Varchar(10),
        ["\u{3bf}\u{3b4}\u{3bf}\u{3c2}"; 4],
    );
    let (kind, message) = bind_error("LOWER(CAST('\u{391}\u{3a3}-' AS VARCHAR(5)))");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(message.contains("LOWER of a capital sigma"), "{message}");
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "UPPER(i)",
                "argument 1 of UPPER must be CHAR or VARCHAR, not INT",
            ),
            ("LOWER()", "LOWER takes 1 argument, not 0"),
        ],
    );
    // A quoted name is no built-in function.
    rejected(
        ErrorKind::NotSupported,
        &[("`UPPER`(a)", "the function UPPER")],
    );
}

#[test]
fn substring_counts_code_points() {
    check(
        "SUBSTRING(a FROM 2 FOR 3)",
        STRING,
        ["ell", "MiX", "null", ""],
    );
    check(
        "SUBSTRING(c, 2)",
        SqlType::Varchar(5),
        ["b   ", "    ", "null", "    "],
    );
    check("SUBSTR(u, 2, 1)", STRING, ["\u{1f600}", "", "null", ""]);
    check(
        "SUBSTRING(a, t)",
        STRING,
        ["Hello World", "eD a1B ", "null", ""],
    );
    check(
        "SUBSTR(a, 1, 100)",
        STRING,
        ["Hello World", " MiXeD a1B ", "null", ""],
    );
    // Positions of 0 and below, and negative lengths, as
    // compat/cases/string_substring_quirks shows.
    check("SUBSTRING(a, i)", STRING, ["ello World", " ", "null", ""]);
    check("SUBSTR(a, 1, i)", STRING, ["He", "null", "null", ""]);
    check(
        "SUBSTRING('abc', 0)",
        SqlType::Varchar(3),
        ["abc", "abc", "abc", "abc"],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "SUBSTR(a, d)",
                "argument 2 of SUBSTR must be an integer, not DOUBLE",
            ),
            (
                "SUBSTRING(a, b)",
                "argument 2 of SUBSTRING must be an integer, not BOOLEAN",
            ),
            (
                "SUBSTRING(i FROM 1)",
                "argument 1 of SUBSTRING must be CHAR or VARCHAR, not INT",
            ),
            ("SUBSTR(a)", "SUBSTR takes 2 or 3 arguments, not 1"),
        ],
    );
    for sql in [
        "SUBSTRING(a, l)",
        "SUBSTRING(a FROM 1 FOR d)",
        "SUBSTRING(a, m)",
    ] {
        assert_eq!(bind_error(sql).0, ErrorKind::NotSupported, "{sql}");
    }
}

#[test]
fn left_and_right() {
    check("LEFT(a, 3)", STRING, ["Hel", " Mi", "null", ""]);
    check("RIGHT(a, 3)", STRING, ["rld", "1B ", "null", ""]);
    check("LEFT(c, i)", SqlType::Varchar(5), ["ab", "", "null", ""]);
    check("RIGHT(c, i)", SqlType::Varchar(5), ["  ", "", "null", ""]);
    check("RIGHT(u, t)", STRING, ["b", "\u{e9}", "null", "\u{1f600}"]);
    check(
        "LEFT(a, 100)",
        STRING,
        ["Hello World", " MiXeD a1B ", "null", ""],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            ("RIGHT(a)", "RIGHT takes 2 arguments, not 1"),
            (
                "LEFT(a, a)",
                "argument 2 of LEFT must be an integer, not STRING",
            ),
        ],
    );
    assert_eq!(bind_error("LEFT(a, l)").0, ErrorKind::NotSupported);
}

#[test]
fn position_locate_and_instr() {
    check("POSITION('o' IN a)", SqlType::Int, ["5", "0", "null", "0"]);
    check("POSITION('b' IN u)", SqlType::Int, ["3", "0", "null", "0"]);
    check("POSITION(' ' IN c)", SqlType::Int, ["3", "2", "null", "1"]);
    check("POSITION(a IN a)", SqlType::Int, ["1", "1", "null", "1"]);
    check("LOCATE('o', a)", SqlType::Int, ["5", "0", "null", "0"]);
    check("LOCATE('o', a, 6)", SqlType::Int, ["8", "0", "null", "0"]);
    check("LOCATE('b', u, t)", SqlType::Int, ["3", "0", "null", "0"]);
    check("INSTR(a, 'l')", SqlType::Int, ["3", "0", "null", "0"]);
    check("INSTR(u, 'b')", SqlType::Int, ["3", "0", "null", "0"]);
    // compat/cases/string_locate_quirks: from 0 or below, and an empty
    // string from past 1.
    check("LOCATE('M', a, i)", SqlType::Int, ["0", "2", "null", "0"]);
    check("LOCATE(a, u, t)", SqlType::Int, ["0", "0", "null", "1"]);
    rejected(
        ErrorKind::Invalid,
        &[
            ("INSTR(a)", "INSTR takes 2 arguments, not 1"),
            ("LOCATE('a')", "LOCATE takes 2 or 3 arguments, not 1"),
            (
                "POSITION(i IN a)",
                "argument 1 of POSITION must be CHAR or VARCHAR, not INT",
            ),
            (
                "LOCATE(a, i)",
                "argument 2 of LOCATE must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
    for sql in [
        "INSTR(a, 'l', 1)",
        "INSTR(a, 'l', 1, 2)",
        "LOCATE('a', a, l)",
    ] {
        assert_eq!(bind_error(sql).0, ErrorKind::NotSupported, "{sql}");
    }
}

#[test]
fn trim_removes_a_set_of_characters() {
    check("TRIM(a)", STRING, ["Hello World", "MiXeD a1B", "null", ""]);
    check(
        "TRIM(BOTH FROM c)",
        SqlType::Varchar(5),
        ["ab", "1", "null", ""],
    );
    check(
        "TRIM(TRAILING FROM c)",
        SqlType::Varchar(5),
        ["ab", "1", "null", ""],
    );
    check(
        "TRIM(LEADING ' ' FROM a)",
        STRING,
        ["Hello World", "MiXeD a1B ", "null", ""],
    );
    check(
        "TRIM(BOTH 'Hd' FROM a)",
        STRING,
        ["ello Worl", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRIM(TRAILING 'b\u{1f600}' FROM u)",
        STRING,
        ["a", "\u{e9}", "null", ""],
    );
    check(
        "LTRIM(a)",
        STRING,
        ["Hello World", "MiXeD a1B ", "null", ""],
    );
    check("RTRIM(c)", SqlType::Varchar(5), ["ab", "1", "null", ""]);
    check(
        "LTRIM(a, 'H')",
        STRING,
        ["ello World", " MiXeD a1B ", "null", ""],
    );
    check(
        "RTRIM(a, 'dl')",
        STRING,
        ["Hello Wor", " MiXeD a1B ", "null", ""],
    );
    check("BTRIM(c)", STRING, ["ab", "1", "null", ""]);
    check(
        "BTRIM(u, 'a\u{1f600}')",
        STRING,
        ["b", "\u{e9}", "null", ""],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "LTRIM(i)",
                "argument 1 of LTRIM must be CHAR or VARCHAR, not INT",
            ),
            ("RTRIM(a, 'x', 'y')", "RTRIM takes 1 or 2 arguments, not 3"),
            (
                "TRIM(i)",
                "argument 1 of TRIM must be CHAR or VARCHAR, not INT",
            ),
            ("BTRIM()", "BTRIM takes 1 or 2 arguments, not 0"),
        ],
    );
}

#[test]
fn trim_takes_the_characters_as_flink_holds_them() {
    // compat/cases/string_trim_quirks: a literal is a set of characters,
    // also when it starts with a space; a CONCAT result that starts with a
    // space trims only spaces.
    check(
        "TRIM(LEADING ' x' FROM CONCAT('x ', a))",
        STRING,
        ["Hello World", "MiXeD a1B ", "null", ""],
    );
    check(
        "LTRIM(CONCAT(' ', a), CONCAT(' ', a))",
        STRING,
        ["Hello World", "MiXeD a1B ", "null", ""],
    );
    check(
        "RTRIM(a, CONCAT(a, 'x'))",
        STRING,
        ["", " MiXeD a1B", "null", ""],
    );
    check(
        "TRIM(TRAILING CONCAT(' ', c) FROM c)",
        SqlType::Varchar(5),
        ["ab", "1", "null", ""],
    );
    fails_at_run_time(
        "LTRIM(c, CONCAT(a))",
        "LTRIM with characters that are an empty CONCAT result",
    );
    let not_literal = "with characters that are not a string literal or a CONCAT of a column: \
                       what Flink trims then is not checked yet";
    rejected(
        ErrorKind::NotSupported,
        &[
            ("TRIM(BOTH a FROM c)", &format!("TRIM {not_literal}")),
            ("TRIM(BOTH 1 FROM a)", &format!("TRIM {not_literal}")),
            (
                "TRIM(BOTH CONCAT(' ', 'x') FROM a)",
                &format!("TRIM {not_literal}"),
            ),
            ("LTRIM(a, UPPER(a))", &format!("LTRIM {not_literal}")),
            (
                "BTRIM(a, '  ')",
                "BTRIM with characters that start with a space: Flink may trim only spaces \
                 then, which is not checked yet",
            ),
            (
                "BTRIM(a, CONCAT(' ', a))",
                "BTRIM with characters that are not a string literal: what Flink trims then is \
                 not checked yet",
            ),
        ],
    );
    check(
        "BTRIM(a, ' ')",
        STRING,
        ["Hello World", "MiXeD a1B", "null", ""],
    );
}

#[test]
fn overlay_counts_utf16_units() {
    check(
        "OVERLAY(c PLACING 'XY' FROM 2)",
        SqlType::Varchar(7),
        ["aXY  ", "1XY  ", "null", " XY  "],
    );
    check(
        "OVERLAY(c PLACING 'Z' FROM 5 FOR 1)",
        SqlType::Varchar(6),
        ["ab  Z", "1   Z", "null", "    Z"],
    );
    check(
        "OVERLAY(c PLACING CAST(a AS VARCHAR(2)) FROM 1 FOR t)",
        SqlType::Varchar(7),
        ["Heb   ", " M", "null", "  "],
    );
    check(
        "OVERLAY(CAST('a\u{1f600}b' AS VARCHAR(5)) PLACING 'X' FROM 2 FOR 2)",
        SqlType::Varchar(6),
        ["aXb", "aXb", "aXb", "aXb"],
    );
    // compat/cases/string_overlay_quirks: half an emoji is `?`, a start
    // outside the string changes nothing, and a length of 0 or below drops
    // the rest.
    check(
        "OVERLAY(CAST('a\u{1f600}b' AS VARCHAR(5)) PLACING 'X' FROM 3)",
        SqlType::Varchar(6),
        ["a?Xb", "a?Xb", "a?Xb", "a?Xb"],
    );
    let (kind, message) =
        bind_error("OVERLAY(CAST('a\u{1f600}b' AS VARCHAR(5)) PLACING 'X' FROM 2 FOR 1)");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(message.contains("OVERLAY cuts a character"), "{message}");
    check(
        "OVERLAY(a PLACING 'X' FROM 2)",
        STRING,
        ["HXllo World", " XiXeD a1B ", "null", ""],
    );
    check(
        "OVERLAY(c PLACING 'X' FROM i)",
        SqlType::Varchar(6),
        ["aX   ", "1    ", "null", "     "],
    );
    check(
        "OVERLAY(c PLACING 'X' FROM 1 FOR i)",
        SqlType::Varchar(6),
        ["X   ", "X", "null", "X"],
    );
    fails_at_run_time(
        "OVERLAY(c PLACING 'X' FROM 1 FOR l)",
        "OVERLAY of length 9223372036854775807: Flink casts it to a Java int",
    );
    fails_at_run_time(
        "OVERLAY(c PLACING 'X' FROM 2 FOR 2147483647)",
        "OVERLAY from position 2 of length 2147483647",
    );
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "OVERLAY(c PLACING 'X' FROM d)",
                "argument 3 of OVERLAY must be an integer, not DOUBLE",
            ),
            (
                "OVERLAY(i PLACING 'X' FROM 1)",
                "argument 1 of OVERLAY must be CHAR or VARCHAR, not INT",
            ),
            (
                "OVERLAY(c PLACING 'X' FROM 1 FOR m)",
                "argument 4 of OVERLAY must be an integer, not DECIMAL(5, 2)",
            ),
        ],
    );
    assert_eq!(
        bind_error("OVERLAY(CAST(c AS CHAR(2147483647)) PLACING c FROM 1)").0,
        ErrorKind::NotSupported
    );
}

#[test]
fn a_function_is_not_computed_where_and_has_its_answer() {
    check(
        "FALSE AND CHAR_LENGTH(a) > 1",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
}

#[test]
fn each_call_prints_as_written() {
    for (sql, text) in [
        ("a || c", "($0 || $2)"),
        ("'a' || 'b'", "('a' || 'b')"),
        ("upper(a)", "UPPER($0)"),
        ("CONCAT_WS('-', a, c)", "CONCAT_WS('-', $0, $2)"),
        ("character_length(a)", "CHARACTER_LENGTH($0)"),
        ("SUBSTRING(a FROM 2 FOR 3)", "SUBSTRING($0 FROM 2 FOR 3)"),
        ("SUBSTRING(a, 2)", "SUBSTRING($0 FROM 2)"),
        ("SUBSTR(a, 2)", "SUBSTR($0, 2)"),
        ("POSITION('o' IN a)", "POSITION('o' IN $0)"),
        ("TRIM(a)", "TRIM(BOTH FROM $0)"),
        ("TRIM(LEADING 'x' FROM a)", "TRIM(LEADING 'x' FROM $0)"),
        ("TRIM(TRAILING FROM a)", "TRIM(TRAILING FROM $0)"),
        ("BTRIM(a, 'x')", "BTRIM($0, 'x')"),
        (
            "OVERLAY(a PLACING 'x' FROM 2 FOR 1)",
            "OVERLAY($0 PLACING 'x' FROM 2 FOR 1)",
        ),
        (
            "OVERLAY(a PLACING 'x' FROM 2)",
            "OVERLAY($0 PLACING 'x' FROM 2)",
        ),
    ] {
        assert_eq!(typed(sql).to_string(), text, "{sql}");
    }
    assert!(matches!(
        typed("TRIM(a)").kind,
        ExprKind::String {
            function: StringFunction::Trim(TrimSide::Both),
            ..
        }
    ));
}

#[test]
fn an_argument_that_does_not_bind_fails_the_function() {
    rejected(
        ErrorKind::NotSupported,
        &[("UPPER(a + 1)", "+ on STRING and INT")],
    );
}
