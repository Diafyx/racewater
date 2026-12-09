//! The acceptance tests of the parser: the recorded cases in `compat/cases/`
//! parse, and the Flink syntax samples in `compat/syntax/` either parse or
//! give a "not supported yet" error with a position.

use std::fs;
use std::path::{Path, PathBuf};

use racewater_sql::ast::Statement;
use racewater_sql::parse;

/// The samples that use only what racewater supports.
const SUPPORTED_SAMPLES: [&str; 2] = ["19_set_option", "22_insert_select"];

fn compat() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat")
}

fn files(dir: &Path, pick: impl Fn(&Path) -> Option<PathBuf>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| pick(&entry.ok()?.path()))
        .collect();
    found.sort();
    found
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn every_case_parses() {
    let jobs = files(&compat().join("cases"), |p| {
        p.is_dir().then(|| p.join("job.sql"))
    });
    assert!(jobs.len() >= 8, "found only {} cases", jobs.len());
    for job in jobs {
        let statements: Vec<Statement> = parse(&read(&job))
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap_or_else(|e| panic!("{}: {e}", job.display()));
        // Each case creates its tables and ends with its one INSERT.
        let (last, tables) = statements.split_last().expect("a case has statements");
        assert!(matches!(last, Statement::Insert(_)), "{}", job.display());
        assert!(
            tables
                .iter()
                .all(|s| matches!(s, Statement::CreateTable(_))),
            "{}",
            job.display()
        );
    }
}

#[test]
fn every_sample_parses_or_is_not_supported_yet() {
    let samples = files(&compat().join("syntax"), |p| {
        (p.extension()? == "sql").then(|| p.to_path_buf())
    });
    assert_eq!(samples.len(), 25);
    let mut supported = Vec::new();
    for sample in samples {
        let name = sample
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let results = parse(&read(&sample));
        assert_eq!(results.len(), 1, "{name} holds one statement");
        match &results[0] {
            Ok(_) => supported.push(name),
            Err(error) => {
                let text = error.to_string();
                assert!(
                    text.starts_with(&format!(
                        "line {}, column {}: not supported yet: ",
                        error.span().start.line,
                        error.span().start.column
                    )),
                    "{name}: {text}"
                );
                // Lines 1 and 2 are the sample's comments.
                assert!(error.span().start.line >= 3, "{name}: {text}");
            }
        }
    }
    assert_eq!(supported, SUPPORTED_SAMPLES);
}
