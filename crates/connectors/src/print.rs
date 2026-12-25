//! The `print` sink: rows as the text that Flink's print connector writes.
//!
//! Flink prints each row as `org.apache.flink.types.Row#toString()`: the row
//! kind (`+I`, `-U`, `+U` or `-D`), then the values in brackets, separated by
//! a comma and a space, such as `+I[1, abc, null]`. Each value is the Java
//! `toString()` of the value: `Float.toString` and `Double.toString` for
//! FLOAT and DOUBLE (`1.0`, `0.001`, `NaN`), `BigDecimal.toString` for
//! DECIMAL, which keeps the scale and can be scientific (`1.00`, `0E-10`),
//! and the raw text for strings, which are not quoted or escaped.
//!
//! FLOAT and DOUBLE values are printed only where racewater is known to
//! write the same text as Java 17, the Java of the Flink 2.3.1 image: 0.0,
//! -0.0, NaN, Infinity, -Infinity, and absolute values from 0.001 up to
//! below 10000000, which Java writes plainly. For other values, such as
//! `1.0E7` or `1.0E-4`, Java 17 often writes digits that are not the
//! shortest, so [`PrintSink::format`] returns an error instead of text that
//! might differ, and the job must stop. The same happens for a value in
//! the plain range that lies exactly halfway between two shortest digit
//! strings that both read back as it, such as the FLOAT value 473119.625
//! (`473119.62` and `473119.63`): there Java 17 can pick another string than
//! racewater (Java writes `473119.62`). `compat/floats/` in the repository
//! checks this against Java 17.
//!
//! With the `print-identifier` option, each line starts with the identifier
//! and `> `. The `standard-error` option only changes the stream, which
//! [`PrintSink::output`] gives; this module never writes to a stream.
//! racewater runs with parallelism 1, so no task number is added.

use arrow_array::cast::AsArray;
use arrow_array::types::{
    Decimal128Type, Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type,
};
use arrow_array::{Array, RecordBatch};
use arrow_schema::{DataType, Schema};

use racewater_functions::java::{
    NoText, decimal_to_string, double_to_string, exact_decimal, float_to_string,
};

use crate::Error;
use crate::options::{Options, flink_type};

/// The kind of change a row is, which the print sink writes before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// A new row: `+I`.
    Insert,
    /// The old value of an updated row: `-U`.
    UpdateBefore,
    /// The new value of an updated row: `+U`.
    UpdateAfter,
    /// A removed row: `-D`.
    Delete,
}

impl RowKind {
    /// The short text Flink writes for the kind, such as `+I`.
    #[must_use]
    pub fn short_string(self) -> &'static str {
        match self {
            Self::Insert => "+I",
            Self::UpdateBefore => "-U",
            Self::UpdateAfter => "+U",
            Self::Delete => "-D",
        }
    }
}

/// The stream that the print sink writes its lines to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Standard output, the default.
    Stdout,
    /// Standard error, with `'standard-error' = 'true'`.
    Stderr,
}

/// The `print` sink of one table: turns record batches into Flink's lines.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
///
/// use arrow_array::{Float64Array, Int32Array, RecordBatch};
/// use arrow_schema::{DataType, Field, Schema};
/// use racewater_connectors::print::{Output, PrintSink, RowKind};
///
/// let schema = Arc::new(Schema::new(vec![
///     Field::new("id", DataType::Int32, true),
///     Field::new("x", DataType::Float64, true),
/// ]));
/// let sink = PrintSink::new(&schema, &[("connector", "print")])?;
/// let batch = RecordBatch::try_new(
///     schema,
///     vec![
///         Arc::new(Int32Array::from(vec![Some(1), None])),
///         Arc::new(Float64Array::from(vec![2.0, 0.25])),
///     ],
/// )
/// .unwrap();
/// assert_eq!(sink.output(), Output::Stdout);
/// assert_eq!(
///     sink.format(&batch, RowKind::Insert)?,
///     ["+I[1, 2.0]", "+I[null, 0.25]"]
/// );
/// # Ok::<(), racewater_connectors::Error>(())
/// ```
#[derive(Debug)]
pub struct PrintSink {
    prefix: String,
    output: Output,
    types: Vec<DataType>,
}

impl PrintSink {
    /// Checks the table `options`, the key and value pairs of the `WITH`
    /// clause, and the column types of `schema`.
    ///
    /// The supported types are the Arrow types of racewater's Flink types:
    /// `Boolean`, `Int8`, `Int16`, `Int32`, `Int64`, `Float32`, `Float64`,
    /// `Decimal128` and `Utf8`.
    ///
    /// # Errors
    ///
    /// An [`Error`] naming the first option or column type that racewater
    /// does not support. `sink.parallelism` is not supported, because
    /// racewater runs with parallelism 1. An option that the print connector
    /// does not have is [`ErrorKind::Invalid`](crate::ErrorKind::Invalid),
    /// as Flink rejects it too.
    pub fn new<K: AsRef<str>, V: AsRef<str>>(
        schema: &Schema,
        options: &[(K, V)],
    ) -> Result<Self, Error> {
        let mut options = Options::new(options)?;
        options.take_connector("print")?;
        let identifier = options.take("print-identifier").unwrap_or("");
        let output = match options.take("standard-error") {
            None => Output::Stdout,
            Some(text) if text.eq_ignore_ascii_case("false") => Output::Stdout,
            Some(text) if text.eq_ignore_ascii_case("true") => Output::Stderr,
            Some(text) => {
                return Err(Error::not_supported(format!(
                    "'standard-error' = '{text}': racewater supports 'true' or 'false'"
                )));
            }
        };
        if options.take("sink.parallelism").is_some() {
            return Err(Error::not_supported(
                "option 'sink.parallelism' of the print connector: racewater writes with \
                 parallelism 1",
            ));
        }
        if let Some(key) = options.first_left() {
            return Err(Error::invalid(format!(
                "the print connector has no option '{key}'"
            )));
        }
        let types = schema
            .fields()
            .iter()
            .map(|field| match field.data_type() {
                DataType::Boolean
                | DataType::Int8
                | DataType::Int16
                | DataType::Int32
                | DataType::Int64
                | DataType::Float32
                | DataType::Float64
                | DataType::Decimal128(..)
                | DataType::Utf8 => Ok(field.data_type().clone()),
                other => Err(Error::not_supported(format!(
                    "the column '{}' of {} in a print table",
                    field.name(),
                    flink_type(other)
                ))),
            })
            .collect::<Result<_, _>>()?;
        let prefix = if identifier.is_empty() {
            String::new()
        } else {
            format!("{identifier}> ")
        };
        Ok(Self {
            prefix,
            output,
            types,
        })
    }

    /// The stream the lines go to.
    #[must_use]
    pub fn output(&self) -> Output {
        self.output
    }

    /// The lines for the rows of `batch`, each of kind `kind`, without line
    /// ends. Flink ends each line with `\n` on Linux.
    ///
    /// # Errors
    ///
    /// An [`Error`] if the columns of `batch` do not have the types of the
    /// schema the sink was made with, or if it holds a FLOAT or DOUBLE value
    /// that racewater cannot print exactly as Flink does yet (see the
    /// [module docs](self)). Both are [`ErrorKind::NotSupported`]; the job
    /// must stop, and no line of the batch is printed.
    ///
    /// [`ErrorKind::NotSupported`]: crate::ErrorKind::NotSupported
    pub fn format(&self, batch: &RecordBatch, kind: RowKind) -> Result<Vec<String>, Error> {
        let columns = batch.columns();
        let matches = columns.len() == self.types.len()
            && columns
                .iter()
                .zip(&self.types)
                .all(|(column, data_type)| column.data_type() == data_type);
        if !matches {
            return Err(Error::not_supported(
                "a batch whose column types differ from the print table's",
            ));
        }
        let schema = batch.schema();
        (0..batch.num_rows())
            .map(|row| {
                let values = columns
                    .iter()
                    .zip(schema.fields().iter())
                    .map(|(column, field)| value(column.as_ref(), field.name(), row))
                    .collect::<Result<Vec<String>, Error>>()?;
                Ok(format!(
                    "{}{}[{}]",
                    self.prefix,
                    kind.short_string(),
                    values.join(", ")
                ))
            })
            .collect()
    }
}

/// The text of the value at `row` of `column`, named `name`, whose type
/// the sink checked.
fn value(column: &dyn Array, name: &str, row: usize) -> Result<String, Error> {
    if column.is_null(row) {
        return Ok("null".to_owned());
    }
    let text = match column.data_type() {
        DataType::Boolean => column.as_boolean().value(row).to_string(),
        DataType::Int8 => column.as_primitive::<Int8Type>().value(row).to_string(),
        DataType::Int16 => column.as_primitive::<Int16Type>().value(row).to_string(),
        DataType::Int32 => column.as_primitive::<Int32Type>().value(row).to_string(),
        DataType::Int64 => column.as_primitive::<Int64Type>().value(row).to_string(),
        DataType::Float32 => {
            let value = column.as_primitive::<Float32Type>().value(row);
            float_to_string(value).map_err(|why| {
                unprintable("FLOAT", why, f64::from(value), &format!("{value:e}"), name)
            })?
        }
        DataType::Float64 => {
            let value = column.as_primitive::<Float64Type>().value(row);
            double_to_string(value)
                .map_err(|why| unprintable("DOUBLE", why, value, &format!("{value:e}"), name))?
        }
        DataType::Decimal128(_, scale) => {
            decimal_to_string(column.as_primitive::<Decimal128Type>().value(row), *scale)
        }
        // Utf8, the only type left that the sink accepts.
        _ => column.as_string::<i32>().value(row).to_owned(),
    };
    Ok(text)
}

/// The error for a FLOAT or DOUBLE value that racewater does not print:
/// an exact tie is named with its exact decimal value, any other value with
/// `scientific`, its shortest digits in `{:e}` form.
fn unprintable(type_name: &str, why: NoText, value: f64, scientific: &str, name: &str) -> Error {
    let value = match why {
        NoText::ExactTie => exact_decimal(value),
        NoText::OutsidePlainRange => scientific.to_owned(),
    };
    Error::not_supported(format!(
        "printing the {type_name} value {value} of the column '{name}': racewater prints \
         FLOAT and DOUBLE values exactly as Flink does only for 0, NaN, the infinities and \
         absolute values from 0.001 up to below 10000000 that do not lie exactly halfway \
         between two shortest digit strings"
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow_array::{
        ArrayRef, BooleanArray, Date32Array, Decimal128Array, Float32Array, Float64Array,
        Int8Array, Int16Array, Int32Array, Int64Array, RecordBatch, StringArray,
    };
    use arrow_schema::{DataType, Field, Schema};

    use super::{Output, PrintSink, RowKind};
    use crate::ErrorKind;

    fn batch(columns: Vec<ArrayRef>) -> RecordBatch {
        let fields: Vec<Field> = columns
            .iter()
            .enumerate()
            .map(|(i, c)| Field::new(format!("c{i}"), c.data_type().clone(), true))
            .collect();
        RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap()
    }

    fn sink(batch: &RecordBatch, options: &[(&str, &str)]) -> PrintSink {
        PrintSink::new(&batch.schema(), options).unwrap()
    }

    fn error(options: &[(&str, &str)]) -> (ErrorKind, String) {
        let error = PrintSink::new(&Schema::empty(), options).unwrap_err();
        (error.kind(), error.message().to_owned())
    }

    #[test]
    fn every_type_and_null() {
        let decimal = Decimal128Array::from(vec![Some(100), Some(0), None])
            .with_precision_and_scale(20, 10)
            .unwrap();
        let batch = batch(vec![
            Arc::new(BooleanArray::from(vec![Some(true), Some(false), None])),
            Arc::new(Int8Array::from(vec![Some(-128), Some(127), None])),
            Arc::new(Int16Array::from(vec![Some(-32768), Some(1), None])),
            Arc::new(Int32Array::from(vec![Some(i32::MIN), Some(1), None])),
            Arc::new(Int64Array::from(vec![Some(i64::MIN), Some(1), None])),
            Arc::new(Float32Array::from(vec![Some(1.0), Some(0.1), None])),
            Arc::new(Float64Array::from(vec![Some(-0.0), Some(f64::NAN), None])),
            Arc::new(decimal),
            Arc::new(StringArray::from(vec![Some("a, b"), Some("1  "), None])),
        ]);
        let lines = sink(&batch, &[("connector", "print")])
            .format(&batch, RowKind::Insert)
            .unwrap();
        assert_eq!(
            lines,
            [
                "+I[true, -128, -32768, -2147483648, -9223372036854775808, 1.0, -0.0, \
                 1.00E-8, a, b]",
                "+I[false, 127, 1, 1, 1, 0.1, NaN, 0E-10, 1  ]",
                "+I[null, null, null, null, null, null, null, null, null]",
            ]
        );
    }

    #[test]
    fn floats_at_the_bounds_of_the_printed_range() {
        let below_min_64 = f64::from_bits(1e-3_f64.to_bits() - 1);
        let below_end_64 = f64::from_bits(1e7_f64.to_bits() - 1);
        let doubles = batch(vec![Arc::new(Float64Array::from(vec![
            1e-3,
            -1e-3,
            below_end_64,
            -below_end_64,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ]))]);
        let lines = sink(&doubles, &[("connector", "print")])
            .format(&doubles, RowKind::Insert)
            .unwrap();
        assert_eq!(
            lines,
            [
                "+I[0.001]",
                "+I[-0.001]",
                "+I[9999999.999999998]",
                "+I[-9999999.999999998]",
                "+I[Infinity]",
                "+I[-Infinity]",
            ]
        );
        let below_min_32 = f32::from_bits(1e-3_f32.to_bits() - 1);
        let below_end_32 = f32::from_bits(1e7_f32.to_bits() - 1);
        let floats = batch(vec![Arc::new(Float32Array::from(vec![
            1e-3,
            -1e-3,
            below_end_32,
            -below_end_32,
            f32::NAN,
            -0.0,
        ]))]);
        let lines = sink(&floats, &[("connector", "print")])
            .format(&floats, RowKind::Insert)
            .unwrap();
        assert_eq!(
            lines,
            [
                "+I[0.001]",
                "+I[-0.001]",
                "+I[9999999.0]",
                "+I[-9999999.0]",
                "+I[NaN]",
                "+I[-0.0]",
            ]
        );
        let reason = "racewater prints FLOAT and DOUBLE values exactly as Flink does only for \
                      0, NaN, the infinities and absolute values from 0.001 up to below \
                      10000000 that do not lie exactly halfway between two shortest digit \
                      strings";
        // 8388608.0009765625 lies halfway between 8388608.000976562 and
        // 8388608.000976563; the error names its exact value.
        let tie = 8_388_608.0 + 2.0_f64.powi(-10);
        let doubles = [
            (below_min_64, "9.999999999999998e-4"),
            (-below_min_64, "-9.999999999999998e-4"),
            (1e7, "1e7"),
            (-1e7, "-1e7"),
            (tie, "8388608.0009765625"),
            (-tie, "-8388608.0009765625"),
        ];
        for (value, text) in doubles {
            let batch = batch(vec![Arc::new(Float64Array::from(vec![1.0, value]))]);
            let error = sink(&batch, &[("connector", "print")])
                .format(&batch, RowKind::Insert)
                .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotSupported);
            assert_eq!(
                error.message(),
                format!("printing the DOUBLE value {text} of the column 'c0': {reason}")
            );
        }
        let floats = [
            (below_min_32, "9.999999e-4"),
            (-below_min_32, "-9.999999e-4"),
            (1e7, "1e7"),
            (-1e7, "-1e7"),
            (f32::from_bits(0x48e7_03f4), "473119.625"),
        ];
        for (value, text) in floats {
            let batch = batch(vec![
                Arc::new(Int32Array::from(vec![1])),
                Arc::new(Float32Array::from(vec![value])),
            ]);
            let error = sink(&batch, &[("connector", "print")])
                .format(&batch, RowKind::Insert)
                .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotSupported);
            assert_eq!(
                error.message(),
                format!("printing the FLOAT value {text} of the column 'c1': {reason}")
            );
        }
    }

    #[test]
    fn row_kinds() {
        let batch = batch(vec![Arc::new(Int32Array::from(vec![1]))]);
        let sink = sink(&batch, &[("connector", "print")]);
        let kinds = [
            (RowKind::Insert, "+I[1]"),
            (RowKind::UpdateBefore, "-U[1]"),
            (RowKind::UpdateAfter, "+U[1]"),
            (RowKind::Delete, "-D[1]"),
        ];
        for (kind, line) in kinds {
            assert_eq!(sink.format(&batch, kind).unwrap(), [line]);
        }
    }

    #[test]
    fn print_identifier_and_standard_error() {
        let batch = batch(vec![Arc::new(Int32Array::from(vec![1]))]);
        let plain = sink(&batch, &[("connector", "print")]);
        assert_eq!(plain.output(), Output::Stdout);
        let named = sink(
            &batch,
            &[("connector", "print"), ("print-identifier", "out")],
        );
        assert_eq!(
            named.format(&batch, RowKind::Insert).unwrap(),
            ["out> +I[1]"]
        );
        let empty = sink(&batch, &[("connector", "print"), ("print-identifier", "")]);
        assert_eq!(empty.format(&batch, RowKind::Insert).unwrap(), ["+I[1]"]);
        for (text, output) in [
            ("true", Output::Stderr),
            ("TRUE", Output::Stderr),
            ("false", Output::Stdout),
            ("False", Output::Stdout),
        ] {
            let sink = sink(&batch, &[("connector", "print"), ("standard-error", text)]);
            assert_eq!(sink.output(), output);
            assert_eq!(sink.format(&batch, RowKind::Insert).unwrap(), ["+I[1]"]);
        }
    }

    #[test]
    fn an_empty_batch_gives_no_lines() {
        let batch = batch(vec![Arc::new(Int32Array::from(Vec::<i32>::new()))]);
        let sink = sink(&batch, &[("connector", "print")]);
        let lines = sink.format(&batch, RowKind::Insert).unwrap();
        assert_eq!(lines, Vec::<String>::new());
    }

    #[test]
    fn unsupported_options_are_rejected() {
        let not_supported = |message: &str| (ErrorKind::NotSupported, message.to_owned());
        assert_eq!(
            error(&[("connector", "print"), ("standard-error", "yes")]),
            not_supported("'standard-error' = 'yes': racewater supports 'true' or 'false'")
        );
        assert_eq!(
            error(&[("connector", "print"), ("sink.parallelism", "1")]),
            not_supported(
                "option 'sink.parallelism' of the print connector: racewater writes with \
                 parallelism 1"
            )
        );
        assert_eq!(
            error(&[("connector", "datagen")]),
            not_supported("connector 'datagen' where the 'print' connector was expected")
        );
        assert_eq!(
            error(&[("connector", "print"), ("print.identifier", "x")]),
            (
                ErrorKind::Invalid,
                "the print connector has no option 'print.identifier'".to_owned()
            )
        );
    }

    #[test]
    fn unsupported_types_are_rejected() {
        let schema = Schema::new(vec![Field::new("d", DataType::Date32, true)]);
        let error = PrintSink::new(&schema, &[("connector", "print")]).unwrap_err();
        assert_eq!(
            error.message(),
            "the column 'd' of Arrow type Date32 in a print table"
        );
    }

    #[test]
    fn a_batch_of_other_types_is_rejected() {
        let ints = batch(vec![Arc::new(Int32Array::from(vec![1]))]);
        let sink = sink(&ints, &[("connector", "print")]);
        let dates = batch(vec![Arc::new(Date32Array::from(vec![1]))]);
        let longs = batch(vec![Arc::new(Int64Array::from(vec![1]))]);
        let two = batch(vec![
            Arc::new(Int32Array::from(vec![1])),
            Arc::new(Int32Array::from(vec![1])),
        ]);
        for other in [dates, longs, two] {
            let error = sink.format(&other, RowKind::Insert).unwrap_err();
            assert_eq!(
                error.message(),
                "a batch whose column types differ from the print table's"
            );
        }
    }
}
