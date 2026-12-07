//! Runs the built `racewater` binary.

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
