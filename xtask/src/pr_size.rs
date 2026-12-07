//! `cargo xtask pr-size`: a pull request's `size/*` label, and the rule that a
//! `size/XXL` pull request says why it is that large.
//!
//! The size is the added plus deleted lines since the merge base, without
//! files marked `linguist-generated` in `.gitattributes`, such as Cargo.lock.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::step::{git, git_with_input, github_output};

/// The largest size, in changed lines, of each label but the last.
const SIZES: [(u64, &str); 4] = [
    (100, "size/S"),
    (300, "size/M"),
    (700, "size/L"),
    (1500, "size/XL"),
];
const XXL: &str = "size/XXL";
const WHY_HEADING: &str = "### Why is this PR large?";

/// Answers that do not explain anything.
const EMPTY_ANSWERS: [&str; 5] = ["", "n/a", "na", "no", "none"];

fn size_label(lines: u64) -> &'static str {
    SIZES
        .iter()
        .find(|(limit, _)| lines <= *limit)
        .map_or(XXL, |(_, label)| label)
}

/// Reads `git diff --numstat -z`: path to added plus deleted lines. Binary
/// files show `-` for both counts and count as no lines.
fn parse_numstat(text: &str) -> Result<BTreeMap<&str, u64>, String> {
    let mut changed = BTreeMap::new();
    for record in text.split('\0').filter(|r| !r.is_empty()) {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("cannot read the numstat record `{record}`"));
        };
        let mut lines = 0;
        for count in [added, deleted] {
            if count != "-" {
                lines += count
                    .parse::<u64>()
                    .map_err(|_| format!("cannot read the numstat record `{record}`"))?;
            }
        }
        changed.insert(path, lines);
    }
    Ok(changed)
}

/// Reads `git check-attr -z`: the paths whose attribute is set.
fn parse_check_attr(text: &str) -> BTreeSet<&str> {
    let fields: Vec<&str> = text.split('\0').collect();
    let (records, _) = fields.as_chunks::<3>();
    records
        .iter()
        .filter(|[_, _, value]| *value == "set" || *value == "true")
        .map(|[path, _, _]| *path)
        .collect()
}

/// Whether the "Why is this PR large?" section has a real answer. The
/// section ends at the next heading of level 1 to 3; HTML comments, which the
/// template uses for hints, do not count.
fn why_large_filled(body: &str) -> bool {
    let Some((_, rest)) = body.split_once(WHY_HEADING) else {
        return false;
    };
    let section: Vec<&str> = rest
        .lines()
        .skip(1)
        .take_while(|line| !["# ", "## ", "### "].iter().any(|h| line.starts_with(h)))
        .collect();
    let answer = without_comments(&section.join("\n")).trim().to_lowercase();
    !EMPTY_ANSWERS.contains(&answer.trim_end_matches('.'))
}

fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

/// `cargo xtask pr-size --compare <REF> [--body <FILE>]`.
pub(crate) fn check(compare: &str, body: Option<&Path>) -> Result<String, String> {
    let range = format!("{compare}...HEAD");
    let numstat = git(&["diff", "--numstat", "-z", "--no-renames", &range])?;
    let changed = parse_numstat(&numstat)?;
    let paths: Vec<&str> = changed.keys().copied().collect();
    let attrs = if paths.is_empty() {
        String::new()
    } else {
        git_with_input(
            &["check-attr", "-z", "--stdin", "linguist-generated"],
            &paths.join("\0"),
        )?
    };
    let generated = parse_check_attr(&attrs);
    let lines: u64 = changed
        .iter()
        .filter(|(path, _)| !generated.contains(*path))
        .map(|(_, lines)| lines)
        .sum();
    let label = size_label(lines);
    github_output(&format!("label={label}\n"))?;
    let summary = format!("pr-size: {lines} changed lines, {label}");
    if label != XXL {
        return Ok(summary);
    }
    let text = match body {
        Some(path) => fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?,
        None => String::new(),
    };
    if why_large_filled(&text) {
        Ok(summary)
    } else {
        Err(format!(
            "{summary}: fill in the \"{}\" section of the description",
            &WHY_HEADING[4..]
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_check_attr, parse_numstat, size_label, why_large_filled, without_comments};

    #[test]
    fn labels_follow_the_limits() {
        let cases = [
            (0, "size/S"),
            (100, "size/S"),
            (101, "size/M"),
            (300, "size/M"),
            (700, "size/L"),
            (1500, "size/XL"),
            (1501, "size/XXL"),
        ];
        for (lines, label) in cases {
            assert_eq!(size_label(lines), label, "{lines}");
        }
    }

    #[test]
    fn numstat_counts_text_files_only() {
        let changed = parse_numstat("3\t2\tsrc/a.rs\0-\t-\tlogo.png\0").unwrap();
        assert_eq!(changed["src/a.rs"], 5);
        assert_eq!(changed["logo.png"], 0);
        assert!(parse_numstat("3\tsrc/a.rs\0").is_err());
        assert!(parse_numstat("x\t1\ta\0").is_err());
    }

    #[test]
    fn check_attr_keeps_set_paths() {
        let text =
            "Cargo.lock\0linguist-generated\0set\0src/a.rs\0linguist-generated\0unspecified\0";
        assert_eq!(
            parse_check_attr(text).into_iter().collect::<Vec<_>>(),
            ["Cargo.lock"]
        );
    }

    #[test]
    fn why_large_needs_a_real_answer() {
        let body = |answer: &str| {
            format!(
                "### Why are the changes needed?\n\nx\n\n### Why is this PR large?\n\n{answer}\n\n### Checklist\n\n- [x] done\n"
            )
        };
        assert!(why_large_filled(&body(
            "Generated test data, reviewed by sampling."
        )));
        for empty in ["", "N/A", "n/a.", "None", "<!-- Explain here. -->"] {
            assert!(!why_large_filled(&body(empty)), "{empty:?}");
        }
        assert!(!why_large_filled("### Checklist\n"));
    }

    #[test]
    fn comments_are_removed() {
        assert_eq!(without_comments("a<!-- b -->c<!-- d"), "ac");
    }
}
