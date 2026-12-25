//! Unit tests of the other string functions: `PRINTF` and `PARSE_URL`
//! (which wait for their Java results), the format and URL readers, the
//! comparison with the Java results, and the branches that SQL does not
//! reach. The SQL-level tests are in `tests/string_extras.rs`.

use arrow_array::Array;
use arrow_array::cast::AsArray;
use racewater_sql::ast::{Expr, SelectItem, Statement};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{Error, ErrorKind, Location, Span, parse};

use super::printf::{self, Conversion, Flags, Piece, Spec};
use super::{
    FUNCTIONS, MAX_RESULT, StringExtraFunction, arity, bind_with, elt, elt_type, evaluate, int,
    is_decimal, java, pad, replace, result_type, split_index, text, url,
};
use crate::error::EvalError;
use crate::expr::{Columns, ExprKind, TypedExpr, Value};
use crate::{EvalErrorKind, eval};

const STRING: SqlType = SqlType::Varchar(MAX_LENGTH);

fn span() -> Span {
    Span::new(Location::new(1, 1), Location::new(1, 4))
}

fn string(s: &str) -> Value {
    Value::String(s.to_owned())
}

fn literal(value: Option<Value>, data_type: SqlType) -> TypedExpr {
    TypedExpr {
        kind: ExprKind::Literal(value),
        data_type,
    }
}

/// The call `sql` with constant arguments, bound with `java_checked`.
fn bound(sql: &str, java_checked: bool) -> Result<TypedExpr, Error> {
    let statement = parse(&format!("INSERT INTO out SELECT {sql} FROM src"))
        .pop()
        .unwrap()
        .unwrap();
    let mut call = None;
    if let Statement::Insert(insert) = statement
        && let Some(SelectItem::Expr {
            expr: Expr::Function { name, args, span },
            ..
        }) = insert.query.items.into_iter().next()
    {
        call = Some((name, args, span));
    }
    let (name, args, span) = call.expect(sql);
    bind_with(&name, &args, span, &Columns::default(), java_checked).map(|t| t.expect(sql))
}

/// The value of a constant expression, as `CAST(x AS STRING)` gives it.
fn run(typed: TypedExpr) -> Result<Option<String>, EvalError> {
    let text = TypedExpr {
        kind: ExprKind::Cast(Box::new(typed)),
        data_type: STRING,
    };
    let array = eval::evaluate_rows(&text, &[], 1)?;
    let array = array.as_string::<i32>();
    Ok((!array.is_null(0)).then(|| array.value(0).to_owned()))
}

/// The value of the constant call `sql`, bound as if the Java results
/// were recorded.
fn value(sql: &str) -> Result<Option<String>, EvalError> {
    run(bound(sql, true).unwrap_or_else(|e| panic!("{sql}: {e}")))
}

#[test]
fn every_function_has_its_name() {
    let mut names: Vec<&str> = FUNCTIONS.iter().map(|f| f.name()).collect();
    for function in FUNCTIONS {
        assert_eq!(function.to_string(), function.name());
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), FUNCTIONS.len());
    assert_eq!(StringExtraFunction::StartsWith.name(), "STARTSWITH");
    assert_eq!(StringExtraFunction::EndsWith.name(), "ENDSWITH");
    assert_eq!(StringExtraFunction::InetNtoa.name(), "INET_NTOA");
}

#[test]
fn arity_says_how_many_arguments() {
    let message = |count, min, max| arity("F", count, min, max, span()).unwrap_err();
    assert_eq!(message(0, 1, 1).message(), "F takes 1 argument, not 0");
    assert_eq!(
        message(0, 1, usize::MAX).message(),
        "F takes at least 1 argument, not 0"
    );
    assert_eq!(
        message(1, 2, 3).message(),
        "F takes 2 or 3 arguments, not 1"
    );
    assert_eq!(
        message(1, 2, usize::MAX).message(),
        "F takes at least 2 arguments, not 1"
    );
    assert_eq!(message(1, 2, 3).kind(), ErrorKind::Invalid);
    assert!(arity("F", 2, 2, 3, span()).is_ok());
}

#[test]
fn printf_and_parse_url_wait_for_the_java_results() {
    for sql in ["PRINTF('%d', 1)", "PARSE_URL('http://a.com', 'HOST')"] {
        let error = bound(sql, false).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotSupported, "{sql}");
        assert!(error.message().contains("not recorded yet"), "{sql}");
        assert_eq!(bound(sql, true).unwrap().data_type, STRING, "{sql}");
    }
    assert_eq!(
        bound("PRINTF('%d', 1)", java::recorded()).is_ok(),
        java::recorded()
    );
}

#[test]
fn printf_formats_its_part_of_javas_language() {
    for (sql, expected) in [
        ("PRINTF('%d items', 5)", "5 items"),
        ("PRINTF('%5d|%-5d|', 42, 42)", "   42|42   |"),
        ("PRINTF('%05d', -42)", "-0042"),
        (
            "PRINTF('%+d % d %+05d %+d', 42, 42, 42, -1)",
            "+42  42 +0042 -1",
        ),
        (
            "PRINTF('%x %#x %#08x %-6x|', 255, 255, 255, 10)",
            "ff 0xff 0x0000ff a     |",
        ),
        ("PRINTF('%x', -1)", "ffffffff"),
        ("PRINTF('%x', CAST(-1 AS TINYINT))", "ff"),
        ("PRINTF('%x', CAST(-1 AS SMALLINT))", "ffff"),
        ("PRINTF('%x', CAST(-1 AS BIGINT))", "ffffffffffffffff"),
        (
            "PRINTF('%s|%5s|%-5s|', 'abc', 'abc', 'abc')",
            "abc|  abc|abc  |",
        ),
        (
            "PRINTF('%s %s %s', 12, TRUE, CAST(NULL AS STRING))",
            "12 true null",
        ),
        (
            "PRINTF('%6s|%-5d|', CAST(NULL AS STRING), CAST(NULL AS INT))",
            "  null|null |",
        ),
        ("PRINTF('100%% %s', 'a', 'extra')", "100% a"),
        (
            "PRINTF('%3s|', CAST('\u{1f600}' AS VARCHAR(2)))",
            " \u{1f600}|",
        ),
        ("PRINTF('no conversions')", "no conversions"),
    ] {
        assert_eq!(value(sql), Ok(Some(expected.to_owned())), "{sql}");
    }
    let error = value("PRINTF('%+d', CAST(NULL AS INT))").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(error.message().starts_with("PRINTF of NULL with %d"));
}

#[test]
fn printf_rejects_what_it_does_not_take() {
    let error = |sql: &str| {
        let error = bound(sql, true).unwrap_err();
        (error.kind(), error.message().to_owned())
    };
    assert_eq!(
        error("PRINTF()"),
        (
            ErrorKind::Invalid,
            "PRINTF takes at least 1 argument, not 0".to_owned()
        )
    );
    assert_eq!(
        error("PRINTF(1)"),
        (
            ErrorKind::Invalid,
            "argument 1 of PRINTF must be CHAR or VARCHAR, not INT".to_owned()
        )
    );
    for (sql, message) in [
        (
            "PRINTF(CAST(NULL AS STRING))",
            "PRINTF with a format that is not a string literal",
        ),
        (
            "PRINTF('%,d', 1)",
            "PRINTF with the format \"%,d\": the flag ','",
        ),
        ("PRINTF('%d', 'x')", "PRINTF with %d of a CHAR(1)"),
        (
            "PRINTF('%s', 1.5)",
            "PRINTF with an argument of type DECIMAL(2, 1)",
        ),
    ] {
        assert_eq!(
            error(sql),
            (ErrorKind::NotSupported, message.to_owned()),
            "{sql}"
        );
    }
    let (kind, message) = error("PRINTF('%d %d', 1)");
    assert_eq!(kind, ErrorKind::NotSupported);
    assert!(message.starts_with("PRINTF with 1 arguments for 2 conversions"));
}

#[test]
fn printf_reads_formats() {
    let spec = |conversion, flags, width| {
        Piece::Spec(Spec {
            conversion,
            flags,
            width,
        })
    };
    assert_eq!(
        printf::parse("a%%b"),
        Ok(vec![Piece::Text("a%b".to_owned())])
    );
    let left = Flags {
        left: true,
        ..Flags::default()
    };
    assert_eq!(
        printf::parse("x%-5sy%d"),
        Ok(vec![
            Piece::Text("x".to_owned()),
            spec(Conversion::String, left, 5),
            Piece::Text("y".to_owned()),
            spec(Conversion::Decimal, Flags::default(), 0),
        ])
    );
    let all = Flags {
        alternate: true,
        zero: true,
        ..Flags::default()
    };
    assert_eq!(
        printf::parse("%#010x"),
        Ok(vec![spec(Conversion::Hex, all, 10)])
    );
    for (format, why) in [
        ("%,d", "the flag ','"),
        ("%(d", "the flag '('"),
        ("%<s", "the flag '<'"),
        ("%--5d", "the flag '-' twice"),
        ("%99999d", "a width above 10000"),
        ("%99999999999999999999999d", "a width above 10000"),
        ("%5%", "a flag or a width with %%"),
        ("%-%", "a flag or a width with %%"),
        ("%.2s", "a precision"),
        ("%1$s", "an argument index"),
        ("%q", "the conversion 'q'"),
        ("abc%", "a % at the end"),
        ("%+s", "a flag that %s does not take"),
        ("%#d", "a flag that %d does not take"),
        ("% x", "a flag that %x does not take"),
        ("%-d", "the flag - or 0 without a width in %d"),
        ("%0x", "the flag - or 0 without a width in %x"),
        ("%-05d", "the flags - and 0 together"),
        ("%+ 5d", "the flags + and space together"),
    ] {
        assert_eq!(printf::parse(format), Err(why.to_owned()), "{format}");
    }
}

#[test]
fn printf_checks_the_arguments() {
    let pieces = |format| printf::parse(format).unwrap();
    assert!(
        printf::check(&pieces("%d %s"), &[SqlType::Int])
            .unwrap_err()
            .starts_with("with 1 arguments for 2 conversions")
    );
    assert_eq!(
        printf::check(&pieces("%s"), &[SqlType::Double]),
        Err("with an argument of type DOUBLE".to_owned())
    );
    assert_eq!(
        printf::check(&pieces("%x"), &[STRING]),
        Err("with %x of a STRING".to_owned())
    );
    assert_eq!(
        printf::check(
            &pieces("%s %d"),
            &[SqlType::Boolean, SqlType::TinyInt, SqlType::Char(3)]
        ),
        Ok(())
    );
    // A missing value prints as NULL, and a value of a type the
    // conversion does not take is not supported (binding rejects both).
    assert_eq!(
        printf::format(&pieces("%s"), &[], &[]),
        Ok("null".to_owned())
    );
    let error = printf::format(&pieces("%x"), &[STRING], &[Some(&string("a"))]).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert_eq!(error.message(), "PRINTF of a value that %x does not take");
}

#[test]
fn printf_format_errors_found_while_computing() {
    let column = TypedExpr {
        kind: ExprKind::Column(0),
        data_type: STRING,
    };
    let error = evaluate(
        StringExtraFunction::Printf,
        &[column],
        &[vec![Some(string("%d"))]],
        &[true],
    )
    .unwrap_err();
    assert_eq!(
        error.message(),
        "PRINTF with a format that is not a string literal"
    );
    let format = literal(Some(string("%q")), SqlType::Char(2));
    let error = evaluate(
        StringExtraFunction::Printf,
        &[format],
        &[vec![Some(string("%q"))]],
        &[true],
    )
    .unwrap_err();
    assert_eq!(
        error.message(),
        "PRINTF with the format \"%q\": the conversion 'q'"
    );
    let reverse = evaluate(
        StringExtraFunction::Reverse,
        &[literal(Some(string("ab")), STRING)],
        &[vec![Some(string("ab"))]],
        &[false],
    );
    assert_eq!(reverse, Ok(vec![None]));
}

#[test]
fn parse_url_returns_a_part() {
    for (sql, expected) in [
        ("PARSE_URL('http://a.com/p?k=v#r', 'QUERY', 'k')", Some("v")),
        ("PARSE_URL('http://a.com/p?k=v#r', 'QUERY')", Some("k=v")),
        ("PARSE_URL('http://a.com/p', 'FILE')", Some("/p")),
        ("PARSE_URL('http://a.com/p?q=1', 'FILE')", Some("/p?q=1")),
        ("PARSE_URL('http://a.com/p', 'REF')", None),
        ("PARSE_URL('http://a.com/p', 'host')", None),
        ("PARSE_URL('http://a.com/p?k=v', 'HOST', 'k')", None),
        ("PARSE_URL('http://a.com/p', 'QUERY', 'k')", None),
    ] {
        assert_eq!(value(sql), Ok(expected.map(str::to_owned)), "{sql}");
    }
    let error = value("PARSE_URL('not a url', 'HOST')").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(error.message().starts_with("PARSE_URL of \"not a url\""));
    let error = bound("PARSE_URL('x')", true).unwrap_err();
    assert_eq!(error.message(), "PARSE_URL takes 2 or 3 arguments, not 1");
    let error = bound("PARSE_URL('x', 1)", true).unwrap_err();
    assert_eq!(
        error.message(),
        "argument 2 of PARSE_URL must be CHAR or VARCHAR, not INT"
    );
}

#[test]
fn urls_of_the_plain_form_are_read() {
    let full = url::parse("https://u:p@h-1.example.com:8080/a/b?x=1&y#f").unwrap();
    assert_eq!(
        full,
        url::Url {
            protocol: "https",
            authority: "u:p@h-1.example.com:8080",
            userinfo: Some("u:p"),
            host: "h-1.example.com",
            path: "/a/b",
            query: Some("x=1&y"),
            reference: Some("f"),
        }
    );
    let bare = url::parse("http://a.com").unwrap();
    assert_eq!((bare.path, bare.query, bare.userinfo), ("", None, None));
    assert!(url::parse("http://a.com:65535/").is_some());
    for text in [
        "http://a b",
        "http://a.com/\u{e9}",
        "httpa.com",
        "ftp://a.com/",
        "HTTP://a.com/",
        "http://a.com?x=1",
        "http://a.com#x",
        "http://a%41.com/",
        "http://@a.com/",
        "http://a@b@c/",
        "http:///p",
        "http://a_b.com/",
        "http://a.com:/",
        "http://a.com:080/",
        "http://a.com:123456/",
        "http://a.com:8a/",
        "http://a.com:65536/",
        "http://a.com/p#",
        "http://a.com/p#a#b",
        "http://a.com/p#a?b",
        "http://a.com/p?",
        "http://a.com/p?a?b",
        "http://a.com/a/./b",
        "http://a.com/a/../b",
    ] {
        assert_eq!(url::parse(text), None, "{text}");
    }
}

#[test]
fn parse_url_parts_and_query_keys() {
    let part = |url: &str, part: &str, key: Option<&str>| url::parse_url(url, part, key).unwrap();
    let url = "http://u@a.com:81/p/q?a=1&b=2#r";
    for (name, expected) in [
        ("HOST", Some("a.com")),
        ("PATH", Some("/p/q")),
        ("QUERY", Some("a=1&b=2")),
        ("REF", Some("r")),
        ("PROTOCOL", Some("http")),
        ("FILE", Some("/p/q?a=1&b=2")),
        ("AUTHORITY", Some("u@a.com:81")),
        ("USERINFO", Some("u")),
        ("PORT", None),
    ] {
        assert_eq!(part(url, name, None), expected.map(str::to_owned), "{name}");
    }
    assert_eq!(part("http://a.com/p", "USERINFO", None), None);
    assert_eq!(part("bad", "PORT", None), None);
    assert_eq!(part("bad", "HOST", Some("k")), None);
    assert_eq!(part(url, "QUERY", Some("b")), Some("2".to_owned()));
    let key = |query: &str, key: &str| part(&format!("http://a.com/?{query}"), "QUERY", Some(key));
    assert_eq!(key("&b=2", "b"), Some("2".to_owned()));
    assert_eq!(key("b=1&b=2", "b"), Some("1".to_owned()));
    assert_eq!(key("ab=1", "b"), None);
    assert_eq!(key("b=&c=1", "b"), Some(String::new()));
    assert_eq!(key("a=1&", ""), None);
    assert_eq!(key("=x", ""), Some("x".to_owned()));
}

#[test]
fn url_encode_and_decode() {
    assert_eq!(url::encode("a b.-*_~\u{e9}"), "a+b.-*_%7E%C3%A9");
    assert_eq!(url::decode("%C3%A9+x%41"), Ok("\u{e9} xA".to_owned()));
    assert_eq!(url::decode("\u{e9}"), Ok("\u{e9}".to_owned()));
    for text in ["%4", "%zz", "%-1", "%\u{e9}"] {
        let error = url::decode(text).unwrap_err();
        assert!(
            error.message().starts_with("URL_DECODE of a % without"),
            "{text}"
        );
    }
    let error = url::decode("%e9").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(
        error
            .message()
            .starts_with("URL_DECODE of bytes that are not UTF-8")
    );
}

#[test]
fn is_decimal_reads_numbers_as_java_does() {
    for text in [
        "1",
        "-2.5",
        ".5",
        "1.",
        "1e3",
        "1.5E-3",
        "1.e+3",
        "+7",
        "99999999999999999999",
        "0",
        // Forms that only Double.parseDouble reads (string_is_quirks).
        " 1",
        "1 ",
        "\t1\n",
        "NaN",
        "-NaN",
        "-Infinity",
        "1d",
        "1.5F",
        "1e5f",
        ".5D",
        "0x1p3",
        "0X1P-3d",
        "0x.8p1",
        "0xA.p+1",
        "0xep3",
    ] {
        assert_eq!(is_decimal(text), Ok(true), "{text}");
    }
    for text in [
        "abc",
        ".",
        "-",
        "1e",
        "1.2.3",
        "e5",
        "1e+",
        "+-1",
        "1 2",
        "1_000",
        "1.5x",
        "dd",
        "a\u{1f600}",
        "",
        " ",
        "+",
        "d",
        "1dd",
        "1 d",
        "nan",
        "NaNd",
        "Infinityd",
        "0x10",
        "0X1",
        "0x",
        "0xp1",
        "0x.p1",
        "0x1p",
        "0x1p+",
        "0x1px",
        "0x1g",
        "0x1.2.3p1",
        "x1p1",
    ] {
        assert_eq!(is_decimal(text), Ok(false), "{text}");
    }
    let error = is_decimal("\u{663}").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
}

#[test]
fn kernels_outside_what_sql_reaches() {
    assert_eq!(text(None), "");
    assert_eq!(int(None), 0);
    assert_eq!(int(Some(&string("1"))), 0);
    assert_eq!(elt(SqlType::Int, &[]), Ok(None));
    let error = replace(&"a".repeat(4096), "a", &"b".repeat(8192)).unwrap_err();
    assert!(
        error
            .message()
            .starts_with("REPLACE with a result of 33554432 characters")
    );
    let too_long = i64::try_from(MAX_RESULT + 1).unwrap();
    let error = pad(StringExtraFunction::Rpad, "a", too_long, "x").unwrap_err();
    assert!(error.message().contains("past 16777216"));
    assert_eq!(split_index("", Some(&string("")), 0), Ok(None));
    assert_eq!(split_index("x", Some(&string("")), -1), Ok(None));
    let error = elt_type(
        &[
            literal(Some(Value::Integer(-1)), SqlType::Int),
            literal(Some(string("x")), SqlType::Char(1)),
        ],
        span(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotSupported);
}

/// `s` as the Java results write it: a backslash as `\\`, printable ASCII
/// as it is, and every other UTF-16 unit as `\uXXXX`.
fn escape(s: &str) -> String {
    s.encode_utf16()
        .map(|unit| match unit {
            0x5c => "\\\\".to_owned(),
            0x20..0x7f => char::from(u8::try_from(unit).unwrap()).to_string(),
            _ => format!("\\u{unit:04X}"),
        })
        .collect()
}

/// The text of a sample argument, read back.
fn unescape(text: &str) -> String {
    let mut units = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("\\\\") {
            units.push(0x5c);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("\\u") {
            units.push(u16::from_str_radix(&after[..4], 16).unwrap());
            rest = &after[4..];
        } else {
            units.extend(c.encode_utf16(&mut [0; 2]).iter());
            rest = &rest[c.len_utf8()..];
        }
    }
    String::from_utf16(&units).unwrap()
}

#[test]
fn escapes_read_back() {
    let text = "a\\\u{e9}\u{1f600} ~";
    assert_eq!(escape(text), "a\\\\\\u00E9\\uD83D\\uDE00 ~");
    assert_eq!(unescape(&escape(text)), text);
}

/// A sample argument as a literal: `s:text`, `i:1`, `null:i` and so on.
fn sample_value(field: &str) -> TypedExpr {
    let (tag, rest) = field.split_once(':').unwrap();
    let (letter, value) = if tag == "null" {
        (rest, None)
    } else {
        (tag, Some(rest))
    };
    let integer = |text: &str| Value::Integer(text.parse().unwrap());
    let (data_type, value) = match letter {
        "s" => (STRING, value.map(|v| Value::String(unescape(v)))),
        "i" => (SqlType::Int, value.map(integer)),
        "l" => (SqlType::BigInt, value.map(integer)),
        "t" => (SqlType::TinyInt, value.map(integer)),
        "h" => (SqlType::SmallInt, value.map(integer)),
        _ => (SqlType::Boolean, value.map(|v| Value::Boolean(v == "true"))),
    };
    literal(value, data_type)
}

/// racewater's result of the call `sample`, as the Java results write it;
/// `None` if racewater does not support the call.
fn racewater_result(sample: &str) -> Option<String> {
    let mut fields = sample.split('\t');
    let name = fields.next().unwrap();
    let function = FUNCTIONS.into_iter().find(|f| f.name() == name).unwrap();
    let args: Vec<TypedExpr> = fields.map(sample_value).collect();
    let data_type = match result_type(function, &args, span(), true) {
        Ok(data_type) => data_type,
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::NotSupported, "{sample}: {error}");
            return None;
        }
    };
    let typed = TypedExpr {
        kind: ExprKind::StringExtra { function, args },
        data_type,
    };
    match run(typed) {
        Ok(None) => Some("null".to_owned()),
        Ok(Some(v)) if data_type == SqlType::Boolean => Some(format!("b:{}", v.to_lowercase())),
        Ok(Some(v)) => Some(format!("s:{}", escape(&v))),
        Err(error) => {
            assert_eq!(
                error.kind(),
                EvalErrorKind::NotSupported,
                "{sample}: {error}"
            );
            None
        }
    }
}

/// Compares racewater's result of each call of `samples` with Java's in
/// `results`: the number of calls compared, which is 0 when `results` is
/// not recorded for `samples`.
fn compare(samples: &str, results: &str) -> Result<usize, String> {
    if !java::is_recorded(samples, results) {
        return Ok(0);
    }
    let mut compared = 0;
    for (sample, java) in java::data_lines(samples).zip(java::data_lines(results)) {
        let Some(ours) = racewater_result(sample) else {
            continue;
        };
        if ours != java {
            return Err(format!("{sample}: racewater gives {ours}, Java {java}"));
        }
        compared += 1;
    }
    Ok(compared)
}

#[test]
fn java_results_are_compared_with_racewater() {
    let mut results = String::from("# java: 17\n");
    for sample in java::data_lines(java::SAMPLES) {
        results.push_str(&racewater_result(sample).unwrap_or_else(|| "null".to_owned()));
        results.push('\n');
    }
    let compared = compare(java::SAMPLES, &results).unwrap();
    assert!(compared >= 100, "compared only {compared}");
    let wrong = results.replacen("s:5 items", "s:5 things", 1);
    assert!(
        compare(java::SAMPLES, &wrong)
            .unwrap_err()
            .contains("Java s:5 things")
    );
    assert_eq!(compare(java::SAMPLES, "# java: 17\nnull\n"), Ok(0));
}

#[test]
fn the_committed_java_results_are_read() {
    // A placeholder until CI records the file; once it is recorded, each
    // result racewater supports must be Java's.
    let compared = compare(java::SAMPLES, java::JAVA17).unwrap();
    assert_eq!(compared > 0, java::recorded());
}

#[test]
fn every_ascii_is_decimal_sample_has_a_racewater_result() {
    // racewater takes all ASCII text, so `compare` checks each of these
    // samples against Java once the results are recorded.
    let mut checked = 0;
    for sample in java::data_lines(java::SAMPLES) {
        if let Some(text) = sample.strip_prefix("IS_DECIMAL\ts:")
            && unescape(text).is_ascii()
        {
            assert!(racewater_result(sample).is_some(), "{sample}");
            checked += 1;
        }
    }
    assert!(checked >= 90, "checked only {checked}");
}

#[test]
fn recorded_means_one_result_for_each_call() {
    assert!(!java::is_recorded("A\nB\n", "# Not recorded yet.\n"));
    assert!(!java::is_recorded("A\nB\n", "# java: 17\nnull\n"));
    assert!(java::is_recorded(
        "# c\nA\n\nB\n",
        "# java: 17\nnull\ns:x\n"
    ));
    assert_eq!(java::data_lines("# c\n\nA\n").collect::<Vec<_>>(), ["A"]);
}
