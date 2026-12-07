//! Repository tasks: `cargo xtask <command>`.
//!
//! CI runs these commands and nothing else, so a local run and CI always run
//! the same checks. Each command is a list of steps; a step is one external
//! program. The lists are plain data, so the tests check them without running
//! anything.

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <COMMAND>

Commands:
  check     lint, test and coverage: everything CI runs on a pull request
  lint      rustfmt, clippy, rustdoc and typos
  test      the workspace tests, with cargo-nextest
  coverage  the tests with coverage, and the coverage gate
  help      print this message
";

/// Minimum line coverage of the product crates, in percent.
const MIN_LINE_COVERAGE: &str = "95";

/// Where `coverage` writes its report, for diff coverage in CI.
const LCOV_PATH: &str = "target/lcov.info";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    Check,
    Lint,
    Test,
    Coverage,
    Help,
}

impl Task {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let first = match args {
            [] => return Ok(Self::Help),
            [one] => one.to_str().ok_or("the command is not valid UTF-8")?,
            [_, extra, ..] => {
                return Err(format!(
                    "expected one command, got an extra argument `{}`",
                    extra.to_string_lossy()
                ));
            }
        };
        match first {
            "check" => Ok(Self::Check),
            "lint" => Ok(Self::Lint),
            "test" => Ok(Self::Test),
            "coverage" => Ok(Self::Coverage),
            "help" | "-h" | "--help" => Ok(Self::Help),
            other => Err(format!("unknown command `{other}`")),
        }
    }
}

/// Settings that come from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ctx {
    /// Running in CI: tests use the `ci` nextest profile.
    ci: bool,
}

impl Ctx {
    fn from_env() -> Self {
        let ci = env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
        Self { ci }
    }
}

/// One external program to run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    program: &'static str,
    args: Vec<&'static str>,
    env: Vec<(&'static str, &'static str)>,
    /// How to install the tool, shown when the step cannot run or fails.
    install: Option<&'static str>,
}

impl Step {
    fn new(program: &'static str, args: &[&'static str]) -> Self {
        Self {
            program,
            args: args.to_vec(),
            env: Vec::new(),
            install: None,
        }
    }

    fn env(mut self, key: &'static str, value: &'static str) -> Self {
        self.env.push((key, value));
        self
    }

    fn install(mut self, how: &'static str) -> Self {
        self.install = Some(how);
        self
    }

    /// The command line as a person would type it.
    fn display(&self) -> String {
        let mut parts: Vec<String> = self.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        parts.push(self.program.to_owned());
        parts.extend(self.args.iter().map(|a| (*a).to_owned()));
        parts.join(" ")
    }
}

fn steps(task: Task, ctx: Ctx) -> Vec<Step> {
    match task {
        Task::Help => Vec::new(),
        Task::Lint => lint(),
        Task::Test => test(ctx),
        Task::Coverage => coverage(ctx),
        Task::Check => [lint(), test(ctx), coverage(ctx)].concat(),
    }
}

fn lint() -> Vec<Step> {
    vec![
        Step::new("cargo", &["fmt", "--all", "--check"]),
        Step::new(
            "cargo",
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
        Step::new("cargo", &["doc", "--workspace", "--no-deps", "--locked"])
            .env("RUSTDOCFLAGS", "-D warnings"),
        Step::new("typos", &[]).install("cargo install typos-cli --locked"),
    ]
}

fn with_profile(step: Step, ctx: Ctx) -> Step {
    if ctx.ci {
        step.env("NEXTEST_PROFILE", "ci")
    } else {
        step
    }
}

fn test(ctx: Ctx) -> Vec<Step> {
    let step = Step::new("cargo", &["nextest", "run", "--workspace", "--locked"])
        .install("cargo install cargo-nextest --locked");
    vec![with_profile(step, ctx)]
}

/// The gate covers the product crates. `xtask` is tested by `test`, but its
/// job is to start other programs, which a coverage gate measures badly.
fn coverage(ctx: Ctx) -> Vec<Step> {
    let step = Step::new(
        "cargo",
        &[
            "llvm-cov",
            "nextest",
            "--workspace",
            "--exclude",
            "xtask",
            "--locked",
            "--lcov",
            "--output-path",
            LCOV_PATH,
            "--fail-under-lines",
            MIN_LINE_COVERAGE,
        ],
    )
    .install("cargo install cargo-llvm-cov cargo-nextest --locked");
    vec![with_profile(step, ctx)]
}

/// Runs one step. `cargo` is the cargo that runs xtask, so every step uses
/// the pinned toolchain.
fn run(step: &Step) -> Result<(), String> {
    let program = match (step.program, env::var_os("CARGO")) {
        ("cargo", Some(cargo)) => cargo,
        (name, _) => OsString::from(name),
    };
    let hint = step
        .install
        .map_or_else(String::new, |how| format!(" If it is not installed: {how}"));
    let status = Command::new(program)
        .args(&step.args)
        .envs(step.env.iter().copied())
        .status()
        .map_err(|e| format!("could not start `{}`: {e}.{hint}", step.program))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{}` failed ({status}).{hint}", step.display()))
    }
}

fn say(message: &str) {
    // Nothing useful can be done if stderr is closed.
    let _ = writeln!(io::stderr().lock(), "{message}");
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
    if task == Task::Help {
        return match io::stdout().lock().write_all(USAGE.as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    for step in steps(task, Ctx::from_env()) {
        say(&format!("$ {}", step.display()));
        if let Err(error) = run(&step) {
            say(&format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{Ctx, LCOV_PATH, MIN_LINE_COVERAGE, Step, Task, coverage, lint, run, steps, test};
    use std::ffi::OsString;

    const LOCAL: Ctx = Ctx { ci: false };
    const CI: Ctx = Ctx { ci: true };

    fn parse(args: &[&str]) -> Result<Task, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        Task::parse(&args)
    }

    #[test]
    fn parses_every_command() {
        assert_eq!(parse(&["check"]), Ok(Task::Check));
        assert_eq!(parse(&["lint"]), Ok(Task::Lint));
        assert_eq!(parse(&["test"]), Ok(Task::Test));
        assert_eq!(parse(&["coverage"]), Ok(Task::Coverage));
        let helps: [&[&str]; 4] = [&[], &["help"], &["-h"], &["--help"]];
        for help in helps {
            assert_eq!(parse(help), Ok(Task::Help));
        }
    }

    #[test]
    fn rejects_unknown_and_extra_arguments() {
        assert_eq!(parse(&["deploy"]), Err("unknown command `deploy`".into()));
        assert!(parse(&["lint", "now"]).unwrap_err().contains("`now`"));
    }

    #[test]
    fn lint_denies_warnings_everywhere() {
        let lines: Vec<String> = lint().iter().map(Step::display).collect();
        assert_eq!(
            lines,
            [
                "cargo fmt --all --check",
                "cargo clippy --workspace --all-targets --locked -- -D warnings",
                "RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps --locked",
                "typos",
            ]
        );
    }

    #[test]
    fn test_uses_the_ci_profile_only_in_ci() {
        assert_eq!(test(LOCAL)[0].env, Vec::<(&str, &str)>::new());
        assert_eq!(test(CI)[0].env, [("NEXTEST_PROFILE", "ci")]);
        assert_eq!(
            test(LOCAL)[0].display(),
            "cargo nextest run --workspace --locked"
        );
    }

    #[test]
    fn coverage_gates_the_product_crates() {
        let step = &coverage(LOCAL)[0];
        assert!(step.args.windows(2).any(|w| w == ["--exclude", "xtask"]));
        assert!(
            step.args
                .windows(2)
                .any(|w| w == ["--fail-under-lines", MIN_LINE_COVERAGE])
        );
        assert!(
            step.args
                .windows(2)
                .any(|w| w == ["--output-path", LCOV_PATH])
        );
        assert_eq!(coverage(CI)[0].env, [("NEXTEST_PROFILE", "ci")]);
    }

    #[test]
    fn check_is_lint_then_test_then_coverage() {
        let expected = [lint(), test(CI), coverage(CI)].concat();
        assert_eq!(steps(Task::Check, CI), expected);
        assert_eq!(steps(Task::Help, CI), Vec::<Step>::new());
    }

    #[test]
    fn every_external_tool_says_how_to_install_it() {
        for step in steps(Task::Check, LOCAL) {
            let is_cargo_builtin =
                step.program == "cargo" && ["fmt", "clippy", "doc"].contains(&step.args[0]);
            assert_eq!(
                step.install.is_none(),
                is_cargo_builtin,
                "{}",
                step.display()
            );
        }
    }

    #[test]
    fn run_succeeds_and_fails_with_the_program() {
        assert_eq!(run(&Step::new("cargo", &["--version"])), Ok(()));

        let failing = Step::new("cargo", &["no-such-subcommand-xtask"]).install("nothing");
        let error = run(&failing).unwrap_err();
        assert!(error.contains("cargo no-such-subcommand-xtask"), "{error}");
        assert!(error.contains("If it is not installed: nothing"), "{error}");
    }

    #[test]
    fn run_explains_a_missing_program() {
        let missing = Step::new("no-such-program-xtask", &[]).install("install it");
        let error = run(&missing).unwrap_err();
        assert!(
            error.starts_with("could not start `no-such-program-xtask`"),
            "{error}"
        );
        assert!(
            error.ends_with("If it is not installed: install it"),
            "{error}"
        );
    }
}
