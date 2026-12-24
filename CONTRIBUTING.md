# Contributing to racewater

Thank you for helping. This file explains how work flows through the
repository. Most of these rules are checked by CI, and a failed check tells you
what to change.

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).
Security problems go through [SECURITY.md](SECURITY.md), never a public issue.
Questions go to [Discussions](https://github.com/Diafyx/racewater/discussions).

## Principles

- Nothing reaches `main` except through a pull request.
- Every pull request starts from an issue. Only Dependabot and the release bot
  are exempt.
- Every issue belongs to a milestone, and every release is a closed milestone.
- CI is the source of truth. CI runs `cargo xtask` commands only, so a local
  run and a CI run cannot drift.
- When the project grows, CI grows in the same pull request: a new folder,
  tool or supported version updates `.github/filters.yml`, the CI jobs and the
  gate along with it.

## The compatibility promise

racewater accepts a Flink SQL query only if it gives the same results as Flink
2.3. Anything else is rejected when the job is planned. Every change is held to
this:

- A change that makes racewater accept SQL it used to reject comes with tests
  whose expected results come from Flink, not from racewater.
- A change that rejects SQL says why in the error message, naming the part
  that is not supported.
- Every pull request answers "Does this PR change Flink compatibility?" in its
  description.
- A bug report includes the Flink SQL, the result from Flink and the result
  from racewater. The bug form asks for all three.

## Setting up

You need [rustup](https://rustup.rs/). `rustup toolchain install`, run in the
repository, installs the toolchain that `rust-toolchain.toml` names.

```sh
git clone https://github.com/Diafyx/racewater.git
cd racewater
rustup toolchain install
cargo xtask check
```

`cargo xtask` is a small Rust program in `xtask/` that runs the checks. It
needs some extra tools, and tells you how to install one when it is missing:

- for the tests: `cargo install --locked cargo-nextest cargo-llvm-cov cargo-deny`
- for the lint: `typos`, `actionlint`, `zizmor`, `check-jsonschema` and
  `lychee`, with `pipx install typos actionlint-py zizmor check-jsonschema lychee-bin`,
  and `markdownlint-cli2` with npm

CI pins the version of each tool, in the `env` block of
`.github/workflows/ci.yml` and in the lockfile in `.github/tools`. Use the same
versions if a local result differs from CI.

| Command | What it runs |
| --- | --- |
| `cargo xtask check` | Lint, tests, coverage and cargo-deny: everything CI runs on a change to the code |
| `cargo xtask lint` | rustfmt, clippy, rustdoc, typos, actionlint, zizmor, markdownlint, the link check, the filter guard, and the issue forms and Dependabot settings against their schemas |
| `cargo xtask test` | The workspace tests, with cargo-nextest |
| `cargo xtask coverage` | The tests with coverage, and the 95% line gate. `--compare <REF>` also requires every changed line to run |
| `cargo xtask deny` | cargo-deny: licenses, advisories, banned crates and sources |
| `cargo xtask package` | `cargo package` for each published crate: what crates.io would receive, built from the committed files |
| `cargo xtask fuzz-check` | rustfmt and clippy on the fuzz target, with the stable toolchain |
| `cargo xtask fuzz` | The parser's fuzz target for 60 seconds, as the nightly Fuzz workflow runs it. `--time <SECONDS>` fuzzes longer, `--input <FILE>` runs one input. See [Fuzzing](#fuzzing) |
| `cargo xtask links` | The relative links and anchors in the Markdown files, offline. `--compare <REF>` also requests the external links in the Markdown files changed since `REF` |
| `cargo xtask msrv` | Prints the minimum supported Rust version |
| `cargo xtask help` | Lists every command, including the ones CI uses |

## Testing standard

| Gate | Threshold |
| --- | --- |
| Line coverage of the product crates (`crates/`) | At least 95% |
| Coverage of the lines your pull request changes in them | 100% |
| Warnings | Errors (clippy and rustdoc with `-D warnings`) |
| Minimum supported Rust version | Every change builds and passes the tests with it |
| Supply chain | cargo-deny passes: allowed licenses, no known advisories, crates from crates.io only. CodeQL (security-extended queries) on every pull request and weekly; OpenSSF Scorecard on `main` and weekly |

- Tests live next to the code they test, in `#[cfg(test)]` modules, or in a
  crate's `tests/` folder.
- Every pull request runs the tests on Linux (x86_64 and ARM) and Windows,
  and on Linux with the minimum supported Rust version. macOS runs on every
  push to `main`, every night, and on pull requests labelled `ci:full`,
  because GitHub's macOS machines are scarce.
- A bug fix comes with a test that fails without the fix.
- `compat/syntax/` holds Flink SQL samples, each following a page of the
  Flink 2.3 docs. `compat/syntax-probe` parses them with sqlparser-rs and
  writes `compat/syntax/COVERAGE.md`, and its test fails when that file is
  out of date. After adding a sample or upgrading sqlparser-rs, run
  `RACEWATER_BLESS=1 cargo test -p syntax-probe` and commit the new file.
  The `flink-syntax` CI job parses every sample with Apache Flink's own
  parser, so a sample that is not valid Flink SQL fails CI. See
  `compat/flink/README.md`.
- `compat/cases/` holds Flink SQL jobs with the rows that Apache Flink
  produced for them, recorded in CI and never written by hand. See
  `compat/cases/README.md` for the format and how to record a new case.
- `fuzz/` holds the cargo-fuzz target of the parser. See [Fuzzing](#fuzzing).
- `compat/floats/` holds FLOAT and DOUBLE values and the text Java 17, the
  Java of the Flink image, writes for them, made in CI by the `java-floats`
  job. racewater prints a value only where its text is known to match
  Java's, and stops the job otherwise. See `compat/floats/README.md`.
- `crates/functions/src/string/java17.txt` holds what Java's
  `String.toUpperCase()` and `toLowerCase()` give for every Unicode code
  point, made by the `java-strings` CI job and never written by hand.
  racewater's `UPPER` and `LOWER` take their results from it. See
  `crates/functions/src/string/case.rs`.
- `compat/math/` holds what Java's Math gives for Flink's floating point
  math functions, made by the `java-math` CI job and never written by hand.
  A math function is supported only if racewater's results match it bit for
  bit. See `compat/math/README.md`.
- **Flaky tests** are never retried silently: the test runner has no retries.
  Open an issue with the `flaky` label, and quarantine the test with
  `#[ignore = "flaky, see #N"]` until it is fixed.

## Fuzzing

The parser must never panic, whatever text it reads, and every statement and
error it returns must point inside that text. `fuzz/fuzz_targets/parse.rs`
checks this with [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz), and
the Fuzz workflow (`.github/workflows/fuzz.yml`) runs it every night for 10
minutes.

`fuzz/` is a workspace of its own, with its own `Cargo.lock`, so the
workspace commands never build libFuzzer. On pull requests that change
`fuzz/` or `crates/sql/`, the `fuzz-check` CI job runs `cargo xtask fuzz-check`:
rustfmt and clippy on the fuzz target with the stable toolchain. `cargo xtask
deny` also checks its dependencies.

To fuzz locally, on Linux or macOS:

```sh
cargo install --locked cargo-fuzz
cargo xtask fuzz --time 300
```

cargo-fuzz needs a nightly toolchain. `cargo xtask fuzz` installs the one
pinned in `xtask/src/fuzz.rs` with rustup, and CI pins the cargo-fuzz version
in `.github/workflows/fuzz.yml`. Each run first copies the syntax samples and
the `job.sql` of every case into `fuzz/corpus/parse/` as seeds. The corpus,
the build and any crash stay in `fuzz/`, which git ignores.

### Reproducing a crash

When the nightly run finds a crash, a hang or a panic, it fails and uploads
the input that caused it as the `fuzz-artifacts` artifact of the run. To
reproduce it:

1. Download the artifact from the run's summary page and unzip it. It holds
   one file, such as `parse/crash-<hash>`.
2. Run the target on that file:

   ```sh
   cargo xtask fuzz --input path/to/crash-<hash>
   ```

   The path is relative to the repository root, where xtask runs, or
   absolute. It prints the panic and its backtrace. A local run that crashes writes
   the input to `fuzz/artifacts/parse/` and prints the same command.
3. To get a smaller input that still crashes, run
   `rustup run <nightly> cargo fuzz tmin --fuzz-dir fuzz parse path/to/crash-<hash>`,
   with the toolchain from `xtask/src/fuzz.rs`.
4. Open a bug with the input as text, and fix it with a regression test in
   `crates/sql` that parses that input. The crash file itself is not
   committed.

## Issues

- Open issues through the forms: bug, feature, task or umbrella. Blank issues
  are disabled.
- Titles are short and imperative, for example `Support tumbling windows`. A
  bug title describes the symptom, not the guessed cause.
- New issues get `status/triage`. A maintainer adds the type, area, size and
  priority labels and the milestone.
- Large pieces of work get an umbrella issue, titled `[Umbrella] ...`, with
  the work split into sub-issues.
- An issue is done when its acceptance criteria are met, tests are added with
  the coverage gates passing, docs and README are updated where behaviour
  changed, and CI is updated if a component, folder, tool or supported version
  was added.

## Branches

- `main` is the only long-lived branch.
- Name branches `<type>/<issue-number>-<short-slug>`, for example
  `feat/12-tumbling-windows` or `fix/31-null-join-key`. The type matches the
  pull request title.
- Bring a branch up to date by merging `main` into it, not by rebasing.
- Branches are deleted after merge.

## Commits

- **Every commit is signed** (GPG or SSH).
- Use Conventional Commit messages, as for pull request titles below.
- No attribution trailers (`Co-authored-by`, `Assisted-by`, `Generated-by`).
- Never commit secrets, `.env` files or local notes.
- `Cargo.lock` is committed.

## Pull requests

- **Title**: `type(scope): summary`, for example
  `feat(sql): support tumbling windows`.
  - Types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `ci`, `build`,
    `chore`, `revert`.
  - Scopes: the area names (`bench`, `build`, `ci`, `cli`, `compat`, `connectors`,
    `docs`, `functions`, `planner`, `release`, `runtime`, `sql`, `state`) and
    `deps`.
  - A breaking change adds `!`: `feat(sql)!: ...`.
  - The summary does not end with a full stop.
  - The title becomes the squash commit, so it drives the changelog and the
    version bump.
- **Description**: use the template and keep every heading. Write "No" or
  "N/A" where a section does not apply. Link the issue with `Closes #N`.
- **Labels and milestone**: one `type/*` label matching the title type
  (`feat` → `type/feature`, `fix` → `type/bug` or `type/security`, the rest by
  name), at least one `area/*` label (including the one named by the scope),
  and the milestone of the linked issue.
- **One issue per pull request.** Up to three closely related small issues may
  share one.
- Merges are squash merges, done by a maintainer when every required check is
  green and every conversation is resolved.
- Dependabot opens weekly pull requests for GitHub Actions and the lint job's
  Node tools (`ci(deps)`), and for `Cargo.lock` and the pinned toolchain
  (`build(deps)`), with minor and patch updates grouped. New versions wait 7
  days, security updates do not. Its pull requests need no issue, but
  `pr-hygiene` still checks their title and labels. The tools that `ci.yml`
  and `release.yml` install by version are updated by hand.

The `pr-hygiene` check enforces the title, branch, issue link, labels,
milestone and template headings, and lists anything to fix in its summary.

### Size

CI counts changed lines (added plus deleted), leaving out the generated files
marked `linguist-generated` in `.gitattributes`, and sets one label:

| Label | Lines changed | Note |
| --- | --- | --- |
| `size/S` | up to 100 | Fine; consider bundling with related work |
| `size/M` | 101 to 300 | Target |
| `size/L` | 301 to 700 | Target |
| `size/XL` | 701 to 1500 | Allowed |
| `size/XXL` | more than 1500 | Needs the "Why is this PR large?" section filled in, or CI fails |

### How CI selects jobs

`.github/filters.yml` sorts the changed files into groups, and only the jobs
those groups need run. `lint` always runs. Changes to `.github/`, `xtask/` or
the build files run every job, though not on macOS. The `ci:full` label runs
every job on macOS too (re-run the workflow after adding it). A guard fails if any tracked file matches no group,
and the single required check, `ci-gate`, passes only if every selected job
passed.

## Labels

Labels are defined in `.github/labels.yml` and synced by a workflow; nobody
creates labels by hand.

| Group | Labels |
| --- | --- |
| Type | `type/feature`, `type/bug`, `type/perf`, `type/refactor`, `type/test`, `type/docs`, `type/ci`, `type/build`, `type/chore`, `type/security` |
| Area | `area/bench`, `area/build`, `area/ci`, `area/cli`, `area/compat`, `area/connectors`, `area/docs`, `area/functions`, `area/planner`, `area/release`, `area/runtime`, `area/sql`, `area/state` |
| Size | `size/S`, `size/M`, `size/L`, `size/XL`, `size/XXL` |
| Priority | `priority/P0` (drop everything), `priority/P1` (this milestone), `priority/P2` (nice to have) |
| Status | `status/triage`, `status/blocked`, `status/needs-decision` |
| Other | `umbrella`, `breaking-change`, `good first issue`, `help wanted`, `dependencies`, `flaky`, `ci:full`, `emergency-bypass` |

## Milestones, versions and releases

- One milestone per release: `v0.1.0`, `v0.2.0`, and so on. The first
  milestone, `bootstrap`, sets up the repository. A release happens only when
  its milestone has no open issues.
- Every crate in the workspace shares one version, and releases are tagged
  `vX.Y.Z`.
- Semantic versioning. Before 1.0 a breaking change bumps the minor version;
  `feat` bumps the minor version, and `fix` and `perf` bump the patch version.
- Releases are automated with release-please. Each push to `main` updates a
  release pull request, `chore(release): release X.Y.Z`, with the next version
  and the changelog. Merging it tags `vX.Y.Z` and runs `release.yml`: the full
  CI suite with macOS, `cargo xtask package`, an SBOM, the command line built
  and run on Linux (x86_64 and ARM, linked statically with musl), macOS (Intel
  and Apple silicon) and Windows, SHA-256 checksums, and build provenance and
  SBOM attestations. They are attached to the GitHub Release, which stays a
  draft until then.
- The crates are published to crates.io from v0.1.0, in the `crates-io`
  environment, which needs a maintainer's approval and accepts only `main`.
  The first release uses an API token, because crates.io trusts a workflow
  only for a crate that already exists; later releases use Trusted
  Publishing, so no crates.io token stays in the repository. Until v0.1.0 the
  publish job is switched off in `release.yml`.
- To rehearse a release, run the Release workflow from the Actions tab with
  "dry-run" on. It runs everything except release-please and publishing.
- The changelog is generated from pull request titles. Do not edit it by hand;
  it is left out of the Markdown and spelling checks. To correct a merged pull
  request's entry, add the right Conventional Commit messages to its
  description between the lines `BEGIN_COMMIT_OVERRIDE` and
  `END_COMMIT_OVERRIDE`. Never edit a release pull request's description:
  release-please finds its pull requests by it.

## Supported versions

- **Flink**: racewater targets Flink 2.3 SQL. Expected results come from Flink
  2.3.
- **Rust**: the minimum supported Rust version is `rust-version` in
  `Cargo.toml`, and follows Apache DataFusion's. CI tests it on every change
  to the code.
