# FLOAT and DOUBLE text

Flink's print sink writes FLOAT and DOUBLE values with Java's
`Float.toString` and `Double.toString`, and the Flink 2.3.1 image runs
Java 17. Java writes a value plainly when its absolute value is from `0.001`
up to below `10000000` (`0.001`, `9999999.5`), and in scientific notation
otherwise (`1.0E7`, `9.99E-4`). In scientific notation, Java 17's digits are
often not the shortest ones that read back as the same value, for example
`9.9999984E7` where the shortest digits give `9.999998E7`.

racewater writes the shortest digits, so it gives text only for the values
where that is known to match Java 17: 0.0, -0.0, NaN, Infinity, -Infinity,
and the plain range. One copy of this code, in `racewater-functions`
(`crates/functions/src/java.rs`), serves both the print sink and
`CAST(x AS STRING)` (and `CAST(x AS DECIMAL)`, which goes through the text).
For any other value the print sink and the cast return a "not supported
yet" error that names the value, and the job stops. racewater never gives
text that might differ from Flink's.

In the plain range, a value can lie exactly halfway between two shortest
digit strings that both read back as it. For example the FLOAT value
473119.625 lies halfway between `473119.62` and `473119.63`. Java 17 writes
`473119.62`, and Rust's shortest digits give `473119.63`; for some other
ties both pick the same string. So racewater stops the job with the "not
supported yet" error for these exact ties, FLOAT or DOUBLE, whatever Java
writes. A value that more than one shortest string reads back as, but that
is not halfway between two of them, is printed with the nearest one, as
Java does (`0.099999994`).

These files check that:

```text
compat/floats/
  values.txt  the values, as exact bits: `f` and 8 hex digits, or `d` and 16
  java17.txt  what Java 17 writes for each value, made by CI, never by hand
```

- The `java-floats` CI job runs `compat/flink/FloatText.java` on
  `values.txt` with the Java of the pinned Flink image, and fails if the
  output differs from `java17.txt`. It uploads the output as the `java17`
  artifact.
- The functions test (`crates/functions/tests/floats.rs`) writes every
  value with racewater's FLOAT and DOUBLE text code, the one the print sink
  and the cast use. A value Java writes in scientific notation must get no
  text. An exact tie in the plain range (the test finds them on its own,
  with whole-number arithmetic) must get no text either. Every other value
  must give exactly Java's text. So racewater never gives a text that
  differs from Java's, and refuses no plain value that is not a tie.

## Adding values

Add lines at the end of `values.txt`, never in the middle, so the old lines
keep their order. The `java-floats` job then fails, because `java17.txt` is
out of date: commit the `java17.txt` of its `java17` artifact.
Until then the functions test fails too, saying that `java17.txt` does not
list the values of `values.txt`. The test also checks how many FLOAT and
DOUBLE exact ties the plain range of `values.txt` holds (232 and 21 now):
if the new values hold ties, update those numbers in the test.
