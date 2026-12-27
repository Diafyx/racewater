//! The acceptance tests of the connectors: for each recorded case in
//! `compat/cases/` whose source is `datagen`, the generated rows, printed,
//! give the values that Flink printed for the source columns.
//!
//! The schemas are written here by hand from each `job.sql`, with the Arrow
//! type of each Flink type. The options are read from the `WITH` clause of
//! the `source` table in `job.sql`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::cast::AsArray;
use arrow_array::types::Int32Type;
use arrow_array::{ArrayRef, BooleanArray, RecordBatch};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use racewater_connectors::datagen::DatagenSource;
use racewater_connectors::print::{PrintSink, RowKind};

/// One case: its source columns, and for each of them the position of the
/// same value in the printed rows. A case with no columns prints only
/// computed values, which racewater-functions' compat test checks; here
/// only its listing is checked. `filtered` is true when the job drops
/// some rows, so the printed rows are a part of the generated ones, in order.
struct Case {
    name: &'static str,
    columns: Vec<(&'static str, DataType, usize)>,
    filtered: bool,
}

/// A case that prints only computed values.
fn computed(name: &'static str) -> Case {
    Case {
        name,
        columns: vec![],
        filtered: false,
    }
}

fn cases() -> Vec<Case> {
    vec![
        computed("arithmetic_integer_types"),
        computed("arithmetic_mixed_types"),
        computed("cast_from_strings"),
        computed("cast_literal_outside_bmp"),
        computed("cast_numbers_more"),
        computed("compare_approximate_and_decimal"),
        computed("compare_char_varchar"),
        computed("compare_char_varchar_more"),
        computed("compare_integer_types"),
        computed("compare_strings_and_booleans"),
        Case {
            name: "datagen_char_padding",
            columns: vec![
                ("id", DataType::Int32, 0),
                ("c1", DataType::Utf8, 1),
                ("c3", DataType::Utf8, 2),
                ("c10", DataType::Utf8, 3),
                ("v10", DataType::Utf8, 4),
            ],
            filtered: false,
        },
        Case {
            name: "datagen_sequence_types",
            columns: vec![
                ("f_tinyint", DataType::Int8, 0),
                ("f_smallint", DataType::Int16, 1),
                ("f_int", DataType::Int32, 2),
                ("f_bigint", DataType::Int64, 3),
                ("f_float", DataType::Float32, 4),
                ("f_double", DataType::Float64, 5),
                ("f_char", DataType::Utf8, 6),
                ("f_varchar", DataType::Utf8, 7),
                ("f_string", DataType::Utf8, 8),
            ],
            filtered: false,
        },
        Case {
            name: "ddl_default_lengths",
            // n is printed through CAST(n AS VARCHAR), whose text is the
            // number's digits, as datagen prints a BIGINT.
            columns: vec![("n", DataType::Int64, 1), ("s", DataType::Utf8, 0)],
            filtered: false,
        },
        computed("decimal_overflow_and_rounding"),
        Case {
            name: "filter_and_or_not",
            columns: vec![("id", DataType::Int32, 0)],
            filtered: true,
        },
        Case {
            name: "filter_comparison_with_null",
            columns: vec![("id", DataType::Int32, 0)],
            filtered: true,
        },
        computed("filter_conditional"),
        computed("filter_in_list_casts"),
        Case {
            name: "filter_is_null",
            columns: vec![("id", DataType::Int32, 0)],
            filtered: true,
        },
        computed("hash_base64_hex"),
        computed("hash_digests"),
        computed("hash_from_base64_unused_bits"),
        computed("hash_non_ascii_literals"),
        computed("hash_sha2_column_lengths"),
        computed("hash_sha2_lengths"),
        computed("logic_three_valued"),
        computed("project_case_if_types"),
        Case {
            name: "project_casts",
            columns: vec![("i", DataType::Int32, 0), ("s", DataType::Utf8, 1)],
            filtered: false,
        },
        computed("project_coalesce_greatest"),
        computed("project_conditional_lazy"),
        computed("project_decimal_arithmetic"),
        Case {
            name: "project_division_modulo",
            columns: vec![("i", DataType::Int32, 0)],
            filtered: false,
        },
        computed("project_float_double_and_in_casts"),
        computed("project_in_between_distinct"),
        computed("project_in_list_casts_more"),
        Case {
            name: "project_integer_overflow",
            columns: vec![
                ("t", DataType::Int8, 0),
                ("i", DataType::Int32, 2),
                ("b", DataType::Int64, 5),
            ],
            filtered: false,
        },
        computed("project_try_cast"),
        computed("project_typeof"),
        computed("string_case_unicode"),
        computed("string_concat"),
        computed("string_length_case"),
        computed("string_locate_quirks"),
        computed("string_lower_sigma"),
        computed("string_overlay"),
        computed("string_overlay_more"),
        computed("string_overlay_quirks"),
        computed("string_search"),
        computed("string_substring"),
        computed("string_substring_quirks"),
        computed("string_trim"),
        computed("string_trim_more"),
        computed("string_trim_quirks"),
    ]
}

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/cases")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The `'key' = 'value'` options of the `source` table in `job`.
fn source_options(job: &str) -> Vec<(String, String)> {
    let find = |text: &str, pattern: &str| {
        text.find(pattern)
            .unwrap_or_else(|| panic!("no {pattern:?} in the job"))
    };
    let table = &job[find(job, "CREATE TABLE source")..];
    let with = find(table, "WITH (");
    let end = find(table, ");");
    table[with..end]
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_end_matches(',');
            let (key, value) = line.split_once(" = ")?;
            Some((
                key.trim_matches('\'').to_owned(),
                value.trim_matches('\'').to_owned(),
            ))
        })
        .collect()
}

/// The printed rows of `expected.txt`, without the comment lines.
fn expected_rows(name: &str) -> Vec<String> {
    read(&cases_dir().join(name).join("expected.txt"))
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The values of a printed row such as `+I[1, a]`.
fn values(row: &str) -> Vec<String> {
    let inner = row
        .strip_prefix("+I[")
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or_else(|| panic!("not an insert row: {row:?}"));
    inner.split(", ").map(str::to_owned).collect()
}

fn schema(case: &Case) -> SchemaRef {
    Arc::new(Schema::new(
        case.columns
            .iter()
            .map(|(name, data_type, _)| Field::new(*name, data_type.clone(), true))
            .collect::<Vec<_>>(),
    ))
}

/// The rows of the case's source, printed by the print sink.
fn generated_rows(case: &Case, batches: &[RecordBatch]) -> Vec<String> {
    let schema = schema(case);
    let sink = PrintSink::new(&schema, &[("connector", "print")])
        .unwrap_or_else(|e| panic!("{}: {e}", case.name));
    batches
        .iter()
        .flat_map(|batch| {
            sink.format(batch, RowKind::Insert)
                .unwrap_or_else(|e| panic!("{}: {e}", case.name))
        })
        .collect()
}

#[test]
fn every_datagen_case_is_listed() {
    let mut found: Vec<String> = fs::read_dir(cases_dir())
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let job = path.join("job.sql");
            let datagen = job.is_file() && read(&job).contains("'connector' = 'datagen'");
            datagen.then(|| path.file_name().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    found.sort();
    let listed: Vec<&str> = cases().iter().map(|case| case.name).collect();
    assert_eq!(found, listed, "add each datagen case to cases()");
}

#[test]
fn generated_rows_match_flink() {
    for case in cases().iter().filter(|case| !case.columns.is_empty()) {
        let job = read(&cases_dir().join(case.name).join("job.sql"));
        let batches: Vec<RecordBatch> = DatagenSource::new(schema(case), &source_options(&job))
            .unwrap_or_else(|e| panic!("{}: {e}", case.name))
            .collect();
        // A new case is merged without its rows; CI records them later
        // (compat/cases/README.md). Until then only its options are checked.
        if !cases_dir().join(case.name).join("expected.txt").is_file() {
            continue;
        }
        let generated: Vec<Vec<String>> = generated_rows(case, &batches)
            .iter()
            .map(|row| values(row))
            .collect();
        let expected: Vec<Vec<String>> = expected_rows(case.name)
            .iter()
            .map(|row| {
                let values = values(row);
                case.columns
                    .iter()
                    .map(|(_, _, position)| values[*position].clone())
                    .collect()
            })
            .collect();
        if case.filtered {
            let mut rest = generated.iter();
            for row in &expected {
                assert!(
                    rest.any(|generated| generated == row),
                    "{}: {row:?} is not generated, or not in this order",
                    case.name
                );
            }
        } else {
            assert_eq!(generated, expected, "{}", case.name);
        }
    }
}

/// The source of `project_decimal_arithmetic` is a single INT sequence; the
/// printed rows hold only values computed from it.
#[test]
fn decimal_arithmetic_source_has_one_row_per_printed_row() {
    let job = read(&cases_dir().join("project_decimal_arithmetic/job.sql"));
    let schema = Arc::new(Schema::new(vec![Field::new("i", DataType::Int32, true)]));
    let source = DatagenSource::new(schema, &source_options(&job)).unwrap();
    assert_eq!(
        source.remaining_rows(),
        expected_rows("project_decimal_arithmetic").len()
    );
}

/// The whole printed line of `datagen_sequence_types`, with its computed
/// BOOLEAN column `f_int % 2 = 0` added by hand.
#[test]
fn datagen_sequence_types_whole_lines() {
    let cases = cases();
    let case = cases
        .iter()
        .find(|case| case.name == "datagen_sequence_types")
        .unwrap();
    let job = read(&cases_dir().join(case.name).join("job.sql"));
    let source = DatagenSource::new(schema(case), &source_options(&job)).unwrap();
    let mut fields: Vec<Field> = schema(case)
        .fields()
        .iter()
        .map(|f| f.as_ref().clone())
        .collect();
    fields.push(Field::new("f_boolean", DataType::Boolean, true));
    let sink_schema = Arc::new(Schema::new(fields));
    let sink = PrintSink::new(&sink_schema, &[("connector", "print")]).unwrap();
    let mut lines = Vec::new();
    for batch in source {
        let even: BooleanArray = batch
            .column(2)
            .as_primitive::<Int32Type>()
            .values()
            .iter()
            .map(|v| Some(v % 2 == 0))
            .collect();
        let mut columns: Vec<ArrayRef> = batch.columns().to_vec();
        columns.push(Arc::new(even));
        let batch = RecordBatch::try_new(Arc::clone(&sink_schema), columns).unwrap();
        lines.extend(sink.format(&batch, RowKind::Insert).unwrap());
    }
    assert_eq!(lines, expected_rows(case.name));
}
