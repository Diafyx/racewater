//! The `datagen` source: rows from sequence fields, as Flink generates them.
//!
//! racewater supports the part of Flink's `datagen` connector that gives the
//! same rows on every run: tables whose columns are all `sequence` fields of
//! TINYINT, SMALLINT, INT, BIGINT, FLOAT, DOUBLE, CHAR, VARCHAR or STRING,
//! read with parallelism 1. Flink's rules are kept:
//!
//! - a field counts from `fields.#.start` to `fields.#.end`, both included,
//!   upwards;
//! - the table ends when the first of its sequences ends, or after
//!   `number-of-rows` rows if that comes first;
//! - a CHAR, VARCHAR or STRING field holds the decimal text of the counter,
//!   such as `-2` or `10`, never padded or cut to the column's length;
//! - a sequence value is never NULL.
//!
//! Everything else is rejected with an [`Error`] that names the option.
//! What Flink accepts but racewater does not follow yet is
//! [`ErrorKind::NotSupported`]: `random` fields and fields without a kind
//! (Flink makes them random, with no seed), `rows-per-second`,
//! `scan.parallelism`, bounds that Flink would wrap around, and an end below
//! the start. What Flink rejects too is [`ErrorKind::Invalid`]: a sequence
//! without `start` or `end`, an unknown kind, other options, BOOLEAN
//! sequences (Flink has none), DECIMAL sequences (they fail in Flink 2.3.1
//! with a `ClassCastException`) and sequences too long for Flink.
//!
//! [`ErrorKind::NotSupported`]: crate::ErrorKind::NotSupported
//! [`ErrorKind::Invalid`]: crate::ErrorKind::Invalid

use std::num::NonZeroUsize;
use std::ops::RangeInclusive;
use std::str::FromStr;
use std::sync::Arc;

use arrow_array::{
    ArrayRef, Float32Array, Float64Array, Int8Array, Int16Array, Int32Array, Int64Array,
    RecordBatch, StringArray,
};
use arrow_schema::{DataType, Field, SchemaRef};

use crate::Error;
use crate::options::{Options, flink_type};

/// The number of rows in each batch, except the last one, unless
/// [`DatagenSource::with_batch_size`] sets another. The rows do not depend
/// on it.
pub const BATCH_SIZE: usize = 4096;

/// The most values that one sequence can have. Flink fails at the start of
/// the job on a longer sequence, because it counts the values of each source
/// task in a Java `int`.
const MAX_SEQUENCE_LEN: i32 = i32::MAX;

/// The `datagen` source of one table: an iterator over its record batches.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
///
/// use arrow_schema::{DataType, Field, Schema};
/// use racewater_connectors::datagen::DatagenSource;
///
/// let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, true)]));
/// let options = [
///     ("connector", "datagen"),
///     ("fields.id.kind", "sequence"),
///     ("fields.id.start", "1"),
///     ("fields.id.end", "3"),
/// ];
/// let source = DatagenSource::new(schema, &options)?;
/// assert_eq!(source.remaining_rows(), 3);
/// let rows: usize = source.map(|batch| batch.num_rows()).sum();
/// assert_eq!(rows, 3);
/// # Ok::<(), racewater_connectors::Error>(())
/// ```
#[derive(Debug)]
pub struct DatagenSource {
    schema: SchemaRef,
    columns: Vec<Sequence>,
    remaining: usize,
    batch_size: usize,
}

/// The values of one sequence field that are still to come, in the Rust
/// type that Flink narrows the `start` and `end` options to.
#[derive(Debug)]
enum Sequence {
    Int8(RangeInclusive<i8>),
    Int16(RangeInclusive<i16>),
    Int32(RangeInclusive<i32>),
    Int64(RangeInclusive<i64>),
    /// Flink reads the bounds of a FLOAT sequence as a Java `short`.
    Float32(RangeInclusive<i16>),
    Float64(RangeInclusive<i32>),
    /// CHAR, VARCHAR and STRING count in a Java `long`.
    Utf8(RangeInclusive<i64>),
}

impl Sequence {
    /// The next `len` values as an Arrow array.
    fn take(&mut self, len: usize) -> ArrayRef {
        match self {
            Self::Int8(values) => Arc::new(Int8Array::from_iter_values(values.take(len))),
            Self::Int16(values) => Arc::new(Int16Array::from_iter_values(values.take(len))),
            Self::Int32(values) => Arc::new(Int32Array::from_iter_values(values.take(len))),
            Self::Int64(values) => Arc::new(Int64Array::from_iter_values(values.take(len))),
            Self::Float32(values) => Arc::new(Float32Array::from_iter_values(
                values.take(len).map(f32::from),
            )),
            Self::Float64(values) => Arc::new(Float64Array::from_iter_values(
                values.take(len).map(f64::from),
            )),
            Self::Utf8(values) => Arc::new(StringArray::from_iter_values(
                values.take(len).map(|value| value.to_string()),
            )),
        }
    }
}

impl DatagenSource {
    /// Checks the table `options`, the key and value pairs of the `WITH`
    /// clause, against `schema`, and prepares the rows.
    ///
    /// Each column must have the Arrow type that racewater maps its Flink
    /// type to (TINYINT is `Int8`, CHAR, VARCHAR and STRING are `Utf8`, and
    /// so on).
    ///
    /// # Errors
    ///
    /// An [`Error`] naming the first option or column that racewater does
    /// not support.
    pub fn new<K: AsRef<str>, V: AsRef<str>>(
        schema: SchemaRef,
        options: &[(K, V)],
    ) -> Result<Self, Error> {
        let mut options = Options::new(options)?;
        options.take_connector("datagen")?;
        if schema.fields().is_empty() {
            return Err(Error::not_supported("a datagen table without columns"));
        }
        let mut columns = Vec::with_capacity(schema.fields().len());
        let mut remaining = usize::MAX;
        for (index, field) in schema.fields().iter().enumerate() {
            let name = field.name();
            if schema.fields()[..index].iter().any(|f| f.name() == name) {
                return Err(Error::invalid(format!(
                    "a datagen table with two columns named '{name}'"
                )));
            }
            let (column, len) = sequence(field, &mut options)?;
            columns.push(column);
            remaining = remaining.min(len);
        }
        if let Some(text) = options.take("number-of-rows") {
            let rows = text.parse::<i64>().ok().filter(|rows| *rows >= 0);
            let rows = rows.ok_or_else(|| {
                Error::not_supported(format!(
                    "'number-of-rows' = '{text}': racewater supports a whole number from 0 to {}",
                    i64::MAX
                ))
            })?;
            remaining = remaining.min(usize::try_from(rows).unwrap_or(usize::MAX));
        }
        if options.take("rows-per-second").is_some() {
            return Err(Error::not_supported(
                "option 'rows-per-second' of the datagen connector: racewater does not slow \
                 sources down",
            ));
        }
        if options.take("scan.parallelism").is_some() {
            return Err(Error::not_supported(
                "option 'scan.parallelism' of the datagen connector: racewater reads with \
                 parallelism 1",
            ));
        }
        // Every column is a sequence field by now, and for such a table
        // Flink accepts no other option either.
        if let Some(key) = options.first_left() {
            return Err(Error::invalid(format!(
                "the datagen connector has no option '{key}' for this table"
            )));
        }
        Ok(Self {
            schema,
            columns,
            remaining,
            batch_size: BATCH_SIZE,
        })
    }

    /// Sets the number of rows in each batch but the last. The rows stay
    /// the same.
    #[must_use]
    pub fn with_batch_size(mut self, batch_size: NonZeroUsize) -> Self {
        self.batch_size = batch_size.get();
        self
    }

    /// The schema of the batches.
    #[must_use]
    pub fn schema(&self) -> &SchemaRef {
        &self.schema
    }

    /// The number of rows that are still to come.
    #[must_use]
    pub fn remaining_rows(&self) -> usize {
        self.remaining
    }
}

impl Iterator for DatagenSource {
    type Item = RecordBatch;

    fn next(&mut self) -> Option<RecordBatch> {
        if self.remaining == 0 {
            return None;
        }
        let len = self.remaining.min(self.batch_size);
        self.remaining -= len;
        let columns = self.columns.iter_mut().map(|c| c.take(len)).collect();
        #[expect(
            clippy::expect_used,
            reason = "each array has the type of its field and no NULL values"
        )]
        let batch = RecordBatch::try_new(Arc::clone(&self.schema), columns)
            .expect("the arrays match the schema");
        Some(batch)
    }
}

/// Reads the options of the sequence field `field`, and gives its values
/// and how many there are.
fn sequence(field: &Field, options: &mut Options<'_>) -> Result<(Sequence, usize), Error> {
    let name = field.name();
    let kind_key = format!("fields.{name}.kind");
    match options.take(&kind_key) {
        Some("sequence") => {}
        Some("random") => {
            return Err(Error::not_supported(format!(
                "'{kind_key}' = 'random': Flink generates random values without a seed, so \
                 racewater cannot give the same rows; use 'sequence'"
            )));
        }
        Some(kind) => {
            return Err(Error::invalid(format!(
                "'{kind_key}' = '{kind}': the datagen connector knows only 'sequence' and \
                 'random'"
            )));
        }
        None => {
            return Err(Error::not_supported(format!(
                "column '{name}' without the option '{kind_key}': Flink then generates random \
                 values without a seed, so racewater cannot give the same rows; set it to \
                 'sequence'"
            )));
        }
    }
    let data_type = field.data_type();
    let bounds = Bounds::take(name, &flink_type(data_type), options)?;
    match data_type {
        DataType::Int8 => bounds.read(Sequence::Int8),
        DataType::Int16 => bounds.read(Sequence::Int16),
        DataType::Int32 => bounds.read(Sequence::Int32),
        DataType::Int64 => bounds.read(Sequence::Int64),
        DataType::Float32 => bounds.read(Sequence::Float32),
        DataType::Float64 => bounds.read(Sequence::Float64),
        DataType::Utf8 => bounds.read(Sequence::Utf8),
        DataType::Boolean => Err(Error::invalid(format!(
            "a sequence for the BOOLEAN column '{name}': Flink has no BOOLEAN sequence"
        ))),
        DataType::Decimal128(..) => Err(Error::invalid(format!(
            "a sequence for the {} column '{name}': it fails in Flink 2.3.1 with a \
             ClassCastException",
            flink_type(data_type)
        ))),
        other => Err(Error::not_supported(format!(
            "a sequence for the column '{name}' of {}",
            flink_type(other)
        ))),
    }
}

/// The `start` and `end` options of one sequence field.
struct Bounds<'a> {
    name: String,
    type_name: String,
    start: (String, &'a str),
    end: (String, &'a str),
}

impl<'a> Bounds<'a> {
    /// Takes both options out. A missing one is rejected.
    fn take(name: &str, type_name: &str, options: &mut Options<'a>) -> Result<Self, Error> {
        let mut bound = |which: &str| {
            let key = format!("fields.{name}.{which}");
            match options.take(&key) {
                Some(value) => Ok((key, value)),
                None => Err(Error::invalid(format!(
                    "a sequence for the column '{name}' without the option '{key}'"
                ))),
            }
        };
        let start = bound("start")?;
        let end = bound("end")?;
        Ok(Self {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
            start,
            end,
        })
    }

    /// Parses both bounds as `T`, checks them, and wraps the values in a
    /// [`Sequence`] with `make`.
    ///
    /// `T` is the type Flink narrows the bounds to. racewater rejects a bound
    /// outside its range, where Flink would silently wrap it around.
    fn read<T>(self, make: fn(RangeInclusive<T>) -> Sequence) -> Result<(Sequence, usize), Error>
    where
        T: FromStr + Copy + Into<i64> + MinMax,
    {
        let parse = |(key, text): &(String, &str)| {
            text.parse::<T>().map_err(|_| {
                Error::not_supported(format!(
                    "'{key}' = '{text}' for the {} column '{}': racewater supports a whole \
                     number from {} to {}",
                    self.type_name,
                    self.name,
                    T::MIN.into(),
                    T::MAX.into()
                ))
            })
        };
        let start = parse(&self.start)?;
        let end = parse(&self.end)?;
        if end.into() < start.into() {
            return Err(Error::not_supported(format!(
                "a sequence for the column '{}' whose end {} is below its start {}",
                self.name,
                end.into(),
                start.into()
            )));
        }
        let len = i128::from(end.into()) - i128::from(start.into()) + 1;
        if len > i128::from(MAX_SEQUENCE_LEN) {
            return Err(Error::invalid(format!(
                "a sequence for the column '{}' with more than {MAX_SEQUENCE_LEN} values: Flink \
                 fails on it when the job starts",
                self.name
            )));
        }
        Ok((
            make(start..=end),
            usize::try_from(len).unwrap_or(usize::MAX),
        ))
    }
}

/// The smallest and largest value of an integer type.
trait MinMax: Sized {
    const MIN: Self;
    const MAX: Self;
}

macro_rules! min_max {
    ($($t:ty),*) => {
        $(impl MinMax for $t {
            const MIN: Self = <$t>::MIN;
            const MAX: Self = <$t>::MAX;
        })*
    };
}

min_max!(i8, i16, i32, i64);

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::sync::Arc;

    use arrow_array::cast::AsArray;
    use arrow_array::types::{Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type};
    use arrow_schema::{DataType, Field, Schema, SchemaRef};

    use super::{BATCH_SIZE, DatagenSource};
    use crate::ErrorKind;

    fn schema(columns: &[(&str, DataType)]) -> SchemaRef {
        Arc::new(Schema::new(
            columns
                .iter()
                .map(|(name, data_type)| Field::new(*name, data_type.clone(), true))
                .collect::<Vec<_>>(),
        ))
    }

    /// The options of a datagen table with one sequence per `(name, start,
    /// end)`, plus `extra`.
    fn options(sequences: &[(&str, &str, &str)], extra: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut options = vec![("connector".to_owned(), "datagen".to_owned())];
        for (name, start, end) in sequences {
            options.push((format!("fields.{name}.kind"), "sequence".to_owned()));
            options.push((format!("fields.{name}.start"), (*start).to_owned()));
            options.push((format!("fields.{name}.end"), (*end).to_owned()));
        }
        for (key, value) in extra {
            options.push(((*key).to_owned(), (*value).to_owned()));
        }
        options
    }

    fn rejection(
        columns: &[(&str, DataType)],
        options: &[(String, String)],
        kind: ErrorKind,
    ) -> String {
        let error = DatagenSource::new(schema(columns), options).unwrap_err();
        assert_eq!(error.kind(), kind, "{error}");
        error.message().to_owned()
    }

    /// The message of an error that Flink does not give.
    fn error(columns: &[(&str, DataType)], options: &[(String, String)]) -> String {
        rejection(columns, options, ErrorKind::NotSupported)
    }

    /// The message of an error that Flink gives too.
    fn invalid(columns: &[(&str, DataType)], options: &[(String, String)]) -> String {
        rejection(columns, options, ErrorKind::Invalid)
    }

    fn int32_values(source: DatagenSource, column: usize) -> Vec<i32> {
        source
            .flat_map(|batch| {
                batch
                    .column(column)
                    .as_primitive::<Int32Type>()
                    .values()
                    .to_vec()
            })
            .collect()
    }

    #[test]
    fn every_type_counts_from_start_to_end() {
        let columns = [
            ("t", DataType::Int8),
            ("s", DataType::Int16),
            ("i", DataType::Int32),
            ("b", DataType::Int64),
            ("f", DataType::Float32),
            ("d", DataType::Float64),
            ("v", DataType::Utf8),
        ];
        let sequences: Vec<_> = columns.iter().map(|(n, _)| (*n, "-1", "1")).collect();
        let source = DatagenSource::new(schema(&columns), &options(&sequences, &[])).unwrap();
        assert_eq!(source.remaining_rows(), 3);
        assert_eq!(source.schema().fields().len(), 7);
        let batches: Vec<_> = source.collect();
        assert_eq!(batches.len(), 1);
        let batch = &batches[0];
        assert_eq!(
            batch.column(0).as_primitive::<Int8Type>().values().to_vec(),
            [-1, 0, 1]
        );
        assert_eq!(
            batch
                .column(1)
                .as_primitive::<Int16Type>()
                .values()
                .to_vec(),
            [-1, 0, 1]
        );
        assert_eq!(
            batch
                .column(2)
                .as_primitive::<Int32Type>()
                .values()
                .to_vec(),
            [-1, 0, 1]
        );
        assert_eq!(
            batch
                .column(3)
                .as_primitive::<Int64Type>()
                .values()
                .to_vec(),
            [-1, 0, 1]
        );
        assert_eq!(
            batch
                .column(4)
                .as_primitive::<Float32Type>()
                .values()
                .to_vec(),
            [-1.0, 0.0, 1.0]
        );
        assert_eq!(
            batch
                .column(5)
                .as_primitive::<Float64Type>()
                .values()
                .to_vec(),
            [-1.0, 0.0, 1.0]
        );
        let strings: Vec<_> = batch.column(6).as_string::<i32>().iter().collect();
        assert_eq!(strings, [Some("-1"), Some("0"), Some("1")]);
        assert_eq!(batch.column(6).null_count(), 0);
    }

    #[test]
    fn strings_are_the_counter_without_padding() {
        let source = DatagenSource::new(
            schema(&[("c", DataType::Utf8)]),
            &options(&[("c", "9", "11")], &[]),
        )
        .unwrap();
        let strings: Vec<String> = source
            .flat_map(|batch| {
                batch
                    .column(0)
                    .as_string::<i32>()
                    .iter()
                    .map(|v| v.unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(strings, ["9", "10", "11"]);
    }

    #[test]
    fn the_table_ends_with_its_shortest_sequence() {
        let columns = [("a", DataType::Int32), ("b", DataType::Int32)];
        let opts = options(&[("a", "1", "10"), ("b", "5", "7")], &[]);
        let source = DatagenSource::new(schema(&columns), &opts).unwrap();
        assert_eq!(int32_values(source, 0), [1, 2, 3]);
    }

    #[test]
    fn number_of_rows_can_end_the_table_first() {
        let columns = [("a", DataType::Int32)];
        let opts = options(&[("a", "1", "10")], &[("number-of-rows", "4")]);
        let source = DatagenSource::new(schema(&columns), &opts).unwrap();
        assert_eq!(int32_values(source, 0), [1, 2, 3, 4]);
        let opts = options(&[("a", "1", "3")], &[("number-of-rows", "+40")]);
        let source = DatagenSource::new(schema(&columns), &opts).unwrap();
        assert_eq!(int32_values(source, 0), [1, 2, 3]);
        let opts = options(&[("a", "1", "3")], &[("number-of-rows", "0")]);
        let mut source = DatagenSource::new(schema(&columns), &opts).unwrap();
        assert!(source.next().is_none());
    }

    #[test]
    fn a_sequence_can_have_one_value() {
        let columns = [("a", DataType::Int32)];
        let source = DatagenSource::new(schema(&columns), &options(&[("a", "7", "7")], &[]));
        assert_eq!(int32_values(source.unwrap(), 0), [7]);
    }

    #[test]
    fn the_rows_do_not_depend_on_the_batch_size() {
        let columns = [("a", DataType::Int32)];
        let opts = options(&[("a", "1", "10")], &[]);
        for size in [1, 3, 10, 11] {
            let source = DatagenSource::new(schema(&columns), &opts)
                .unwrap()
                .with_batch_size(NonZeroUsize::new(size).unwrap());
            let sizes: Vec<usize> = DatagenSource::new(schema(&columns), &opts)
                .unwrap()
                .with_batch_size(NonZeroUsize::new(size).unwrap())
                .map(|batch| batch.num_rows())
                .collect();
            assert!(sizes.iter().all(|n| *n <= size));
            assert_eq!(int32_values(source, 0), (1..=10).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_default_batch_size_splits_long_sequences() {
        let columns = [("a", DataType::Int64)];
        let end = (BATCH_SIZE + 1).to_string();
        let source = DatagenSource::new(schema(&columns), &options(&[("a", "1", &end)], &[]));
        let sizes: Vec<usize> = source.unwrap().map(|batch| batch.num_rows()).collect();
        assert_eq!(sizes, [BATCH_SIZE, 1]);
    }

    #[test]
    fn bounds_at_the_edges_of_each_type() {
        let columns = [
            ("t", DataType::Int8),
            ("s", DataType::Int16),
            ("i", DataType::Int32),
            ("b", DataType::Int64),
            ("f", DataType::Float32),
            ("d", DataType::Float64),
            ("v", DataType::Utf8),
        ];
        let opts = options(
            &[
                ("t", "125", "127"),
                ("s", "-32768", "-32766"),
                ("i", "2147483645", "2147483647"),
                ("b", "9223372036854775805", "9223372036854775807"),
                ("f", "32765", "32767"),
                ("d", "-2147483648", "-2147483646"),
                ("v", "-9223372036854775808", "-9223372036854775806"),
            ],
            &[],
        );
        let batch = DatagenSource::new(schema(&columns), &opts)
            .unwrap()
            .next()
            .unwrap();
        assert_eq!(
            batch.column(0).as_primitive::<Int8Type>().values().to_vec(),
            [125, 126, 127]
        );
        assert_eq!(
            batch
                .column(3)
                .as_primitive::<Int64Type>()
                .values()
                .to_vec(),
            [i64::MAX - 2, i64::MAX - 1, i64::MAX]
        );
        assert_eq!(
            batch
                .column(4)
                .as_primitive::<Float32Type>()
                .values()
                .to_vec(),
            [32765.0, 32766.0, 32767.0]
        );
        assert_eq!(
            batch.column(6).as_string::<i32>().value(0),
            "-9223372036854775808"
        );
    }

    #[test]
    fn bounds_outside_the_narrowed_type_are_rejected() {
        let cases = [
            (DataType::Int8, "128", "TINYINT", "-128 to 127"),
            (DataType::Int16, "-32769", "SMALLINT", "-32768 to 32767"),
            (
                DataType::Int32,
                "2147483648",
                "INT",
                "-2147483648 to 2147483647",
            ),
            (
                DataType::Int64,
                "9223372036854775808",
                "BIGINT",
                "-9223372036854775808 to 9223372036854775807",
            ),
            (DataType::Float32, "40000", "FLOAT", "-32768 to 32767"),
            (
                DataType::Float64,
                "1.5",
                "DOUBLE",
                "-2147483648 to 2147483647",
            ),
            (
                DataType::Utf8,
                "x",
                "STRING",
                "-9223372036854775808 to 9223372036854775807",
            ),
        ];
        for (data_type, start, type_name, range) in cases {
            let message = error(&[("a", data_type)], &options(&[("a", start, "1")], &[]));
            assert_eq!(
                message,
                format!(
                    "'fields.a.start' = '{start}' for the {type_name} column 'a': racewater \
                     supports a whole number from {range}"
                )
            );
        }
        let message = error(
            &[("a", DataType::Int8)],
            &options(&[("a", "1", "300")], &[]),
        );
        assert_eq!(
            message,
            "'fields.a.end' = '300' for the TINYINT column 'a': racewater supports a whole \
             number from -128 to 127"
        );
    }

    #[test]
    fn an_end_below_the_start_is_rejected() {
        let message = error(&[("a", DataType::Int32)], &options(&[("a", "5", "3")], &[]));
        assert_eq!(
            message,
            "a sequence for the column 'a' whose end 3 is below its start 5"
        );
    }

    #[test]
    fn a_sequence_longer_than_flink_counts_is_rejected() {
        let message = invalid(
            &[("a", DataType::Int32)],
            &options(&[("a", "-2147483648", "2147483647")], &[]),
        );
        assert_eq!(
            message,
            "a sequence for the column 'a' with more than 2147483647 values: Flink fails on it \
             when the job starts"
        );
        let columns = [("a", DataType::Int32)];
        let source = DatagenSource::new(
            schema(&columns),
            &options(&[("a", "-2147483647", "-1")], &[("number-of-rows", "2")]),
        );
        assert_eq!(
            int32_values(source.unwrap(), 0),
            [-2_147_483_647, -2_147_483_646]
        );
    }

    #[test]
    fn random_and_missing_kinds_are_rejected() {
        let columns = [("a", DataType::Int32)];
        let opts = options(&[], &[("fields.a.kind", "random")]);
        assert_eq!(
            error(&columns, &opts),
            "'fields.a.kind' = 'random': Flink generates random values without a seed, so \
             racewater cannot give the same rows; use 'sequence'"
        );
        let opts = options(&[], &[("fields.a.kind", "Sequence")]);
        assert_eq!(
            invalid(&columns, &opts),
            "'fields.a.kind' = 'Sequence': the datagen connector knows only 'sequence' and \
             'random'"
        );
        assert_eq!(
            error(&columns, &options(&[], &[])),
            "column 'a' without the option 'fields.a.kind': Flink then generates random \
             values without a seed, so racewater cannot give the same rows; set it to \
             'sequence'"
        );
    }

    #[test]
    fn missing_bounds_are_rejected() {
        let columns = [("a", DataType::Int32)];
        let opts = options(&[], &[("fields.a.kind", "sequence"), ("fields.a.end", "3")]);
        assert_eq!(
            invalid(&columns, &opts),
            "a sequence for the column 'a' without the option 'fields.a.start'"
        );
        let opts = options(
            &[],
            &[("fields.a.kind", "sequence"), ("fields.a.start", "3")],
        );
        assert_eq!(
            invalid(&columns, &opts),
            "a sequence for the column 'a' without the option 'fields.a.end'"
        );
    }

    #[test]
    fn boolean_decimal_and_other_types_are_rejected() {
        let opts = options(&[("a", "1", "2")], &[]);
        assert_eq!(
            invalid(&[("a", DataType::Boolean)], &opts),
            "a sequence for the BOOLEAN column 'a': Flink has no BOOLEAN sequence"
        );
        assert_eq!(
            invalid(&[("a", DataType::Decimal128(10, 2))], &opts),
            "a sequence for the DECIMAL(10, 2) column 'a': it fails in Flink 2.3.1 with a \
             ClassCastException"
        );
        assert_eq!(
            error(&[("a", DataType::Date32)], &opts),
            "a sequence for the column 'a' of Arrow type Date32"
        );
    }

    #[test]
    fn table_level_problems_are_rejected() {
        let columns = [("a", DataType::Int32)];
        let empty: [(&str, DataType); 0] = [];
        assert_eq!(
            error(&empty, &options(&[], &[])),
            "a datagen table without columns"
        );
        assert_eq!(
            invalid(
                &[("a", DataType::Int32), ("a", DataType::Int64)],
                &options(&[("a", "1", "2")], &[])
            ),
            "a datagen table with two columns named 'a'"
        );
        let print = vec![("connector".to_owned(), "print".to_owned())];
        assert_eq!(
            error(&columns, &print),
            "connector 'print' where the 'datagen' connector was expected"
        );
        let mut twice = options(&[("a", "1", "2")], &[]);
        twice.push(("fields.a.end".to_owned(), "3".to_owned()));
        assert_eq!(error(&columns, &twice), "option 'fields.a.end' given twice");
    }

    #[test]
    fn number_of_rows_must_be_a_whole_number() {
        let columns = [("a", DataType::Int32)];
        for text in ["-1", "1.0", "", "9223372036854775808"] {
            let opts = options(&[("a", "1", "2")], &[("number-of-rows", text)]);
            assert_eq!(
                error(&columns, &opts),
                format!(
                    "'number-of-rows' = '{text}': racewater supports a whole number from 0 to \
                     9223372036854775807"
                )
            );
        }
    }

    #[test]
    fn other_options_are_rejected() {
        let columns = [("a", DataType::Int32)];
        let opts = options(&[("a", "1", "2")], &[("rows-per-second", "1")]);
        assert_eq!(
            error(&columns, &opts),
            "option 'rows-per-second' of the datagen connector: racewater does not slow \
             sources down"
        );
        let opts = options(&[("a", "1", "2")], &[("scan.parallelism", "1")]);
        assert_eq!(
            error(&columns, &opts),
            "option 'scan.parallelism' of the datagen connector: racewater reads with \
             parallelism 1"
        );
        for key in [
            "fields.a.null-rate",
            "fields.a.min",
            "fields.b.kind",
            "sink.parallelism",
        ] {
            let opts = options(&[("a", "1", "2")], &[(key, "1")]);
            assert_eq!(
                invalid(&columns, &opts),
                format!("the datagen connector has no option '{key}' for this table")
            );
        }
    }
}
