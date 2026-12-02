---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make audit'
assignee: null
branch: task/1202-1502-exempt-electron-builder-audit-advisories
created_at: 2026-12-02T06:02:47Z
updated_at: 2026-12-02T06:21:20Z
---

# build(deps): exempt the minimatch and tar advisories electron-builder carries until it takes their fixed majors

## Overview

`pnpm audit` (`make audit`, and the `Audit` step of CI's `frontend` job) fails
on `main`, so every open pull request's `frontend` check fails with it. As of
2026-12-02 it reports 19 advisories, all in packages that reach the lockfile
only through the desktop app's packager, `electron-builder` 26.18.0 (the
newest release), and none a production dependency:

- **minimatch** GHSA-c859-jr93-m5j4 (`minimatch.escape()`), vulnerable up to
  11.0.7, fixed only in `>=11.0.8`. The copies here are older majors pinned by
  dev tooling (electron-builder and its asar, glob and jake; ESLint and
  typescript-eslint), as with the GHSA-g3hv-75wg-m249 entry already in
  `frontend/pnpm-workspace.yaml`.
- **tar** 7.5.22 (`electron-builder > app-builder-lib > tar`, and through
  `@electron/rebuild > node-gyp`): GHSA-25mm-r35j-6hgm, GHSA-mhqm-9wj8-w7r4,
  GHSA-jmj2-9c5q-vw73, GHSA-hqgx-p3r3-2cfg, GHSA-gvrf-jx37-rjv5,
  GHSA-6wwr-g865-f46r, GHSA-4pf9-5fpx-xmr6, GHSA-3wwj-8j6r-q339,
  GHSA-98v3-7xjr-fg83, GHSA-wpwg-r92p-fjjh, GHSA-rgjp-p5j7-w36x,
  GHSA-qv2w-fc3h-pm27, GHSA-p96f-8xj2-g85p, GHSA-mpg7-vg3p-wc3m,
  GHSA-ffhw-4r4q-5cwv, GHSA-7c32-79xj-j3jp and GHSA-72fp-85cc-g945, fixed only
  in tar 8; and GHSA-ph3c-p786-j4rp, fixed in 7.5.24, inside the range its
  dependents ask for.

Follow the rule the comment above `auditConfig` in
`frontend/pnpm-workspace.yaml` already states: an advisory is exempted only
when no release clears it or the release that does is a major that cannot be
adopted yet, with a comment naming the input path and the mode it would need
and why that does not hold here.

1. **Upgrade what can be upgraded.** Move tar to 7.5.24 or later within 7.x in
   the lockfile (for example `pnpm update --depth Infinity tar`, or an
   `overrides` entry if the resolver will not move it otherwise), so
   GHSA-ph3c-p786-j4rp is cleared rather than exempted. Do not move tar or
   minimatch to a new major: electron-builder does not accept them.
2. **Exempt the rest** under `auditConfig.ignoreGhsas`, by GHSA id, with the
   comment the rule asks for: the path (electron-builder's packaging, and
   node-gyp under @electron/rebuild, run only by `make desktop-build`, the
   Bundle workflow and the addon rebuild), what the advisory needs (tar
   extracting an archive crafted by an attacker; minimatch escaping a string
   from outside), and why that does not hold here (the archives extracted are
   the Electron and Node.js header releases those tools download themselves,
   and the patterns come from this repository's own configs). Group the tar
   ids under one comment rather than repeating it 17 times. When the
   comments are written, check the tar claim against what
   app-builder-lib and node-gyp actually extract; if something extracts input
   from outside, say so in the PR rather than exempting it.
3. **Give every exemption a review date.** Each exemption (the existing
   GHSA-g3hv-75wg-m249 entry and the new ones) carries, in its comment, a line
   `review-by: YYYY-MM-DD`, 15 days after the day it was exempted: `2026-12-17`
   for the ones added here; for GHSA-g3hv-75wg-m249, whose date is past that
   rule already, also `2026-12-17` after re-checking that its path and reason
   still hold. Nothing enforces the date yet; a later change adds the check,
   and it will read this line, so keep it exactly in this form. Add a sentence
   to the rule's comment above `auditConfig` saying every exemption carries
   one, and that it is reviewed (the dependency upgraded and the entry
   dropped, or the path and reason re-checked and the date moved 15 days on)
   once it passes.

Do not touch `.github/`.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make audit` passes on the branch.
- [x] tar resolves to 7.5.24 or later within 7.x, and GHSA-ph3c-p786-j4rp is
      not listed under `ignoreGhsas`.
- [x] Every id under `auditConfig.ignoreGhsas` has a comment naming its path
      and reason and a `review-by: YYYY-MM-DD` line.
- [x] `make check` passes.

### Before merge

(none)
