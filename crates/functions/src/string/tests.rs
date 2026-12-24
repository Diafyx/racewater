//! Unit tests of the string helpers, the case table and the kernels. The
//! SQL-level tests are in `tests/strings.rs`.

use std::fmt::Write;

use racewater_sql::ast::{Expr, TrimSide};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{ErrorKind, Location, Span};

use super::case::{self, Case, CaseTable};
use super::helpers::{
    STRING, byte_offset, char_count, char_substring, character, from_utf16, index_of, int_argument,
    integer, is_character, length, sum_type, to_varying, utf16_units,
};
use super::{
    Characters, StringFunction, arity, as_int, as_text, bind_syntax, compute, concat_ws_nullable,
    evaluate, initcap, left, locate, overlay, overlay_text, right, substring_sql, trim, trim_set,
};
use crate::EvalErrorKind;
use crate::expr::{Columns, Value};

fn span() -> Span {
    Span::new(Location::new(1, 1), Location::new(1, 4))
}

fn string(s: &str) -> Value {
    Value::String(s.to_owned())
}

#[test]
fn character_and_integer_arguments() {
    assert!(is_character(SqlType::Char(1)));
    assert!(is_character(STRING));
    assert!(!is_character(SqlType::Int));
    assert!(character("UPPER", 1, SqlType::Varchar(3), span()).is_ok());
    let error = character("UPPER", 2, SqlType::Boolean, span()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    assert_eq!(
        error.message(),
        "argument 2 of UPPER must be CHAR or VARCHAR, not BOOLEAN"
    );
    for t in [SqlType::TinyInt, SqlType::SmallInt, SqlType::Int] {
        assert!(int_argument("LEFT", 2, t, false, span()).is_ok());
    }
    let kind = |t, unchecked| {
        int_argument("SUBSTRING", 2, t, unchecked, span())
            .unwrap_err()
            .kind()
    };
    assert_eq!(kind(SqlType::BigInt, false), ErrorKind::NotSupported);
    assert_eq!(kind(SqlType::Double, true), ErrorKind::NotSupported);
    assert_eq!(kind(SqlType::Float, true), ErrorKind::NotSupported);
    let decimal = SqlType::Decimal {
        precision: 3,
        scale: 0,
    };
    assert_eq!(kind(decimal, true), ErrorKind::NotSupported);
    assert_eq!(kind(decimal, false), ErrorKind::Invalid);
    assert_eq!(kind(SqlType::Boolean, true), ErrorKind::Invalid);
    assert!(integer("OVERLAY", 3, SqlType::BigInt, span()).is_ok());
    assert_eq!(
        integer("OVERLAY", 3, SqlType::Double, span())
            .unwrap_err()
            .message(),
        "argument 3 of OVERLAY must be an integer, not DOUBLE"
    );
}

#[test]
fn result_type_helpers_follow_calcite() {
    assert_eq!(length(SqlType::Char(4)), 4);
    assert_eq!(length(SqlType::Int), 0);
    assert_eq!(to_varying(SqlType::Char(4)), SqlType::Varchar(4));
    assert_eq!(to_varying(SqlType::Varchar(4)), SqlType::Varchar(4));
    let sum = |a, b| sum_type(a, b, span());
    assert_eq!(
        sum(SqlType::Char(2), SqlType::Char(3)),
        Ok(SqlType::Char(5))
    );
    assert_eq!(
        sum(SqlType::Char(2), SqlType::Varchar(3)),
        Ok(SqlType::Varchar(5))
    );
    assert_eq!(
        sum(SqlType::Varchar(2), SqlType::Char(3)),
        Ok(SqlType::Varchar(5))
    );
    assert_eq!(sum(STRING, SqlType::Char(1)), Ok(STRING));
    assert_eq!(sum(SqlType::Char(1), STRING), Ok(STRING));
    assert_eq!(
        sum(SqlType::Char(MAX_LENGTH - 1), SqlType::Char(1)),
        Ok(SqlType::Char(MAX_LENGTH))
    );
    let error = sum(SqlType::Char(MAX_LENGTH), SqlType::Char(1)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotSupported);
}

#[test]
fn positions_count_code_points() {
    let s = "a\u{1f600}b";
    assert_eq!(char_count(s), 3);
    assert_eq!(char_count(""), 0);
    assert_eq!(byte_offset(s, 2), 5);
    assert_eq!(byte_offset(s, 9), s.len());
    assert_eq!(char_substring(s, 1, 2), "\u{1f600}");
    assert_eq!(char_substring(s, 1, 9), "\u{1f600}b");
    assert_eq!(char_substring(s, 2, 2), "");
    assert_eq!(char_substring(s, 5, 9), "");
    assert_eq!(index_of(s, "b", 0), Some(2));
    assert_eq!(index_of(s, "b", -5), Some(2));
    assert_eq!(index_of(s, "b", 3), None);
    assert_eq!(index_of(s, "a", 1), None);
    assert_eq!(index_of(s, "", 9), Some(0));
    assert_eq!(index_of("abab", "ab", 1), Some(2));
}

#[test]
fn utf16_units_and_halves() {
    let units = utf16_units("a\u{1f600}");
    assert_eq!(units.len(), 3);
    assert_eq!(from_utf16(&units, "OVERLAY"), Ok("a\u{1f600}".to_owned()));
    let error = from_utf16(&units[..2], "OVERLAY").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(error.message().starts_with("OVERLAY cuts a character"));
}

/// The text Java prints for the ASCII letters, then `extra`.
fn java_text(extra: &str) -> String {
    let mut text = String::from("# locale: en-US\n");
    for c in ('A'..='Z').chain('a'..='z') {
        let (upper, lower) = (c.to_ascii_uppercase(), c.to_ascii_lowercase());
        writeln!(
            text,
            "{:04X} {:04X} {:04X}",
            u32::from(c),
            u32::from(upper),
            u32::from(lower)
        )
        .unwrap();
    }
    text + extra
}

#[test]
fn case_table_reads_what_java_prints() {
    assert_eq!(CaseTable::parse("# Not recorded yet.\n"), Ok(None));
    assert_eq!(CaseTable::parse(""), Ok(None));
    let table = CaseTable::parse(&java_text(
        "00DF 0053.0053 00DF\n00E9 00C9 00E9\n0130 0130 0069.0307\n",
    ))
    .unwrap()
    .unwrap();
    let convert = |s: &str, case| case::convert_with(Ok(Some(&table)), s, case);
    assert_eq!(
        convert("Stra\u{df}e", Case::Upper),
        Ok("STRASSE".to_owned())
    );
    assert_eq!(
        convert("\u{e9}t\u{e9}", Case::Upper),
        Ok("\u{c9}T\u{c9}".to_owned())
    );
    assert_eq!(convert("\u{130}X", Case::Lower), Ok("i\u{307}x".to_owned()));
    // A character Java leaves as it is.
    assert_eq!(
        convert("\u{1f600}a", Case::Upper),
        Ok("\u{1f600}A".to_owned())
    );
    // A capital sigma alone is not final; the table maps no Greek letter
    // here, so the others stay.
    assert_eq!(convert("\u{3a3}", Case::Lower), Ok("\u{3c3}".to_owned()));
    assert_eq!(
        convert("\u{39f}\u{3a3}", Case::Lower),
        Ok("\u{39f}\u{3c2}".to_owned())
    );
    assert_eq!(convert("\u{3a3}", Case::Upper), Ok("\u{3a3}".to_owned()));
    let error = convert("\u{39f}\u{3a3}-", Case::Lower).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(
        error
            .message()
            .starts_with("LOWER of a capital sigma next to a character")
    );
}

#[test]
fn lower_sigma_follows_the_final_sigma_rule() {
    // compat/cases/string_lower_sigma, with the recorded table.
    let lower = |s: &str| case::convert(s, Case::Lower);
    for (s, expected) in [
        (
            "\u{39f}\u{394}\u{39f}\u{3a3}1",
            "\u{3bf}\u{3b4}\u{3bf}\u{3c2}1",
        ),
        (
            "\u{39f}\u{394}\u{39f}\u{3a3} \u{391}1",
            "\u{3bf}\u{3b4}\u{3bf}\u{3c2} \u{3b1}1",
        ),
        ("\u{3a3}\u{391}1", "\u{3c3}\u{3b1}1"),
        ("\u{3a3}1", "\u{3c3}1"),
        // What the rule settles without a recording.
        ("\u{39f}\u{3a3}", "\u{3bf}\u{3c2}"),
        ("\u{39f}\u{3a3}\u{391}", "\u{3bf}\u{3c3}\u{3b1}"),
        ("A\u{3a3}\u{3a3}", "a\u{3c3}\u{3c2}"),
        ("1\u{3a3}-", "1\u{3c3}-"),
        ("-\u{3a3}b", "-\u{3c3}b"),
    ] {
        assert_eq!(lower(s), Ok(expected.to_owned()), "{s}");
    }
    for s in [
        "-\u{3a3}",
        "\u{e9}\u{3a3}1",
        "a\u{3a3}'s",
        "\u{3ac}\u{3a3}\u{301}",
    ] {
        assert_eq!(
            lower(s).unwrap_err().kind(),
            EvalErrorKind::NotSupported,
            "{s}"
        );
    }
    // Each Greek letter that counts as cased.
    for c in [
        '\u{386}', '\u{38a}', '\u{38c}', '\u{390}', '\u{3a1}', '\u{3ce}',
    ] {
        let s = format!("{c}\u{3a3}");
        assert!(lower(&s).unwrap().ends_with('\u{3c2}'), "{s}");
    }
}

#[test]
fn case_table_rejects_what_it_cannot_trust() {
    let error = |extra: &str| CaseTable::parse(&java_text(extra)).unwrap_err();
    assert_eq!(
        error("00DF 0053\n"),
        "java17.txt line 54: cannot read `00DF 0053`"
    );
    assert_eq!(
        error("00XY 0053 00DF\n"),
        "java17.txt line 54: cannot read `00XY 0053 00DF`"
    );
    assert_eq!(
        error("00DF 0053.ZZ 00DF\n"),
        "java17.txt line 54: cannot read `00DF 0053.ZZ 00DF`"
    );
    assert_eq!(
        error("0041.0042 0041 0061\n"),
        "java17.txt line 54: cannot read `0041.0042 0041 0061`"
    );
    assert_eq!(
        error("0040 0040 0040\n"),
        "java17.txt line 54: the code points are not in order"
    );
    let turkish = java_text("").replace("en-US", "tr-TR");
    assert!(
        CaseTable::parse(&turkish)
            .unwrap_err()
            .contains("the locale tr-TR")
    );
    let no_a = java_text("").replace("0041 0041 0061\n", "");
    assert_eq!(
        CaseTable::parse(&no_a).unwrap_err(),
        "java17.txt: Java's LOWER of 'A' is not racewater's"
    );
    let dotless = java_text("").replace("0069 0049 0069", "0069 0130 0069");
    assert_eq!(
        CaseTable::parse(&dotless).unwrap_err(),
        "java17.txt: Java's UPPER of 'i' is not racewater's"
    );
}

#[test]
fn case_needs_the_table_outside_ascii() {
    for case in [Case::Upper, Case::Lower] {
        assert_eq!(
            case::convert_with(Ok(None), "Ab 1", case).unwrap(),
            if case == Case::Upper { "AB 1" } else { "ab 1" }
        );
        let error = case::convert_with(Ok(None), "\u{e9}", case).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::NotSupported);
        assert!(error.message().contains("not recorded yet"));
        let error = case::convert_with(Err("broken"), "\u{e9}", case).unwrap_err();
        assert!(error.message().ends_with("outside ASCII: broken"));
    }
}

#[test]
fn the_committed_java_results_are_read() {
    // Recorded by the java-strings CI job (compat/cases/string_case_unicode
    // shows the same results from Flink).
    let table = case::recorded().unwrap();
    assert_eq!(CaseTable::parse(case::JAVA17).unwrap().as_ref(), table);
    assert!(table.is_some());
    assert_eq!(
        case::convert("stra\u{df}e \u{e9}a\u{1f600}\u{f1}", Case::Upper),
        Ok("STRASSE \u{c9}A\u{1f600}\u{d1}".to_owned())
    );
    assert_eq!(
        case::convert("\u{c9}\u{c0}\u{d1} \u{130}X", Case::Lower),
        Ok("\u{e9}\u{e0}\u{f1} i\u{307}x".to_owned())
    );
}

#[test]
fn every_function_has_its_name() {
    let names = [
        (StringFunction::ConcatOperator, "||"),
        (StringFunction::Concat, "CONCAT"),
        (StringFunction::ConcatWs, "CONCAT_WS"),
        (StringFunction::CharLength, "CHAR_LENGTH"),
        (StringFunction::CharacterLength, "CHARACTER_LENGTH"),
        (StringFunction::Upper, "UPPER"),
        (StringFunction::Lower, "LOWER"),
        (StringFunction::Initcap, "INITCAP"),
        (StringFunction::Substring, "SUBSTRING"),
        (StringFunction::Substr, "SUBSTR"),
        (StringFunction::Left, "LEFT"),
        (StringFunction::Right, "RIGHT"),
        (StringFunction::Position, "POSITION"),
        (StringFunction::Locate, "LOCATE"),
        (StringFunction::Instr, "INSTR"),
        (StringFunction::Trim(TrimSide::Leading), "TRIM"),
        (StringFunction::Ltrim, "LTRIM"),
        (StringFunction::Rtrim, "RTRIM"),
        (StringFunction::Btrim, "BTRIM"),
        (StringFunction::Overlay, "OVERLAY"),
    ];
    for (function, name) in names {
        assert_eq!(function.to_string(), name);
    }
}

#[test]
fn arity_messages() {
    let message = |min, max, count| {
        arity(StringFunction::Concat, count, min, max, span())
            .unwrap_err()
            .message()
            .to_owned()
    };
    assert_eq!(
        message(1, usize::MAX, 0),
        "CONCAT takes at least 1 argument, not 0"
    );
    assert_eq!(message(1, 1, 2), "CONCAT takes 1 argument, not 2");
    assert_eq!(message(2, 2, 1), "CONCAT takes 2 arguments, not 1");
    assert_eq!(message(1, 2, 3), "CONCAT takes 1 or 2 arguments, not 3");
    assert_eq!(message(2, 3, 4), "CONCAT takes 2 or 3 arguments, not 4");
    assert!(arity(StringFunction::Concat, 3, 2, 3, span()).is_ok());
}

// Binding never gives these operands; the code still answers.
#[test]
fn operands_binding_never_gives() {
    assert_eq!(as_text(&Value::Integer(1)), "");
    assert_eq!(as_int(&string("1")), 0);
    let error = bind_syntax(
        &Expr::Column(racewater_sql::ast::ObjectName {
            parts: Vec::new(),
            span: span(),
        }),
        &Columns::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotSupported);
    // CONCAT_WS of arguments that are all there.
    let (sep, a, b) = (string("-"), string("a"), string("b"));
    assert_eq!(
        compute(StringFunction::ConcatWs, &[&sep, &a, &b], Characters::Text),
        Ok(Some(string("a-b")))
    );
}

#[test]
fn rows_that_are_not_active_are_not_computed() {
    let values = vec![vec![Some(string("a")), Some(string("b"))]];
    assert_eq!(
        evaluate(StringFunction::Upper, &[], &values, &[false, true]),
        Ok(vec![None, Some(string("B"))])
    );
}

#[test]
fn concat_ws_leaves_out_nulls() {
    let (sep, a) = (string("-"), string("a"));
    assert_eq!(concat_ws_nullable(&[None, Some(&a)]), None);
    assert_eq!(
        concat_ws_nullable(&[Some(&sep), None, Some(&a), None, Some(&a)]),
        Some("a-a".to_owned())
    );
    assert_eq!(concat_ws_nullable(&[Some(&sep), None]), Some(String::new()));
    assert_eq!(concat_ws_nullable(&[Some(&sep)]), Some(String::new()));
}

#[test]
fn initcap_changes_ascii_words_only() {
    assert_eq!(initcap("hello wORLD"), "Hello World");
    assert_eq!(initcap("1aB a-b_c"), "1ab A-B_C");
    assert_eq!(initcap("\u{e9}a \u{1f600}b"), "\u{e9}A \u{1f600}B");
    assert_eq!(initcap(""), "");
}

#[test]
fn substring_sql_is_flinks() {
    let s = "a\u{1f600}cde";
    let sub = |pos, length| substring_sql(s, pos, length);
    assert_eq!(sub(2, 2), Some("\u{1f600}c".to_owned()));
    assert_eq!(sub(2, 100), Some("\u{1f600}cde".to_owned()));
    assert_eq!(sub(5, 1), Some("e".to_owned()));
    assert_eq!(sub(6, 1), Some(String::new()));
    assert_eq!(sub(1, 0), Some(String::new()));
    assert_eq!(sub(1, -1), None);
    // Positions 0 and below, as compat/cases/string_substring_quirks shows.
    assert_eq!(sub(0, 2), Some("a\u{1f600}".to_owned()));
    assert_eq!(sub(-2, 5), Some("de".to_owned()));
    assert_eq!(sub(-5, 1), Some("a".to_owned()));
    assert_eq!(sub(-6, 1), Some(String::new()));
    assert_eq!(substring_sql("", 1, 1), Some(String::new()));
}

#[test]
fn substring_of_a_negative_length_is_null() {
    let (s, one, minus) = (string("abc"), Value::Integer(1), Value::Integer(-1));
    let substring = |values: &[&Value]| compute(StringFunction::Substr, values, Characters::Text);
    assert_eq!(substring(&[&s, &minus]), Ok(Some(string("c"))));
    assert_eq!(substring(&[&s, &one, &minus]), Ok(None));
    assert_eq!(substring(&[&s, &minus, &one]), Ok(Some(string("c"))));
}

#[test]
fn left_and_right() {
    assert_eq!(left("abc", 2), "ab");
    assert_eq!(left("abc", 9), "abc");
    assert_eq!(left("abc", 0), "");
    assert_eq!(left("abc", -1), "");
    assert_eq!(right("a\u{1f600}c", 2), "\u{1f600}c");
    assert_eq!(right("abc", 3), "abc");
    assert_eq!(right("abc", 9), "abc");
    assert_eq!(right("abc", 0), "");
    assert_eq!(right("abc", -1), "");
}

#[test]
fn locate_from_any_position() {
    assert_eq!(locate("b", "abab", 3), Ok(Value::Integer(4)));
    assert_eq!(locate("b", "abab", 9), Ok(Value::Integer(0)));
    assert_eq!(locate("", "abab", 1), Ok(Value::Integer(1)));
    // compat/cases/string_locate_quirks.
    assert_eq!(locate("b", "abab", 0), Ok(Value::Integer(2)));
    assert_eq!(locate("b", "abab", -3), Ok(Value::Integer(2)));
    assert_eq!(locate("", "abab", 2), Ok(Value::Integer(1)));
    assert_eq!(locate("", "a", 3), Ok(Value::Integer(1)));
    let min = i64::from(i32::MIN);
    assert_eq!(locate("b", "abab", min + 1), Ok(Value::Integer(2)));
    let error = locate("b", "abab", min).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(
        error
            .message()
            .starts_with("LOCATE from position -2147483648: Flink's Java int wraps")
    );
}

#[test]
fn trim_removes_a_set_of_code_points() {
    let s = "xy\u{1f600} a yx";
    assert_eq!(trim(s, Some("yx"), TrimSide::Both), "\u{1f600} a ");
    assert_eq!(trim(s, Some("x\u{1f600}y"), TrimSide::Leading), " a yx");
    assert_eq!(trim(s, Some("x"), TrimSide::Trailing), "xy\u{1f600} a y");
    assert_eq!(trim(" \t a \t ", None, TrimSide::Both), "\t a \t");
    assert_eq!(trim("   ", None, TrimSide::Leading), "");
}

#[test]
fn trim_set_follows_how_flink_holds_the_characters() {
    let f = StringFunction::Ltrim;
    assert_eq!(trim_set(f, None, Characters::Text), Ok(None));
    assert_eq!(trim_set(f, Some(" x"), Characters::Text), Ok(Some(" x")));
    assert_eq!(trim_set(f, Some(""), Characters::Text), Ok(Some("")));
    assert_eq!(trim_set(f, Some(" x"), Characters::Bytes), Ok(None));
    assert_eq!(trim_set(f, Some("x "), Characters::Bytes), Ok(Some("x ")));
    let error = trim_set(f, Some(""), Characters::Bytes).unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(
        error
            .message()
            .starts_with("LTRIM with characters that are an empty CONCAT result")
    );
}

#[test]
fn overlay_counts_utf16_units() {
    assert_eq!(overlay("abcdef", "XY", 2, None), Ok("aXYdef".to_owned()));
    assert_eq!(overlay("abcdef", "X", 2, Some(3)), Ok("aXef".to_owned()));
    assert_eq!(overlay("abcdef", "X", 5, Some(2)), Ok("abcdX".to_owned()));
    assert_eq!(overlay("abcdef", "X", 6, Some(5)), Ok("abcdeX".to_owned()));
    assert_eq!(overlay("abcdef", "X", 1, None), Ok("Xbcdef".to_owned()));
    // The emoji is two units: positions 2 and 3.
    assert_eq!(
        overlay("a\u{1f600}b", "X", 2, Some(2)),
        Ok("aXb".to_owned())
    );
    assert_eq!(
        overlay("a\u{1f600}b", "X", 4, None),
        Ok("a\u{1f600}X".to_owned())
    );
}

#[test]
fn overlay_quirks_are_flinks() {
    // compat/cases/string_overlay_quirks: a start outside the string, a
    // length of 0 or below, and a start inside the emoji.
    let s = "a\u{1f600}b";
    assert_eq!(overlay(s, "X", 0, None), Ok(s.to_owned()));
    assert_eq!(overlay(s, "X", -3, Some(1)), Ok(s.to_owned()));
    assert_eq!(overlay(s, "X", 5, None), Ok(s.to_owned()));
    assert_eq!(overlay("", "X", 1, None), Ok(String::new()));
    assert_eq!(overlay("abcdef", "X", 2, Some(0)), Ok("aX".to_owned()));
    assert_eq!(overlay("abcdef", "X", 2, Some(-1)), Ok("aX".to_owned()));
    assert_eq!(
        overlay("abcdef", "X", 2, Some(i64::from(i32::MIN))),
        Ok("aX".to_owned())
    );
    assert_eq!(overlay("abc", "", 2, None), Ok("a".to_owned()));
    assert_eq!(overlay(s, "X", 3, None), Ok("a?Xb".to_owned()));
    // Two halves of the same emoji meet again.
    assert_eq!(
        overlay("\u{1f600}\u{1f600}", "", 2, Some(2)),
        Ok("\u{1f600}".to_owned())
    );
    let error = |start, length| overlay(s, "X", start, length).unwrap_err();
    let second_half = error(2, Some(1));
    assert_eq!(second_half.kind(), EvalErrorKind::NotSupported);
    assert!(
        second_half
            .message()
            .starts_with("OVERLAY cuts a character")
    );
    assert!(
        error(1, Some(i64::from(i32::MAX) + 1))
            .message()
            .starts_with("OVERLAY of length 2147483648: Flink casts it to a Java int")
    );
    assert!(
        error(1, Some(i64::from(i32::MIN) - 1))
            .message()
            .starts_with("OVERLAY of length -2147483649")
    );
    assert!(
        error(2, Some(i64::from(i32::MAX)))
            .message()
            .ends_with("past what Flink's Java int holds")
    );
}

#[test]
fn overlay_text_keeps_whole_characters() {
    assert_eq!(overlay_text(&[0x61, 0xd83d]), Ok("a?".to_owned()));
    assert_eq!(
        overlay_text(&[0xd83d, 0xd83d, 0xde00]),
        Ok("?\u{1f600}".to_owned())
    );
    assert_eq!(
        overlay_text(&[0x61, 0xde00]).unwrap_err().kind(),
        EvalErrorKind::NotSupported
    );
}
