//! The catalog, through the public API: statements are parsed, then their
//! tables are created and looked up.

use std::fs;
use std::path::Path;

use arrow_schema::{DataType as ArrowType, Field, Schema};
use racewater_sql::ast::{CreateTable, ObjectName, Statement};
use racewater_sql::catalog::{Catalog, Created, DEFAULT_CATALOG, DEFAULT_DATABASE, TablePath};
use racewater_sql::types::SqlType;
use racewater_sql::{ErrorKind, parse};

fn create(sql: &str) -> CreateTable {
    let mut statements = parse(sql);
    assert_eq!(statements.len(), 1, "{sql}");
    match statements.remove(0) {
        Ok(Statement::CreateTable(create)) => create,
        other => panic!("not a CREATE TABLE: {other:?}"),
    }
}

/// The name a query reads from, taken from `INSERT INTO sink SELECT * FROM name`.
fn name(name: &str) -> ObjectName {
    let sql = format!("INSERT INTO sink SELECT * FROM {name}");
    match parse(&sql).remove(0) {
        Ok(Statement::Insert(insert)) => match insert.query.from {
            racewater_sql::ast::TableRef::Table { name, .. } => name,
            other @ racewater_sql::ast::TableRef::Subquery { .. } => {
                panic!("not a table: {other:?}")
            }
        },
        other => panic!("not an INSERT: {other:?}"),
    }
}

fn path(catalog: &str, database: &str, table: &str) -> TablePath {
    TablePath {
        catalog: catalog.to_owned(),
        database: database.to_owned(),
        table: table.to_owned(),
    }
}

/// Creates `sql` in `catalog` and gives the error's kind, position and
/// message.
fn reject(catalog: &mut Catalog, sql: &str) -> (ErrorKind, u64, String) {
    let Err(error) = catalog.create_table(&create(sql)) else {
        panic!("{sql} was taken");
    };
    (
        error.kind(),
        error.span().start.column,
        error.message().to_owned(),
    )
}

#[test]
fn a_table_has_its_columns_options_and_schema() {
    let mut catalog = Catalog::new();
    let added = catalog.create_table(&create(
        "CREATE TABLE src (id BIGINT NOT NULL, price DECIMAL(10, 2), name STRING NULL, \
         code CHAR(3)) WITH ('connector' = 'datagen', 'number-of-rows' = '5')",
    ));
    assert_eq!(added, Ok(Created::Added));
    let table = catalog.table(&name("src")).unwrap();
    assert_eq!(table.path, path(DEFAULT_CATALOG, DEFAULT_DATABASE, "src"));
    assert_eq!(
        table.path.to_string(),
        "`default_catalog`.`default_database`.`src`"
    );
    assert!(!table.temporary);
    assert_eq!(table.columns.len(), 4);
    assert_eq!(table.columns[0].data_type, SqlType::BigInt);
    assert_eq!(table.columns[3].data_type, SqlType::Char(3));
    assert_eq!(
        table.schema(),
        Schema::new(vec![
            Field::new("id", ArrowType::Int64, false),
            Field::new("price", ArrowType::Decimal128(10, 2), true),
            Field::new("name", ArrowType::Utf8, true),
            Field::new("code", ArrowType::Utf8, true),
        ])
    );
    assert_eq!(table.option("connector"), Some("datagen"));
    assert_eq!(table.option("number-of-rows"), Some("5"));
    assert_eq!(table.option("rows-per-second"), None);
}

#[test]
fn a_name_may_have_its_database_and_catalog() {
    let mut catalog = Catalog::new();
    let created = catalog.create_table(&create(
        "CREATE TABLE default_catalog.default_database.t (a INT) WITH ('connector' = 'print')",
    ));
    assert_eq!(created, Ok(Created::Added));
    for written in [
        "t",
        "default_database.t",
        "default_catalog.default_database.t",
        "`default_catalog`.`default_database`.`t`",
    ] {
        let table = catalog.table(&name(written)).unwrap();
        assert_eq!(table.path, path(DEFAULT_CATALOG, DEFAULT_DATABASE, "t"));
    }
}

#[test]
fn names_are_compared_exactly() {
    let mut catalog = Catalog::new();
    let created = catalog.create_table(&create("CREATE TABLE t (a INT, A INT) WITH ()"));
    assert_eq!(created, Ok(Created::Added));
    assert_eq!(
        catalog.create_table(&create("CREATE TABLE T (a INT) WITH ()")),
        Ok(Created::Added)
    );
    let error = catalog.table(&name("`t `")).unwrap_err();
    assert_eq!(
        error.message(),
        "the table `default_catalog`.`default_database`.`t ` does not exist"
    );
}

#[test]
fn a_table_that_exists_is_rejected_unless_if_not_exists() {
    let mut catalog = Catalog::new();
    let sql = "CREATE TABLE t (a INT) WITH ('connector' = 'print')";
    assert_eq!(catalog.create_table(&create(sql)), Ok(Created::Added));
    assert_eq!(
        reject(&mut catalog, sql),
        (
            ErrorKind::Invalid,
            14,
            "the table `default_catalog`.`default_database`.`t` exists already".to_owned()
        )
    );
    let skipped = catalog.create_table(&create("CREATE TABLE IF NOT EXISTS t (b STRING) WITH ()"));
    assert_eq!(skipped, Ok(Created::Skipped));
    let table = catalog.table(&name("t")).unwrap();
    assert_eq!(
        table.columns[0].name, "a",
        "IF NOT EXISTS keeps the first table"
    );
}

#[test]
fn a_temporary_table_hides_a_permanent_one() {
    let mut catalog = Catalog::new();
    let permanent = catalog.create_table(&create("CREATE TABLE t (a INT) WITH ()"));
    assert_eq!(permanent, Ok(Created::Added));
    let temporary = catalog.create_table(&create("CREATE TEMPORARY TABLE t (b INT) WITH ()"));
    assert_eq!(temporary, Ok(Created::Added));
    let table = catalog.table(&name("t")).unwrap();
    assert!(table.temporary);
    assert_eq!(table.columns[0].name, "b");

    assert_eq!(
        reject(&mut catalog, "CREATE TEMPORARY TABLE t (c INT) WITH ()"),
        (
            ErrorKind::Invalid,
            24,
            "the temporary table `default_catalog`.`default_database`.`t` exists already"
                .to_owned()
        )
    );
    let skipped = catalog.create_table(&create(
        "CREATE TEMPORARY TABLE IF NOT EXISTS t (c INT) WITH ()",
    ));
    assert_eq!(skipped, Ok(Created::Skipped));
}

#[test]
fn a_permanent_table_may_follow_a_temporary_one() {
    let mut catalog = Catalog::new();
    let temporary = catalog.create_table(&create("CREATE TEMPORARY TABLE t (a INT) WITH ()"));
    assert_eq!(temporary, Ok(Created::Added));
    let permanent = catalog.create_table(&create("CREATE TABLE t (b INT) WITH ()"));
    assert_eq!(permanent, Ok(Created::Added));
    assert!(catalog.table(&name("t")).unwrap().temporary);
}

#[test]
fn only_the_default_catalog_and_database_exist() {
    let mut catalog = Catalog::new();
    assert_eq!(
        reject(&mut catalog, "CREATE TABLE other.t (a INT) WITH ()"),
        (
            ErrorKind::Invalid,
            14,
            "the database `other` does not exist in the catalog `default_catalog`".to_owned()
        )
    );
    assert_eq!(
        reject(
            &mut catalog,
            "CREATE TABLE cat.default_database.t (a INT) WITH ()"
        ),
        (
            ErrorKind::Invalid,
            14,
            "the catalog `cat` does not exist".to_owned()
        )
    );
    assert_eq!(
        reject(
            &mut catalog,
            "CREATE TABLE IF NOT EXISTS cat.db.t (a INT) WITH ()"
        ),
        (
            ErrorKind::Invalid,
            28,
            "the catalog `cat` does not exist".to_owned()
        )
    );
    assert_eq!(
        reject(&mut catalog, "CREATE TEMPORARY TABLE db.t (a INT) WITH ()"),
        (
            ErrorKind::NotSupported,
            24,
            "a temporary table in a catalog or database other than \
             `default_catalog`.`default_database`"
                .to_owned()
        )
    );
    assert_eq!(
        reject(&mut catalog, "CREATE TABLE a.b.c.d (a INT) WITH ()"),
        (
            ErrorKind::Invalid,
            14,
            "a table name has one to three parts: [catalog.][database.]table".to_owned()
        )
    );
    let error = catalog.table(&name("a.b.c.d")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
}

#[test]
fn an_unknown_table_is_rejected_where_it_is_named() {
    let catalog = Catalog::new();
    let error = catalog.table(&name("missing")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    assert_eq!(
        error.to_string(),
        "line 1, column 32: the table `default_catalog`.`default_database`.`missing` does not exist"
    );
    let error = catalog.table(&name("cat.db.t")).unwrap_err();
    assert_eq!(error.message(), "the table `cat`.`db`.`t` does not exist");
}

#[test]
fn columns_are_checked_before_the_name() {
    let mut catalog = Catalog::new();
    assert_eq!(
        reject(
            &mut catalog,
            "CREATE TABLE cat.db.t (a INT, b STRING, a BIGINT) WITH ()"
        ),
        (
            ErrorKind::Invalid,
            41,
            "the column `a` is declared twice".to_owned()
        )
    );
    assert_eq!(
        reject(
            &mut catalog,
            "CREATE TABLE cat.db.t (a DECIMAL(5, 6)) WITH ()"
        ),
        (
            ErrorKind::Invalid,
            24,
            "the scale of DECIMAL must be between 0 and the precision 5".to_owned()
        )
    );
}

#[test]
fn types_racewater_does_not_take_are_rejected() {
    let mut catalog = Catalog::new();
    let cases = [
        ("DECIMAL(39, 2)", ErrorKind::NotSupported),
        ("DECIMAL(0)", ErrorKind::Invalid),
        ("CHAR(0)", ErrorKind::NotSupported),
        ("VARCHAR(0)", ErrorKind::NotSupported),
    ];
    for (written, kind) in cases {
        let sql = format!("CREATE TABLE t (a {written}) WITH ()");
        assert_eq!(reject(&mut catalog, &sql).0, kind, "{written}");
    }
    let error = parse("CREATE TABLE t (a REAL) WITH ()")
        .remove(0)
        .unwrap_err();
    assert_eq!(error.message(), "the type REAL");
    assert_eq!(error.kind(), ErrorKind::NotSupported);
}

#[test]
fn an_option_given_twice_is_rejected() {
    let mut catalog = Catalog::new();
    assert_eq!(
        reject(
            &mut catalog,
            "CREATE TABLE t (a INT) WITH ('connector' = 'print', 'connector' = 'datagen')"
        ),
        (
            ErrorKind::NotSupported,
            53,
            "the option 'connector' given twice".to_owned()
        )
    );
}

#[test]
fn every_case_creates_its_tables() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/cases");
    let mut count = 0;
    for entry in fs::read_dir(cases).unwrap() {
        let case = entry.unwrap().path();
        if !case.is_dir() {
            continue;
        }
        let job = case.join("job.sql");
        let sql = fs::read_to_string(&job).unwrap();
        let mut catalog = Catalog::new();
        for statement in parse(&sql) {
            match statement.unwrap() {
                Statement::CreateTable(create) => {
                    let created = catalog.create_table(&create);
                    assert_eq!(created, Ok(Created::Added), "{}", job.display());
                }
                Statement::Insert(insert) => {
                    assert!(catalog.table(&insert.table).is_ok(), "{}", job.display());
                }
                Statement::Set(_) => {}
            }
        }
        count += 1;
    }
    assert!(count >= 8);
}
