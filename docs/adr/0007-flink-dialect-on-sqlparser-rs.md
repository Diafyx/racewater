# 7. A Flink dialect on sqlparser-rs, with our own syntax tree

- Status: accepted
- Date: 2026-12-08

## Context

racewater must parse Flink SQL exactly: every statement Flink accepts, and
nothing it rejects. [sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs)
is the SQL parser that Apache DataFusion uses. It has 16 dialects, but none
for Flink.

Before choosing, we measured it. `compat/syntax` holds 25 Flink 2.3
statements, each following a page of the Flink docs. `compat/syntax-probe`
parses each one with every sqlparser-rs dialect and records whether it
*round-trips*: the parsed statements, printed back, give the same tokens as
the input, so no part was lost. The living result is in
[compat/syntax/COVERAGE.md](../../compat/syntax/COVERAGE.md). With
sqlparser-rs 0.64.0 it was:

| Dialect | Parses | Round-trips |
| --- | --- | --- |
| generic, the best | 12 of 25 | 11 of 25 |
| any dialect | 13 of 25 | 11 of 25 |

What round-trips with the generic dialect: `PRIMARY KEY ... NOT ENFORCED`,
`PARTITIONED BY` with `WITH` options, interval joins, Top-N, deduplication,
`MATCH_RECOGNIZE`, `SET`, `CREATE TEMPORARY VIEW`, `INSERT INTO ... SELECT`
with `CAST(... AS STRING)`, `INSERT OVERWRITE ... PARTITION` and
`SHOW TABLES`.

What fails, in every dialect:

- `CREATE TABLE` with `WATERMARK FOR` (also in the `LIKE` sample), computed
  columns or `METADATA` columns
- `ARRAY<...>`, `MAP<...>` and `ROW<...>` types
- The window table-valued functions: `TABLE t` and `DESCRIPTOR(...)`
  arguments, also with named arguments
- `EXECUTE STATEMENT SET BEGIN ... END` and `EXPLAIN PLAN FOR`

Two more parse, but change the statement:

- `FOR SYSTEM_TIME AS OF` parses in four dialects, but does not round-trip.
- The `/*+ OPTIONS(...) */` hint parses in every dialect, because sqlparser
  reads it as a comment and drops it. sqlparser keeps comment hints only
  right after `SELECT`, `INSERT` and a few other keywords; Flink puts this
  one after a table name.

So the gaps are exactly Flink's own syntax. v0.1.0 needs none of it: its
statements in the samples (`CREATE TABLE ... WITH`, `SET`,
`INSERT INTO ... SELECT ... WHERE`) round-trip with the generic dialect.
v0.3.0 and later need the rest.

sqlparser-rs is at 0.x and changes its syntax tree in most releases. It
releases every two to four months (0.61.0 to 0.64.0, from February to
November 2026). A crate published on crates.io cannot depend on a git
repository, so a fork would have to be published as its own crate.

We compared three options.

**A. A Flink dialect on sqlparser-rs.** Implement sqlparser's `Dialect` trait
for Flink. It has hooks for statements, data types, column options and
expressions. Add each missing Flink construct to sqlparser-rs upstream.

- The parser DataFusion uses, kept up by many contributors.
- New Flink syntax waits for an upstream review and release.

**B. A fork of sqlparser-rs.** Add all Flink syntax to our own copy, publish
it, and send changes upstream later.

- Full control from day one.
- Every upstream release must be merged into the fork.

**C. Our own parser.** Write a Flink SQL parser that follows Flink's grammar.

- Full control, and error messages exactly like Flink's.
- Much more work, and no shared parser with DataFusion.

## Decision

Option A, with our own syntax tree.

- `racewater-sql` defines `FlinkDialect` on sqlparser-rs. It starts from the
  generic dialect's behaviour, the best in the measurement, and is tested
  against the samples and the cases recorded from Flink.
- Each missing construct goes to sqlparser-rs as an upstream pull request,
  in the milestone that first needs it. v0.1.0 needs none.
- If upstream refuses a change, or a release does not come in time for a
  milestone, we publish a thin fork as its own crate and keep it as close to
  upstream as we can. A new ADR records that.
- `racewater-sql` converts sqlparser's syntax tree into a small racewater
  syntax tree with source positions. The tree holds only what racewater
  supports, so anything it cannot convert is rejected with a reason, as
  [ADR 0001](0001-flink-sql-compatibility-contract.md) asks. No other crate
  uses sqlparser's types.
- Upgrading sqlparser-rs regenerates `COVERAGE.md`, so the pull request
  shows what changed.

## Consequences

- Statements that sqlparser parses but does not round-trip are not trusted:
  the samples and the recorded cases must show that nothing was lost.
- The conversion to our own tree is extra code, but a sqlparser upgrade
  touches only `racewater-sql`.
- Flink features can wait on upstream releases. Milestones that add Flink
  syntax plan for that wait, or for a fork.
- `racewater check` can name the exact unsupported part, because the
  conversion sees every node.
