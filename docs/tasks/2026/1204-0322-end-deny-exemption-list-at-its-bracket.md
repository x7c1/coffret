---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1204-0322-end-deny-exemption-list-at-its-bracket
created_at: 2026-12-03T18:18:56Z
updated_at: 2026-12-03T18:33:42Z
---

# fix(scripts): end the deny exemption list where its closing bracket is, even on the opening line

## Overview

`scripts/dependency-exemptions.sh` reads the exemptions of `[advisories]
ignore` in `backend/deny.toml` with awk: it starts reading at the line
`ignore = [` and stops at the next line that begins with `]`. When the list is
written on one line — `ignore = []`, which is how it reads once the last
exemption is dropped — the closing bracket is on the opening line, so the
reader runs on past it, through the rest of `[advisories]` and into the next
sections, until some other line begins with `]` (an array inside
`[licenses]`, say). Every comment line in between that names an advisory id
(`RUSTSEC-…`, `GHSA-…`, `CVE-…`) is then taken for an exemption with no
review date, and `make deny` (and CI's `cargo-deny` job) fails, naming
exemptions that do not exist.

Make the reader end the list where its closing bracket is:

1. An `ignore = [...]` whose `]` is on the same line as the `[` ends the list
   on that line. Entries written on that line, if any (`ignore = [ "RUSTSEC-…" ]`),
   are still read as exemptions, with the review date of the comment block
   above the line, as entries on their own lines are.
2. Check whether the `ignoreGhsas` reader for `frontend/pnpm-workspace.yaml`
   has the same kind of gap with the YAML flow form (`ignoreGhsas: []`, or
   `ignoreGhsas: [GHSA-…]`): if an exemption written that way would be passed
   over silently or misread, handle it the same way; if not, leave it.
3. Add cases to `scripts/dependency-exemptions-test.sh` that fail without the
   fix: an empty one-line `ignore = []` followed by later sections whose
   comments name advisory ids (the run must not report them), and a one-line
   list holding an exemption (it must be read with its block's date).
4. Keep the header comment of the script accurate for what it now reads.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make dependency-exemptions-test` passes, and includes a case with
      `ignore = []` on one line followed by comments naming advisory ids
      in later sections, which reports no exemption.
- [x] It also includes a case with an exemption written inside a one-line
      `ignore = [...]`, read with the review date of its comment block.
- [x] `make check` passes.

### Before merge

(none)
