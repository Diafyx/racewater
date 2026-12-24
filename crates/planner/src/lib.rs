//! The planner of racewater: it turns the statements of a Flink SQL job
//! into the plans the runtime runs, or says why it cannot.
//!
//! A [`Planner`] reads the statements of one job in order, as Flink's SQL
//! client does:
//!
//! - `CREATE TABLE` adds the table to the planner's
//!   [`Catalog`].
//! - `SET` is checked: only keys that do not change the result are taken
//!   (see [`SUPPORTED_SET_KEYS`]).
//! - `INSERT INTO sink SELECT ... FROM source [WHERE ...]` gives one
//!   [`Plan`]: a `datagen` source, a filter for the `WHERE` condition, a
//!   projection for each select list, and a `print` sink. A subquery in
//!   `FROM` gives its own filter and projection.
//!
//! Everything else is rejected with an [`Error`] that names the part and
//! its position (ADR 0001): [`ErrorKind::NotSupported`] when Flink runs it
//! and racewater does not yet, [`ErrorKind::Invalid`] when Flink rejects it
//! too.
//!
//! Expressions are typed by [`racewater_functions::bind`], with Flink's
//! rules. Where the type of a select item differs from the type of its sink
//! column, the planner adds the cast Flink adds, or rejects the `INSERT`
//! where Flink does.
//!
//! [`ErrorKind::NotSupported`]: racewater_sql::ErrorKind::NotSupported
//! [`ErrorKind::Invalid`]: racewater_sql::ErrorKind::Invalid

mod connector;
mod query;
mod set;

use std::collections::BTreeMap;

use racewater_plan::Plan;
use racewater_sql::Error;
use racewater_sql::ast::{CreateTable, Insert, Statement};
use racewater_sql::catalog::{Catalog, Created, DEFAULT_CATALOG, DEFAULT_DATABASE, TablePath};

pub use set::SUPPORTED_SET_KEYS;

/// Plans the statements of one job, in order, and keeps the tables they
/// create.
#[derive(Debug, Clone, Default)]
pub struct Planner {
    catalog: Catalog,
    /// The `CREATE TABLE` of each table in the catalog, by whether it is
    /// temporary and its path: the planner points at its columns and
    /// options when it rejects them.
    created: BTreeMap<(bool, TablePath), CreateTable>,
}

impl Planner {
    /// A planner with an empty catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The tables created so far.
    #[must_use]
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Plans one statement: the plan of an `INSERT`, or `None` for a
    /// statement that only changes the planner's state (`CREATE TABLE`,
    /// `SET`).
    ///
    /// A statement that fails changes nothing.
    ///
    /// # Errors
    ///
    /// The first part of the statement that racewater does not support, or
    /// that Flink rejects, with its position.
    pub fn plan_statement(&mut self, statement: &Statement) -> Result<Option<Plan>, Error> {
        match statement {
            Statement::CreateTable(create) => {
                self.create_table(create)?;
                Ok(None)
            }
            Statement::Set(set) => {
                set::check(set)?;
                Ok(None)
            }
            Statement::Insert(insert) => self.insert(insert).map(Some),
        }
    }

    /// Plans every statement, in order, and gives the plan of each
    /// `INSERT`, in order.
    ///
    /// A statement that fails does not stop the ones after it, so every
    /// error is reported; a later statement that uses a table whose
    /// `CREATE TABLE` failed fails too.
    ///
    /// # Errors
    ///
    /// The error of each statement that fails, in order, if any fails.
    pub fn plan_file(&mut self, statements: &[Statement]) -> Result<Vec<Plan>, Vec<Error>> {
        let mut plans = Vec::new();
        let mut errors = Vec::new();
        for statement in statements {
            match self.plan_statement(statement) {
                Ok(plan) => plans.extend(plan),
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(plans)
        } else {
            Err(errors)
        }
    }

    fn create_table(&mut self, create: &CreateTable) -> Result<(), Error> {
        if self.catalog.create_table(create)? == Created::Added {
            // The catalog takes only tables of the default catalog and
            // database, so the last part of the name is the table.
            let table = create.name.parts.last().map(|p| p.value.clone());
            let path = TablePath {
                catalog: DEFAULT_CATALOG.to_owned(),
                database: DEFAULT_DATABASE.to_owned(),
                table: table.unwrap_or_default(),
            };
            self.created
                .insert((create.temporary, path), create.clone());
        }
        Ok(())
    }

    fn insert(&self, insert: &Insert) -> Result<Plan, Error> {
        query::Insert::new(&self.catalog, &self.created).plan(insert)
    }
}
