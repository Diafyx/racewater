# racewater

[![CI](https://github.com/Diafyx/racewater/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Diafyx/racewater/actions/workflows/ci.yml?query=branch%3Amain)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/Diafyx/racewater/badge)](https://scorecard.dev/viewer/?uri=github.com/Diafyx/racewater)

racewater is a stream processing engine written in Rust that aims to run
existing [Apache Flink](https://flink.apache.org/) SQL jobs unchanged. You give
it the same SQL file you give Flink, with the same tables, connectors and
settings, and it runs the job without a JVM.

> [!WARNING]
> racewater is at a very early stage. No job runs yet, and there is no
> release. The first milestone is being built. Do not use it for real work.

## The compatibility promise

racewater targets Flink 2.3 SQL. For every query it gets, it does one of two
things:

- **Accept** it, and produce the same results Flink would produce.
- **Reject** it when the job is planned, before any data is read, and say
  which part it does not support.

It never runs a query in a way that could give a different answer. The
expected results come from running the same queries on real Flink, so the
promise is tested, not assumed.

## Usage

There is no release yet, so build racewater from the repository with
`cargo build --release`. The binary is `target/release/racewater`.

`racewater check` reads a Flink SQL file and reports, statement by statement,
whether racewater can read it:

```sh
racewater check job.sql
```

```text
job.sql:1:1: ok: CREATE TABLE
job.sql:7:14: not supported yet: the type TIMESTAMP(3)
job.sql:12:1: ok: INSERT
job.sql: 3 statements, 2 read, 1 not supported yet
```

Each line starts with the file, line and column of the statement, or of the
part racewater does not support yet. The report goes to standard output and
errors go to standard error. The exit status is:

| Status | Meaning |
| --- | --- |
| 0 | racewater read every statement |
| 1 | Some statements are not supported yet |
| 2 | The arguments are wrong, or the file cannot be read |

`check` only parses the SQL for now. Later versions also report what the
planner rejects. `racewater --help` lists the commands.

## Where it fits

[Sail](https://github.com/lakehq/sail) showed that a Rust engine can run
existing Apache Spark code: you point the Spark client at Sail instead of
Spark, and the code stays the same. We know of no engine that does this for
Flink SQL:

- Native accelerators such as
  [StreamFusion](https://github.com/datafusion-contrib/StreamFusion),
  [Iron Vector](https://irontools.dev/product/iron-vector/) and the Flink
  support in [Apache Gluten](https://github.com/apache/gluten) speed up parts
  of a job inside a Flink cluster. You still run Flink and the JVM.
- Rust stream engines such as
  [Arroyo](https://github.com/ArroyoSystems/arroyo) and
  [RisingWave](https://github.com/risingwavelabs/risingwave) have their own SQL.
  Moving a Flink job to them means changing its SQL.

racewater is meant to replace the Flink cluster itself, for the SQL it
supports, without changing the jobs.

## Roadmap

| Milestone | Goal |
| --- | --- |
| v0.1.0 | Run `datagen`, filter, project and `print` with results that match Flink, and a first `check` command that says whether a job is supported |
| v0.2.0 | Record expected results from real Flink in CI and compare them automatically |
| v0.3.0 | Event time: watermarks and window aggregates |
| v0.4.0 | Changelogs: unbounded `GROUP BY`, joins, Top-N, deduplication, upsert sinks |
| v0.5.0 | Fault tolerance: state, checkpoints, recovery, exactly-once Kafka |
| v0.6.0 | Scale out across many cores and machines |
| v0.7.0 | Drop-in surface: the SQL Gateway REST API, Flink configuration keys, Avro and Debezium formats |
| v1.0.0 | Real Flink SQL jobs run unchanged, and benchmarks are published with everything needed to repeat them |

Progress is tracked in the
[milestones](https://github.com/Diafyx/racewater/milestones). The design and
the decisions behind it are in [docs/DESIGN.md](docs/DESIGN.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for how work flows through the
repository. Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md). Ask questions in
[Discussions](https://github.com/Diafyx/racewater/discussions).

## Security

Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## License

racewater is licensed under the [Apache License, Version 2.0](LICENSE).
Copyright The racewater Authors; see [NOTICE](NOTICE).

Apache, Apache Flink, Flink, Apache Spark, Spark and Apache Gluten are either
registered trademarks or trademarks of The Apache Software Foundation in the
United States and/or other countries. No endorsement by The Apache Software
Foundation is implied by the use of these marks. racewater is not an Apache
project. Other names are trademarks of their owners.
