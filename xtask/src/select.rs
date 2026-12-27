//! `cargo xtask ci-select`: which CI jobs run, and which skips `ci-gate`
//! accepts.
//!
//! A pull request runs the jobs that its changed paths select (the groups of
//! `.github/filters.yml`). Every other event, a change to a shared group and a
//! pull request labelled `ci:full` run every job.
//!
//! The tests run on macOS only in full runs: every event but a pull request,
//! and a pull request labelled `ci:full`. GitHub's macOS machines are scarce,
//! and a pull request should not wait for one. Linux on ARM runs every time.

use std::collections::BTreeSet;

/// A change to any of these groups runs every job: they hold the workflows,
/// xtask and the build settings that every job uses.
const SHARED: [&str; 2] = ["ci", "build"];

/// Every group in `.github/filters.yml`.
pub(crate) const GROUPS: [&str; 10] = [
    "ci", "build", "rust", "flink", "fuzz", "floats", "strings", "math", "docs", "repo",
];

/// The groups that select each job, besides the shared ones. `docs` and
/// `repo` select no job of their own: `lint` checks them.
const JOBS: [(&str, &[&str]); 9] = [
    ("test", &["rust"]),
    ("coverage", &["rust"]),
    ("deny", &["rust", "fuzz"]),
    ("flink-syntax", &["flink"]),
    ("flink-cases", &["flink"]),
    ("fuzz-check", &["fuzz"]),
    ("java-floats", &["floats", "flink"]),
    ("java-strings", &["strings", "flink"]),
    ("java-math", &["math", "flink"]),
];

/// Runs on every event.
const ALWAYS: [&str; 1] = ["lint"];

/// Runs on pull requests only.
const PR_ONLY: [&str; 1] = ["pr-size"];

const FULL_LABEL: &str = "ci:full";

/// The test legs on every run: the runner and the toolchain, `stable` for
/// the one in `rust-toolchain.toml` and `msrv` for `rust-version`.
const TEST_LEGS: [(&str, &str); 4] = [
    ("ubuntu-latest", "stable"),
    ("ubuntu-24.04-arm", "stable"),
    ("windows-latest", "stable"),
    ("ubuntu-latest", "msrv"),
];

/// The test leg of full runs only.
const MACOS_LEG: (&str, &str) = ("macos-latest", "stable");

/// What started the workflow, as `ci-select` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Trigger {
    /// `github.event_name`.
    pub(crate) event: String,
    /// The groups whose patterns matched a changed file.
    pub(crate) groups: BTreeSet<String>,
    /// The pull request's labels.
    pub(crate) labels: BTreeSet<String>,
    /// Run every job, whatever changed.
    pub(crate) full: bool,
}

/// Every job, and whether it runs.
pub(crate) fn select(trigger: &Trigger) -> Result<Vec<(&'static str, bool)>, String> {
    let unknown: Vec<&str> = trigger
        .groups
        .iter()
        .map(String::as_str)
        .filter(|g| !GROUPS.contains(g))
        .collect();
    if !unknown.is_empty() {
        return Err(format!("unknown filter groups: {}", unknown.join(", ")));
    }
    let is_pr = trigger.event == "pull_request";
    let has = |names: &[&str]| names.iter().any(|n| trigger.groups.contains(*n));
    let run_all = trigger.full || !is_pr || trigger.labels.contains(FULL_LABEL) || has(&SHARED);
    let mut selected: Vec<(&str, bool)> = ALWAYS.iter().map(|job| (*job, true)).collect();
    selected.extend(PR_ONLY.iter().map(|job| (*job, is_pr)));
    selected.extend(
        JOBS.iter()
            .map(|(job, groups)| (*job, run_all || has(groups))),
    );
    Ok(selected)
}

/// The runners and toolchains of the `test` job.
pub(crate) fn test_legs(trigger: &Trigger) -> Vec<(&'static str, &'static str)> {
    let full =
        trigger.full || trigger.event != "pull_request" || trigger.labels.contains(FULL_LABEL);
    let mut legs = TEST_LEGS.to_vec();
    if full {
        legs.insert(2, MACOS_LEG);
    }
    legs
}

/// The selection as GitHub Actions step outputs: `<job>=true|false` lines,
/// `test-matrix=` with the test legs as JSON for `fromJSON`, then
/// `allowed-skips=` with the jobs that do not run.
pub(crate) fn render(selected: &[(&str, bool)], legs: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = selected
        .iter()
        .map(|(job, run)| format!("{job}={run}"))
        .collect();
    // The names are constants with no characters that JSON must escape.
    let legs: Vec<String> = legs
        .iter()
        .map(|(os, toolchain)| format!(r#"{{"os":"{os}","toolchain":"{toolchain}"}}"#))
        .collect();
    lines.push(format!("test-matrix=[{}]", legs.join(",")));
    let skips: Vec<&str> = selected
        .iter()
        .filter(|(_, run)| !run)
        .map(|(job, _)| *job)
        .collect();
    lines.push(format!("allowed-skips={}", skips.join(",")));
    lines.push(String::new());
    lines.join("\n")
}

/// Splits a comma-separated list; an empty string is an empty list.
pub(crate) fn list(text: &str) -> BTreeSet<String> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, Trigger, list, render, select, test_legs};
    use crate::filters::parse;

    fn trigger(event: &str, groups: &str, labels: &str) -> Trigger {
        Trigger {
            event: event.to_owned(),
            groups: list(groups),
            labels: list(labels),
            full: false,
        }
    }

    fn running(trigger: &Trigger) -> Vec<&'static str> {
        select(trigger)
            .unwrap()
            .into_iter()
            .filter(|(_, run)| *run)
            .map(|(job, _)| job)
            .collect()
    }

    #[test]
    fn docs_only_pull_request_runs_lint_and_pr_size() {
        assert_eq!(
            running(&trigger("pull_request", "docs", "")),
            ["lint", "pr-size"]
        );
        assert_eq!(
            running(&trigger("pull_request", "", "")),
            ["lint", "pr-size"]
        );
    }

    #[test]
    fn rust_change_runs_the_rust_jobs() {
        assert_eq!(
            running(&trigger("pull_request", "rust,docs", "")),
            ["lint", "pr-size", "test", "coverage", "deny"]
        );
    }

    #[test]
    fn fuzz_change_runs_deny_and_the_fuzz_check() {
        assert_eq!(
            running(&trigger("pull_request", "fuzz", "")),
            ["lint", "pr-size", "deny", "fuzz-check"]
        );
        // A change to the parser matches both groups.
        assert_eq!(
            running(&trigger("pull_request", "rust,fuzz", "")),
            ["lint", "pr-size", "test", "coverage", "deny", "fuzz-check"]
        );
    }

    #[test]
    fn flink_change_also_runs_the_flink_jobs() {
        assert_eq!(
            running(&trigger("pull_request", "rust,flink", "")),
            [
                "lint",
                "pr-size",
                "test",
                "coverage",
                "deny",
                "flink-syntax",
                "flink-cases",
                "java-floats",
                "java-strings",
                "java-math"
            ]
        );
    }

    #[test]
    fn floats_change_runs_java_floats_and_the_rust_jobs() {
        // compat/floats/ is in both the rust and the floats groups.
        assert_eq!(
            running(&trigger("pull_request", "rust,floats", "")),
            ["lint", "pr-size", "test", "coverage", "deny", "java-floats"]
        );
        assert_eq!(
            running(&trigger("pull_request", "floats", "")),
            ["lint", "pr-size", "java-floats"]
        );
    }

    #[test]
    fn strings_change_runs_java_strings_and_the_rust_jobs() {
        // java17.txt is in both the rust and the strings groups.
        assert_eq!(
            running(&trigger("pull_request", "rust,strings", "")),
            [
                "lint",
                "pr-size",
                "test",
                "coverage",
                "deny",
                "java-strings"
            ]
        );
        assert_eq!(
            running(&trigger("pull_request", "strings", "")),
            ["lint", "pr-size", "java-strings"]
        );
    }

    #[test]
    fn math_change_runs_java_math_and_the_rust_jobs() {
        // compat/math/ is in both the rust and the math groups.
        assert_eq!(
            running(&trigger("pull_request", "rust,math", "")),
            ["lint", "pr-size", "test", "coverage", "deny", "java-math"]
        );
        assert_eq!(
            running(&trigger("pull_request", "math", "")),
            ["lint", "pr-size", "java-math"]
        );
    }

    #[test]
    fn shared_groups_label_and_other_events_run_everything() {
        let all = [
            "lint",
            "pr-size",
            "test",
            "coverage",
            "deny",
            "flink-syntax",
            "flink-cases",
            "fuzz-check",
            "java-floats",
            "java-strings",
            "java-math",
        ];
        assert_eq!(running(&trigger("pull_request", "ci", "")), all);
        assert_eq!(running(&trigger("pull_request", "build", "")), all);
        assert_eq!(
            running(&trigger("pull_request", "docs", "ci:full,size/S")),
            all
        );
        let mut full = trigger("pull_request", "docs", "");
        full.full = true;
        assert_eq!(running(&full), all);
        assert_eq!(
            running(&trigger("push", "", "")),
            [
                "lint",
                "test",
                "coverage",
                "deny",
                "flink-syntax",
                "flink-cases",
                "fuzz-check",
                "java-floats",
                "java-strings",
                "java-math"
            ]
        );
    }

    #[test]
    fn unknown_group_is_an_error() {
        let error = select(&trigger("pull_request", "rust,nope", "")).unwrap_err();
        assert_eq!(error, "unknown filter groups: nope");
    }

    #[test]
    fn skipped_jobs_are_the_allowed_skips() {
        let push = trigger("push", "", "");
        assert_eq!(
            render(&select(&push).unwrap(), &[("macos-latest", "stable")]),
            concat!(
                "lint=true\npr-size=false\ntest=true\ncoverage=true\ndeny=true\nflink-syntax=true\nflink-cases=true\nfuzz-check=true\njava-floats=true\njava-strings=true\njava-math=true\n",
                r#"test-matrix=[{"os":"macos-latest","toolchain":"stable"}]"#,
                "\nallowed-skips=pr-size\n",
            )
        );
        let docs = trigger("pull_request", "docs", "");
        let text = render(&select(&docs).unwrap(), &test_legs(&docs));
        assert!(text.ends_with(
            "allowed-skips=test,coverage,deny,flink-syntax,flink-cases,fuzz-check,java-floats,java-strings,java-math\n"
        ));
    }

    fn oses(trigger: &Trigger) -> Vec<&'static str> {
        test_legs(trigger).into_iter().map(|(os, _)| os).collect()
    }

    #[test]
    fn pull_requests_test_without_macos() {
        let linux_arm_windows = [
            "ubuntu-latest",
            "ubuntu-24.04-arm",
            "windows-latest",
            "ubuntu-latest",
        ];
        assert_eq!(
            oses(&trigger("pull_request", "rust", "")),
            linux_arm_windows
        );
        // A change to CI runs every job, but still not on macOS.
        assert_eq!(oses(&trigger("pull_request", "ci", "")), linux_arm_windows);
        assert_eq!(
            test_legs(&trigger("pull_request", "rust", ""))[3],
            ("ubuntu-latest", "msrv")
        );
    }

    #[test]
    fn full_runs_also_test_on_macos() {
        let with_macos = [
            "ubuntu-latest",
            "ubuntu-24.04-arm",
            "macos-latest",
            "windows-latest",
            "ubuntu-latest",
        ];
        for event in ["push", "schedule", "workflow_dispatch"] {
            assert_eq!(oses(&trigger(event, "", "")), with_macos, "{event}");
        }
        assert_eq!(
            oses(&trigger("pull_request", "docs", "ci:full")),
            with_macos
        );
        let mut full = trigger("pull_request", "docs", "");
        full.full = true;
        assert_eq!(oses(&full), with_macos);
    }

    #[test]
    fn list_ignores_empty_items() {
        assert!(list("").is_empty());
        assert_eq!(list(" a,,b ").into_iter().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn groups_match_the_filters_file() {
        let parsed = parse(include_str!("../../.github/filters.yml")).unwrap();
        let names: Vec<&str> = parsed.keys().map(String::as_str).collect();
        let mut known = GROUPS.to_vec();
        known.sort_unstable();
        assert_eq!(names, known);
    }
}
