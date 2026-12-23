//! Repository tasks: `cargo xtask <command>`.
//!
//! CI runs these commands and nothing else, so a local run and CI always run
//! the same checks. Most commands are a list of steps; a step is one program.
//! The lists are plain data, so the tests check them without running
//! anything.

mod coverage;
mod filters;
mod fuzz;
mod hygiene;
mod json;
mod pr_size;
mod select;
mod step;

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use coverage::LCOV_PATH;
use fuzz::Fuzz;
use select::{Trigger, list};
use step::{CARGO, Step, XTASK, git, github_output};

const USAGE: &str = "\
Usage: cargo xtask <COMMAND> [OPTIONS]

Commands:
  check          lint, test, coverage and deny: what CI runs on a change to the code
  lint           rustfmt, clippy, rustdoc, typos, actionlint, zizmor, markdownlint,
                 the links in the Markdown files, check-filters, and the issue
                 forms and the Dependabot settings against their schemas
  test           the workspace tests, with cargo-nextest
  coverage       the tests with coverage, and the 95% line gate
                   --compare <REF>  also require every changed line to run
  deny           cargo-deny: licenses, advisories, bans and sources
  package        cargo package for each published crate, built from the
                 committed files: what crates.io would receive
  fuzz           the parser's cargo-fuzz target, as the nightly Fuzz workflow
                 runs it (needs rustup; installs a pinned nightly)
                   --time <SECONDS>  how long to fuzz (default 60)
                   --input <FILE>    run the target once on FILE, such as a
                                     crash from CI, instead
  msrv           print the minimum supported Rust version
  help           print this message

Used by the commands above and by CI:
  check-filters  fail if a tracked file matches no group in .github/filters.yml
  markdown       markdownlint on the tracked Markdown files
  links          lychee, offline: the relative links and anchors in the tracked
                 Markdown files
                   --compare <REF>  also request the external links in the
                                    Markdown files changed since REF
  diff-coverage  --compare <REF>: fail if a changed line never ran in the tests
  ci-select      --event <NAME> [--groups <A,B>] [--labels <A,B>] [--full]:
                 the CI jobs to run
  fuzz-check     rustfmt and clippy on the fuzz target in fuzz/, with the stable
                 toolchain
  pr-size        --compare <REF> [--body <FILE>]: the pull request's size label
  pr-hygiene     [--pr <NUMBER>]: check a pull request against the pull request
                 rules (needs `gh`; in CI the number comes from the event)
";

/// Minimum line coverage of the product crates, in percent.
const MIN_LINE_COVERAGE: &str = "95";

/// The issue forms, which `lint` checks against GitHub's schema. A test
/// keeps this list equal to the files in the folder.
const ISSUE_FORMS: [&str; 4] = [
    ".github/ISSUE_TEMPLATE/bug_report.yml",
    ".github/ISSUE_TEMPLATE/feature_request.yml",
    ".github/ISSUE_TEMPLATE/task.yml",
    ".github/ISSUE_TEMPLATE/umbrella.yml",
];

/// The issue chooser settings, which have a schema of their own.
const ISSUE_CONFIG: &str = ".github/ISSUE_TEMPLATE/config.yml";

/// Dependabot's settings, which `lint` also checks against their schema.
const DEPENDABOT_CONFIG: &str = ".github/dependabot.yml";

const CHECK_JSONSCHEMA: &str = "check-jsonschema";
const CHECK_JSONSCHEMA_INSTALL: &str = "pipx install check-jsonschema";

/// The tracked Markdown files that are not generated.
const MARKDOWN_PATHSPEC: &str = ":(attr:!linguist-generated)*.md";

const LYCHEE: &str = "lychee";
const LYCHEE_INSTALL: &str = "pipx install lychee-bin";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Task {
    Check,
    Lint,
    Test,
    Coverage {
        compare: Option<String>,
    },
    Deny,
    Package,
    Fuzz(Fuzz),
    FuzzCheck,
    Msrv,
    CheckFilters,
    Markdown,
    Links {
        compare: Option<String>,
    },
    DiffCoverage {
        compare: String,
    },
    CiSelect(Trigger),
    PrSize {
        compare: String,
        body: Option<PathBuf>,
    },
    PrHygiene {
        pr: Option<u64>,
    },
    Help,
}

/// The options after the command: `--name value`, `--name=value` or, for a
/// switch, `--name`.
struct Options {
    values: BTreeMap<String, String>,
    switches: Vec<String>,
}

impl Options {
    fn parse(args: &[String], values: &[&str], switches: &[&str]) -> Result<Self, String> {
        let mut options = Self {
            values: BTreeMap::new(),
            switches: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            let key = name.strip_prefix("--").unwrap_or_default();
            if values.contains(&key) {
                let value = match inline {
                    Some(value) => value,
                    None => args
                        .next()
                        .cloned()
                        .ok_or_else(|| format!("`{name}` needs a value"))?,
                };
                if options.values.insert(key.to_owned(), value).is_some() {
                    return Err(format!("`{name}` is given twice"));
                }
            } else if switches.contains(&key) && inline.is_none() {
                options.switches.push(key.to_owned());
            } else {
                return Err(format!("unexpected argument `{arg}`"));
            }
        }
        Ok(options)
    }

    fn take(&mut self, name: &str) -> Option<String> {
        self.values.remove(name)
    }

    fn require(&mut self, name: &str) -> Result<String, String> {
        self.take(name)
            .ok_or_else(|| format!("`--{name}` is required"))
    }

    fn switch(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }
}

impl Task {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let args: Vec<String> = args
            .iter()
            .map(|a| {
                a.to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("`{}` is not valid UTF-8", a.to_string_lossy()))
            })
            .collect::<Result<_, _>>()?;
        let Some((command, rest)) = args.split_first() else {
            return Ok(Self::Help);
        };
        let none = |task: Self| Options::parse(rest, &[], &[]).map(|_| task);
        match command.as_str() {
            "check" => none(Self::Check),
            "lint" => none(Self::Lint),
            "test" => none(Self::Test),
            "deny" => none(Self::Deny),
            "package" => none(Self::Package),
            "fuzz-check" => none(Self::FuzzCheck),
            "msrv" => none(Self::Msrv),
            "check-filters" => none(Self::CheckFilters),
            "markdown" => none(Self::Markdown),
            "help" | "-h" | "--help" => none(Self::Help),
            "coverage" => {
                let mut options = Options::parse(rest, &["compare"], &[])?;
                Ok(Self::Coverage {
                    compare: options.take("compare"),
                })
            }
            "links" => {
                let mut options = Options::parse(rest, &["compare"], &[])?;
                Ok(Self::Links {
                    compare: options.take("compare"),
                })
            }
            "diff-coverage" => {
                let mut options = Options::parse(rest, &["compare"], &[])?;
                Ok(Self::DiffCoverage {
                    compare: options.require("compare")?,
                })
            }
            "ci-select" => {
                let mut options = Options::parse(rest, &["event", "groups", "labels"], &["full"])?;
                Ok(Self::CiSelect(Trigger {
                    event: options.require("event")?,
                    groups: list(&options.take("groups").unwrap_or_default()),
                    labels: list(&options.take("labels").unwrap_or_default()),
                    full: options.switch("full"),
                }))
            }
            "pr-size" => {
                let mut options = Options::parse(rest, &["compare", "body"], &[])?;
                Ok(Self::PrSize {
                    compare: options.require("compare")?,
                    body: options.take("body").map(PathBuf::from),
                })
            }
            "fuzz" => {
                let mut options = Options::parse(rest, &["time", "input"], &[])?;
                match (options.take("time"), options.take("input")) {
                    (Some(_), Some(_)) => {
                        Err("`--time` and `--input` cannot be used together".to_owned())
                    }
                    (None, Some(input)) => Ok(Self::Fuzz(Fuzz::Reproduce { input })),
                    (time, None) => {
                        let seconds = match time {
                            Some(t) => t.parse().ok().filter(|s| *s > 0).ok_or_else(|| {
                                format!("`--time` must be a number of seconds, got `{t}`")
                            })?,
                            None => fuzz::DEFAULT_SECONDS,
                        };
                        Ok(Self::Fuzz(Fuzz::Run { seconds }))
                    }
                }
            }
            "pr-hygiene" => {
                let mut options = Options::parse(rest, &["pr"], &[])?;
                let pr = options
                    .take("pr")
                    .map(|n| {
                        n.parse()
                            .map_err(|_| format!("`--pr` must be a number, got `{n}`"))
                    })
                    .transpose()?;
                Ok(Self::PrHygiene { pr })
            }
            other => Err(format!("unknown command `{other}`")),
        }
    }
}

/// Settings that come from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ctx {
    /// Running in CI: tests use the `ci` nextest profile.
    ci: bool,
    /// `GH_TOKEN` is set: zizmor may use the GitHub API for its online audits.
    github_token: bool,
}

impl Ctx {
    fn from_env() -> Self {
        let set = |name: &str| env::var_os(name).is_some_and(|v| !v.is_empty() && v != "false");
        Self {
            ci: set("CI"),
            github_token: set("GH_TOKEN"),
        }
    }
}

/// The steps of the commands that are lists of steps.
fn steps(task: &Task, ctx: Ctx) -> Vec<Step> {
    match task {
        Task::Lint => lint(ctx),
        Task::Test => test(ctx),
        Task::Coverage { compare } => coverage(ctx, compare.as_deref()),
        Task::Deny => deny(),
        Task::Package => package(),
        Task::FuzzCheck => fuzz_check(),
        Task::Check => [lint(ctx), test(ctx), coverage(ctx, None), deny()].concat(),
        _ => Vec::new(),
    }
}

fn lint(ctx: Ctx) -> Vec<Step> {
    let zizmor = if ctx.github_token {
        Step::new("zizmor", &[".github"])
    } else {
        Step::new("zizmor", &["--offline", ".github"])
    };
    vec![
        Step::new(XTASK, &["check-filters"]),
        Step::new(CARGO, &["fmt", "--all", "--check"]),
        Step::new(
            CARGO,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ),
        Step::new(CARGO, &["doc", "--workspace", "--no-deps", "--locked"])
            .env("RUSTDOCFLAGS", "-D warnings"),
        Step::new("typos", &[]).install("cargo install typos-cli --locked"),
        Step::new("actionlint", &[]).install("pipx install actionlint-py"),
        zizmor.install("cargo install zizmor --locked"),
        Step::new(XTASK, &["markdown"]),
        Step::new(XTASK, &["links"]),
        Step::new(
            CHECK_JSONSCHEMA,
            &["--builtin-schema", "vendor.github-issue-forms"],
        )
        .args(&ISSUE_FORMS)
        .install(CHECK_JSONSCHEMA_INSTALL),
        Step::new(
            CHECK_JSONSCHEMA,
            &[
                "--builtin-schema",
                "vendor.github-issue-config",
                ISSUE_CONFIG,
            ],
        )
        .install(CHECK_JSONSCHEMA_INSTALL),
        Step::new(
            CHECK_JSONSCHEMA,
            &["--builtin-schema", "vendor.dependabot", DEPENDABOT_CONFIG],
        )
        .install(CHECK_JSONSCHEMA_INSTALL),
    ]
}

/// The fuzz targets, a workspace of their own (see `fuzz.rs`).
const FUZZ_MANIFEST: &str = "fuzz/Cargo.toml";

/// Where `fuzz-check` builds the fuzz targets.
const FUZZ_CHECK_TARGET_DIR: &str = "target/fuzz";

/// rustfmt and clippy on the fuzz targets, with the stable toolchain, so a
/// change that breaks them fails on its pull request rather than in the
/// nightly run. The build goes to target/, which CI caches.
fn fuzz_check() -> Vec<Step> {
    vec![
        Step::new(
            CARGO,
            &["fmt", "--all", "--check", "--manifest-path", FUZZ_MANIFEST],
        ),
        Step::new(
            CARGO,
            &[
                "clippy",
                "--manifest-path",
                FUZZ_MANIFEST,
                "--target-dir",
                FUZZ_CHECK_TARGET_DIR,
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ),
    ]
}

/// The workspace members that are tools, not product: never published and
/// outside the coverage gate.
const TOOL_CRATES: [&str; 3] = ["xtask", "syntax-probe", "compare"];

/// `--exclude` for each tool crate.
fn exclude_tools() -> Vec<&'static str> {
    TOOL_CRATES.iter().flat_map(|c| ["--exclude", c]).collect()
}

/// Every product crate. `cargo package` also builds each crate from its
/// packaged files. It refuses uncommitted changes, so the release workflow
/// checks exactly what is tagged.
fn package() -> Vec<Step> {
    let mut args = vec!["package", "--locked", "--workspace"];
    args.extend(exclude_tools());
    vec![Step::new(CARGO, &args)]
}

fn with_profile(step: Step, ctx: Ctx) -> Step {
    if ctx.ci {
        step.env("NEXTEST_PROFILE", "ci")
    } else {
        step
    }
}

fn test(ctx: Ctx) -> Vec<Step> {
    let step = Step::new(CARGO, &["nextest", "run", "--workspace", "--locked"])
        .install("cargo install cargo-nextest --locked");
    vec![with_profile(step, ctx)]
}

/// The gate covers the product crates. The tool crates are tested by `test`,
/// but they start other programs or rewrite files, which a coverage gate
/// measures badly.
fn coverage(ctx: Ctx, compare: Option<&str>) -> Vec<Step> {
    let mut args = vec!["llvm-cov", "nextest", "--workspace"];
    args.extend(exclude_tools());
    args.extend([
        "--locked",
        "--lcov",
        "--output-path",
        LCOV_PATH,
        "--fail-under-lines",
        MIN_LINE_COVERAGE,
    ]);
    let step =
        Step::new(CARGO, &args).install("cargo install cargo-llvm-cov cargo-nextest --locked");
    let mut steps = vec![with_profile(step, ctx)];
    if let Some(compare) = compare {
        steps.push(Step::new(XTASK, &["diff-coverage", "--compare"]).arg(compare));
    }
    steps
}

/// The workspace, then the fuzz targets, which CI builds and runs too.
fn deny() -> Vec<Step> {
    let install = "cargo install cargo-deny --locked";
    vec![
        Step::new(CARGO, &["deny", "--locked", "check"]).install(install),
        // cargo-deny reads deny.toml from the working directory, the
        // workspace root, for the fuzz lock file too.
        Step::new(
            CARGO,
            &[
                "deny",
                "--manifest-path",
                FUZZ_MANIFEST,
                "--locked",
                "check",
            ],
        )
        .install(install),
    ]
}

/// Reads `rust-version` from the `[workspace.package]` table.
fn rust_version(manifest: &str) -> Result<&str, String> {
    let mut in_table = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_table = line == "[workspace.package]";
        } else if in_table
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "rust-version"
        {
            return value
                .trim()
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .ok_or_else(|| format!("cannot read rust-version `{}`", value.trim()));
        }
    }
    Err("no rust-version in [workspace.package] of Cargo.toml".to_owned())
}

/// The paths in `git -z` output, which ends each one with a NUL.
fn nul_separated(text: &str) -> Vec<&str> {
    text.split('\0').filter(|f| !f.is_empty()).collect()
}

/// `cargo xtask markdown`: markdownlint on the tracked Markdown files.
fn markdown() -> Result<String, String> {
    let listed = git(&["ls-files", "-z", "--", MARKDOWN_PATHSPEC])?;
    let files = nul_separated(&listed);
    if files.is_empty() {
        return Ok("markdown: no Markdown files".to_owned());
    }
    let mut step =
        Step::new("markdownlint-cli2", &[]).install("npm install --global markdownlint-cli2");
    for file in &files {
        step = step.arg(*file);
    }
    step.run()?;
    Ok(format!("markdown: {} files pass", files.len()))
}

/// The lychee runs of `links`. The first checks the relative links and the
/// anchors in every file and never uses the network. The second requests the
/// external links in the changed files, so a dead link fails only the pull
/// request that touches its file.
fn link_steps(all: &[&str], changed: &[&str]) -> Vec<Step> {
    let mut steps = Vec::new();
    if !all.is_empty() {
        let offline = Step::new(
            LYCHEE,
            &["--no-progress", "--offline", "--include-fragments"],
        );
        steps.push(offline.args(all).install(LYCHEE_INSTALL));
    }
    if !changed.is_empty() {
        let online = Step::new(LYCHEE, &["--no-progress", "--max-retries", "3"]);
        steps.push(online.args(changed).install(LYCHEE_INSTALL));
    }
    steps
}

/// `cargo xtask links [--compare <REF>]`.
fn links(compare: Option<&str>) -> Result<String, String> {
    let listed = git(&["ls-files", "-z", "--", MARKDOWN_PATHSPEC])?;
    let all = nul_separated(&listed);
    let diff = match compare {
        Some(compare) => git(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--diff-filter=d",
            &format!("{compare}...HEAD"),
        ])?,
        None => String::new(),
    };
    // Keeping only the files in `all` leaves out generated files.
    let changed: Vec<&str> = nul_separated(&diff)
        .into_iter()
        .filter(|path| all.contains(path))
        .collect();
    for step in link_steps(&all, &changed) {
        say(&format!("$ {}", step.display()));
        step.run()?;
    }
    Ok(format!(
        "links: {} files pass offline, {} changed files pass online",
        all.len(),
        changed.len()
    ))
}

fn ci_select(trigger: &Trigger) -> Result<String, String> {
    let text = select::render(&select::select(trigger)?, &select::test_legs(trigger));
    github_output(&text)?;
    Ok(text.trim_end().to_owned())
}

fn say(message: &str) {
    // Nothing useful can be done if stderr is closed.
    let _ = writeln!(io::stderr().lock(), "{message}");
}

fn print(text: &str) -> ExitCode {
    match writeln!(io::stdout().lock(), "{text}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Runs a command that is written in Rust rather than as steps.
fn finish(result: Result<String, String>) -> ExitCode {
    match result {
        Ok(message) => {
            say(&message);
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let task = match Task::parse(&args) {
        Ok(task) => task,
        Err(error) => {
            say(&format!("error: {error}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    // Paths in the commands are relative to the workspace root.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."));
    if let Err(e) = env::set_current_dir(root) {
        say(&format!("error: could not enter {}: {e}", root.display()));
        return ExitCode::FAILURE;
    }
    match &task {
        Task::Help => return print(USAGE.trim_end()),
        Task::Msrv => {
            return match rust_version(include_str!("../../Cargo.toml")) {
                Ok(version) => print(version),
                Err(error) => finish(Err(error)),
            };
        }
        Task::CheckFilters => return finish(filters::check()),
        Task::Markdown => return finish(markdown()),
        Task::Links { compare } => return finish(links(compare.as_deref())),
        Task::DiffCoverage { compare } => return finish(coverage::check(compare)),
        Task::CiSelect(trigger) => return finish(ci_select(trigger)),
        Task::PrSize { compare, body } => return finish(pr_size::check(compare, body.as_deref())),
        Task::PrHygiene { pr } => return finish(hygiene::run(*pr)),
        Task::Fuzz(fuzz) => return finish(fuzz::run(fuzz)),
        Task::Check
        | Task::Lint
        | Task::Test
        | Task::Coverage { .. }
        | Task::Deny
        | Task::Package
        | Task::FuzzCheck => {}
    }
    for step in steps(&task, Ctx::from_env()) {
        say(&format!("$ {}", step.display()));
        if let Err(error) = step.run() {
            say(&format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{
        Ctx, Fuzz, ISSUE_CONFIG, ISSUE_FORMS, LCOV_PATH, MIN_LINE_COVERAGE, Step, Task, Trigger,
        coverage, deny, fuzz_check, link_steps, lint, list, nul_separated, package, rust_version,
        steps, test,
    };
    use crate::step::XTASK;
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;
    use std::path::PathBuf;

    const LOCAL: Ctx = Ctx {
        ci: false,
        github_token: false,
    };
    const CI: Ctx = Ctx {
        ci: true,
        github_token: true,
    };

    fn parse(args: &[&str]) -> Result<Task, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        Task::parse(&args)
    }

    fn lines(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::display).collect()
    }

    #[test]
    fn parses_every_command() {
        assert_eq!(parse(&["check"]), Ok(Task::Check));
        assert_eq!(parse(&["lint"]), Ok(Task::Lint));
        assert_eq!(parse(&["test"]), Ok(Task::Test));
        assert_eq!(parse(&["deny"]), Ok(Task::Deny));
        assert_eq!(parse(&["package"]), Ok(Task::Package));
        assert_eq!(parse(&["fuzz-check"]), Ok(Task::FuzzCheck));
        assert_eq!(parse(&["msrv"]), Ok(Task::Msrv));
        assert_eq!(parse(&["check-filters"]), Ok(Task::CheckFilters));
        assert_eq!(parse(&["markdown"]), Ok(Task::Markdown));
        assert_eq!(parse(&["links"]), Ok(Task::Links { compare: None }));
        assert_eq!(parse(&["coverage"]), Ok(Task::Coverage { compare: None }));
        assert_eq!(
            parse(&["fuzz"]),
            Ok(Task::Fuzz(Fuzz::Run {
                seconds: crate::fuzz::DEFAULT_SECONDS
            }))
        );
        let helps: [&[&str]; 4] = [&[], &["help"], &["-h"], &["--help"]];
        for help in helps {
            assert_eq!(parse(help), Ok(Task::Help));
        }
    }

    #[test]
    fn parses_options() {
        let compare = Some("origin/main".to_owned());
        assert_eq!(
            parse(&["coverage", "--compare", "origin/main"]),
            Ok(Task::Coverage {
                compare: compare.clone()
            })
        );
        assert_eq!(
            parse(&["coverage", "--compare=origin/main"]),
            Ok(Task::Coverage { compare })
        );
        assert_eq!(
            parse(&["links", "--compare", "origin/main"]),
            Ok(Task::Links {
                compare: Some("origin/main".into())
            })
        );
        assert_eq!(
            parse(&["diff-coverage", "--compare", "main"]),
            Ok(Task::DiffCoverage {
                compare: "main".into()
            })
        );
        assert_eq!(
            parse(&["pr-size", "--compare", "main", "--body", "b.md"]),
            Ok(Task::PrSize {
                compare: "main".into(),
                body: Some(PathBuf::from("b.md"))
            })
        );
        assert_eq!(
            parse(&["ci-select", "--event", "push", "--groups", "", "--full"]),
            Ok(Task::CiSelect(Trigger {
                event: "push".into(),
                groups: list(""),
                labels: list(""),
                full: true,
            }))
        );
    }

    #[test]
    fn parses_fuzz() {
        assert_eq!(
            parse(&["fuzz", "--time", "600"]),
            Ok(Task::Fuzz(Fuzz::Run { seconds: 600 }))
        );
        assert_eq!(
            parse(&["fuzz", "--input=fuzz/artifacts/parse/crash-1"]),
            Ok(Task::Fuzz(Fuzz::Reproduce {
                input: "fuzz/artifacts/parse/crash-1".into()
            }))
        );
    }

    #[test]
    fn parses_pr_hygiene() {
        assert_eq!(parse(&["pr-hygiene"]), Ok(Task::PrHygiene { pr: None }));
        assert_eq!(
            parse(&["pr-hygiene", "--pr", "12"]),
            Ok(Task::PrHygiene { pr: Some(12) })
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        let cases: [(&[&str], &str); 14] = [
            (&["deploy"], "unknown command `deploy`"),
            (&["lint", "now"], "unexpected argument `now`"),
            (&["coverage", "--compare"], "`--compare` needs a value"),
            (&["coverage", "--full"], "unexpected argument `--full`"),
            (
                &["ci-select", "--full=yes", "--event", "x"],
                "unexpected argument `--full=yes`",
            ),
            (&["ci-select"], "`--event` is required"),
            (&["diff-coverage"], "`--compare` is required"),
            (
                &["pr-hygiene", "--pr", "x"],
                "`--pr` must be a number, got `x`",
            ),
            (&["pr-hygiene", "12"], "unexpected argument `12`"),
            (
                &["fuzz", "--time", "1m"],
                "`--time` must be a number of seconds, got `1m`",
            ),
            (
                &["fuzz", "--time", "0"],
                "`--time` must be a number of seconds, got `0`",
            ),
            (
                &["fuzz", "--time", "5", "--input", "a"],
                "`--time` and `--input` cannot be used together",
            ),
            (&["fuzz", "--input"], "`--input` needs a value"),
            (
                &["pr-size", "--compare", "a", "--compare", "b"],
                "`--compare` is given twice",
            ),
        ];
        for (args, error) in cases {
            assert_eq!(parse(args), Err(error.to_owned()), "{args:?}");
        }
    }

    #[test]
    fn every_issue_form_is_checked() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/ISSUE_TEMPLATE");
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let name = entry.unwrap().file_name();
                format!(".github/ISSUE_TEMPLATE/{}", name.to_string_lossy())
            })
            .filter(|path| path != ISSUE_CONFIG)
            .collect();
        found.sort();
        assert_eq!(found, ISSUE_FORMS);
    }

    #[test]
    fn lint_denies_warnings_everywhere() {
        assert_eq!(
            lines(&lint(LOCAL)),
            [
                "xtask check-filters",
                "cargo fmt --all --check",
                "cargo clippy --workspace --all-targets --locked -- -D warnings",
                "RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps --locked",
                "typos",
                "actionlint",
                "zizmor --offline .github",
                "xtask markdown",
                "xtask links",
                concat!(
                    "check-jsonschema --builtin-schema vendor.github-issue-forms",
                    " .github/ISSUE_TEMPLATE/bug_report.yml .github/ISSUE_TEMPLATE/feature_request.yml",
                    " .github/ISSUE_TEMPLATE/task.yml .github/ISSUE_TEMPLATE/umbrella.yml",
                ),
                "check-jsonschema --builtin-schema vendor.github-issue-config .github/ISSUE_TEMPLATE/config.yml",
                "check-jsonschema --builtin-schema vendor.dependabot .github/dependabot.yml",
            ]
        );
        assert!(lines(&lint(CI)).contains(&"zizmor .github".to_owned()));
    }

    #[test]
    fn links_checks_every_file_offline_and_changed_files_online() {
        assert_eq!(
            lines(&link_steps(&["README.md", "docs/a.md"], &["docs/a.md"])),
            [
                "lychee --no-progress --offline --include-fragments README.md docs/a.md",
                "lychee --no-progress --max-retries 3 docs/a.md",
            ]
        );
        assert_eq!(
            lines(&link_steps(&["README.md"], &[])),
            ["lychee --no-progress --offline --include-fragments README.md"]
        );
        assert_eq!(lines(&link_steps(&[], &[])), Vec::<String>::new());
    }

    #[test]
    fn fuzz_check_formats_and_lints_the_fuzz_target() {
        assert_eq!(
            lines(&fuzz_check()),
            [
                "cargo fmt --all --check --manifest-path fuzz/Cargo.toml",
                "cargo clippy --manifest-path fuzz/Cargo.toml --target-dir target/fuzz --all-targets --locked -- -D warnings",
            ]
        );
        assert_eq!(steps(&Task::FuzzCheck, CI), fuzz_check());
    }

    #[test]
    fn package_leaves_out_the_tools() {
        assert_eq!(
            lines(&package()),
            [
                "cargo package --locked --workspace --exclude xtask --exclude syntax-probe --exclude compare"
            ]
        );
    }

    /// The packages of `Cargo.lock` that are in the workspace: those with no
    /// `source`.
    fn workspace_members(lock: &str) -> Vec<&str> {
        lock.split("[[package]]")
            .skip(1)
            .filter(|block| !block.lines().any(|l| l.starts_with("source = ")))
            .filter_map(|block| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix("name = \""))
                    .and_then(|rest| rest.strip_suffix('"'))
            })
            .collect()
    }

    #[test]
    fn release_please_bumps_every_workspace_crate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
        let config = fs::read_to_string(root.join("release-please-config.json")).unwrap();
        assert!(config.contains(r#""jsonpath": "$.workspace.package.version""#));
        let members = workspace_members(&lock);
        assert!(members.contains(&"racewater") && members.contains(&"xtask"));
        for name in members {
            // A crate missing here keeps its old version in Cargo.lock, and
            // `--locked` fails on the release pull request.
            assert!(
                config.contains(&format!("@.name.value=='{name}'")),
                "add {name} to the Cargo.lock jsonpath in release-please-config.json"
            );
        }
        // A workspace crate used by another one is in [workspace.dependencies]
        // with a `path` and a `version`, which publishing needs. release-please
        // bumps that version, so it must equal the workspace version.
        assert!(config.contains(r#""jsonpath": "$.workspace.dependencies[?(@.path)].version""#));
        let cargo = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let version = cargo
            .lines()
            .skip_while(|l| *l != "[workspace.package]")
            .find_map(|l| l.strip_prefix("version = "))
            .unwrap();
        let path_dependencies = cargo
            .lines()
            .skip_while(|l| *l != "[workspace.dependencies]")
            .take_while(|l| !l.starts_with("[workspace.lints"))
            .filter(|l| !l.starts_with('#') && l.contains(" path = "));
        for line in path_dependencies {
            assert!(
                line.contains(&format!("version = {version}")),
                "{line}: give it `version = {version}`, the workspace version"
            );
        }
        let mut manifests = vec![
            root.join("xtask/Cargo.toml"),
            root.join("compat/compare/Cargo.toml"),
            root.join("compat/syntax-probe/Cargo.toml"),
        ];
        for entry in fs::read_dir(root.join("crates")).unwrap() {
            manifests.push(entry.unwrap().path().join("Cargo.toml"));
        }
        for manifest in manifests {
            let text = fs::read_to_string(&manifest).unwrap();
            assert!(
                text.contains("\nversion.workspace = true\n"),
                "{} must use the workspace version, which release-please bumps",
                manifest.display()
            );
        }
    }

    /// The fuzz targets have a Cargo.lock of their own, which holds the
    /// workspace crates they use. release-please must bump those too, or
    /// `--locked` fails on the release pull request.
    #[test]
    fn release_please_bumps_the_fuzz_lockfile() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let lock = fs::read_to_string(root.join("fuzz/Cargo.lock")).unwrap();
        let config = fs::read_to_string(root.join("release-please-config.json")).unwrap();
        let entry = config
            .split_once(r#""path": "fuzz/Cargo.lock","#)
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(entry, _)| entry)
            .expect("add fuzz/Cargo.lock to the extra-files in release-please-config.json");
        let members = workspace_members(&lock);
        assert!(members.contains(&"racewater-sql"));
        for name in members {
            // The fuzz crate keeps version 0.0.0: it is never released.
            if name != "racewater-fuzz" {
                assert!(
                    entry.contains(&format!("@.name.value=='{name}'")),
                    "add {name} to the fuzz/Cargo.lock jsonpath in release-please-config.json"
                );
            }
        }
    }

    #[test]
    fn workspace_members_skip_registry_packages() {
        let lock = concat!(
            "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\n",
            "[[package]]\nname = \"dep\"\nversion = \"2.0.0\"\n",
            "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        );
        assert_eq!(workspace_members(lock), ["a"]);
    }

    #[test]
    fn splits_nul_separated_paths() {
        assert_eq!(nul_separated("a.md\0b c.md\0"), ["a.md", "b c.md"]);
        assert_eq!(nul_separated(""), Vec::<&str>::new());
    }

    #[test]
    fn test_uses_the_ci_profile_only_in_ci() {
        assert_eq!(test(LOCAL)[0].env, Vec::<(&str, &str)>::new());
        assert_eq!(test(CI)[0].env, [("NEXTEST_PROFILE", "ci")]);
        assert_eq!(
            lines(&test(LOCAL)),
            ["cargo nextest run --workspace --locked"]
        );
    }

    #[test]
    fn coverage_gates_the_product_crates() {
        let step = &coverage(LOCAL, None)[0];
        let has = |pair: [&str; 2]| step.args.windows(2).any(|w| w == pair);
        assert!(has(["--exclude", "xtask"]));
        assert!(has(["--exclude", "syntax-probe"]));
        assert!(has(["--exclude", "compare"]));
        assert!(has(["--fail-under-lines", MIN_LINE_COVERAGE]));
        assert!(has(["--output-path", LCOV_PATH]));
        assert_eq!(coverage(CI, None)[0].env, [("NEXTEST_PROFILE", "ci")]);
        assert_eq!(coverage(LOCAL, None).len(), 1);
    }

    #[test]
    fn coverage_with_compare_checks_the_changed_lines() {
        let steps = coverage(LOCAL, Some("origin/main"));
        assert_eq!(
            lines(&steps[1..]),
            ["xtask diff-coverage --compare origin/main"]
        );
    }

    #[test]
    fn check_runs_every_gate() {
        let expected = [lint(CI), test(CI), coverage(CI, None), deny()].concat();
        assert_eq!(steps(&Task::Check, CI), expected);
        assert_eq!(
            lines(&deny()),
            [
                "cargo deny --locked check",
                "cargo deny --manifest-path fuzz/Cargo.toml --locked check",
            ]
        );
        assert_eq!(steps(&Task::Help, CI), Vec::<Step>::new());
    }

    #[test]
    fn every_external_tool_says_how_to_install_it() {
        for step in steps(&Task::Check, LOCAL) {
            let builtin = step.program == XTASK
                || (step.program == "cargo"
                    && ["fmt", "clippy", "doc"].contains(&step.args[0].as_str()));
            assert_eq!(step.install.is_none(), builtin, "{}", step.display());
        }
    }

    #[test]
    fn reads_the_workspace_rust_version() {
        let manifest = "[package]\nrust-version = \"1.0\"\n\n[workspace.package]\nedition = \"2024\"\nrust-version = \"1.95\"\n";
        assert_eq!(rust_version(manifest), Ok("1.95"));
        assert!(rust_version("[workspace.package]\nrust-version = 1.95\n").is_err());
        assert!(rust_version("[package]\nrust-version = \"1.95\"\n").is_err());
        assert!(rust_version(include_str!("../../Cargo.toml")).is_ok());
    }
}
