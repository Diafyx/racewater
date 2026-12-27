# Compatibility cases

Each folder here is one test case: a Flink SQL job and the rows that Apache
Flink produced for it. racewater must produce the same rows (ADR 0003).

```text
compat/cases/<name>/
  job.sql       the job: CREATE TABLE statements and one INSERT
  expected.txt  what Flink printed, written by the recorder
  plan.txt      racewater's plan of the job, or its errors
```

## job.sql

- The sources are bounded, so the job ends. A `datagen` source is bounded
  when it has a `sequence` field: it stops when the first sequence ends.
- The job has exactly one `INSERT`, into a `print` sink, and prints at least
  one row.
- Each job runs with parallelism 1, so the print sink adds no task prefix
  and the rows come out in a fixed order.
- A comment at the top says what the case checks.

## expected.txt

Never edit this file by hand. It starts with three comment lines: a note,
the Flink version (`# flink:`) and the image with its digest (`# image:`).
Then come the rows, as the print sink wrote them, for example
`+I[1, abc, null]`.

## plan.txt

The planner's output for the job: the text of its plan, or, when racewater
does not support the job yet, each error as `racewater check` shows it. The
planner's compat test (`crates/planner/tests/compat.rs`) checks it. It also
writes the output of every case, and CI uploads those files as the
`planner-plans` artifact when a test fails. For a new case, or a change that
plans a case otherwise, check the files and commit them with the change.

## Comparing

`compat/compare` is the tool crate that checks racewater's rows against an
`expected.txt`. It reads the file strictly: the three header lines must be
exactly what the recorder writes, and every later line must be a print row.
It compares the rows of an append-only query as a multiset, as DESIGN
section 3 asks: the order is ignored, a repeated row must appear as often on
both sides, and rows are compared as text, spaces included. On a difference
it lists the missing rows (printed by Flink, not by racewater) and the extra
rows (printed by racewater, not by Flink), each with a count. Updating
queries are not compared yet, so it refuses expected rows that are not
inserts (`+I`).

## Recording

`compat/flink/record.sh` runs every case on the Flink session cluster of
`compat/flink/compose.yaml` and writes each `expected.txt`. It needs Docker
with Compose, curl and jq. For each case it:

1. runs `job.sql` with the SQL client, after `compat/flink/init.sql`, which
   makes the client wait for the job to finish
2. checks that the case started exactly one job and that the job finished
3. copies the rows that the print sink wrote to the TaskManager's standard
   output

In CI:

- The `flink-cases` job runs the recorder on pull requests that change
  `compat/cases/` or `compat/flink/`, and in full runs. It fails if a case
  does not run in Flink, and uploads the files it wrote as the
  `flink-expected` artifact. It does not compare them with the committed
  files.
- The Flink recorder workflow commits the files. Run it by hand on `main`
  with the number of an open issue. It opens a pull request with the new
  expected files, on branch `test/<issue>-flink-expected`, that closes that
  issue.

To add a case, add its folder with `job.sql` in a pull request. Once that is
merged, open an issue and run the recorder for it.
