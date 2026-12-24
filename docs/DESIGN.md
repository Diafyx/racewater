# racewater design

This is the overview of how racewater is built and in which order. Each core
decision has an architecture decision record (ADR) in [docs/adr](adr/) with
the options we compared and why we chose one. A change to a decision starts
with a new ADR.

| ADR | Decision |
| --- | --- |
| [0001](adr/0001-flink-sql-compatibility-contract.md) | Accept a query only if racewater gives the same result as Flink 2.3, otherwise reject it at planning time |
| [0002](adr/0002-arrow-and-datafusion-with-own-streaming-runtime.md) | Apache Arrow and DataFusion for data and expressions, with our own streaming runtime |
| [0003](adr/0003-expected-results-recorded-from-apache-flink.md) | Expected test results are recorded from real Flink and committed |
| [0004](adr/0004-async-remote-first-state.md) | The state API is async, and state is designed to live in remote storage |
| [0005](adr/0005-simulation-ready-runtime.md) | Time, randomness, network and disk go through one layer, so the engine can run in a deterministic simulator |
| [0006](adr/0006-quality-bars.md) | The quality bars every change must pass |
| [0007](adr/0007-flink-dialect-on-sqlparser-rs.md) | Parse Flink SQL with a Flink dialect on sqlparser-rs, adding what is missing upstream, and convert to our own syntax tree |

## 1. Goal

Run existing Flink SQL jobs on a single Rust binary: the same SQL, the same
table options and the same results, with no JVM.

## 2. Why

- [Sail](https://github.com/lakehq/sail) showed the model works for Apache
  Spark: keep the user's code and replace the engine under it.
- We know of no engine that does this for Flink SQL. Today a team can either:
  - speed up parts of a job from inside Flink, with accelerators such as
    [StreamFusion](https://github.com/datafusion-contrib/StreamFusion),
    [Iron Vector](https://irontools.dev/product/iron-vector/) or the Flink
    support in [Apache Gluten](https://github.com/apache/gluten), while Flink
    and the JVM still run the job, or
  - rewrite the job for an engine with its own SQL, such as
    [Arroyo](https://github.com/ArroyoSystems/arroyo) or
    [RisingWave](https://github.com/risingwavelabs/risingwave).
- Flink SQL jobs run for months and keep a lot of state. On the JVM that costs
  memory overhead, garbage collection pauses, slow starts and tuning work.

## 3. The compatibility contract

Every design choice follows one rule
([ADR 0001](adr/0001-flink-sql-compatibility-contract.md)):

1. **If racewater accepts a query, it gives the same result Flink 2.3 gives.**
2. **If it cannot match Flink exactly, it rejects the query at planning
   time**, with a message that names the unsupported part. It never runs the
   query and quietly gives a different answer.

"The same result" needs a precise meaning, because a stream is not a plain
table:

| Query type | What must match Flink |
| --- | --- |
| Append-only (filters, projections, window aggregates) | The output rows, as a multiset (order ignored) |
| Updating (unbounded `GROUP BY`, regular joins) | The final table after applying every change, and the changelog kinds the sink receives (see 5.3) |

We do not require the same stream of intermediate updates, because Flink does
not promise that either: intermediate updates depend on timing, parallelism
and mini-batch settings, and two Flink runs can differ there too.

racewater targets **Flink 2.3** (2.3.0 was released in June 2026). We pin one
Flink version and move to the next on purpose, never by accident.

## 4. Scope

### On the path to 1.0

- Flink SQL statements: `CREATE TABLE ... WITH (...)`, `INSERT INTO ...
  SELECT`, `CREATE VIEW`, `SET`, `EXECUTE STATEMENT SET`.
- Event time: `WATERMARK FOR` clauses, computed columns, `PROCTIME()`.
- Window table-valued functions: `TUMBLE`, `HOP`, `CUMULATE` and `SESSION`,
  with window aggregation, window Top-N and window joins.
- Unbounded aggregation, regular joins, interval joins, temporal joins, Top-N
  and deduplication.
- Connectors: Flink's built-in ones first (`datagen`, `print`, `blackhole`,
  `filesystem`), then `kafka` and `upsert-kafka`.
- Formats: `csv` and `json`, then `avro` and `debezium-json`.
- Exactly-once checkpoints and recovery.
- Flink's SQL Gateway REST API, so existing tools can talk to racewater.

### Not planned

- The DataStream API and Java user-defined functions. They are JVM code and
  cannot run as they are.
- Reading Flink savepoints to move a running job's state. Maybe much later.
- A separate batch mode. Bounded inputs run in streaming mode.

## 5. Architecture

```text
 SQL text
    |
 [sql]        parse the Flink dialect -> syntax tree, catalog of tables and views
    |
 [planner]    syntax tree -> logical plan -> streaming physical plan
    |         checks every feature against the compatibility contract
    |
 [runtime]    operators, watermarks, changelog, scheduling (tokio)
    |   \
 [state]  [connectors]   keyed state and checkpoints | sources and sinks
    |
 [functions]  Flink-exact built-in functions and casts
```

### 5.1 Data and expressions

[ADR 0002](adr/0002-arrow-and-datafusion-with-own-streaming-runtime.md).

- Rows move in Apache Arrow record batches: columnar, fast, and without copies
  between operators.
- Apache DataFusion provides types, expression evaluation and fast kernels.
  Sail, Arroyo, Apache DataFusion Comet and Apache Auron all build on it.
- DataFusion's execution model is for batch queries. Streaming needs
  watermarks, changelogs, state and checkpoints, so the streaming runtime is
  our own.
- DataFusion's functions do not always behave like Flink's (nulls, casts,
  decimals, string edge cases). For the v0.1.0 operators (arithmetic,
  comparisons, logic and `CAST`) Flink's rules differ in many places:
  integers wrap around on overflow, DECIMAL results round half up and are
  `NULL` on overflow, and casts follow Java. So the `functions` crate
  computes them with its own kernels on Arrow arrays. DataFusion's functions
  can come in later where they behave the same; the compatibility tests
  decide which.

### 5.2 Parser

[ADR 0007](adr/0007-flink-dialect-on-sqlparser-rs.md).

- Start from [sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs),
  the parser DataFusion uses, with a Flink dialect.
- Flink syntax we must handle: `WATERMARK FOR`, `METADATA` columns, `WITH`
  options, window table-valued functions, `FOR SYSTEM_TIME AS OF` and
  `/*+ OPTIONS(...) */` hints.
- Send changes to sqlparser-rs where they fit, and keep a thin fork only if
  we must.
- [compat/syntax/COVERAGE.md](../compat/syntax/COVERAGE.md) shows how much
  of this sqlparser-rs parses today. The probe that writes it runs in CI.
- The special syntax of Flink's built-in functions has its own nodes in the
  syntax tree, each with its span: `CASE`, `[NOT] LIKE` and
  `[NOT] SIMILAR TO` with `ESCAPE`, `[NOT] IN (list)`,
  `[NOT] BETWEEN [ASYMMETRIC | SYMMETRIC]`, `IS [NOT] DISTINCT FROM`,
  `IS [NOT] TRUE`/`FALSE`/`UNKNOWN`, `TRIM`, `POSITION(a IN b)`,
  `SUBSTRING`, `OVERLAY`, `TRY_CAST` and `||`. Where sqlparser-rs reads less than
  Calcite (`TRIM(BOTH FROM s)`, `BETWEEN SYMMETRIC`), the Flink dialect
  reads it itself. A function family then needs no parser change.

### 5.3 Changelog

Flink tags each row with a kind: `+I` (insert), `-U` (update before), `+U`
(update after) and `-D` (delete). racewater does the same, with the kind as an
extra column of each Arrow batch. The kinds decide what a sink receives, so
they must match Flink exactly, including when Flink uses upsert mode (no `-U`)
and when it uses retract mode.

### 5.4 Time and watermarks

- The same watermark rules as Flink: an operator's watermark is the minimum
  over its inputs, and idle sources follow `table.exec.source.idle-timeout`.
- At the end of a bounded input, racewater emits a final watermark at the
  largest possible time, as Flink does, so every window fires. This also makes
  tests deterministic.

### 5.5 State and checkpoints

[ADR 0004](adr/0004-async-remote-first-state.md).

- **State is designed to live in remote storage, as in Flink 2.0.** Flink 2.0
  keeps its main copy of state in a remote file system such as S3, with local
  disk as a cache. This is FLIP-423 and the ForSt store, described in
  [Disaggregated State Management in Apache Flink 2.0](https://www.vldb.org/pvldb/vol18/p4846-mei.pdf)
  (PVLDB, volume 18, 2025). It makes checkpoints, recovery and rescaling much
  faster.
- **The state API is async from the start.** Remote reads are slow, so an
  operator must be able to wait for state without blocking the thread.
- Keyed state sits behind a trait. The first version keeps it in memory. The
  persistent store is chosen in v0.5.0.
- Checkpoints use aligned barriers, the snapshot algorithm Flink uses, and are
  written to local disk or object storage.
- Exactly-once sinks use two-phase commit, the idea behind Flink's
  transactional Kafka sink.

### 5.6 Execution

[ADR 0005](adr/0005-simulation-ready-runtime.md).

- Up to v0.5.0, racewater runs in one process, with operators as async tasks
  on tokio.
- Parallelism and key-based shuffles are part of the operator interfaces from
  the start, so they can be turned on later without a rewrite.
- v0.6.0 adds a distributed mode with a coordinator and workers.
- **Ready for simulation testing.** Time, randomness, network and disk all go
  through one small layer and are never called directly. The whole engine can
  then run under a deterministic simulator such as
  [madsim](https://github.com/madsim-rs/madsim), which RisingWave uses. A
  simulation run can kill workers, cut the network and fill disks, and replays
  exactly from its seed when it finds a bug.

### 5.7 The `check` command comes first

- `racewater check job.sql` reads a real Flink SQL job and reports, statement
  by statement, what racewater supports, what it rejects and why.
- It is useful from v0.1.0, long before the engine runs everything, and
  teams can try it on their real jobs with no risk.
- It shows which missing features matter most to users, so we build in the
  right order.
- `EXPLAIN` gives the same reasons for a single query.

## 6. How compatibility is proven

[ADR 0003](adr/0003-expected-results-recorded-from-apache-flink.md).

- Each test case is a folder with the SQL, the input data and the expected
  output.
- **The expected output is recorded by running real Flink 2.3** on the same
  SQL and inputs, in GitHub Actions.
- The expected files are committed. Normal CI compares racewater's output with
  them and needs no JVM.
- A separate CI job records them again from Flink, so they cannot drift or be
  edited by hand.
- The comparison follows the contract in section 3.
- A public compatibility page lists every Flink SQL feature as supported and
  tested, rejected with a clear error, or planned.
- [Nexmark](https://github.com/nexmark/nexmark), the standard streaming
  benchmark, has Flink SQL versions of its queries under the Apache-2.0
  license. We use them twice: as compatibility cases and as the benchmark
  against Flink on the same hardware.
- **Query fuzzing** (from v0.3.0): a generator writes random valid Flink SQL
  queries, both engines run them, and any difference is a bug.
- **Recovery tests** (from v0.5.0): the same job runs with crashes at random
  points, and its output must equal that of a run without crashes. This is
  how exactly-once is proven rather than claimed.

## 7. Workspace layout

The planned crates. Each one is added by the milestone that needs it.

```text
crates/
  sql/          Flink dialect parser, DDL, catalog
  planner/      logical and physical plans, compatibility checks
  plan/         the physical plan shared by the planner and the runtime
  runtime/      operators, watermarks, changelog, scheduler
  state/        state backends, checkpoints
  connectors/   datagen, print, blackhole, filesystem, kafka
  functions/    Flink-exact built-in functions and casts
  cli/          the binary: run a .sql file, later the REST gateway
compat/         compatibility test cases and the recorder
docs/           design, decisions, compatibility page
```

## 8. Milestones

| Milestone | Goal | Done when |
| --- | --- | --- |
| v0.1.0 | Foundations | `racewater run job.sql` runs `datagen`, filter, project and `print`, and the output matches Flink. A first `racewater check` |
| v0.2.0 | Compatibility harness | The recorder and the comparison run in CI, with the first 20 cases passing |
| v0.3.0 | Event time | Watermarks, the filesystem source, and `TUMBLE`, `HOP` and `CUMULATE` aggregates match Flink. The first Nexmark queries pass. The fuzzer runs |
| v0.4.0 | Changelog | Unbounded `GROUP BY`, regular joins, Top-N, deduplication, upsert and retract sinks |
| v0.5.0 | Fault tolerance | Remote-first state, checkpoints, recovery, exactly-once Kafka. Simulation and crash tests pass |
| v0.6.0 | Scale out | Parallelism, shuffles, a cluster of several machines |
| v0.7.0 | Drop-in surface | The SQL Gateway REST API, Flink configuration keys, Avro, Debezium |
| v1.0.0 | Public release | Real Flink SQL jobs run unchanged, and benchmarks are published with their full method |

Every benchmark result is published with the hardware, the configuration and
the scripts, so anyone can repeat it.

## 9. Open decisions

- **Persistent state store**, decided in v0.5.0: RocksDB (proven, a C++
  dependency) or a pure Rust store that can use object storage.
- **Kafka client**, decided in v0.5.0: `rdkafka`, which wraps the mature C
  library librdkafka, or a pure Rust client.
