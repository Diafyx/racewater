# 2. Apache Arrow and DataFusion, with our own streaming runtime

- Status: accepted, amended 2026-12-24
- Date: 2026-12-08

## Context

racewater needs a data format for rows in flight, a type system, expression
evaluation, and the operators of a streaming engine: windows, joins,
aggregations, watermarks, changelogs, state and checkpoints.

[Apache Arrow](https://arrow.apache.org/) is the standard columnar format, and
[Apache DataFusion](https://datafusion.apache.org/) is a query engine in Rust
built on it. Sail, Arroyo, Apache DataFusion Comet and Apache Auron all build
on DataFusion.

DataFusion's execution model is built for batch queries. It has no
watermarks, no changelog with update and delete kinds, no keyed state and no
checkpoints, and those are the core of a Flink SQL engine.

We compared three options.

**A. Build everything.** Our own data format, types, expressions and
operators.

- Full control over every behaviour.
- Years of work that others have already done well, before the first
  streaming feature.

**B. DataFusion for everything, including execution.** Run streaming queries
on DataFusion's operators and extend them.

- The least code at first.
- Streaming semantics would be bolted onto a batch model, and every
  DataFusion release could change the behaviour we depend on.

**C. Arrow and DataFusion as libraries, with our own streaming runtime.**
Arrow for data, DataFusion for types, expressions and kernels, and our own
operators, watermarks, changelog, state and checkpoints.

- Fast, tested building blocks for the work that is the same in batch and
  streaming.
- The streaming semantics, where Flink compatibility is decided, are ours.

## Decision

Option C.

- Rows move between operators as Arrow record batches. The changelog kind of
  each row is an extra column.
- Expressions, types and compute kernels come from DataFusion.
- The streaming runtime is our own: operators, watermarks, changelog, state,
  checkpoints and scheduling.
- The `functions` crate uses DataFusion's functions and casts where they
  behave exactly like Flink's, and has its own where they do not. Tests with
  results recorded from Flink decide which; see
  [ADR 0003](0003-expected-results-recorded-from-apache-flink.md).

## Consequences

- racewater's minimum supported Rust version follows DataFusion's.
- DataFusion releases often, with breaking changes. Upgrades are their own
  pull requests, and the compatibility tests show any change in behaviour.
- The streaming runtime is the largest part of the code we write and own.
- Behaviour that differs from Flink, such as `NULL` handling, casts, decimal
  rounding and string edge cases, is found by the compatibility tests and
  fixed in `functions`, never left to DataFusion's defaults.

## Amendment, 2026-12-24

- The operators of v0.1.0 (arithmetic, comparisons, `AND`, `OR`, `NOT`,
  `IS NULL`, `NULLIF` and `CAST`) are computed by racewater's own kernels on
  Arrow arrays, in the `functions` crate, not by DataFusion. Flink's rules
  differ from DataFusion's in too many places there: integers wrap around on
  overflow, DECIMAL results have Flink's precision and scale, round half up
  and are `NULL` on overflow, and casts follow Java.
- DataFusion is brought in where it behaves like Flink. The compatibility
  tests still decide which.
