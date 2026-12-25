//! The other string functions written in SQL: result types, values over a
//! batch with ASCII, characters outside the Basic Multilingual Plane, CHAR
//! padding, empty strings and NULLs, the forms racewater rejects, and the
//! text of each call in a plan. Each value is read through
//! `CAST(x AS STRING)`. `PRINTF` and `PARSE_URL` wait for their Java
//! results, so their tests are unit tests of the crate.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Decimal128Array, Float64Array, Int8Array, Int32Array,
    Int64Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{
    Columns, EvalErrorKind, ExprKind, StringExtraFunction, TypedExpr, bind, evaluate,
};

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

const DEC: SqlType = SqlType::Decimal {
    precision: 5,
    scale: 2,
};

const NAMES: [&str; 10] = ["a", "u", "c", "i", "t", "l", "d", "b", "m", "n"];

/// ASCII text, text with characters outside ASCII, a padded CHAR(5),
/// numbers, and text with dots and commas, in four rows: the third row is
/// all NULL, and the fourth has the empty string in `a`.
fn columns() -> Columns {
    let types = [
        STRING,
        STRING,
        SqlType::Char(5),
        SqlType::Int,
        SqlType::TinyInt,
        SqlType::BigInt,
        SqlType::Double,
        SqlType::Boolean,
        DEC,
        STRING,
    ];
    Columns::new(
        NAMES
            .iter()
            .zip(types)
            .map(|(n, t)| ((*n).to_owned(), t))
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
        Arc::new(StringArray::from_iter([
            Some("127.0.0.1"),
            Some("-2.5e3"),
            None,
            Some("a,b,,c"),
        ])),
    ];
    let fields: Vec<Field> = NAMES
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
fn not_supported(sqls: &[&str]) {
    for sql in sqls {
        assert_eq!(bind_error(sql).0, ErrorKind::NotSupported, "{sql}");
    }
}

#[track_caller]
fn fails_at_run_time(sql: &str, message: &str) {
    let error = evaluate(&typed(sql), &batch()).expect_err(sql);
    assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{sql}");
    assert!(error.message().starts_with(message), "{sql}: {error}");
}

#[test]
fn lpad_and_rpad_count_code_points() {
    check(
        "LPAD(a, 13, 'xy')",
        STRING,
        ["xyHello World", "xy MiXeD a1B ", "null", "xyxyxyxyxyxyx"],
    );
    check(
        "RPAD(u, 4, '\u{1f600}')",
        STRING,
        [
            "a\u{1f600}b\u{1f600}",
            "\u{e9}\u{1f600}\u{1f600}\u{1f600}",
            "null",
            "\u{1f600}\u{1f600}\u{1f600}\u{1f600}",
        ],
    );
    check("LPAD(a, 3, '-')", STRING, ["Hel", " Mi", "null", "---"]);
    check(
        "lpad(c, 7, '.')",
        STRING,
        ["..ab   ", "..1    ", "null", "..     "],
    );
    check("RPAD(a, 0, 'x')", STRING, ["", "", "null", ""]);
    check("LPAD(a, t, 'x')", STRING, ["H", " MiXe", "null", "xxx"]);
    // A negative length or an empty pad gives NULL (string_pad_quirks).
    check("LPAD(a, i, 'x')", STRING, ["He", "null", "null", ""]);
    check("RPAD(c, 2, a)", STRING, ["ab", "1 ", "null", "null"]);
    check(
        "LPAD('ab', -1, 'x')",
        STRING,
        ["null", "null", "null", "null"],
    );
    fails_at_run_time(
        "LPAD(a, 20000000, 'x')",
        "LPAD with a result of 20000000 characters",
    );
    rejected(
        ErrorKind::Invalid,
        &[
            ("LPAD(a, 1)", "LPAD takes 3 arguments, not 2"),
            (
                "LPAD(i, 1, 'x')",
                "argument 1 of LPAD must be CHAR or VARCHAR, not INT",
            ),
            (
                "RPAD(a, 'x', 'y')",
                "argument 2 of RPAD must be an integer, not CHAR(1)",
            ),
            (
                "LPAD(a, 1, 2)",
                "argument 3 of LPAD must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
    not_supported(&["LPAD(a, l, 'x')"]);
}

#[test]
fn repeat_replace_and_reverse() {
    check(
        "REPEAT(a, 2)",
        STRING,
        [
            "Hello WorldHello World",
            " MiXeD a1B  MiXeD a1B ",
            "null",
            "",
        ],
    );
    check("REPEAT(c, i)", STRING, ["ab   ab   ", "", "null", ""]);
    check(
        "REPEAT(u, t)",
        STRING,
        [
            "a\u{1f600}b",
            "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
            "null",
            "\u{1f600}\u{1f600}\u{1f600}",
        ],
    );
    fails_at_run_time(
        "REPEAT(a, 2000000)",
        "REPEAT with a result of 22000000 characters",
    );
    check(
        "REPLACE(a, 'o', '0')",
        STRING,
        ["Hell0 W0rld", " MiXeD a1B ", "null", ""],
    );
    check(
        "REPLACE(u, '\u{1f600}', 'xy')",
        STRING,
        ["axyb", "\u{e9}", "null", "xy"],
    );
    check(
        "REPLACE(c, ' ', '_')",
        STRING,
        ["ab___", "1____", "null", "_____"],
    );
    check(
        "REPLACE('aaa', 'aa', 'b')",
        STRING,
        ["ba", "ba", "ba", "ba"],
    );
    fails_at_run_time("REPLACE(c, a, 'x')", "REPLACE of the empty string");
    check(
        "REVERSE(a)",
        STRING,
        ["dlroW olleH", " B1a DeXiM ", "null", ""],
    );
    check(
        "REVERSE(u)",
        STRING,
        ["b\u{1f600}a", "\u{e9}", "null", "\u{1f600}"],
    );
    check("REVERSE(c)", STRING, ["   ba", "    1", "null", "     "]);
    rejected(
        ErrorKind::Invalid,
        &[
            ("REPEAT(a)", "REPEAT takes 2 arguments, not 1"),
            (
                "REPEAT(a, d)",
                "argument 2 of REPEAT must be an integer, not DOUBLE",
            ),
            ("REPLACE(a, 'x')", "REPLACE takes 3 arguments, not 2"),
            (
                "REPLACE(a, 1, 'x')",
                "argument 2 of REPLACE must be CHAR or VARCHAR, not INT",
            ),
            ("REVERSE()", "REVERSE takes 1 argument, not 0"),
            (
                "REVERSE(i)",
                "argument 1 of REVERSE must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
    not_supported(&["REPEAT(a, l)"]);
}

#[test]
fn translate_maps_code_points() {
    check(
        "TRANSLATE(a, 'lo', 'L0')",
        STRING,
        ["HeLL0 W0rLd", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRANSLATE(a, 'lol', 'xyz')",
        STRING,
        ["Hexxy Wyrxd", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRANSLATE(a, 'lo', 'L')",
        STRING,
        ["HeLL WrLd", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRANSLATE(a, 'l', CAST(NULL AS STRING))",
        STRING,
        ["Heo Word", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRANSLATE(a, CAST(NULL AS STRING), 'x')",
        STRING,
        ["Hello World", " MiXeD a1B ", "null", ""],
    );
    check(
        "TRANSLATE(u, '\u{1f600}a', 'x\u{e9}')",
        STRING,
        ["\u{e9}xb", "\u{e9}", "null", "x"],
    );
    check(
        "TRANSLATE(c, a, 'x')",
        STRING,
        ["ab", "xxxx", "null", "     "],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            ("TRANSLATE(a, 'x')", "TRANSLATE takes 3 arguments, not 2"),
            (
                "TRANSLATE(a, 'x', 1)",
                "argument 3 of TRANSLATE must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
}

#[test]
fn split_index_keeps_empty_tokens() {
    check(
        "SPLIT_INDEX(n, '.', 1)",
        STRING,
        ["0", "5e3", "null", "null"],
    );
    check(
        "SPLIT_INDEX(n, ',', 2)",
        STRING,
        ["null", "null", "null", ""],
    );
    check(
        "SPLIT_INDEX(n, ',', 3)",
        STRING,
        ["null", "null", "null", "c"],
    );
    check(
        "SPLIT_INDEX(a, ' ', 0)",
        STRING,
        ["Hello", "", "null", "null"],
    );
    check(
        "SPLIT_INDEX(n, 46, 3)",
        STRING,
        ["1", "null", "null", "null"],
    );
    check(
        "SPLIT_INDEX(n, 44, i)",
        STRING,
        ["null", "null", "null", "a"],
    );
    check(
        "SPLIT_INDEX(n, 300, 0)",
        STRING,
        ["null", "null", "null", "null"],
    );
    check(
        "SPLIT_INDEX(n, 0, 0)",
        STRING,
        ["null", "null", "null", "null"],
    );
    check(
        "SPLIT_INDEX(u, '\u{1f600}', 1)",
        STRING,
        ["b", "null", "null", ""],
    );
    check(
        "SPLIT_INDEX(n, ',', -1)",
        STRING,
        ["null", "null", "null", "null"],
    );
    fails_at_run_time(
        "SPLIT_INDEX(c, a, 0)",
        "SPLIT_INDEX with an empty separator",
    );
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "SPLIT_INDEX(n, ',')",
                "SPLIT_INDEX takes 3 arguments, not 2",
            ),
            (
                "SPLIT_INDEX(i, ',', 0)",
                "argument 1 of SPLIT_INDEX must be CHAR or VARCHAR, not INT",
            ),
            (
                "SPLIT_INDEX(n, d, 0)",
                "argument 2 of SPLIT_INDEX must be CHAR, VARCHAR or an integer, not DOUBLE",
            ),
            (
                "SPLIT_INDEX(n, ',', 'x')",
                "argument 3 of SPLIT_INDEX must be an integer, not CHAR(1)",
            ),
        ],
    );
    not_supported(&["SPLIT_INDEX(n, l, 0)", "SPLIT_INDEX(n, ',', l)"]);
}

#[test]
fn ascii_and_chr() {
    check("ASCII(a)", SqlType::Int, ["72", "32", "null", "0"]);
    check("ASCII(c)", SqlType::Int, ["97", "49", "null", "32"]);
    // The first UTF-8 byte as a signed byte (string_ascii_chr_quirks).
    check("ASCII(u)", SqlType::Int, ["97", "-61", "null", "-16"]);
    check("CHR(t)", STRING, ["\u{1}", "\u{5}", "null", "\u{3}"]);
    check("CHR(97)", STRING, ["a", "a", "a", "a"]);
    check("CHR(353)", STRING, ["a", "a", "a", "a"]);
    check("CHR(233)", STRING, ["\u{e9}", "\u{e9}", "\u{e9}", "\u{e9}"]);
    check("CHR(256)", STRING, ["\0", "\0", "\0", "\0"]);
    check("CHR(l)", STRING, ["\u{ff}", "\u{1}", "null", "\u{1}"]);
    // A negative number gives the empty string (string_ascii_chr_quirks).
    check("CHR(i)", STRING, ["\u{2}", "", "null", "\0"]);
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "ASCII(i)",
                "argument 1 of ASCII must be CHAR or VARCHAR, not INT",
            ),
            ("CHR()", "CHR takes 1 argument, not 0"),
            ("CHR(a)", "argument 1 of CHR must be an integer, not STRING"),
        ],
    );
}

#[test]
fn startswith_and_endswith_compare_bytes() {
    check(
        "STARTSWITH(a, 'Hello')",
        SqlType::Boolean,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    check(
        "startswith(a, a)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "null", "TRUE"],
    );
    check(
        "ENDSWITH(c, ' ')",
        SqlType::Boolean,
        ["TRUE", "TRUE", "null", "TRUE"],
    );
    check(
        "ENDSWITH(u, 'b')",
        SqlType::Boolean,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    check(
        "STARTSWITH(u, CAST('a\u{1f600}' AS VARCHAR(5)))",
        SqlType::Boolean,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            ("STARTSWITH(a)", "STARTSWITH takes 2 arguments, not 1"),
            (
                "ENDSWITH(a, 1)",
                "argument 2 of ENDSWITH must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
}

#[test]
fn elt_picks_a_value() {
    check(
        "ELT(i, a, u)",
        STRING,
        ["a\u{1f600}b", "null", "null", "null"],
    );
    check(
        "ELT(2, 'ab', 'cd')",
        SqlType::Char(2),
        ["cd", "cd", "cd", "cd"],
    );
    check(
        "ELT(1, 'ab', 'cde')",
        SqlType::Varchar(3),
        ["ab", "ab", "ab", "ab"],
    );
    check(
        "ELT(1, c, CAST(a AS VARCHAR(2)))",
        SqlType::Varchar(5),
        ["ab   ", "1    ", "null", "     "],
    );
    check(
        "ELT(2, a, CAST(NULL AS STRING))",
        STRING,
        ["null", "null", "null", "null"],
    );
    check(
        "ELT(CAST(NULL AS INT), 'a', 'b')",
        SqlType::Char(1),
        ["null", "null", "null", "null"],
    );
    check(
        "ELT(3, 'a', 'b')",
        SqlType::Char(1),
        ["null", "null", "null", "null"],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            ("ELT(1)", "ELT takes at least 2 arguments, not 1"),
            (
                "ELT(a, 'x')",
                "argument 1 of ELT must be an integer, not STRING",
            ),
            (
                "ELT(1, 'x', 2)",
                "argument 3 of ELT must be CHAR or VARCHAR, not INT",
            ),
        ],
    );
    // An index that is not an INT gives NULL outside the values
    // (string_ascii_chr_quirks); inside them, Flink casts it to an Integer.
    check(
        "ELT(CAST(i AS BIGINT), 'x')",
        SqlType::Char(1),
        ["null", "null", "null", "null"],
    );
    check(
        "ELT(CAST(NULL AS BIGINT), 'x')",
        SqlType::Char(1),
        ["null", "null", "null", "null"],
    );
    fails_at_run_time("ELT(t, a)", "ELT with the TINYINT index 1");
    fails_at_run_time("ELT(l, 'x', 'y')", "ELT with the BIGINT index 1");
    not_supported(&["ELT(-1, 'x')", "ELT(1 + 1, 'x')"]);
}

#[test]
fn is_alpha_is_digit_and_is_decimal() {
    check(
        "IS_ALPHA(a)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_ALPHA(SPLIT_INDEX(a, ' ', 0))",
        SqlType::Boolean,
        ["TRUE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_ALPHA(CAST('\u{e9}1' AS VARCHAR(5)))",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_ALPHA(i)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    fails_at_run_time(
        "IS_ALPHA(u)",
        "IS_ALPHA of text with a character outside ASCII",
    );
    check(
        "IS_DIGIT(SPLIT_INDEX(n, '.', 0))",
        SqlType::Boolean,
        ["TRUE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DIGIT(c)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DIGIT(5)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    check(
        "IS_DIGIT(1.5)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DIGIT(1e0)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DECIMAL(n)",
        SqlType::Boolean,
        ["FALSE", "TRUE", "FALSE", "FALSE"],
    );
    check(
        "IS_DECIMAL(5)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    check(
        "IS_DECIMAL(1e0)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    fails_at_run_time(
        "IS_DECIMAL(u)",
        "IS_DECIMAL of text with a character outside ASCII",
    );
    check(
        "IS_DECIMAL(a)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "IS_ALPHA(b)",
                "argument 1 of IS_ALPHA must be a string or a number, not BOOLEAN",
            ),
            ("IS_DIGIT()", "IS_DIGIT takes 1 argument, not 0"),
        ],
    );
}

/// What `string_is_quirks` recorded: a NULL number gives what a value of
/// its type gives, a DECIMAL is no decimal, and text that Java's
/// `Double.parseDouble` reads is.
#[test]
fn is_digit_and_is_decimal_follow_the_recording() {
    // A NULL number gives what a value of its type gives (string_is_quirks).
    check(
        "IS_DIGIT(t)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    check(
        "IS_DIGIT(d)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DIGIT(m)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "IS_DECIMAL(i)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    check(
        "IS_DECIMAL(d)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "TRUE", "TRUE"],
    );
    // A DECIMAL comes as a DecimalData, which isDecimal does not take for a
    // number (string_is_quirks).
    check(
        "IS_DECIMAL(m)",
        SqlType::Boolean,
        ["FALSE", "FALSE", "FALSE", "FALSE"],
    );
    // Text that Java's Double.parseDouble reads (string_is_quirks).
    check(
        "IS_DECIMAL(CONCAT(' ', SPLIT_INDEX(n, '.', 0), 'd '))",
        SqlType::Boolean,
        ["TRUE", "TRUE", "FALSE", "FALSE"],
    );
}

#[test]
fn url_encode_and_url_decode() {
    check(
        "URL_ENCODE(a)",
        STRING,
        ["Hello+World", "+MiXeD+a1B+", "null", ""],
    );
    check(
        "URL_ENCODE(u)",
        STRING,
        ["a%F0%9F%98%80b", "%C3%A9", "null", "%F0%9F%98%80"],
    );
    check(
        "URL_DECODE(URL_ENCODE(u))",
        STRING,
        ["a\u{1f600}b", "\u{e9}", "null", "\u{1f600}"],
    );
    check(
        "URL_DECODE(a)",
        STRING,
        ["Hello World", " MiXeD a1B ", "null", ""],
    );
    check("URL_DECODE('a%2Bb+c')", STRING, ["a+b c"; 4]);
    for sql in ["URL_DECODE('100%')", "URL_DECODE('%FF')"] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}");
        assert!(message.starts_with("a constant expression that fails"));
    }
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "URL_ENCODE(i)",
                "argument 1 of URL_ENCODE must be CHAR or VARCHAR, not INT",
            ),
            ("URL_DECODE(a, a)", "URL_DECODE takes 1 argument, not 2"),
        ],
    );
}

#[test]
fn inet_aton_and_inet_ntoa() {
    check(
        "INET_ATON(n)",
        SqlType::BigInt,
        ["2130706433", "null", "null", "null"],
    );
    check(
        "INET_ATON(a)",
        SqlType::BigInt,
        ["null", "null", "null", "null"],
    );
    for (address, number) in [
        ("127.1", "2130706433"),
        ("10.1.2", "167837698"),
        ("255", "255"),
        ("001.002.003.004", "16909060"),
        ("256", "null"),
        ("1.2.3.4.5", "null"),
        ("1..2", "null"),
        ("1.2.3.256", "null"),
    ] {
        check(
            &format!("INET_ATON('{address}')"),
            SqlType::BigInt,
            [number; 4],
        );
    }
    check(
        "INET_NTOA(i)",
        STRING,
        ["0.0.0.2", "null", "null", "0.0.0.0"],
    );
    check(
        "INET_NTOA(l)",
        STRING,
        ["null", "0.0.0.1", "null", "0.0.0.1"],
    );
    check("INET_NTOA(2130706433)", STRING, ["127.0.0.1"; 4]);
    check("INET_NTOA(4294967295)", STRING, ["255.255.255.255"; 4]);
    rejected(
        ErrorKind::Invalid,
        &[
            (
                "INET_ATON(i)",
                "argument 1 of INET_ATON must be CHAR or VARCHAR, not INT",
            ),
            (
                "INET_NTOA(a)",
                "argument 1 of INET_NTOA must be an integer, not STRING",
            ),
        ],
    );
}

#[test]
fn other_names_stay_unknown() {
    for (sql, message) in [
        ("`LPAD`(a, 1, 'x')", "the function LPAD"),
        ("HASH_CODE(a)", "the function HASH_CODE"),
        ("JSON_QUOTE(a)", "the function JSON_QUOTE"),
        ("JSON_UNQUOTE(a)", "the function JSON_UNQUOTE"),
    ] {
        assert_eq!(
            bind_error(sql),
            (ErrorKind::NotSupported, message.to_owned()),
            "{sql}"
        );
    }
}

#[test]
fn each_call_prints_as_written() {
    for (sql, text) in [
        ("lpad(a, 5, 'x')", "LPAD($0, 5, 'x')"),
        ("startswith(a, 'H')", "STARTSWITH($0, 'H')"),
        ("ELT(1, a, c)", "ELT(1, $0, $2)"),
        ("REVERSE(a)", "REVERSE($0)"),
    ] {
        assert_eq!(typed(sql).to_string(), text, "{sql}");
    }
    assert!(matches!(
        typed("REVERSE(a)").kind,
        ExprKind::StringExtra {
            function: StringExtraFunction::Reverse,
            ..
        }
    ));
    assert_eq!(StringExtraFunction::SplitIndex.to_string(), "SPLIT_INDEX");
}
