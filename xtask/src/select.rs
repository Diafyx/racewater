//! `cargo xtask ci-select`: which CI jobs run, and which skips `ci-gate`
//! accepts.
//!
//! A pull request runs the jobs that its changed paths select (the groups of
//! `.github/filters.yml`). Every other event, a change to a shared group and a
//! pull request labelled `ci:full` run every job.

use std::collections::BTreeSet;

/// A change to any of these groups runs every job: they hold the workflows,
/// xtask and the build settings that every job uses.
const SHARED: [&str; 2] = ["ci", "build"];

/// Every group in `.github/filters.yml`.
pub(crate) const GROUPS: [&str; 5] = ["ci", "build", "rust", "docs", "repo"];

/// The groups that select each job, besides the shared ones. `docs` and
/// `repo` select no job of their own: `lint` checks them.
const JOBS: [(&str, &[&str]); 3] = [
    ("test", &["rust"]),
    ("coverage", &["rust"]),
    ("deny", &["rust"]),
];

/// Runs on every event.
const ALWAYS: [&str; 1] = ["lint"];

/// Runs on pull requests only.
const PR_ONLY: [&str; 1] = ["pr-size"];

const FULL_LABEL: &str = "ci:full";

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

/// The selection as GitHub Actions step outputs: `<job>=true|false` lines,
/// then `allowed-skips=` with the jobs that do not run.
pub(crate) fn render(selected: &[(&str, bool)]) -> String {
    let mut lines: Vec<String> = selected
        .iter()
        .map(|(job, run)| format!("{job}={run}"))
        .collect();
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
    use super::{GROUPS, Trigger, list, render, select};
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
    fn shared_groups_label_and_other_events_run_everything() {
        let all = ["lint", "pr-size", "test", "coverage", "deny"];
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
            ["lint", "test", "coverage", "deny"]
        );
    }

    #[test]
    fn unknown_group_is_an_error() {
        let error = select(&trigger("pull_request", "rust,nope", "")).unwrap_err();
        assert_eq!(error, "unknown filter groups: nope");
    }

    #[test]
    fn skipped_jobs_are_the_allowed_skips() {
        let selected = select(&trigger("push", "", "")).unwrap();
        assert_eq!(
            render(&selected),
            "lint=true\npr-size=false\ntest=true\ncoverage=true\ndeny=true\nallowed-skips=pr-size\n"
        );
        let selected = select(&trigger("pull_request", "docs", "")).unwrap();
        assert!(render(&selected).ends_with("allowed-skips=test,coverage,deny\n"));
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
