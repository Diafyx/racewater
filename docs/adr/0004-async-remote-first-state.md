# 4. Async state API, designed for remote state

- Status: accepted
- Date: 2026-12-08

## Context

Flink SQL jobs keep state, such as aggregates, join inputs and deduplication
keys, often for months and often much larger than memory. Up to Flink 1.x,
the main copy of the state lived on each machine, in memory or in RocksDB on
local disk. Checkpoints copied it to remote storage, and recovery and
rescaling copied it back, which is slow when the state is large.

Flink 2.0 moved the main copy of the state to a remote file system such as
S3, with local disk as a cache. This is FLIP-423 and the ForSt state store,
described in
[Disaggregated State Management in Apache Flink 2.0](https://www.vldb.org/pvldb/vol18/p4846-mei.pdf)
(PVLDB, volume 18, 2025). A remote read is slow, so Flink also had to add an
async state API and an execution model in which an operator can wait for
state without blocking the thread.

Changing a state API from sync to async touches every operator that uses
state. We compared two options.

**A. Sync state API first.** Local state behind a simple API, and remote state
later.

- Simpler operators at first.
- Remote state later means rewriting every stateful operator, as Flink had to.

**B. Async state API from the start.** The API is async, and the first store
keeps state in memory.

- Every stateful operator is written once, for local and remote state alike.
- A small cost now: async code in operators, even while state is in memory.

## Decision

Option B.

- The keyed state API is async from the first stateful operator.
- State sits behind a trait. The first store keeps it in memory.
- The persistent store is chosen in v0.5.0, with remote storage as the main
  copy and local disk as a cache, as in Flink 2.0. The candidates are RocksDB
  and a pure Rust store that can use object storage.
- Checkpoints use aligned barriers, as in Flink.

## Consequences

- Stateful operators are async and must not hold locks or borrow state across
  an `await`.
- The in-memory store pays a small cost for an API it does not need, which
  the benchmarks will show.
- Checkpoints, recovery and rescaling can be built for remote state from the
  start, and the simulation tests of
  [ADR 0005](0005-simulation-ready-runtime.md) can inject slow and failing
  state reads.
- Moving to the persistent store in v0.5.0 changes the store, not the
  operators.
