//! The tables a job creates, kept in memory as Flink's default catalog keeps
//! them.
//!
//! Flink starts with one catalog, `default_catalog`, holding one database,
//! `default_database`, and racewater has only those. Names are compared
//! exactly, so `t` and `T` are two tables, as in Flink. A temporary table
//! may have the name of a permanent one; it hides the permanent one while it
//! exists.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use arrow_schema::{Field, Schema};

use crate::ast;
use crate::error::Error;
use crate::types::SqlType;

/// The catalog that exists in every job.
pub const DEFAULT_CATALOG: &str = "default_catalog";

/// The database that exists in [`DEFAULT_CATALOG`].
pub const DEFAULT_DATABASE: &str = "default_database";

/// The full name of a table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TablePath {
    /// The catalog.
    pub catalog: String,
    /// The database in the catalog.
    pub database: String,
    /// The table in the database.
    pub table: String,
}

/// The name as Flink prints it: `` `catalog`.`database`.`table` ``.
impl fmt::Display for TablePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`.`{}`.`{}`", self.catalog, self.database, self.table)
    }
}

/// A column of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The name, as written.
    pub name: String,
    /// The type.
    pub data_type: SqlType,
    /// Whether the column can hold `NULL`: it was not declared `NOT NULL`.
    pub nullable: bool,
}

/// A table created by `CREATE TABLE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The full name.
    pub path: TablePath,
    /// Whether it was created with `CREATE TEMPORARY TABLE`.
    pub temporary: bool,
    /// The columns, in order.
    pub columns: Vec<Column>,
    /// The `WITH` options, in order, as `(key, value)`.
    pub options: Vec<(String, String)>,
}

impl Table {
    /// The Arrow schema of the table's rows.
    #[must_use]
    pub fn schema(&self) -> Schema {
        Schema::new(
            self.columns
                .iter()
                .map(|c| Field::new(&c.name, c.data_type.arrow(), c.nullable))
                .collect::<Vec<_>>(),
        )
    }

    /// The value of the `WITH` option `key`, if it was given.
    #[must_use]
    pub fn option(&self, key: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// What [`Catalog::create_table`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Created {
    /// The table was added.
    Added,
    /// A table of that name exists, and `IF NOT EXISTS` was given, so
    /// nothing changed.
    Skipped,
}

/// The tables of one job.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    permanent: BTreeMap<TablePath, Table>,
    temporary: BTreeMap<TablePath, Table>,
}

impl Catalog {
    /// A catalog with no tables.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the table `create` describes.
    ///
    /// As in Flink, the columns are checked before the name: their types,
    /// and that no two columns have the same name.
    ///
    /// # Errors
    ///
    /// A type racewater does not take, two columns with the same name, an
    /// option given twice, a name with more than three parts, a catalog or
    /// database that does not exist, or a table of that name that exists
    /// already, unless `IF NOT EXISTS` was given.
    pub fn create_table(&mut self, create: &ast::CreateTable) -> Result<Created, Error> {
        let columns = columns(&create.columns)?;
        let options = options(&create.options)?;
        let path = qualify(&create.name)?;
        if path.catalog != DEFAULT_CATALOG || path.database != DEFAULT_DATABASE {
            let error = if create.temporary {
                Error::not_supported(
                    create.name.span,
                    format!(
                        "a temporary table in a catalog or database other than \
                         `{DEFAULT_CATALOG}`.`{DEFAULT_DATABASE}`"
                    ),
                )
            } else if path.catalog == DEFAULT_CATALOG {
                Error::invalid(
                    create.name.span,
                    format!(
                        "the database `{}` does not exist in the catalog `{}`",
                        path.database, path.catalog
                    ),
                )
            } else {
                Error::invalid(
                    create.name.span,
                    format!("the catalog `{}` does not exist", path.catalog),
                )
            };
            return Err(error);
        }
        let tables = if create.temporary {
            &mut self.temporary
        } else {
            &mut self.permanent
        };
        match tables.entry(path) {
            Entry::Occupied(_) if create.if_not_exists => Ok(Created::Skipped),
            Entry::Occupied(entry) => Err(Error::invalid(
                create.name.span,
                format!(
                    "the {}table {} exists already",
                    if create.temporary { "temporary " } else { "" },
                    entry.key()
                ),
            )),
            Entry::Vacant(entry) => {
                let path = entry.key().clone();
                entry.insert(Table {
                    path,
                    temporary: create.temporary,
                    columns,
                    options,
                });
                Ok(Created::Added)
            }
        }
    }

    /// The table `name` refers to: a temporary table first, then a
    /// permanent one.
    ///
    /// # Errors
    ///
    /// A name with more than three parts, or no table of that name.
    pub fn table(&self, name: &ast::ObjectName) -> Result<&Table, Error> {
        let path = qualify(name)?;
        self.temporary
            .get(&path)
            .or_else(|| self.permanent.get(&path))
            .ok_or_else(|| Error::invalid(name.span, format!("the table {path} does not exist")))
    }
}

/// The full name of `name`: a short name is in the default catalog and
/// database, and `db.t` is in the default catalog.
fn qualify(name: &ast::ObjectName) -> Result<TablePath, Error> {
    let part = |i: usize| name.parts[i].value.clone();
    let (catalog, database, table) = match name.parts.len() {
        1 => (
            DEFAULT_CATALOG.to_owned(),
            DEFAULT_DATABASE.to_owned(),
            part(0),
        ),
        2 => (DEFAULT_CATALOG.to_owned(), part(0), part(1)),
        3 => (part(0), part(1), part(2)),
        _ => {
            return Err(Error::invalid(
                name.span,
                "a table name has one to three parts: [catalog.][database.]table",
            ));
        }
    };
    Ok(TablePath {
        catalog,
        database,
        table,
    })
}

fn columns(written: &[ast::ColumnDef]) -> Result<Vec<Column>, Error> {
    let mut columns: Vec<Column> = Vec::with_capacity(written.len());
    for column in written {
        let name = &column.name.value;
        if columns.iter().any(|c| &c.name == name) {
            return Err(Error::invalid(
                column.name.span,
                format!("the column `{name}` is declared twice"),
            ));
        }
        columns.push(Column {
            name: name.clone(),
            data_type: SqlType::resolve(column.data_type, column.span)?,
            nullable: !column.not_null,
        });
    }
    Ok(columns)
}

fn options(written: &[ast::TableOption]) -> Result<Vec<(String, String)>, Error> {
    let mut options: Vec<(String, String)> = Vec::with_capacity(written.len());
    for option in written {
        if options.iter().any(|(k, _)| k == &option.key) {
            return Err(Error::not_supported(
                option.span,
                format!("the option '{}' given twice", option.key),
            ));
        }
        options.push((option.key.clone(), option.value.clone()));
    }
    Ok(options)
}
