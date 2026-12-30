---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 2
retries_remaining: 1
check_command: 'make check && make audit'
assignee: null
branch: task/1230-clear-minimatch-and-tar-advisories
created_at: 2026-12-30T09:35:00Z
updated_at: 2026-12-30T09:35:00Z
---

# chore(deps): clear the new minimatch advisory and exempt the new tar one

## Overview

Two new advisories make the `Audit` step of the `frontend` job fail on every
pull request.

- `minimatch` 11 before 11.0.25 (GHSA-p9q2-3w37-w9wr, moderate), under ESLint.
  The lockfile already holds 11.0.27 for another dependent, so move ESLint's
  copies to it.
- `tar` 7 (GHSA-q375-c72j-q2hj, low), under electron-builder. Only tar 8 clears
  it, and the latest electron-builder still asks for ^7. It needs tar to create
  an archive on Windows, and no tar archive is created here. Add it to the
  existing group of `tar` exemptions in `frontend/pnpm-workspace.yaml`, stating
  that difference and keeping the group's earlier `review-by` date.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make audit` passes, and only the `tar` advisory is newly exempted.
- [x] No dependency version changes other than `minimatch` 11 and what it
      depends on.

### Before merge (verified outside the check command)

(none)
