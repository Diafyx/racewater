//! FLOAT and DOUBLE text against Java 17: for each value of
//! `compat/floats/values.txt`, the print sink writes exactly the text that
//! `compat/floats/java17.txt` says Java 17 writes, or refuses to print it.
//! It refuses exactly the values Java writes in scientific notation and the
//! values that lie exactly halfway between two shortest digit strings that
//! both read back as them. See `compat/floats/README.md`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use arrow_array::{ArrayRef, Float32Array, Float64Array, RecordBatch};
use arrow_schema::{DataType, Field, Schema};
use racewater_connectors::print::{PrintSink, RowKind};
use racewater_connectors::{Error, ErrorKind};

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compat/floats")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "cannot read {}: {e}. java17.txt comes from the `java17` artifact of the \
             java-floats CI job, see compat/floats/README.md",
            path.display()
        )
    })
}

/// The lines that are not comments or blank, split at spaces.
fn rows(text: &str) -> Vec<Vec<&str>> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split(' ').collect())
        .collect()
}

/// Whether the positive finite `value` (an f32 or f64, given as the f64
/// of the same value) lies exactly halfway between two strings with its
/// fewest significant digits that both read back as it.
///
/// This works another way than racewater: it finds the fewest digits by
/// rounding to 1 to 17 digits, then compares `2 * value` with
/// `(2 * low + 1) * 10^ten_power` as whole numbers, where
/// `low * 10^ten_power` is the nearest string or the one below it.
fn is_tie(value: f64, reads_back: impl Fn(&str) -> bool) -> bool {
    let nearest = (0..17)
        .map(|precision| format!("{value:.precision$e}"))
        .find(|text| reads_back(text))
        .unwrap_or_default();
    let (mantissa, exponent) = nearest.split_once('e').unwrap_or_default();
    let fraction_len = mantissa.len().saturating_sub(2);
    let digits: u128 = mantissa.replace('.', "").parse().unwrap_or_default();
    let ten_power = exponent.parse::<i32>().unwrap_or_default()
        - i32::try_from(fraction_len).unwrap_or_default();
    // value = whole * 2^two_power.
    let bits = value.to_bits();
    let field = i32::try_from(bits >> 52).unwrap_or_default();
    let fraction = u128::from(bits & ((1 << 52) - 1));
    let (whole, two_power) = if field == 0 {
        (fraction, -1074)
    } else {
        (fraction | 1 << 52, field - 1075)
    };
    // Both sides times 2^two_shift * 10^ten_shift, so that no power is
    // negative. They fit in u128 in the plain range; a value too large or
    // too small for that counts as no tie, and Java writes it with an `E`.
    let two_shift = (-(two_power + 1)).max(0);
    let ten_shift = (-ten_power).max(0);
    let power_of_two = |n: i32| u32::try_from(n).ok().and_then(|n| 1_u128.checked_shl(n));
    let power_of_ten = |n: i32| 10_u128.checked_pow(n.unsigned_abs());
    let twice = power_of_two(two_power + 1 + two_shift)
        .zip(power_of_ten(ten_shift))
        .and_then(|(a, b)| whole.checked_mul(a)?.checked_mul(b));
    [digits.saturating_sub(1), digits].iter().any(|&low| {
        let midpoint = power_of_ten(ten_power + ten_shift)
            .zip(power_of_two(two_shift))
            .and_then(|(a, b)| (2 * low + 1).checked_mul(a)?.checked_mul(b));
        twice.is_some()
            && twice == midpoint
            && reads_back(&format!("{low}e{ten_power}"))
            && reads_back(&format!("{}e{ten_power}", low + 1))
    })
}

/// A print sink for one column of `data_type`.
struct Printer {
    schema: Arc<Schema>,
    sink: PrintSink,
}

impl Printer {
    fn new(data_type: DataType) -> Self {
        let schema = Arc::new(Schema::new(vec![Field::new("x", data_type, false)]));
        let sink =
            PrintSink::new(&schema, &[("connector", "print")]).unwrap_or_else(|e| panic!("{e}"));
        Self { schema, sink }
    }

    /// The printed value, or the error.
    fn print(&self, column: ArrayRef) -> Result<String, Error> {
        let batch = RecordBatch::try_new(Arc::clone(&self.schema), vec![column])
            .unwrap_or_else(|e| panic!("{e}"));
        let lines = self.sink.format(&batch, RowKind::Insert)?;
        Ok(lines[0]["+I[".len()..lines[0].len() - 1].to_owned())
    }
}

#[test]
fn float_text_matches_java_17_or_is_refused() {
    let values = read("values.txt");
    let keys: Vec<(&str, &str)> = rows(&values)
        .into_iter()
        .map(|row| {
            assert_eq!(row.len(), 2, "values.txt: {row:?}");
            (row[0], row[1])
        })
        .collect();
    assert!(
        keys.len() > 1000,
        "values.txt has only {} values",
        keys.len()
    );

    let java = read("java17.txt");
    let java = rows(&java);
    let java_keys: Vec<(&str, &str)> = java.iter().map(|row| (row[0], row[1])).collect();
    assert!(
        java_keys == keys,
        "java17.txt does not list the values of values.txt in order, so it is out of date \
         (values were added to values.txt): commit the java17.txt of the java17 artifact \
         of the java-floats CI job, see compat/floats/README.md"
    );

    let floats = Printer::new(DataType::Float32);
    let doubles = Printer::new(DataType::Float64);
    let mut printed = 0;
    let mut float_ties = 0;
    let mut double_ties = 0;
    let mut problems = Vec::new();
    for row in &java {
        assert_eq!(row.len(), 3, "java17.txt: {row:?}");
        let (kind, hex, java_text) = (row[0], row[1], row[2]);
        let (ours, tie) = match kind {
            "f" => {
                let value = f32::from_bits(
                    u32::from_str_radix(hex, 16).unwrap_or_else(|e| panic!("{hex}: {e}")),
                );
                let abs = value.abs();
                // 0, NaN and the infinities each have one text.
                let tie = abs.is_finite()
                    && abs != 0.0
                    && is_tie(f64::from(abs), |text| text.parse::<f32>() == Ok(abs));
                (floats.print(Arc::new(Float32Array::from(vec![value]))), tie)
            }
            "d" => {
                let value = f64::from_bits(
                    u64::from_str_radix(hex, 16).unwrap_or_else(|e| panic!("{hex}: {e}")),
                );
                let abs = value.abs();
                let tie = abs.is_finite()
                    && abs != 0.0
                    && is_tie(abs, |text| text.parse::<f64>() == Ok(abs));
                (
                    doubles.print(Arc::new(Float64Array::from(vec![value]))),
                    tie,
                )
            }
            other => panic!("unknown kind {other:?} in java17.txt"),
        };
        // racewater prints exactly Java's text for a value Java writes
        // plainly that is no exact tie. It refuses the values Java writes in
        // scientific notation (with an `E`) and the exact ties in the plain
        // range, whatever Java writes for them, and no other value.
        let scientific = java_text.contains('E');
        match ours {
            Ok(text) if text == java_text && !scientific && !tie => printed += 1,
            Err(error) if scientific && error.kind() == ErrorKind::NotSupported => {}
            Err(error) if tie && error.kind() == ErrorKind::NotSupported => match kind {
                "f" => float_ties += 1,
                _ => double_ties += 1,
            },
            Ok(text) => problems.push(format!("{kind} {hex}: Java {java_text}, racewater {text}")),
            Err(error) => {
                problems.push(format!("{kind} {hex}: Java {java_text}, racewater {error}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} values differ from Java 17:\n{}",
        problems.len(),
        problems.join("\n")
    );
    assert!(printed > 1000, "only {printed} values are printed");
    // Counted with exact arithmetic for the current values.txt. FLOAT:
    // Java and Rust pick the same string for 120 of the ties and another
    // one for 112. DOUBLE: the 21 ties added on purpose at the end of
    // values.txt, the only ones in it.
    assert_eq!(
        float_ties, 232,
        "the number of FLOAT ties in the plain range changed: if values.txt got new \
         values, count the FLOAT ties among them and update 232 here"
    );
    assert_eq!(
        double_ties, 21,
        "the number of DOUBLE ties in the plain range changed: if values.txt got new \
         values, count the DOUBLE ties among them and update 21 here"
    );
}
