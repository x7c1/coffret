---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 2
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1229-1850-raise-the-rust-toolchain-to-1-101
created_at: 2026-12-29T18:50:51Z
updated_at: 2026-12-29T19:20:35Z
---

# build(rust): raise the toolchain to 1.101.0 and fix the new clippy findings

## Overview

`rust-toolchain.toml` pins the compiler at 1.98.0. The latest stable release
is 1.101.0, and the scheduled `toolchain-drift` workflow, which builds and
lints with the latest stable, has failed every week since late November: the
newer clippy rejects code nobody has touched since. The first finding it stops
at is a `needless_range_loop` in
`backend/crates/domain/coffret-usecase/src/fetch_conformance/parcels/keeping.rs`
(around line 124); whether there are more past it is not known yet.

Raise `channel` in `rust-toolchain.toml` to `1.101.0` and fix every finding
the new compiler, clippy, rustfmt and rustdoc report across the workspace
(`make check` builds, lints and documents it with `-D warnings`), so that the
change does nothing else. As the file's own comment asks, keep the change to
the toolchain bump and the fixes it brings.

- Fix each finding in the code rather than silencing it. An `#[allow(...)]` is
  acceptable only where the lint is wrong for that site, with a comment saying
  why; a crate- or workspace-wide `allow` is not.
- If rustfmt's output changes under the new version, apply it.
- If the new compiler or toolchain needs a change under `.github/` (the
  workflows), do not make it: say so in the report, since such a change is out
  of scope for this pull request.
- Do not change dependencies (`Cargo.toml` versions, `Cargo.lock`) unless the
  new compiler cannot build one of them; if so, explain it in the report.

Out of scope: any behaviour change, refactoring beyond what a finding needs,
and the drift workflow itself.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `rust-toolchain.toml` names `channel = "1.101.0"` and nothing else in it
      changes besides any comment that names the version.
- [x] `make check` passes under 1.101.0, including clippy with `-D warnings`,
      rustfmt's check and rustdoc.
- [x] No crate- or workspace-wide `allow` was added to silence the new lints.

### Before merge (verified outside the check command)

(none)
