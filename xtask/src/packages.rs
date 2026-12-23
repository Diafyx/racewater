//! `package-check`: each published crate's package is complete.
//!
//! cargo packages only the files in a crate's own folder, so each published
//! crate keeps its own `README.md` and copies of the root `LICENSE` and
//! `NOTICE`. This check lists each package's files with `cargo package
//! --list`, and reads its crates.io metadata from `cargo metadata`. It finds
//! the published crates in the metadata, so a new crate is checked without
//! changing this file.

use std::fs;
use std::path::{Path, PathBuf};

use crate::TOOL_CRATES;
use crate::json::Json;
use crate::step::{CARGO, Step};

/// The files every published crate's package must have at its root.
const REQUIRED_FILES: [&str; 3] = ["README.md", "LICENSE", "NOTICE"];

/// The files in each published crate that are copies of the root files.
const COPIED_FILES: [&str; 2] = ["LICENSE", "NOTICE"];

/// The crates.io category for command line programs. Only a crate with a
/// binary may list it.
const CLI_CATEGORY: &str = "command-line-utilities";

/// The target kinds that make a crate a library, which docs.rs documents.
const LIBRARY_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

/// A workspace crate, as `cargo metadata` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Crate {
    name: String,
    /// The crate's folder, relative to the workspace root when it is inside.
    dir: PathBuf,
    /// False for `publish = false`.
    published: bool,
    description: Option<String>,
    license: Option<String>,
    repository: Option<String>,
    readme: Option<String>,
    documentation: Option<String>,
    keywords: Vec<String>,
    categories: Vec<String>,
    library: bool,
    binary: bool,
}

/// A text field: missing, `null` and empty all count as not set.
fn text(package: &Json, key: &str) -> Option<String> {
    package
        .get(key)
        .and_then(Json::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn texts(package: &Json, key: &str) -> Vec<String> {
    package
        .get(key)
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect()
}

/// The target kinds of a package, such as `lib` and `bin`.
fn kinds(package: &Json) -> Vec<String> {
    package
        .get("targets")
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .flat_map(|target| texts(target, "kind"))
        .collect()
}

/// Reads the workspace crates from `cargo metadata --no-deps`, which lists
/// only the workspace members.
fn crates(metadata: &str) -> Result<Vec<Crate>, String> {
    let json = Json::parse(metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let root = json
        .get("workspace_root")
        .and_then(Json::as_str)
        .map(PathBuf::from);
    let packages = json
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` list")?;
    packages
        .iter()
        .map(|package| {
            let name = text(package, "name").ok_or("cargo metadata: a package has no name")?;
            let manifest = text(package, "manifest_path")
                .ok_or_else(|| format!("cargo metadata: {name} has no manifest_path"))?;
            let dir = Path::new(&manifest)
                .parent()
                .unwrap_or_else(|| Path::new(""));
            let dir = root
                .as_deref()
                .and_then(|root| dir.strip_prefix(root).ok())
                .unwrap_or(dir)
                .to_path_buf();
            // `publish = false` is an empty list; a list of registries or no
            // `publish` at all allows publishing.
            let published = !matches!(package.get("publish"), Some(Json::Array(r)) if r.is_empty());
            let kinds = kinds(package);
            Ok(Crate {
                dir,
                published,
                description: text(package, "description"),
                license: text(package, "license"),
                repository: text(package, "repository"),
                readme: text(package, "readme"),
                documentation: text(package, "documentation"),
                keywords: texts(package, "keywords"),
                categories: texts(package, "categories"),
                library: kinds.iter().any(|k| LIBRARY_KINDS.contains(&k.as_str())),
                binary: kinds.iter().any(|k| k == "bin"),
                name,
            })
        })
        .collect()
}

/// A crate is published exactly when it is not a tool crate, so that
/// `cargo xtask package` and the coverage gate, which leave out the tool
/// crates, agree with the manifests.
fn tool_problems(crates: &[Crate], tools: &[&str]) -> Vec<String> {
    crates
        .iter()
        .filter_map(|c| {
            let tool = tools.contains(&c.name.as_str());
            match (tool, c.published) {
                (true, true) => Some(format!(
                    "{}: is in TOOL_CRATES in xtask/src/main.rs, so add `publish = false` to its Cargo.toml",
                    c.name
                )),
                (false, false) => Some(format!(
                    "{}: has `publish = false`, so add it to TOOL_CRATES in xtask/src/main.rs",
                    c.name
                )),
                _ => None,
            }
        })
        .collect()
}

/// What is missing from a published crate's crates.io metadata.
fn metadata_problems(c: &Crate) -> Vec<String> {
    let mut problems = Vec::new();
    let required = [
        ("description", &c.description),
        ("license", &c.license),
        ("repository", &c.repository),
    ];
    for (key, value) in required {
        if value.is_none() {
            problems.push(format!("no `{key}` in Cargo.toml"));
        }
    }
    if c.readme.as_deref() != Some("README.md") {
        problems.push(format!(
            "`readme` must be \"README.md\", the crate's own README, not {}",
            c.readme
                .as_deref()
                .map_or_else(|| "unset".to_owned(), |r| format!("\"{r}\""))
        ));
    }
    let docs = format!("https://docs.rs/{}", c.name);
    if c.library && c.documentation.as_deref() != Some(docs.as_str()) {
        problems.push(format!("`documentation` must be \"{docs}\""));
    }
    if c.keywords.is_empty() {
        problems.push("no `keywords` in Cargo.toml".to_owned());
    }
    if c.categories.is_empty() {
        problems.push("no `categories` in Cargo.toml".to_owned());
    }
    if !c.binary && c.categories.iter().any(|k| k == CLI_CATEGORY) {
        problems.push(format!(
            "lists the `{CLI_CATEGORY}` category, but has no binary"
        ));
    }
    problems
}

/// The required files that `cargo package --list` did not print. The files
/// at the package root are printed without a folder.
fn missing_files(listed: &str) -> Vec<&'static str> {
    REQUIRED_FILES
        .into_iter()
        .filter(|file| !listed.lines().any(|line| line.trim() == *file))
        .collect()
}

/// A copy of a root file that differs from it. A missing copy is reported
/// by `missing_files` instead.
fn copy_problem(file: &str, root: &[u8], copy: Option<&[u8]>) -> Option<String> {
    match copy {
        Some(copy) if copy != root => Some(format!(
            "{file} differs from the root {file}: copy the root file again"
        )),
        _ => None,
    }
}

/// Everything wrong with one published crate.
fn crate_problems(c: &Crate, listed: &str, roots: &[(&str, Vec<u8>)]) -> Vec<String> {
    let mut problems = metadata_problems(c);
    for file in missing_files(listed) {
        let fix = if COPIED_FILES.contains(&file) {
            format!("copy the root {file} to {}", c.dir.display())
        } else {
            format!("write {}", c.dir.join(file).display())
        };
        problems.push(format!("{file} is not in the package: {fix}"));
    }
    for (file, root) in roots {
        let copy = fs::read(c.dir.join(file)).ok();
        problems.extend(copy_problem(file, root, copy.as_deref()));
    }
    problems
        .into_iter()
        .map(|p| format!("{}: {p}", c.name))
        .collect()
}

/// The result of the whole check, from the problems found.
fn report(published: usize, problems: &[String]) -> Result<String, String> {
    if published == 0 {
        return Err("package-check: cargo metadata lists no published crate".to_owned());
    }
    if problems.is_empty() {
        Ok(format!(
            "package-check: {published} published crates have {} and their crates.io metadata",
            REQUIRED_FILES.join(", ")
        ))
    } else {
        Err(format!(
            "the packages of the published crates are not complete:\n  {}\n\
             See \"Adding a published crate\" in CONTRIBUTING.md.",
            problems.join("\n  ")
        ))
    }
}

/// `cargo xtask package-check`.
pub(crate) fn check() -> Result<String, String> {
    let metadata = Step::new(
        CARGO,
        &["metadata", "--format-version", "1", "--no-deps", "--locked"],
    )
    .output("")?;
    let crates = crates(&metadata)?;
    let roots = COPIED_FILES
        .into_iter()
        .map(|file| {
            fs::read(file)
                .map(|bytes| (file, bytes))
                .map_err(|e| format!("could not read {file}: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut problems = tool_problems(&crates, &TOOL_CRATES);
    let published: Vec<&Crate> = crates.iter().filter(|c| c.published).collect();
    for c in &published {
        // `--allow-dirty` lists the files as they are now, so the check also
        // works before a commit. `cargo xtask package` still refuses changes.
        let listed = Step::new(
            CARGO,
            &[
                "package",
                "--list",
                "--locked",
                "--allow-dirty",
                "--package",
            ],
        )
        .arg(c.name.as_str())
        .output("")?;
        problems.extend(crate_problems(c, &listed, &roots));
    }
    report(published.len(), &problems)
}

#[cfg(test)]
mod tests {
    use super::{
        COPIED_FILES, Crate, REQUIRED_FILES, copy_problem, crate_problems, crates,
        metadata_problems, missing_files, report, tool_problems,
    };
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A complete library crate.
    fn library(name: &str) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: PathBuf::from(format!("crates/{name}")),
            published: true,
            description: Some("A part of racewater".to_owned()),
            license: Some("Apache-2.0".to_owned()),
            repository: Some("https://github.com/Diafyx/racewater".to_owned()),
            readme: Some("README.md".to_owned()),
            documentation: Some(format!("https://docs.rs/{name}")),
            keywords: vec!["flink".to_owned()],
            categories: vec!["database-implementations".to_owned()],
            library: true,
            binary: false,
        }
    }

    const LISTED: &str = ".cargo_vcs_info.json\nCargo.lock\nCargo.toml\nCargo.toml.orig\nLICENSE\nNOTICE\nREADME.md\nsrc/lib.rs\n";

    #[test]
    fn reads_the_crates_from_cargo_metadata() {
        let metadata = r#"{
            "packages": [
                {
                    "name": "racewater-sql",
                    "manifest_path": "/w/crates/sql/Cargo.toml",
                    "publish": null,
                    "description": "Flink SQL parser",
                    "license": "Apache-2.0",
                    "repository": "https://github.com/Diafyx/racewater",
                    "readme": "README.md",
                    "documentation": "https://docs.rs/racewater-sql",
                    "homepage": null,
                    "keywords": ["flink", "sql"],
                    "categories": ["database-implementations"],
                    "targets": [{"kind": ["lib"]}, {"kind": ["test"]}]
                },
                {
                    "name": "xtask",
                    "manifest_path": "/w/xtask/Cargo.toml",
                    "publish": [],
                    "description": "",
                    "license": "Apache-2.0",
                    "repository": null,
                    "readme": null,
                    "keywords": [],
                    "categories": [],
                    "targets": [{"kind": ["bin"]}]
                },
                {
                    "name": "elsewhere",
                    "manifest_path": "/other/Cargo.toml",
                    "publish": ["crates-io"],
                    "targets": [{"kind": ["proc-macro"]}]
                }
            ],
            "workspace_root": "/w"
        }"#;
        let read = crates(metadata).unwrap();
        assert_eq!(read[0], {
            let mut sql = library("racewater-sql");
            sql.dir = PathBuf::from("crates/sql");
            sql.description = Some("Flink SQL parser".to_owned());
            sql.keywords = vec!["flink".to_owned(), "sql".to_owned()];
            sql
        });
        let xtask = &read[1];
        assert_eq!(xtask.dir, Path::new("xtask"));
        assert!(!xtask.published && xtask.binary && !xtask.library);
        assert_eq!(
            (xtask.description.as_ref(), xtask.readme.as_ref()),
            (None, None)
        );
        let elsewhere = &read[2];
        assert_eq!(elsewhere.dir, Path::new("/other"));
        assert!(elsewhere.published && elsewhere.library && !elsewhere.binary);
        assert!(elsewhere.keywords.is_empty() && elsewhere.license.is_none());
    }

    #[test]
    fn bad_metadata_is_an_error() {
        let cases = [
            ("{", "cargo metadata: "),
            ("{}", "cargo metadata: no `packages` list"),
            (
                r#"{"packages": [{}]}"#,
                "cargo metadata: a package has no name",
            ),
            (
                r#"{"packages": [{"name": "a"}]}"#,
                "cargo metadata: a has no manifest_path",
            ),
        ];
        for (metadata, error) in cases {
            let got = crates(metadata).unwrap_err();
            assert!(got.starts_with(error), "{metadata}: {got}");
        }
        assert_eq!(crates(r#"{"packages": []}"#), Ok(Vec::new()));
    }

    #[test]
    fn a_complete_crate_has_no_problems() {
        assert_eq!(
            metadata_problems(&library("racewater-sql")),
            Vec::<String>::new()
        );
        assert_eq!(missing_files(LISTED), Vec::<&str>::new());
        let mut cli = library("racewater");
        cli.library = false;
        cli.binary = true;
        cli.documentation = None;
        cli.categories = vec!["command-line-utilities".to_owned()];
        assert_eq!(metadata_problems(&cli), Vec::<String>::new());
    }

    #[test]
    fn incomplete_metadata_is_reported() {
        let mut bare = library("racewater-functions");
        bare.description = None;
        bare.license = None;
        bare.repository = None;
        bare.readme = None;
        bare.documentation = None;
        bare.keywords.clear();
        bare.categories = vec!["command-line-utilities".to_owned()];
        assert_eq!(
            metadata_problems(&bare),
            [
                "no `description` in Cargo.toml",
                "no `license` in Cargo.toml",
                "no `repository` in Cargo.toml",
                "`readme` must be \"README.md\", the crate's own README, not unset",
                "`documentation` must be \"https://docs.rs/racewater-functions\"",
                "no `keywords` in Cargo.toml",
                "lists the `command-line-utilities` category, but has no binary",
            ]
        );
        let mut inherited = library("racewater-sql");
        inherited.readme = Some("../../README.md".to_owned());
        inherited.documentation = Some("https://docs.rs/racewater".to_owned());
        inherited.categories.clear();
        assert_eq!(
            metadata_problems(&inherited),
            [
                "`readme` must be \"README.md\", the crate's own README, not \"../../README.md\"",
                "`documentation` must be \"https://docs.rs/racewater-sql\"",
                "no `categories` in Cargo.toml",
            ]
        );
    }

    #[test]
    fn a_package_without_its_files_fails() {
        let listed = ".cargo_vcs_info.json\nCargo.lock\nCargo.toml\nCargo.toml.orig\nsrc/main.rs\n";
        assert_eq!(missing_files(listed), REQUIRED_FILES);
        // A file of the same name in a folder does not count.
        assert_eq!(
            missing_files("docs/README.md\nLICENSE\r\nNOTICE\n"),
            ["README.md"]
        );
        let problems = crate_problems(&library("racewater-new"), listed, &[]);
        let dir = Path::new("crates/racewater-new");
        assert_eq!(
            problems,
            [
                format!(
                    "racewater-new: README.md is not in the package: write {}",
                    dir.join("README.md").display()
                ),
                format!(
                    "racewater-new: LICENSE is not in the package: copy the root LICENSE to {}",
                    dir.display()
                ),
                format!(
                    "racewater-new: NOTICE is not in the package: copy the root NOTICE to {}",
                    dir.display()
                ),
            ]
        );
        assert!(report(1, &problems).is_err());
    }

    #[test]
    fn a_copy_must_equal_the_root_file() {
        assert_eq!(copy_problem("NOTICE", b"a", Some(b"a")), None);
        assert_eq!(copy_problem("NOTICE", b"a", None), None);
        assert_eq!(
            copy_problem("NOTICE", b"a", Some(b"b")),
            Some("NOTICE differs from the root NOTICE: copy the root file again".to_owned())
        );
    }

    #[test]
    fn crate_problems_compare_the_copies() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut cli = library("racewater");
        cli.dir = root.join("crates/racewater");
        cli.library = false;
        cli.binary = true;
        let roots = [("NOTICE", b"not the notice".to_vec())];
        assert_eq!(
            crate_problems(&cli, LISTED, &roots),
            ["racewater: NOTICE differs from the root NOTICE: copy the root file again"]
        );
    }

    #[test]
    fn tool_crates_and_publish_false_agree() {
        let mut tool = library("xtask");
        tool.published = false;
        let mut probe = library("syntax-probe");
        probe.published = true;
        let mut hidden = library("racewater-hidden");
        hidden.published = false;
        let all = [library("racewater"), tool, probe, hidden];
        assert_eq!(
            tool_problems(&all, &["xtask", "syntax-probe"]),
            [
                "syntax-probe: is in TOOL_CRATES in xtask/src/main.rs, so add `publish = false` to its Cargo.toml",
                "racewater-hidden: has `publish = false`, so add it to TOOL_CRATES in xtask/src/main.rs",
            ]
        );
    }

    #[test]
    fn report_needs_a_published_crate_and_no_problems() {
        assert_eq!(
            report(2, &[]),
            Ok("package-check: 2 published crates have README.md, LICENSE, NOTICE and their crates.io metadata".to_owned())
        );
        assert_eq!(
            report(0, &[]),
            Err("package-check: cargo metadata lists no published crate".to_owned())
        );
        let error = report(1, &["a: no `license` in Cargo.toml".to_owned()]).unwrap_err();
        assert!(
            error.contains("\n  a: no `license` in Cargo.toml\n"),
            "{error}"
        );
        assert!(error.ends_with("See \"Adding a published crate\" in CONTRIBUTING.md."));
    }

    /// Every crate in `crates/` is published, so each has its own README and
    /// the same LICENSE and NOTICE as the root.
    #[test]
    fn every_crate_has_its_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for entry in fs::read_dir(root.join("crates")).unwrap() {
            let dir = entry.unwrap().path();
            assert!(dir.join("README.md").is_file(), "{}", dir.display());
            for file in COPIED_FILES {
                assert_eq!(
                    fs::read(dir.join(file)).ok(),
                    fs::read(root.join(file)).ok(),
                    "{} must equal the root {file}",
                    dir.join(file).display()
                );
            }
        }
    }
}
