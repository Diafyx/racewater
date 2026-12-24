//! `UPPER` and `LOWER` with the results of the Java that Flink runs on.
//!
//! Flink's `BinaryStringData.toUpperCase` and `toLowerCase` change ASCII
//! letters themselves, and give any other string to Java's
//! `String.toUpperCase()` and `toLowerCase()`, with the JVM's default
//! locale. Java's results follow the Unicode version of its own release
//! (Unicode 13 for Java 17), so a table from another Unicode version may
//! differ for some characters.
//!
//! racewater takes Java's results from `java17.txt`, next to this file,
//! which the `java-strings` CI job writes: it runs
//! `compat/flink/CaseMappingResults.java` with the Java of the pinned Flink
//! image and fails if the output differs from the committed file. Each line
//! holds a code point that Java changes, its upper case and its lower case,
//! each as code points in hexadecimal joined by `.`:
//!
//! ```text
//! # locale: en-US
//! 0041 0041 0061
//! 00DF 0053.0053 00DF
//! ```
//!
//! Java maps each character on its own, except two cases, which racewater
//! handles:
//!
//! - `LOWER` of a Greek capital sigma (`Σ`) depends on the characters
//!   around it (final sigma); racewater does not support it.
//! - The Turkish, Azerbaijani and Lithuanian locales change the mapping of
//!   some letters; [`CaseTable::parse`] rejects a file recorded with them.
//!
//! ASCII strings always work. Until `java17.txt` is recorded (the committed
//! file is a placeholder with comments only), any other string is not
//! supported.
//!
//! To record it, or after a change of the Flink image or of
//! `CaseMappingResults.java`, which makes the `java-strings` job fail,
//! commit the `java17.txt` of that job's `java-strings` artifact here. Once
//! it is recorded, the compat case `string_case_unicode` runs, and leaves
//! `NOT_SUPPORTED_YET` in `tests/compat.rs`.

use std::sync::OnceLock;

use crate::error::EvalError;

/// What the Java of the pinned Flink image gives, written by the
/// `java-strings` CI job.
pub(super) const JAVA17: &str = include_str!("java17.txt");

/// The languages whose locale changes Java's case mapping.
const LOCALE_SPECIFIC: [&str; 3] = ["tr", "az", "lt"];

/// Greek capital letter sigma, whose lower case depends on its neighbours.
const CAPITAL_SIGMA: char = '\u{3a3}';

/// Upper or lower case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    /// `UPPER`.
    Upper,
    /// `LOWER`.
    Lower,
}

impl Case {
    fn name(self) -> &'static str {
        match self {
            Self::Upper => "UPPER",
            Self::Lower => "LOWER",
        }
    }

    fn ascii(self, c: char) -> char {
        match self {
            Self::Upper => c.to_ascii_uppercase(),
            Self::Lower => c.to_ascii_lowercase(),
        }
    }
}

/// Java's mapping of each character that it changes, by code point.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CaseTable {
    upper: Vec<(char, String)>,
    lower: Vec<(char, String)>,
}

impl CaseTable {
    /// Reads the text of `java17.txt`: `None` if it is not recorded yet,
    /// that is, has no `# locale:` line.
    ///
    /// # Errors
    ///
    /// A line that is not `CODE UPPER LOWER`, code points out of order, a
    /// locale that changes the mapping, or ASCII letters that Java maps
    /// otherwise than racewater's ASCII rule (which every ASCII string
    /// takes).
    pub(super) fn parse(text: &str) -> Result<Option<Self>, String> {
        let mut locale = None;
        let mut table = Self::default();
        let mut previous = None;
        for (index, line) in text.lines().enumerate() {
            if let Some(comment) = line.strip_prefix("# ") {
                locale = comment.strip_prefix("locale: ").or(locale);
                continue;
            }
            let bad = || format!("java17.txt line {}: cannot read `{line}`", index + 1);
            let fields: Vec<&str> = line.split(' ').collect();
            let [code, upper, lower] = fields.as_slice() else {
                return Err(bad());
            };
            let code = code_points(code).ok_or_else(bad)?;
            let mut chars = code.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return Err(bad());
            };
            if previous.is_some_and(|p| p >= c) {
                return Err(format!(
                    "java17.txt line {}: the code points are not in order",
                    index + 1
                ));
            }
            previous = Some(c);
            for (mapped, list) in [(upper, &mut table.upper), (lower, &mut table.lower)] {
                let mapped = code_points(mapped).ok_or_else(bad)?;
                if mapped != code {
                    list.push((c, mapped));
                }
            }
        }
        let Some(locale) = locale else {
            return Ok(None);
        };
        let language = locale.split('-').next().unwrap_or_default();
        if LOCALE_SPECIFIC.contains(&language) {
            return Err(format!(
                "java17.txt was recorded with the locale {locale}, which changes the case of \
                 some letters"
            ));
        }
        for case in [Case::Upper, Case::Lower] {
            for c in '\0'..='\x7f' {
                let ascii = case.ascii(c);
                let expected = (ascii != c).then(|| ascii.to_string());
                if table.map(case, c) != expected.as_deref() {
                    return Err(format!(
                        "java17.txt: Java's {} of {c:?} is not racewater's",
                        case.name()
                    ));
                }
            }
        }
        Ok(Some(table))
    }

    /// Java's mapping of `c`; `None` if Java leaves it as it is.
    fn map(&self, case: Case, c: char) -> Option<&str> {
        let list = match case {
            Case::Upper => &self.upper,
            Case::Lower => &self.lower,
        };
        list.binary_search_by_key(&c, |(code, _)| *code)
            .ok()
            .map(|i| list[i].1.as_str())
    }
}

/// The text of hexadecimal code points joined by `.`, such as `0053.0053`.
fn code_points(text: &str) -> Option<String> {
    text.split('.')
        .map(|hex| char::from_u32(u32::from_str_radix(hex, 16).ok()?))
        .collect()
}

/// The table of `java17.txt`: `Ok(None)` while it is not recorded.
pub(super) fn recorded() -> Result<Option<&'static CaseTable>, &'static str> {
    static TABLE: OnceLock<Result<Option<CaseTable>, String>> = OnceLock::new();
    TABLE
        .get_or_init(|| CaseTable::parse(JAVA17))
        .as_ref()
        .map(Option::as_ref)
        .map_err(String::as_str)
}

/// `UPPER(s)` or `LOWER(s)`, as Flink computes it.
///
/// # Errors
///
/// [`NotSupported`](crate::EvalErrorKind::NotSupported) for a string with a
/// character outside ASCII while `java17.txt` is not recorded, and for
/// `LOWER` of a string with `Σ`.
pub(super) fn convert(s: &str, case: Case) -> Result<String, EvalError> {
    convert_with(recorded(), s, case)
}

/// [`convert`] with the table `table`.
pub(super) fn convert_with(
    table: Result<Option<&CaseTable>, &str>,
    s: &str,
    case: Case,
) -> Result<String, EvalError> {
    if s.is_ascii() {
        return Ok(s.chars().map(|c| case.ascii(c)).collect());
    }
    let name = case.name();
    let table = match table {
        Ok(Some(table)) => table,
        Ok(None) => {
            return Err(EvalError::not_supported(format!(
                "{name} of a string with characters outside ASCII: Java's results are not \
                 recorded yet (crates/functions/src/string/java17.txt)"
            )));
        }
        Err(error) => {
            return Err(EvalError::not_supported(format!(
                "{name} of a string with characters outside ASCII: {error}"
            )));
        }
    };
    if case == Case::Lower && s.contains(CAPITAL_SIGMA) {
        return Err(EvalError::not_supported(
            "LOWER of a string with a capital sigma: Java's result depends on the characters \
             around it, which is not checked yet",
        ));
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match table.map(case, c) {
            Some(mapped) => out.push_str(mapped),
            None => out.push(c),
        }
    }
    Ok(out)
}
