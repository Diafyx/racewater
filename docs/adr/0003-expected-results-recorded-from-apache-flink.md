# 3. Expected results are recorded from Apache Flink

- Status: accepted
- Date: 2026-12-08

## Context

[ADR 0001](0001-flink-sql-compatibility-contract.md) says racewater accepts a
query only if it gives the same result as Flink 2.3. A test of that needs to
know Flink's result for each test case.

We compared three ways to get it.

**A. Write the expected results by hand.**

- No Flink needed.
- People make mistakes in exactly the corners that matter: `NULL`s, decimal
  rounding, time zones, when a window fires. A wrong expected result makes a
  wrong behaviour look correct.

**B. Snapshot racewater's own output** and review it.

- Simple, and common in other projects.
- It tests that racewater does not change, not that it matches Flink. The
  first snapshot of a wrong behaviour makes it the expected one.

**C. Record the results by running real Flink** on the same SQL and inputs.

- The expected result is Flink's result, by definition.
- Recording needs Flink and a JVM, which racewater itself must not need.

## Decision

Option C.

- Each test case is a folder with the SQL, the input data and the expected
  output.
- The expected output is recorded by running Flink 2.3, from its official
  release, on the same SQL and inputs. The recording runs in GitHub Actions.
- The expected files are committed. Normal CI compares racewater's output
  with them and needs no JVM.
- A separate CI job records every case again from Flink and fails if a
  committed file differs, so the files cannot drift or be edited by hand.
- The comparison follows ADR 0001: a multiset of rows for append-only
  queries, and the final table plus the changelog kinds for updating queries.

## Consequences

- Adding a case means adding the SQL and the input, then recording. Nobody
  writes an expected result by hand.
- A pull request that adds or changes cases also commits the recorded files,
  and the review sees exactly what Flink produced.
- Moving to a newer Flink version records every case again in one pull
  request, and its diff shows every change in Flink's behaviour.
- The recorder is part of the compatibility harness of v0.2.0. Until then,
  v0.1.0 checks its few queries against results recorded the same way.
- The same cases and the Nexmark queries later feed the fuzzer and the
  benchmark, so one source of truth serves all three.
