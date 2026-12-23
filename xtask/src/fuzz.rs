//! `cargo xtask fuzz`: the cargo-fuzz target of the parser, as the nightly
//! Fuzz workflow runs it.
//!
//! The target is in `fuzz/`, a workspace of its own. cargo-fuzz needs a
//! nightly toolchain, pinned here by date so a run can be repeated. The seed
//! corpus is copied from the syntax samples and the cases before each run,
//! into `fuzz/corpus/parse/`, which git ignores, so the seeds always follow
//! the committed SQL. What the fuzzer finds there is kept between local runs.

use std::fs;
use std::path::Path;

use crate::say;
use crate::step::{CARGO, Step, git};

/// The nightly toolchain that builds the fuzz target. Update it by hand.
pub(crate) const TOOLCHAIN: &str = "nightly-2026-12-15";

/// How long a run lasts when `--time` is not given, in seconds.
pub(crate) const DEFAULT_SECONDS: u64 = 60;

/// The fuzz target.
const TARGET: &str = "parse";

/// The corpus that libFuzzer reads and adds to.
const CORPUS: &str = "fuzz/corpus/parse";

/// The tracked files that seed the corpus.
const SEEDS_PATHSPEC: [&str; 2] = ["compat/syntax/*.sql", "compat/cases/*/job.sql"];

/// Longest time libFuzzer may spend on one input before it reports a hang,
/// in seconds.
const INPUT_TIMEOUT: &str = "-timeout=10";

const CARGO_FUZZ_INSTALL: &str = "cargo install cargo-fuzz --locked";

/// What `cargo xtask fuzz` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fuzz {
    /// Fuzz for this many seconds.
    Run { seconds: u64 },
    /// Run the target once on this input, such as a crash from CI.
    Reproduce { input: String },
}

/// The name of a seed in the corpus: its path without `compat/`, with `-`
/// for `/`, so seeds from different folders never collide.
fn seed_name(path: &str) -> String {
    path.strip_prefix("compat/")
        .unwrap_or(path)
        .replace('/', "-")
}

/// The tracked seed files of the repository at `root`, relative to it.
fn seeds(root: &str) -> Result<Vec<String>, String> {
    let mut args = vec!["-C", root, "ls-files", "-z", "--"];
    args.extend(SEEDS_PATHSPEC);
    let listed = git(&args)?;
    Ok(listed
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Copies every seed into the corpus and returns how many there are.
fn copy_seeds() -> Result<usize, String> {
    let seeds = seeds(".")?;
    if seeds.is_empty() {
        return Err("no seed files in compat/".to_owned());
    }
    fs::create_dir_all(CORPUS).map_err(|e| format!("could not create {CORPUS}: {e}"))?;
    for seed in &seeds {
        let to = Path::new(CORPUS).join(seed_name(seed));
        fs::copy(seed, &to)
            .map_err(|e| format!("could not copy {seed} to {}: {e}", to.display()))?;
    }
    Ok(seeds.len())
}

/// The steps: install the nightly toolchain, check that `fuzz/Cargo.lock` is
/// up to date (cargo-fuzz has no `--locked`), then run the target.
pub(crate) fn steps(fuzz: &Fuzz) -> Vec<Step> {
    let run = Step::new(
        "rustup",
        &[
            "run",
            TOOLCHAIN,
            "cargo",
            "fuzz",
            "run",
            "--fuzz-dir",
            "fuzz",
            "--debug-assertions",
            TARGET,
        ],
    );
    let run = match fuzz {
        Fuzz::Run { seconds } => run
            .args(&[CORPUS, "--"])
            .arg(format!("-max_total_time={seconds}"))
            .arg(INPUT_TIMEOUT),
        Fuzz::Reproduce { input } => run.arg(input.as_str()),
    };
    vec![
        Step::new(
            "rustup",
            &["toolchain", "install", TOOLCHAIN, "--profile", "minimal"],
        )
        .install("https://rustup.rs"),
        Step::new(
            CARGO,
            &["fetch", "--locked", "--manifest-path", "fuzz/Cargo.toml"],
        ),
        run.install(CARGO_FUZZ_INSTALL),
    ]
}

/// `cargo xtask fuzz`.
pub(crate) fn run(fuzz: &Fuzz) -> Result<String, String> {
    if let Fuzz::Run { .. } = fuzz {
        let count = copy_seeds()?;
        say(&format!("fuzz: {count} seeds copied to {CORPUS}"));
    }
    for step in steps(fuzz) {
        say(&format!("$ {}", step.display()));
        step.run()?;
    }
    Ok(match fuzz {
        Fuzz::Run { seconds } => format!("fuzz: no crash in {seconds} seconds"),
        Fuzz::Reproduce { input } => format!("fuzz: {input} does not crash"),
    })
}

#[cfg(test)]
mod tests {
    use super::{Fuzz, TOOLCHAIN, seed_name, seeds, steps};
    use crate::step::{Step, git};

    fn lines(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::display).collect()
    }

    #[test]
    fn run_installs_the_nightly_and_fuzzes_for_the_time() {
        assert_eq!(
            lines(&steps(&Fuzz::Run { seconds: 600 })),
            [
                format!("rustup toolchain install {TOOLCHAIN} --profile minimal"),
                "cargo fetch --locked --manifest-path fuzz/Cargo.toml".to_owned(),
                format!(
                    "rustup run {TOOLCHAIN} cargo fuzz run --fuzz-dir fuzz --debug-assertions parse fuzz/corpus/parse -- -max_total_time=600 -timeout=10"
                ),
            ]
        );
    }

    #[test]
    fn reproduce_runs_the_one_input() {
        let steps = steps(&Fuzz::Reproduce {
            input: "crash-1".to_owned(),
        });
        assert_eq!(
            steps[2].display(),
            format!(
                "rustup run {TOOLCHAIN} cargo fuzz run --fuzz-dir fuzz --debug-assertions parse crash-1"
            )
        );
        assert_eq!(steps[2].install, Some("cargo install cargo-fuzz --locked"));
    }

    #[test]
    fn toolchain_is_a_dated_nightly() {
        let date = TOOLCHAIN.strip_prefix("nightly-").unwrap();
        let parts: Vec<&str> = date.split('-').collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [4, 2, 2]);
        assert!(date.chars().all(|c| c.is_ascii_digit() || c == '-'));
    }

    #[test]
    fn seed_names_keep_the_folder() {
        assert_eq!(
            seed_name("compat/syntax/08_tumble_tvf.sql"),
            "syntax-08_tumble_tvf.sql"
        );
        assert_eq!(
            seed_name("compat/cases/filter_is_null/job.sql"),
            "cases-filter_is_null-job.sql"
        );
        assert_eq!(seed_name("other.sql"), "other.sql");
    }

    #[test]
    fn seeds_are_the_samples_and_every_case() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let seeds = seeds(root).unwrap();
        assert!(seeds.contains(&"compat/syntax/01_create_table_watermark.sql".to_owned()));
        let cases = git(&["-C", root, "ls-files", "--", "compat/cases/*/expected.txt"]).unwrap();
        assert_ne!(cases, "");
        for case in cases.lines() {
            let job = case.replace("expected.txt", "job.sql");
            assert!(seeds.contains(&job), "{job} is not a seed");
        }
    }
}
