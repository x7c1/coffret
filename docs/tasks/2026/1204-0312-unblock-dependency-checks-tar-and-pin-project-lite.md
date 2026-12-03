---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make audit && make deny'
assignee: null
branch: task/1204-0312-unblock-dependency-checks-tar-and-pin-project-lite
created_at: 2026-12-03T18:03:49Z
updated_at: 2026-12-03T18:18:18Z
---

# build(deps): exempt the two new tar advisories and move off the yanked pin-project-lite

## Overview

Since 2026-12-03 the dependency checks fail on `main`, so every open pull
request's `frontend` and `cargo-deny` checks fail with them:

- **`pnpm audit`** (`make audit`, the `Audit` step of CI's `frontend`
  job) reports two new advisories against tar 7, reached only through
  electron-builder (`app-builder-lib > tar`, and
  `@electron/rebuild > node-gyp > tar`), both fixed only in tar 8:
  - GHSA-xm6h-2993-3ch9 — `PathReservations.getDirs()` quadratic memory
    amplification via an unbounded symlink linkpath depth (an uncatchable OOM)
  - GHSA-9hmx-4f52-v64x — decompression within the ratio limit is buffered in
    memory without backpressure, and zero-size entries queue without bound
- **`cargo deny`** reports `pin-project-lite 0.2.17` in
  `backend/Cargo.lock` as a yanked crate (`error[yanked]`), reached through
  the AWS SDK (`aws-runtime` and others).

What to do:

1. **Exempt the two tar advisories.** Both need tar to extract an archive
   crafted by an attacker, which is exactly what the existing tar block under
   `auditConfig.ignoreGhsas` in `frontend/pnpm-workspace.yaml` already
   reasons about ("hangs, crashes or exhaustion on an archive crafted for
   them"; electron-builder asks for tar ^7). Re-check that the paths
   `pnpm why tar` names are still the ones that comment describes, and that
   no newer release of electron-builder accepts tar 8. If both hold, add the
   two ids to that block, and since the block's reasoning is re-checked
   today, move its `review-by:` line 15 days on from the day of the change
   (as the rule in the comment above `auditConfig` says). If either does
   not hold, do not exempt; say so in the PR instead.
2. **Move off the yanked pin-project-lite.** `cargo update -p
   pin-project-lite` (in `backend/`) to the newest non-yanked release the
   dependents accept. Change nothing else in the lockfile. If no non-yanked
   release fits, say so in the PR rather than silencing the yank in
   `deny.toml`.

Do not touch `.github/`.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make audit` passes on the branch.
- [x] `make deny` passes on the branch (no `error[yanked]`).
- [x] GHSA-xm6h-2993-3ch9 and GHSA-9hmx-4f52-v64x are listed in the tar block
      of `auditConfig.ignoreGhsas`, whose `review-by:` line is 15 days
      after the day of the change.
- [x] `backend/Cargo.lock` changes only the pin-project-lite entry.
- [x] `make check` passes.

### Before merge

(none)
