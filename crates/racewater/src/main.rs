//! The `racewater` command line.

mod check;
mod cli;

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let code = cli::run(
        std::env::args().skip(1),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    );
    ExitCode::from(code)
}
