//! The math functions written in SQL: their result types, their values on
//! the edge values of each type, and the calls racewater rejects.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::types::Float64Type;
use arrow_array::{
    Array, ArrayRef, BooleanArray, Decimal128Array, Float32Array, Float64Array, Int8Array,
    Int16Array, Int32Array, Int64Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{
    Columns, EvalErrorKind, ExprKind, MathFunction, TypedExpr, bind, evaluate,
};

const DEC: SqlType = decimal(5, 2);

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

const fn decimal(precision: u8, scale: u8) -> SqlType {
    SqlType::Decimal { precision, scale }
}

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
            ("v", STRING),
        ]
        .into_iter()
        .map(|(n, t)| (n.to_owned(), t))
        .collect(),
    )
}

/// Four rows: the largest values, the smallest (and -0.0), NULLs, and zeros
/// or NaN.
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
            Some(-0.0),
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

/// The DOUBLE values of `sql` for each row of [`batch`].
fn doubles(sql: &str) -> Vec<Option<f64>> {
    let typed = typed(sql);
    assert_eq!(typed.data_type, SqlType::Double, "{sql}");
    let array = evaluate(&typed, &batch()).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let array = array.as_primitive::<Float64Type>();
    (0..array.len())
        .map(|i| array.is_valid(i).then(|| array.value(i)))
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

/// The same DOUBLE, or both NaN, in each row.
#[track_caller]
fn same_doubles(sql: &str, expected: [Option<f64>; 4]) {
    let actual = doubles(sql);
    for (row, (a, e)) in actual.iter().zip(expected).enumerate() {
        let same = match (a, e) {
            (Some(a), Some(e)) => a.to_bits() == e.to_bits() || (a.is_nan() && e.is_nan()),
            (None, None) => true,
            _ => false,
        };
        assert!(same, "{sql}, row {row}: {a:?}, not {e:?}");
    }
}

#[test]
fn abs_keeps_the_type_and_wraps_the_smallest_integer() {
    check("ABS(t)", SqlType::TinyInt, ["127", "-128", "null", "0"]);
    check(
        "ABS(s)",
        SqlType::SmallInt,
        ["32767", "-32768", "null", "2"],
    );
    check(
        "ABS(i)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    check(
        "abs(l)",
        SqlType::BigInt,
        ["9223372036854775807", "-9223372036854775808", "null", "1"],
    );
    check("Abs(f)", SqlType::Float, ["1.5", "0.0", "null", "NaN"]);
    check("ABS(d)", SqlType::Double, ["2.5", "0.0", "null", "NaN"]);
    check("ABS(m)", DEC, ["1.25", "0.05", "null", "0.00"]);
    check(
        "ABS(-d / 0e0)",
        SqlType::Double,
        ["Infinity", "NaN", "null", "NaN"],
    );
}

#[test]
fn sign_keeps_the_type() {
    check("SIGN(i)", SqlType::Int, ["1", "-1", "null", "0"]);
    check("SIGN(l)", SqlType::BigInt, ["1", "-1", "null", "-1"]);
    check("SIGN(f)", SqlType::Float, ["1.0", "-0.0", "null", "NaN"]);
    check("SIGN(d)", SqlType::Double, ["1.0", "-0.0", "null", "NaN"]);
    check("SIGN(m)", DEC, ["1.00", "-1.00", "null", "0.00"]);
    check(
        "SIGN(CAST(m AS DECIMAL(20, 2)))",
        decimal(20, 2),
        ["1.00", "-1.00", "null", "0.00"],
    );
}

#[test]
fn ceiling_and_floor_drop_the_scale_of_a_decimal() {
    check(
        "CEILING(i)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    check("FLOOR(t)", SqlType::TinyInt, ["127", "-128", "null", "0"]);
    check("CEILING(f)", SqlType::Float, ["2.0", "-0.0", "null", "NaN"]);
    check(
        "CEILING(d)",
        SqlType::Double,
        ["3.0", "-0.0", "null", "NaN"],
    );
    check("FLOOR(d)", SqlType::Double, ["2.0", "-0.0", "null", "NaN"]);
    check("FLOOR(f)", SqlType::Float, ["1.0", "-0.0", "null", "NaN"]);
    check("CEILING(m)", decimal(5, 0), ["2", "0", "null", "0"]);
    check("FLOOR(m)", decimal(5, 0), ["1", "-1", "null", "0"]);
    check(
        "CEILING(-d)",
        SqlType::Double,
        ["-2.0", "0.0", "null", "NaN"],
    );
}

#[test]
fn round_and_truncate_of_a_decimal_take_flinks_types() {
    check("ROUND(m, 1)", decimal(5, 1), ["1.3", "-0.1", "null", "0.0"]);
    check("ROUND(m)", decimal(4, 0), ["1", "0", "null", "0"]);
    check("ROUND(m, -1)", decimal(4, 0), ["0", "0", "null", "0"]);
    check("ROUND(m, 5)", DEC, ["1.25", "-0.05", "null", "0.00"]);
    check(
        "TRUNCATE(m, 1)",
        decimal(5, 1),
        ["1.2", "0.0", "null", "0.0"],
    );
    check("TRUNCATE(m)", decimal(4, 0), ["1", "0", "null", "0"]);
    check("TRUNCATE(m, 2)", DEC, ["1.25", "-0.05", "null", "0.00"]);
    check(
        "ROUND(m * 1000, -2)",
        decimal(15, 0),
        ["1300", "-100", "null", "0"],
    );
    // 10^38 - 1 rounded to tens does not fit DECIMAL(38, 0): NULL.
    check(
        "ROUND(CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0)), -1)",
        decimal(38, 0),
        ["null", "null", "null", "null"],
    );
    check("ROUND(i, CAST(NULL AS INT))", SqlType::Int, ["null"; 4]);
}

#[test]
fn round_and_truncate_of_integers_wrap_as_java() {
    check(
        "ROUND(t, -1)",
        SqlType::TinyInt,
        ["-126", "126", "null", "0"],
    );
    check(
        "ROUND(s, -2)",
        SqlType::SmallInt,
        ["-32736", "32736", "null", "0"],
    );
    check(
        "ROUND(i, -1)",
        SqlType::Int,
        ["-2147483646", "2147483646", "null", "0"],
    );
    check(
        "ROUND(l, -1)",
        SqlType::BigInt,
        ["-9223372036854775806", "9223372036854775806", "null", "0"],
    );
    check(
        "ROUND(l, -19)",
        SqlType::BigInt,
        ["-8446744073709551616", "8446744073709551616", "null", "0"],
    );
    check("ROUND(i, -100)", SqlType::Int, ["0", "0", "null", "0"]);
    check(
        "ROUND(i, 2)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    check("ROUND(t)", SqlType::TinyInt, ["127", "-128", "null", "0"]);
    check(
        "TRUNCATE(i, -1)",
        SqlType::Int,
        ["2147483640", "-2147483640", "null", "0"],
    );
    check(
        "TRUNCATE(l, -18)",
        SqlType::BigInt,
        ["9000000000000000000", "-9000000000000000000", "null", "0"],
    );
    check(
        "TRUNCATE(l)",
        SqlType::BigInt,
        ["9223372036854775807", "-9223372036854775808", "null", "-1"],
    );
    // The digits may be a column, of TINYINT, SMALLINT or INT.
    check(
        "ROUND(i, t)",
        SqlType::Int,
        ["2147483647", "0", "null", "0"],
    );
}

#[test]
fn round_and_truncate_of_floats_go_through_javas_digits() {
    check(
        "ROUND(CAST(m AS DOUBLE), 1)",
        SqlType::Double,
        ["1.3", "-0.1", "null", "0.0"],
    );
    check(
        "ROUND(CAST(m AS FLOAT), 1)",
        SqlType::Float,
        ["1.3", "-0.1", "null", "0.0"],
    );
    check(
        "TRUNCATE(CAST(m AS DOUBLE), 1)",
        SqlType::Double,
        ["1.2", "0.0", "null", "0.0"],
    );
    check(
        "TRUNCATE(CAST(m AS FLOAT), 1)",
        SqlType::Float,
        ["1.2", "0.0", "null", "0.0"],
    );
    // BigDecimal has no -0.0.
    check(
        "ROUND(CAST(m AS DOUBLE) * 0e0 - 0e0, 2)",
        SqlType::Double,
        ["0.0", "0.0", "null", "0.0"],
    );
    check("ROUND(2.675e0, 2)", SqlType::Double, ["2.68"; 4]);
    check("ROUND(-2.5e0)", SqlType::Double, ["-3.0"; 4]);
    check("TRUNCATE(-2.675e0, 2)", SqlType::Double, ["-2.67"; 4]);
    check("ROUND(CAST(0.1 AS FLOAT), 3)", SqlType::Float, ["0.1"; 4]);
}

#[test]
fn round_and_truncate_fail_as_flink_on_nan_and_huge_values() {
    for sql in ["ROUND(d)", "TRUNCATE(d, 1)", "ROUND(f, 2)"] {
        let (kind, message) = eval_error(sql);
        assert_eq!(kind, EvalErrorKind::JobFails, "{sql}: {message}");
        assert!(
            message.contains("NumberFormatException"),
            "{sql}: {message}"
        );
    }
    let (kind, message) = eval_error("TRUNCATE(CAST(l AS DOUBLE) * 100)");
    assert_eq!(kind, EvalErrorKind::JobFails, "{message}");
    assert!(message.contains("NullPointerException"), "{message}");
    // Java 17 may write other digits than racewater out of 0.001..10^7.
    for sql in ["ROUND(CAST(i AS DOUBLE))", "TRUNCATE(CAST(l AS DOUBLE))"] {
        let (kind, message) = eval_error(sql);
        assert_eq!(kind, EvalErrorKind::NotSupported, "{sql}: {message}");
    }
    // A constant that fails is computed while binding.
    let (kind, message) = bind_error("TRUNCATE(1e21)");
    assert_eq!(kind, ErrorKind::NotSupported, "{message}");
    assert!(message.contains("constant"), "{message}");
}

#[test]
fn floating_point_functions_take_doubles() {
    let x = 2.5_f64;
    same_doubles("SQRT(d)", [Some(x.sqrt()), Some(0.0), None, Some(f64::NAN)]);
    assert_eq!(doubles("SQRT(d)")[1].unwrap().to_bits(), 0.0_f64.to_bits());
    same_doubles(
        "EXP(m)",
        [
            Some(libm::exp(1.25)),
            Some(libm::exp(-0.05)),
            None,
            Some(1.0),
        ],
    );
    same_doubles(
        "LN(i)",
        [
            Some(libm::log(2_147_483_647.0)),
            Some(f64::NAN),
            None,
            Some(f64::NEG_INFINITY),
        ],
    );
    same_doubles(
        "LOG(l)",
        [
            Some(libm::log(9_223_372_036_854_775_807.0)),
            Some(f64::NAN),
            None,
            Some(f64::NAN),
        ],
    );
    same_doubles(
        "LOG10(s)",
        [
            Some(libm::log10(32767.0)),
            Some(f64::NAN),
            None,
            Some(libm::log10(2.0)),
        ],
    );
    let log2 = |x: f64| libm::log(x) / libm::log(2.0);
    same_doubles(
        "LOG2(f)",
        [
            Some(log2(1.5)),
            Some(f64::NEG_INFINITY),
            None,
            Some(f64::NAN),
        ],
    );
    same_doubles(
        "LOG(2, m)",
        [
            Some(libm::log(1.25) / libm::log(2.0)),
            Some(f64::NAN),
            None,
            Some(f64::NEG_INFINITY),
        ],
    );
    same_doubles(
        "POWER(i, 2)",
        [
            Some(libm::pow(2_147_483_647.0, 2.0)),
            Some(libm::pow(-2_147_483_648.0, 2.0)),
            None,
            Some(0.0),
        ],
    );
    same_doubles(
        "POWER(m, -1)",
        [Some(0.8), Some(-20.0), None, Some(f64::INFINITY)],
    );
}

/// A function of one DOUBLE, as racewater's kernels compute it.
type Kernel = fn(f64) -> f64;

#[test]
fn trigonometric_functions_take_doubles() {
    let unary: [(&str, Kernel); 12] = [
        ("SIN", libm::sin),
        ("COS", libm::cos),
        ("TAN", libm::tan),
        ("COT", |x| 1.0 / libm::tan(x)),
        ("ASIN", libm::asin),
        ("ACOS", libm::acos),
        ("ATAN", libm::atan),
        ("SINH", libm::sinh),
        ("COSH", libm::cosh),
        ("TANH", libm::tanh),
        ("DEGREES", |x| x * (180.0 / std::f64::consts::PI)),
        ("RADIANS", |x| x * (std::f64::consts::PI / 180.0)),
    ];
    for (name, function) in unary {
        same_doubles(
            &format!("{name}(d)"),
            [
                Some(function(2.5)),
                Some(function(-0.0)),
                None,
                Some(f64::NAN),
            ],
        );
    }
    same_doubles(
        "ATAN2(d, i)",
        [
            Some(libm::atan2(2.5, 2_147_483_647.0)),
            Some(libm::atan2(-0.0, -2_147_483_648.0)),
            None,
            Some(f64::NAN),
        ],
    );
    same_doubles(
        "ATAN2(m, m)",
        [
            Some(libm::atan2(1.25, 1.25)),
            Some(libm::atan2(-0.05, -0.05)),
            None,
            Some(0.0),
        ],
    );
}

#[test]
fn the_other_functions_take_flinks_types() {
    assert_eq!(type_of("POWER(t, f)"), SqlType::Double);
    assert_eq!(type_of("SQRT(m)"), SqlType::Double);
    check("PI()", SqlType::Double, ["3.141592653589793"; 4]);
    check("e()", SqlType::Double, ["2.718281828459045"; 4]);
    check("MOD(i, 3)", SqlType::Int, ["1", "-2", "null", "0"]);
    check("MOD(l, s)", SqlType::SmallInt, ["7", "0", "null", "-1"]);
    let negative = format!("{}{}", "1".repeat(57), "0".repeat(7));
    check("BIN(t)", STRING, ["1111111", &negative, "null", "0"]);
    check(
        "HEX(l)",
        STRING,
        [
            "7FFFFFFFFFFFFFFF",
            "8000000000000000",
            "null",
            "FFFFFFFFFFFFFFFF",
        ],
    );
    check(
        "HEX(i)",
        STRING,
        ["7FFFFFFF", "FFFFFFFF80000000", "null", "0"],
    );
}

#[test]
fn math_calls_print_with_their_names() {
    assert_eq!(typed("ROUND(m, 1)").to_string(), "ROUND($7, 1)");
    assert_eq!(typed("ceiling(d)").to_string(), "CEIL($6)");
    assert_eq!(typed("LOG(d)").to_string(), "LN($6)");
    assert_eq!(typed("LOG(2, d)").to_string(), "LOG(2, $6)");
    assert_eq!(typed("PI()").to_string(), "3.141592653589793");
    assert_eq!(typed("MOD(i, 3)").to_string(), "($3 % 3)");
    let typed = typed("ATAN2(d, i)");
    assert_eq!(
        typed.kind,
        ExprKind::Math {
            function: MathFunction::Atan2,
            args: vec![
                TypedExpr {
                    kind: ExprKind::Column(6),
                    data_type: SqlType::Double,
                },
                TypedExpr {
                    kind: ExprKind::Column(3),
                    data_type: SqlType::Int,
                },
            ],
        }
    );
    assert_eq!(
        typed.column_refs().collect::<Vec<_>>(),
        [(6, SqlType::Double), (3, SqlType::Int)]
    );
    assert!(MathFunction::Sin.uses_java_math());
    assert!(!MathFunction::Round.uses_java_math());
}

#[test]
fn flink_rejects_these_calls() {
    for sql in [
        "ABS(c)",
        "SIN(b)",
        "POWER(i, v)",
        "BIN(d)",
        "HEX(b)",
        "CEILING(v)",
        "SIGN(c)",
        "ROUND(c)",
        "ROUND(i, d)",
        "ROUND(i, m)",
        "ABS()",
        "ABS(i, i)",
        "ROUND(i, i, i)",
        "LOG(i, i, i)",
        "POWER(i)",
        "PI(1)",
        "MOD(i)",
        "MOD(d, i)",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::Invalid, "{sql}: {message}");
    }
    assert_eq!(bind_error("ABS()").1, "ABS takes 1 argument, not 0");
    assert_eq!(
        bind_error("ROUND(i, i, i)").1,
        "ROUND takes 1 or 2 arguments, not 3"
    );
    assert_eq!(bind_error("ABS(c)").1, "ABS takes numbers, not CHAR(3)");
}

#[test]
fn racewater_does_not_follow_these_calls_yet() {
    for sql in [
        "RAND()",
        "RAND(1)",
        "RAND_INTEGER(10)",
        "uuid()",
        "HEX(c)",
        "HEX(v)",
        "ATAN2(m, d)",
        "ATAN2(i, m)",
        "SIGN(t)",
        "SIGN(s)",
        "SIGN(CAST(m AS DECIMAL(2, 2)))",
        "TRUNCATE(t)",
        "TRUNCATE(s, 1)",
        "ROUND(i, l)",
        "ROUND(m, i)",
        "TRUNCATE(m, t)",
        "CBRT(d)",
    ] {
        let (kind, message) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}: {message}");
    }
    assert!(bind_error("RAND()").1.contains("random"));
}
