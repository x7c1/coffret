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
branch: task/1202-1543-fail-on-stale-dependency-exemptions
created_at: 2026-12-02T06:43:40Z
updated_at: 2026-12-02T06:55:28Z
---

# ci: fail the dependency checks when an exemption is past its review date or no longer matches

## Overview

Advisories are exempted in two places: `backend/deny.toml`
(`[advisories] ignore`, checked by `make deny` and CI's `cargo-deny` job) and
`frontend/pnpm-workspace.yaml` (`auditConfig.ignoreGhsas`, checked by
`make audit` and the `Audit` step of CI's `frontend` job). An exemption is
meant to be temporary, but nothing makes anyone look at one again. Once a fix
can be taken (a backport within the range the dependents accept, or the
dependent moving to the fixed major), the exemption keeps the check quiet and
the old version stays. And an exemption whose advisory has left the tree only
warns (cargo-deny) or says nothing at all (pnpm), so it sits there and would
hide the same id coming back through another path.

Make both checks fail in these two cases, with no warn-only mode:

1. **Past its review date.** Every exemption carries a `review-by: YYYY-MM-DD`
   line in the comment above it (`frontend/pnpm-workspace.yaml` already does,
   and the rule comment above `auditConfig` says what the date means). Give the
   two `backend/deny.toml` entries the same line, `review-by: 2026-12-17`, and
   extend the rule comment above `ignore` the same way. The check fails when
   today (UTC) is after an exemption's date, when an exemption has no
   `review-by` line, or when the line is malformed. The failure names each
   exemption, its date, and what to do: upgrade and drop the entry, or
   re-check the path and reason and move the date 15 days on.
2. **No longer matching.** An exempted id that the dependency tree no longer
   reports, if the exemption were removed, fails the check and names the id
   to remove. For cargo-deny, use its own setting if one makes an unmatched
   ignore an error (check the 0.20.2 docs, the version CI pins); otherwise
   detect it yourself. For pnpm, find out how to get the advisories the
   lockfile would report without `ignoreGhsas` (for example `pnpm audit
   --json` and what it reports for ignored ids, or a run with the ignore list
   overridden), and compare.

Put the logic in one script under `scripts/` (shell, following the existing
scripts' conventions and `scripts/shell-lint.sh`; or a small tool if shell is
not enough), with a test script beside it in the style of
`scripts/spec-rule-ids-test.sh`. The test runs over throwaway fixtures, not the
network, and covers: a date in the future passes, a date in the past fails, a
missing or malformed line fails, and an unmatched id fails. Add the test to
`make check`. `make deny` and `make audit` run the checks against the real
trees, so CI's `cargo-deny` job and `Audit` step have to run them too:
change those steps in `.github/workflows/ci.yml` to call the same thing
(`make deny` / `make audit` or the script), and keep the comments there
accurate. Changing `.github/workflows/ci.yml` for this is allowed; touch no
other file under `.github/`. The date comparison takes "today" from a
variable the test can set, so the test does not depend on the clock.

Update the comments in the `Makefile` (`deny`, `audit`), `backend/deny.toml`
and `frontend/pnpm-workspace.yaml` that describe what happens to an unmatched
exemption, so they say it now fails.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Both `backend/deny.toml` entries carry a `review-by: YYYY-MM-DD` line.
- [x] `make deny` and `make audit` fail when an exemption is past its date,
      has no or a malformed `review-by` line, or no longer matches an
      advisory in the tree, and pass on the tree as it is.
- [x] The test script covers each of those cases over fixtures, with "today"
      set by the test, and runs in `make check`.
- [x] CI's `cargo-deny` job and the `Audit` step run the same checks.
- [x] `make check` passes.

### Before merge

(none)
