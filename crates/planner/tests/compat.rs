//! The recorded cases in `compat/cases/`: each job plans, and its plan is
//! the one written here, as the plan's text gives it.
//!
//! A case that racewater does not support yet must give its error instead.

use std::fs;
use std::path::{Path, PathBuf};

use racewater_planner::Planner;
use racewater_sql::ast::Statement;
use racewater_sql::{ErrorKind, Location, parse};

/// The case that racewater does not support yet: it calls `CHAR_LENGTH`.
const DATAGEN_CHAR_PADDING: &str = "datagen_char_padding";

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/cases");
    let mut cases: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    cases
}

fn statements(case: &Path) -> Vec<Statement> {
    let job = case.join("job.sql");
    let sql =
        fs::read_to_string(&job).unwrap_or_else(|e| panic!("cannot read {}: {e}", job.display()));
    parse(&sql)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{}: {e}", job.display()))
}

fn name(case: &Path) -> String {
    case.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// The source line of a datagen table `source` with these columns and
/// options (sorted by key).
fn source(columns: &str, options: &str) -> String {
    format!("#0 Source datagen default_catalog.default_database.source [{columns}] {{{options}}}\n")
}

/// The options of one sequence field.
fn sequence(column: &str, start: &str, end: &str) -> String {
    format!(
        "fields.{column}.end={end}, fields.{column}.kind=sequence, fields.{column}.start={start}"
    )
}

/// The sink line of the print table `sink` with these columns.
fn sink(id: u32, columns: &str) -> String {
    format!(
        "#{id} Sink print default_catalog.default_database.sink [{columns}] <- #{}\n",
        id - 1
    )
}

/// `n` STRING columns named as listed.
fn strings(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("{n} STRING"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `name BOOLEAN` for each name.
fn booleans(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("{n} BOOLEAN"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `#id Project [...] <- #(id - 1)` with the columns `EXPR$i = expr`
/// numbered from `first`, after the `named` columns.
fn project(id: u32, named: &[&str], first: usize, exprs: &[&str]) -> String {
    let columns: Vec<String> = named
        .iter()
        .map(|c| (*c).to_owned())
        .chain(
            exprs
                .iter()
                .enumerate()
                .map(|(i, e)| format!("EXPR${} = {e}", first + i)),
        )
        .collect();
    format!("#{id} Project [{}] <- #{}\n", columns.join(", "), id - 1)
}

#[allow(clippy::too_many_lines)]
fn expected(case: &str) -> String {
    let i_source = |start, end| source("i INT", &sequence("i", start, end));
    let i_and_s_source = || {
        source(
            "i INT, s STRING",
            &format!("{}, {}", sequence("i", "-2", "2"), sequence("s", "1", "5")),
        )
    };
    match case {
        "arithmetic_integer_types" => [
            i_source("1", "3"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST((CAST(($0 * 100) AS SMALLINT) * CAST(($0 * 100) AS SMALLINT)) AS STRING)",
                    "CAST((CAST((-128) AS TINYINT) / CAST((-$0) AS TINYINT)) AS STRING)",
                    "CAST(((CAST($0 AS BIGINT) % 5) + 2147483647) AS STRING)",
                    "CAST(((CAST($0 AS TINYINT) % 100) + 2147483647) AS STRING)",
                    "CAST((($0 % CAST(100 AS TINYINT)) + CAST(127 AS TINYINT)) AS STRING)",
                    "CAST((-CAST(($0 - 129) AS TINYINT)) AS STRING)",
                    "CAST((((-2147483647) - $0) / (-1)) AS STRING)",
                    "CAST((((-9223372036854775807) - CAST($0 AS BIGINT)) % (-1)) AS STRING)",
                    "CAST((CAST($0 AS BIGINT) * 4611686018427387904) AS STRING)",
                    "CAST(((CAST($0 AS SMALLINT) - CAST(32767 AS SMALLINT)) - CAST(3 AS SMALLINT)) AS STRING)",
                    "CAST((CAST(NULL AS INT) + $0) AS STRING)",
                    "CAST(($0 / CAST(NULL AS INT)) AS STRING)",
                    "CAST((-CAST(NULL AS BIGINT)) AS STRING)",
                    "CAST((CAST(NULL AS TINYINT) % $0) AS STRING)",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, {}",
                    strings(&[
                        "smallint_times",
                        "tinyint_div",
                        "bigint_mod_int",
                        "tinyint_mod_int",
                        "int_mod_tinyint",
                        "negate_tinyint",
                        "int_min_div",
                        "bigint_min_mod",
                        "bigint_times",
                        "smallint_minus",
                        "null_plus",
                        "div_null",
                        "negate_null",
                        "null_mod",
                    ])
                ),
            ),
        ]
        .concat(),
        "arithmetic_mixed_types" => [
            i_source("-1", "2"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST(($0 + CAST(0.1 AS FLOAT)) AS STRING)",
                    "CAST(((CAST($0 AS BIGINT) * 4000001) + CAST(0.1 AS FLOAT)) AS STRING)",
                    "CAST((CAST(0.1 AS FLOAT) + CAST($0 AS DOUBLE)) AS STRING)",
                    "CAST((1.5 + CAST($0 AS DOUBLE)) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(5, 2)) * CAST($0 AS DECIMAL(4, 3))) AS STRING)",
                    "CAST(((CAST($0 AS DECIMAL(5, 2)) * 2.5) % 1.5) AS STRING)",
                    "CAST(((CAST($0 AS DECIMAL(5, 0)) % 2) + 2147483647) AS STRING)",
                    "CAST(($0 % CAST(3 AS DECIMAL(5, 0))) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(5, 2)) + $0) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(5, 2)) - 0.005) AS STRING)",
                    "CAST(($0 / 3.0) AS STRING)",
                    "CAST((CAST(NULL AS DOUBLE) * $0) AS STRING)",
                    "CAST((CAST(NULL AS DECIMAL(5, 2)) + $0) AS STRING)",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, {}",
                    strings(&[
                        "int_plus_float",
                        "bigint_plus_float",
                        "float_plus_double",
                        "decimal_plus_double",
                        "decimal_times_decimal",
                        "decimal_mod_decimal",
                        "decimal_mod_int",
                        "int_mod_decimal",
                        "decimal_plus_int",
                        "decimal_minus_decimal",
                        "int_div_decimal",
                        "null_times_double",
                        "null_decimal_plus",
                    ])
                ),
            ),
        ]
        .concat(),
        "cast_from_strings" => [
            i_and_s_source(),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST($1 AS TINYINT)",
                    "CAST(CAST($0 AS STRING) AS SMALLINT)",
                    "(CAST(' 12 ' AS INT) + $0)",
                    "(CAST('1.9' AS INT) + $0)",
                    "(CAST(' -7 ' AS BIGINT) * $0)",
                    "(CAST($1 AS DOUBLE) / 4)",
                    "(CAST(' 1e2 ' AS DOUBLE) + $0)",
                    "(CAST('1.5' AS FLOAT) + $0)",
                    "(CAST($1 AS FLOAT) / 10)",
                    "CAST($1 AS DECIMAL(4, 2))",
                    "CAST(' 2.5 ' AS DECIMAL(3, 0))",
                    "CAST('0.125' AS DECIMAL(3, 2))",
                    "CAST('-1.5E1' AS DECIMAL(4, 1))",
                    "CAST(CAST((($0 * $0) % 2) AS STRING) AS BOOLEAN)",
                    "CAST('yes' AS BOOLEAN)",
                    "CAST('F' AS BOOLEAN)",
                    "CAST(CAST(NULL AS STRING) AS INT)",
                ],
            ),
            sink(
                2,
                "i INT, s_tinyint TINYINT, i_smallint SMALLINT, padded_int INT, \
                 fraction_int INT, padded_bigint BIGINT, s_double DOUBLE, \
                 exponent_double DOUBLE, string_float FLOAT, s_float FLOAT, \
                 s_decimal DECIMAL(4, 2), padded_decimal DECIMAL(3, 0), \
                 half_up_decimal DECIMAL(3, 2), exponent_decimal DECIMAL(4, 1), \
                 digit_boolean BOOLEAN, yes_boolean BOOLEAN, f_boolean BOOLEAN, null_int INT",
            ),
        ]
        .concat(),
        "cast_numbers_more" => [
            i_source("-3", "3"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST(($0 > 0) AS STRING)",
                    "CAST(($0 > 0) AS INT)",
                    "CAST(($0 > 0) AS DOUBLE)",
                    "CAST(($0 > 0) AS TINYINT)",
                    "CAST((CAST($0 AS DOUBLE) * 3333333) AS STRING)",
                    "CAST((CAST($0 AS DOUBLE) / 3) AS STRING)",
                    "CAST((CAST($0 AS DOUBLE) / 1000) AS STRING)",
                    "CAST((CAST($0 AS FLOAT) / 10) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(4, 1)) * 1.7) AS INT)",
                    "CAST((CAST($0 AS DOUBLE) * 100) AS TINYINT)",
                    "CAST((CAST($0 AS DOUBLE) * 10000000000.0) AS INT)",
                    "CAST((CAST($0 AS DOUBLE) * 10000000000.0) AS SMALLINT)",
                    "CAST((CAST($0 AS DECIMAL(5, 1)) / 4) AS DOUBLE)",
                    "CAST((CAST($0 AS DECIMAL(5, 1)) / 3) AS FLOAT)",
                    "CAST($0 AS CHAR(4))",
                    "CAST(CAST(($0 * 1000) AS STRING) AS VARCHAR(2))",
                    "CAST(CAST($0 AS DECIMAL(5, 2)) AS STRING)",
                    "CAST((CAST($0 AS BIGINT) * 3000000000) AS INT)",
                    "CAST((CAST($0 AS DECIMAL(20, 0)) * 4000000000000000000) AS BIGINT)",
                    "CAST((CAST($0 AS FLOAT) / 10) AS DECIMAL(12, 9))",
                    "CAST(CAST(NULL AS INT) AS DOUBLE)",
                ],
            ),
            sink(
                2,
                "i INT, boolean_string STRING, boolean_int INT, boolean_double DOUBLE, \
                 boolean_tinyint TINYINT, double_large STRING, double_third STRING, \
                 double_thousandth STRING, float_tenth STRING, decimal_to_int INT, \
                 double_to_tinyint TINYINT, double_to_int INT, double_to_smallint SMALLINT, \
                 decimal_to_double DOUBLE, decimal_to_float FLOAT, int_to_char CHAR(4), \
                 string_to_varchar VARCHAR(2), decimal_string STRING, bigint_to_int INT, \
                 decimal_to_bigint BIGINT, float_to_decimal DECIMAL(12, 9), \
                 null_to_double DOUBLE",
            ),
        ]
        .concat(),
        "compare_approximate_and_decimal" => [
            source(
                "i INT, x DOUBLE",
                &format!("{}, {}", sequence("i", "-2", "2"), sequence("x", "-2", "2")),
            ),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "(($1 / 4) > 0.25)",
                    "(CAST($1 AS FLOAT) = $1)",
                    "(CAST(($1 / 10) AS FLOAT) = ($1 / 10))",
                    "((CAST($0 AS DECIMAL(5, 2)) / 4) = ($1 / 4))",
                    "(CAST($0 AS DECIMAL(5, 2)) < 1.5)",
                    "(CAST($0 AS DECIMAL(3, 1)) = $0)",
                    "(CAST($0 AS DECIMAL(3, 1)) <= (-$1))",
                    "(($1 / 0) > 0)",
                    "(($1 / 0) = CAST('NaN' AS DOUBLE))",
                    "((CAST($1 AS FLOAT) / 0) < 0)",
                    "CAST(($1 / 0) AS STRING)",
                    "(CAST(NULL AS DOUBLE) = $1)",
                    "(CAST($0 AS DECIMAL(3, 1)) > CAST(NULL AS DOUBLE))",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, {}, x_div_zero STRING, {}",
                    booleans(&[
                        "double_gt_decimal",
                        "float_eq_double",
                        "tenth_float_eq_double",
                        "decimal_eq_double",
                        "decimal_lt_decimal",
                        "decimal_eq_int",
                        "decimal_le_minus_x",
                        "infinity_gt_zero",
                        "eq_nan",
                        "float_infinity_lt_zero",
                    ]),
                    booleans(&["null_eq_double", "decimal_gt_null"])
                ),
            ),
        ]
        .concat(),
        "compare_integer_types" => [
            i_source("-2", "2"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "(CAST($0 AS TINYINT) < CAST(1 AS TINYINT))",
                    "(CAST($0 AS SMALLINT) >= 0)",
                    "($0 = 0)",
                    "($0 <> 0)",
                    "(CAST($0 AS BIGINT) > 1)",
                    "(CAST($0 AS BIGINT) <= (-1))",
                    "(CAST($0 AS TINYINT) = CAST($0 AS BIGINT))",
                    "(CAST(($0 * 20000) AS SMALLINT) < ($0 * 20000))",
                    "($0 = CAST(NULL AS INT))",
                    "(CAST(NULL AS BIGINT) < $0)",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, {}",
                    booleans(&[
                        "tinyint_lt",
                        "smallint_ge",
                        "int_eq",
                        "int_ne",
                        "bigint_gt",
                        "bigint_le",
                        "tinyint_eq_bigint",
                        "smallint_lt_int",
                        "eq_null",
                        "null_lt",
                    ])
                ),
            ),
        ]
        .concat(),
        "cast_literal_outside_bmp" => [
            source("s STRING", &sequence("s", "1", "1")),
            project(
                1,
                &["s = $0"],
                1,
                &[
                    "'\u{1F600}a'",
                    "'\u{1F600}'",
                    "CAST('\u{1F600}' AS CHAR(3))",
                    "CAST('\u{1F600}\u{1F600}' AS CHAR(3))",
                    "CAST('\u{1F600}ab' AS VARCHAR(2))",
                    "('\u{1F600}' = '\u{1F600}')",
                ],
            ),
            sink(
                2,
                "s STRING, as_written CHAR(3), same_length CHAR(2), one_longer CHAR(3), \
                 two_to_char3 CHAR(3), cut_to_varchar2 VARCHAR(2), same_length_eq_literal BOOLEAN",
            ),
        ]
        .concat(),
        "compare_char_varchar" => [
            source("s STRING", &sequence("s", "1", "3")),
            project(
                1,
                &["s = $0"],
                1,
                &[
                    "($0 = '1')",
                    "(CAST($0 AS CHAR(3)) = $0)",
                    "(CAST($0 AS CHAR(3)) = '1')",
                    "(CAST($0 AS CHAR(3)) = '1  ')",
                    "(CAST($0 AS CHAR(3)) = CAST($0 AS CHAR(5)))",
                    "(CAST($0 AS CHAR(3)) < CAST($0 AS VARCHAR(5)))",
                    "($0 < '2')",
                ],
            ),
            sink(
                2,
                &format!(
                    "s STRING, {}",
                    booleans(&[
                        "varchar_eq_literal",
                        "char_eq_varchar",
                        "char_eq_literal",
                        "char_eq_padded_literal",
                        "char3_eq_char5",
                        "char_lt_varchar",
                        "varchar_lt_literal",
                    ])
                ),
            ),
        ]
        .concat(),
        "compare_char_varchar_more" => [
            source("s STRING", &sequence("s", "1", "3")),
            project(
                1,
                &["s = $0"],
                1,
                &[
                    "(CAST($0 AS CHAR(3)) <> $0)",
                    "($0 <> '1')",
                    "(CAST($0 AS CHAR(3)) > $0)",
                    "($0 <= CAST($0 AS CHAR(3)))",
                    "($0 >= CAST($0 AS CHAR(3)))",
                    "(CAST($0 AS CHAR(3)) < CAST($0 AS CHAR(5)))",
                    "(CAST($0 AS CHAR(3)) >= '1')",
                ],
            ),
            sink(
                2,
                &format!(
                    "s STRING, {}",
                    booleans(&[
                        "char_ne_varchar",
                        "varchar_ne_literal",
                        "char_gt_varchar",
                        "varchar_le_char",
                        "varchar_ge_char",
                        "char3_lt_char5",
                        "char3_ge_literal",
                    ])
                ),
            ),
        ]
        .concat(),
        "compare_strings_and_booleans" => [
            i_and_s_source(),
            project(
                1,
                &["i = $0", "s = $1"],
                2,
                &[
                    "(CAST(($0 + 3) AS STRING) = $1)",
                    "(CAST(($0 * 7) AS STRING) < $1)",
                    "(CAST($1 AS CHAR(3)) = CAST(CAST(($0 + 3) AS STRING) AS CHAR(3)))",
                    "(CAST($1 AS CHAR(3)) >= CAST(CAST(($0 * 7) AS STRING) AS CHAR(3)))",
                    "(($0 > 0) = ($0 >= 1))",
                    "(($0 > 0) < ($0 > (-1)))",
                    "(($0 > 0) <> FALSE)",
                    "(($0 < 0) > ($0 > 0))",
                    "(CAST(NULL AS STRING) = $1)",
                    "(CAST(NULL AS BOOLEAN) = ($0 > 0))",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, s STRING, {}",
                    booleans(&[
                        "varchar_eq",
                        "varchar_lt",
                        "char_eq",
                        "char_ge",
                        "boolean_eq",
                        "boolean_lt",
                        "boolean_ne_false",
                        "boolean_gt",
                        "null_eq_varchar",
                        "null_eq_boolean",
                    ])
                ),
            ),
        ]
        .concat(),
        "datagen_sequence_types" => {
            let columns = "f_tinyint TINYINT, f_smallint SMALLINT, f_int INT, f_bigint BIGINT, \
                           f_float FLOAT, f_double DOUBLE, f_char CHAR(5), \
                           f_varchar VARCHAR(10), f_string STRING";
            let options: Vec<String> = [
                "f_bigint",
                "f_char",
                "f_double",
                "f_float",
                "f_int",
                "f_smallint",
                "f_string",
                "f_tinyint",
                "f_varchar",
            ]
            .into_iter()
            .map(|c| sequence(c, "1", "5"))
            .collect();
            [
                source(columns, &options.join(", ")),
                project(
                    1,
                    &[
                        "f_tinyint = $0",
                        "f_smallint = $1",
                        "f_int = $2",
                        "f_bigint = $3",
                        "f_float = $4",
                        "f_double = $5",
                        "f_char = $6",
                        "f_varchar = $7",
                        "f_string = $8",
                    ],
                    9,
                    &["(($2 % 2) = 0)"],
                ),
                sink(2, &format!("{columns}, f_boolean BOOLEAN")),
            ]
            .concat()
        }
        "ddl_default_lengths" => [
            source(
                "n BIGINT, s STRING",
                &format!(
                    "{}, {}",
                    sequence("n", "12345", "12347"),
                    sequence("s", "100001", "100003")
                ),
            ),
            project(
                1,
                &["s = $1"],
                1,
                &["CAST($0 AS STRING)", "CAST($0 AS CHAR(1))"],
            ),
            sink(2, "s STRING, n_to_varchar STRING, n_to_char CHAR(1)"),
        ]
        .concat(),
        "decimal_overflow_and_rounding" => [
            i_source("-3", "3"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST(CAST((CAST($0 AS DECIMAL(5, 2)) / 8) AS DECIMAL(5, 2)) AS STRING)",
                    "CAST(CAST((CAST($0 AS DECIMAL(3, 1)) + 0.5) AS DECIMAL(2, 0)) AS STRING)",
                    "CAST(CAST((CAST($0 AS DOUBLE) / 8) AS DECIMAL(4, 2)) AS STRING)",
                    "CAST(CAST(($0 * 1000) AS DECIMAL(4, 1)) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(38, 0)) * \
                     CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0))) AS STRING)",
                    "CAST((CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0)) + \
                     CAST($0 AS DECIMAL(38, 0))) AS STRING)",
                    "CAST((CAST(1 AS DECIMAL(38, 10)) / CAST((($0 * $0) + 2) AS DECIMAL(5, 0))) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(10, 2)) / 3) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(38, 10)) + CAST($0 AS BIGINT)) AS STRING)",
                    "CAST((CAST($0 AS DECIMAL(20, 10)) * CAST($0 AS DECIMAL(20, 10))) AS STRING)",
                    "CAST((CAST(NULL AS DECIMAL(5, 2)) * 2) AS STRING)",
                ],
            ),
            sink(
                2,
                &format!(
                    "i INT, {}",
                    strings(&[
                        "eighth_to_scale_2",
                        "half_to_scale_0",
                        "double_eighth_to_scale_2",
                        "int_overflow",
                        "times_overflow",
                        "plus_overflow",
                        "divide_scale_10",
                        "divide_by_three",
                        "plus_cut_to_38",
                        "times_cut_to_38",
                        "null_times",
                    ])
                ),
            ),
        ]
        .concat(),
        "filter_and_or_not" => [
            i_source_id(),
            "#1 Project [id = $0, v = NULLIF(($0 % 3), 0)] <- #0\n".to_owned(),
            "#2 Filter ((($1 = 1) OR ($0 > 5)) AND (NOT (($1 = 2) AND ($0 < 3)))) <- #1\n"
                .to_owned(),
            "#3 Project [id = $0, v = $1] <- #2\n".to_owned(),
            sink(4, "id INT, v INT"),
        ]
        .concat(),
        "filter_comparison_with_null" => [
            i_source_id(),
            "#1 Project [id = $0, v = NULLIF(($0 % 3), 0)] <- #0\n".to_owned(),
            "#2 Filter ($1 <> 2) <- #1\n".to_owned(),
            "#3 Project [id = $0, v = $1] <- #2\n".to_owned(),
            sink(4, "id INT, v INT"),
        ]
        .concat(),
        "filter_is_null" => [
            i_source_id(),
            "#1 Project [id = $0, v = NULLIF(($0 % 3), 0)] <- #0\n".to_owned(),
            "#2 Filter (($1 IS NULL) OR ($0 = 1)) <- #1\n".to_owned(),
            project(
                3,
                &["id = $0", "v = $1"],
                2,
                &["($1 IS NULL)", "($1 IS NOT NULL)"],
            ),
            sink(4, "id INT, v INT, v_is_null BOOLEAN, v_is_not_null BOOLEAN"),
        ]
        .concat(),
        "logic_three_valued" => [
            i_source("0", "8"),
            "#1 Project [i = $0, a = (CAST((($0 % 3) * 9) AS DECIMAL(1, 0)) > 0), \
             b = (CAST((($0 / 3) * 9) AS DECIMAL(1, 0)) > 0)] <- #0\n"
                .to_owned(),
            project(
                2,
                &["i = $0", "a = $1", "b = $2"],
                3,
                &[
                    "($1 AND $2)",
                    "($1 OR $2)",
                    "(NOT $1)",
                    "($1 IS NULL)",
                    "(($1 AND $2) IS NOT NULL)",
                    "($1 = $2)",
                    "($1 <> $2)",
                ],
            ),
            sink(
                3,
                &format!(
                    "i INT, {}",
                    booleans(&[
                        "a",
                        "b",
                        "a_and_b",
                        "a_or_b",
                        "not_a",
                        "a_is_null",
                        "and_is_not_null",
                        "a_eq_b",
                        "a_ne_b",
                    ])
                ),
            ),
        ]
        .concat(),
        "project_casts" => [
            i_and_s_source(),
            project(
                1,
                &["i = $0", "s = $1"],
                2,
                &[
                    "CAST($0 AS BIGINT)",
                    "CAST($0 AS FLOAT)",
                    "CAST($0 AS DOUBLE)",
                    "CAST($0 AS DECIMAL(5, 1))",
                    "CAST($0 AS BOOLEAN)",
                    "CAST($0 AS STRING)",
                    "CAST(($0 * 100) AS TINYINT)",
                    "CAST((CAST($0 AS DOUBLE) / 3) AS INT)",
                    "CAST($1 AS INT)",
                    "CAST($1 AS CHAR(3))",
                    "CAST($0 AS VARCHAR(1))",
                ],
            ),
            sink(
                2,
                "i INT, s STRING, to_bigint BIGINT, to_float FLOAT, to_double DOUBLE, \
                 to_decimal DECIMAL(5, 1), to_boolean BOOLEAN, to_string STRING, \
                 to_tinyint_overflow TINYINT, third_to_int INT, s_to_int INT, \
                 s_to_char CHAR(3), i_to_varchar VARCHAR(1)",
            ),
        ]
        .concat(),
        "project_decimal_arithmetic" => [
            i_source("1", "4"),
            "#1 Project [d = CAST($0 AS DECIMAL(10, 2))] <- #0\n".to_owned(),
            project(
                2,
                &["d = $0"],
                1,
                &[
                    "CAST(($0 + 0.105) AS STRING)",
                    "CAST(($0 - 10) AS STRING)",
                    "CAST(($0 * 1.25) AS STRING)",
                    "CAST(($0 / 3) AS STRING)",
                ],
            ),
            sink(
                3,
                "d DECIMAL(10, 2), d_plus STRING, d_minus STRING, d_times STRING, d_div STRING",
            ),
        ]
        .concat(),
        "project_division_modulo" => [
            i_source("-3", "3"),
            project(
                1,
                &["i = $0"],
                1,
                &[
                    "CAST(($0 / 2) AS STRING)",
                    "CAST(($0 % 2) AS STRING)",
                    "CAST(($0 / (-2)) AS STRING)",
                    "CAST(($0 % (-2)) AS STRING)",
                ],
            ),
            sink(
                2,
                "i INT, i_div_two STRING, i_mod_two STRING, i_div_minus_two STRING, \
                 i_mod_minus_two STRING",
            ),
        ]
        .concat(),
        "project_integer_overflow" => [
            source(
                "t TINYINT, i INT, b BIGINT",
                &[
                    sequence("b", "9223372036854775805", "9223372036854775807"),
                    sequence("i", "2147483645", "2147483647"),
                    sequence("t", "125", "127"),
                ]
                .join(", "),
            ),
            "#1 Project [t = $0, EXPR$1 = CAST(($0 + CAST(1 AS TINYINT)) AS STRING), i = $1, \
             EXPR$3 = CAST(($1 + 1) AS STRING), EXPR$4 = CAST(($1 * 2) AS STRING), b = $2, \
             EXPR$6 = CAST(($2 + 1) AS STRING)] <- #0\n"
                .to_owned(),
            sink(
                2,
                "t TINYINT, t_plus_one STRING, i INT, i_plus_one STRING, i_times_two STRING, \
                 b BIGINT, b_plus_one STRING",
            ),
        ]
        .concat(),
        other => panic!("no expected plan for the case {other}: add it to this test"),
    }
}

/// The source of the filter cases: one INT column `id` from 1 to 6.
fn i_source_id() -> String {
    source("id INT", &sequence("id", "1", "6"))
}

#[test]
fn every_case_plans_as_expected() {
    let cases = cases();
    assert_eq!(
        cases.len(),
        22,
        "a case was added or removed: update this test"
    );
    for case in cases {
        let name = name(&case);
        let result = Planner::new().plan_file(&statements(&case));
        if name == DATAGEN_CHAR_PADDING {
            let errors = result.expect_err(&name);
            assert_eq!(errors.len(), 1, "{name}");
            assert_eq!(errors[0].kind(), ErrorKind::NotSupported);
            assert_eq!(errors[0].span().start, Location::new(53, 3));
            assert_eq!(errors[0].message(), "the function CHAR_LENGTH");
            continue;
        }
        let plans = result.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(plans.len(), 1, "{name}");
        assert_eq!(plans[0].to_string(), expected(&name), "{name}");
    }
}
