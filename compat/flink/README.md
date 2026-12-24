# Apache Flink in CI

racewater checks its compatibility work against real Apache Flink. This
folder holds the Flink setup that CI uses.

- `compose.yaml` pins the Flink image by digest, now `flink:2.3.1`, and
  describes a session cluster with one JobManager and one TaskManager with one
  task slot. Every Flink check in CI uses this image. Changing it means
  recording every expected file again.
- `ParseSamples.java` parses SQL files with Flink's own SQL parser.
- `FloatText.java` prints Java's text for the FLOAT and DOUBLE values in
  `compat/floats/values.txt`, using only the JDK. The `java-floats` CI job
  runs it with the Java of the pinned Flink image. See
  `compat/floats/README.md`.
- `CaseMappingResults.java` prints what Java's `String.toUpperCase()` and
  `toLowerCase()` give for every Unicode code point, which Flink's `UPPER`
  and `LOWER` use outside ASCII. The `java-strings` CI job runs it with the
  Java of the pinned image. See `crates/functions/src/string/case.rs`.
- `MathResults.java` prints what Java's Math gives for Flink's floating
  point math functions. See `compat/math/README.md`.
- `record.sh` runs the cases in `compat/cases/` on the cluster and writes
  their expected results, and `init.sql` holds the SQL client settings it
  uses. See `compat/cases/README.md`.

## The syntax check

The `flink-syntax` CI job proves that every sample in `compat/syntax/` is
valid Flink SQL. It runs when a pull request changes `compat/syntax/`,
`compat/cases/` or this folder, and in every full CI run. It also checks that
the helper rejects text that is not SQL.

The job copies `/opt/flink` out of the pinned image and runs
`ParseSamples.java` with the runner's Java 17 and Flink's jars on the class
path. For each file, it does what Flink's `ParserImpl.parse` does for the
default SQL dialect: it tries Flink's extended parser (for statements such as
`SET key = value`), and then the Calcite parser with Flink's settings. The
file must hold exactly one statement. It stops there, before Flink looks up
tables, so the samples can use tables that do not exist.

To run it yourself with Docker and a JDK 17 or later, from the repository
root:

```sh
image=$(docker compose --file compat/flink/compose.yaml config --images)
container=$(docker create "$image")
mkdir -p target/flink
docker cp "$container:/opt/flink/." target/flink
docker rm "$container"
java -cp "$(echo target/flink/opt/flink-table-planner_*.jar):target/flink/lib/*" \
  compat/flink/ParseSamples.java compat/syntax/*.sql
```
