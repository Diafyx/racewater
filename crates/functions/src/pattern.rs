//! Flink's pattern functions: `LIKE` and `SIMILAR TO` (also with `NOT`, and
//! `LIKE` with `ESCAPE`), `REGEXP`, `REGEXP_REPLACE`, `REGEXP_EXTRACT`,
//! `REGEXP_COUNT`, `REGEXP_INSTR` and `REGEXP_SUBSTR`, with the result
//! Flink 2.3.1 gives.
//!
//! Flink runs each of them with a Java pattern of `java.util.regex`:
//! `LIKE` and `SIMILAR TO` turn their SQL pattern into one first (see
//! [`sql`]). racewater takes a pattern only when it is a string literal,
//! and translates it while planning to Rust's `regex` crate with Java's
//! meaning (see [`java`]), or rejects it, naming the construct it does not
//! translate. A pattern from a column is not supported.
//!
//! Where Flink's Java code decides the result:
//!
//! - `LIKE` and `SIMILAR TO` match the whole string (`Pattern.matches`).
//!   A bad `ESCAPE` of `LIKE` makes Flink reject the query while it
//!   generates code, which racewater reports as invalid, or fail the job
//!   when it starts, which racewater does not support. `SIMILAR TO` with
//!   `ESCAPE` is not supported, as Flink's documentation says. A
//!   `SIMILAR TO` pattern that Flink cannot turn into a Java pattern fails
//!   the job at the first row (`SqlLikeUtils.similar` throws).
//! - `REGEXP` (`SqlFunctionUtils.regExp`) looks for the pattern anywhere
//!   in the string; a pattern Java rejects gives FALSE.
//! - `REGEXP_REPLACE` (`SqlFunctionUtils.regexpReplace`) is Java's
//!   `String.replaceAll` with `Matcher.quoteReplacement`, so `$1` and `\`
//!   in the replacement are plain text. A pattern Java rejects gives
//!   `NULL`.
//! - `REGEXP_EXTRACT` (`SqlFunctionUtils.regexpExtract`) gives a group of
//!   the first match (group 0, the whole match, by default), and `NULL`
//!   when nothing matches, when the group did not take part, for a group
//!   number below 0 or past the last group (a BIGINT is cut to an `int`
//!   first, as Java's cast does), and for a pattern Java rejects.
//! - `REGEXP_COUNT`, `REGEXP_INSTR` and `REGEXP_SUBSTR` (Flink's
//!   `RegexpCountFunction`, `RegexpInstrFunction`, `RegexpSubstrFunction`)
//!   count the matches, give where the first one starts (from 1; 0 when
//!   there is none) and give its text (`NULL` when there is none). A
//!   pattern Java rejects gives `NULL`.
//!
//! Java searches again after a match from its end, or from one character
//! further after an empty match; racewater does the same.
//!
//! At run time, racewater stops with a not supported error where Java's
//! result could differ from its own: a search (all functions but `LIKE`
//! and `SIMILAR TO`) in a string with a character outside the Basic
//! Multilingual Plane, where Java can start a match inside it; a pattern
//! with `$` or `\Z` on a string that ends with a line terminator, where
//! Java's `$` also matches before it; a pattern with `\b` or `\B` on a
//! string outside ASCII; and `REGEXP_EXTRACT` of a group inside a repeated
//! part.

use std::fmt;

use racewater_sql::ast::{Expr, Ident};
use racewater_sql::types::SqlType;
use racewater_sql::{Error, Span};
use regex::Regex;

use crate::error::EvalError;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind as bind_expr};
use crate::string::helpers::{STRING, char_count, character, integer};

pub(crate) mod java;
pub(crate) mod sql;
#[cfg(test)]
mod tests;

use java::{Rejected, Translated};

/// A pattern function of Flink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternFunction {
    /// `s [NOT] LIKE pattern [ESCAPE escape]`; the arguments are the
    /// string, the pattern and the escape, in that order.
    Like {
        /// `NOT LIKE`.
        negated: bool,
    },
    /// `s [NOT] SIMILAR TO pattern`; the arguments are the string and the
    /// pattern.
    SimilarTo {
        /// `NOT SIMILAR TO`.
        negated: bool,
    },
    /// `REGEXP(s, pattern)`.
    Regexp,
    /// `REGEXP_REPLACE(s, pattern, replacement)`.
    RegexpReplace,
    /// `REGEXP_EXTRACT(s, pattern [, group])`.
    RegexpExtract,
    /// `REGEXP_COUNT(s, pattern)`.
    RegexpCount,
    /// `REGEXP_INSTR(s, pattern)`.
    RegexpInstr,
    /// `REGEXP_SUBSTR(s, pattern)`.
    RegexpSubstr,
}

/// The functions written as plain calls, by the names Flink knows them
/// by, in upper case, with how many arguments each takes.
const NAMES: [(&str, PatternFunction, usize, usize); 6] = [
    ("REGEXP", PatternFunction::Regexp, 2, 2),
    ("REGEXP_REPLACE", PatternFunction::RegexpReplace, 3, 3),
    ("REGEXP_EXTRACT", PatternFunction::RegexpExtract, 2, 3),
    ("REGEXP_COUNT", PatternFunction::RegexpCount, 2, 2),
    ("REGEXP_INSTR", PatternFunction::RegexpInstr, 2, 2),
    ("REGEXP_SUBSTR", PatternFunction::RegexpSubstr, 2, 2),
];

/// The line terminators of Java's patterns.
const LINE_TERMINATORS: [char; 5] = ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

impl PatternFunction {
    /// The function's name in upper case, or its operator (`LIKE`,
    /// `SIMILAR TO`) without `NOT`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Like { .. } => "LIKE",
            Self::SimilarTo { .. } => "SIMILAR TO",
            Self::Regexp => "REGEXP",
            Self::RegexpReplace => "REGEXP_REPLACE",
            Self::RegexpExtract => "REGEXP_EXTRACT",
            Self::RegexpCount => "REGEXP_COUNT",
            Self::RegexpInstr => "REGEXP_INSTR",
            Self::RegexpSubstr => "REGEXP_SUBSTR",
        }
    }

    /// Whether the function matches the whole string, rather than search
    /// in it.
    fn whole(self) -> bool {
        matches!(self, Self::Like { .. } | Self::SimilarTo { .. })
    }
}

impl fmt::Display for PatternFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The pattern of a pattern function, translated while planning.
///
/// Two matchers are equal when their patterns and escape characters are.
#[derive(Debug, Clone)]
pub struct PatternMatcher {
    pattern: String,
    escape: Option<char>,
    state: State,
}

impl PartialEq for PatternMatcher {
    fn eq(&self, other: &Self) -> bool {
        self.pattern == other.pattern && self.escape == other.escape
    }
}

impl PatternMatcher {
    /// The pattern, as written in the query.
    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }
}

/// What a pattern gives at run time.
#[derive(Debug, Clone)]
enum State {
    /// Its translation.
    Ready(JavaRegex),
    /// Java rejects it: `REGEXP` gives FALSE, the others `NULL`.
    Invalid,
    /// Flink fails the job at the first row, for the reason given.
    Fails(String),
}

/// A translated Java pattern, compiled.
#[derive(Debug, Clone)]
struct JavaRegex {
    regex: Regex,
    repeated: Vec<bool>,
    end_anchor: bool,
    word_boundary: bool,
}

/// The typed call of the pattern function `name`, or `None` if no pattern
/// function has that name. Names are matched in any case, as Flink does;
/// a quoted name is not matched.
pub(crate) fn bind_function(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    let found = NAMES
        .iter()
        .find(|(n, ..)| !name.quoted && name.value.eq_ignore_ascii_case(n));
    let Some(&(_, function, min, max)) = found else {
        return Ok(None);
    };
    if !(min..=max).contains(&args.len()) {
        let takes = if min == max {
            min.to_string()
        } else {
            format!("{min} or {max}")
        };
        return Err(Error::invalid(
            span,
            format!("{function} takes {takes} arguments, not {}", args.len()),
        ));
    }
    let typed = args
        .iter()
        .map(|arg| bind_expr(arg, columns))
        .collect::<Result<Vec<_>, _>>()?;
    let name = function.name();
    character(name, 1, typed[0].data_type, span)?;
    character(name, 2, typed[1].data_type, span)?;
    if let Some(third) = typed.get(2) {
        if function == PatternFunction::RegexpReplace {
            character(name, 3, third.data_type, span)?;
        } else {
            // Flink's REGEXP_EXTRACT takes the INTEGER family; its Java
            // method takes an `int` or a `long`, which it casts to `int`.
            integer(name, 3, third.data_type, span)?;
        }
    }
    let pattern = literal(function, &typed[1], "pattern", args[1].span())?;
    let state = compile(
        function,
        &pattern,
        &pattern,
        |_| State::Invalid,
        args[1].span(),
    )?;
    let data_type = match function {
        PatternFunction::RegexpCount | PatternFunction::RegexpInstr => SqlType::Int,
        PatternFunction::Regexp => SqlType::Boolean,
        _ => STRING,
    };
    Ok(Some(typed_call(
        function, typed, pattern, None, state, data_type,
    )))
}

/// The typed form of `LIKE` or `SIMILAR TO`.
pub(crate) fn bind_syntax(expr: &Expr, columns: &dyn ColumnLookup) -> Result<TypedExpr, Error> {
    let (function, operand, pattern, escape, span) = match expr {
        Expr::Like {
            expr,
            pattern,
            escape,
            negated,
            span,
        } => (
            PatternFunction::Like { negated: *negated },
            expr,
            pattern,
            escape,
            *span,
        ),
        Expr::SimilarTo {
            expr,
            pattern,
            escape,
            negated,
            span,
        } => (
            PatternFunction::SimilarTo { negated: *negated },
            expr,
            pattern,
            escape,
            *span,
        ),
        other => return Err(Error::not_supported(other.span(), "this expression")),
    };
    let name = function.name();
    let mut parts = vec![operand.as_ref(), pattern.as_ref()];
    parts.extend(escape.as_deref());
    let typed = parts
        .iter()
        .map(|part| bind_expr(part, columns))
        .collect::<Result<Vec<_>, _>>()?;
    // Calcite's LIKE and SIMILAR TO take CHARACTER operands.
    for (i, arg) in typed.iter().enumerate() {
        character(name, i + 1, arg.data_type, span)?;
    }
    if let Some(escape) = escape
        && matches!(function, PatternFunction::SimilarTo { .. })
    {
        return Err(Error::not_supported(
            escape.span(),
            "SIMILAR TO with ESCAPE: Flink's documentation says it does not support ESCAPE there",
        ));
    }
    let text = literal(function, &typed[1], "pattern", pattern.span())?;
    let escape_char = match (escape, typed.get(2)) {
        (Some(escape), Some(typed_escape)) => {
            let text = literal(function, typed_escape, "ESCAPE", escape.span())?;
            Some(
                sql::escape_char(&text)
                    .map_err(|message| Error::invalid(escape.span(), message))?,
            )
        }
        _ => None,
    };
    let java = if let PatternFunction::Like { .. } = function {
        match sql::like_to_java(&text, escape_char) {
            Ok(java) => java,
            Err(message) => {
                return Err(like_escape_error(
                    &text,
                    escape_char,
                    message,
                    pattern.span(),
                ));
            }
        }
    } else {
        match sql::similar_to_java(&text) {
            Ok(java) => java,
            Err(message) => {
                let state = State::Fails(message);
                return Ok(typed_call(
                    function,
                    typed,
                    text,
                    None,
                    state,
                    SqlType::Boolean,
                ));
            }
        }
    };
    let state = compile(function, &text, &java, State::Fails, pattern.span())?;
    Ok(typed_call(
        function,
        typed,
        text,
        escape_char,
        state,
        SqlType::Boolean,
    ))
}

/// The error of a `LIKE` pattern whose escapes Flink does not take.
fn like_escape_error(pattern: &str, escape: Option<char>, message: String, span: Span) -> Error {
    // Without an escape character every pattern is taken.
    let escape = escape.unwrap_or_default();
    if sql::like_rejected_while_planning(pattern, escape) {
        Error::invalid(span, message)
    } else {
        Error::not_supported(
            span,
            format!(
                "{message}: Flink finds it only when the job starts, and fails the job then, \
                 which racewater does not follow"
            ),
        )
    }
}

fn typed_call(
    function: PatternFunction,
    args: Vec<TypedExpr>,
    pattern: String,
    escape: Option<char>,
    state: State,
    data_type: SqlType,
) -> TypedExpr {
    TypedExpr {
        kind: ExprKind::Pattern {
            function,
            args,
            matcher: PatternMatcher {
                pattern,
                escape,
                state,
            },
        },
        data_type,
    }
}

/// The text of the string literal `typed`, the `what` of `function`.
///
/// It is never empty: the empty string literal is not supported yet. Once
/// it is, `REGEXP` with an empty pattern must give FALSE (Flink's `regExp`
/// checks for it first), and `LIKE` must ignore an empty `ESCAPE` when the
/// pattern has no `_` (as `LikeCallGen` does) and fail the job otherwise.
///
/// # Errors
///
/// [`NotSupported`](racewater_sql::ErrorKind::NotSupported) for `NULL` and
/// for anything but a literal.
fn literal(
    function: PatternFunction,
    typed: &TypedExpr,
    what: &str,
    span: Span,
) -> Result<String, Error> {
    match &typed.kind {
        ExprKind::Literal(Some(Value::String(text))) => Ok(text.clone()),
        ExprKind::Literal(_) => Err(Error::not_supported(
            span,
            format!("{function} with a NULL {what}"),
        )),
        _ => Err(Error::not_supported(
            span,
            format!(
                "{function} with a {what} that is not a string literal: racewater translates \
                 only patterns written in the query"
            ),
        )),
    }
}

/// The state of the Java pattern `java`, made from `pattern`, for
/// `function`; `on_invalid` gives it for a pattern Java rejects.
fn compile(
    function: PatternFunction,
    pattern: &str,
    java: &str,
    on_invalid: fn(String) -> State,
    span: Span,
) -> Result<State, Error> {
    let not_supported = |what: &str| {
        Error::not_supported(
            span,
            format!("{function} with the pattern '{pattern}': {what}"),
        )
    };
    let translated: Translated = match java::translate(java) {
        Ok(translated) => translated,
        Err(Rejected::Invalid(message)) => {
            return Ok(on_invalid(format!(
                "java.util.regex.PatternSyntaxException: {message}"
            )));
        }
        Err(Rejected::NotSupported(what)) => return Err(not_supported(&what)),
    };
    let source = if function.whole() {
        format!("\\A(?:{})\\z", translated.rust)
    } else {
        translated.rust
    };
    let regex = Regex::new(&source).map_err(|_| {
        not_supported("racewater's regular expression engine does not take it (it is too large)")
    })?;
    Ok(State::Ready(JavaRegex {
        regex,
        repeated: translated.repeated,
        end_anchor: translated.end_anchor,
        word_boundary: translated.word_boundary,
    }))
}

/// Computes `function` for the rows where `active` is true; `args` holds
/// each argument's values.
pub(crate) fn evaluate(
    function: PatternFunction,
    matcher: &PatternMatcher,
    args: &[Vec<Option<Value>>],
    active: &[bool],
) -> Result<Vec<Option<Value>>, EvalError> {
    active
        .iter()
        .enumerate()
        .map(|(row, &on)| {
            if !on {
                return Ok(None);
            }
            let values: Option<Vec<&Value>> = args
                .iter()
                .map(|column| column.get(row).and_then(Option::as_ref))
                .collect();
            match values {
                Some(values) => compute(function, matcher, &values),
                None => Ok(None),
            }
        })
        .collect()
}

/// The text of a string value; binding gives no other value here.
fn as_text(value: &Value) -> &str {
    match value {
        Value::String(s) => s,
        _ => "",
    }
}

/// The integer of an integer value; binding gives no other value here.
fn as_int(value: &Value) -> i64 {
    match value {
        Value::Integer(i) => *i,
        _ => 0,
    }
}

/// A count or index as an INT value.
fn int_value(n: usize) -> Value {
    Value::Integer(i64::try_from(n).unwrap_or(i64::MAX))
}

/// `function` on one row whose arguments are all not `NULL`.
fn compute(
    function: PatternFunction,
    matcher: &PatternMatcher,
    values: &[&Value],
) -> Result<Option<Value>, EvalError> {
    let s = values.first().map_or("", |v| as_text(v));
    let regex = match &matcher.state {
        State::Ready(regex) => regex,
        State::Invalid => {
            return Ok((function == PatternFunction::Regexp).then_some(Value::Boolean(false)));
        }
        State::Fails(message) => {
            return Err(EvalError::job_fails(format!("{function}: {message}")));
        }
    };
    regex.check(function, s)?;
    let found = || regex.regex.find(s);
    Ok(match function {
        PatternFunction::Like { negated } | PatternFunction::SimilarTo { negated } => {
            Some(Value::Boolean(regex.regex.is_match(s) != negated))
        }
        PatternFunction::Regexp => Some(Value::Boolean(regex.regex.is_match(s))),
        PatternFunction::RegexpReplace => {
            let replacement = values.get(2).map_or("", |v| as_text(v));
            Some(Value::String(replace(&regex.regex, s, replacement)))
        }
        PatternFunction::RegexpExtract => {
            let group = values.get(2).map_or(0, |v| as_int(v));
            return regex.extract(s, group);
        }
        PatternFunction::RegexpCount => Some(int_value(java_finds(&regex.regex, s).count())),
        // With no character outside the Basic Multilingual Plane, Java's
        // UTF-16 index is the index in code points.
        PatternFunction::RegexpInstr => Some(int_value(
            found().map_or(0, |m| char_count(&s[..m.start()]) + 1),
        )),
        PatternFunction::RegexpSubstr => found().map(|m| Value::String(m.as_str().to_owned())),
    })
}

impl JavaRegex {
    /// Checks that Java gives what racewater gives for `function` on `s`.
    ///
    /// # Errors
    ///
    /// [`NotSupported`](crate::EvalErrorKind::NotSupported) where the two
    /// may differ: see the module's documentation.
    fn check(&self, function: PatternFunction, s: &str) -> Result<(), EvalError> {
        if !function.whole() && s.chars().any(|c| c.len_utf16() == 2) {
            return Err(EvalError::not_supported(format!(
                "{function} in a string with a character outside the Basic Multilingual Plane: \
                 Java may start a match inside it, which is not checked yet"
            )));
        }
        if self.end_anchor && s.ends_with(LINE_TERMINATORS) {
            return Err(EvalError::not_supported(format!(
                "{function} with $ or \\Z in the pattern, on a string that ends with a line \
                 terminator: Java's $ also matches before it, which racewater does not follow yet"
            )));
        }
        if self.word_boundary && !s.is_ascii() {
            return Err(EvalError::not_supported(format!(
                "{function} with \\b or \\B in the pattern, on a string outside ASCII: Java 17 \
                 counts letters and digits outside ASCII as word characters there"
            )));
        }
        Ok(())
    }

    /// Group `group` of the first match in `s`, as Flink's
    /// `regexpExtract` gives it.
    ///
    /// # Errors
    ///
    /// [`NotSupported`](crate::EvalErrorKind::NotSupported) for a group
    /// inside a repeated part, where Java and racewater may keep different
    /// iterations.
    #[allow(clippy::cast_possible_truncation)]
    fn extract(&self, s: &str, group: i64) -> Result<Option<Value>, EvalError> {
        let Some(captures) = self.regex.captures(s) else {
            return Ok(None);
        };
        // Java's `(int)` cast of a `long`; a group below 0 or past the last
        // one throws in Java, which Flink turns into NULL.
        let Ok(group) = usize::try_from(group as i32) else {
            return Ok(None);
        };
        if group >= captures.len() {
            return Ok(None);
        }
        if group > 0 && self.repeated[group - 1] {
            return Err(EvalError::not_supported(format!(
                "REGEXP_EXTRACT of group {group}, which is inside a repeated part of the \
                 pattern: which repetition Java keeps is not checked yet"
            )));
        }
        Ok(captures
            .get(group)
            .map(|m| Value::String(m.as_str().to_owned())))
    }
}

/// The start and end of each match of `regex` in `s`, as Java's
/// `Matcher.find` finds them one after the other: each search starts at
/// the end of the last match, or one character after it if the match was
/// empty.
fn java_finds<'a>(regex: &'a Regex, s: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut at = Some(0);
    std::iter::from_fn(move || {
        let found = regex.find_at(s, at?)?;
        let (start, end) = (found.start(), found.end());
        at = if start < end {
            Some(end)
        } else {
            s[end..].chars().next().map(|c| end + c.len_utf8())
        };
        Some((start, end))
    })
}

/// Java's `s.replaceAll(regex, Matcher.quoteReplacement(replacement))`:
/// each match replaced with `replacement`, taken as plain text.
fn replace(regex: &Regex, s: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for (start, end) in java_finds(regex, s) {
        out.push_str(&s[last..start]);
        out.push_str(replacement);
        last = end;
    }
    out.push_str(&s[last..]);
    out
}

/// The call in one line: `($0 LIKE 'a%')`, `($0 NOT LIKE 'a!%' ESCAPE '!')`,
/// `($0 SIMILAR TO 'a+')`, and `NAME(a, b)` for the others.
pub(crate) fn write_call(
    f: &mut fmt::Formatter<'_>,
    function: PatternFunction,
    args: &[TypedExpr],
) -> fmt::Result {
    match (function, args) {
        (
            PatternFunction::Like { negated } | PatternFunction::SimilarTo { negated },
            [s, pattern, escape @ ..],
        ) => {
            let not = if negated { "NOT " } else { "" };
            write!(f, "({s} {not}{function} {pattern}")?;
            for escape in escape {
                write!(f, " ESCAPE {escape}")?;
            }
            f.write_str(")")
        }
        (function, args) => {
            write!(f, "{function}(")?;
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{arg}")?;
            }
            f.write_str(")")
        }
    }
}
