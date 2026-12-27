//! The planner on small jobs: the plans it gives, and each reason it
//! rejects a statement, with the part's position.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::expect_used)]

use racewater_plan::Plan;
use racewater_planner::{Planner, SUPPORTED_SET_KEYS};
use racewater_sql::ast::{ObjectName, Statement};
use racewater_sql::{Error, ErrorKind, Location, parse};

/// A datagen table of two sequence fields, with `number-of-rows`.
const SRC: &str = "CREATE TABLE src (id INT, s STRING) WITH ('connector' = 'datagen', \
    'fields.id.kind' = 'sequence', 'fields.id.start' = '1', 'fields.id.end' = '3', \
    'fields.s.kind' = 'sequence', 'fields.s.start' = '1', 'fields.s.end' = '3', \
    'number-of-rows' = '2');";

/// A print table with the columns of `src`, and both print options.
const SNK: &str = "CREATE TABLE snk (id INT, s STRING) WITH ('connector' = 'print', \
    'print-identifier' = 'x', 'standard-error' = 'TRUE');";

/// A print table of one INT column.
const ONE: &str = "CREATE TABLE one (id INT) WITH ('connector' = 'print');";

/// The source line of `src`.
const SRC_LINE: &str = "#0 Source datagen default_catalog.default_database.src \
    [id INT, s STRING] {fields.id.end=3, fields.id.kind=sequence, fields.id.start=1, \
    fields.s.end=3, fields.s.kind=sequence, fields.s.start=1, number-of-rows=2}\n";

/// The sink line of `snk`, after node `#2`.
const SNK_LINE: &str = "#3 Sink print default_catalog.default_database.snk [id INT, s STRING] \
    {print-identifier=x, standard-error=TRUE} <- #2\n";

/// The name of the table `t` in messages.
const T: &str = "`default_catalog`.`default_database`.`t`";

/// A sequence field `id` from 1 to 3, as options after `connector`.
const ID_SEQUENCE: &str =
    ", 'fields.id.kind' = 'sequence', 'fields.id.start' = '1', 'fields.id.end' = '3'";

fn statements(sql: &str) -> Vec<Statement> {
    parse(sql)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn plan(lines: &[&str]) -> Result<Vec<Plan>, Vec<Error>> {
    Planner::new().plan_file(&statements(&lines.join("\n")))
}

/// The text of the one plan of the job.
fn plan_text(lines: &[&str]) -> String {
    let plans = plan(lines).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(plans.len(), 1);
    plans[0].to_string()
}

/// Where `needle` starts on line `line` (from 1) of the job.
fn position(lines: &[&str], line: usize, needle: &str) -> Location {
    let text = lines[line - 1];
    let byte = text.find(needle).expect("the needle is on the line");
    let column = text[..byte].chars().count() + 1;
    Location::new(line as u64, column as u64)
}

/// Checks that the job gives one error, of `kind`, at `needle` on line
/// `line`, with `message`.
fn rejects(lines: &[&str], kind: ErrorKind, line: usize, needle: &str, message: &str) {
    let errors = plan(lines).expect_err("the job is rejected");
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(error.message(), message);
    assert_eq!(error.kind(), kind, "{error}");
    assert_eq!(error.span().start, position(lines, line, needle), "{error}");
}

/// A datagen table `t` with these columns and options after `connector`.
fn datagen(columns: &str, options: &str) -> String {
    format!("CREATE TABLE t ({columns}) WITH ('connector' = 'datagen'{options});")
}

/// The name `table`, as the parser gives it.
fn name(table: &str) -> ObjectName {
    let sql = format!("INSERT INTO {table} SELECT a FROM b;");
    match statements(&sql).remove(0) {
        Statement::Insert(insert) => insert.table,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_insert_gives_source_filter_project_and_sink() {
    let text = plan_text(&[
        SRC,
        SNK,
        "INSERT INTO snk SELECT q.id, s FROM src AS q WHERE q.id > 1;",
    ]);
    let expected = [
        SRC_LINE,
        "#1 Filter ($0 > 1) <- #0\n",
        "#2 Project [id = $0, s = $1] <- #1\n",
        SNK_LINE,
    ];
    assert_eq!(text, expected.concat());
}

#[test]
fn a_table_qualifies_its_columns_by_its_name() {
    let text = plan_text(&[SRC, SNK, "INSERT INTO snk SELECT src.id, src.s FROM src;"]);
    assert!(
        text.contains("#1 Project [id = $0, s = $1] <- #0\n"),
        "{text}"
    );
}

#[test]
fn a_wildcard_takes_every_column() {
    let text = plan_text(&[SRC, SNK, "INSERT INTO snk SELECT * FROM src;"]);
    assert!(
        text.contains("#1 Project [id = $0, s = $1] <- #0\n"),
        "{text}"
    );
}

#[test]
fn a_subquery_gives_its_own_projection() {
    let text = plan_text(&[
        SRC,
        SNK,
        "INSERT INTO snk SELECT q.n, q.s FROM (SELECT id + 1 AS n, s FROM src WHERE id < 3) AS q;",
    ]);
    let sink = SNK_LINE
        .replace("#3 Sink", "#4 Sink")
        .replace("<- #2", "<- #3");
    let expected = [
        SRC_LINE,
        "#1 Filter ($0 < 3) <- #0\n",
        "#2 Project [n = ($0 + 1), s = $1] <- #1\n",
        "#3 Project [n = $0, s = $1] <- #2\n",
        &sink,
    ];
    assert_eq!(text, expected.concat());
}

#[test]
fn columns_get_calcites_names() {
    let text = plan_text(&[
        SRC,
        SNK,
        "INSERT INTO snk SELECT id + 1, CAST(id AS STRING) FROM src;",
    ]);
    assert!(
        text.contains("#1 Project [EXPR$0 = ($0 + 1), EXPR$1 = CAST($0 AS STRING)] <- #0\n"),
        "{text}"
    );
    let text = plan_text(&[
        SRC,
        SNK,
        "INSERT INTO snk SELECT id, CAST(id AS STRING) AS id FROM src;",
    ]);
    assert!(
        text.contains("#1 Project [id = $0, id0 = CAST($0 AS STRING)] <- #0\n"),
        "{text}"
    );
}

#[test]
fn edges_carry_the_nullability_the_planner_knows() {
    let source = datagen("id INT NOT NULL", ID_SEQUENCE);
    let sink = "CREATE TABLE three (a INT, b INT, c INT) WITH ('connector' = 'print');";
    let plans = plan(&[
        &source,
        sink,
        "INSERT INTO three SELECT id, 7, id + 1 FROM t;",
    ])
    .unwrap_or_else(|e| panic!("{e:?}"));
    let text = plans[0].to_string();
    assert!(
        text.starts_with("#0 Source datagen default_catalog.default_database.t [id INT NOT NULL]"),
        "{text}"
    );
    let edge = plans[0]
        .edges()
        .iter()
        .find(|e| e.from.get() == 1)
        .expect("the projection has an output");
    let nullable: Vec<bool> = edge.schema.columns.iter().map(|c| c.nullable).collect();
    assert_eq!(nullable, [false, false, true]);
}

#[test]
fn a_not_null_sink_column_is_taken() {
    let sink = "CREATE TABLE t (id INT NOT NULL) WITH ('connector' = 'print');";
    let text = plan_text(&[SRC, sink, "INSERT INTO t SELECT id FROM src;"]);
    assert!(
        text.ends_with(
            "#2 Sink print default_catalog.default_database.t [id INT NOT NULL] <- #1\n"
        ),
        "{text}"
    );
}

#[test]
fn flinks_implicit_casts_are_added_before_the_sink() {
    let sink = "CREATE TABLE wide (b BIGINT, d DECIMAL(12, 2), f FLOAT, v STRING) \
                WITH ('connector' = 'print');";
    let text = plan_text(&[
        SRC,
        sink,
        "INSERT INTO wide SELECT id, id, id, CAST(s AS CHAR(2)) FROM src;",
    ]);
    assert!(
        text.contains(
            "#1 Project [id = CAST($0 AS BIGINT), id0 = CAST($0 AS DECIMAL(12, 2)), \
             id1 = CAST($0 AS FLOAT), EXPR$3 = CAST(CAST($1 AS CHAR(2)) AS STRING)] <- #0\n"
        ),
        "{text}"
    );
}

#[test]
fn a_cast_that_may_cut_a_string_is_not_supported() {
    let lines = [
        SRC,
        "CREATE TABLE short (id INT, v VARCHAR(2)) WITH ('connector' = 'print');",
        "INSERT INTO short SELECT id, s FROM src;",
    ];
    rejects(
        &lines,
        ErrorKind::NotSupported,
        3,
        "s FROM",
        "STRING into the sink column `v` of VARCHAR(2): whether Flink cuts or pads the string \
         there is not checked yet",
    );
}

#[test]
fn a_type_flink_does_not_cast_to_the_sink_is_rejected() {
    let lines = [
        SRC,
        "CREATE TABLE flags (b BOOLEAN) WITH ('connector' = 'print');",
        "INSERT INTO flags SELECT id FROM src;",
    ];
    rejects(
        &lines,
        ErrorKind::Invalid,
        3,
        "id FROM",
        "the sink column `b` of the table `default_catalog`.`default_database`.`flags` is \
         BOOLEAN, and Flink does not cast INT to it",
    );
}

#[test]
fn the_query_must_have_the_sinks_column_count() {
    let lines = [SRC, SNK, "INSERT INTO snk SELECT id FROM src;"];
    rejects(
        &lines,
        ErrorKind::Invalid,
        3,
        "SELECT",
        "the sink table `default_catalog`.`default_database`.`snk` has 2 columns, and the \
         query gives 1",
    );
}

#[test]
fn the_where_condition_must_be_boolean() {
    let lines = [SRC, SNK, "INSERT INTO snk SELECT id, s FROM src WHERE id;"];
    rejects(
        &lines,
        ErrorKind::Invalid,
        3,
        "id;",
        "the WHERE condition must be BOOLEAN, not INT",
    );
}

#[test]
fn two_columns_of_one_name_in_a_subquery_are_not_supported() {
    let lines = [
        SRC,
        SNK,
        "INSERT INTO snk SELECT id, s FROM (SELECT id, s, id + 0 AS s FROM src);",
    ];
    rejects(
        &lines,
        ErrorKind::NotSupported,
        3,
        "id + 0",
        "a subquery with two columns of one name: Calcite renames this one `s0`, and racewater \
         does not follow that yet",
    );
}

#[test]
fn the_row_kind_column_name_is_reserved() {
    let lines = [
        SRC,
        SNK,
        "INSERT INTO snk SELECT id, s AS `$row_kind` FROM src;",
    ];
    let errors = plan(&lines).expect_err("rejected");
    assert_eq!(errors[0].kind(), ErrorKind::NotSupported);
    assert_eq!(
        errors[0].message(),
        "a column named `$row_kind`: racewater keeps that name for the kind of each row"
    );
    // The alias's span starts at its backtick, or just after it.
    let alias = position(&lines, 3, "`$row_kind`");
    let start = errors[0].span().start;
    assert!(
        start == alias || start == Location::new(alias.line, alias.column + 1),
        "{start:?}"
    );

    let message = format!(
        "a column named `$row_kind` (in the table {T}): racewater keeps that name for the kind \
         of each row"
    );
    let table = datagen("`$row_kind` INT", "");
    let errors = plan(&[ONE, &table, "INSERT INTO one SELECT * FROM t;"]).expect_err("rejected");
    assert_eq!(errors[0].message(), message);
    assert_eq!(errors[0].kind(), ErrorKind::NotSupported);
    assert_eq!(errors[0].span().start.line, 2);

    let sink = "CREATE TABLE t (`$row_kind` INT) WITH ('connector' = 'print');";
    let errors = plan(&[SRC, sink, "INSERT INTO t SELECT id FROM src;"]).expect_err("rejected");
    assert_eq!(errors[0].message(), message);
    assert_eq!(errors[0].span().start.line, 2);
}

#[test]
fn an_unknown_table_is_rejected() {
    let lines = [SRC, SNK, "INSERT INTO snk SELECT id, s FROM nope;"];
    rejects(
        &lines,
        ErrorKind::Invalid,
        3,
        "nope",
        "the table `default_catalog`.`default_database`.`nope` does not exist",
    );
}

#[test]
fn a_source_must_be_a_datagen_table() {
    let insert = "INSERT INTO one SELECT id FROM t;";
    let table = "CREATE TABLE t (id INT) WITH ('fields.id.kind' = 'sequence');";
    rejects(
        &[ONE, table, insert],
        ErrorKind::Invalid,
        2,
        "t (",
        &format!("the table {T} has no 'connector' option"),
    );
    let table = "CREATE TABLE t (id INT) WITH ('connector' = 'print');";
    rejects(
        &[ONE, table, insert],
        ErrorKind::Invalid,
        2,
        "'connector'",
        &format!("the table {T} has the connector 'print', which can only be used as a sink"),
    );
    let table = "CREATE TABLE t (id INT) WITH ('connector' = 'kafka');";
    rejects(
        &[ONE, table, insert],
        ErrorKind::NotSupported,
        2,
        "'connector'",
        &format!(
            "the connector 'kafka' of the table {T}: racewater reads only from datagen tables"
        ),
    );
}

#[test]
fn a_sink_must_be_a_print_table() {
    rejects(
        &[SRC, "INSERT INTO src SELECT id, s FROM src;"],
        ErrorKind::Invalid,
        1,
        "'connector'",
        "the table `default_catalog`.`default_database`.`src` has the connector 'datagen', \
         which can only be used as a source",
    );
    let table = "CREATE TABLE t (id INT) WITH ('connector' = 'filesystem');";
    rejects(
        &[SRC, table, "INSERT INTO t SELECT id FROM src;"],
        ErrorKind::NotSupported,
        2,
        "'connector'",
        &format!(
            "the connector 'filesystem' of the table {T}: racewater writes only to print tables"
        ),
    );
}

#[test]
fn datagen_fields_must_be_sequences() {
    let insert = "INSERT INTO one SELECT id FROM t;";
    let table = datagen("id INT", "");
    rejects(
        &[ONE, &table, insert],
        ErrorKind::NotSupported,
        2,
        "id INT",
        &format!(
            "the random field `id` of the datagen table {T} (it has no 'fields.id.kind' \
             option): racewater reads only sequence fields"
        ),
    );
    let table = datagen("id INT", ", 'fields.id.kind' = 'random'");
    rejects(
        &[ONE, &table, insert],
        ErrorKind::NotSupported,
        2,
        "'fields.id.kind'",
        &format!(
            "the random field `id` of the datagen table {T}: racewater reads only sequence fields"
        ),
    );
    let table = datagen("id INT", ", 'fields.id.kind' = 'steps'");
    rejects(
        &[ONE, &table, insert],
        ErrorKind::Invalid,
        2,
        "'fields.id.kind'",
        &format!(
            "'fields.id.kind' = 'steps' in the table {T}: the kind of a datagen field is \
             'sequence' or 'random'"
        ),
    );
}

#[test]
fn sequences_of_boolean_and_decimal_are_rejected() {
    let sink = "CREATE TABLE one (id STRING) WITH ('connector' = 'print');";
    let insert = "INSERT INTO one SELECT CAST(id AS STRING) FROM t;";
    let table = datagen("id BOOLEAN", ID_SEQUENCE);
    rejects(
        &[sink, &table, insert],
        ErrorKind::Invalid,
        2,
        "'fields.id.kind'",
        &format!(
            "the sequence field `id` of the table {T}: Flink has no sequence generator for BOOLEAN"
        ),
    );
    let table = datagen("id DECIMAL(5, 2)", ID_SEQUENCE);
    rejects(
        &[sink, &table, insert],
        ErrorKind::Invalid,
        2,
        "'fields.id.kind'",
        &format!(
            "the sequence field `id` of the table {T}: Flink 2.3.1 fails at run time on a \
             DECIMAL sequence"
        ),
    );
}

#[test]
fn a_sequence_needs_its_start_and_end() {
    let insert = "INSERT INTO one SELECT id FROM t;";
    for (options, missing) in [
        (
            ", 'fields.id.kind' = 'sequence', 'fields.id.end' = '3'",
            "start",
        ),
        (
            ", 'fields.id.kind' = 'sequence', 'fields.id.start' = '1'",
            "end",
        ),
    ] {
        let table = datagen("id INT", options);
        rejects(
            &[ONE, &table, insert],
            ErrorKind::Invalid,
            2,
            "id INT",
            &format!(
                "the sequence field `id` of the table {T} needs the option 'fields.id.{missing}'"
            ),
        );
    }
}

#[test]
fn datagen_options_are_checked() {
    let insert = "INSERT INTO one SELECT id FROM t;";
    for key in ["rows-per-second", "scan.parallelism"] {
        let table = datagen("id INT", &format!("{ID_SEQUENCE}, '{key}' = '1'"));
        rejects(
            &[ONE, &table, insert],
            ErrorKind::NotSupported,
            2,
            &format!("'{key}'"),
            &format!("the option '{key}' of the datagen table {T}"),
        );
    }
    for key in [
        "fields.id.null-rate",
        "fields.other.kind",
        "fields",
        "colour",
    ] {
        let table = datagen("id INT", &format!("{ID_SEQUENCE}, '{key}' = '1'"));
        rejects(
            &[ONE, &table, insert],
            ErrorKind::Invalid,
            2,
            &format!("'{key}'"),
            &format!(
                "the datagen connector does not take the option '{key}' for the table {T}, \
                 whose fields are all sequences"
            ),
        );
    }
}

#[test]
fn print_options_are_checked() {
    let print = |rest: &str| format!("CREATE TABLE t (id INT) WITH ('connector' = 'print'{rest});");
    let insert = "INSERT INTO t SELECT id FROM src;";
    let table = print(", 'standard-error' = 'false'");
    assert!(plan(&[SRC, &table, insert]).is_ok());
    let table = print(", 'standard-error' = 'maybe'");
    rejects(
        &[SRC, &table, insert],
        ErrorKind::NotSupported,
        2,
        "'standard-error'",
        "'standard-error' = 'maybe': racewater takes 'true' or 'false'",
    );
    let table = print(", 'sink.parallelism' = '1'");
    rejects(
        &[SRC, &table, insert],
        ErrorKind::NotSupported,
        2,
        "'sink.parallelism'",
        &format!(
            "the option 'sink.parallelism' of the print table {T}: racewater writes with \
             parallelism 1"
        ),
    );
    let table = print(", 'format' = 'json'");
    rejects(
        &[SRC, &table, insert],
        ErrorKind::Invalid,
        2,
        "'format'",
        &format!("the print connector has no option 'format' (table {T})"),
    );
    let table = "CREATE TABLE t (id INT) WITH ('standard-error' = 'true');";
    rejects(
        &[SRC, table, insert],
        ErrorKind::Invalid,
        2,
        "t (",
        &format!("the table {T} has no 'connector' option"),
    );
}

#[test]
fn set_takes_only_keys_that_keep_the_rows() {
    let lines = [
        "SET 'table.dml-sync' = 'true';",
        "SET 'parallelism.default' = '1';",
        "SET 'execution.runtime-mode' = 'streaming';",
        "SET 'table.exec.sink.not-null-enforcer' = 'ERROR';",
    ];
    assert_eq!(plan(&lines).map(|plans| plans.len()), Ok(0));
    assert_eq!(SUPPORTED_SET_KEYS.len(), lines.len());
    rejects(
        &["SET 'table.exec.sink.not-null-enforcer' = 'DROP';"],
        ErrorKind::NotSupported,
        1,
        "SET",
        "SET 'table.exec.sink.not-null-enforcer' = 'DROP': racewater takes only 'ERROR'",
    );
    rejects(
        &["SET 'pipeline.name' = 'job';"],
        ErrorKind::NotSupported,
        1,
        "SET",
        "SET 'pipeline.name': racewater takes only 'table.dml-sync', 'parallelism.default', \
         'execution.runtime-mode', 'table.exec.sink.not-null-enforcer'",
    );
}

#[test]
fn every_statement_is_planned_and_every_error_reported() {
    let lines = [
        SRC,
        "SET 'pipeline.name' = 'job';",
        SNK,
        "INSERT INTO snk SELECT id, s FROM nope;",
        "INSERT INTO snk SELECT id, s FROM src;",
    ];
    let errors = plan(&lines).expect_err("two statements fail");
    let lines: Vec<u64> = errors.iter().map(|e| e.span().start.line).collect();
    assert_eq!(lines, [2, 4]);

    let mut planner = Planner::new();
    let statements = statements(&[SRC, SNK, "INSERT INTO snk SELECT id, s FROM src;"].join("\n"));
    assert_eq!(planner.plan_statement(&statements[0]), Ok(None));
    assert!(planner.catalog().table(&name("src")).is_ok());
    assert_eq!(planner.plan_statement(&statements[1]), Ok(None));
    let plan = planner.plan_statement(&statements[2]).expect("planned");
    assert!(plan.is_some());
    // The catalog is kept: a second CREATE of `src` fails.
    assert!(planner.plan_statement(&statements[0]).is_err());
}

#[test]
fn if_not_exists_keeps_the_first_table() {
    let again = "CREATE TABLE IF NOT EXISTS src (id INT, s STRING) WITH ('connector' = 'kafka');";
    let text = plan_text(&[SRC, again, SNK, "INSERT INTO snk SELECT id, s FROM src;"]);
    assert!(text.starts_with(SRC_LINE), "{text}");
}

#[test]
fn a_temporary_table_hides_the_permanent_one() {
    let temporary = "CREATE TEMPORARY TABLE src (id INT, s STRING) WITH ('connector' = 'kafka');";
    let lines = [
        SRC,
        temporary,
        SNK,
        "INSERT INTO snk SELECT id, s FROM src;",
    ];
    rejects(
        &lines,
        ErrorKind::NotSupported,
        2,
        "'connector'",
        "the connector 'kafka' of the table `default_catalog`.`default_database`.`src`: \
         racewater reads only from datagen tables",
    );
}

#[test]
fn sha2_takes_a_length_only_from_a_column_of_a_source_table() {
    // A column of the table, also through a subquery that selects just it.
    plan(&[SRC, SNK, "INSERT INTO snk SELECT id, SHA2(s, id) FROM src;"]).unwrap();
    plan(&[
        SRC,
        SNK,
        "INSERT INTO snk SELECT n, SHA2(s, n) FROM (SELECT id AS n, s FROM src) AS q;",
    ])
    .unwrap();
    // Flink may fold a computed column to a constant.
    rejects(
        &[
            SRC,
            SNK,
            "INSERT INTO snk SELECT n, SHA2(s, n) FROM (SELECT id + 0 AS n, s FROM src) AS q;",
        ],
        ErrorKind::NotSupported,
        3,
        "SHA2",
        "SHA2 with a length that is not a column of a source table: Flink may fold it to a \
         literal while planning, and what it does then is not checked yet",
    );
}
