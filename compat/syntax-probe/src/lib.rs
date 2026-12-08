//! Measures how much Flink SQL syntax sqlparser-rs parses.
//!
//! Each sample in `compat/syntax` is parsed with every sqlparser dialect.
//! A sample *parses* with a dialect when sqlparser accepts it without an
//! error. It *round-trips* when the parsed statements, printed back, give the
//! same tokens as the sample: nothing was lost or changed on the way. The
//! difference matters: sqlparser reads Flink's `/*+ OPTIONS(...) */` hint as
//! a comment, so a query with a hint parses but loses the hint.
//!
//! The test in `tests/coverage.rs` writes the result to
//! `compat/syntax/COVERAGE.md` and fails when that file is out of date.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use sqlparser::dialect::{Dialect, dialect_from_str};
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

/// Every dialect name `dialect_from_str` knows in sqlparser 0.64.
pub const DIALECTS: [&str; 16] = [
    "generic",
    "ansi",
    "bigquery",
    "clickhouse",
    "databricks",
    "duckdb",
    "hive",
    "mssql",
    "mysql",
    "oracle",
    "postgresql",
    "redshift",
    "snowflake",
    "spark",
    "sqlite",
    "teradata",
];

/// One Flink SQL sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// The file name without `.sql`, for example `01_create_table_watermark`.
    pub name: String,
    /// The `-- feature:` line: what the sample shows.
    pub feature: String,
    /// The `-- docs:` line: the Flink 2.3 docs page the sample follows.
    pub docs: String,
    /// The whole file, header comments included.
    pub sql: String,
}

/// How one dialect handles one sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// sqlparser rejects the sample, with this error.
    Fails(String),
    /// sqlparser accepts the sample, but printing it back changes it.
    Changes,
    /// sqlparser accepts the sample and prints it back unchanged.
    RoundTrips,
}

/// Reads every `.sql` file in `dir`, sorted by name.
///
/// # Errors
///
/// Fails when the folder or a file cannot be read, or when a file does not
/// start with a `-- feature:` line and a `-- docs:` line.
pub fn load(dir: &Path) -> io::Result<Vec<Sample>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "sql") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut samples = Vec::new();
    for path in paths {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sql = fs::read_to_string(&path)?;
        samples.push(parse_sample(name, sql)?);
    }
    Ok(samples)
}

fn parse_sample(name: String, sql: String) -> io::Result<Sample> {
    let mut lines = sql.lines();
    let header = |line: Option<&str>, key: &str| {
        line.and_then(|l| l.strip_prefix(key))
            .map(str::to_owned)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{name}.sql: line `{key}...` is missing"),
                )
            })
    };
    let feature = header(lines.next(), "-- feature: ")?;
    let docs = header(lines.next(), "-- docs: ")?;
    Ok(Sample {
        name,
        feature,
        docs,
        sql,
    })
}

/// Parses `sql` with `dialect` and checks that it round-trips.
#[must_use]
pub fn probe(dialect: &dyn Dialect, sql: &str) -> Outcome {
    let statements = match Parser::parse_sql(dialect, sql) {
        Ok(statements) => statements,
        Err(e) => return Outcome::Fails(e.to_string()),
    };
    let printed = statements
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(";\n");
    match (tokens(dialect, sql), tokens(dialect, &printed)) {
        (Some(input), Some(output)) if input == output => Outcome::RoundTrips,
        _ => Outcome::Changes,
    }
}

/// The tokens of `sql` in a form that ignores layout: no spaces, no `--`
/// comments, no final `;`, and unquoted words in upper case. Block comments
/// stay, because Flink's hints are block comments.
fn tokens(dialect: &dyn Dialect, sql: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for token in Tokenizer::new(dialect, sql).tokenize().ok()? {
        match token {
            Token::EOF
            | Token::Whitespace(
                Whitespace::Space
                | Whitespace::Newline
                | Whitespace::Tab
                | Whitespace::SingleLineComment { .. },
            ) => {}
            Token::Whitespace(Whitespace::MultiLineComment(text)) => {
                out.push(format!("/*{}*/", squeeze(&text)));
            }
            Token::Word(word) if word.quote_style.is_none() => out.push(word.value.to_uppercase()),
            other => out.push(other.to_string()),
        }
    }
    while out.last().is_some_and(|t| t == ";") {
        out.pop();
    }
    Some(out)
}

/// Removes all whitespace, so `/*+ OPTIONS('a' = 'b') */` and
/// `/*+OPTIONS('a'='b')*/` compare equal.
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Every sample probed with every dialect, in the order of [`DIALECTS`].
#[must_use]
pub fn probe_all(samples: &[Sample]) -> Vec<Vec<Outcome>> {
    samples
        .iter()
        .map(|sample| {
            DIALECTS
                .iter()
                .map(|name| match dialect_from_str(name) {
                    Some(dialect) => probe(dialect.as_ref(), &sample.sql),
                    None => Outcome::Fails(format!("sqlparser has no dialect named {name}")),
                })
                .collect()
        })
        .collect()
}

/// The coverage report, as Markdown.
#[must_use]
pub fn report(samples: &[Sample], outcomes: &[Vec<Outcome>], sqlparser_version: &str) -> String {
    let total = samples.len();
    let mut md = String::new();
    md.push_str("# Flink SQL syntax coverage of sqlparser-rs\n\n");
    let _ = write!(
        md,
        "Generated by `compat/syntax-probe` from the samples in this folder, \
         with sqlparser {sqlparser_version}. Do not edit it by hand: CI fails \
         when it differs from the probe's result. To update it, run:\n\n\
         ```sh\nRACEWATER_BLESS=1 cargo test -p syntax-probe\n```\n\n"
    );
    md.push_str(
        "A sample **parses** with a dialect when sqlparser accepts it without \
         an error. It **round-trips** when the parsed statements, printed \
         back, give the same tokens as the sample, so nothing was lost or \
         changed. Layout, `--` comments, a final `;` and the case of unquoted \
         words are ignored.\n\n",
    );

    md.push_str("## By dialect\n\n");
    md.push_str("| Dialect | Parses | Round-trips |\n| --- | --- | --- |\n");
    for (i, dialect) in DIALECTS.iter().enumerate() {
        let parses = outcomes
            .iter()
            .filter(|row| !matches!(row[i], Outcome::Fails(_)))
            .count();
        let round_trips = outcomes
            .iter()
            .filter(|row| row[i] == Outcome::RoundTrips)
            .count();
        let _ = writeln!(
            md,
            "| {dialect} | {parses} of {total} | {round_trips} of {total} |"
        );
    }
    let any_parse = outcomes
        .iter()
        .filter(|row| row.iter().any(|o| !matches!(o, Outcome::Fails(_))))
        .count();
    let any_round_trip = outcomes
        .iter()
        .filter(|row| row.contains(&Outcome::RoundTrips))
        .count();
    let _ = writeln!(
        md,
        "| any dialect | {any_parse} of {total} | {any_round_trip} of {total} |"
    );

    md.push_str("\n## By sample\n\n");
    md.push_str(
        "| Sample | Feature | Round-trips with | Parses, but changes it, with | Error with the generic dialect |\n\
         | --- | --- | --- | --- | --- |\n",
    );
    for (sample, row) in samples.iter().zip(outcomes) {
        let pick = |want: &Outcome| {
            let names: Vec<&str> = DIALECTS
                .iter()
                .zip(row)
                .filter(|(_, o)| *o == want)
                .map(|(d, _)| *d)
                .collect();
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            }
        };
        let generic_error = match &row[0] {
            Outcome::Fails(e) => cell(e),
            _ => "none".to_owned(),
        };
        let _ = writeln!(
            md,
            "| [{}]({}.sql) | {} | {} | {} | {} |",
            sample.name,
            sample.name,
            cell(&sample.feature),
            pick(&Outcome::RoundTrips),
            pick(&Outcome::Changes),
            generic_error
        );
    }
    md
}

/// Makes text safe inside a Markdown table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlparser::dialect::GenericDialect;

    #[test]
    fn plain_select_round_trips() {
        let sql = "-- a comment\nselect a,  b\nFROM t;";
        assert_eq!(probe(&GenericDialect {}, sql), Outcome::RoundTrips);
    }

    #[test]
    fn lost_hint_is_a_change() {
        let sql = "SELECT * FROM t /*+ OPTIONS('k' = 'v') */";
        assert_eq!(probe(&GenericDialect {}, sql), Outcome::Changes);
    }

    #[test]
    fn syntax_error_is_a_failure() {
        assert!(matches!(
            probe(&GenericDialect {}, "SELECT FROM WHERE"),
            Outcome::Fails(_)
        ));
    }

    #[test]
    fn every_dialect_name_is_known() {
        for name in DIALECTS {
            assert!(dialect_from_str(name).is_some(), "{name}");
        }
    }

    #[test]
    fn sample_needs_both_header_lines() {
        let ok = parse_sample("s".into(), "-- feature: f\n-- docs: d\nSELECT 1".into());
        assert_eq!(
            ok.map(|s| (s.feature, s.docs)).ok(),
            Some(("f".into(), "d".into()))
        );
        assert!(parse_sample("s".into(), "-- feature: f\nSELECT 1".into()).is_err());
        assert!(parse_sample("s".into(), "SELECT 1".into()).is_err());
    }

    #[test]
    fn report_counts_and_escapes() {
        let samples = vec![Sample {
            name: "x".into(),
            feature: "a | b".into(),
            docs: String::new(),
            sql: String::new(),
        }];
        let mut row = vec![Outcome::RoundTrips; DIALECTS.len()];
        row[0] = Outcome::Fails("bad | token".into());
        row[1] = Outcome::Changes;
        let md = report(&samples, &[row], "0.0.0");
        assert!(md.contains("| generic | 0 of 1 | 0 of 1 |"));
        assert!(md.contains("| ansi | 1 of 1 | 0 of 1 |"));
        assert!(md.contains("| any dialect | 1 of 1 | 1 of 1 |"));
        assert!(md.contains("| a \\| b |"));
        assert!(md.contains("bad \\| token |"));
    }
}
