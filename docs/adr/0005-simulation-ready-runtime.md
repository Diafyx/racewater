# 5. A runtime ready for deterministic simulation

- Status: accepted
- Date: 2026-12-08

## Context

The hardest bugs in a stream engine are in exactly-once recovery: a crash at
one point in a checkpoint, a message lost while a worker restarts, a disk that
fills during a write. They depend on timing, so they rarely show up in tests
and almost never repeat.

Deterministic simulation testing runs the whole system in one thread, with
simulated time, randomness, network and disk. A seed fixes every choice, so a
run that finds a bug can be replayed exactly. The simulator can kill workers,
cut the network and fill disks at any point.
[madsim](https://github.com/madsim-rs/madsim) does this for Rust programs on
tokio, and RisingWave uses it.

This only works if the code never reaches the real clock, random number
generator, network or disk directly. Retrofitting that into a finished engine
means finding and changing every such call. We compared two options.

**A. Add simulation later**, when recovery is built.

- No extra rules now.
- Every direct call to time, randomness, network or disk written until then
  has to be found and changed.

**B. Simulation-ready from the start.** All of them go through one small
layer, from the first line of runtime code.

- A rule to follow in every crate.
- Simulation can be turned on when recovery is built, without a rewrite.

## Decision

Option B.

- Time, randomness, network and disk are reached only through one small
  layer in the runtime. No other code calls them directly.
- When the runtime crate is added, clippy's `disallowed_methods` and
  `disallowed_types` lints enforce this, with the direct calls listed in
  `clippy.toml`.
- The simulator is chosen when the simulation tests are built, in v0.5.0.
  madsim is the first candidate.

## Consequences

- Code that waits, reads the clock, picks a random value, opens a connection
  or touches a file uses the layer, and the lint fails the build if it does
  not.
- From v0.5.0, the simulation tests run recovery with injected crashes,
  network cuts and full disks, and a failing seed is committed as a
  regression test.
- Tests are deterministic, so they are not flaky by design.
- Dependencies that start their own threads or reach the network directly,
  such as some Kafka clients, need a wrapper or a simulated version. This
  weighs on the choice of the Kafka client in v0.5.0.
