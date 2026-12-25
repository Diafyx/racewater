//! Reads the arguments and runs the command they ask for.

use std::fs;
use std::io::Write;

use crate::check::check;

/// Every statement was read, or help or the version was printed.
pub(crate) const SUCCESS: u8 = 0;
/// `check` found statements that racewater does not support yet.
pub(crate) const NOT_SUPPORTED: u8 = 1;
/// The arguments were wrong, the file could not be read, or the output
/// could not be written.
pub(crate) const TROUBLE: u8 = 2;

const HELP: &str = "\
racewater: a stream processing engine in Rust, compatible with Apache Flink SQL

Usage: racewater [OPTIONS]
       racewater check <FILE>

Commands:
  check <FILE>  Report, statement by statement, what racewater can read in a
                Flink SQL file

Options:
  -h, --help     Print help
  -V, --version  Print version

Exit status of check:
  0  every statement was read
  1  some statements are not supported yet
  2  the arguments are wrong or the file cannot be read
";

/// What the command line was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Help,
    Version,
    /// Check the file at this path.
    Check(String),
    /// The arguments are wrong; the message says how.
    Usage(String),
}

fn unexpected(arg: &str) -> Action {
    Action::Usage(format!("unexpected argument `{arg}`"))
}

/// Reads the arguments, without the program name.
fn parse<I: IntoIterator<Item = String>>(args: I) -> Action {
    let mut args = args.into_iter();
    let (first, second, third) = (args.next(), args.next(), args.next());
    let Some(first) = first else {
        return Action::Help;
    };
    match (first.as_str(), second, third) {
        ("check", None, _) => Action::Usage("`check` needs a file: racewater check <FILE>".into()),
        ("check", Some(_), Some(extra))
        | ("-h" | "--help" | "-V" | "--version", Some(extra), _) => unexpected(&extra),
        ("check", Some(file), None) => match file.as_str() {
            "-h" | "--help" => Action::Help,
            flag if flag.starts_with('-') => unexpected(flag),
            _ => Action::Check(file),
        },
        ("-h" | "--help", None, _) => Action::Help,
        ("-V" | "--version", None, _) => Action::Version,
        (other, _, _) => unexpected(other),
    }
}

fn version() -> String {
    format!("racewater {}\n", env!("CARGO_PKG_VERSION"))
}

/// Writes `text` to `out` and gives `code`, or [`TROUBLE`] if `out` fails.
fn print(out: &mut dyn Write, text: &str, code: u8) -> u8 {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => code,
        Err(_) => TROUBLE,
    }
}

/// Runs the command line: the report goes to `out`, errors go to `err`.
/// Gives the exit status.
pub(crate) fn run<I: IntoIterator<Item = String>>(
    args: I,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match parse(args) {
        Action::Help => print(out, HELP, SUCCESS),
        Action::Version => print(out, &version(), SUCCESS),
        Action::Usage(message) => {
            // Nothing useful can be done if stderr is closed.
            let _ = write!(err, "error: {message}\n\n{HELP}");
            TROUBLE
        }
        Action::Check(file) => match fs::read_to_string(&file) {
            Ok(sql) => {
                let report = check(&file, &sql);
                let code = if report.all_read {
                    SUCCESS
                } else {
                    NOT_SUPPORTED
                };
                print(out, &report.text, code)
            }
            Err(error) => {
                let _ = writeln!(err, "error: cannot read `{file}`: {error}");
                TROUBLE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use super::{Action, HELP, NOT_SUPPORTED, SUCCESS, TROUBLE, parse, run, version};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn sample(name: &str) -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compat/syntax")
            .join(name)
            .display()
            .to_string()
    }

    /// Runs the command line and gives the exit status, stdout and stderr.
    fn exec(list: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(args(list), &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// Takes every write, and fails to flush.
    struct Broken;

    impl io::Write for Broken {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("closed"))
        }
    }

    #[test]
    fn no_arguments_print_help() {
        assert_eq!(parse(args(&[])), Action::Help);
    }

    #[test]
    fn help_flags() {
        assert_eq!(parse(args(&["-h"])), Action::Help);
        assert_eq!(parse(args(&["--help"])), Action::Help);
        assert_eq!(parse(args(&["check", "--help"])), Action::Help);
        assert_eq!(parse(args(&["check", "-h"])), Action::Help);
    }

    #[test]
    fn version_flags() {
        assert_eq!(parse(args(&["-V"])), Action::Version);
        assert_eq!(parse(args(&["--version"])), Action::Version);
    }

    #[test]
    fn check_takes_one_file() {
        assert_eq!(
            parse(args(&["check", "job.sql"])),
            Action::Check("job.sql".into())
        );
    }

    #[test]
    fn check_without_a_file_is_a_usage_error() {
        assert_eq!(
            parse(args(&["check"])),
            Action::Usage("`check` needs a file: racewater check <FILE>".into())
        );
    }

    #[test]
    fn unexpected_arguments_are_reported() {
        let cases: [(&[&str], &str); 6] = [
            (&["--nope"], "--nope"),
            (&["run", "job.sql"], "run"),
            (&["--version", "x"], "x"),
            (&["--help", "x"], "x"),
            (&["check", "a.sql", "b.sql"], "b.sql"),
            (&["check", "--nope"], "--nope"),
        ];
        for (list, arg) in cases {
            assert_eq!(
                parse(args(list)),
                Action::Usage(format!("unexpected argument `{arg}`"))
            );
        }
    }

    #[test]
    fn version_names_the_package_version() {
        assert_eq!(
            version(),
            format!("racewater {}\n", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn help_and_version_go_to_stdout() {
        assert_eq!(exec(&["--help"]), (SUCCESS, HELP.to_owned(), String::new()));
        assert_eq!(exec(&["-V"]), (SUCCESS, version(), String::new()));
    }

    #[test]
    fn usage_error_goes_to_stderr() {
        let (code, out, err) = exec(&["run", "job.sql"]);
        assert_eq!(code, TROUBLE);
        assert_eq!(out, "");
        assert_eq!(err, format!("error: unexpected argument `run`\n\n{HELP}"));
    }

    #[test]
    fn check_of_a_supported_file_exits_with_success() {
        let file = sample("19_set_option.sql");
        let (code, out, err) = exec(&["check", &file]);
        assert_eq!(code, SUCCESS);
        assert_eq!(
            out,
            format!("{file}:3:1: ok: SET\n{file}: 1 statement, 1 read, 0 not supported yet\n")
        );
        assert_eq!(err, "");
    }

    #[test]
    fn check_of_an_unsupported_file_exits_with_not_supported() {
        let file = sample("24_show_tables.sql");
        let (code, out, err) = exec(&["check", &file]);
        assert_eq!(code, NOT_SUPPORTED);
        assert!(out.contains(&format!("{file}:3:1: not supported yet: ")));
        assert_eq!(err, "");
    }

    #[test]
    fn check_of_a_missing_file_is_trouble() {
        let file = sample("no_such_file.sql");
        let (code, out, err) = exec(&["check", &file]);
        assert_eq!(code, TROUBLE);
        assert_eq!(out, "");
        assert!(err.starts_with(&format!("error: cannot read `{file}`: ")));
    }

    #[test]
    fn output_that_cannot_be_written_is_trouble() {
        let mut err = Vec::new();
        assert_eq!(run(args(&["--version"]), &mut Broken, &mut err), TROUBLE);
        assert_eq!(String::from_utf8_lossy(&err), "");
    }
}
