//! The recorded cases in `compat/cases/`: the `INSERT` of each case is bound
//! and evaluated over the rows its datagen source makes, and the result
//! must be the rows Flink printed, in `expected.txt`.
//!
//! The source rows are built here from the `sequence` options, and each
//! value is printed through `CAST(x AS STRING)`, which gives the print
//! sink's text for every type the cases print, except BOOLEAN, which the
//! sink prints in lower case. The exact print format belongs to the print
//! sink; this test checks the values.

// The helpers below are test code too: a failure is a panic.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::{
    Array, ArrayRef, Float32Array, Float64Array, Int8Array, Int16Array, Int32Array, Int64Array,
    RecordBatch, StringArray,
};
use arrow_schema::{Field, Schema};
use racewater_functions::{Columns, EvalErrorKind, ExprKind, TypedExpr, bind, evaluate};
use racewater_sql::ast::{Expr, Select, SelectItem, Statement, TableRef};
use racewater_sql::catalog::{Catalog, Table};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{Error, ErrorKind, parse};

/// Cases that use what racewater does not follow yet, until their
/// recording shows what Flink does: racewater rejects them while planning
/// or, for a value it does not support yet, while computing.
/// `string_parse_url` and `string_printf` wait for the Java results of the
/// current `java_samples.txt` (see `string_extras/java.rs`): they leave this
/// list once that `java17.txt` is committed.
const NOT_SUPPORTED_YET: [&str; 8] = [
    "compare_char_varchar",
    "string_is_unicode",
    "string_overlay_more",
    "string_parse_url",
    "string_printf",
    "string_split_replace_quirks",
    "string_trim_more",
    "string_url_quirks",
];

/// Rows of named, typed columns.
struct Rows {
    columns: Vec<(String, SqlType)>,
    arrays: Vec<ArrayRef>,
}

impl Rows {
    fn lookup(&self) -> Columns {
        Columns::new(self.columns.clone())
    }

    fn batch(&self) -> RecordBatch {
        let fields: Vec<Field> = self
            .columns
            .iter()
            .map(|(name, data_type)| Field::new(name, data_type.arrow(), true))
            .collect();
        RecordBatch::try_new(Arc::new(Schema::new(fields)), self.arrays.clone()).unwrap()
    }

    fn len(&self) -> usize {
        self.arrays[0].len()
    }
}

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/cases");
    let mut cases: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            path.join("job.sql").is_file().then_some(path)
        })
        .collect();
    cases.sort();
    cases
}

/// The rows of a datagen source whose fields are all sequences: each
/// counts from its start, and the rows end with the shortest sequence.
fn datagen(table: &Table) -> Rows {
    let option = |column: &str, key: &str| {
        let key = format!("fields.{column}.{key}");
        table
            .option(&key)
            .unwrap_or_else(|| panic!("{key} is missing"))
            .to_owned()
    };
    let mut starts = Vec::new();
    let mut rows = i128::MAX;
    for column in &table.columns {
        assert_eq!(option(&column.name, "kind"), "sequence");
        let start: i128 = option(&column.name, "start").parse().unwrap();
        let end: i128 = option(&column.name, "end").parse().unwrap();
        rows = rows.min(end - start + 1);
        starts.push(start);
    }
    assert!(rows > 0, "a source with no rows");
    let arrays = table
        .columns
        .iter()
        .zip(starts)
        .map(|(column, start)| {
            let values = (0..rows).map(|i| start + i);
            let array: ArrayRef = match column.data_type {
                SqlType::TinyInt => Arc::new(Int8Array::from_iter(
                    values.map(|v| Some(i8::try_from(v).unwrap())),
                )),
                SqlType::SmallInt => Arc::new(Int16Array::from_iter(
                    values.map(|v| Some(i16::try_from(v).unwrap())),
                )),
                SqlType::Int => Arc::new(Int32Array::from_iter(
                    values.map(|v| Some(i32::try_from(v).unwrap())),
                )),
                SqlType::BigInt => Arc::new(Int64Array::from_iter(
                    values.map(|v| Some(i64::try_from(v).unwrap())),
                )),
                SqlType::Float => Arc::new(Float32Array::from_iter(
                    values.map(|v| Some(i16::try_from(v).unwrap().into())),
                )),
                SqlType::Double => Arc::new(Float64Array::from_iter(
                    values.map(|v| Some(i32::try_from(v).unwrap().into())),
                )),
                // Strings are the counter's decimal text, without padding.
                SqlType::Char(_) | SqlType::Varchar(_) => {
                    Arc::new(StringArray::from_iter(values.map(|v| Some(v.to_string()))))
                }
                other => panic!("no datagen sequence of {other} in the cases"),
            };
            array
        })
        .collect();
    Rows {
        columns: table
            .columns
            .iter()
            .map(|c| (c.name.clone(), c.data_type))
            .collect(),
        arrays,
    }
}

/// The rows of a subquery's select list, with their names.
fn subquery(select: &Select, catalog: &Catalog) -> Result<Rows, Error> {
    assert!(select.filter.is_none(), "a subquery with WHERE");
    let input = from(&select.from, catalog)?;
    let mut rows = Rows {
        columns: Vec::new(),
        arrays: Vec::new(),
    };
    for item in &select.items {
        let SelectItem::Expr { expr, alias } = item else {
            panic!("SELECT * in a subquery");
        };
        let name = match (alias, expr) {
            (Some(alias), _) => alias.value.clone(),
            (None, Expr::Column(name)) => name.parts.last().unwrap().value.clone(),
            _ => panic!("an unnamed subquery column"),
        };
        let typed = bind(expr, &input.lookup())?;
        let array = eval(&typed, &input.batch(), expr)?;
        rows.columns.push((name, typed.data_type));
        rows.arrays.push(array);
    }
    Ok(rows)
}

/// `typed` over `batch`. A value that racewater does not support yet is a
/// not supported error at `expr`, as when planning.
fn eval(typed: &TypedExpr, batch: &RecordBatch, expr: &Expr) -> Result<ArrayRef, Error> {
    evaluate(typed, batch).map_err(|error| {
        assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{error}");
        Error::not_supported(expr.span(), error.message())
    })
}

fn from(table: &TableRef, catalog: &Catalog) -> Result<Rows, Error> {
    match table {
        TableRef::Table { name, .. } => Ok(datagen(catalog.table(name).unwrap())),
        TableRef::Subquery { query, .. } => subquery(query, catalog),
    }
}

/// The rows the case's `INSERT` writes, as the print sink's lines.
fn run(sql: &str) -> Result<Vec<String>, Error> {
    let mut catalog = Catalog::new();
    let mut insert = None;
    for statement in parse(sql) {
        match statement.unwrap() {
            Statement::CreateTable(create) => {
                catalog.create_table(&create).unwrap();
            }
            Statement::Insert(i) => insert = Some(i),
            Statement::Set(_) => {}
        }
    }
    let insert = insert.unwrap();
    let sink = catalog.table(&insert.table).unwrap();
    let select = &insert.query;
    let input = from(&select.from, &catalog)?;
    let batch = input.batch();
    let keep: Vec<bool> = match &select.filter {
        None => vec![true; input.len()],
        Some(filter) => {
            let typed = bind(filter, &input.lookup())?;
            assert_eq!(typed.data_type, SqlType::Boolean);
            let array = eval(&typed, &batch, filter)?;
            let array = array.as_boolean();
            (0..array.len())
                .map(|i| array.is_valid(i) && array.value(i))
                .collect()
        }
    };
    let mut fields: Vec<Vec<String>> = vec![Vec::new(); input.len()];
    assert_eq!(select.items.len(), sink.columns.len());
    for (item, column) in select.items.iter().zip(&sink.columns) {
        let SelectItem::Expr { expr, .. } = item else {
            panic!("SELECT * in a case");
        };
        let typed = bind(expr, &input.lookup())?;
        // The sink's column types are the query's: no cast is added.
        assert_eq!(typed.data_type, column.data_type, "{}", column.name);
        let boolean = typed.data_type == SqlType::Boolean;
        let text = TypedExpr {
            kind: ExprKind::Cast(Box::new(typed)),
            data_type: SqlType::Varchar(MAX_LENGTH),
        };
        let array = eval(&text, &batch, expr)?;
        let array = array.as_string::<i32>();
        for (row, field) in fields.iter_mut().enumerate() {
            field.push(if array.is_null(row) {
                "null".to_owned()
            } else if boolean {
                array.value(row).to_lowercase()
            } else {
                array.value(row).to_owned()
            });
        }
    }
    Ok(fields
        .into_iter()
        .zip(keep)
        .filter(|(_, keep)| *keep)
        .map(|(row, _)| format!("+I[{}]", row.join(", ")))
        .collect())
}

#[test]
fn every_recorded_case_gives_flinks_rows() {
    let cases = cases();
    assert!(cases.len() >= 9, "found only {} cases", cases.len());
    let mut compared = 0;
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let sql = fs::read_to_string(case.join("job.sql")).unwrap();
        let result = run(&sql);
        if NOT_SUPPORTED_YET.contains(&name.as_str()) {
            let error = result.expect_err(&name);
            assert_eq!(error.kind(), ErrorKind::NotSupported, "{name}: {error}");
            continue;
        }
        let rows = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        let Ok(expected) = fs::read_to_string(case.join("expected.txt")) else {
            // Not recorded yet: binding and evaluating it is all that is
            // checked.
            continue;
        };
        let expected: Vec<&str> = expected
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect();
        assert_eq!(rows, expected, "{name}");
        compared += 1;
    }
    assert!(compared >= 8, "compared only {compared} cases");
}
