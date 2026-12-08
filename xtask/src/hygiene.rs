//! `cargo xtask pr-hygiene`: checks a pull request against the repository's
//! pull request rules.
//!
//! It reads the pull request as it is now through the GitHub API (with the
//! `gh` command line), not as the event that started the run saw it, and
//! lists every broken rule with what to do about it.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;

use crate::json::Json;
use crate::step::{Step, github_summary};

/// Conventional Commits types allowed in titles and branch names.
const TYPES: [&str; 10] = [
    "feat", "fix", "perf", "refactor", "test", "docs", "ci", "build", "chore", "revert",
];

/// The `type/*` labels each title type accepts. A revert takes the label of
/// what it reverts, so it is not listed.
const TYPE_LABELS: [(&str, &[&str]); 9] = [
    ("feat", &["type/feature"]),
    ("fix", &["type/bug", "type/security"]),
    ("perf", &["type/perf"]),
    ("refactor", &["type/refactor"]),
    ("test", &["type/test"]),
    ("docs", &["type/docs"]),
    ("ci", &["type/ci"]),
    ("build", &["type/build"]),
    ("chore", &["type/chore"]),
];

/// A title scope that is not an area: dependency updates.
const DEPS_SCOPE: &str = "deps";

/// The headings of `.github/PULL_REQUEST_TEMPLATE.md`, in order.
pub(crate) const HEADINGS: [&str; 8] = [
    "### What changes were proposed in this pull request?",
    "### Why are the changes needed?",
    "### Does this PR introduce _any_ user-facing change?",
    "### Does this PR change Flink compatibility?",
    "### How was this patch tested?",
    "### Does this PR potentially affect any of the following?",
    "### Why is this PR large?",
    "### Checklist",
];

/// Branches of the bots whose pull requests skip the rules for people.
const BOT_BRANCH_PREFIXES: [&str; 2] = ["dependabot/", "release-please--"];

/// The words that link an issue, as GitHub reads them.
const LINK_WORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

pub(crate) const LABELS_PATH: &str = ".github/labels.yml";

/// The parts of a pull request that the rules look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PullRequest {
    pub(crate) title: String,
    pub(crate) branch: String,
    pub(crate) body: String,
    pub(crate) labels: BTreeSet<String>,
    pub(crate) milestone: Option<String>,
    pub(crate) author_is_bot: bool,
}

/// A linked issue as the GitHub API reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Issue {
    pub(crate) is_open: bool,
    pub(crate) is_pull_request: bool,
    pub(crate) milestone: Option<String>,
}

/// The repository's rules that come from `.github/labels.yml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rules {
    /// The names after `area/`: the allowed title scopes, with `deps`.
    pub(crate) areas: Vec<String>,
}

impl Rules {
    pub(crate) fn from_labels(labels: &[String]) -> Self {
        let areas = labels
            .iter()
            .filter_map(|l| l.strip_prefix("area/"))
            .map(str::to_owned)
            .collect();
        Self { areas }
    }
}

/// Reads the label names of `.github/labels.yml`: its `- name: "..."` lines.
pub(crate) fn label_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("- name: \""))
        .filter_map(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Title<'a> {
    kind: &'a str,
    scope: &'a str,
    summary: &'a str,
}

/// Reads `type(scope): summary` or `type(scope)!: summary`.
fn parse_title(title: &str) -> Option<Title<'_>> {
    let (kind, rest) = title.split_once('(')?;
    let (scope, rest) = rest.split_once(')')?;
    let rest = rest.strip_prefix('!').unwrap_or(rest);
    let summary = rest.strip_prefix(": ")?;
    let scope_ok = !scope.is_empty()
        && scope
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let summary_ok = summary.chars().next().is_some_and(|c| !c.is_whitespace());
    (TYPES.contains(&kind) && scope_ok && summary_ok).then_some(Title {
        kind,
        scope,
        summary,
    })
}

/// Reads `<type>/<issue>-<slug>`: returns the type and the issue number.
fn parse_branch(branch: &str) -> Option<(&str, u64)> {
    let (kind, rest) = branch.split_once('/')?;
    let (issue, slug) = rest.split_once('-')?;
    let issue_ok = issue.bytes().all(|b| b.is_ascii_digit()) && !issue.starts_with('0');
    let slug_ok = slug.split('-').all(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    });
    if !(TYPES.contains(&kind) && issue_ok && slug_ok) {
        return None;
    }
    Some((kind, issue.parse().ok()?))
}

fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

fn is_word_byte(byte: Option<&u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// The issue numbers after Closes, Fixes or Resolves (in any case, with an
/// optional colon), outside HTML comments.
pub(crate) fn linked_issues(body: &str) -> Vec<u64> {
    let text = without_comments(body).to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut found = BTreeSet::new();
    for word in LINK_WORDS {
        for (start, _) in text.match_indices(word) {
            if start > 0 && is_word_byte(bytes.get(start - 1)) {
                continue;
            }
            let mut pos = start + word.len();
            if bytes.get(pos) == Some(&b':') {
                pos += 1;
            }
            let spaces = bytes[pos..]
                .iter()
                .take_while(|b| b.is_ascii_whitespace())
                .count();
            if spaces == 0 || bytes.get(pos + spaces) != Some(&b'#') {
                continue;
            }
            pos += spaces + 1;
            let digits = bytes[pos..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let number = &text[pos..pos + digits];
            if digits == 0 || number.starts_with('0') || is_word_byte(bytes.get(pos + digits)) {
                continue;
            }
            if let Ok(number) = number.parse() {
                found.insert(number);
            }
        }
    }
    found.into_iter().collect()
}

/// A Dependabot or release-please pull request. Both conditions must hold,
/// so naming a branch like a bot's skips nothing.
fn is_exempt_bot(pr: &PullRequest) -> bool {
    pr.author_is_bot
        && BOT_BRANCH_PREFIXES
            .iter()
            .any(|prefix| pr.branch.starts_with(prefix))
}

fn check_title(pr: &PullRequest, rules: &Rules) -> Vec<String> {
    let Some(title) = parse_title(&pr.title) else {
        return vec![format!(
            "Title `{}` is not `type(scope): summary`. Types: {}. Add `!` before the colon for a breaking change.",
            pr.title,
            TYPES.join(", ")
        )];
    };
    let mut problems = Vec::new();
    if title.scope != DEPS_SCOPE && !rules.areas.iter().any(|a| a == title.scope) {
        problems.push(format!(
            "Title scope `{}` is not allowed. Use an area ({}) or `{DEPS_SCOPE}`.",
            title.scope,
            rules.areas.join(", ")
        ));
    }
    if title.summary.ends_with('.') {
        problems.push("Title summary ends with a full stop. Remove it.".to_owned());
    }
    problems
}

fn check_labels(pr: &PullRequest, rules: &Rules) -> Vec<String> {
    let mut problems = Vec::new();
    let types: Vec<&str> = pr
        .labels
        .iter()
        .filter(|l| l.starts_with("type/"))
        .map(String::as_str)
        .collect();
    let title = parse_title(&pr.title);
    if types.len() == 1 {
        let expected = title.and_then(|t| {
            TYPE_LABELS
                .iter()
                .find(|(kind, _)| *kind == t.kind)
                .map(|(kind, labels)| (*kind, *labels))
        });
        if let Some((kind, labels)) = expected
            && !labels.contains(&types[0])
        {
            let wanted: Vec<String> = labels.iter().map(|l| format!("`{l}`")).collect();
            problems.push(format!(
                "Label `{}` does not match title type `{kind}`. Use {}.",
                types[0],
                wanted.join(" or ")
            ));
        }
    } else {
        problems.push(format!(
            "Set exactly one `type/*` label (found {}).",
            types.len()
        ));
    }
    if !pr.labels.iter().any(|l| l.starts_with("area/")) {
        problems.push("Add at least one `area/*` label.".to_owned());
    }
    if let Some(title) = title {
        let label = format!("area/{}", title.scope);
        if rules.areas.iter().any(|a| a == title.scope) && !pr.labels.contains(&label) {
            problems.push(format!(
                "Title scope `{}` needs the `{label}` label.",
                title.scope
            ));
        }
    }
    problems
}

fn check_branch(pr: &PullRequest, linked: &[u64]) -> Vec<String> {
    let Some((kind, issue)) = parse_branch(&pr.branch) else {
        return vec![format!(
            "Branch `{}` is not `<type>/<issue-number>-<short-slug>`, for example `feat/12-window-join`.",
            pr.branch
        )];
    };
    let mut problems = Vec::new();
    if let Some(title) = parse_title(&pr.title)
        && title.kind != kind
    {
        problems.push(format!(
            "Branch type `{kind}` does not match title type `{}`.",
            title.kind
        ));
    }
    if !linked.is_empty() && !linked.contains(&issue) {
        problems.push(format!(
            "Branch issue #{issue} is not linked in the description. Add `Closes #{issue}`."
        ));
    }
    problems
}

fn check_issues(pr: &PullRequest, issues: &BTreeMap<u64, Option<Issue>>) -> Vec<String> {
    if issues.is_empty() {
        return vec!["Link an open issue in the description, for example `Closes #12`.".to_owned()];
    }
    let mut problems = Vec::new();
    if pr.milestone.is_none() {
        problems.push("Set the milestone of the linked issue on this pull request.".to_owned());
    }
    for (number, issue) in issues {
        match issue {
            None
            | Some(Issue {
                is_pull_request: true,
                ..
            }) => problems.push(format!("#{number} is not an issue in this repository.")),
            Some(Issue { is_open: false, .. }) => problems.push(format!(
                "#{number} is closed. Link an open issue, or reopen it."
            )),
            Some(Issue { milestone, .. }) => {
                if let Some(ours) = &pr.milestone
                    && milestone.as_ref() != Some(ours)
                {
                    problems.push(format!(
                        "Milestone `{ours}` differs from #{number}'s milestone `{}`. Use the issue's milestone.",
                        milestone.as_deref().unwrap_or("none")
                    ));
                }
            }
        }
    }
    problems
}

fn check_template(pr: &PullRequest) -> Vec<String> {
    let lines: BTreeSet<&str> = pr.body.lines().map(str::trim).collect();
    HEADINGS
        .iter()
        .filter(|heading| !lines.contains(*heading))
        .map(|heading| {
            format!(
                "Restore the template heading \"{heading}\". Write \"N/A\" under it if it does not apply."
            )
        })
        .collect()
}

/// Every broken rule, each with what to do about it.
pub(crate) fn check(
    pr: &PullRequest,
    issues: &BTreeMap<u64, Option<Issue>>,
    rules: &Rules,
) -> Vec<String> {
    let mut problems = check_title(pr, rules);
    problems.extend(check_labels(pr, rules));
    if is_exempt_bot(pr) {
        return problems;
    }
    let linked: Vec<u64> = issues.keys().copied().collect();
    problems.extend(check_branch(pr, &linked));
    problems.extend(check_issues(pr, issues));
    problems.extend(check_template(pr));
    problems
}

/// The result as Markdown, for the job summary.
pub(crate) fn render(problems: &[String]) -> String {
    if problems.is_empty() {
        return "### pr-hygiene: passed\n\nThis pull request follows every rule.\n".to_owned();
    }
    let mut lines = vec![
        "### pr-hygiene: failed".to_owned(),
        String::new(),
        "Fix these, then the check runs again:".to_owned(),
        String::new(),
    ];
    lines.extend(problems.iter().map(|p| format!("- {p}")));
    lines.push(String::new());
    lines.join("\n")
}

fn string(value: &Json, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("the GitHub answer has no `{key}` text"))
}

fn milestone(value: &Json) -> Option<String> {
    value
        .get("milestone")
        .and_then(|m| m.get("title"))
        .and_then(Json::as_str)
        .map(str::to_owned)
}

/// Builds a `PullRequest` from the API's pull request object.
pub(crate) fn pull_request_from_json(data: &Json) -> Result<PullRequest, String> {
    let head = data.get("head").ok_or("the pull request has no `head`")?;
    let user = data.get("user").ok_or("the pull request has no `user`")?;
    let labels = data
        .get("labels")
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|l| l.get("name").and_then(Json::as_str))
        .map(str::to_owned)
        .collect();
    Ok(PullRequest {
        title: string(data, "title")?,
        branch: string(head, "ref")?,
        body: data
            .get("body")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        labels,
        milestone: milestone(data),
        author_is_bot: string(user, "type")? == "Bot",
    })
}

/// Builds an `Issue` from the API's issue object.
pub(crate) fn issue_from_json(data: &Json) -> Result<Issue, String> {
    Ok(Issue {
        is_open: string(data, "state")? == "open",
        is_pull_request: data.get("pull_request").is_some(),
        milestone: milestone(data),
    })
}

/// GETs a path of the GitHub REST API with `gh api`. `{owner}/{repo}` is the
/// current repository (`GH_REPO` in CI). Returns `None` for Not Found.
fn get(path: &str) -> Result<Option<Json>, String> {
    let step = Step::new("gh", &["api", path]).install("https://cli.github.com");
    let (ok, stdout) = step.capture("")?;
    let value = Json::parse(&stdout).map_err(|e| format!("`gh api {path}`: {e}"))?;
    if ok {
        return Ok(Some(value));
    }
    if value.get("message").and_then(Json::as_str) == Some("Not Found") {
        Ok(None)
    } else {
        Err(format!("`gh api {path}` failed"))
    }
}

/// The pull request number: `--pr`, or the one in the event that started the
/// CI run.
fn pull_request_number(pr: Option<u64>) -> Result<u64, String> {
    if let Some(number) = pr {
        return Ok(number);
    }
    let path = env::var_os("GITHUB_EVENT_PATH")
        .ok_or("give `--pr <NUMBER>`; outside CI there is no event to read it from")?;
    let text = fs::read_to_string(&path).map_err(|e| format!("could not read the event: {e}"))?;
    Json::parse(&text)?
        .get("pull_request")
        .and_then(|p| p.get("number"))
        .and_then(Json::as_u64)
        .ok_or_else(|| "the event is not about a pull request".to_owned())
}

/// `cargo xtask pr-hygiene [--pr <NUMBER>]`.
pub(crate) fn run(pr: Option<u64>) -> Result<String, String> {
    let labels = fs::read_to_string(LABELS_PATH)
        .map_err(|e| format!("could not read {LABELS_PATH}: {e}"))?;
    let rules = Rules::from_labels(&label_names(&labels));
    let number = pull_request_number(pr)?;
    let data = get(&format!("repos/{{owner}}/{{repo}}/pulls/{number}"))?
        .ok_or_else(|| format!("pull request #{number} not found"))?;
    let pr = pull_request_from_json(&data)?;
    let mut issues = BTreeMap::new();
    if !is_exempt_bot(&pr) {
        for issue in linked_issues(&pr.body) {
            let found = get(&format!("repos/{{owner}}/{{repo}}/issues/{issue}"))?;
            issues.insert(issue, found.as_ref().map(issue_from_json).transpose()?);
        }
    }
    let problems = check(&pr, &issues, &rules);
    let text = render(&problems);
    github_summary(&text)?;
    if problems.is_empty() {
        Ok(text.trim_end().to_owned())
    } else {
        Err(text.trim_end().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HEADINGS, Issue, PullRequest, Rules, TYPE_LABELS, check, issue_from_json, label_names,
        linked_issues, parse_branch, parse_title, pull_request_from_json, render,
    };
    use crate::json::Json;
    use std::collections::BTreeMap;

    fn rules() -> Rules {
        Rules::from_labels(&label_names(include_str!("../../.github/labels.yml")))
    }

    fn body(number: u64) -> String {
        let mut text = format!("Closes #{number}\n\n");
        for heading in HEADINGS {
            text.push_str(heading);
            text.push_str("\n\nN/A\n\n");
        }
        text
    }

    /// A pull request that follows every rule.
    fn good() -> PullRequest {
        PullRequest {
            title: "feat(sql): add tumbling windows".to_owned(),
            branch: "feat/12-tumbling-windows".to_owned(),
            body: body(12),
            labels: ["type/feature", "area/sql"].map(str::to_owned).into(),
            milestone: Some("v0.1.0".to_owned()),
            author_is_bot: false,
        }
    }

    fn open_issue() -> BTreeMap<u64, Option<Issue>> {
        BTreeMap::from([(
            12,
            Some(Issue {
                is_open: true,
                is_pull_request: false,
                milestone: Some("v0.1.0".to_owned()),
            }),
        )])
    }

    fn problems(pr: &PullRequest) -> Vec<String> {
        let issues: BTreeMap<u64, Option<Issue>> = linked_issues(&pr.body)
            .into_iter()
            .map(|n| (n, open_issue().remove(&n).flatten()))
            .collect();
        check(pr, &issues, &rules())
    }

    fn one_problem(pr: &PullRequest, start: &str) {
        let found = problems(pr);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].starts_with(start), "{found:#?}");
    }

    #[test]
    fn a_good_pull_request_passes() {
        assert_eq!(problems(&good()), Vec::<String>::new());
        let mut breaking = good();
        breaking.title = "feat(sql)!: drop the old syntax".to_owned();
        assert_eq!(problems(&breaking), Vec::<String>::new());
    }

    #[test]
    fn title_rules() {
        let mut pr = good();
        pr.title = "add tumbling windows".to_owned();
        assert!(problems(&pr)[0].starts_with("Title `add tumbling windows` is not"));
        pr.title = "feat(nope): add tumbling windows".to_owned();
        let found = problems(&pr);
        assert!(
            found[0].starts_with("Title scope `nope` is not allowed"),
            "{found:#?}"
        );
        pr.title = "feat(sql): add tumbling windows.".to_owned();
        one_problem(&pr, "Title summary ends with a full stop");
        pr.title = "feat(deps): add tumbling windows".to_owned();
        assert_eq!(problems(&pr), Vec::<String>::new());
    }

    #[test]
    fn titles_are_read_strictly() {
        assert!(parse_title("feat(sql): x").is_some());
        for bad in [
            "feat: x",
            "feat(): x",
            "feat(SQL): x",
            "feat(sql):x",
            "feat(sql):  x",
            "feat(sql): ",
            "feature(sql): x",
            "feat(sql)?: x",
        ] {
            assert_eq!(parse_title(bad), None, "{bad}");
        }
    }

    #[test]
    fn label_rules() {
        let mut pr = good();
        pr.labels.remove("type/feature");
        one_problem(&pr, "Set exactly one `type/*` label (found 0)");
        pr.labels
            .extend(["type/feature".to_owned(), "type/bug".to_owned()]);
        one_problem(&pr, "Set exactly one `type/*` label (found 2)");
        pr.labels.remove("type/feature");
        one_problem(
            &pr,
            "Label `type/bug` does not match title type `feat`. Use `type/feature`.",
        );

        let mut pr = good();
        pr.labels.remove("area/sql");
        let found = problems(&pr);
        assert_eq!(
            found,
            [
                "Add at least one `area/*` label.",
                "Title scope `sql` needs the `area/sql` label."
            ]
        );
        pr.labels.insert("area/docs".to_owned());
        one_problem(&pr, "Title scope `sql` needs the `area/sql` label.");
    }

    #[test]
    fn revert_and_fix_accept_their_labels() {
        let mut pr = good();
        pr.title = "revert(sql): add tumbling windows".to_owned();
        pr.branch = "revert/12-tumbling-windows".to_owned();
        assert_eq!(problems(&pr), Vec::<String>::new());
        pr.title = "fix(sql): close the window on time".to_owned();
        pr.branch = "fix/12-window-close".to_owned();
        pr.labels = ["type/security", "area/sql"].map(str::to_owned).into();
        assert_eq!(problems(&pr), Vec::<String>::new());
    }

    #[test]
    fn branch_rules() {
        let mut pr = good();
        pr.branch = "tumbling-windows".to_owned();
        one_problem(
            &pr,
            "Branch `tumbling-windows` is not `<type>/<issue-number>-<short-slug>`",
        );
        pr.branch = "fix/12-tumbling-windows".to_owned();
        one_problem(&pr, "Branch type `fix` does not match title type `feat`.");
        pr.branch = "feat/13-tumbling-windows".to_owned();
        one_problem(
            &pr,
            "Branch issue #13 is not linked in the description. Add `Closes #13`.",
        );
    }

    #[test]
    fn branches_are_read_strictly() {
        assert_eq!(parse_branch("ci/4-pr-hygiene"), Some(("ci", 4)));
        for bad in [
            "ci/04-x",
            "ci/4",
            "ci/4-",
            "ci/4-a--b",
            "ci/4-A",
            "ci/x-y",
            "nope/4-x",
            "ci/-x",
        ] {
            assert_eq!(parse_branch(bad), None, "{bad}");
        }
    }

    #[test]
    fn issue_rules() {
        let mut pr = good();
        pr.body = pr.body.replace("Closes #12", "Part of #12");
        one_problem(&pr, "Link an open issue in the description");

        let pr = good();
        let issue = |is_open, is_pull_request, milestone: Option<&str>| {
            BTreeMap::from([(
                12,
                Some(Issue {
                    is_open,
                    is_pull_request,
                    milestone: milestone.map(str::to_owned),
                }),
            )])
        };
        let cases = [
            (
                BTreeMap::from([(12, None)]),
                "#12 is not an issue in this repository.",
            ),
            (
                issue(true, true, Some("v0.1.0")),
                "#12 is not an issue in this repository.",
            ),
            (issue(false, false, Some("v0.1.0")), "#12 is closed."),
            (
                issue(true, false, Some("v0.2.0")),
                "Milestone `v0.1.0` differs from #12's milestone `v0.2.0`.",
            ),
            (
                issue(true, false, None),
                "Milestone `v0.1.0` differs from #12's milestone `none`.",
            ),
        ];
        for (issues, start) in cases {
            let found = check(&pr, &issues, &rules());
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(found[0].starts_with(start), "{found:#?}");
        }

        let mut no_milestone = good();
        no_milestone.milestone = None;
        one_problem(&no_milestone, "Set the milestone of the linked issue");
    }

    #[test]
    fn template_rule() {
        let mut pr = good();
        pr.body = pr.body.replace("### Checklist\n", "");
        one_problem(&pr, "Restore the template heading \"### Checklist\"");
    }

    #[test]
    fn every_problem_is_listed() {
        let pr = PullRequest {
            title: "Add stuff".to_owned(),
            branch: "stuff".to_owned(),
            body: String::new(),
            labels: [].into(),
            milestone: None,
            author_is_bot: false,
        };
        let found = problems(&pr);
        assert_eq!(found.len(), 5 + HEADINGS.len(), "{found:#?}");
        let text = render(&found);
        assert!(text.starts_with("### pr-hygiene: failed\n"));
        assert_eq!(text.matches("\n- ").count(), found.len());
        assert!(render(&[]).starts_with("### pr-hygiene: passed"));
    }

    #[test]
    fn bots_skip_the_rules_for_people_only_on_their_branches() {
        let mut pr = good();
        pr.title = "build(deps): bump arrow from 56.0.0 to 56.1.0".to_owned();
        pr.branch = "dependabot/cargo/arrow-56.1.0".to_owned();
        pr.labels = ["type/build", "area/ci"].map(str::to_owned).into();
        pr.body = "Bumps arrow.".to_owned();
        pr.milestone = None;
        pr.author_is_bot = true;
        assert_eq!(problems(&pr), Vec::<String>::new());
        pr.author_is_bot = false;
        assert_ne!(problems(&pr), Vec::<String>::new());
    }

    #[test]
    fn links_are_read_like_github_reads_them() {
        let text = "Closes #4. fixes: #5\nRESOLVED   #6 closes#7 encloses #8 Closes #09 \
                    Closes #10a <!-- Closes #11 --> Fixed #12";
        assert_eq!(linked_issues(text), [4, 5, 6, 12]);
        assert_eq!(linked_issues("Closes #4 and closes #4"), [4]);
        assert_eq!(linked_issues("closes:"), Vec::<u64>::new());
    }

    #[test]
    fn template_headings_are_the_checked_headings() {
        let template = include_str!("../../.github/PULL_REQUEST_TEMPLATE.md");
        let headings: Vec<&str> = template
            .lines()
            .filter(|line| line.starts_with('#'))
            .collect();
        assert_eq!(headings, HEADINGS);
    }

    #[test]
    fn labels_file_has_every_label_the_rules_use() {
        let names = label_names(include_str!("../../.github/labels.yml"));
        for (_, labels) in TYPE_LABELS {
            for label in labels {
                assert!(names.iter().any(|n| n == label), "{label}");
            }
        }
        assert!(rules().areas.contains(&"sql".to_owned()));
        assert!(names.contains(&"ci:full".to_owned()));
    }

    #[test]
    fn reads_the_api_objects() {
        let pr = Json::parse(
            r#"{"title": "ci(ci): x", "head": {"ref": "ci/4-x"}, "body": null,
                "labels": [{"name": "type/ci"}], "milestone": {"title": "bootstrap"},
                "user": {"type": "User"}}"#,
        )
        .unwrap();
        let pr = pull_request_from_json(&pr).unwrap();
        assert_eq!(pr.branch, "ci/4-x");
        assert_eq!(pr.body, "");
        assert_eq!(pr.milestone.as_deref(), Some("bootstrap"));
        assert!(!pr.author_is_bot);
        assert!(pull_request_from_json(&Json::parse("{}").unwrap()).is_err());

        let issue =
            Json::parse(r#"{"state": "open", "pull_request": {}, "milestone": null}"#).unwrap();
        assert_eq!(
            issue_from_json(&issue),
            Ok(Issue {
                is_open: true,
                is_pull_request: true,
                milestone: None
            })
        );
    }
}
