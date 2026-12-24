//! `LIKE` and `SIMILAR TO` patterns, turned into Java patterns as Flink
//! turns them.
//!
//! Both follow Flink's `org.apache.flink.table.functions.SqlLikeUtils`
//! (flink-table-api-java, tag `release-2.3.1`), which Flink copied from
//! Calcite 1.36's class of the same name: `sqlToRegexLike` and
//! `sqlToRegexSimilar`. Flink then matches the whole string against the
//! Java pattern, as `Pattern.matches` does. For `LIKE` with a literal
//! pattern, Flink's `LikeCallGen` first tries quicker checks (`equals`,
//! `startsWith`, `endsWith`, `contains` and `SqlLikeChainChecker`); each
//! gives what the Java pattern gives, so racewater always uses the
//! pattern.

/// The characters `sqlToRegexLike` and `sqlToRegexSimilar` put a backslash
/// before, as Java patterns give them a meaning.
const JAVA_REGEX_SPECIALS: &str = "[]()|^-+*?{}$\\.";

/// The characters with a meaning in a `SIMILAR TO` pattern.
const SQL_SIMILAR_SPECIALS: &str = "[]()|^-+*_%?{}";

/// The POSIX classes `SIMILAR TO` takes inside `[...]`, and their Java
/// patterns.
const REG_CHAR_CLASSES: [(&str, &str); 14] = [
    ("[:ALPHA:]", "\\p{Alpha}"),
    ("[:alpha:]", "\\p{Alpha}"),
    ("[:UPPER:]", "\\p{Upper}"),
    ("[:upper:]", "\\p{Upper}"),
    ("[:LOWER:]", "\\p{Lower}"),
    ("[:lower:]", "\\p{Lower}"),
    ("[:DIGIT:]", "\\d"),
    ("[:digit:]", "\\d"),
    ("[:SPACE:]", " "),
    ("[:space:]", " "),
    ("[:WHITESPACE:]", "\\s"),
    ("[:whitespace:]", "\\s"),
    ("[:ALNUM:]", "\\p{Alnum}"),
    ("[:alnum:]", "\\p{Alnum}"),
];

/// The escape character of `LIKE ... ESCAPE escape`: one Java `char`, as
/// `sqlToRegexLike` and `LikeCallGen` check.
///
/// # Errors
///
/// Flink's message for an escape that is not one UTF-16 unit, or is
/// U+0000.
pub(crate) fn escape_char(escape: &str) -> Result<char, String> {
    let mut chars = escape.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c != '\0' && c.len_utf16() == 1 => Ok(c),
        _ => Err(format!("Invalid escape character '{escape}'")),
    }
}

/// Flink's `SqlLikeUtils.sqlToRegexLike`: the Java pattern of the `LIKE`
/// pattern `pattern` with the escape character `escape`. `_` is any
/// character but a line terminator (Java's `.`), `%` is any text
/// (`(?s:.*)`), and there is no escape character unless one is given.
///
/// # Errors
///
/// Flink's message for an escape character at the end of the pattern or
/// before anything but `_`, `%` or itself.
pub(crate) fn like_to_java(pattern: &str, escape: Option<char>) -> Result<String, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut java = String::with_capacity(2 * pattern.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if Some(c) == escape {
            match chars.get(i + 1) {
                Some(&next) if next == '_' || next == '%' || Some(next) == escape => {
                    if JAVA_REGEX_SPECIALS.contains(next) {
                        java.push('\\');
                    }
                    java.push(next);
                    i += 1;
                }
                _ => return Err(invalid_escape_sequence(pattern, i)),
            }
        } else if c == '_' {
            java.push('.');
        } else if c == '%' {
            java.push_str("(?s:.*)");
        } else {
            if JAVA_REGEX_SPECIALS.contains(c) {
                java.push('\\');
            }
            java.push(c);
        }
        i += 1;
    }
    Ok(java)
}

/// Whether Flink rejects `pattern` while it plans the job, rather than when
/// the job starts.
///
/// `LikeCallGen` walks a literal pattern with an escape character while it
/// generates code, up to the first `_` or escaped `%`, and throws there for
/// an escape it does not take. A bad escape after that point is found only
/// by `sqlToRegexLike`, which the generated code calls when the job starts.
pub(crate) fn like_rejected_while_planning(pattern: &str, escape: char) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == escape {
            match chars.get(i + 1) {
                Some('%') => return false,
                Some(&next) if next == '_' || next == escape => i += 1,
                _ => return true,
            }
        } else if chars[i] == '_' {
            return false;
        }
        i += 1;
    }
    false
}

/// Flink's `SqlLikeUtils.sqlToRegexSimilar` without an escape character:
/// the Java pattern of the `SIMILAR TO` pattern `pattern`.
///
/// Flink passes most characters through as they are, so Java gives them
/// its own meaning: `.` is any character but a line terminator, `^` the
/// start, and a backslash inside `[...]` starts an escape. A backslash
/// outside `[...]` and `$` are literals.
///
/// # Errors
///
/// Flink's message for a `]` without its `[`, a `[` without its `]`, an
/// unknown `[:class:]`, or a special character inside `[...]`. Flink
/// throws it for each row, which fails the job.
pub(crate) fn similar_to_java(pattern: &str) -> Result<String, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let invalid = || format!("Invalid regular expression '{pattern}'");
    let mut java = String::with_capacity(2 * pattern.len());
    let mut inside_enumeration = false;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '_' => java.push('.'),
            '%' => java.push_str("(?s:.*)"),
            '[' => {
                java.push('[');
                inside_enumeration = true;
                i = similar_enumeration(&chars, &mut java, i).ok_or_else(invalid)?;
            }
            ']' if !inside_enumeration => return Err(invalid()),
            ']' => {
                inside_enumeration = false;
                java.push(']');
            }
            '\\' => java.push_str("\\\\"),
            '$' => java.push_str("\\$"),
            c => java.push(c),
        }
        i += 1;
    }
    if inside_enumeration {
        return Err(invalid());
    }
    Ok(java)
}

/// Flink's `sqlSimilarRewriteCharEnumeration` without an escape character:
/// the inside of `[...]` from the `[` at `pos`. It gives the index before
/// the closing `]` (or before the end), or `None` where Flink throws.
fn similar_enumeration(chars: &[char], java: &mut String, pos: usize) -> Option<usize> {
    let mut i = pos + 1;
    while i < chars.len() {
        let c = chars[i];
        if c == ']' {
            return Some(i - 1);
        } else if c == '-' || c == '^' {
            java.push(c);
        } else if starts_with(chars, i, "[:") {
            let (name, class) = REG_CHAR_CLASSES
                .iter()
                .find(|(name, _)| starts_with(chars, i, name))?;
            java.push_str(class);
            i += name.chars().count() - 1;
        } else if SQL_SIMILAR_SPECIALS.contains(c) {
            return None;
        } else {
            java.push(c);
        }
        i += 1;
    }
    Some(i - 1)
}

/// Whether `chars` has `prefix` at `at`.
fn starts_with(chars: &[char], at: usize, prefix: &str) -> bool {
    let prefix: Vec<char> = prefix.chars().collect();
    chars.get(at..at + prefix.len()) == Some(prefix.as_slice())
}

/// Flink's `SqlLikeUtils.invalidEscapeSequence` message.
fn invalid_escape_sequence(pattern: &str, i: usize) -> String {
    format!("Invalid escape sequence '{pattern}', {i}")
}
