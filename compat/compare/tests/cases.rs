//! Reads every recorded `expected.txt` in `compat/cases`.

use std::fs;
use std::path::PathBuf;

use compare::{actual_rows, compare_append_only, read_expected};

fn cases_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../cases")
}

#[test]
fn reads_every_recorded_expected_file() {
    let mut read = 0;
    for entry in fs::read_dir(cases_dir()).unwrap() {
        let dir = entry.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        let path = dir.join("expected.txt");
        if !path.exists() {
            // A case is added before it is recorded (compat/cases/README.md).
            continue;
        }
        let expected = read_expected(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(expected.flink_version, "2.3.1", "{}", path.display());
        assert!(
            expected.image.contains("@sha256:"),
            "{}: the image must be pinned by digest",
            path.display()
        );
        // The rows match themselves in reverse order, and miss everything
        // against an empty output.
        let reversed: Vec<&str> = expected.rows.iter().rev().map(String::as_str).collect();
        assert_eq!(compare_append_only(&expected.rows, &reversed), Ok(()));
        assert!(compare_append_only(&expected.rows, &actual_rows("")).is_err());
        read += 1;
    }
    assert!(read >= 8, "found only {read} recorded cases");
}

#[test]
fn reads_the_rows_of_a_recorded_case() {
    let expected = read_expected(&cases_dir().join("filter_and_or_not/expected.txt")).unwrap();
    assert_eq!(expected.rows, ["+I[1, 1]", "+I[4, 1]", "+I[6, null]"]);
}
