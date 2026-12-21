---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make audit && grep -q "GHSA-rwwr-mcmf-whxp" frontend/pnpm-workspace.yaml'
assignee: null
branch: task/1222-0641-exempt-the-plist-advisory-electron-builder-pins
created_at: 2026-12-21T21:41:06Z
updated_at: 2026-12-21T21:49:01Z
---

# chore(deps): exempt the plist advisory that electron-builder pins

## Overview

`pnpm audit` now reports GHSA-rwwr-mcmf-whxp (high): plist has uncontrolled
recursion in its binary property-list parser, vulnerable below 5.0.1, patched
in 5.0.1 and later. `frontend/pnpm-lock.yaml` holds plist 3.1.0, and the
`frontend` CI job (`make audit`, `scripts/dependency-exemptions.sh audit`)
fails on every pull request.

Every path to plist is electron-builder's packaging:
`electron-builder > app-builder-lib > plist` (app-builder-lib asks for exactly
3.1.0), `app-builder-lib > @electron/osx-sign > plist` and
`app-builder-lib > @electron/universal > plist`. The fix exists only in a new
major (5), and the latest releases of those holders still ask for 3
(app-builder-lib 26.18.0: `3.1.0`; @electron/osx-sign 2.7.2: `^3.0.5`;
@electron/universal 3.0.6: `^3.1.0`), so it cannot be taken now. Confirm the
paths with `pnpm why plist` (and that `pnpm why plist --prod` names nothing).

Exempt it the way the other entries in `frontend/pnpm-workspace.yaml`
(`auditConfig.ignoreGhsas`) are exempted, following the policy at the top of
that list: add `GHSA-rwwr-mcmf-whxp` with a comment that names the package and
version, what the advisory is, the paths it comes in by, why it does not reach
the product or take hostile input (the property lists electron-builder parses
are the app's own build output and macOS bundles on the packaging machine,
never input from outside — check this against how those packages use plist
before writing it), when to drop it (once electron-builder's packaging moves
to plist 5), and `review-by: 2027-01-05`.

Do not use an `overrides` entry to force plist 5 under packages that ask for
3: a major bump under app-builder-lib is not something its authors support.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `frontend/pnpm-workspace.yaml` exempts GHSA-rwwr-mcmf-whxp with a
      comment giving its paths, why it is not reachable, when to drop it, and a
      `review-by` date 15 days from today (grep appended to `check_command`;
      the review date is checked by `make audit`'s own date rule).
- [x] `make audit` passes: every reported advisory is exempted and every
      exemption still matches.
