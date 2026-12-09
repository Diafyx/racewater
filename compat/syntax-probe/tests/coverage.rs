//! Keeps `compat/syntax/COVERAGE.md` equal to the probe's result.
//!
//! With `RACEWATER_BLESS=1` the test writes the file instead of checking it.

use std::env;
use std::fs;
use std::path::PathBuf;

use syntax_probe::{load, probe_all, report};

fn syntax_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../syntax")
}

/// The sqlparser version in `Cargo.lock`, so the report names the version
/// that produced it.
fn sqlparser_version(lock: &str) -> Option<String> {
    let mut lines = lock.lines();
    lines.find(|line| *line == "name = \"sqlparser\"")?;
    let version = lines.next()?.strip_prefix("version = \"")?;
    Some(version.trim_end_matches('"').to_owned())
}

#[test]
fn coverage_file_is_up_to_date() {
    let samples = load(&syntax_dir()).unwrap();
    assert!(!samples.is_empty(), "no samples in compat/syntax");
    let lock =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"))
            .unwrap();
    let version = sqlparser_version(&lock).expect("sqlparser is in Cargo.lock");
    let expected = report(&samples, &probe_all(&samples), &version);
    let path = syntax_dir().join("COVERAGE.md");
    if env::var_os("RACEWATER_BLESS").is_some_and(|v| v == "1") {
        fs::write(&path, &expected).unwrap();
        return;
    }
    let actual = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        actual == expected,
        "compat/syntax/COVERAGE.md is out of date. Run \
         `RACEWATER_BLESS=1 cargo test -p syntax-probe`. The probe's result:\n\n{expected}"
    );
}

#[test]
fn every_sample_links_the_flink_docs() {
    for sample in load(&syntax_dir()).unwrap() {
        assert!(
            sample
                .docs
                .starts_with("https://nightlies.apache.org/flink/flink-docs-release-2.3/"),
            "{}: the docs link must point to the Flink 2.3 docs",
            sample.name
        );
    }
}
