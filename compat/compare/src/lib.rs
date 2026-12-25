//! Compares racewater's output with the rows that Apache Flink printed.
//!
//! Each case in `compat/cases` has an `expected.txt`, written by
//! `compat/flink/record.sh`: three header comment lines, then the rows that
//! Flink's `print` sink wrote, one per line, for example `+I[1, abc, null]`.
//! [`read_expected`] and [`parse_expected`] read that file, and
//! [`actual_rows`] splits racewater's print output into rows.
//! [`compare_append_only`] then checks the two under the compatibility
//! contract (DESIGN section 3) for append-only queries: the rows must be
//! equal as a multiset. Their order does not matter, but a row that appears
//! twice must appear twice on both sides.
//!
//! Rows are compared as text, byte for byte. Nothing is trimmed: `CHAR`
//! values keep their padding spaces, and a value printed another way, such
//! as `1.0` for `1`, makes a different row.
//!
//! Updating queries are not compared yet. Their contract compares the final
//! table, after every change is applied, and the changelog kinds, so they
//! need a second function that applies the `+I`, `-U`, `+U` and `-D` rows
//! first. Until then [`compare_append_only`] refuses expected rows of any
//! kind but `+I`, so an updating case cannot pass by mistake.
//!
//! ```
//! use compare::{actual_rows, compare_append_only, parse_expected};
//!
//! let expected = parse_expected(
//!     "# Recorded from Apache Flink by compat/flink/record.sh. Do not edit.\n\
//!      # flink: 2.3.1\n\
//!      # image: flink:2.3.1\n\
//!      +I[1, a]\n\
//!      +I[2, b]\n",
//! )
//! .unwrap();
//! let actual = actual_rows("+I[2, b]\n+I[1, a]\n");
//! assert_eq!(compare_append_only(&expected.rows, &actual), Ok(()));
//! ```

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

/// The first line of every `expected.txt`, as `compat/flink/record.sh`
/// writes it.
pub const HEADER_NOTE: &str =
    "# Recorded from Apache Flink by compat/flink/record.sh. Do not edit.";

/// The start of the second header line, followed by the Flink version.
const FLINK_PREFIX: &str = "# flink: ";

/// The start of the third header line, followed by the Docker image.
const IMAGE_PREFIX: &str = "# image: ";

/// The row kinds that Flink's `print` sink writes before each row: insert,
/// update before, update after and delete.
const ROW_KINDS: [&str; 4] = ["+I", "-U", "+U", "-D"];

/// The contents of one `expected.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    /// The Flink version from the `# flink:` line, for example `2.3.1`.
    pub flink_version: String,
    /// The Docker image from the `# image:` line, with its digest.
    pub image: String,
    /// The rows, in the order Flink printed them, for example `+I[1, abc]`.
    pub rows: Vec<String>,
}

/// Why an `expected.txt` could not be read.
#[derive(Debug)]
pub enum ExpectedError {
    /// The file could not be read.
    Io(io::Error),
    /// A header line is missing or not what the recorder writes.
    Header {
        /// The line number, counted from 1.
        line: usize,
        /// What the line should be.
        want: &'static str,
        /// The line found there, or `None` at the end of the file.
        found: Option<String>,
    },
    /// A line after the header is not a print row.
    Row {
        /// The line number, counted from 1.
        line: usize,
        /// The line found there.
        text: String,
    },
    /// The file has a header but no rows. The recorder never writes such a
    /// file, and comparing with it would pass for an engine that prints
    /// nothing.
    NoRows,
}

impl fmt::Display for ExpectedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read the file: {e}"),
            Self::Header {
                line,
                want,
                found: Some(found),
            } => write!(f, "line {line}: expected {want}, found {found:?}"),
            Self::Header {
                line,
                want,
                found: None,
            } => write!(f, "line {line}: expected {want}, found the end of the file"),
            Self::Row { line, text } => write!(
                f,
                "line {line}: expected a print row such as `+I[1, abc]`, found {text:?}"
            ),
            Self::NoRows => write!(f, "the file has no rows"),
        }
    }
}

impl Error for ExpectedError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ExpectedError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Whether `line` is a row as Flink's `print` sink writes it: a row kind
/// (`+I`, `-U`, `+U` or `-D`), then the values in square brackets.
#[must_use]
pub fn is_print_row(line: &str) -> bool {
    line.ends_with(']')
        && ROW_KINDS
            .iter()
            .any(|kind| line.strip_prefix(kind).is_some_and(|r| r.starts_with('[')))
}

/// Reads the `expected.txt` at `path`. See [`parse_expected`].
///
/// # Errors
///
/// Fails when the file cannot be read, or for the reasons
/// [`parse_expected`] gives.
pub fn read_expected(path: &Path) -> Result<Expected, ExpectedError> {
    parse_expected(&fs::read_to_string(path)?)
}

/// Reads the text of an `expected.txt`.
///
/// The header must be exactly what `compat/flink/record.sh` writes: the
/// line [`HEADER_NOTE`], then `# flink: <version>`, then
/// `# image: <image>`, each with a value. Every later line must be a print
/// row (see [`is_print_row`]), and there must be at least one. The rows are
/// kept as they are, spaces included.
///
/// # Errors
///
/// Fails when a header line is missing or different, when a later line is
/// not a print row, or when there are no rows.
pub fn parse_expected(text: &str) -> Result<Expected, ExpectedError> {
    let mut lines = text.lines();
    let note = lines.next();
    if note != Some(HEADER_NOTE) {
        return Err(ExpectedError::Header {
            line: 1,
            want: "the recorder's note",
            found: note.map(str::to_owned),
        });
    }
    let flink_version = header_value(lines.next(), 2, FLINK_PREFIX, "a `# flink: <version>` line")?;
    let image = header_value(lines.next(), 3, IMAGE_PREFIX, "a `# image: <image>` line")?;
    let mut rows = Vec::new();
    for (index, line) in lines.enumerate() {
        if !is_print_row(line) {
            return Err(ExpectedError::Row {
                line: index + 4,
                text: line.to_owned(),
            });
        }
        rows.push(line.to_owned());
    }
    if rows.is_empty() {
        return Err(ExpectedError::NoRows);
    }
    Ok(Expected {
        flink_version,
        image,
        rows,
    })
}

/// The value of a header line that starts with `prefix`.
fn header_value(
    found: Option<&str>,
    line: usize,
    prefix: &str,
    want: &'static str,
) -> Result<String, ExpectedError> {
    match found.and_then(|f| f.strip_prefix(prefix)) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_owned()),
        _ => Err(ExpectedError::Header {
            line,
            want,
            found: found.map(str::to_owned),
        }),
    }
}

/// Splits racewater's print output into rows: one row per line, with the
/// line ending (`\n` or `\r\n`) removed and nothing else changed.
///
/// No line is skipped or checked, so a line that is not a row shows up as
/// an extra row in [`compare_append_only`].
#[must_use]
pub fn actual_rows(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// A row and how many times it is missing or extra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowCount {
    /// The row, for example `+I[1, abc]`.
    pub row: String,
    /// How many more times one side has it than the other. Never 0.
    pub count: usize,
}

/// How racewater's rows differ from Flink's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// The expected rows hold a row that is not an insert (`+I`), so the
    /// query is updating, and append-only comparison does not apply.
    NotAppendOnly {
        /// The first expected row that is not an insert.
        row: String,
    },
    /// The rows are not equal as a multiset. Both lists are sorted by row
    /// text, and at least one of them is not empty.
    Rows {
        /// Rows that Flink printed more often than racewater.
        missing: Vec<RowCount>,
        /// Rows that racewater printed more often than Flink.
        extra: Vec<RowCount>,
    },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAppendOnly { row } => write!(
                f,
                "the expected row {row:?} is not an insert (+I): the query is updating, \
                 and only append-only results can be compared"
            ),
            Self::Rows { missing, extra } => {
                write!(
                    f,
                    "racewater's rows differ from Flink's: {} missing, {} extra",
                    total(missing),
                    total(extra)
                )?;
                write_rows(
                    f,
                    "missing, printed by Flink but not by racewater:",
                    missing,
                )?;
                write_rows(f, "extra, printed by racewater but not by Flink:", extra)
            }
        }
    }
}

impl Error for Mismatch {}

/// The number of rows in `rows`, repeats included.
fn total(rows: &[RowCount]) -> usize {
    rows.iter().map(|r| r.count).sum()
}

/// One section of the report, left out when `rows` is empty.
fn write_rows(f: &mut fmt::Formatter<'_>, title: &str, rows: &[RowCount]) -> fmt::Result {
    if rows.is_empty() {
        return Ok(());
    }
    write!(f, "\n{title}")?;
    for RowCount { row, count } in rows {
        write!(f, "\n  {count} x {row:?}")?;
    }
    Ok(())
}

/// Compares the rows of an append-only query: `expected` from Flink,
/// `actual` from racewater.
///
/// The rows must be equal as a multiset: the order is ignored, and each row
/// must appear the same number of times on both sides. Rows are compared
/// byte for byte.
///
/// # Errors
///
/// [`Mismatch::NotAppendOnly`] when an expected row is not an insert (`+I`),
/// and [`Mismatch::Rows`] with the missing and extra rows when the two
/// differ. Its [`Display`](fmt::Display) is a report for a test failure.
pub fn compare_append_only<E, A>(expected: &[E], actual: &[A]) -> Result<(), Mismatch>
where
    E: AsRef<str>,
    A: AsRef<str>,
{
    if let Some(row) = expected
        .iter()
        .map(AsRef::as_ref)
        .find(|row| !row.starts_with("+I["))
    {
        return Err(Mismatch::NotAppendOnly {
            row: row.to_owned(),
        });
    }
    let expected = counts(expected);
    let actual = counts(actual);
    let missing = surplus(&expected, &actual);
    let extra = surplus(&actual, &expected);
    if missing.is_empty() && extra.is_empty() {
        Ok(())
    } else {
        Err(Mismatch::Rows { missing, extra })
    }
}

/// How many times each row appears.
fn counts<R: AsRef<str>>(rows: &[R]) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for row in rows {
        *counts.entry(row.as_ref()).or_insert(0) += 1;
    }
    counts
}

/// The rows that `more` has more often than `fewer`, sorted by row text.
fn surplus(more: &BTreeMap<&str, usize>, fewer: &BTreeMap<&str, usize>) -> Vec<RowCount> {
    more.iter()
        .filter_map(|(row, &n)| {
            let m = fewer.get(row).copied().unwrap_or(0);
            (n > m).then(|| RowCount {
                row: (*row).to_owned(),
                count: n - m,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(rows: &str) -> String {
        format!("{HEADER_NOTE}\n# flink: 2.3.1\n# image: flink:2.3.1@sha256:ab\n{rows}")
    }

    fn row_count(row: &str, count: usize) -> RowCount {
        RowCount {
            row: row.to_owned(),
            count,
        }
    }

    #[test]
    fn parses_the_header_and_keeps_the_rows() {
        let expected = parse_expected(&file("+I[1, a]\n+I[2, b  , null]\n")).unwrap();
        assert_eq!(
            expected,
            Expected {
                flink_version: "2.3.1".to_owned(),
                image: "flink:2.3.1@sha256:ab".to_owned(),
                rows: vec!["+I[1, a]".to_owned(), "+I[2, b  , null]".to_owned()],
            }
        );
    }

    #[test]
    fn parses_crlf_and_a_missing_last_newline() {
        let text = file("+I[1, a]\n+I[2, b]").replace('\n', "\r\n");
        let expected = parse_expected(&text).unwrap();
        assert_eq!(expected.flink_version, "2.3.1");
        assert_eq!(expected.rows, ["+I[1, a]", "+I[2, b]"]);
    }

    #[test]
    fn keeps_every_row_kind() {
        let expected = parse_expected(&file("+I[1]\n-U[1]\n+U[2]\n-D[2]\n")).unwrap();
        assert_eq!(expected.rows, ["+I[1]", "-U[1]", "+U[2]", "-D[2]"]);
    }

    #[test]
    fn rejects_a_wrong_or_missing_note() {
        let err = parse_expected("# something else\n").unwrap_err();
        assert!(matches!(
            &err,
            ExpectedError::Header { line: 1, found: Some(f), .. } if f == "# something else"
        ));
        assert_eq!(
            err.to_string(),
            "line 1: expected the recorder's note, found \"# something else\""
        );
        let err = parse_expected("").unwrap_err();
        assert!(matches!(
            err,
            ExpectedError::Header {
                line: 1,
                found: None,
                ..
            }
        ));
        assert_eq!(
            err.to_string(),
            "line 1: expected the recorder's note, found the end of the file"
        );
    }

    #[test]
    fn rejects_a_wrong_or_empty_version_line() {
        for second in ["# version: 2.3.1", "# flink: ", "# flink:   ", "+I[1]"] {
            let err = parse_expected(&format!("{HEADER_NOTE}\n{second}\n")).unwrap_err();
            assert!(
                matches!(&err, ExpectedError::Header { line: 2, found: Some(f), .. } if f == second),
                "{second}: {err}"
            );
        }
        let err = parse_expected(&format!("{HEADER_NOTE}\n")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "line 2: expected a `# flink: <version>` line, found the end of the file"
        );
    }

    #[test]
    fn rejects_a_wrong_or_missing_image_line() {
        let head = format!("{HEADER_NOTE}\n# flink: 2.3.1\n");
        let err = parse_expected(&format!("{head}+I[1]\n")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "line 3: expected a `# image: <image>` line, found \"+I[1]\""
        );
        let err = parse_expected(&head).unwrap_err();
        assert!(matches!(
            err,
            ExpectedError::Header {
                line: 3,
                found: None,
                ..
            }
        ));
    }

    #[test]
    fn rejects_a_line_that_is_not_a_row() {
        for bad in [
            "# a fourth comment",
            "",
            "+I[1",
            "+X[1]",
            "1> +I[1]",
            "+I(1)",
            "+I",
        ] {
            let err = parse_expected(&file(&format!("+I[1]\n{bad}\n"))).unwrap_err();
            assert!(
                matches!(&err, ExpectedError::Row { line: 5, text } if text == bad),
                "{bad:?}: {err}"
            );
        }
        let err = parse_expected(&file("+I[1]\n \n")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "line 5: expected a print row such as `+I[1, abc]`, found \" \""
        );
    }

    #[test]
    fn rejects_a_file_without_rows() {
        let err = parse_expected(&file("")).unwrap_err();
        assert!(matches!(err, ExpectedError::NoRows));
        assert_eq!(err.to_string(), "the file has no rows");
        assert!(err.source().is_none());
    }

    #[test]
    fn reports_a_file_that_cannot_be_read() {
        let missing = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-expected.txt");
        let err = read_expected(&missing).unwrap_err();
        assert!(matches!(err, ExpectedError::Io(_)));
        assert!(err.to_string().starts_with("cannot read the file: "));
        assert!(err.source().is_some());
    }

    #[test]
    fn recognises_print_rows() {
        for row in [
            "+I[]",
            "+I[1, abc]",
            "-U[1]",
            "+U[1]",
            "-D[null]",
            "+I[[1, 2]]",
        ] {
            assert!(is_print_row(row), "{row}");
        }
        for line in [
            "", "+I", "+I[", "-I[1]", "+D[1]", "I[1]", " +I[1]", "+I[1] ",
        ] {
            assert!(!is_print_row(line), "{line:?}");
        }
    }

    #[test]
    fn splits_actual_output_into_lines_unchanged() {
        assert_eq!(
            actual_rows("+I[1, a  ]\r\n+I[2]\n\n"),
            ["+I[1, a  ]", "+I[2]", ""]
        );
        assert_eq!(actual_rows("+I[1]"), ["+I[1]"]);
        assert_eq!(actual_rows(""), Vec::<&str>::new());
    }

    #[test]
    fn equal_outputs_match() {
        let rows = ["+I[1, a]", "+I[2, b]"];
        assert_eq!(compare_append_only(&rows, &rows), Ok(()));
    }

    #[test]
    fn a_different_order_matches() {
        assert_eq!(
            compare_append_only(&["+I[1]", "+I[2]", "+I[3]"], &["+I[3]", "+I[1]", "+I[2]"]),
            Ok(())
        );
    }

    #[test]
    fn empty_outputs_match() {
        let none: [&str; 0] = [];
        assert_eq!(compare_append_only(&none, &none), Ok(()));
    }

    #[test]
    fn reports_a_missing_row() {
        let err = compare_append_only(&["+I[1]", "+I[2]"], &["+I[1]"]).unwrap_err();
        assert_eq!(
            err,
            Mismatch::Rows {
                missing: vec![row_count("+I[2]", 1)],
                extra: vec![],
            }
        );
        assert_eq!(
            err.to_string(),
            "racewater's rows differ from Flink's: 1 missing, 0 extra\n\
             missing, printed by Flink but not by racewater:\n  1 x \"+I[2]\""
        );
    }

    #[test]
    fn reports_an_extra_row() {
        let err = compare_append_only(&["+I[1]"], &["+I[1]", "-D[1]"]).unwrap_err();
        assert_eq!(
            err,
            Mismatch::Rows {
                missing: vec![],
                extra: vec![row_count("-D[1]", 1)],
            }
        );
        assert_eq!(
            err.to_string(),
            "racewater's rows differ from Flink's: 0 missing, 1 extra\n\
             extra, printed by racewater but not by Flink:\n  1 x \"-D[1]\""
        );
    }

    #[test]
    fn counts_repeated_rows() {
        let err = compare_append_only(
            &["+I[1]", "+I[1]", "+I[1]", "+I[2]"],
            &["+I[1]", "+I[2]", "+I[2]", "+I[2]"],
        )
        .unwrap_err();
        assert_eq!(
            err,
            Mismatch::Rows {
                missing: vec![row_count("+I[1]", 2)],
                extra: vec![row_count("+I[2]", 2)],
            }
        );
        assert_eq!(
            err.to_string(),
            "racewater's rows differ from Flink's: 2 missing, 2 extra\n\
             missing, printed by Flink but not by racewater:\n  2 x \"+I[1]\"\n\
             extra, printed by racewater but not by Flink:\n  2 x \"+I[2]\""
        );
    }

    #[test]
    fn a_row_once_instead_of_twice_is_missing() {
        assert_eq!(
            compare_append_only(&["+I[1]", "+I[1]"], &["+I[1]"]),
            Err(Mismatch::Rows {
                missing: vec![row_count("+I[1]", 1)],
                extra: vec![],
            })
        );
    }

    #[test]
    fn sorts_the_report_by_row_text() {
        let err =
            compare_append_only(&["+I[c]", "+I[a]", "+I[b]"], &["+I[z]", "+I[y]"]).unwrap_err();
        let Mismatch::Rows { missing, extra } = err else {
            panic!("expected Rows, got {err:?}");
        };
        assert_eq!(
            missing,
            [
                row_count("+I[a]", 1),
                row_count("+I[b]", 1),
                row_count("+I[c]", 1)
            ]
        );
        assert_eq!(extra, [row_count("+I[y]", 1), row_count("+I[z]", 1)]);
    }

    #[test]
    fn compares_byte_for_byte() {
        let err = compare_append_only(&["+I[1, a  ]"], &["+I[1, a]"]).unwrap_err();
        assert_eq!(
            err,
            Mismatch::Rows {
                missing: vec![row_count("+I[1, a  ]", 1)],
                extra: vec![row_count("+I[1, a]", 1)],
            }
        );
    }

    #[test]
    fn empty_actual_output_misses_every_row() {
        let none: [&str; 0] = [];
        assert_eq!(
            compare_append_only(&["+I[1]"], &none),
            Err(Mismatch::Rows {
                missing: vec![row_count("+I[1]", 1)],
                extra: vec![],
            })
        );
    }

    #[test]
    fn refuses_updating_expected_rows() {
        let err = compare_append_only(&["+I[1]", "-U[1]", "+U[2]"], &["+I[2]"]).unwrap_err();
        assert_eq!(
            err,
            Mismatch::NotAppendOnly {
                row: "-U[1]".to_owned()
            }
        );
        assert_eq!(
            err.to_string(),
            "the expected row \"-U[1]\" is not an insert (+I): the query is updating, \
             and only append-only results can be compared"
        );
    }

    #[test]
    fn accepts_owned_and_borrowed_rows() {
        let expected = vec!["+I[1]".to_owned()];
        assert_eq!(
            compare_append_only(&expected, &actual_rows("+I[1]\n")),
            Ok(())
        );
    }
}
