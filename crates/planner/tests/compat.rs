//! The cases in `compat/cases/`: the planner's output for each job must be
//! the case's `plan.txt`. That is the text of each plan, or, for a job that
//! racewater does not support yet, each error as `racewater check` shows
//! it.
//!
//! The test also writes the output of every case to
//! `target/tmp/planner-plans/<case>/plan.txt`, which CI uploads as the
//! `planner-plans` artifact when a test fails. For a new case, or a change
//! to the plans, check those files and commit them.

use std::fs;
use std::path::{Path, PathBuf};

use racewater_planner::Planner;
use racewater_sql::ast::Statement;
use racewater_sql::parse;

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/cases");
    let mut cases: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    cases
}

fn statements(case: &Path) -> Vec<Statement> {
    let job = case.join("job.sql");
    let sql =
        fs::read_to_string(&job).unwrap_or_else(|e| panic!("cannot read {}: {e}", job.display()));
    parse(&sql)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{}: {e}", job.display()))
}

fn name(case: &Path) -> String {
    case.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// The planner's output for the job of `case`.
fn output(case: &Path) -> String {
    match Planner::new().plan_file(&statements(case)) {
        Ok(plans) => plans.iter().map(ToString::to_string).collect(),
        Err(errors) => errors.iter().map(|e| e.to_string() + "\n").collect(),
    }
}

#[test]
fn every_case_plans_as_its_plan_txt() {
    let written = Path::new(env!("CARGO_TARGET_TMPDIR")).join("planner-plans");
    // CI keeps target/ between runs: no file from an older run may stay.
    let _ = fs::remove_dir_all(&written);
    let mut different = Vec::new();
    for case in cases() {
        let name = name(&case);
        let output = output(&case);
        fs::create_dir_all(written.join(&name)).unwrap();
        fs::write(written.join(&name).join("plan.txt"), &output).unwrap();
        let expected = fs::read_to_string(case.join("plan.txt")).unwrap_or_default();
        different.extend((output != expected).then_some(name));
    }
    assert_eq!(
        different,
        Vec::<String>::new(),
        "these cases plan otherwise than their plan.txt: see {}",
        written.display()
    );
}
