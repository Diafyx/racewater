//! Feeds arbitrary text to `racewater_sql::parse`.
//!
//! The parser must never panic, whatever the text. It must also keep these
//! promises, which a panic here reports as a crash:
//!
//! - every statement and every error has a span inside the text, with lines
//!   and columns from 1 and the start not after the end;
//! - every error has a message, and printing the error works;
//! - there are never more results than statements the `;` could separate.
//!
//! Input that is not UTF-8 is rejected, so it never enters the corpus.

#![no_main]

use libfuzzer_sys::{Corpus, fuzz_target};
use racewater_sql::{Location, parse};

fuzz_target!(|data: &[u8]| -> Corpus {
    match std::str::from_utf8(data) {
        Ok(sql) => {
            check(sql);
            Corpus::Keep
        }
        Err(_) => Corpus::Reject,
    }
});

fn check(sql: &str) {
    // The number of characters on each line. Positions count lines at `\n`
    // only, and columns in characters, as sqlparser does.
    let lines: Vec<u64> = sql
        .split('\n')
        .map(|line| u64::try_from(line.chars().count()).unwrap_or(u64::MAX))
        .collect();
    let results = parse(sql);
    let separators = sql.matches(';').count();
    assert!(
        results.len() <= separators + 1,
        "{} results from text with {separators} `;`",
        results.len()
    );
    for result in &results {
        let span = match result {
            Ok(statement) => statement.span(),
            Err(error) => {
                assert_ne!(error.message(), "", "an error without a message");
                assert_ne!(error.to_string(), "");
                error.span()
            }
        };
        assert!(
            span.start <= span.end && inside(span.start, &lines) && inside(span.end, &lines),
            "span {span:?} is not inside the text, whose lines have {lines:?} characters"
        );
    }
}

/// Whether `at` is in the text: on one of its lines, at most just after the
/// line's last character.
fn inside(at: Location, lines: &[u64]) -> bool {
    at.column >= 1
        && at
            .line
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| lines.get(index))
            .is_some_and(|length| at.column <= length.saturating_add(1))
}
