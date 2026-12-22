---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && (cd backend && RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p coffret-usecase --all-features)'
assignee: null
branch: task/1222-1523-check-conformance-docs-and-join-on-an-older-snapshot
created_at: 2026-12-22T06:23:03Z
updated_at: 2026-12-22T06:40:56Z
---

# test(backend): build the conformance docs in the gate and join a Library whose Snapshot predates the format

## Overview

Two gaps in what the gate checks.

**1. The conformance suites' docs are never built.** `make check` runs
`cargo doc --no-deps --workspace` with `RUSTDOCFLAGS="-D warnings"`, but
without `coffret-usecase`'s `conformance` feature, so the doc comments of
`backend/crates/domain/coffret-usecase/src/fetch_conformance/` and
`freeze_conformance/` are never rendered. Built with the feature, rustdoc
fails on two links to private items:

- `fetch_conformance/conflicts.rs` (around line 249) links
  `[`RESERVED_FOLDED`]`, a private `const`;
- `freeze_conformance/source_change.rs` (around line 35) links
  `[`TruncatingIndex`]`, a `pub(crate)` struct.

Fix both links (make the target reachable or stop linking to it, whichever
reads right), and make `make check` build the docs with the feature on so a
later broken link fails the gate: for example a second `cargo doc` over
`coffret-usecase` with `--all-features` (or the features named), with
`RUSTDOCFLAGS="-D warnings"`, in the same recipe as the existing one.
If CI's backend job runs the doc step on its own rather than through
`make check`, do **not** edit `.github/` in this change; say in your report
that the workflow would need the same step.

**2. Nothing checks a join refused for an older Snapshot end to end.** A
Library whose checkpoint (the Index Snapshot a join restores from) predates
the schema this build reads is refused, and the CLI names it with the error
kind `library_predates_format` (`backend/crates/apps/coffret-cli/src/answer/failure.rs`,
FM-15/FM-16 in `docs/spec/`). Today that path is covered only in pieces: the
`predates_format` unit test, the usecase's restore, and the CLI's and the
server's classification tests (`coffret-cli/src/answer/tests.rs`,
`a_record_or_a_snapshot_of_an_older_schema_answers_library_predates_format`,
which builds the `Error` value by hand). No test runs a real `join`
against a Library whose Snapshot is of an older schema. Add one: a fixture
that writes such a Snapshot into a Library on an in-memory or local store (in
the device crate's tests or the CLI's integration tests, wherever the
existing join tests build their Libraries — `backend/crates/apps/coffret-cli/tests/`,
`backend/crates/apps/coffret-device/tests/`), then a `join` through the
same entry point the CLI uses, and an assertion that it is refused with the
CLI's JSON error kind `library_predates_format` (or, if the test sits below
the CLI, with the error the CLI classifies so, plus the classification). The
fixture should produce the older schema the way the code defines it (the
schema number the reader rejects), not by corrupting bytes, so it keeps
meaning "older format" as the format moves. Cite the spec rule from the test
the way the repository's tests already do (`make check` checks citations).

Behaviour does not change: this adds a test, a fixture, doc-link fixes and a
gate step.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `cargo doc --no-deps -p coffret-usecase --all-features` with
      `RUSTDOCFLAGS="-D warnings"` passes (appended to `check_command`).
- [x] `make check` builds the docs with `coffret-usecase`'s conformance
      features on, under `-D warnings`.
- [x] A test joins a Library whose Index Snapshot is of an older schema and
      sees the join refused as `library_predates_format`, with the fixture
      making the older schema from the code's own schema definition; it runs
      under `make check`.
