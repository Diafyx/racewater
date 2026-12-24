//! The tables a plan reads and writes: `datagen` sources and `print`
//! sinks.
//!
//! The planner checks the options only as far as it must to reject a table
//! that racewater cannot run: the connector, the kind of each datagen
//! field, and which keys are given. The values of the options (the bounds
//! of a sequence, `number-of-rows`, `print-identifier`) are checked by the
//! connectors when the job starts.

use std::collections::BTreeMap;

use racewater_plan::{Column, NodeKind, ROW_KIND_COLUMN, RowSchema};
use racewater_sql::ast::CreateTable;
use racewater_sql::catalog::Table;
use racewater_sql::types::SqlType;
use racewater_sql::{Error, Span};

/// The options of a datagen table that racewater does not support yet,
/// although Flink takes them.
const DATAGEN_NOT_SUPPORTED: [&str; 2] = ["rows-per-second", "scan.parallelism"];

/// A table of the catalog, with the `CREATE TABLE` that made it, to point
/// at its parts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TableDef<'a> {
    /// The table.
    pub(crate) table: &'a Table,
    /// Its `CREATE TABLE`.
    pub(crate) create: &'a CreateTable,
}

impl TableDef<'_> {
    /// The name the plan gives the table: `catalog.database.table`.
    pub(crate) fn plan_name(&self) -> String {
        let path = &self.table.path;
        format!("{}.{}.{}", path.catalog, path.database, path.table)
    }

    /// Where the option `key` is, or the table's name if it is not given.
    fn option_span(&self, key: &str) -> Span {
        let option = self.create.options.iter().find(|o| o.key == key);
        option.map_or(self.create.name.span, |o| o.span)
    }

    /// Where the column `name` is defined.
    fn column_span(&self, name: &str) -> Span {
        let column = self.create.columns.iter().find(|c| c.name.value == name);
        column.map_or(self.create.name.span, |c| c.span)
    }

    /// The table's columns, as a plan has them.
    ///
    /// # Errors
    ///
    /// A column named [`ROW_KIND_COLUMN`], which racewater reserves.
    pub(crate) fn schema(&self) -> Result<RowSchema, Error> {
        let mut columns = Vec::with_capacity(self.table.columns.len());
        for column in &self.table.columns {
            if column.name == ROW_KIND_COLUMN {
                return Err(Error::not_supported(
                    self.column_span(&column.name),
                    format!(
                        "a column named `{ROW_KIND_COLUMN}` (in the table {}): racewater \
                         keeps that name for the kind of each row",
                        self.table.path
                    ),
                ));
            }
            columns.push(Column::new(
                column.name.clone(),
                column.data_type,
                column.nullable,
            ));
        }
        Ok(RowSchema::new(columns))
    }

    /// The options, without `connector`, as a plan has them.
    fn plan_options(&self) -> BTreeMap<String, String> {
        self.table
            .options
            .iter()
            .filter(|(key, _)| key != "connector")
            .cloned()
            .collect()
    }

    /// Checks that the table's connector is `expected`.
    fn connector(&self, expected: &str) -> Result<(), Error> {
        let path = &self.table.path;
        let (other, role, verb) = if expected == "datagen" {
            ("print", "a sink", "reads only from datagen")
        } else {
            ("datagen", "a source", "writes only to print")
        };
        match self.table.option("connector") {
            None => Err(Error::invalid(
                self.create.name.span,
                format!("the table {path} has no 'connector' option"),
            )),
            Some(connector) if connector == expected => Ok(()),
            Some(connector) if connector == other => Err(Error::invalid(
                self.option_span("connector"),
                format!(
                    "the table {path} has the connector '{other}', which can only be used as \
                     {role}"
                ),
            )),
            Some(connector) => Err(Error::not_supported(
                self.option_span("connector"),
                format!("the connector '{connector}' of the table {path}: racewater {verb} tables"),
            )),
        }
    }

    /// Whether `key` is `fields.<column>.<suffix>` for a column of the table
    /// and one of `suffixes`.
    fn is_field_option(&self, key: &str, suffixes: &[&str]) -> bool {
        key.strip_prefix("fields.")
            .and_then(|rest| rest.rsplit_once('.'))
            .is_some_and(|(column, suffix)| {
                suffixes.contains(&suffix) && self.table.columns.iter().any(|c| c.name == column)
            })
    }
}

/// The source node that reads `def`, a datagen table of sequence fields.
///
/// # Errors
///
/// Another connector; a random field (one without `fields.#.kind` or with
/// `random`); a sequence field of BOOLEAN or DECIMAL, or without its
/// `start` or `end`; an option that Flink does not take for such a table,
/// or that racewater does not support yet.
pub(crate) fn source(def: TableDef<'_>) -> Result<NodeKind, Error> {
    def.connector("datagen")?;
    let schema = def.schema()?;
    let path = &def.table.path;
    for column in &def.table.columns {
        let name = &column.name;
        let kind_key = format!("fields.{name}.kind");
        match def.table.option(&kind_key) {
            None => {
                return Err(Error::not_supported(
                    def.column_span(name),
                    format!(
                        "the random field `{name}` of the datagen table {path} (it has no \
                         '{kind_key}' option): racewater reads only sequence fields"
                    ),
                ));
            }
            Some("sequence") => {
                let why = match column.data_type {
                    SqlType::Boolean => Some("Flink has no sequence generator for BOOLEAN"),
                    SqlType::Decimal { .. } => {
                        Some("Flink 2.3.1 fails at run time on a DECIMAL sequence")
                    }
                    _ => None,
                };
                if let Some(why) = why {
                    return Err(Error::invalid(
                        def.option_span(&kind_key),
                        format!("the sequence field `{name}` of the table {path}: {why}"),
                    ));
                }
                for bound in ["start", "end"] {
                    let key = format!("fields.{name}.{bound}");
                    if def.table.option(&key).is_none() {
                        return Err(Error::invalid(
                            def.column_span(name),
                            format!(
                                "the sequence field `{name}` of the table {path} needs the \
                                 option '{key}'"
                            ),
                        ));
                    }
                }
            }
            Some("random") => {
                return Err(Error::not_supported(
                    def.option_span(&kind_key),
                    format!(
                        "the random field `{name}` of the datagen table {path}: racewater \
                         reads only sequence fields"
                    ),
                ));
            }
            Some(kind) => {
                return Err(Error::invalid(
                    def.option_span(&kind_key),
                    format!(
                        "'{kind_key}' = '{kind}' in the table {path}: the kind of a datagen \
                         field is 'sequence' or 'random'"
                    ),
                ));
            }
        }
    }
    for (key, _) in &def.table.options {
        if key == "connector"
            || key == "number-of-rows"
            || def.is_field_option(key, &["kind", "start", "end"])
        {
            continue;
        }
        let span = def.option_span(key);
        return Err(if DATAGEN_NOT_SUPPORTED.contains(&key.as_str()) {
            Error::not_supported(
                span,
                format!("the option '{key}' of the datagen table {path}"),
            )
        } else {
            Error::invalid(
                span,
                format!(
                    "the datagen connector does not take the option '{key}' for the table \
                     {path}, whose fields are all sequences"
                ),
            )
        });
    }
    Ok(NodeKind::Source {
        table: def.plan_name(),
        connector: "datagen".to_owned(),
        options: def.plan_options(),
        schema,
    })
}

/// The sink node that writes to `def`, a print table.
///
/// # Errors
///
/// Another connector; an option that the print connector does not have,
/// or that racewater does not support yet.
///
/// A `NOT NULL` column is taken: as in Flink with its default
/// `table.exec.sink.not-null-enforcer` (`ERROR`), the runtime fails the
/// job on a `NULL` in it.
pub(crate) fn sink(def: TableDef<'_>) -> Result<NodeKind, Error> {
    def.connector("print")?;
    let schema = def.schema()?;
    let path = &def.table.path;
    for (key, value) in &def.table.options {
        let span = def.option_span(key);
        match key.as_str() {
            "connector" | "print-identifier" => {}
            "standard-error"
                if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") => {}
            "standard-error" => {
                return Err(Error::not_supported(
                    span,
                    format!("'standard-error' = '{value}': racewater takes 'true' or 'false'"),
                ));
            }
            "sink.parallelism" => {
                return Err(Error::not_supported(
                    span,
                    format!(
                        "the option 'sink.parallelism' of the print table {path}: racewater \
                         writes with parallelism 1"
                    ),
                ));
            }
            _ => {
                return Err(Error::invalid(
                    span,
                    format!("the print connector has no option '{key}' (table {path})"),
                ));
            }
        }
    }
    Ok(NodeKind::Sink {
        table: def.plan_name(),
        connector: "print".to_owned(),
        options: def.plan_options(),
        schema,
    })
}
