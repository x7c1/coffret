---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make audit && ! grep -rq "GHSA-c6wh-w8c3-cv3g" frontend/pnpm-workspace.yaml'
assignee: null
branch: task/1222-0439-drop-the-glob-audit-exemption-that-no-longer-matches
created_at: 2026-12-21T19:39:45Z
updated_at: 2026-12-21T19:47:04Z
---

# chore(deps): drop the glob audit exemption that pnpm audit no longer reports

## Overview

The `frontend` CI job runs `scripts/dependency-exemptions.sh audit` (`make
audit`), which fails when an exempted advisory is no longer reported by
`pnpm audit`. It now fails on every pull request with:

```
dependency-exemptions: frontend/pnpm-workspace.yaml: GHSA-c6wh-w8c3-cv3g is exempted, but pnpm audit no longer reports it; remove the entry
```

The entry is the glob 7.2.3 exemption in `frontend/pnpm-workspace.yaml`
(`auditConfig.ignoreGhsas`, the block whose comment starts "glob 7.2.3, an
absolute `ignore` pattern that is silently not applied" and ends with
"review-by: 2026-12-31"). `frontend/pnpm-lock.yaml` has not changed, so the
advisory itself no longer matches the locked versions (withdrawn, or its
affected range revised). Confirm that by running `pnpm audit` in `frontend/`
with the entry removed and checking that GHSA-c6wh-w8c3-cv3g does not appear,
and say in the PR which it was if the advisory's page tells.

Remove the entry together with its comment block. Leave every other
exemption, and its comment and review date, as it is. If removing it makes
`pnpm audit` report GHSA-c6wh-w8c3-cv3g after all (the check was wrong rather
than the exemption), stop and report `needs_review` instead of putting the
entry back.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `frontend/pnpm-workspace.yaml` no longer names GHSA-c6wh-w8c3-cv3g
      (grep appended to `check_command`), and the comment block that explained
      it is gone with it.
- [x] `make audit` passes: no exemption is past its review date and every
      remaining exemption still matches an advisory `pnpm audit` reports.
