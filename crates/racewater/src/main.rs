//! The `racewater` command line.

use std::io::{Write, self};
use std::process::ExitCode;

const HELP: &str = "\
racewater: a stream processing engine in Rust, compatible with Apache Flink SQL

Usage: racewater [OPTIONS]

Options:
  -h, --help     Print help
  -V, --version  Print version
";

/// What the command line was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Help,
    Version,
    /// An argument the command line does not know.
    Unknown(String),
}

/// Reads the arguments, without the program name.
fn parse<I: IntoIterator<Item = String>>(args: I) -> Action {
    let mut args = args.into_iter();
    match (args.next(), args.next()) {
        (_, Some(extra)) => Action::Unknown(extra),
        (None, None) => Action::Help,
        (Some(arg), None) => match arg.as_str() {
            "-h" | "--help" => Action::Help,
            "-V" | "--version" => Action::Version,
            _ => Action::Unknown(arg),
        },
    }
}

fn version() -> String {
    format!("racewater {}\n", env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    let (text, code) = match parse(std::env::args().skip(1)) {
        Action::Help => (HELP.to_owned(), ExitCode::SUCCESS),
        Action::Version => (version(), ExitCode::SUCCESS),
        Action::Unknown(arg) => {
            let message = format!("error: unexpected argument `{arg}`\n\n{HELP}");
            // Nothing useful can be done if stderr is closed.
            let _ = io::stderr().lock().write_all(message.as_bytes());
            return ExitCode::from(2);
        }
    };
    match io::stdout().lock().write_all(text.as_bytes()) {
        Ok(()) => code,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, parse, version};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn no_arguments_print_help() {
        assert_eq!(parse(args(&[])), Action::Help);
    }

    #[test]
    fn help_flags() {
        assert_eq!(parse(args(&["-h"])), Action::Help);
        assert_eq!(parse(args(&["--help"])), Action::Help);
    }

    #[test]
    fn version_flags() {
        assert_eq!(parse(args(&["-V"])), Action::Version);
        assert_eq!(parse(args(&["--version"])), Action::Version);
    }

    #[test]
    fn unknown_argument_is_reported() {
        assert_eq!(parse(args(&["--nope"])), Action::Unknown("--nope".into()));
    }

    #[test]
    fn extra_argument_is_reported() {
        assert_eq!(
            parse(args(&["--version", "x"])),
            Action::Unknown("x".into())
        );
    }

    #[test]
    fn version_names_the_package_version() {
        assert_eq!(
            version(),
            format!("racewater {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}
