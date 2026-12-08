# 1. Accept a query only if the result matches Flink

- Status: accepted
- Date: 2026-12-08

## Context

racewater runs existing Flink SQL jobs. Its users have jobs in production that
already give results they trust, so the only reason to move a job is that it
keeps giving the same results with less cost.

A Flink SQL engine will not support all of Flink SQL for a long time. Every
query it gets falls into one of three groups: supported and correct,
unsupported, or supported with a small difference, such as a cast that rounds
another way, a function that treats `NULL` differently, or a window that fires
at another time. The third group is the dangerous one, because nobody notices
it until the numbers are wrong downstream.

A stream also has no single "result". An append-only query produces rows. An
updating query produces a changelog of inserts, updates and deletes, and the
intermediate updates depend on timing, parallelism and mini-batch settings,
even between two runs of Flink itself.

We compared two options.

**A. Best effort.** Run every query racewater can parse and plan, and document
the known differences.

- More jobs run sooner.
- A user has to read the list of differences and check each job against it.
  Any difference not on the list is found in production.

**B. Accept or reject.** Run a query only if racewater gives the same result
as Flink. Reject anything else when the job is planned, before any data is
read.

- Fewer jobs run at first.
- A job that runs can be trusted, and a job that does not run says why.

## Decision

Option B.

1. If racewater accepts a query, it gives the same result Flink 2.3 gives.
2. If racewater cannot match Flink exactly, it rejects the query at planning
   time, with a message that names the unsupported part.

"The same result" means:

- For an append-only query: the same output rows, as a multiset. Order is
  ignored.
- For an updating query: the same final table after applying every change,
  and the same changelog kinds at the sink (`+I`, `-U`, `+U`, `-D`, and upsert
  or retract mode). The intermediate updates are not compared, because Flink
  does not fix them.

The reference is Flink 2.3. Moving to a newer Flink version is a deliberate
change with its own issue.

## Consequences

- The planner checks every feature, function, type and option of a query
  against what racewater supports, and rejects the query when one is missing.
  Anything not known to match is rejected.
- Error messages name the unsupported part and the place in the SQL.
- `racewater check` reports this for a whole job without running it, so teams
  can see what is supported before they try.
- A feature is supported only when tests show it matches Flink, with expected
  results from Flink itself; see
  [ADR 0003](0003-expected-results-recorded-from-apache-flink.md).
- Where DataFusion behaves differently from Flink, racewater has its own
  implementation; see
  [ADR 0002](0002-arrow-and-datafusion-with-own-streaming-runtime.md).
- Every pull request says whether it changes Flink compatibility.
- Features arrive more slowly than in an engine that accepts differences.
  This is the price of being trusted with production jobs.
