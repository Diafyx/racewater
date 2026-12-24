//! The Java results that check `PRINTF`, `PARSE_URL`, `URL_ENCODE`,
//! `URL_DECODE` and `IS_DECIMAL`.
//!
//! These functions hand their work to Java's own classes (`Formatter`,
//! `java.net.URL`, `URLEncoder`, `URLDecoder` and the number parsers),
//! whose results racewater copies from Java's documentation only. To check
//! them, `java_samples.txt`, next to this file, lists calls, and the
//! `java-strings` CI job runs `compat/flink/StringExtrasResults.java` with
//! the Java of the pinned Flink image on each of them, the way Flink's code
//! calls Java. It fails if the output differs from the committed
//! `java17.txt`, which a test compares with racewater's results: each must
//! be the same, or not supported by racewater.
//!
//! `java_samples.txt` has one call on each line: the function's name and
//! its arguments, separated by tabs. An argument is `s:text` (a STRING),
//! `i:`, `l:`, `t:` or `h:` and a number (an INT, a BIGINT, a TINYINT or a
//! SMALLINT), `b:true` or `b:false` (a BOOLEAN), or `null:` and one of these
//! letters (a `NULL` of that type). In text, `\\` is a backslash and
//! `\uXXXX` a UTF-16 unit, so the file stays ASCII. `java17.txt` starts with
//! a `# java:` line, then has one result on each line: `null`, `s:text` or
//! `b:true` / `b:false`.
//!
//! Until `java17.txt` is recorded (the committed file is a placeholder with
//! comments only) or while it has not one result for each call, `PRINTF`
//! and `PARSE_URL` are not supported. To record it, or after a change of
//! the samples, of the Flink image or of `StringExtrasResults.java`, which
//! makes the `java-strings` job fail, commit the `string_extras/java17.txt`
//! of that job's `java-strings` artifact here. Then the compat cases
//! `string_printf` and `string_parse_url` run, and leave `NOT_SUPPORTED_YET`
//! in `tests/compat.rs`.

/// The calls that the Java results check.
pub(super) const SAMPLES: &str = include_str!("java_samples.txt");

/// What the Java of the pinned Flink image gives for each call of
/// [`SAMPLES`], written by the `java-strings` CI job.
pub(super) const JAVA17: &str = include_str!("java17.txt");

/// Whether the committed Java results are recorded for the committed
/// calls.
pub(super) fn recorded() -> bool {
    is_recorded(SAMPLES, JAVA17)
}

/// Whether `results` has a `# java:` line and one result for each call of
/// `samples`.
pub(super) fn is_recorded(samples: &str, results: &str) -> bool {
    results.lines().any(|line| line.starts_with("# java: "))
        && data_lines(results).count() == data_lines(samples).count()
}

/// The lines of `text` that are neither empty nor comments.
pub(super) fn data_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}
