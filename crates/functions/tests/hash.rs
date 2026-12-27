//! The hashing and encoding functions written in SQL: their result types,
//! their values on empty, padded, non-ASCII and `NULL` strings, and the
//! calls racewater rejects.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Float64Array, Int32Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{
    Columns, EvalErrorKind, ExprKind, HashFunction, TypedExpr, Value, bind, evaluate,
};

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

/// The columns of [`batch`].
fn columns() -> Vec<(&'static str, SqlType)> {
    vec![
        ("v", STRING),
        ("c", SqlType::Char(3)),
        ("i", SqlType::Int),
        ("b", SqlType::Boolean),
        ("d", SqlType::Double),
        ("e", STRING),
    ]
}

/// The columns of [`batch`], none marked as a source column.
fn unmarked() -> Columns {
    Columns::new(
        columns()
            .into_iter()
            .map(|(n, t)| (n.to_owned(), t))
            .collect(),
    )
}

/// The columns of [`batch`], each straight from a source table.
fn lookup() -> Columns {
    unmarked().with_source_columns(vec![true; columns().len()])
}

/// [`batch`] with these values in `i`.
fn with_i(values: [Option<i32>; 4]) -> RecordBatch {
    let batch = batch();
    let mut arrays = batch.columns().to_vec();
    arrays[2] = Arc::new(Int32Array::from_iter(values));
    RecordBatch::try_new(batch.schema(), arrays).unwrap()
}

/// Four rows: "abc", the empty string, `NULL`, and U+1F600 (outside the
/// BMP) with U+00E9. `c` holds CHAR(3) values with their padding, `e`
/// Base64 text.
fn batch() -> RecordBatch {
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter([
            Some("abc"),
            Some(""),
            None,
            Some("\u{1F600}\u{e9}"),
        ])),
        Arc::new(StringArray::from_iter([
            Some("1  "),
            Some("   "),
            None,
            Some("ab "),
        ])),
        Arc::new(Int32Array::from_iter([
            Some(256),
            Some(224),
            None,
            Some(512),
        ])),
        Arc::new(BooleanArray::from_iter([
            Some(true),
            Some(false),
            None,
            Some(true),
        ])),
        Arc::new(Float64Array::from_iter([
            Some(1.0),
            Some(2.0),
            None,
            Some(3.0),
        ])),
        Arc::new(StringArray::from_iter([
            Some("YWJj"),
            Some(""),
            None,
            Some("8J+YgMOp"),
        ])),
    ];
    let fields: Vec<Field> = columns()
        .into_iter()
        .map(|(n, t)| Field::new(n, t.arrow(), true))
        .collect();
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays).unwrap()
}

/// A batch of one row with the string `value` in `v` and `e`.
fn one_row(value: &str) -> RecordBatch {
    let arrays: Vec<ArrayRef> = columns()
        .into_iter()
        .map(|(_, t)| -> ArrayRef {
            match t {
                SqlType::Int => Arc::new(Int32Array::from_iter([Some(256)])),
                SqlType::Boolean => Arc::new(BooleanArray::from_iter([Some(true)])),
                SqlType::Double => Arc::new(Float64Array::from_iter([Some(1.0)])),
                SqlType::Char(_) => Arc::new(StringArray::from_iter([Some("1  ")])),
                _ => Arc::new(StringArray::from_iter([Some(value)])),
            }
        })
        .collect();
    let fields: Vec<Field> = columns()
        .into_iter()
        .map(|(n, t)| Field::new(n, t.arrow(), true))
        .collect();
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays).unwrap()
}

/// The expression of `SELECT <sql> FROM src`.
fn expr(sql: &str) -> Expr {
    let statement = parse(&format!("INSERT INTO out SELECT {sql} FROM src"))
        .pop()
        .unwrap()
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
    let Statement::Insert(insert) = statement else {
        panic!("{sql}: not an INSERT");
    };
    match insert.query.items.into_iter().next() {
        Some(SelectItem::Expr { expr, .. }) => expr,
        other => panic!("{sql}: {other:?}"),
    }
}

fn typed(sql: &str) -> TypedExpr {
    bind(&expr(sql), &lookup()).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn bind_error(sql: &str) -> (ErrorKind, String) {
    let error = bind(&expr(sql), &lookup()).expect_err(sql);
    (error.kind(), error.message().to_owned())
}

/// The values of `sql` for each row of `batch`, `null` for `NULL`.
fn run_on(sql: &str, batch: &RecordBatch) -> Vec<String> {
    let array = evaluate(&typed(sql), batch).unwrap_or_else(|e| panic!("{sql}: {e}"));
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
    assert_eq!(run_on(sql, &batch()), expected, "{sql}");
}

fn eval_error(sql: &str, value: &str) -> (EvalErrorKind, String) {
    let error = evaluate(&typed(sql), &one_row(value)).expect_err(sql);
    (error.kind(), error.message().to_owned())
}

#[test]
fn hashes_are_lower_case_hex_of_the_utf8_bytes() {
    check(
        "MD5(v)",
        SqlType::Char(32),
        [
            "900150983cd24fb0d6963f7d28e17f72",
            "d41d8cd98f00b204e9800998ecf8427e",
            "null",
            &run_on("MD5(FROM_BASE64('8J+YgMOp'))", &one_row("x"))[0],
        ],
    );
    check(
        "sha1(v)",
        SqlType::Char(40),
        [
            "a9993e364706816aba3e25717850c26c9cd0d89d",
            "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "null",
            &run_on("SHA1(FROM_BASE64(e))", &one_row("8J+YgMOp"))[0],
        ],
    );
    assert_eq!(typed("SHA224(v)").data_type, SqlType::Char(56));
    assert_eq!(typed("SHA256(v)").data_type, SqlType::Char(64));
    assert_eq!(typed("SHA384(v)").data_type, SqlType::Char(96));
    assert_eq!(typed("SHA512(v)").data_type, SqlType::Char(128));
    assert_eq!(
        run_on("SHA256(v)", &batch())[..3],
        [
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "null",
        ]
    );
    for name in ["SHA224", "SHA384", "SHA512"] {
        let values = run_on(&format!("{name}(v)"), &batch());
        assert_eq!(values[2], "null", "{name}");
        assert!(
            values[0]
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
    }
}

#[test]
fn char_values_are_hashed_with_their_padding() {
    assert_eq!(
        run_on("HEX(c)", &batch()),
        ["312020", "202020", "null", "616220"]
    );
    assert_eq!(
        run_on("MD5(c)", &batch())[0],
        run_on("MD5(v)", &one_row("1  "))[0]
    );
    assert_ne!(
        run_on("MD5(c)", &batch())[0],
        run_on("MD5(v)", &one_row("1"))[0]
    );
    assert_eq!(
        run_on("MD5(CAST(i AS CHAR(5)))", &batch())[0],
        run_on("MD5(v)", &one_row("256  "))[0]
    );
}

#[test]
fn sha2_takes_a_literal_length() {
    for (bits, name) in [
        (224, "SHA224"),
        (256, "SHA256"),
        (384, "SHA384"),
        (512, "SHA512"),
    ] {
        let sql = format!("SHA2(v, {bits})");
        assert_eq!(typed(&sql).data_type, SqlType::Varchar(128), "{sql}");
        assert_eq!(
            run_on(&sql, &batch()),
            run_on(&format!("{name}(v)"), &batch()),
            "{sql}"
        );
    }
    check(
        "SHA2(c, CAST(NULL AS INT))",
        SqlType::Varchar(128),
        ["null", "null", "null", "null"],
    );
    check(
        "SHA2(v, CAST(NULL AS BIGINT))",
        SqlType::Varchar(128),
        ["null", "null", "null", "null"],
    );
}

/// A length from a source column is Java's algorithm "SHA-" + length on
/// each row, so 1 is SHA-1, as Flink printed in the case
/// `hash_sha2_column_lengths`.
#[test]
fn sha2_takes_a_length_from_a_source_column() {
    let sha = |name: &str, row: usize| run_on(&format!("{name}(v)"), &batch())[row].clone();
    check(
        "SHA2(v, i)",
        SqlType::Varchar(128),
        [
            &sha("SHA256", 0),
            &sha("SHA224", 1),
            "null",
            &sha("SHA512", 3),
        ],
    );
    assert_eq!(
        run_on("SHA2(v, i)", &with_i([Some(1), Some(384), None, Some(1)])),
        [
            sha("SHA1", 0),
            sha("SHA384", 1),
            "null".to_owned(),
            sha("SHA1", 3),
        ]
    );
    for bits in [0, 2, 128, 1024, -256] {
        let error = evaluate(&typed("SHA2(v, i)"), &with_i([Some(bits); 4])).expect_err("bits");
        assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{bits}: {error}");
        assert!(
            error.message().starts_with("SHA2 with the length "),
            "{error}"
        );
    }
    assert_eq!(typed("SHA2(v, i)").to_string(), "SHA2($0, $2)");
}

/// A length that is not straight from a source table may be a constant
/// that Flink folds to a literal while planning, where 1 fails the job.
#[test]
fn sha2_rejects_a_length_that_is_not_a_source_column() {
    let message = "SHA2 with a length that is not a column of a source table: Flink \
                   may fold it to a literal while planning, and what it does then is \
                   not checked yet";
    for columns in [
        unmarked(),
        unmarked().with_source_columns(vec![true, true, false]),
        unmarked().with_source_columns(vec![true, true]),
    ] {
        let error = bind(&expr("SHA2(v, i)"), &columns).expect_err("unmarked");
        assert_eq!(error.kind(), ErrorKind::NotSupported, "{error}");
        assert_eq!(error.message(), message);
    }
    for sql in [
        "SHA2(v, i - 255)",
        "SHA2(v, CAST(i AS BIGINT))",
        "SHA2(v, -i)",
    ] {
        assert_eq!(
            bind_error(sql),
            (ErrorKind::NotSupported, message.to_owned()),
            "{sql}"
        );
    }
    // Marking the length column is enough.
    let columns = unmarked().with_source_columns(vec![false, false, true]);
    assert!(bind(&expr("SHA2(v, i)"), &columns).is_ok());
}

#[test]
fn hex_and_base64_of_strings() {
    check("HEX(v)", STRING, ["616263", "", "null", "F09F9880C3A9"]);
    check("TO_BASE64(v)", STRING, ["YWJj", "", "null", "8J+YgMOp"]);
    check(
        "FROM_BASE64(e)",
        STRING,
        ["abc", "", "null", "\u{1F600}\u{e9}"],
    );
    check(
        "FROM_BASE64(TO_BASE64(v))",
        STRING,
        ["abc", "", "null", "\u{1F600}\u{e9}"],
    );
    assert_eq!(run_on("TO_BASE64(c)", &batch())[0], "MSAg");
    assert_eq!(run_on("from_base64('Zm9v')", &one_row("x")), ["foo"]);
}

#[test]
fn from_base64_stops_the_job_on_bad_input() {
    for input in ["Zm9v!", "Z", "Zg=", "Zm9v=", "Zg=A", "Zm 9v"] {
        let (kind, message) = eval_error("FROM_BASE64(v)", input);
        assert_eq!(kind, EvalErrorKind::JobFails, "{input}: {message}");
        assert!(message.starts_with("FROM_BASE64: "), "{input}: {message}");
    }
    for input in ["Zg==Zg==", "/w=="] {
        let (kind, message) = eval_error("FROM_BASE64(v)", input);
        assert_eq!(kind, EvalErrorKind::NotSupported, "{input}: {message}");
    }
    // Unused bits in the last character are ignored, as Flink printed.
    assert_eq!(run_on("FROM_BASE64(v)", &one_row("QR==")), ["A"]);
    assert_eq!(run_on("FROM_BASE64('QR')", &one_row("x")), ["A"]);
    // A failing constant is not supported: Flink computes it while planning.
    let (kind, message) = bind_error("FROM_BASE64('Zg=A')");
    assert_eq!(kind, ErrorKind::NotSupported, "{message}");
    assert!(
        message.contains("a constant expression that fails"),
        "{message}"
    );
}

#[test]
fn hash_calls_print_with_their_names() {
    assert_eq!(typed("md5(v)").to_string(), "MD5($0)");
    assert_eq!(typed("SHA2(c, 384)").to_string(), "SHA2($1, 384)");
    assert_eq!(typed("To_Base64('a')").to_string(), "TO_BASE64('a')");
    let typed = typed("SHA2(v, 256)");
    assert_eq!(
        typed.kind,
        ExprKind::Hash {
            function: HashFunction::Sha2,
            args: vec![
                TypedExpr {
                    kind: ExprKind::Column(0),
                    data_type: STRING,
                },
                TypedExpr {
                    kind: ExprKind::Literal(Some(Value::Integer(256))),
                    data_type: SqlType::Int,
                },
            ],
        }
    );
    assert_eq!(typed.column_refs().collect::<Vec<_>>(), [(0, STRING)]);
    assert_eq!(HashFunction::FromBase64.name(), "FROM_BASE64");
}

#[test]
fn flink_rejects_these_calls() {
    for sql in [
        "MD5(i)",
        "SHA1(b)",
        "SHA256(d)",
        "TO_BASE64(i)",
        "FROM_BASE64(b)",
        "SHA2(i, 256)",
        "SHA2(v, d)",
        "SHA2(v, v)",
        "SHA2(v, 256.0)",
        "MD5()",
        "MD5(v, v)",
        "SHA2(v)",
        "SHA2(v, 256, 1)",
        "HEX()",
        "HEX(v, v)",
        "MD5(nope)",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::Invalid, "{sql}: {message}");
    }
    assert_eq!(bind_error("MD5()").1, "MD5 takes 1 argument, not 0");
    assert_eq!(bind_error("SHA2(v)").1, "SHA2 takes 2 arguments, not 1");
    assert_eq!(bind_error("MD5(i)").1, "MD5 takes a string, not INT");
    assert_eq!(
        bind_error("SHA2(v, d)").1,
        "SHA2 takes an integer length, not DOUBLE"
    );
}

#[test]
fn racewater_does_not_follow_these_calls_yet() {
    for sql in [
        "SHA2(v, 1)",
        "SHA2(v, 0)",
        "SHA2(v, 128)",
        "SHA2(v, 9999999999)",
        "SHA2(v, -256)",
        "SHA2(v, CAST(256 AS BIGINT))",
        "SHA2(v, 200 + 24)",
        // HEX of an integer or another type is a math function.
        "HEX(i)",
        "HEX(b)",
        // Quoted names are not the built-in functions.
        "`MD5`(v)",
        // Not a hashing function.
        "CBRT(v)",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}: {message}");
    }
    assert!(bind_error("SHA2(v, 128)").1.contains("the length 128"));
    assert_eq!(
        bind_error("SHA2(v, CAST(256 AS BIGINT))").1,
        "SHA2 with a constant length that is not a literal: Flink computes it \
         while planning, and what it does then is not checked yet"
    );
    assert_eq!(bind_error("HEX(i)").1, "the function HEX");
}

#[test]
fn an_argument_that_fails_fails_the_function() {
    // `i` is 224 in the second row.
    let sql = "MD5(CAST(10 / (i - 224) AS STRING))";
    let error = evaluate(&typed(sql), &batch()).expect_err(sql);
    assert_eq!(error.kind(), EvalErrorKind::JobFails);
    assert!(
        error.message().starts_with("integer division by zero"),
        "{error}"
    );
}
