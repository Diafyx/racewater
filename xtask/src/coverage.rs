//! `cargo xtask diff-coverage`: every changed line that the coverage report
//! measures must have run in the tests.
//!
//! The report is the lcov file that `cargo xtask coverage` writes. Lines the
//! report does not measure (comments, blank lines, files outside the gate)
//! do not count.

use std::collections::BTreeMap;
use std::env;
use std::fs;

use crate::step::git;

/// Where `coverage` writes its report.
pub(crate) const LCOV_PATH: &str = "target/lcov.info";

/// For each file, relative to the workspace root: line number to hit count.
type Hits = BTreeMap<String, BTreeMap<u32, u64>>;

/// For each file: the line numbers that the change added or modified.
type Changed = BTreeMap<String, Vec<u32>>;

/// Reads the `SF` (source file) and `DA` (line, hits) records of an lcov
/// report. A line listed twice, as generic code can be, adds up its hits.
fn parse_lcov(text: &str, root: &str) -> Result<Hits, String> {
    let mut hits = Hits::new();
    let mut file: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let bad = || format!("{LCOV_PATH} line {}: cannot read `{line}`", index + 1);
        if let Some(path) = line.strip_prefix("SF:") {
            let path = path.replace('\\', "/");
            let relative = path
                .strip_prefix(root)
                .and_then(|p| p.strip_prefix('/'))
                .unwrap_or(&path);
            file = Some(relative.to_owned());
        } else if let Some(record) = line.strip_prefix("DA:") {
            let mut fields = record.split(',');
            let (Some(number), Some(count)) = (fields.next(), fields.next()) else {
                return Err(bad());
            };
            let number: u32 = number.parse().map_err(|_| bad())?;
            let count: u64 = count.parse().map_err(|_| bad())?;
            let file = file.as_ref().ok_or_else(bad)?;
            let entry = hits
                .entry(file.clone())
                .or_default()
                .entry(number)
                .or_default();
            *entry = entry.saturating_add(count);
        } else if line == "end_of_record" {
            file = None;
        }
    }
    Ok(hits)
}

/// Reads the new-side line numbers of a `git diff -U0` with `b/` paths.
///
/// Hunk headers give how many lines follow, so a changed line whose text
/// looks like a header is never read as one.
fn parse_diff(text: &str) -> Result<Changed, String> {
    let mut changed = Changed::new();
    let mut file: Option<String> = None;
    let mut remaining: u64 = 0;
    for line in text.lines() {
        if remaining > 0 {
            if line.starts_with(['+', '-', ' ']) {
                remaining -= 1;
            }
            continue;
        }
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_owned);
        } else if let Some(header) = line.strip_prefix("@@ ") {
            let bad = || format!("cannot read the diff hunk header `{line}`");
            let mut ranges = header.split(' ');
            let (Some(old), Some(new)) = (ranges.next(), ranges.next()) else {
                return Err(bad());
            };
            let (_, old_count) = range(old.strip_prefix('-').ok_or_else(bad)?).ok_or_else(bad)?;
            let (start, new_count) =
                range(new.strip_prefix('+').ok_or_else(bad)?).ok_or_else(bad)?;
            remaining = u64::from(old_count) + u64::from(new_count);
            if let Some(file) = &file {
                changed
                    .entry(file.clone())
                    .or_default()
                    .extend(start..start + new_count);
            }
        }
    }
    Ok(changed)
}

/// Reads `start,count` or `start`, which means a count of 1.
fn range(text: &str) -> Option<(u32, u32)> {
    match text.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// The changed lines that the report measures, and those of them that never
/// ran.
fn uncovered(hits: &Hits, changed: &Changed) -> (usize, Vec<String>) {
    let mut measured = 0;
    let mut missed = Vec::new();
    for (file, lines) in changed {
        let Some(counts) = hits.get(file) else {
            continue;
        };
        for line in lines {
            match counts.get(line) {
                Some(0) => {
                    measured += 1;
                    missed.push(format!("{file}:{line}"));
                }
                Some(_) => measured += 1,
                None => {}
            }
        }
    }
    (measured, missed)
}

/// `cargo xtask diff-coverage --compare <REF>`: checks the lines changed since
/// the merge base with `compare`.
pub(crate) fn check(compare: &str) -> Result<String, String> {
    let root = env::current_dir()
        .map_err(|e| format!("could not read the current directory: {e}"))?
        .to_string_lossy()
        .replace('\\', "/");
    let report = fs::read_to_string(LCOV_PATH).map_err(|e| {
        format!("could not read {LCOV_PATH} ({e}); run `cargo xtask coverage` first")
    })?;
    let hits = parse_lcov(&report, &root)?;
    let range = format!("{compare}...HEAD");
    let diff = git(&[
        "-c",
        "core.quotePath=false",
        "diff",
        "-U0",
        "--no-color",
        "--no-ext-diff",
        "--no-renames",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        &range,
        "--",
        "*.rs",
    ])?;
    let (measured, missed) = uncovered(&hits, &parse_diff(&diff)?);
    if missed.is_empty() {
        Ok(format!(
            "diff-coverage: all {measured} measured changed lines ran in the tests"
        ))
    } else {
        Err(format!(
            "{} of {measured} measured changed lines never ran in the tests:\n  {}",
            missed.len(),
            missed.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_diff, parse_lcov, range, uncovered};

    const LCOV: &str = "\
TN:
SF:/work/racewater/crates/a/src/lib.rs
DA:1,3
DA:2,0
DA:4,0
DA:4,2
end_of_record
SF:C:\\work\\racewater\\crates\\b\\src\\main.rs
DA:7,0
end_of_record
";

    const DIFF: &str = "\
diff --git a/crates/a/src/lib.rs b/crates/a/src/lib.rs
--- a/crates/a/src/lib.rs
+++ b/crates/a/src/lib.rs
@@ -1 +1,3 @@
-old
+++ b/looks/like/a/header.rs
+x
+y
@@ -9,0 +10 @@ fn f() {
+z
diff --git a/gone.rs b/gone.rs
--- a/gone.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-a
-b
";

    #[test]
    fn lcov_paths_become_relative_and_hits_add_up() {
        let hits = parse_lcov(LCOV, "/work/racewater").unwrap();
        assert_eq!(
            hits["crates/a/src/lib.rs"].iter().collect::<Vec<_>>(),
            [(&1, &3), (&2, &0), (&4, &2)]
        );
        let windows = parse_lcov(LCOV, "C:/work/racewater").unwrap();
        assert!(windows.contains_key("crates/b/src/main.rs"));
    }

    #[test]
    fn bad_lcov_records_are_errors() {
        assert!(parse_lcov("DA:1,1\n", "/r").is_err());
        assert!(parse_lcov("SF:/r/a.rs\nDA:x,1\n", "/r").is_err());
        assert!(parse_lcov("SF:/r/a.rs\nDA:1\n", "/r").is_err());
    }

    #[test]
    fn diff_lines_come_from_the_hunk_headers() {
        let changed = parse_diff(DIFF).unwrap();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed["crates/a/src/lib.rs"], [1, 2, 3, 10]);
        assert!(parse_diff("+++ b/a.rs\n@@ nonsense\n").is_err());
    }

    #[test]
    fn range_defaults_to_one_line() {
        assert_eq!(range("12"), Some((12, 1)));
        assert_eq!(range("12,0"), Some((12, 0)));
        assert_eq!(range("x"), None);
    }

    #[test]
    fn only_measured_lines_count() {
        let hits = parse_lcov(LCOV, "/work/racewater").unwrap();
        let changed = parse_diff(DIFF).unwrap();
        let (measured, missed) = uncovered(&hits, &changed);
        assert_eq!(measured, 2);
        assert_eq!(missed, ["crates/a/src/lib.rs:2"]);
    }
}
