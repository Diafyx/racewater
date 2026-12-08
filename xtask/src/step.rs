//! External programs: running a step, and reading a program's output.

use std::env;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;

/// Runs `cargo`, the cargo that runs xtask, so every step uses the same
/// toolchain.
pub(crate) const CARGO: &str = "cargo";

/// Runs this xtask binary again, for the commands that are written in Rust.
pub(crate) const XTASK: &str = "xtask";

/// One program to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) program: &'static str,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(&'static str, &'static str)>,
    /// How to install the tool, shown when the step cannot run or fails.
    pub(crate) install: Option<&'static str>,
}

impl Step {
    pub(crate) fn new(program: &'static str, args: &[&str]) -> Self {
        Self {
            program,
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: Vec::new(),
            install: None,
        }
    }

    pub(crate) fn args(mut self, args: &[&str]) -> Self {
        self.args.extend(args.iter().map(|a| (*a).to_owned()));
        self
    }

    pub(crate) fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub(crate) fn env(mut self, key: &'static str, value: &'static str) -> Self {
        self.env.push((key, value));
        self
    }

    pub(crate) fn install(mut self, how: &'static str) -> Self {
        self.install = Some(how);
        self
    }

    /// The command line as a person would type it.
    pub(crate) fn display(&self) -> String {
        let mut parts: Vec<String> = self.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        parts.push(self.program.to_owned());
        parts.extend(self.args.iter().cloned());
        parts.join(" ")
    }

    fn command(&self) -> Result<Command, String> {
        let program = match self.program {
            CARGO => env::var_os("CARGO").unwrap_or_else(|| OsString::from(CARGO)),
            XTASK => env::current_exe()
                .map_err(|e| format!("could not find the xtask binary: {e}"))?
                .into_os_string(),
            name => OsString::from(name),
        };
        let mut command = Command::new(program);
        command.args(&self.args).envs(self.env.iter().copied());
        Ok(command)
    }

    fn hint(&self) -> String {
        self.install
            .map_or_else(String::new, |how| format!(" If it is not installed: {how}"))
    }

    /// Runs the step with the terminal as its input and output.
    pub(crate) fn run(&self) -> Result<(), String> {
        let status = self
            .command()?
            .status()
            .map_err(|e| format!("could not start `{}`: {e}.{}", self.program, self.hint()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "`{}` failed ({status}).{}",
                self.display(),
                self.hint()
            ))
        }
    }

    /// Runs the step, writes `input` to it, and returns what it printed.
    pub(crate) fn output(&self, input: &str) -> Result<String, String> {
        match self.capture(input)? {
            (true, stdout) => Ok(stdout),
            (false, _) => Err(format!("`{}` failed.", self.display())),
        }
    }

    /// Like `output`, but a program that fails is not an error: returns
    /// whether it succeeded, with what it printed.
    pub(crate) fn capture(&self, input: &str) -> Result<(bool, String), String> {
        let mut child = self
            .command()?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("could not start `{}`: {e}.{}", self.program, self.hint()))?;
        // Write from another thread, so a program that prints a lot before it
        // reads all its input cannot block on a full pipe.
        let stdin = child.stdin.take();
        let input = input.to_owned();
        let writer = thread::spawn(move || match stdin {
            Some(mut stdin) => stdin.write_all(input.as_bytes()),
            None => Ok(()),
        });
        let out = child
            .wait_with_output()
            .map_err(|e| format!("`{}` did not finish: {e}", self.display()))?;
        writer
            .join()
            .map_err(|_| format!("writing to `{}` panicked", self.display()))?
            .map_err(|e| format!("could not write to `{}`: {e}", self.display()))?;
        let stdout = String::from_utf8(out.stdout)
            .map_err(|_| format!("`{}` printed text that is not UTF-8", self.display()))?;
        Ok((out.status.success(), stdout))
    }
}

/// Runs git with `args` and returns what it printed.
pub(crate) fn git(args: &[&str]) -> Result<String, String> {
    Step::new("git", args).output("")
}

/// Runs git with `args`, writes `input` to it, and returns what it printed.
pub(crate) fn git_with_input(args: &[&str], input: &str) -> Result<String, String> {
    Step::new("git", args).output(input)
}

/// Appends `text` to the file in `$GITHUB_OUTPUT`, when it is set, so later
/// steps of the CI job can read it.
pub(crate) fn github_output(text: &str) -> Result<(), String> {
    append_to_env_file("GITHUB_OUTPUT", text)
}

/// Appends `text` to the file in `$GITHUB_STEP_SUMMARY`, when it is set, so
/// it shows on the CI job's summary page.
pub(crate) fn github_summary(text: &str) -> Result<(), String> {
    append_to_env_file("GITHUB_STEP_SUMMARY", text)
}

fn append_to_env_file(variable: &str, text: &str) -> Result<(), String> {
    let Some(path) = env::var_os(variable) else {
        return Ok(());
    };
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("could not write to ${variable}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{CARGO, Step, git};

    #[test]
    fn display_puts_the_environment_first() {
        let step = Step::new("tool", &["a"]).arg("b").env("KEY", "value");
        assert_eq!(step.display(), "KEY=value tool a b");
    }

    #[test]
    fn run_succeeds_and_fails_with_the_program() {
        assert_eq!(Step::new(CARGO, &["--version"]).run(), Ok(()));

        let failing = Step::new(CARGO, &["no-such-subcommand-xtask"]).install("nothing");
        let error = failing.run().unwrap_err();
        assert!(error.contains("cargo no-such-subcommand-xtask"), "{error}");
        assert!(error.contains("If it is not installed: nothing"), "{error}");
    }

    #[test]
    fn run_explains_a_missing_program() {
        let missing = Step::new("no-such-program-xtask", &[]).install("install it");
        let error = missing.run().unwrap_err();
        assert!(
            error.starts_with("could not start `no-such-program-xtask`"),
            "{error}"
        );
        assert!(
            error.ends_with("If it is not installed: install it"),
            "{error}"
        );
    }

    #[test]
    fn output_returns_what_the_program_printed() {
        let version = Step::new(CARGO, &["--version"]).output("").unwrap();
        assert!(version.starts_with("cargo "), "{version}");
        assert!(git(&["no-such-git-command"]).is_err());
        let (ok, _) = Step::new("git", &["no-such-git-command"])
            .capture("")
            .unwrap();
        assert!(!ok);
    }
}
