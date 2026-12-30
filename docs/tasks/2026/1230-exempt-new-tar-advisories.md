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
branch: task/1230-exempt-new-tar-advisories
created_at: 2026-12-30T02:34:27Z
updated_at: 2026-12-30T02:34:27Z
---

# chore(deps): exempt the new tar advisories that only tar 8 clears

## Overview

Ten new advisories against `tar` 7 (three low, seven moderate) make the
`Audit` step of the `frontend` job fail on every pull request. Only tar 8
clears them, and the latest electron-builder, whose packaging is the only thing
here that brings `tar` in, still asks for ^7.

They are parser differentials and CPU exhaustion on a crafted archive, reached
through the path the existing `tar` exemptions describe. Add them to that
group in `frontend/pnpm-workspace.yaml`, keeping its earlier `review-by` date.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make audit` passes, and no advisory outside `tar` is newly exempted.
- [x] No dependency version changes.

### Before merge (verified outside the check command)

(none)
