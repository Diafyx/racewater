//! The pattern functions written in SQL: result types, values over a batch
//! with ASCII, line terminators, text outside ASCII, CHAR padding and
//! NULLs, the patterns and forms racewater rejects, and the text of each
//! call in a plan. Each value is read through `CAST(x AS STRING)`.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, Float64Array, Int8Array, Int32Array, Int64Array, RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, parse};

use racewater_functions::{
    Columns, EvalErrorKind, ExprKind, PatternFunction, TypedExpr, bind, evaluate,
};

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

const COLUMNS: [&str; 9] = ["a", "u", "c", "i", "l", "t", "d", "e", "n"];

/// ASCII text, text with line terminators and letters outside ASCII, a
/// padded CHAR(5), numbers, a string with a character outside the Basic
/// Multilingual Plane, and strings that end with line terminators, in four
/// rows: the third row is all NULL.
fn columns() -> Columns {
    let types = [
        STRING,
        STRING,
        SqlType::Char(5),
        SqlType::Int,
        SqlType::BigInt,
        SqlType::TinyInt,
        SqlType::Double,
        STRING,
        STRING,
    ];
    Columns::new(
        COLUMNS
            .iter()
            .zip(types)
            .map(|(n, t)| ((*n).to_owned(), t))
            .collect(),
    )
}

fn batch() -> RecordBatch {
    let strings =
        |values: [Option<&str>; 4]| -> ArrayRef { Arc::new(StringArray::from_iter(values)) };
    let arrays: Vec<ArrayRef> = vec![
        strings([Some("Hello World"), Some("foo123bar45"), None, Some("")]),
        strings([Some("a\nb"), Some("caf\u{e9}"), None, Some("x\u{2028}y")]),
        strings([Some("ab   "), Some("x1   "), None, Some("     ")]),
        Arc::new(Int32Array::from_iter([Some(0), Some(1), None, Some(-1)])),
        Arc::new(Int64Array::from_iter([
            Some(4_294_967_296),
            Some(4_294_967_297),
            None,
            Some(2),
        ])),
        Arc::new(Int8Array::from_iter([Some(1), Some(2), None, Some(3)])),
        Arc::new(Float64Array::from_iter([Some(1.0), None, None, None])),
        strings([Some("a\u{1f600}b"), Some("x"), None, Some("y")]),
        strings([Some("ab\n"), Some("ab"), None, Some("ab\r")]),
    ];
    let fields: Vec<Field> = COLUMNS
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

/// The kind, message and column of the error of binding `sql`.
fn bind_error(sql: &str) -> (ErrorKind, String, u64) {
    let error = bind(&expr(sql), &columns()).expect_err(sql);
    (
        error.kind(),
        error.message().to_owned(),
        error.span().start.column,
    )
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

#[test]
fn result_types() {
    for (sql, data_type) in [
        ("a LIKE 'x'", SqlType::Boolean),
        ("c NOT SIMILAR TO 'x'", SqlType::Boolean),
        ("REGEXP(a, 'x')", SqlType::Boolean),
        ("REGEXP_REPLACE(c, 'x', 'y')", STRING),
        ("REGEXP_EXTRACT(a, 'x')", STRING),
        ("REGEXP_EXTRACT(a, 'x', l)", STRING),
        ("REGEXP_SUBSTR(a, 'x')", STRING),
        ("REGEXP_COUNT(a, 'x')", SqlType::Int),
        ("regexp_instr(a, 'x')", SqlType::Int),
    ] {
        assert_eq!(typed(sql).data_type, data_type, "{sql}");
    }
}

#[test]
fn like_matches_the_whole_string() {
    assert_eq!(run("a LIKE 'H%'"), ["TRUE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("a NOT LIKE '%o%'"), ["FALSE", "FALSE", "null", "TRUE"]);
    assert_eq!(run("a LIKE '%'"), ["TRUE", "TRUE", "null", "TRUE"]);
    assert_eq!(run("a LIKE '___1%'"), ["FALSE", "TRUE", "null", "FALSE"]);
    // `_` is any character but a line terminator; `%` takes them too.
    assert_eq!(run("u LIKE '__b'"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("u LIKE 'a%b'"), ["TRUE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("u LIKE 'x_y'"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("u LIKE 'caf_'"), ["FALSE", "TRUE", "null", "FALSE"]);
    assert_eq!(run("e LIKE 'a_b'"), ["TRUE", "FALSE", "null", "FALSE"]);
    // The padding of a CHAR is part of the string.
    assert_eq!(run("c LIKE 'ab'"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("c LIKE 'ab%'"), ["TRUE", "FALSE", "null", "FALSE"]);
    // Characters that Java patterns give a meaning are plain here, and so
    // is a backslash without ESCAPE.
    assert_eq!(run("'a.b\\c' LIKE 'a.b\\c'"), ["TRUE"; 4]);
    assert_eq!(run("'axb' LIKE 'a.b'"), ["FALSE"; 4]);
    assert_eq!(run("'a%b_' LIKE 'a!%b!_' ESCAPE '!'"), ["TRUE"; 4]);
    assert_eq!(run("'a%b!' NOT LIKE 'a!%b!!' ESCAPE '!'"), ["FALSE"; 4]);
    assert_eq!(run("'a_b' LIKE 'a\\_b' ESCAPE '\\'"), ["TRUE"; 4]);
    assert_eq!(run("'axb' LIKE 'a\\_b' ESCAPE '\\'"), ["FALSE"; 4]);
    assert_eq!(run("'ab' LIKE 'a$'"), ["FALSE"; 4]);
    // Strings that end with a line terminator are taken: LIKE has no `$`.
    assert_eq!(run("n LIKE 'ab_'"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("n LIKE 'ab%'"), ["TRUE", "TRUE", "null", "TRUE"]);
}

#[test]
fn similar_to_follows_flinks_translation() {
    assert_eq!(
        run("a SIMILAR TO '[[:ALPHA:]]+( [[:alpha:]]+)*'"),
        ["TRUE", "FALSE", "null", "FALSE"]
    );
    assert_eq!(
        run("a NOT SIMILAR TO 'foo%'"),
        ["TRUE", "FALSE", "null", "TRUE"]
    );
    assert_eq!(
        run("a SIMILAR TO '%[[:DIGIT:]]{2}'"),
        ["FALSE", "TRUE", "null", "FALSE"]
    );
    assert_eq!(
        run("u SIMILAR TO 'a_b|caf%'"),
        ["FALSE", "TRUE", "null", "FALSE"]
    );
    // Flink passes `.` through, so it is Java's: any character but a line
    // terminator.
    assert_eq!(
        run("u SIMILAR TO 'a.b'"),
        ["FALSE", "FALSE", "null", "FALSE"]
    );
    assert_eq!(run("'axb' SIMILAR TO 'a.b'"), ["TRUE"; 4]);
    assert_eq!(run("'a$' SIMILAR TO 'a$'"), ["TRUE"; 4]);
    assert_eq!(run("'a\\b' SIMILAR TO 'a\\b'"), ["TRUE"; 4]);
    assert_eq!(
        run("c SIMILAR TO 'ab'"),
        ["FALSE", "FALSE", "null", "FALSE"]
    );
    assert_eq!(
        run("c SIMILAR TO 'ab *'"),
        ["TRUE", "FALSE", "null", "FALSE"]
    );
}

#[test]
fn a_similar_to_pattern_flink_cannot_use_fails_the_job_at_the_first_row() {
    let (kind, message) = eval_error("a SIMILAR TO 'a]'");
    assert_eq!(kind, EvalErrorKind::JobFails);
    assert_eq!(message, "SIMILAR TO: Invalid regular expression 'a]'");
    let (kind, message) = eval_error("a NOT SIMILAR TO '(a'");
    assert_eq!(kind, EvalErrorKind::JobFails);
    assert_eq!(
        message,
        "SIMILAR TO: java.util.regex.PatternSyntaxException: an unclosed group"
    );
    // No row but NULL: nothing fails.
    let typed = typed("a SIMILAR TO 'a]'");
    let nulls = RecordBatch::try_new(
        Arc::new(Schema::new(vec![Field::new("a", STRING.arrow(), true)])),
        vec![Arc::new(StringArray::from_iter([None::<&str>]))],
    )
    .unwrap();
    assert!(evaluate(&typed, &nulls).unwrap().is_null(0));
    // A constant fails while planning, as Flink computes it then.
    let (kind, message, _) = bind_error("'x' SIMILAR TO ']'");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(
        message.starts_with("a constant expression that fails"),
        "{message}"
    );
}

#[test]
fn regexp_searches_anywhere() {
    assert_eq!(
        run("REGEXP(a, 'l+o\\sW')"),
        ["TRUE", "FALSE", "null", "FALSE"]
    );
    assert_eq!(run("REGEXP(a, '^f')"), ["FALSE", "TRUE", "null", "FALSE"]);
    assert_eq!(run("REGEXP(a, 'x*')"), ["TRUE", "TRUE", "null", "TRUE"]);
    // The empty string literal is not supported yet, so neither is an
    // empty pattern, for which Flink's `regExp` gives FALSE.
    let (kind, message, _) = bind_error("REGEXP(a, '')");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(message.starts_with("the empty string"), "{message}");
    assert_eq!(run("REGEXP(u, 'a.b')"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(
        run("REGEXP(u, '(?s)a.b')"),
        ["TRUE", "FALSE", "null", "FALSE"]
    );
    assert_eq!(run("REGEXP(u, '\\w$')"), ["TRUE", "FALSE", "null", "TRUE"]);
    assert_eq!(run("REGEXP(a, '\\bW')"), ["TRUE", "FALSE", "null", "FALSE"]);
    // Only with Java's ASCII classes.
    assert_eq!(
        run("REGEXP(u, 'caf\\w')"),
        ["FALSE", "FALSE", "null", "FALSE"]
    );
}

#[test]
fn a_pattern_java_rejects_gives_false_or_null() {
    assert_eq!(run("REGEXP(a, '(')"), ["FALSE", "FALSE", "null", "FALSE"]);
    assert_eq!(run("REGEXP_REPLACE(a, '[a', 'x')"), ["null"; 4]);
    assert_eq!(run("REGEXP_EXTRACT(a, '*')"), ["null"; 4]);
    assert_eq!(run("REGEXP_COUNT(a, 'a{2,1}')"), ["null"; 4]);
    assert_eq!(run("REGEXP_INSTR(a, '\\y')"), ["null"; 4]);
    assert_eq!(run("REGEXP_SUBSTR(a, 'a)')"), ["null"; 4]);
}

#[test]
fn regexp_replace_takes_the_replacement_as_plain_text() {
    assert_eq!(
        run("REGEXP_REPLACE(a, '(\\d+)', '<$1\\>')"),
        ["Hello World", "foo<$1\\>bar<$1\\>", "null", ""]
    );
    assert_eq!(
        run("REGEXP_REPLACE(a, 'o*', '-')"),
        ["-H-e-l-l-- -W--r-l-d-", "-f--1-2-3-b-a-r-4-5-", "null", "-"]
    );
    assert_eq!(
        run("REGEXP_REPLACE(c, ' ', '_')"),
        ["ab___", "x1___", "null", "_____"]
    );
    assert_eq!(
        run("REGEXP_REPLACE(a, 'l', c)"),
        ["Heab   ab   o Worab   d", "foo123bar45", "null", ""]
    );
    assert_eq!(
        run("REGEXP_REPLACE(a, 'o', CAST(NULL AS STRING))"),
        ["null"; 4]
    );
    assert_eq!(
        run("REGEXP_REPLACE(u, '\\s', '_')"),
        ["a_b", "caf\u{e9}", "null", "x\u{2028}y"]
    );
}

#[test]
fn regexp_extract_gives_a_group_of_the_first_match() {
    assert_eq!(
        run("REGEXP_EXTRACT(a, '[a-z]+(\\d+)')"),
        ["null", "foo123", "null", "null"]
    );
    assert_eq!(
        run("REGEXP_EXTRACT(a, '([a-z]+)(\\d+)', 2)"),
        ["null", "123", "null", "null"]
    );
    assert_eq!(
        run("REGEXP_EXTRACT(a, '(?<w>\\w)(\\w)', i)"),
        ["He", "f", "null", "null"]
    );
    // A BIGINT is cut to an `int`, as Java's cast does: 2^32 is 0.
    assert_eq!(
        run("REGEXP_EXTRACT(a, '(\\w)', l)"),
        ["H", "f", "null", "null"]
    );
    assert_eq!(
        run("REGEXP_EXTRACT(a, '(o)', t)"),
        ["o", "null", "null", "null"]
    );
    // A group that did not take part, and groups out of range.
    assert_eq!(
        run("REGEXP_EXTRACT(a, '(x)?o', 1)"),
        ["null", "null", "null", "null"]
    );
    assert_eq!(run("REGEXP_EXTRACT(a, 'o', 1)"), ["null"; 4]);
    assert_eq!(run("REGEXP_EXTRACT(a, 'o', -1)"), ["null"; 4]);
    assert_eq!(
        run("REGEXP_EXTRACT(a, 'o', CAST(NULL AS INT))"),
        ["null"; 4]
    );
    let (kind, message) = eval_error("REGEXP_EXTRACT(a, '(?:(o)|l)+', 1)");
    assert_eq!(kind, EvalErrorKind::NotSupported);
    assert!(message.starts_with("REGEXP_EXTRACT of group 1, which is inside a repeated part"));
    // Group 0 of the same pattern is taken.
    assert_eq!(
        run("REGEXP_EXTRACT(a, '(?:(o)|l)+', 0)"),
        ["llo", "oo", "null", "null"]
    );
}

#[test]
fn regexp_count_instr_and_substr() {
    assert_eq!(run("REGEXP_COUNT(a, 'o')"), ["2", "2", "null", "0"]);
    assert_eq!(run("REGEXP_COUNT(a, 'x*')"), ["12", "12", "null", "1"]);
    assert_eq!(run("REGEXP_COUNT(a, '\\d+')"), ["0", "2", "null", "0"]);
    assert_eq!(run("REGEXP_INSTR(a, 'o')"), ["5", "2", "null", "0"]);
    assert_eq!(
        run("REGEXP_INSTR(u, 'b|y|\\x{e9}')"),
        ["3", "4", "null", "3"]
    );
    assert_eq!(
        run("REGEXP_SUBSTR(a, '\\d+')"),
        ["null", "123", "null", "null"]
    );
    assert_eq!(run("REGEXP_SUBSTR(a, 'x*')"), ["", "", "null", ""]);
}

#[test]
fn rows_where_the_call_is_not_computed() {
    assert_eq!(
        run("(i = 0) AND REGEXP(a, 'o')"),
        ["TRUE", "FALSE", "null", "FALSE"]
    );
}

#[test]
fn what_java_may_do_otherwise_is_not_supported_at_run_time() {
    for (sql, start) in [
        (
            "REGEXP(e, 'a')",
            "REGEXP in a string with a character outside the Basic",
        ),
        (
            "REGEXP_COUNT(n, 'b$')",
            "REGEXP_COUNT with $ or \\Z in the pattern",
        ),
        (
            "REGEXP_SUBSTR(u, '\\bc')",
            "REGEXP_SUBSTR with \\b or \\B in the pattern",
        ),
    ] {
        let (kind, message) = eval_error(sql);
        assert_eq!(kind, EvalErrorKind::NotSupported, "{sql}");
        assert!(message.starts_with(start), "{sql}: {message}");
    }
}

#[test]
fn flinks_checks_of_the_arguments() {
    for (sql, message) in [
        ("REGEXP(a)", "REGEXP takes 2 arguments, not 1"),
        (
            "REGEXP_REPLACE(a, 'x')",
            "REGEXP_REPLACE takes 3 arguments, not 2",
        ),
        (
            "REGEXP_EXTRACT(a)",
            "REGEXP_EXTRACT takes 2 or 3 arguments, not 1",
        ),
        (
            "REGEXP(i, 'x')",
            "argument 1 of REGEXP must be CHAR or VARCHAR, not INT",
        ),
        (
            "REGEXP_COUNT(a, i)",
            "argument 2 of REGEXP_COUNT must be CHAR or VARCHAR, not INT",
        ),
        (
            "REGEXP_REPLACE(a, 'x', i)",
            "argument 3 of REGEXP_REPLACE must be CHAR or VARCHAR, not INT",
        ),
        (
            "REGEXP_EXTRACT(a, 'x', d)",
            "argument 3 of REGEXP_EXTRACT must be an integer, not DOUBLE",
        ),
        (
            "i LIKE 'x'",
            "argument 1 of LIKE must be CHAR or VARCHAR, not INT",
        ),
        (
            "a SIMILAR TO i",
            "argument 2 of SIMILAR TO must be CHAR or VARCHAR, not INT",
        ),
        (
            "a LIKE 'x' ESCAPE i",
            "argument 3 of LIKE must be CHAR or VARCHAR, not INT",
        ),
        ("a LIKE 'x' ESCAPE '!!'", "Invalid escape character '!!'"),
        (
            "a LIKE 'ab!' ESCAPE '!'",
            "Invalid escape sequence 'ab!', 2",
        ),
    ] {
        let (kind, actual, _) = bind_error(sql);
        assert_eq!(kind, ErrorKind::Invalid, "{sql}");
        assert_eq!(actual, message, "{sql}");
    }
}

#[test]
fn patterns_racewater_does_not_take_name_themselves() {
    // The expression starts at column 24 of `INSERT INTO out SELECT ...`.
    for (sql, message, column) in [
        (
            "REGEXP(a, a)",
            "REGEXP with a pattern that is not a string literal: racewater translates only \
             patterns written in the query",
            34,
        ),
        (
            "REGEXP(a, CAST(NULL AS STRING))",
            "REGEXP with a NULL pattern",
            34,
        ),
        (
            "a LIKE CAST(NULL AS STRING)",
            "LIKE with a NULL pattern",
            31,
        ),
        (
            "a LIKE 'x' ESCAPE CAST(NULL AS STRING)",
            "LIKE with a NULL ESCAPE",
            42,
        ),
        (
            "a NOT LIKE 'x' ESCAPE a",
            "LIKE with a ESCAPE that is not a string literal: racewater translates only \
             patterns written in the query",
            46,
        ),
        (
            "a SIMILAR TO 'x' ESCAPE '!'",
            "SIMILAR TO with ESCAPE: Flink's documentation says it does not support ESCAPE there",
            48,
        ),
        (
            "a LIKE 'a_!x' ESCAPE '!'",
            "Invalid escape sequence 'a_!x', 2: Flink finds it only when the job starts, and \
             fails the job then, which racewater does not follow",
            31,
        ),
        (
            "REGEXP(a, '(?=x)')",
            "REGEXP with the pattern '(?=x)': lookahead (?=...)",
            34,
        ),
        (
            "REGEXP_SUBSTR(a, 'x\\1')",
            "REGEXP_SUBSTR with the pattern 'x\\1': the backreference \\1",
            41,
        ),
        (
            "a SIMILAR TO '(?i)a'",
            "SIMILAR TO with the pattern '(?i)a': the flags (?i",
            37,
        ),
        ("`REGEXP`(a, 'x')", "the function REGEXP", 24),
        (
            "REGEXP_EXTRACT_ALL(a, 'x')",
            "the function REGEXP_EXTRACT_ALL",
            24,
        ),
    ] {
        let (kind, actual, actual_column) = bind_error(sql);
        assert_eq!(kind, ErrorKind::NotSupported, "{sql}");
        assert_eq!(actual, message, "{sql}");
        assert_eq!(actual_column, column, "{sql}");
    }
    let (kind, message, _) = bind_error("REGEXP(a, '((x{1000}){1000}){1000}')");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(message.contains("racewater's regular expression engine does not take it"));
}

#[test]
fn each_call_prints_in_one_line() {
    for (sql, text) in [
        ("a LIKE 'a%'", "($0 LIKE 'a%')"),
        (
            "a NOT LIKE 'a!%' ESCAPE '!'",
            "($0 NOT LIKE 'a!%' ESCAPE '!')",
        ),
        ("c SIMILAR TO 'b'", "($2 SIMILAR TO 'b')"),
        ("u NOT SIMILAR TO 'b'", "($1 NOT SIMILAR TO 'b')"),
        ("REGEXP(a, 'x')", "REGEXP($0, 'x')"),
        (
            "regexp_replace(a, 'x', 'y')",
            "REGEXP_REPLACE($0, 'x', 'y')",
        ),
        (
            "REGEXP_EXTRACT(a, '(x)', i)",
            "REGEXP_EXTRACT($0, '(x)', $3)",
        ),
        ("REGEXP_COUNT(a, 'x')", "REGEXP_COUNT($0, 'x')"),
        ("REGEXP_INSTR(a, 'x')", "REGEXP_INSTR($0, 'x')"),
        ("REGEXP_SUBSTR(a, 'x')", "REGEXP_SUBSTR($0, 'x')"),
    ] {
        assert_eq!(typed(sql).to_string(), text, "{sql}");
    }
}

#[test]
fn the_function_and_its_pattern_are_in_the_tree() {
    let ExprKind::Pattern {
        function,
        args,
        matcher,
    } = typed("a NOT LIKE 'a!%' ESCAPE '!'").kind
    else {
        panic!("a pattern function");
    };
    assert_eq!(function, PatternFunction::Like { negated: true });
    assert_eq!(args.len(), 3);
    assert_eq!(matcher.pattern(), "a!%");
    let read: Vec<usize> = typed("REGEXP_REPLACE(a, 'x', c)")
        .column_refs()
        .map(|(index, _)| index)
        .collect();
    assert_eq!(read, [0, 2]);
    for (function, name) in [
        (PatternFunction::Like { negated: false }, "LIKE"),
        (PatternFunction::SimilarTo { negated: false }, "SIMILAR TO"),
        (PatternFunction::Regexp, "REGEXP"),
        (PatternFunction::RegexpReplace, "REGEXP_REPLACE"),
        (PatternFunction::RegexpExtract, "REGEXP_EXTRACT"),
        (PatternFunction::RegexpCount, "REGEXP_COUNT"),
        (PatternFunction::RegexpInstr, "REGEXP_INSTR"),
        (PatternFunction::RegexpSubstr, "REGEXP_SUBSTR"),
    ] {
        assert_eq!(function.name(), name);
        assert_eq!(function.to_string(), name);
    }
    // A constant call is computed while binding, which succeeds.
    assert_eq!(run("'abc' LIKE 'a%'"), ["TRUE"; 4]);
    assert_eq!(
        bind(&expr("a LIKE 'x'"), &columns()).unwrap().data_type,
        SqlType::Boolean
    );
}
