//! Binding and evaluating expressions written in SQL, over a batch with a
//! column of each type and the edge values of each. Each result is read
//! through `CAST(x AS STRING)`, so BOOLEAN reads `TRUE` or `FALSE`.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Decimal128Array, Float32Array, Float64Array, Int8Array,
    Int16Array, Int32Array, Int64Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, Location, parse};

use racewater_functions::{
    ColumnLookup, Columns, EvalErrorKind, ExprKind, TypedExpr, bind, evaluate,
};

const DEC: SqlType = SqlType::Decimal {
    precision: 5,
    scale: 2,
};

/// The columns of [`batch`].
fn columns() -> Columns {
    Columns::new(
        [
            ("b", SqlType::Boolean),
            ("t", SqlType::TinyInt),
            ("s", SqlType::SmallInt),
            ("i", SqlType::Int),
            ("l", SqlType::BigInt),
            ("f", SqlType::Float),
            ("d", SqlType::Double),
            ("m", DEC),
            ("c", SqlType::Char(3)),
            ("v", SqlType::Varchar(MAX_LENGTH)),
        ]
        .into_iter()
        .map(|(n, t)| (n.to_owned(), t))
        .collect(),
    )
}

/// Four rows: the largest values, the smallest, NULLs, and zeros or NaN.
fn batch() -> RecordBatch {
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(BooleanArray::from_iter([
            Some(true),
            Some(false),
            None,
            Some(true),
        ])),
        Arc::new(Int8Array::from_iter([Some(127), Some(-128), None, Some(0)])),
        Arc::new(Int16Array::from_iter([
            Some(32767),
            Some(-32768),
            None,
            Some(2),
        ])),
        Arc::new(Int32Array::from_iter([
            Some(i32::MAX),
            Some(i32::MIN),
            None,
            Some(0),
        ])),
        Arc::new(Int64Array::from_iter([
            Some(i64::MAX),
            Some(i64::MIN),
            None,
            Some(-1),
        ])),
        Arc::new(Float32Array::from_iter([
            Some(1.5),
            Some(-0.0),
            None,
            Some(f32::NAN),
        ])),
        Arc::new(Float64Array::from_iter([
            Some(2.5),
            Some(0.0),
            None,
            Some(f64::NAN),
        ])),
        Arc::new(
            Decimal128Array::from_iter([Some(125), Some(-5), None, Some(0)])
                .with_data_type(DEC.arrow()),
        ),
        Arc::new(StringArray::from_iter([
            Some("ab "),
            Some("1  "),
            None,
            Some("x  "),
        ])),
        Arc::new(StringArray::from_iter([
            Some("ab"),
            Some(" 12 "),
            None,
            Some("yes"),
        ])),
    ];
    let fields: Vec<Field> = ["b", "t", "s", "i", "l", "f", "d", "m", "c", "v"]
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
    let Statement::Insert(insert) = statement else {
        panic!("{sql}: not an INSERT");
    };
    match insert.query.items.into_iter().next() {
        Some(SelectItem::Expr { expr, .. }) => expr,
        other => panic!("{sql}: {other:?}"),
    }
}

fn typed(sql: &str) -> TypedExpr {
    bind(&expr(sql), &columns()).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn type_of(sql: &str) -> SqlType {
    typed(sql).data_type
}

fn bind_error(sql: &str) -> (ErrorKind, String) {
    let error = bind(&expr(sql), &columns()).expect_err(sql);
    (error.kind(), error.message().to_owned())
}

/// The value of `sql` for each row of [`batch`], as `CAST(x AS STRING)`
/// gives it.
fn run(sql: &str) -> Vec<String> {
    let text = TypedExpr {
        kind: ExprKind::Cast(Box::new(typed(sql))),
        data_type: SqlType::Varchar(MAX_LENGTH),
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
    assert_eq!(type_of(sql), data_type, "{sql}");
    assert_eq!(run(sql), expected, "{sql}");
}

#[test]
fn literals_have_flinks_types() {
    assert_eq!(type_of("1"), SqlType::Int);
    assert_eq!(type_of("2147483648"), SqlType::BigInt);
    assert_eq!(
        type_of("0.105"),
        SqlType::Decimal {
            precision: 4,
            scale: 3
        }
    );
    assert_eq!(type_of("1e3"), SqlType::Double);
    assert_eq!(type_of("'abc'"), SqlType::Char(3));
    assert_eq!(type_of("TRUE"), SqlType::Boolean);
    assert_eq!(run("1e3"), ["1000.0"; 4]);
    assert_eq!(run("'abc'"), ["abc"; 4]);
    assert_eq!(run("FALSE"), ["FALSE"; 4]);
    assert_eq!(run("-2147483647"), ["-2147483647"; 4]);
    assert_eq!(run("-1.5"), ["-1.5"; 4]);
    assert_eq!(run("CAST(NULL AS INT)"), ["null"; 4]);
    assert_eq!(typed("CAST(NULL AS INT)").kind, ExprKind::Literal(None));
}

/// A string literal is a CHAR of its length in UTF-16 code units, as
/// Calcite counts it, so a character outside the Basic Multilingual Plane
/// counts twice. A CAST to a CHAR of that length keeps the value as it is
/// (Calcite drops the cast); other CASTs cut and pad in characters, as
/// Flink's `CharVarCharTrimPadCastRule` does. The case
/// `cast_literal_outside_bmp` records this.
#[test]
fn string_literals_count_utf16_units_and_casts_count_characters() {
    let face = "\u{1F600}";
    assert_eq!(type_of(&format!("'{face}'")), SqlType::Char(2));
    assert_eq!(type_of(&format!("'{face}a'")), SqlType::Char(3));
    assert_eq!(type_of("'\u{e9}'"), SqlType::Char(1));
    let face_a = format!("{face}a");
    assert_eq!(run(&format!("'{face_a}'")), [face_a.as_str(); 4]);
    let same = format!("CAST('{face}' AS CHAR(2))");
    assert_eq!(typed(&same).kind, typed(&format!("'{face}'")).kind);
    check(&same, SqlType::Char(2), [face; 4]);
    let padded = format!("{face}  ");
    check(
        &format!("CAST('{face}' AS CHAR(3))"),
        SqlType::Char(3),
        [padded.as_str(); 4],
    );
    let two = format!("{face}{face} ");
    check(
        &format!("CAST('{face}{face}' AS CHAR(3))"),
        SqlType::Char(3),
        [two.as_str(); 4],
    );
    check(
        &format!("CAST('{face}ab' AS VARCHAR(2))"),
        SqlType::Varchar(2),
        [face_a.as_str(); 4],
    );
    check(
        &format!("CAST('{face}' AS CHAR(2)) = '{face}'"),
        SqlType::Boolean,
        ["TRUE"; 4],
    );
}

#[test]
fn literals_racewater_does_not_follow_yet() {
    for sql in [
        "NULL",
        "''",
        "-2147483648",
        "9223372036854775808",
        "1e400",
        "0.12345678901234567890123456789012345678",
        "NULL IS NULL",
    ] {
        assert_eq!(bind_error(sql).0, ErrorKind::NotSupported, "{sql}");
    }
    assert_eq!(
        bind_error("NULL").1,
        "NULL without a type: write CAST(NULL AS type)"
    );
}

#[test]
fn integer_arithmetic_wraps_like_java() {
    check(
        "t + CAST(1 AS TINYINT)",
        SqlType::TinyInt,
        ["-128", "-127", "null", "1"],
    );
    check(
        "i + 1",
        SqlType::Int,
        ["-2147483648", "-2147483647", "null", "1"],
    );
    check("i * 2", SqlType::Int, ["-2", "0", "null", "0"]);
    check(
        "l + 1",
        SqlType::BigInt,
        ["-9223372036854775808", "-9223372036854775807", "null", "0"],
    );
    check(
        "l - 1",
        SqlType::BigInt,
        ["9223372036854775806", "9223372036854775807", "null", "-2"],
    );
    check("s * s", SqlType::SmallInt, ["1", "0", "null", "4"]);
    check("-t", SqlType::TinyInt, ["-127", "-128", "null", "0"]);
    check(
        "-l",
        SqlType::BigInt,
        ["-9223372036854775807", "-9223372036854775808", "null", "1"],
    );
}

#[test]
fn integer_division_truncates_and_modulo_takes_the_right_type() {
    check(
        "i / -1",
        SqlType::Int,
        ["-2147483647", "-2147483648", "null", "0"],
    );
    check(
        "l / -1",
        SqlType::BigInt,
        ["-9223372036854775807", "-9223372036854775808", "null", "1"],
    );
    check(
        "t / CAST(-1 AS TINYINT)",
        SqlType::TinyInt,
        ["-127", "-128", "null", "0"],
    );
    check("l % -1", SqlType::Int, ["0", "0", "null", "0"]);
    check("i % 3", SqlType::Int, ["1", "-2", "null", "0"]);
    check(
        "s % CAST(7 AS TINYINT)",
        SqlType::TinyInt,
        ["0", "-1", "null", "2"],
    );
}

#[test]
fn integer_division_by_zero_fails_the_job() {
    let (kind, message) = eval_error("i / (i - i)");
    assert_eq!(kind, EvalErrorKind::JobFails);
    assert_eq!(
        message,
        "integer division by zero (java.lang.ArithmeticException: / by zero)"
    );
    let (kind, message) = eval_error("l % (l - l)");
    assert_eq!(kind, EvalErrorKind::JobFails);
    assert!(message.starts_with("integer modulo by zero"), "{message}");
}

#[test]
fn float_and_double_arithmetic_is_ieee() {
    check("f + 1", SqlType::Float, ["2.5", "1.0", "null", "NaN"]);
    check("f * t", SqlType::Float, ["190.5", "0.0", "null", "NaN"]);
    check("d / 0", SqlType::Double, ["Infinity", "NaN", "null", "NaN"]);
    check(
        "-d / 0",
        SqlType::Double,
        ["-Infinity", "NaN", "null", "NaN"],
    );
    check("d - f", SqlType::Double, ["1.0", "0.0", "null", "NaN"]);
    // FLOAT with DOUBLE is the left operand's type, computed in it.
    check("f + d", SqlType::Float, ["4.0", "0.0", "null", "NaN"]);
    check("d + f", SqlType::Double, ["4.0", "0.0", "null", "NaN"]);
    check(
        "CAST(0.1 AS FLOAT) + d",
        SqlType::Float,
        ["2.6", "0.1", "null", "NaN"],
    );
    check(
        "d + CAST(0.1 AS FLOAT)",
        SqlType::Double,
        ["2.600000001490116", "0.10000000149011612", "null", "NaN"],
    );
    check("m + d", SqlType::Double, ["3.75", "-0.05", "null", "NaN"]);
    check("m * f", SqlType::Double, ["1.875", "0.0", "null", "NaN"]);
    check("-f", SqlType::Float, ["-1.5", "0.0", "null", "NaN"]);
    check("-d", SqlType::Double, ["-2.5", "-0.0", "null", "NaN"]);
}

#[test]
fn decimal_arithmetic_rounds_half_up_and_overflows_to_null() {
    let dec = |precision, scale| SqlType::Decimal { precision, scale };
    check("m + 0.105", dec(7, 3), ["1.355", "0.055", "null", "0.105"]);
    check("m * m", dec(11, 4), ["1.5625", "0.0025", "null", "0.0000"]);
    check(
        "m / 3",
        dec(16, 13),
        [
            "0.4166666666667",
            "-0.0166666666667",
            "null",
            "0.0000000000000",
        ],
    );
    check("m % 1", dec(5, 2), ["0.25", "-0.05", "null", "0.00"]);
    // DECIMAL(5, 2) - INT, with INT as DECIMAL(10, 0): Flink's addition rule
    // gives max(3, 10) + 2 + 1 = 13 digits (as DECIMAL(10, 2) - INT is
    // DECIMAL(13, 2) in the case project_decimal_arithmetic).
    check(
        "m - i",
        dec(13, 2),
        ["-2147483645.75", "2147483647.95", "null", "0.00"],
    );
    check("-m", DEC, ["-1.25", "0.05", "null", "0.00"]);
    check(
        "CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0)) \
         + CAST(t AS DECIMAL(38, 0))",
        dec(38, 0),
        [
            "null",
            "99999999999999999999999999999999999871",
            "null",
            "99999999999999999999999999999999999999",
        ],
    );
    let (kind, message) = eval_error("m / (m - m)");
    assert_eq!(kind, EvalErrorKind::JobFails);
    assert!(message.starts_with("DECIMAL division by zero"), "{message}");
    assert_eq!(eval_error("m % (m - m)").0, EvalErrorKind::JobFails);
}

#[test]
fn comparisons_of_numbers() {
    let b = SqlType::Boolean;
    check("i > 0", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("t < s", b, ["TRUE", "FALSE", "null", "TRUE"]);
    check("l >= i", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("i <= l", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("i <> 0", b, ["TRUE", "TRUE", "null", "FALSE"]);
    // FLOAT and DOUBLE compare as IEEE numbers: -0.0 = 0.0, NaN <> NaN.
    check("f = d", b, ["FALSE", "TRUE", "null", "FALSE"]);
    check("f <> d", b, ["TRUE", "FALSE", "null", "TRUE"]);
    check("f < i", b, ["TRUE", "FALSE", "null", "FALSE"]);
    // `=` and `<>` cast both sides to the common type: FLOAT when the FLOAT
    // is on the left, DOUBLE when the DOUBLE is.
    check(
        "CAST(d / 3 AS FLOAT) = d / 3",
        b,
        ["TRUE", "TRUE", "null", "FALSE"],
    );
    check(
        "CAST(d / 3 AS FLOAT) <> d / 3",
        b,
        ["FALSE", "FALSE", "null", "TRUE"],
    );
    check(
        "d / 3 = CAST(d / 3 AS FLOAT)",
        b,
        ["FALSE", "TRUE", "null", "FALSE"],
    );
    // DECIMAL with DOUBLE: `<`, `<=`, `>` and `>=` use Double.compare (0.0 >
    // -0.0, NaN above all); `=` and `<>` compare two doubles as IEEE numbers.
    check("m - m > -d", b, ["TRUE", "TRUE", "null", "FALSE"]);
    check("m < d", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check("m = d", b, ["FALSE", "FALSE", "null", "FALSE"]);
    check("m - m = -d", b, ["FALSE", "TRUE", "null", "FALSE"]);
    check("-d <> m - m", b, ["TRUE", "FALSE", "null", "TRUE"]);
    // DECIMAL with exact numbers compares exactly.
    check("m < 1.3", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check("m = 1.250", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("m > i", b, ["FALSE", "TRUE", "null", "FALSE"]);
    check("m >= t", b, ["FALSE", "TRUE", "null", "TRUE"]);
    check("i = CAST(NULL AS INT)", b, ["null"; 4]);
}

#[test]
fn comparisons_of_strings_and_booleans() {
    let b = SqlType::Boolean;
    check("v = v", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check(
        "v > CAST(c AS STRING)",
        b,
        ["FALSE", "FALSE", "null", "TRUE"],
    );
    check("c = c", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check(
        "c < CAST(v AS CHAR(3))",
        b,
        ["FALSE", "FALSE", "null", "TRUE"],
    );
    check("b = (i > 0)", b, ["TRUE", "TRUE", "null", "FALSE"]);
    check("b > (i > 0)", b, ["FALSE", "FALSE", "null", "TRUE"]);
}

/// CHAR with VARCHAR, and CHAR values of two lengths, compare byte by byte
/// with the trailing spaces of the CHAR, as the cases `compare_char_varchar`
/// and `compare_char_varchar_more` show.
#[test]
fn comparisons_of_char_with_varchar_count_trailing_spaces() {
    let b = SqlType::Boolean;
    check("c = v", b, ["FALSE", "FALSE", "null", "FALSE"]);
    check("v <> c", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check("c = 'ab'", b, ["FALSE", "FALSE", "null", "FALSE"]);
    check("c = 'ab '", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("c <> 'ab'", b, ["TRUE", "TRUE", "null", "TRUE"]);
    check(
        "CAST(c AS VARCHAR(2)) = 'ab'",
        b,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    check("c > v", b, ["TRUE", "TRUE", "null", "FALSE"]);
    check("v < c", b, ["TRUE", "TRUE", "null", "FALSE"]);
    check("c <= v", b, ["FALSE", "FALSE", "null", "TRUE"]);
    check("v >= c", b, ["FALSE", "FALSE", "null", "TRUE"]);
    check(
        "NULLIF(c, v)",
        SqlType::Char(3),
        ["ab ", "1  ", "null", "x  "],
    );
    check(
        "NULLIF(CAST(c AS VARCHAR(2)), 'ab')",
        SqlType::Varchar(2),
        ["null", "1 ", "null", "x "],
    );
    // CHAR values of two lengths in order, by bytes with the trailing
    // spaces (compare_char_varchar_more).
    check("c < 'ab'", b, ["FALSE", "TRUE", "null", "FALSE"]);
    check("c >= 'ab'", b, ["TRUE", "FALSE", "null", "TRUE"]);
}

/// A DECIMAL becomes a DOUBLE as Flink's `DecimalDataUtils.doubleValue`
/// does: up to precision 18, the unscaled value as a double divided by
/// 10^scale (two roundings); above, the nearest double. 9007199254740993
/// (2^53 + 1) with scale 2 gives 90071992547409.921875 at precision 18 and
/// 90071992547409.9375 at precision 19.
#[test]
fn decimal_to_double_follows_flink() {
    let b = SqlType::Boolean;
    for sql in [
        "CAST(CAST('90071992547409.93' AS DECIMAL(18, 2)) AS DOUBLE) = 90071992547409.921875e0",
        "CAST(CAST('90071992547409.93' AS DECIMAL(19, 2)) AS DOUBLE) = 90071992547409.9375e0",
        "CAST(CAST('90071992547409.93' AS DECIMAL(18, 2)) AS FLOAT) \
         = CAST(90071992547409.921875e0 AS FLOAT)",
        // Comparisons with a DOUBLE.
        "CAST('90071992547409.93' AS DECIMAL(18, 2)) = 90071992547409.921875e0",
        "CAST('90071992547409.93' AS DECIMAL(18, 2)) <= 90071992547409.921875e0",
        "CAST('90071992547409.93' AS DECIMAL(19, 2)) = 90071992547409.9375e0",
        "CAST('90071992547409.93' AS DECIMAL(19, 2)) > 90071992547409.921875e0",
        // Arithmetic with a DOUBLE.
        "CAST('90071992547409.93' AS DECIMAL(18, 2)) - 90071992547409.921875e0 = 0e0",
        "CAST('90071992547409.93' AS DECIMAL(19, 2)) - 90071992547409.9375e0 = 0e0",
    ] {
        check(sql, b, ["TRUE"; 4]);
    }
}

#[test]
fn logic_is_three_valued() {
    let b = SqlType::Boolean;
    check("b AND (i > 0)", b, ["TRUE", "FALSE", "null", "FALSE"]);
    check("b OR (i > 0)", b, ["TRUE", "FALSE", "null", "TRUE"]);
    check("NOT b", b, ["FALSE", "TRUE", "null", "FALSE"]);
    check(
        "(i > 0) AND CAST(NULL AS BOOLEAN)",
        b,
        ["null", "FALSE", "null", "FALSE"],
    );
    check(
        "(i > 0) OR CAST(NULL AS BOOLEAN)",
        b,
        ["TRUE", "null", "null", "null"],
    );
    check(
        "CAST(NULL AS BOOLEAN) AND (i > 0)",
        b,
        ["null", "FALSE", "null", "FALSE"],
    );
    check(
        "CAST(NULL AS BOOLEAN) OR (i > 0)",
        b,
        ["TRUE", "null", "null", "null"],
    );
    check("i IS NULL", b, ["FALSE", "FALSE", "TRUE", "FALSE"]);
    check("i IS NOT NULL", b, ["TRUE", "TRUE", "FALSE", "TRUE"]);
    check("CAST(NULL AS INT) IS NULL", b, ["TRUE"; 4]);
}

#[test]
fn the_right_side_of_and_or_is_computed_only_when_needed() {
    let b = SqlType::Boolean;
    check(
        "i <> 0 AND 10 / i > 1",
        b,
        ["FALSE", "FALSE", "null", "FALSE"],
    );
    check("i = 0 OR 10 / i > 1", b, ["FALSE", "FALSE", "null", "TRUE"]);
    assert_eq!(
        eval_error("10 / i > 1 AND i <> 0").0,
        EvalErrorKind::JobFails
    );
}

#[test]
fn casts_between_numbers() {
    check(
        "CAST(i AS TINYINT)",
        SqlType::TinyInt,
        ["-1", "0", "null", "0"],
    );
    check("CAST(l AS INT)", SqlType::Int, ["-1", "0", "null", "-1"]);
    check("CAST(f AS INT)", SqlType::Int, ["1", "0", "null", "0"]);
    check(
        "CAST(d * 1e10 AS INT)",
        SqlType::Int,
        ["2147483647", "0", "null", "0"],
    );
    check(
        "CAST(d * -1e10 AS BIGINT)",
        SqlType::BigInt,
        ["-25000000000", "0", "null", "0"],
    );
    check(
        "CAST(d * 100 AS TINYINT)",
        SqlType::TinyInt,
        ["-6", "0", "null", "0"],
    );
    check("CAST(m AS INT)", SqlType::Int, ["1", "0", "null", "0"]);
    check(
        "CAST(m * 200 AS TINYINT)",
        SqlType::TinyInt,
        ["-6", "-10", "null", "0"],
    );
    check("CAST(b AS INT)", SqlType::Int, ["1", "0", "null", "1"]);
    check(
        "CAST(b AS DOUBLE)",
        SqlType::Double,
        ["1.0", "0.0", "null", "1.0"],
    );
    check(
        "CAST(b AS FLOAT)",
        SqlType::Float,
        ["1.0", "0.0", "null", "1.0"],
    );
    check(
        "CAST(t AS BOOLEAN)",
        SqlType::Boolean,
        ["TRUE", "TRUE", "null", "FALSE"],
    );
    check(
        "CAST(t AS FLOAT)",
        SqlType::Float,
        ["127.0", "-128.0", "null", "0.0"],
    );
    check(
        "CAST(s AS DOUBLE)",
        SqlType::Double,
        ["32767.0", "-32768.0", "null", "2.0"],
    );
    check(
        "CAST(d AS FLOAT)",
        SqlType::Float,
        ["2.5", "0.0", "null", "NaN"],
    );
    check(
        "CAST(m AS DOUBLE)",
        SqlType::Double,
        ["1.25", "-0.05", "null", "0.0"],
    );
    check(
        "CAST(m AS FLOAT)",
        SqlType::Float,
        ["1.25", "-0.05", "null", "0.0"],
    );
    check(
        "CAST(f AS DOUBLE)",
        SqlType::Double,
        ["1.5", "-0.0", "null", "NaN"],
    );
    assert_eq!(typed("CAST(i AS INT)").kind, ExprKind::Column(3));
}

#[test]
fn casts_to_decimal() {
    let dec = |precision, scale| SqlType::Decimal { precision, scale };
    check(
        "CAST(i AS DECIMAL(10, 0))",
        dec(10, 0),
        ["2147483647", "-2147483648", "null", "0"],
    );
    check(
        "CAST(i AS DECIMAL(5, 1))",
        dec(5, 1),
        ["null", "null", "null", "0.0"],
    );
    check(
        "CAST(CAST(t AS DOUBLE) / 8 AS DECIMAL(4, 2))",
        dec(4, 2),
        ["15.88", "-16.00", "null", "0.00"],
    );
    check(
        "CAST(CAST(t AS FLOAT) / 10 AS DECIMAL(12, 9))",
        dec(12, 9),
        ["12.699999809", "-12.800000191", "null", "0.000000000"],
    );
    check(
        "CAST(m AS DECIMAL(3, 1))",
        dec(3, 1),
        ["1.3", "-0.1", "null", "0.0"],
    );
    check(
        "CAST(m * 1000 AS DECIMAL(3, 0))",
        dec(3, 0),
        ["null", "-50", "null", "0"],
    );
    let (kind, message) = eval_error("CAST(d AS DECIMAL(4, 2))");
    assert_eq!(kind, EvalErrorKind::NotSupported);
    assert_eq!(message, "CAST of NaN to DECIMAL");
}

#[test]
fn casts_to_strings() {
    let string = SqlType::Varchar(MAX_LENGTH);
    check(
        "CAST(b AS STRING)",
        string,
        ["TRUE", "FALSE", "null", "TRUE"],
    );
    check(
        "CAST(i AS VARCHAR(3))",
        SqlType::Varchar(3),
        ["214", "-21", "null", "0"],
    );
    check(
        "CAST(t AS CHAR(5))",
        SqlType::Char(5),
        ["127  ", "-128 ", "null", "0    "],
    );
    check("CAST(d AS STRING)", string, ["2.5", "0.0", "null", "NaN"]);
    check("CAST(f AS STRING)", string, ["1.5", "-0.0", "null", "NaN"]);
    check(
        "CAST(m AS STRING)",
        string,
        ["1.25", "-0.05", "null", "0.00"],
    );
    check("CAST(c AS STRING)", string, ["ab ", "1  ", "null", "x  "]);
    check(
        "CAST(v AS CHAR(1))",
        SqlType::Char(1),
        ["a", " ", "null", "y"],
    );
    check(
        "CAST(c AS CHAR(5))",
        SqlType::Char(5),
        ["ab   ", "1    ", "null", "x    "],
    );
    check(
        "CAST(c AS VARCHAR(2))",
        SqlType::Varchar(2),
        ["ab", "1 ", "null", "x "],
    );
}

#[test]
fn casts_from_strings() {
    assert_eq!(run("CAST('1.9' AS INT)"), ["1"; 4]);
    assert_eq!(run("CAST(' -7 ' AS BIGINT)"), ["-7"; 4]);
    assert_eq!(run("CAST('127' AS TINYINT)"), ["127"; 4]);
    assert_eq!(run("CAST('-32768' AS SMALLINT)"), ["-32768"; 4]);
    assert_eq!(run("CAST('yes' AS BOOLEAN)"), ["TRUE"; 4]);
    assert_eq!(run("CAST('F' AS BOOLEAN)"), ["FALSE"; 4]);
    assert_eq!(run("CAST(' 1e2 ' AS DOUBLE)"), ["100.0"; 4]);
    assert_eq!(run("CAST('1.5f' AS FLOAT)"), ["1.5"; 4]);
    assert_eq!(run("CAST('-Infinity' AS DOUBLE)"), ["-Infinity"; 4]);
    assert_eq!(run("CAST(' 2.5 ' AS DECIMAL(3, 0))"), ["3"; 4]);
    assert_eq!(run("CAST('0.125' AS DECIMAL(3, 2))"), ["0.13"; 4]);
    for (sql, message) in [
        (
            "CAST(v AS INT)",
            "CAST of 'ab' to INT (java.lang.NumberFormatException)",
        ),
        (
            "CAST(v AS DOUBLE)",
            "CAST of 'ab' to DOUBLE (java.lang.NumberFormatException)",
        ),
        (
            "CAST(v AS BOOLEAN)",
            "CAST of 'ab' to BOOLEAN (org.apache.flink.table.api.TableException)",
        ),
        (
            "CAST(v AS DECIMAL(5, 2))",
            "CAST of 'ab' to DECIMAL(5, 2) (java.lang.NumberFormatException)",
        ),
    ] {
        assert_eq!(
            eval_error(sql),
            (EvalErrorKind::JobFails, message.to_owned()),
            "{sql}"
        );
    }
}

#[test]
fn a_hexadecimal_float_is_not_supported_yet() {
    let columns = Columns::new(vec![("x".to_owned(), SqlType::Varchar(MAX_LENGTH))]);
    let typed = bind(&expr("CAST(x AS FLOAT)"), &columns).unwrap();
    let array: ArrayRef = Arc::new(StringArray::from_iter([Some("0x1p3")]));
    let schema = Schema::new(vec![Field::new("x", array.data_type().clone(), true)]);
    let batch = RecordBatch::try_new(Arc::new(schema), vec![array]).unwrap();
    let error = evaluate(&typed, &batch).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert_eq!(
        error.message(),
        "CAST of the hexadecimal number '0x1p3' to FLOAT"
    );
}

#[test]
fn constant_expressions_that_fail_are_not_supported_yet() {
    for sql in [
        "1 / 0",
        "1 % 0",
        "CAST('abc' AS INT)",
        "CAST('128' AS TINYINT)",
        "CAST('maybe' AS BOOLEAN)",
        "CAST('1,5' AS DOUBLE)",
        "CAST('0x1p3' AS DOUBLE)",
        "CAST('1000' AS DECIMAL(3, 0))",
        "1.5 / (1.5 - 1.5)",
        "-(1 / 0)",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}");
        assert!(
            message.starts_with("a constant expression that fails"),
            "{sql}: {message}"
        );
    }
}

#[test]
fn operands_flink_rejects_are_invalid() {
    for (sql, message) in [
        ("x + 1", "no column is named `x`"),
        ("other.i", "no table or alias is named `other`"),
        ("NOT i", "NOT takes BOOLEAN operands, not INT"),
        ("i AND b", "AND takes BOOLEAN operands, not INT"),
        ("b OR i", "OR takes BOOLEAN operands, not INT"),
        (
            "d % 2",
            "% takes exact numbers (TINYINT, SMALLINT, INT, BIGINT or DECIMAL), not DOUBLE and INT",
        ),
        ("b = 1", "cannot compare BOOLEAN with INT"),
    ] {
        assert_eq!(
            bind_error(sql),
            (ErrorKind::Invalid, message.to_owned()),
            "{sql}"
        );
    }
}

#[test]
fn parts_racewater_does_not_follow_yet() {
    for (sql, message) in [
        ("COALESCE(i, 0)", "the function COALESCE"),
        ("+i", "unary +"),
        ("v + 1", "+ on STRING and INT"),
        ("-v", "- on STRING"),
        ("a.b.c", "a column name of more than two parts"),
        ("CAST(d AS BOOLEAN)", "CAST from DOUBLE to BOOLEAN"),
        (
            "CAST(i AS DECIMAL(39, 0))",
            "DECIMAL(39): Flink lowers a precision above 38 to 38",
        ),
    ] {
        assert_eq!(
            bind_error(sql),
            (ErrorKind::NotSupported, message.to_owned()),
            "{sql}"
        );
    }
    assert_eq!(bind_error("v = 1").0, ErrorKind::NotSupported);
}

#[test]
fn function_syntax_is_not_supported_until_its_family_lands() {
    // The expression starts at column 24 of `INSERT INTO out SELECT ...`.
    for (sql, message, column) in [
        ("CASE WHEN b THEN 1 END", "CASE", 24),
        ("CASE i WHEN 1 THEN 2 ELSE 3 END", "CASE", 24),
        ("v LIKE 'a%'", "LIKE", 24),
        ("v NOT LIKE 'a!%' ESCAPE '!'", "LIKE", 24),
        ("v SIMILAR TO 'a'", "SIMILAR TO", 24),
        ("i NOT IN (1, 2)", "IN", 24),
        ("i BETWEEN SYMMETRIC 1 AND 2", "BETWEEN", 24),
        ("i IS NOT DISTINCT FROM l", "IS DISTINCT FROM", 24),
        ("b IS UNKNOWN", "IS TRUE, IS FALSE and IS UNKNOWN", 24),
        ("TRIM(LEADING 'x' FROM v)", "TRIM", 24),
        ("POSITION('a' IN v)", "POSITION", 24),
        ("SUBSTRING(v FROM 1 FOR 2)", "SUBSTRING", 24),
        ("OVERLAY(v PLACING 'x' FROM 1)", "OVERLAY", 24),
        ("v || c", "||", 24),
        ("TRY_CAST(v AS INT)", "TRY_CAST", 24),
        ("CEIL(d)", "the function CEIL", 24),
        ("SUBSTR(v, 1)", "the function SUBSTR", 24),
        // Inside another expression, the error points at the form.
        ("1 + CASE WHEN b THEN 1 END", "CASE", 28),
        ("NOT (v LIKE 'a')", "LIKE", 29),
    ] {
        let error = bind(&expr(sql), &columns()).expect_err(sql);
        assert_eq!(error.kind(), ErrorKind::NotSupported, "{sql}");
        assert_eq!(error.message(), message, "{sql}");
        assert_eq!(error.span().start, Location::new(1, column), "{sql}");
    }
}

#[test]
fn qualified_and_duplicate_columns() {
    let qualified = columns().with_qualifier("src");
    let typed = bind(&expr("src.i + 1"), &qualified).unwrap();
    assert_eq!(typed.data_type, SqlType::Int);
    let duplicate = Columns::new(vec![
        ("a".to_owned(), SqlType::Int),
        ("a".to_owned(), SqlType::BigInt),
    ]);
    let error = bind(&expr("a"), &duplicate).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    assert_eq!(error.message(), "more than one column is named `a`");
    let Expr::Column(name) = expr("a") else {
        panic!("a column");
    };
    assert!(Columns::default().lookup(&name).is_err());
}

#[test]
fn a_batch_that_does_not_fit_is_bad_input() {
    let missing = TypedExpr {
        kind: ExprKind::Column(10),
        data_type: SqlType::Int,
    };
    let error = evaluate(&missing, &batch()).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::BadInput);
    assert_eq!(error.message(), "there is no column 10");
    let wrong_type = TypedExpr {
        kind: ExprKind::Column(0),
        data_type: SqlType::Int,
    };
    let error = evaluate(&wrong_type, &batch()).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::BadInput);
    // The message names the Arrow types as Arrow prints them.
    assert!(error.message().starts_with("column 0 is "), "{error}");
}

#[test]
fn nullif_is_null_where_both_are_equal() {
    check(
        "NULLIF(i, 0)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "null"],
    );
    check("nullif(v, v)", SqlType::Varchar(MAX_LENGTH), ["null"; 4]);
    // NaN = NaN is not TRUE, so NaN stays.
    check(
        "NULLIF(d, d)",
        SqlType::Double,
        ["null", "null", "null", "NaN"],
    );
    // The type is the first operand's; the comparison follows `=`.
    check("NULLIF(m, 1.25)", DEC, ["null", "-0.05", "null", "0.00"]);
    check(
        "NULLIF(t, i)",
        SqlType::TinyInt,
        ["127", "-128", "null", "null"],
    );
    check(
        "NULLIF(i, CAST(NULL AS INT))",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    check("NULLIF(1, 1)", SqlType::Int, ["null"; 4]);
    check("NULLIF(1, 2)", SqlType::Int, ["1"; 4]);
    for (sql, kind, message) in [
        (
            "NULLIF(i)",
            ErrorKind::Invalid,
            "NULLIF takes 2 arguments, not 1",
        ),
        (
            "NULLIF(i, 1, 2)",
            ErrorKind::Invalid,
            "NULLIF takes 2 arguments, not 3",
        ),
        (
            "NULLIF(b, 1)",
            ErrorKind::Invalid,
            "cannot compare BOOLEAN with INT",
        ),
        ("NULLIF(x, 1)", ErrorKind::Invalid, "no column is named `x`"),
        ("NULLIF(1, x)", ErrorKind::Invalid, "no column is named `x`"),
    ] {
        assert_eq!(bind_error(sql), (kind, message.to_owned()), "{sql}");
    }
    assert_eq!(bind_error("NULLIF(v, 1)").0, ErrorKind::NotSupported);
    let (kind, message) = bind_error("NULLIF(1 / 0, 1)");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(
        message.starts_with("a constant expression that fails"),
        "{message}"
    );
}

#[test]
fn float_text_only_where_java_17_is_known_to_match() {
    let double = SqlType::Double;
    let float = SqlType::Float;
    // From 0.001 up to just below 10^7, both signs: text.
    check("d / 2500", double, ["0.001", "0.0", "null", "NaN"]);
    check("-d / 2500", double, ["-0.001", "-0.0", "null", "NaN"]);
    check("d * 3999999", double, ["9999997.5", "0.0", "null", "NaN"]);
    check(
        "-d * 3999999",
        double,
        ["-9999997.5", "-0.0", "null", "NaN"],
    );
    check("f / 1500", float, ["0.001", "-0.0", "null", "NaN"]);
    check("f * 6666666", float, ["9999999.0", "-0.0", "null", "NaN"]);
    // Just outside: an error, never text that may differ.
    for (sql, start) in [
        ("CAST(d / 2501 AS STRING)", "the DOUBLE 9.99"),
        ("CAST(-d / 2501 AS STRING)", "the DOUBLE -9.99"),
        ("CAST(d * 4000000 AS STRING)", "the DOUBLE 1e7"),
        ("CAST(-d * 4000000 AS STRING)", "the DOUBLE -1e7"),
        ("CAST(f / 1501 AS STRING)", "the FLOAT 9.993338e-4:"),
        ("CAST(f * 6666667 AS STRING)", "the FLOAT 1e7"),
        ("CAST(f * 6666667 AS VARCHAR(3))", "the FLOAT 1e7"),
        (
            "CAST(d * 1e7 AS DECIMAL(10, 0))",
            "CAST to DECIMAL of the DOUBLE 2.5e7",
        ),
        (
            "CAST(f / 1501 AS DECIMAL(10, 9))",
            "CAST to DECIMAL of the DOUBLE ",
        ),
    ] {
        let (kind, message) = eval_error(sql);
        assert_eq!(kind, EvalErrorKind::NotSupported, "{sql}");
        assert!(message.starts_with(start), "{sql}: {message}");
    }
    // A constant with such a value is not supported while binding.
    for sql in [
        "CAST(1e7 AS STRING)",
        "CAST(CAST(0.0001 AS FLOAT) AS STRING)",
        "CAST(1e-4 AS DECIMAL(5, 4))",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}");
        assert!(
            message.starts_with("a constant expression that fails"),
            "{sql}: {message}"
        );
    }
}

#[test]
fn exact_ties_have_no_text() {
    // The FLOAT 473119.625 lies halfway between 473119.62 and 473119.63,
    // and the DOUBLE 8388608.0009765625 halfway between 8388608.000976562
    // and 8388608.000976563: Java 17 may pick another string than racewater.
    let float_tie = f32::from_bits(0x48e7_03f4);
    let double_tie = 8_388_608.0 + 2.0_f64.powi(-10);
    let columns = Columns::new(vec![
        ("f".to_owned(), SqlType::Float),
        ("d".to_owned(), SqlType::Double),
    ]);
    let schema = Arc::new(Schema::new(vec![
        Field::new("f", SqlType::Float.arrow(), true),
        Field::new("d", SqlType::Double.arrow(), true),
    ]));
    let ties = |float: f32, double: f64| {
        let arrays: Vec<ArrayRef> = vec![
            Arc::new(Float32Array::from(vec![float])),
            Arc::new(Float64Array::from(vec![double])),
        ];
        RecordBatch::try_new(Arc::clone(&schema), arrays).unwrap()
    };
    let why = "Java 17 may print it with other digits than racewater when it lies exactly \
               halfway between two shortest digit strings that both read back as it";
    for (sql, message) in [
        ("CAST(f AS STRING)", format!("the FLOAT 473119.625: {why}")),
        (
            "CAST(-f AS VARCHAR(20))",
            format!("the FLOAT -473119.625: {why}"),
        ),
        (
            "CAST(d AS STRING)",
            format!("the DOUBLE 8388608.0009765625: {why}"),
        ),
        (
            "CAST(d AS DECIMAL(20, 10))",
            format!("CAST to DECIMAL of the DOUBLE 8388608.0009765625: {why}"),
        ),
    ] {
        let typed = bind(&expr(sql), &columns).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let error = evaluate(&typed, &ties(float_tie, double_tie)).expect_err(sql);
        assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{sql}");
        assert_eq!(error.message(), message, "{sql}");
    }
    // The values next to them are no ties.
    let next = ties(
        f32::from_bits(0x48e7_03f3),
        f64::from_bits(double_tie.to_bits() - 1),
    );
    let text = |sql: &str| {
        let typed = bind(&expr(sql), &columns).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let array = evaluate(&typed, &next).unwrap_or_else(|e| panic!("{sql}: {e}"));
        array.as_string::<i32>().value(0).to_owned()
    };
    assert_eq!(text("CAST(f AS STRING)"), "473119.6");
    assert_eq!(text("CAST(d AS STRING)"), "8388608.00097656");
}
