//! Unit tests of the Java pattern translation, the `LIKE` and `SIMILAR TO`
//! patterns, the kernels, and the check against Java's own results
//! (`probes.txt` and `java17-regex.txt`). The SQL-level tests are in
//! `tests/patterns.rs`.

use std::fmt::Write as _;

use regex::Regex;

use racewater_sql::ast::Expr;
use racewater_sql::{ErrorKind, Location, Span};

use super::java::{Rejected, translate};
use super::sql::{escape_char, like_rejected_while_planning, like_to_java, similar_to_java};
use super::{
    JavaRegex, PatternFunction, PatternMatcher, State, as_int, as_text, bind_syntax, compile,
    java_finds, replace,
};
use crate::EvalErrorKind;
use crate::expr::{Columns, Value};

/// What the Java of the pinned Flink image gives for each probe, written
/// by the `java-strings` CI job.
const JAVA17: &str = include_str!("java17-regex.txt");

/// The probes, which `compat/flink/RegexResults.java` runs.
const PROBES: &str = include_str!("probes.txt");

fn span() -> Span {
    Span::new(Location::new(1, 1), Location::new(1, 4))
}

fn rust(java: &str) -> String {
    translate(java)
        .unwrap_or_else(|e| panic!("{java}: {e:?}"))
        .rust
}

fn invalid(java: &str) -> String {
    match translate(java) {
        Err(Rejected::Invalid(message)) => message,
        other => panic!("{java}: {other:?}"),
    }
}

fn not_supported(java: &str) -> String {
    match translate(java) {
        Err(Rejected::NotSupported(message)) => message,
        other => panic!("{java}: {other:?}"),
    }
}

/// Each match of the Java pattern `java` in `s`, found as Java finds them.
fn finds(java: &str, s: &str) -> Vec<String> {
    let regex = Regex::new(&rust(java)).unwrap();
    java_finds(&regex, s)
        .map(|(start, end)| s[start..end].to_owned())
        .collect()
}

/// Whether the Java pattern `java` matches all of `s`.
fn matches(java: &str, s: &str) -> bool {
    Regex::new(&format!("\\A(?:{})\\z", rust(java)))
        .unwrap()
        .is_match(s)
}

#[test]
fn characters_and_escapes_translate_to_themselves() {
    assert_eq!(rust("aZ9"), "aZ9");
    assert_eq!(rust("a.b"), "a[^\\x{A}\\x{D}\\x{85}\\x{2028}\\x{2029}]b");
    assert_eq!(rust("-]}"), "\\x{2D}\\x{5D}\\x{7D}");
    assert!(matches("\\t\\n\\r\\f\\a\\e", "\t\n\r\u{c}\u{7}\u{1b}"));
    assert!(matches("\\x41\\x{1F600}\\u00e9", "A\u{1f600}\u{e9}"));
    assert!(matches("\\.\\\\\\$\\{", ".\\${"));
    // Octal: one digit, two, three when the first is at most 3, and two
    // when it is more.
    assert!(matches("\\07", "\u{7}"));
    assert!(matches("\\012", "\n"));
    assert!(matches("\\0101", "A"));
    assert!(matches("\\0400", " 0"));
    assert!(matches("\\Qa.b\\E.", "a.bc"));
    assert!(matches("\\Qa\\b", "a\\b"));
    assert!(matches("x\\Q\\E", "x"));
    assert!(matches("\u{e9}", "\u{e9}"));
}

#[test]
fn classes_are_javas_ascii_sets() {
    assert!(matches("\\d\\D\\w\\W\\s\\S", "1a_ \t!"));
    assert!(!matches("\\d", "\u{661}"));
    assert!(!matches("\\w", "\u{e9}"));
    assert!(!matches("\\s", "\u{a0}"));
    assert!(matches("\\s+", " \t\n\u{b}\u{c}\r"));
    assert!(matches("\\h\\h\\H", "\u{a0}\u{3000}a"));
    assert!(matches("\\v\\v\\V", "\u{85}\u{2028}a"));
    assert!(matches("\\p{Alpha}\\P{Alpha}", "a1"));
    assert!(!matches("\\p{Alpha}", "\u{e9}"));
    assert!(matches("\\p{Punct}+", "!/:@[`{~"));
    for (name, inside, outside) in [
        ("Lower", 'a', 'A'),
        ("Upper", 'A', 'a'),
        ("ASCII", '\u{7f}', '\u{80}'),
        ("Digit", '0', 'a'),
        ("Alnum", 'Z', '_'),
        ("Graph", '~', ' '),
        ("Print", ' ', '\t'),
        ("Blank", '\t', '\n'),
        ("Cntrl", '\u{7f}', ' '),
        ("XDigit", 'f', 'g'),
        ("Space", '\u{b}', '\u{a0}'),
    ] {
        let class = format!("\\p{{{name}}}");
        assert!(matches(&class, &inside.to_string()), "{name}");
        assert!(!matches(&class, &outside.to_string()), "{name}");
    }
}

#[test]
fn the_dot_stops_at_javas_line_terminators() {
    for terminator in ["\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"] {
        assert!(!matches(".", terminator), "{terminator:?}");
        assert!(matches("(?s:.)", terminator), "{terminator:?}");
        assert!(matches("(?s).", terminator), "{terminator:?}");
    }
    assert!(matches(".", "\u{b}"));
    assert!(matches("(?s:a(?-s:.))", "ab"));
    assert!(!matches("(?s:a(?-s:.))", "a\n"));
    // The flags of a group end with it.
    assert!(!matches("(?s:a).", "a\n"));
}

#[test]
fn class_syntax() {
    assert!(matches("[a-c]+", "abc"));
    assert!(matches("[^a-c]", "\n"));
    assert!(matches("[-a][a-][^-]", "--b"));
    assert!(matches("[\\d_]+", "1_"));
    assert!(matches("[^\\d]", "a"));
    assert!(matches("[\\D]", "a"));
    assert!(matches("[^\\p{Alpha}]", "1"));
    assert!(matches("[\\x41-\\x43]+", "ABC"));
    assert!(matches("[a-\\x{63}]+", "abc"));
    assert!(matches("[.$^&]+", ".$^&"));
    assert!(matches("[\\]\\[\\\\]+", "][\\"));
    assert_eq!(rust("[a-c]"), "[a-c]");
    assert_eq!(rust("[^\\d]"), "[^[0-9]]");
}

#[test]
fn groups_quantifiers_and_anchors() {
    assert_eq!(finds("a*", "baaab"), ["", "aaa", "", ""]);
    assert_eq!(finds("", "ab"), ["", "", ""]);
    assert_eq!(finds("a|b|", "cab"), ["", "a", "b", ""]);
    assert_eq!(finds("<.+?>", "<a><b>"), ["<a>", "<b>"]);
    assert_eq!(finds("a{2}", "aaaaa"), ["aa", "aa"]);
    assert_eq!(finds("a{2,}", "aaaaa"), ["aaaaa"]);
    assert_eq!(finds("a{2,3}?", "aaaaa"), ["aa", "aa"]);
    assert_eq!(finds("a??", "a"), ["", ""]);
    assert_eq!(finds("a+?", "aa"), ["a", "a"]);
    assert_eq!(finds("^a", "aa"), ["a"]);
    assert_eq!(finds("a$", "aa"), ["a"]);
    assert_eq!(finds("\\Aa|a\\z|b\\Z", "aab"), ["a", "b"]);
    assert_eq!(finds("\\ba\\w*", "an apple, a"), ["an", "apple", "a"]);
    assert_eq!(finds("\\Ba", "aaa"), ["a", "a"]);
    assert_eq!(rust("a{2}b{2,}c{2,3}"), "a{2,2}b{2,}c{2,3}");
    assert_eq!(rust("(?:a)(?<x>b)(c)"), "(?:a)(b)(c)");
    let translated = translate("(a)(?:(b)c)+(d)*?$\\b").unwrap();
    assert_eq!(translated.repeated, [false, true, true]);
    assert!(translated.end_anchor);
    assert!(translated.word_boundary);
    let plain = translate("(a)?").unwrap();
    assert_eq!(plain.repeated, [false]);
    assert!(!plain.end_anchor);
    assert!(!plain.word_boundary);
    assert!(translate("a\\Z").unwrap().end_anchor);
    assert!(translate("\\B").unwrap().word_boundary);
    // A repetition of at most one, or none, is not a repeated part.
    assert_eq!(
        translate("(a?){0}(b*){0,1}").unwrap().repeated,
        [false, false]
    );
}

#[test]
fn what_java_rejects_is_invalid() {
    for java in ["(", "(a", "(?:a", "(?s:a"] {
        assert_eq!(invalid(java), "an unclosed group", "{java}");
    }
    for java in [")", "a)", "(a))"] {
        assert_eq!(invalid(java), "an unmatched closing ')'", "{java}");
    }
    for java in ["[", "[a", "[^", "[a-", "[\\d"] {
        assert_eq!(invalid(java), "an unclosed character class", "{java}");
    }
    assert_eq!(
        invalid("*a"),
        "a dangling meta character '*' with nothing to repeat"
    );
    for java in ["+", "?", "a|*", "(*)"] {
        assert!(
            invalid(java).starts_with("a dangling meta character"),
            "{java}"
        );
    }
    for java in [
        "{", "a{", "a{x}", "a{,2}", "a{1,2", "a{1, 2}", "${name}", "a{2,x}",
    ] {
        assert!(
            invalid(java).starts_with("an illegal repetition:"),
            "{java}"
        );
    }
    assert_eq!(invalid("a{3,2}"), "an illegal repetition range {3,2}");
    assert_eq!(invalid("[z-a]"), "an illegal character range z-a");
    assert_eq!(invalid("\\"), "a backslash at the end of the pattern");
    assert_eq!(invalid("[a\\"), "a backslash at the end of the pattern");
    for java in ["\\y", "\\i", "\\C", "[\\y]"] {
        assert!(
            invalid(java).starts_with("the illegal escape sequence"),
            "{java}"
        );
    }
    for java in ["\\0", "\\08"] {
        assert!(
            invalid(java).starts_with("an illegal octal escape"),
            "{java}"
        );
    }
    for java in ["\\xG1", "\\x4", "\\x{}", "\\x{41", "\\x{4G}"] {
        assert_eq!(
            invalid(java),
            "an illegal hexadecimal escape sequence",
            "{java}"
        );
    }
    for java in ["\\x{110000}", "\\x{FFFFFFFFFFFF}"] {
        assert_eq!(
            invalid(java),
            "a hexadecimal code point past U+10FFFF",
            "{java}"
        );
    }
    for java in ["\\u12", "\\u12G4"] {
        assert_eq!(
            invalid(java),
            "an illegal Unicode escape sequence",
            "{java}"
        );
    }
}

#[test]
fn every_construct_racewater_does_not_translate_names_itself() {
    for (java, message) in [
        ("(?=a)", "lookahead (?=...)"),
        ("(?!a)", "negative lookahead (?!...)"),
        ("(?<=a)", "lookbehind (?<=...)"),
        ("(?<!a)", "negative lookbehind (?<!...)"),
        ("(?>a)", "an atomic group (?>...)"),
        ("(a)\\1", "the backreference \\1"),
        ("a*+", "a possessive quantifier"),
        ("a{2}+", "a possessive quantifier"),
        ("(?i)a", "the flags (?i"),
        ("(?sx)a", "the flags (?sx"),
        ("(?m:a)", "the flags (?m"),
        ("(?s", "the flags (?s"),
        ("a(?s)b", "(?s) other than (?s) at the start of the pattern"),
        (
            "(?-s)b",
            "(?-s) other than (?s) at the start of the pattern",
        ),
        ("(?s)*", "a quantifier after (?s)"),
        ("(?#x)", "the group construct (?#"),
        ("(?P<x>a)", "the group construct (?P"),
        ("(?", "a group that starts with (? at the end"),
        ("^*", "a quantifier on an assertion"),
        ("\\b+", "a quantifier on an assertion"),
        ("\\Qab\\E*", "a quantifier after \\Q...\\E"),
        ("(a*)*", "a repeated part that can match the empty string"),
        ("(?:a|)+", "a repeated part that can match the empty string"),
        (
            "(?:a?b?){2}",
            "a repeated part that can match the empty string",
        ),
        ("a**", "a quantifier right after another"),
        ("a*?+", "a quantifier right after another"),
        ("a{2}{3}", "a quantifier right after another"),
        ("{2}", "a repetition with nothing to repeat"),
        ("a{1001}", "a repetition of more than 1000"),
        ("a{1,1001}", "a repetition of more than 1000"),
        ("a{99999999999}", "a repetition of more than 1000"),
        ("\\b{g}", "\\b{...}"),
        ("\\B{g}", "\\B{...}"),
        ("[\\b]", "\\b in a character class"),
        ("[\\Q]", "\\Q in a character class"),
        ("\\cA", "the control character escape \\c"),
        ("\\G", "the escape \\G"),
        ("\\E", "the escape \\E"),
        ("\\R", "the escape \\R"),
        ("\\X", "the escape \\X"),
        ("\\N{LATIN SMALL LETTER A}", "the escape \\N"),
        ("(?<a>x)\\k<a>", "the escape \\k"),
        (
            "\\\u{e9}",
            "the escape \\\u{e9} of a character outside ASCII",
        ),
        ("\\uD800", "the surrogate code point U+D800 in an escape"),
        ("\\x{DFFF}", "the surrogate code point U+DFFF in an escape"),
        ("\\pL", "\\p without braces: a Unicode category"),
        ("\\P{Alpha", "\\P{ without its closing brace"),
        ("[]a]", "a character class that starts with ]"),
        ("[^]a]", "a character class that starts with ]"),
        ("[a[b]]", "a character class inside a character class"),
        ("[a-[b]]", "a character class inside a character class"),
        ("[a-z&&[def]]", "&& (an intersection) in a character class"),
        (
            "[a-c-e]",
            "a - after a range or a class in a character class",
        ),
        (
            "[\\d-z]",
            "a - after a range or a class in a character class",
        ),
        ("[--z]", "a - after a range or a class in a character class"),
        ("[a-\\d]", "a range that ends with a class escape"),
        (
            "[^\\D]",
            "a negated class escape inside a negated character class",
        ),
        (
            "(?<1a>x)",
            "a group name that is not an ASCII letter and then ASCII letters and digits",
        ),
        (
            "(?<a-b>x)",
            "a group name that is not an ASCII letter and then ASCII letters and digits",
        ),
        (
            "(?<>x)",
            "a group name that is not an ASCII letter and then ASCII letters and digits",
        ),
    ] {
        assert_eq!(not_supported(java), message, "{java}");
    }
    let message = not_supported("\\p{IsLatin}");
    assert!(
        message.starts_with("the class \\p{IsLatin}: only the POSIX"),
        "{message}"
    );
}

#[test]
fn like_patterns_follow_sqllikeutils() {
    assert_eq!(like_to_java("a_b%", None).unwrap(), "a.b(?s:.*)");
    assert_eq!(like_to_java("a.b\\c$", None).unwrap(), "a\\.b\\\\c\\$");
    assert_eq!(like_to_java("a!_!%!!", Some('!')).unwrap(), "a_%!");
    // An escape character that Java patterns give a meaning keeps its
    // backslash.
    assert_eq!(like_to_java("a..", Some('.')).unwrap(), "a\\.");
    assert_eq!(like_to_java("a\\_", Some('\\')).unwrap(), "a_");
    assert_eq!(
        like_to_java("ab!", Some('!')).unwrap_err(),
        "Invalid escape sequence 'ab!', 2"
    );
    assert_eq!(
        like_to_java("!a", Some('!')).unwrap_err(),
        "Invalid escape sequence '!a', 0"
    );
    assert_eq!(escape_char("!"), Ok('!'));
    for escape in ["", "!!", "\u{1f600}", "\0"] {
        assert_eq!(
            escape_char(escape),
            Err(format!("Invalid escape character '{escape}'")),
            "{escape:?}"
        );
    }
}

#[test]
fn flink_rejects_a_like_escape_while_planning_up_to_the_first_wildcard() {
    assert!(like_rejected_while_planning("ab!", '!'));
    assert!(like_rejected_while_planning("!!!a%", '!'));
    assert!(like_rejected_while_planning("a!_!x", '!'));
    assert!(!like_rejected_while_planning("a_!x", '!'));
    assert!(!like_rejected_while_planning("a!%!x", '!'));
    assert!(!like_rejected_while_planning("abc", '!'));
}

#[test]
fn similar_patterns_follow_sqllikeutils() {
    assert_eq!(similar_to_java("a_%").unwrap(), "a.(?s:.*)");
    assert_eq!(similar_to_java("a\\b$").unwrap(), "a\\\\b\\$");
    assert_eq!(similar_to_java("(a|b)+.c?").unwrap(), "(a|b)+.c?");
    assert_eq!(similar_to_java("[a-c^]").unwrap(), "[a-c^]");
    assert_eq!(
        similar_to_java("[[:ALPHA:][:digit:]]").unwrap(),
        "[\\p{Alpha}\\d]"
    );
    assert_eq!(similar_to_java("[[:SPACE:]x]").unwrap(), "[ x]");
    assert_eq!(similar_to_java("[\\d.]").unwrap(), "[\\d.]");
    assert_eq!(similar_to_java("[]").unwrap(), "[]");
    for pattern in ["a]", "[a", "[[:FOO:]]", "[a(]", "[a%]", "[[]", "["] {
        assert_eq!(
            similar_to_java(pattern),
            Err(format!("Invalid regular expression '{pattern}'")),
            "{pattern}"
        );
    }
}

#[test]
fn java_finds_move_one_character_after_an_empty_match() {
    let regex = Regex::new("x*").unwrap();
    let found: Vec<(usize, usize)> = java_finds(&regex, "a\u{e9}").collect();
    assert_eq!(found, [(0, 0), (1, 1), (3, 3)]);
    assert_eq!(replace(&regex, "a\u{e9}", "-"), "-a-\u{e9}-");
    let regex = Regex::new("b").unwrap();
    assert_eq!(java_finds(&regex, "abab").count(), 2);
    assert_eq!(replace(&regex, "abab", "$1\\"), "a$1\\a$1\\");
}

// Binding never gives these values or expressions; the kernels still
// answer.
#[test]
fn values_and_expressions_binding_never_gives() {
    assert_eq!(as_text(&Value::Integer(1)), "");
    assert_eq!(as_int(&Value::String("1".to_owned())), 0);
    let error = bind_syntax(&expr_of("1"), &Columns::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotSupported);
    assert_eq!(error.message(), "this expression");
}

#[test]
fn a_pattern_too_large_for_the_engine_is_not_supported() {
    let error = compile(
        PatternFunction::Regexp,
        "p",
        "((x{1000}){1000}){1000}",
        |_| State::Invalid,
        span(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotSupported);
    assert!(
        error
            .message()
            .starts_with("REGEXP with the pattern 'p': racewater's")
    );
}

#[test]
fn matchers_are_equal_by_pattern_and_escape() {
    let matcher = |pattern: &str, escape| PatternMatcher {
        pattern: pattern.to_owned(),
        escape,
        state: State::Invalid,
    };
    assert_eq!(matcher("a", None), matcher("a", None));
    assert_ne!(matcher("a", None), matcher("b", None));
    assert_ne!(matcher("a", None), matcher("a", Some('!')));
    assert_eq!(matcher("a", None).pattern(), "a");
    assert_eq!(
        PatternFunction::SimilarTo { negated: true }.to_string(),
        "SIMILAR TO"
    );
}

#[test]
fn checks_of_what_java_may_do_otherwise() {
    let regex = |end_anchor, word_boundary| JavaRegex {
        regex: Regex::new("a").unwrap(),
        repeated: Vec::new(),
        end_anchor,
        word_boundary,
    };
    let search = PatternFunction::RegexpCount;
    let whole = PatternFunction::Like { negated: false };
    assert!(regex(false, false).check(search, "a\u{e9}\n").is_ok());
    let error = regex(false, false).check(search, "a\u{1f600}").unwrap_err();
    assert_eq!(error.kind(), EvalErrorKind::NotSupported);
    assert!(
        error
            .message()
            .contains("outside the Basic Multilingual Plane")
    );
    assert!(regex(false, false).check(whole, "a\u{1f600}").is_ok());
    for s in ["a\n", "a\r", "a\u{85}", "a\u{2028}", "a\u{2029}"] {
        let error = regex(true, false).check(whole, s).unwrap_err();
        assert!(
            error.message().contains("ends with a line terminator"),
            "{s:?}"
        );
    }
    assert!(regex(true, false).check(whole, "a\nb").is_ok());
    let error = regex(false, true).check(search, "\u{e9}").unwrap_err();
    assert!(error.message().contains("outside ASCII"));
    assert!(regex(false, true).check(search, "ab").is_ok());
}

/// The expression of `SELECT <sql> FROM src`.
fn expr_of(sql: &str) -> Expr {
    use racewater_sql::ast::{SelectItem, Statement};
    let statement = racewater_sql::parse(&format!("INSERT INTO out SELECT {sql} FROM src"))
        .pop()
        .unwrap()
        .unwrap();
    let Statement::Insert(insert) = statement else {
        panic!("{sql}");
    };
    let Some(SelectItem::Expr { expr, .. }) = insert.query.items.into_iter().next() else {
        panic!("{sql}");
    };
    expr
}

/// The two quoted fields of a probe line, with their escapes read.
fn probe_fields(line: &str) -> (String, String) {
    let mut fields = Vec::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == ' ' {
            continue;
        }
        assert_eq!(c, '"', "{line}");
        let mut field = String::new();
        loop {
            match chars.next().unwrap() {
                '"' => break,
                '\\' => match chars.next().unwrap() {
                    'n' => field.push('\n'),
                    'r' => field.push('\r'),
                    't' => field.push('\t'),
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        let unit = u32::from_str_radix(&hex, 16).unwrap();
                        field.push(char::from_u32(unit).unwrap());
                    }
                    other => field.push(other),
                },
                other => field.push(other),
            }
        }
        fields.push(field);
    }
    assert_eq!(fields.len(), 2, "{line}");
    let input = fields.pop().unwrap();
    (fields.pop().unwrap(), input)
}

/// The UTF-16 index of byte `offset` of `s`, as Java counts.
fn utf16(s: &str, offset: usize) -> usize {
    s[..offset].encode_utf16().count()
}

/// What racewater gives for a probe line, in the form of
/// `RegexResults.java`.
fn racewater_result(line: &str) -> String {
    let (pattern, input) = probe_fields(line);
    let translated = match translate(&pattern) {
        Ok(translated) => translated,
        Err(Rejected::Invalid(_)) => return format!("{line} -> invalid"),
        Err(Rejected::NotSupported(what)) => panic!("{line}: not supported: {what}"),
    };
    assert!(
        !translated.repeated.contains(&true),
        "{line}: a repeated group"
    );
    let whole = Regex::new(&format!("\\A(?:{})\\z", translated.rust)).unwrap();
    let regex = Regex::new(&translated.rust).unwrap();
    let mut out = format!("{line} -> {}", whole.is_match(&input));
    let mut at = Some(0);
    while let Some(start) = at
        && let Some(captures) = regex.captures_at(&input, start)
    {
        let found = captures.get(0).unwrap();
        let _ = write!(
            out,
            " [{},{}",
            utf16(&input, found.start()),
            utf16(&input, found.end())
        );
        for group in captures.iter().skip(1) {
            match group {
                Some(m) => {
                    let _ = write!(
                        out,
                        ";{},{}",
                        utf16(&input, m.start()),
                        utf16(&input, m.end())
                    );
                }
                None => out.push_str(";-"),
            }
        }
        out.push(']');
        at = if found.is_empty() {
            input[found.end()..]
                .chars()
                .next()
                .map(|c| found.end() + c.len_utf8())
        } else {
            Some(found.end())
        };
    }
    out
}

#[test]
fn racewater_gives_what_java_gives_for_every_probe() {
    let ours: Vec<String> = PROBES
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(racewater_result)
        .collect();
    assert!(ours.len() > 100, "only {} probes", ours.len());
    let java: Vec<&str> = JAVA17
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    // Until the java-strings job's output is committed, the file holds
    // comments only, and only the translation of each probe is checked.
    if !java.is_empty() {
        assert_eq!(ours, java);
    }
}
