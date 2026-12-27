//! The conditional functions and comparison forms (`CASE`, `IF`,
//! `COALESCE`, `IFNULL`, `GREATEST`, `LEAST`, `IN`, `BETWEEN`,
//! `IS DISTINCT FROM`, `IS TRUE` and the like, `TRY_CAST`), written in SQL,
//! over a batch with a column of each type and the edge values of each.
//! Each result is read through `CAST(x AS STRING)`, so BOOLEAN reads `TRUE`
//! or `FALSE`.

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
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{Columns, EvalErrorKind, ExprKind, TypedExpr, bind, evaluate};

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

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

/// The text of the bound expression.
fn text(sql: &str) -> String {
    typed(sql).to_string()
}

#[track_caller]
fn rejected(sql: &str, kind: ErrorKind, message: &str) {
    assert_eq!(bind_error(sql), (kind, message.to_owned()), "{sql}");
}

#[track_caller]
fn not_supported(sql: &str, start: &str) {
    let (kind, message) = bind_error(sql);
    assert_eq!(kind, ErrorKind::NotSupported, "{sql}: {message}");
    assert!(message.starts_with(start), "{sql}: {message}");
}

#[track_caller]
fn fails(sql: &str, kind: EvalErrorKind, start: &str) {
    let (found, message) = eval_error(sql);
    assert_eq!(found, kind, "{sql}: {message}");
    assert!(message.starts_with(start), "{sql}: {message}");
}

#[test]
fn case_takes_the_first_true_condition() {
    check(
        "CASE WHEN b THEN 'yes' ELSE 'no' END",
        SqlType::Varchar(3),
        ["yes", "no", "no", "yes"],
    );
    check(
        "CASE WHEN b THEN 'ab' ELSE 'cd' END",
        SqlType::Char(2),
        ["ab", "cd", "cd", "ab"],
    );
    // No ELSE is ELSE NULL; a NULL condition is not TRUE.
    check(
        "CASE WHEN b THEN 1 END",
        SqlType::Int,
        ["1", "null", "null", "1"],
    );
    check(
        "CASE WHEN i > 0 THEN 'pos' WHEN i < 0 THEN 'neg' END",
        SqlType::Char(3),
        ["pos", "neg", "null", "null"],
    );
    // The simple form compares with `=`.
    check(
        "CASE t WHEN 0 THEN 'zero' WHEN 127 THEN 'max' ELSE 'other' END",
        SqlType::Varchar(5),
        ["max", "other", "other", "zero"],
    );
    check("CASE WHEN 1 = 1 THEN 1 ELSE 2 END", SqlType::Int, ["1"; 4]);
    check(
        "1 + CASE WHEN b THEN 1 ELSE 2 END",
        SqlType::Int,
        ["2", "3", "3", "2"],
    );
}

#[test]
fn case_results_take_calcites_least_restrictive_type() {
    check(
        "CASE WHEN b THEN t ELSE s END",
        SqlType::SmallInt,
        ["127", "-32768", "null", "0"],
    );
    check(
        "CASE WHEN b THEN l ELSE i END",
        SqlType::BigInt,
        ["9223372036854775807", "-2147483648", "null", "-1"],
    );
    check(
        "CASE WHEN b THEN i ELSE l END",
        SqlType::BigInt,
        ["2147483647", "-9223372036854775808", "null", "0"],
    );
    check(
        "CASE WHEN b THEN i ELSE m END",
        SqlType::Decimal {
            precision: 12,
            scale: 2,
        },
        ["2147483647.00", "-0.05", "null", "0.00"],
    );
    check(
        "CASE WHEN b THEN m ELSE 1.5 END",
        DEC,
        ["1.25", "1.50", "1.50", "0.00"],
    );
    // 38 digits at most: the whole digits are kept first.
    check(
        "CASE WHEN b THEN CAST(i AS DECIMAL(38, 0)) ELSE m END",
        SqlType::Decimal {
            precision: 38,
            scale: 0,
        },
        ["2147483647", "0", "null", "0"],
    );
    check(
        "CASE WHEN b THEN m ELSE d END",
        SqlType::Double,
        ["1.25", "0.0", "null", "0.0"],
    );
    check(
        "CASE WHEN b THEN f ELSE m END",
        SqlType::Double,
        ["1.5", "-0.05", "null", "NaN"],
    );
    check(
        "CASE WHEN b THEN t ELSE f END",
        SqlType::Float,
        ["127.0", "-0.0", "null", "0.0"],
    );
    check(
        "CASE WHEN b THEN d ELSE f END",
        SqlType::Double,
        ["2.5", "-0.0", "null", "NaN"],
    );
    // Calcite keeps the first of FLOAT and DOUBLE: FLOAT then DOUBLE is
    // FLOAT, as Flink's recorded FLOAT + DOUBLE is.
    check(
        "CASE WHEN b THEN f ELSE d END",
        SqlType::Float,
        ["1.5", "0.0", "null", "NaN"],
    );
    check(
        "CASE WHEN b THEN d ELSE t END",
        SqlType::Double,
        ["2.5", "-128.0", "null", "NaN"],
    );
    check(
        "CASE WHEN b THEN v ELSE c END",
        STRING,
        ["ab", "1  ", "null", "yes"],
    );
    check(
        "CASE WHEN b THEN c ELSE v END",
        STRING,
        ["ab ", " 12 ", "null", "x  "],
    );
    check(
        "CASE WHEN b THEN b ELSE b IS NULL END",
        SqlType::Boolean,
        ["TRUE", "FALSE", "TRUE", "TRUE"],
    );
}

#[test]
fn a_null_result_of_case_takes_the_type_of_the_others() {
    check(
        "CASE WHEN b THEN NULL ELSE i END",
        SqlType::Int,
        ["null", "-2147483648", "null", "null"],
    );
    check(
        "CASE i WHEN 0 THEN NULL ELSE 'x' END",
        SqlType::Char(1),
        ["x", "x", "x", "null"],
    );
    for sql in [
        "CASE WHEN b THEN NULL END",
        "CASE WHEN b THEN NULL ELSE NULL END",
    ] {
        rejected(
            sql,
            ErrorKind::Invalid,
            "CASE needs a THEN or ELSE result that is not NULL",
        );
    }
}

#[test]
fn case_computes_only_the_branches_rows_take() {
    check(
        "CASE WHEN t = 0 THEN -1 ELSE 1000 / t END",
        SqlType::Int,
        ["7", "-7", "null", "-1"],
    );
    check(
        "CASE WHEN t = 0 THEN 0 WHEN 1000 / t > 0 THEN 1 ELSE 2 END",
        SqlType::Int,
        ["1", "2", "2", "0"],
    );
    // A branch a row takes still fails.
    fails(
        "CASE WHEN b THEN 1000 / t END",
        EvalErrorKind::JobFails,
        "integer division by zero",
    );
}

#[test]
fn case_rejects_what_flink_rejects_or_does_not_check() {
    rejected(
        "CASE WHEN i THEN 1 END",
        ErrorKind::Invalid,
        "CASE WHEN takes a BOOLEAN condition, not INT",
    );
    rejected(
        "CASE b WHEN 1 THEN 2 END",
        ErrorKind::Invalid,
        "cannot compare BOOLEAN with INT",
    );
    rejected(
        "CASE WHEN b THEN 1 ELSE 'a' END",
        ErrorKind::NotSupported,
        "CASE of INT and CHAR(1): whether Flink finds a common type by a cast is not \
         checked yet",
    );
    not_supported("CASE WHEN b THEN b ELSE 1 END", "CASE of BOOLEAN and INT");
    not_supported(
        "CASE WHEN b THEN 1 / 0 END",
        "a constant expression that fails",
    );
}

#[test]
fn case_text_and_columns() {
    assert_eq!(
        text("CASE WHEN b THEN 1 END"),
        "CASE WHEN $0 THEN 1 ELSE CAST(NULL AS INT) END"
    );
    let typed = typed("CASE t WHEN 0 THEN i ELSE l END");
    assert_eq!(typed.to_string(), "CASE WHEN ($1 = 0) THEN $3 ELSE $4 END");
    assert_eq!(
        typed.column_refs().collect::<Vec<_>>(),
        [
            (1, SqlType::TinyInt),
            (3, SqlType::Int),
            (4, SqlType::BigInt)
        ]
    );
}

#[test]
fn if_takes_the_second_argument_where_the_condition_is_true() {
    check(
        "IF(b, 'yes', 'no')",
        SqlType::Varchar(3),
        ["yes", "no", "no", "yes"],
    );
    check("IF(b, t, m)", DEC, ["127.00", "-0.05", "null", "0.00"]);
    check(
        "IF(b, b, b IS NULL)",
        SqlType::Boolean,
        ["TRUE", "FALSE", "TRUE", "TRUE"],
    );
    check("if(b, 1, 2)", SqlType::Int, ["1", "2", "2", "1"]);
    // Only the branch a row takes is computed.
    check(
        "IF(t <> 0, 1000 / t, -1)",
        SqlType::Int,
        ["7", "-7", "-1", "-1"],
    );
    check("IF(b, f, d)", SqlType::Float, ["1.5", "0.0", "null", "NaN"]);
    check(
        "IF(b, d, f)",
        SqlType::Double,
        ["2.5", "-0.0", "null", "NaN"],
    );
    assert_eq!(text("IF(b, 1, 2)"), "IF($0, 1, 2)");
}

#[test]
fn if_rejects_what_flink_rejects_or_does_not_check() {
    rejected(
        "IF(i, 1, 2)",
        ErrorKind::Invalid,
        "IF takes a BOOLEAN condition, not INT",
    );
    rejected(
        "IF(b, 1)",
        ErrorKind::Invalid,
        "IF takes 3 arguments, not 2",
    );
    rejected(
        "IF(b, 1, 'a')",
        ErrorKind::Invalid,
        "IF takes two numbers, two strings or two BOOLEANs after the condition, not INT \
         and CHAR(1)",
    );
    rejected(
        "IF(b, b, 1)",
        ErrorKind::Invalid,
        "IF takes two numbers, two strings or two BOOLEANs after the condition, not \
         BOOLEAN and INT",
    );
    // A quoted name is not the function.
    rejected("`IF`(b, 1, 2)", ErrorKind::NotSupported, "the function IF");
    rejected(
        "JSON_QUOTE(v)",
        ErrorKind::NotSupported,
        "the function JSON_QUOTE",
    );
}

#[test]
fn coalesce_takes_the_first_argument_that_is_not_null() {
    check(
        "COALESCE(i, 0)",
        SqlType::Int,
        ["2147483647", "-2147483648", "0", "0"],
    );
    check(
        "COALESCE(t, s, i)",
        SqlType::Int,
        ["127", "-128", "null", "0"],
    );
    check(
        "COALESCE(i)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    // Inside a branch, only for the rows that take it.
    check(
        "CASE WHEN b THEN COALESCE(t, 0) END",
        SqlType::Int,
        ["127", "null", "null", "0"],
    );
    assert_eq!(text("COALESCE(i, 0)"), "COALESCE($3, 0)");
}

#[test]
fn coalesce_ifnull_greatest_and_least_take_flinks_common_type() {
    check(
        "COALESCE(m, 1)",
        SqlType::Decimal {
            precision: 12,
            scale: 2,
        },
        ["1.25", "-0.05", "1.00", "0.00"],
    );
    check(
        "COALESCE(c, 'z')",
        SqlType::Varchar(3),
        ["ab ", "1  ", "z", "x  "],
    );
    check(
        "COALESCE(c, 'abc')",
        SqlType::Char(3),
        ["ab ", "1  ", "abc", "x  "],
    );
    check("COALESCE(v, c)", STRING, ["ab", " 12 ", "null", "yes"]);
    // FLOAT and DOUBLE in either order give DOUBLE, unlike CASE.
    check(
        "COALESCE(f, d)",
        SqlType::Double,
        ["1.5", "-0.0", "null", "NaN"],
    );
    check(
        "COALESCE(f, m)",
        SqlType::Double,
        ["1.5", "-0.0", "null", "NaN"],
    );
    check(
        "COALESCE(m, d)",
        SqlType::Double,
        ["1.25", "-0.05", "null", "0.0"],
    );
    check(
        "COALESCE(t, f)",
        SqlType::Float,
        ["127.0", "-128.0", "null", "0.0"],
    );
    rejected(
        "COALESCE(m, f)",
        ErrorKind::NotSupported,
        "COALESCE of DECIMAL(5, 2) and FLOAT: Flink's common type is FLOAT here, which is \
         not checked yet",
    );
    not_supported("COALESCE(i, 'a')", "COALESCE of INT and CHAR(1)");
    not_supported("GREATEST(m, f)", "GREATEST of DECIMAL(5, 2) and FLOAT");
}

#[test]
fn coalesce_computes_every_argument() {
    // Where every earlier argument is NULL, a failing argument fails the
    // job, as in Flink.
    fails(
        "COALESCE(CAST(NULL AS INT), 1000 / t)",
        EvalErrorKind::JobFails,
        "integer division by zero",
    );
    // Where an earlier one is not NULL, Flink may have dropped it.
    fails(
        "COALESCE(i, 1000 / t)",
        EvalErrorKind::NotSupported,
        "COALESCE with an argument that fails (integer division by zero",
    );
    fails(
        "COALESCE(v, CAST(d * 4000000 AS STRING))",
        EvalErrorKind::NotSupported,
        "the DOUBLE 1e7",
    );
}

#[test]
fn ifnull_takes_the_replacement_where_the_input_is_null() {
    check(
        "IFNULL(i, 0)",
        SqlType::Int,
        ["2147483647", "-2147483648", "0", "0"],
    );
    check(
        "IFNULL(l, i)",
        SqlType::BigInt,
        ["9223372036854775807", "-9223372036854775808", "null", "-1"],
    );
    check("IFNULL(m, 1.5)", DEC, ["1.25", "-0.05", "1.50", "0.00"]);
    check("IFNULL(v, c)", STRING, ["ab", " 12 ", "null", "yes"]);
    assert_eq!(text("IFNULL(i, 0)"), "IFNULL($3, 0)");
    rejected(
        "IFNULL(i, l)",
        ErrorKind::NotSupported,
        "IFNULL of INT and BIGINT: Flink's type is INT or BIGINT, as the first argument \
         can be NULL or not, which racewater does not track yet",
    );
    rejected(
        "IFNULL(i)",
        ErrorKind::Invalid,
        "IFNULL takes 2 arguments, not 1",
    );
    // Both arguments are computed.
    fails(
        "IFNULL(i, 1000 / t)",
        EvalErrorKind::JobFails,
        "integer division by zero",
    );
}

#[test]
fn greatest_and_least_of_numbers() {
    check(
        "GREATEST(t, s)",
        SqlType::SmallInt,
        ["32767", "-128", "null", "2"],
    );
    check(
        "LEAST(t, s)",
        SqlType::SmallInt,
        ["127", "-32768", "null", "0"],
    );
    check(
        "GREATEST(i, l)",
        SqlType::BigInt,
        ["9223372036854775807", "-2147483648", "null", "0"],
    );
    check(
        "GREATEST(i)",
        SqlType::Int,
        ["2147483647", "-2147483648", "null", "0"],
    );
    // NULL if any argument is NULL.
    check("GREATEST(i, CAST(NULL AS INT))", SqlType::Int, ["null"; 4]);
    check(
        "GREATEST(m, i)",
        SqlType::Decimal {
            precision: 12,
            scale: 2,
        },
        ["2147483647.00", "-0.05", "null", "0.00"],
    );
    check(
        "GREATEST(m, d)",
        SqlType::Double,
        ["2.5", "0.0", "null", "NaN"],
    );
    check(
        "GREATEST(f, m)",
        SqlType::Double,
        ["1.5", "-0.0", "null", "NaN"],
    );
    assert_eq!(text("GREATEST(t, s)"), "GREATEST($1, $2)");
    assert_eq!(text("LEAST(t, s)"), "LEAST($1, $2)");
}

#[test]
fn greatest_and_least_order_floats_as_java_compare_to() {
    // NaN is above everything, and -0.0 below 0.0.
    check(
        "GREATEST(f, d)",
        SqlType::Double,
        ["2.5", "0.0", "null", "NaN"],
    );
    check(
        "LEAST(f, d)",
        SqlType::Double,
        ["1.5", "-0.0", "null", "NaN"],
    );
    check(
        "GREATEST(d, 1e0)",
        SqlType::Double,
        ["2.5", "1.0", "null", "NaN"],
    );
    check(
        "LEAST(d, 1e0)",
        SqlType::Double,
        ["1.0", "0.0", "null", "1.0"],
    );
    check(
        "GREATEST(f, -f)",
        SqlType::Float,
        ["1.5", "0.0", "null", "NaN"],
    );
    check(
        "LEAST(f, -f)",
        SqlType::Float,
        ["-1.5", "-0.0", "null", "NaN"],
    );
}

#[test]
fn greatest_and_least_of_strings_and_booleans() {
    check(
        "GREATEST(v, CAST('b' AS STRING))",
        STRING,
        ["b", "b", "null", "yes"],
    );
    check(
        "LEAST(v, CAST('b' AS STRING))",
        STRING,
        ["ab", " 12 ", "null", "b"],
    );
    check(
        "GREATEST(c, CAST('b' AS CHAR(3)))",
        SqlType::Char(3),
        ["b  ", "b  ", "null", "x  "],
    );
    check(
        "GREATEST(b, FALSE)",
        SqlType::Boolean,
        ["TRUE", "FALSE", "null", "TRUE"],
    );
    check(
        "LEAST(b, TRUE)",
        SqlType::Boolean,
        ["TRUE", "FALSE", "null", "TRUE"],
    );
}

#[test]
fn greatest_and_least_reject_what_flink_rejects_or_does_not_check() {
    rejected(
        "GREATEST(b, 1)",
        ErrorKind::Invalid,
        "cannot compare BOOLEAN with INT",
    );
    assert_eq!(bind_error("LEAST(i, v)").0, ErrorKind::NotSupported);
    // Strings of CHAR and VARCHAR compare as main's comparisons do.
    assert_eq!(type_of("GREATEST(v, 'a')"), SqlType::Varchar(MAX_LENGTH));
    // Every argument is computed.
    fails(
        "GREATEST(CAST(NULL AS INT), 1000 / t)",
        EvalErrorKind::JobFails,
        "integer division by zero",
    );
}

#[test]
fn in_is_three_valued() {
    let boolean = SqlType::Boolean;
    check("i IN (0, 1)", boolean, ["FALSE", "FALSE", "null", "TRUE"]);
    check(
        "i NOT IN (0, 1)",
        boolean,
        ["TRUE", "TRUE", "null", "FALSE"],
    );
    check("i IN (1, CAST(NULL AS INT))", boolean, ["null"; 4]);
    check(
        "i NOT IN (0, CAST(NULL AS INT))",
        boolean,
        ["null", "null", "null", "FALSE"],
    );
    check("l IN (0, -1)", boolean, ["FALSE", "FALSE", "null", "TRUE"]);
    check(
        "d IN (2.5e0, 1)",
        boolean,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    // `=` of DOUBLE: 0.0 equals -0.0, NaN equals nothing.
    check("d IN (f)", boolean, ["FALSE", "TRUE", "null", "FALSE"]);
    check(
        "f IN (CAST(1.5 AS FLOAT), t)",
        boolean,
        ["TRUE", "FALSE", "null", "FALSE"],
    );
    check(
        "m IN (1.25, 0.00)",
        boolean,
        ["TRUE", "FALSE", "null", "TRUE"],
    );
    check(
        "c IN ('ab ', 'x  ')",
        boolean,
        ["TRUE", "FALSE", "null", "TRUE"],
    );
    check("b IN (TRUE)", boolean, ["TRUE", "FALSE", "null", "TRUE"]);
    check("v IN (v)", boolean, ["TRUE", "TRUE", "null", "TRUE"]);
    // As OR, a value after one that matched is not computed.
    check(
        "i IN (0, 1000 / i)",
        boolean,
        ["FALSE", "FALSE", "null", "TRUE"],
    );
    assert_eq!(text("i NOT IN (0, 1)"), "(NOT (($3 = 0) OR ($3 = 1)))");
}

#[test]
fn in_casts_values_to_an_integer_or_float_as_cast_does() {
    let boolean = SqlType::Boolean;
    check("t IN (0, 127)", boolean, ["TRUE", "FALSE", "null", "TRUE"]);
    assert_eq!(
        text("t IN (0, 127)"),
        "(($1 = CAST(0 AS TINYINT)) OR ($1 = CAST(127 AS TINYINT)))"
    );
    // An exact number becomes an integer as CAST makes it: toward zero, and
    // cut to the width of the integer.
    check("i IN (0.5)", boolean, ["FALSE", "FALSE", "null", "TRUE"]);
    check("i IN (-0.5)", boolean, ["FALSE", "FALSE", "null", "TRUE"]);
    check("t IN (s + 128)", boolean, ["TRUE", "TRUE", "null", "FALSE"]);
    // A DOUBLE becomes a FLOAT; -0.0 equals 0.0, NaN equals nothing.
    check("f IN (d)", boolean, ["FALSE", "TRUE", "null", "FALSE"]);
}

#[test]
fn in_with_values_flink_would_cast_otherwise_is_not_supported() {
    rejected(
        "m IN (1.25, 0)",
        ErrorKind::NotSupported,
        "DECIMAL(5, 2) IN a list with a value of INT: Flink first casts the value to \
         DECIMAL(5, 2), which racewater does not follow yet",
    );
    for sql in ["i IN (d)", "f IN (m)", "d IN (l)", "d IN (m)"] {
        not_supported(sql, "");
        assert!(
            bind_error(sql).1.contains("IN a list with a value of"),
            "{sql}"
        );
    }
    assert_eq!(type_of("v IN ('ab')"), SqlType::Boolean);
    not_supported("i IN (1, 'a')", "IN of INT and CHAR(1)");
    // A value that cannot be bound is the error of the whole IN.
    not_supported("i IN (1, TYPEOF(i))", "TYPEOF");
    rejected(
        "b IN (1)",
        ErrorKind::Invalid,
        "cannot compare BOOLEAN with INT",
    );
}

#[test]
fn between_is_two_comparisons() {
    let boolean = SqlType::Boolean;
    let inside = ["FALSE", "FALSE", "null", "TRUE"];
    check("i BETWEEN 0 AND 10", boolean, inside);
    check("i BETWEEN ASYMMETRIC 0 AND 10", boolean, inside);
    check(
        "i BETWEEN 10 AND 0",
        boolean,
        ["FALSE", "FALSE", "null", "FALSE"],
    );
    check("i BETWEEN SYMMETRIC 10 AND 0", boolean, inside);
    check(
        "i NOT BETWEEN SYMMETRIC 10 AND 0",
        boolean,
        ["TRUE", "TRUE", "null", "FALSE"],
    );
    check(
        "i NOT BETWEEN 0 AND 10",
        boolean,
        ["TRUE", "TRUE", "null", "FALSE"],
    );
    check(
        "t BETWEEN CAST(NULL AS INT) AND 0",
        boolean,
        ["FALSE", "null", "null", "null"],
    );
    check(
        "t BETWEEN 0 AND CAST(NULL AS INT)",
        boolean,
        ["null", "FALSE", "null", "null"],
    );
    check(
        "m BETWEEN t AND 2",
        boolean,
        ["FALSE", "TRUE", "null", "TRUE"],
    );
    // As AND, the upper bound is not computed where the lower one fails.
    check(
        "t BETWEEN 1 AND 1000 / t",
        boolean,
        ["FALSE", "FALSE", "null", "FALSE"],
    );
    assert_eq!(
        text("i BETWEEN SYMMETRIC 10 AND 0"),
        "((($3 >= 10) AND ($3 <= 0)) OR (($3 >= 0) AND ($3 <= 10)))"
    );
    rejected(
        "b BETWEEN 0 AND 1",
        ErrorKind::Invalid,
        "cannot compare BOOLEAN with INT",
    );
    assert_eq!(type_of("v BETWEEN 'a' AND 'b'"), SqlType::Boolean);
}

#[test]
fn is_distinct_from_treats_null_as_a_value() {
    let boolean = SqlType::Boolean;
    check(
        "i IS DISTINCT FROM 0",
        boolean,
        ["TRUE", "TRUE", "TRUE", "FALSE"],
    );
    check(
        "i IS NOT DISTINCT FROM 0",
        boolean,
        ["FALSE", "FALSE", "FALSE", "TRUE"],
    );
    check(
        "i IS NOT DISTINCT FROM CAST(NULL AS INT)",
        boolean,
        ["FALSE", "FALSE", "TRUE", "FALSE"],
    );
    check(
        "i IS DISTINCT FROM CAST(NULL AS INT)",
        boolean,
        ["TRUE", "TRUE", "FALSE", "TRUE"],
    );
    // NaN = NaN is not TRUE.
    check(
        "d IS DISTINCT FROM d",
        boolean,
        ["FALSE", "FALSE", "FALSE", "TRUE"],
    );
    check(
        "t IS DISTINCT FROM l",
        boolean,
        ["TRUE", "TRUE", "FALSE", "TRUE"],
    );
    check(
        "CASE WHEN b THEN i IS DISTINCT FROM 0 END",
        boolean,
        ["TRUE", "null", "null", "FALSE"],
    );
    assert_eq!(text("i IS DISTINCT FROM 0"), "($3 IS DISTINCT FROM 0)");
    assert_eq!(
        text("i IS NOT DISTINCT FROM 0"),
        "($3 IS NOT DISTINCT FROM 0)"
    );
    rejected(
        "b IS DISTINCT FROM 1",
        ErrorKind::Invalid,
        "cannot compare BOOLEAN with INT",
    );
    assert_eq!(type_of("v IS DISTINCT FROM c"), SqlType::Boolean);
}

#[test]
fn is_true_false_and_unknown_are_never_null() {
    let boolean = SqlType::Boolean;
    check("b IS TRUE", boolean, ["TRUE", "FALSE", "FALSE", "TRUE"]);
    check("b IS NOT TRUE", boolean, ["FALSE", "TRUE", "TRUE", "FALSE"]);
    check("b IS FALSE", boolean, ["FALSE", "TRUE", "FALSE", "FALSE"]);
    check("b IS NOT FALSE", boolean, ["TRUE", "FALSE", "TRUE", "TRUE"]);
    check("b IS UNKNOWN", boolean, ["FALSE", "FALSE", "TRUE", "FALSE"]);
    check(
        "b IS NOT UNKNOWN",
        boolean,
        ["TRUE", "TRUE", "FALSE", "TRUE"],
    );
    check(
        "(i > 0) IS TRUE",
        boolean,
        ["TRUE", "FALSE", "FALSE", "FALSE"],
    );
    check(
        "CASE WHEN i > 0 THEN b IS TRUE END",
        boolean,
        ["TRUE", "null", "null", "null"],
    );
    assert_eq!(text("b IS NOT TRUE"), "($0 IS NOT TRUE)");
    assert_eq!(text("b IS FALSE"), "($0 IS FALSE)");
    assert_eq!(text("b IS UNKNOWN"), "($0 IS NULL)");
    assert_eq!(text("b IS NOT UNKNOWN"), "($0 IS NOT NULL)");
    rejected(
        "i IS TRUE",
        ErrorKind::Invalid,
        "IS TRUE takes a BOOLEAN operand, not INT",
    );
    rejected(
        "i IS NOT FALSE",
        ErrorKind::Invalid,
        "IS NOT FALSE takes a BOOLEAN operand, not INT",
    );
    rejected(
        "v IS UNKNOWN",
        ErrorKind::Invalid,
        "IS UNKNOWN takes a BOOLEAN operand, not STRING",
    );
}

#[test]
fn try_cast_gives_null_where_cast_throws() {
    check(
        "TRY_CAST(v AS INT)",
        SqlType::Int,
        ["null", "12", "null", "null"],
    );
    check(
        "TRY_CAST(v AS BOOLEAN)",
        SqlType::Boolean,
        ["null", "null", "null", "TRUE"],
    );
    check(
        "TRY_CAST(v AS DECIMAL(3, 1))",
        SqlType::Decimal {
            precision: 3,
            scale: 1,
        },
        ["null", "12.0", "null", "null"],
    );
    check(
        "TRY_CAST(c AS INT)",
        SqlType::Int,
        ["null", "1", "null", "null"],
    );
    // A cast that does not throw is the cast.
    check(
        "TRY_CAST(i AS TINYINT)",
        SqlType::TinyInt,
        ["-1", "0", "null", "0"],
    );
    assert_eq!(typed("TRY_CAST(i AS INT)").kind, ExprKind::Column(3));
    check("TRY_CAST('abc' AS INT)", SqlType::Int, ["null"; 4]);
    check(
        "IF(b, TRY_CAST(c AS INT), -1)",
        SqlType::Int,
        ["null", "-1", "-1", "null"],
    );
    assert_eq!(text("TRY_CAST(v AS INT)"), "TRY_CAST($9 AS INT)");
}

#[test]
fn try_cast_keeps_other_errors() {
    // The operand fails before the cast.
    fails(
        "TRY_CAST(1000 / t AS STRING)",
        EvalErrorKind::JobFails,
        "integer division by zero",
    );
    // Text that may differ from Java's is still not supported.
    fails(
        "TRY_CAST(d * 4000000 AS STRING)",
        EvalErrorKind::NotSupported,
        "the DOUBLE 1e7",
    );
    rejected(
        "TRY_CAST(d AS BOOLEAN)",
        ErrorKind::NotSupported,
        "CAST from DOUBLE to BOOLEAN",
    );
    rejected(
        "TRY_CAST(i AS DECIMAL(39, 0))",
        ErrorKind::NotSupported,
        "DECIMAL(39): Flink lowers a precision above 38 to 38",
    );
}

#[test]
fn typeof_is_not_supported_yet() {
    for sql in ["TYPEOF(i)", "typeof(i, TRUE)"] {
        rejected(
            sql,
            ErrorKind::NotSupported,
            "TYPEOF: its text says whether the type can hold NULL, which racewater does \
             not track yet",
        );
    }
}
