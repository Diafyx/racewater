//! `racewater check`: which statements of a SQL file racewater can read.

use racewater_sql::Location;
use racewater_sql::ast::Statement;

/// What checking one file found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Report {
    /// One line per statement, in order, then a summary line.
    pub(crate) text: String,
    /// Whether racewater read every statement.
    pub(crate) all_read: bool,
}

/// Parses `sql`, the text of the file named `file`, and reports each
/// statement as `file:line:column: ...`, the form compilers use.
pub(crate) fn check(file: &str, sql: &str) -> Report {
    let results = racewater_sql::parse(sql);
    let mut lines = Vec::with_capacity(results.len() + 1);
    let mut not_read = 0;
    for result in &results {
        let line = match result {
            Ok(statement) => at(
                file,
                statement.span().start,
                &format!("ok: {}", kind(statement)),
            ),
            Err(error) => {
                not_read += 1;
                at(
                    file,
                    error.span().start,
                    &format!("not supported yet: {}", error.message()),
                )
            }
        };
        lines.push(line);
    }
    let total = results.len();
    let noun = if total == 1 {
        "statement"
    } else {
        "statements"
    };
    lines.push(format!(
        "{file}: {total} {noun}, {} read, {not_read} not supported yet\n",
        total - not_read
    ));
    Report {
        text: lines.concat(),
        all_read: not_read == 0,
    }
}

fn at(file: &str, start: Location, what: &str) -> String {
    format!("{file}:{}:{}: {what}\n", start.line, start.column)
}

/// The statement's kind, as its keywords.
fn kind(statement: &Statement) -> &'static str {
    match statement {
        Statement::CreateTable(_) => "CREATE TABLE",
        Statement::Insert(_) => "INSERT",
        Statement::Set(_) => "SET",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::check;

    #[test]
    fn every_statement_read() {
        let sql = "SET 'a' = 'b';\nCREATE TABLE t (x INT) WITH ('connector' = 'datagen');\n\
                   INSERT INTO s SELECT x FROM t";
        let report = check("job.sql", sql);
        assert_eq!(
            report.text,
            "job.sql:1:1: ok: SET\n\
             job.sql:2:1: ok: CREATE TABLE\n\
             job.sql:3:1: ok: INSERT\n\
             job.sql: 3 statements, 3 read, 0 not supported yet\n"
        );
        assert!(report.all_read);
    }

    #[test]
    fn statement_not_supported_names_line_and_column() {
        let sql = "SET 'a' = 'b';\n  SHOW TABLES";
        let report = check("job.sql", sql);
        let lines: Vec<&str> = report.text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "job.sql:1:1: ok: SET");
        let position = lines[1]
            .split_once(": not supported yet: ")
            .map(|(at, _)| at);
        assert_eq!(position, Some("job.sql:2:3"));
        assert_eq!(
            lines[2],
            "job.sql: 2 statements, 1 read, 1 not supported yet"
        );
        assert!(!report.all_read);
    }

    #[test]
    fn one_statement_is_singular() {
        let report = check("a.sql", "SET 'a' = 'b'");
        assert!(
            report
                .text
                .ends_with("a.sql: 1 statement, 1 read, 0 not supported yet\n")
        );
    }

    #[test]
    fn empty_file_has_no_statements() {
        let report = check("empty.sql", "-- only a comment\n");
        assert_eq!(
            report.text,
            "empty.sql: 0 statements, 0 read, 0 not supported yet\n"
        );
        assert!(report.all_read);
    }

    /// Every statement of every Flink syntax sample gets a line with its
    /// position, and each one racewater cannot read says so.
    #[test]
    fn every_syntax_sample_reports_each_statement() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/syntax");
        let mut samples = 0;
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            if path.extension().is_none_or(|e| e != "sql") {
                continue;
            }
            samples += 1;
            let sql = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
            let report = check("sample.sql", &sql);
            let results = racewater_sql::parse(&sql);
            let lines: Vec<&str> = report.text.lines().collect();
            assert_eq!(lines.len(), results.len() + 1, "{}", path.display());
            for (line, result) in lines.iter().zip(&results) {
                if let Err(error) = result {
                    let start = error.span().start;
                    let expected = format!(
                        "sample.sql:{}:{}: not supported yet: ",
                        start.line, start.column
                    );
                    assert!(line.starts_with(&expected), "{}: {line}", path.display());
                }
            }
            assert_eq!(report.all_read, results.iter().all(Result::is_ok));
        }
        assert_eq!(samples, 25);
    }
}
