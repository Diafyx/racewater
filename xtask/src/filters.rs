//! The path filter groups in `.github/filters.yml`, and `check-filters`.
//!
//! The `changes` CI job matches the changed files of a pull request against
//! these groups (with dorny/paths-filter) to choose the jobs that run. A file
//! that matches no group would select no job, so `check-filters` fails when a
//! tracked file matches no group.

use std::collections::BTreeMap;
use std::fs;

use crate::step::git;

pub(crate) const FILTERS_PATH: &str = ".github/filters.yml";

/// Group name to its glob patterns.
pub(crate) type Groups = BTreeMap<String, Vec<String>>;

/// Reads the small part of YAML that filters.yml uses: top-level group names,
/// each followed by a list of single-quoted globs.
///
/// Anything else is an error, so the file cannot drift into syntax that this
/// reader and paths-filter would read differently.
pub(crate) fn parse(text: &str) -> Result<Groups, String> {
    let mut groups = Groups::new();
    let mut current: Option<String> = None;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim_end();
        if line.is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_suffix(':').filter(|n| is_group_name(n)) {
            if groups.insert(name.to_owned(), Vec::new()).is_some() {
                return Err(format!("line {number}: group `{name}` is defined twice"));
            }
            current = Some(name.to_owned());
            continue;
        }
        let item = line
            .strip_prefix("  - '")
            .and_then(|rest| rest.strip_suffix('\''))
            .filter(|pattern| !pattern.contains('\''));
        match (item, &current) {
            (Some(pattern), Some(group)) => {
                check_pattern(pattern).map_err(|e| format!("line {number}: {e}"))?;
                groups
                    .entry(group.clone())
                    .or_default()
                    .push(pattern.to_owned());
            }
            _ => return Err(format!("line {number}: unsupported syntax: {raw}")),
        }
    }
    let empty: Vec<&str> = groups
        .iter()
        .filter(|(_, patterns)| patterns.is_empty())
        .map(|(name, _)| name.as_str())
        .collect();
    if !empty.is_empty() {
        return Err(format!("groups without patterns: {}", empty.join(", ")));
    }
    Ok(groups)
}

fn is_group_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Allows `*`, `?` and `**` as a whole path segment, and nothing else that
/// globs give a meaning to.
fn check_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() || pattern.contains(['[', ']', '{', '}', '!', '\\']) {
        return Err(format!("unsupported glob `{pattern}`"));
    }
    for segment in pattern.split('/') {
        if segment.contains("**") && segment != "**" {
            return Err(format!("`**` must be a whole path segment in `{pattern}`"));
        }
    }
    Ok(())
}

/// Matches a path against a glob the way paths-filter does, with dot files
/// included: `*` and `?` stay inside one path segment, `**` crosses them.
pub(crate) fn glob_match(pattern: &str, path: &str) -> bool {
    matches(pattern.as_bytes(), path.as_bytes())
}

fn matches(pattern: &[u8], path: &[u8]) -> bool {
    match pattern {
        [] => path.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            matches(rest, path)
                || path
                    .iter()
                    .enumerate()
                    .any(|(i, &c)| c == b'/' && matches(rest, &path[i + 1..]))
        }
        [b'*', b'*', rest @ ..] => (0..=path.len()).any(|i| matches(rest, &path[i..])),
        [b'*', rest @ ..] => {
            for i in 0..=path.len() {
                if matches(rest, &path[i..]) {
                    return true;
                }
                if path.get(i) == Some(&b'/') {
                    break;
                }
            }
            false
        }
        [b'?', rest @ ..] => {
            matches!(path.first(), Some(&c) if c != b'/') && matches(rest, &path[1..])
        }
        [c, rest @ ..] => path.first() == Some(c) && matches(rest, &path[1..]),
    }
}

/// The files that match no pattern of any group.
pub(crate) fn unmatched<'a>(files: &[&'a str], groups: &Groups) -> Vec<&'a str> {
    files
        .iter()
        .copied()
        .filter(|file| {
            !groups
                .values()
                .flatten()
                .any(|pattern| glob_match(pattern, file))
        })
        .collect()
}

pub(crate) fn read() -> Result<Groups, String> {
    let text = fs::read_to_string(FILTERS_PATH)
        .map_err(|e| format!("could not read {FILTERS_PATH}: {e}"))?;
    parse(&text).map_err(|e| format!("{FILTERS_PATH}: {e}"))
}

/// `cargo xtask check-filters`: every tracked file must match a group.
pub(crate) fn check() -> Result<String, String> {
    let groups = read()?;
    let listed = git(&["ls-files", "-z"])?;
    let files: Vec<&str> = listed.split('\0').filter(|f| !f.is_empty()).collect();
    let missing = unmatched(&files, &groups);
    if missing.is_empty() {
        Ok(format!(
            "check-filters: all {} tracked files match a group",
            files.len()
        ))
    } else {
        Err(format!(
            "these files match no group in {FILTERS_PATH}, so no CI job would check them:\n  {}",
            missing.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Groups, glob_match, parse, unmatched};

    fn groups(text: &str) -> Groups {
        parse(text).unwrap()
    }

    #[test]
    fn parses_groups_and_comments() {
        let parsed = groups(
            "# top\nrust:\n  - 'crates/**'\n\n  # why\n  - 'Cargo.toml'\ndocs:\n  - '**/*.md'\n",
        );
        assert_eq!(parsed["rust"], ["crates/**", "Cargo.toml"]);
        assert_eq!(parsed["docs"], ["**/*.md"]);
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn rejects_syntax_paths_filter_could_read_differently() {
        let bad = [
            ("rust:\n  - crates/**\n", "line 2: unsupported syntax"),
            ("rust:\n    - 'crates/**'\n", "line 2: unsupported syntax"),
            ("rust: ['crates/**']\n", "line 1: unsupported syntax"),
            ("  - 'crates/**'\n", "line 1: unsupported syntax"),
            (
                "rust:\n  - 'a'\nrust:\n  - 'b'\n",
                "line 3: group `rust` is defined twice",
            ),
            ("rust:\ndocs:\n  - 'a'\n", "groups without patterns: rust"),
            ("rust:\n  - 'crates/{a,b}'\n", "line 2: unsupported glob"),
            ("rust:\n  - '!crates/**'\n", "line 2: unsupported glob"),
            (
                "rust:\n  - 'crates/a**'\n",
                "line 2: `**` must be a whole path segment",
            ),
        ];
        for (text, error) in bad {
            let got = parse(text).unwrap_err();
            assert!(got.starts_with(error), "{text:?}: {got}");
        }
    }

    #[test]
    fn star_stays_in_one_segment() {
        assert!(glob_match("*.toml", "Cargo.toml"));
        assert!(!glob_match("*.toml", "crates/a/Cargo.toml"));
        assert!(glob_match("crates/*/Cargo.toml", "crates/a/Cargo.toml"));
        assert!(!glob_match("crates/*/Cargo.toml", "crates/a/b/Cargo.toml"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "a/c"));
        assert!(!glob_match("abc", "abcd"));
    }

    #[test]
    fn double_star_crosses_segments_and_matches_dot_files() {
        assert!(glob_match("**/*.md", "README.md"));
        assert!(glob_match("**/*.md", "docs/adr/0001-x.md"));
        assert!(glob_match(".github/**", ".github/workflows/ci.yml"));
        assert!(glob_match("crates/**", "crates/racewater/.hidden"));
        assert!(glob_match("a/**/b", "a/b"));
        assert!(glob_match("a/**/b", "a/x/y/b"));
        assert!(!glob_match(".github/**", "github/x"));
        assert!(!glob_match("**/*.md", "docs/notes.txt"));
    }

    #[test]
    fn a_file_in_no_group_is_reported() {
        let parsed = groups("rust:\n  - 'crates/**'\ndocs:\n  - '**/*.md'\n");
        let files = ["crates/a/src/lib.rs", "README.md", "newdir/file.rs"];
        assert_eq!(unmatched(&files, &parsed), ["newdir/file.rs"]);
        assert_eq!(unmatched(&files[..2], &parsed), Vec::<&str>::new());
    }
}
