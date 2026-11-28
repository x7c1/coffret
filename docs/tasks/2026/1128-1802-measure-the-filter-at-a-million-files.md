---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1128-1802-measure-the-filter-at-a-million-files
created_at: 2026-11-28T18:02:31Z
updated_at: 2026-11-28T22:40:40Z
---

# test: measure the filter against a Library of a million files

## Overview

`make large-seed` and `make large-measure` (`scripts/large.sh`,
`backend/crates/apps/coffret-fixtures/src/large.rs`,
`backend/crates/apps/coffret-measure/`) measure the explorer against a
Library of about 100,000 files. The filter (`GET /api/filter`, spec LA-40 to
LA-42, `backend/crates/apps/coffret-device/src/browse/filter.rs`) reads every
Entry of the Index on every request and matches in memory. Before deciding
how to make it read less, we need its numbers at about a million files, and the
numbers of the shape it may move to. This change adds what produces them. It
changes no product behaviour: the filter, the server and the explorer answer
exactly as before.

What to add:

1. **A Library of about a million files.** Let `make large-seed` create one
   about ten times the size of today's, opt-in through a variable (for
   example `LARGE_FILES=1000000` or a scale factor), with the same shapes as
   today's layout (more series, authors, magazine years and the like; the
   largest folder may stay at a few thousand rows). The 100,000-file layout
   stays the default, and `make large-seed` without the variable writes the
   same Library as today. Keep the two sizes from mixing: either a directory
   of its own per size under `.tmp/`, or the seed recording its size and
   `seed` / `measure` refusing a size that differs from the one recorded,
   with a message saying how to proceed. The million-file layout is described
   in `large.rs` like the default one, with unit tests of its shape that
   `make check` runs (for example that it holds about a million files) but
   that do not write the files.
2. **Timings of today's `/api/filter`.** `make large-measure` times
   `GET /api/filter` against the running server as the explorer asks it: by
   a name (one that matches many Entries, one that matches a few, one that
   matches none), by Recent n (5 and 50), and by both together. Median and
   worst of several runs, in milliseconds.
3. **Timings of the in-memory shape.** In `coffret-measure`, time the same
   name queries and Recent n over names that were read and normalized once
   (NFKC, case-folded, split into segments, held in memory), so that each
   query is only the scan over what is held: the time to build what is held,
   once, and the median and worst of a query over it. Use the same matching
   as `coffret_usecase::filter` so the answers are the same; a unit test over
   a small hand-built input checks that the in-memory shape returns the same
   rows as `filter_library`.
4. **A way to take only the filter measurements.** The tree's `↓` against a
   million files is not needed; let `make large-measure` skip the browser
   part through a variable (for example `LARGE_MEASURE=filter`), so the
   filter numbers can be taken where no browser runs. Without the variable it
   measures what it measures today, plus 2 and 3.
5. **Documentation** in `docs/guides/environments.md` (the large Library
   section and the targets table): the variables, where the million-file
   Library lives, how much disk and time its seed took on the machine it was
   run on, and how to remove it.

Keep the targets out of `make check`, as today.

Out of scope: any change to `GET /api/filter`, the Index schema, the
explorer, or spec LA-40 to LA-42.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] The million-file layout in `large.rs` has unit tests of its size and
      shape that run without writing files, and the 100,000-file layout's
      existing tests still pass unchanged.
- [x] A unit test in `coffret-measure` (or the crate the in-memory shape
      lives in) checks that the in-memory name match and Recent n return the
      same rows as `coffret_usecase::filter::filter_library` over a small
      hand-built input.

### Before merge (verified outside the check command)

- [x] `make large-seed` with the million-file variable, then
      `make large-measure` (the filter part alone is enough), ran in this
      environment, and the PR body carries the report: the entry count, the
      seed's time and disk use, and the median and worst of each `/api/filter`
      timing and each in-memory timing, with the machine they ran on.
- [x] `make large-seed` without the variable still creates the 100,000-file
      Library as before (or refuses cleanly against a recorded size), shown in
      the PR body.
