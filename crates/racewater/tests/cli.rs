//! Runs the built `racewater` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn racewater(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_racewater"))
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("racewater did not start: {e}"))
}

#[test]
fn version_prints_the_workspace_version() {
    let out = racewater(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("racewater {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn help_lists_the_options() {
    let out = racewater(&["--help"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("racewater: "));
    assert!(text.contains("--version"));
}

#[test]
fn no_arguments_print_help() {
    let out = racewater(&[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: racewater"));
}

#[test]
fn unknown_argument_exits_with_usage_error() {
    let out = racewater(&["--nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(String::from_utf8_lossy(&out.stderr).contains("unexpected argument `--nope`"));
}

#[test]
fn run_is_not_a_command_yet() {
    let out = racewater(&["run", "job.sql"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unexpected argument `run`"));
}

fn syntax_samples() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/syntax");
    let mut samples: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "sql"))
        .collect();
    samples.sort();
    samples
}

fn sample(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compat/syntax")
        .join(name);
    path.display().to_string()
}

#[test]
fn check_exits_0_when_every_statement_is_read() {
    let file = sample("22_insert_select.sql");
    let out = racewater(&["check", &file]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(&format!("{file}:")), "{text}");
    assert!(text.contains(" 0 not supported yet\n"), "{text}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn check_exits_1_when_a_statement_is_not_supported() {
    let file = sample("24_show_tables.sql");
    let out = racewater(&["check", &file]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("not supported yet: "));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn check_exits_2_when_the_file_cannot_be_read() {
    let file = sample("no_such_file.sql");
    let out = racewater(&["check", &file]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
}

#[test]
fn check_without_a_file_exits_2() {
    let out = racewater(&["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("`check` needs a file"));
}

/// The acceptance test of `check`: on every Flink syntax sample it prints
/// the line and column of each statement it cannot read.
#[test]
fn check_names_the_position_of_each_statement_it_cannot_read() {
    let samples = syntax_samples();
    assert_eq!(samples.len(), 25);
    for path in samples {
        let file = path.display().to_string();
        let sql = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
        let results = racewater_sql::parse(&sql);
        let out = racewater(&["check", &file]);
        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), results.len() + 1, "{text}");
        let mut not_read = 0_u32;
        for (line, result) in lines.iter().zip(&results) {
            if let Err(error) = result {
                not_read += 1;
                let start = error.span().start;
                let expected = format!(
                    "{file}:{}:{}: not supported yet: {}",
                    start.line,
                    start.column,
                    error.message()
                );
                assert_eq!(*line, expected);
            }
        }
        let code = i32::from(not_read != 0);
        assert_eq!(out.status.code(), Some(code), "{text}");
    }
}
