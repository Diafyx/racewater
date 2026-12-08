# 6. Quality bars

- Status: accepted
- Date: 2026-12-08

## Context

racewater asks teams to move production jobs onto it. That needs more
evidence than an ordinary project gives: every change must be tested,
reviewed and reproducible, and the bars must be checked by tools, not by
memory. Bars set at the start cost little. Raising them later means fixing
everything written below them.

## Decision

Every change passes these bars. CI checks each one, and `cargo xtask` runs
the same checks locally; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

| Area | Bar |
| --- | --- |
| Lints | rustfmt; clippy with the `pedantic` group, and with `-D warnings` in CI; rustdoc with `-D warnings`; `unsafe_code = "forbid"` in the whole workspace |
| Tests | cargo-nextest with the pinned toolchain on every pull request on Linux (x86_64 and ARM) and Windows, and on Linux with the minimum supported Rust version. macOS runs on every push to `main`, on pull requests with the `ci:full` label, and nightly. No automatic retries |
| Coverage | At least 95% line coverage of the product crates, and 100% of the lines a pull request changes |
| Supply chain | cargo-deny (licenses, advisories, banned crates, sources); GitHub Actions pinned to commit SHAs; zizmor on the workflows |
| Docs | markdownlint, typos, and a link check on every pull request |
| Process | Every change is a pull request from an issue, with signed commits, a fixed template and a checked title, branch and labels |

These are added by the milestone that first needs them:

| From | Bar |
| --- | --- |
| v0.1.0 | cargo-fuzz targets for the parser, run nightly; cargo-semver-checks on every pull request |
| v0.2.0 | Mutation testing, run nightly: at least 90% of mutants killed in `sql`, `planner` and `functions` |
| v0.3.0 | Query fuzzing against Flink |
| v0.5.0 | Simulation and crash tests for recovery |

macOS runs less often because GitHub's macOS machines are scarce: a pull
request should not wait for one. Linux on ARM keeps the ARM coverage on every
pull request, which matters for concurrent code, since ARM reorders memory
operations more freely than x86_64. Until the bootstrap issue that moves CI to
this setup is done, pull requests also run on macOS.

Lifting `unsafe_code = "forbid"` for a crate needs an ADR that says why and
how the unsafe code is tested.

## Consequences

- A pull request that lowers coverage, adds a warning or skips a check fails
  CI, and the maintainer does not merge it.
- A flaky test is a bug: it gets an issue with the `flaky` label and is
  quarantined until fixed, never retried until it passes.
- Pull requests take longer to write. The time comes back as fewer bugs in
  the parts that are hardest to debug.
- Benchmark results are published only with the hardware, the configuration
  and the scripts, so anyone can repeat them.
- A bar changes only through a new ADR that replaces this one.
