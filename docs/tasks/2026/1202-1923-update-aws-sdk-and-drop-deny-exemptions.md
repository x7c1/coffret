---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make deny && make audit'
assignee: null
branch: task/1202-1923-update-aws-sdk-and-drop-deny-exemptions
created_at: 2026-12-02T10:23:52Z
updated_at: 2026-12-02T10:39:41Z
---

# build(deps): update the AWS SDK and cbor-diag within range so pin-utils and chrono leave the tree

## Overview

`backend/deny.toml` exempts two unmaintained-crate advisories:
RUSTSEC-2026-0441 (`pin-utils`, pulled in by the AWS SDK's smithy crates) and
RUSTSEC-2026-0543 (`chrono`, pulled in by the SDK's test clients through
`aws-smithy-protocol-test` and `cbor-diag`). The lockfile holds
`aws-sdk-s3` 1.144 while 1.163 is out, and newer releases of the smithy
crates and of `cbor-diag` no longer depend on `pin-utils` / `chrono`.

1. Run `cargo update` for the AWS SDK and smithy crates and `cbor-diag`
   (within the version requirements in the manifests; raise a requirement in
   a `Cargo.toml` only if the release that drops the crate is outside it, and
   say so in the PR). Confirm with `cargo tree -i pin-utils` and
   `cargo tree -i chrono` (all targets, dev-dependencies included) that
   neither is in the tree any more. If one still is, say through which path
   in the PR, keep that exemption, and move its `review-by` date 15 days on
   from today with its comment re-checked.
2. Remove the exemptions that no longer match from `backend/deny.toml`
   (`unused-ignored-advisory = "deny"` makes `make deny` fail while they
   stay). Keep the rule comment above `ignore` and the empty list, so the
   next exemption has its form to follow.
3. Find out why the AWS crates did not come in Dependabot's grouped cargo
   pull requests (`.github/dependabot.yml`, group `cargo-minor-and-patch`):
   look at recent Dependabot PRs for cargo in this repository (`gh api`
   search for its PRs), the manifests' requirements (an exact `=` pin or a
   requirement that excludes the newer releases), and how Dependabot treats
   a group whose update needs several crates moved together. Fix the cause
   where it lies outside `.github/`. If the fix needs a change under
   `.github/`, do not make it; describe the cause and the change needed in
   the PR body instead.
4. `frontend/pnpm-workspace.yaml`: check that the minimatch exemptions'
   comments no longer name ESLint and typescript-eslint as a path (they are
   on minimatch 11); fix if they do.

Do not touch `.github/`.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `pin-utils` and `chrono` are gone from `backend/Cargo.lock`, or the
      exemption for one that remains has a re-checked comment and a fresh
      `review-by` date.
- [x] `backend/deny.toml` exempts nothing that no longer matches, and
      `make deny` passes.
- [x] `make check` and `make audit` pass.

### Before merge

(none)
