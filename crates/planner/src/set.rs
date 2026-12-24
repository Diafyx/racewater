//! `SET 'key' = 'value'`.

use racewater_sql::Error;
use racewater_sql::ast::Set;

/// The `SET` keys racewater takes, with the values it takes for each.
///
/// - `table.dml-sync`: `true` or `false`, in any case. It makes the SQL
///   client wait for each `INSERT` to end, and does not change the rows.
///   The recorded cases run with `true` (`compat/flink/init.sql`).
/// - `parallelism.default`: `1`, the only parallelism racewater runs with.
/// - `execution.runtime-mode`: `streaming`, Flink's default.
/// - `table.exec.sink.not-null-enforcer`: `ERROR`, in any case, Flink's
///   default: a `NULL` in a `NOT NULL` sink column fails the job, as the
///   runtime does. `DROP`, which drops the row, is not supported.
///
/// Every other key, and every other value, is not supported.
pub const SUPPORTED_SET_KEYS: [&str; 4] = [
    "table.dml-sync",
    "parallelism.default",
    "execution.runtime-mode",
    "table.exec.sink.not-null-enforcer",
];

/// Checks that racewater takes `set`. A key it takes does not change how
/// racewater runs a job, so nothing is kept.
pub(crate) fn check(set: &Set) -> Result<(), Error> {
    let value = set.value.as_str();
    let (taken, values) = match set.key.as_str() {
        "table.dml-sync" => (
            value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false"),
            "'true' or 'false'",
        ),
        "parallelism.default" => (value == "1", "'1'"),
        "execution.runtime-mode" => (value == "streaming", "'streaming'"),
        "table.exec.sink.not-null-enforcer" => (value.eq_ignore_ascii_case("ERROR"), "'ERROR'"),
        key => {
            return Err(Error::not_supported(
                set.span,
                format!("SET '{key}': racewater takes only {}", key_list()),
            ));
        }
    };
    if taken {
        Ok(())
    } else {
        Err(Error::not_supported(
            set.span,
            format!(
                "SET '{}' = '{value}': racewater takes only {values}",
                set.key
            ),
        ))
    }
}

fn key_list() -> String {
    SUPPORTED_SET_KEYS
        .iter()
        .map(|key| format!("'{key}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use racewater_sql::ast::Set;
    use racewater_sql::{ErrorKind, Location, Span};

    use super::check;

    fn set(key: &str, value: &str) -> Set {
        Set {
            key: key.to_owned(),
            value: value.to_owned(),
            span: Span::new(Location::new(2, 1), Location::new(2, 30)),
        }
    }

    fn reject(key: &str, value: &str) -> String {
        let error = check(&set(key, value)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotSupported);
        assert_eq!(error.span().start, Location::new(2, 1));
        error.message().to_owned()
    }

    #[test]
    fn keys_that_do_not_change_the_rows_are_taken() {
        for (key, value) in [
            ("table.dml-sync", "true"),
            ("table.dml-sync", "FALSE"),
            ("parallelism.default", "1"),
            ("execution.runtime-mode", "streaming"),
            ("table.exec.sink.not-null-enforcer", "ERROR"),
            ("table.exec.sink.not-null-enforcer", "error"),
        ] {
            assert_eq!(check(&set(key, value)), Ok(()), "{key} = {value}");
        }
    }

    #[test]
    fn other_values_are_not_supported() {
        assert_eq!(
            reject("table.dml-sync", "yes"),
            "SET 'table.dml-sync' = 'yes': racewater takes only 'true' or 'false'"
        );
        assert_eq!(
            reject("parallelism.default", "2"),
            "SET 'parallelism.default' = '2': racewater takes only '1'"
        );
        assert_eq!(
            reject("execution.runtime-mode", "batch"),
            "SET 'execution.runtime-mode' = 'batch': racewater takes only 'streaming'"
        );
        assert_eq!(
            reject("table.exec.sink.not-null-enforcer", "DROP"),
            "SET 'table.exec.sink.not-null-enforcer' = 'DROP': racewater takes only 'ERROR'"
        );
    }

    #[test]
    fn other_keys_are_not_supported() {
        assert_eq!(
            reject("table.exec.legacy-cast-behaviour", "ENABLED"),
            "SET 'table.exec.legacy-cast-behaviour': racewater takes only \
             'table.dml-sync', 'parallelism.default', 'execution.runtime-mode', \
             'table.exec.sink.not-null-enforcer'"
        );
    }
}
