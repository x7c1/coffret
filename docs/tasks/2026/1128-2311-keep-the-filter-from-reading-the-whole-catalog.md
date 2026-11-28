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
branch: task/1128-2311-keep-the-filter-from-reading-the-whole-catalog
created_at: 2026-11-28T23:11:01Z
updated_at: 2026-11-28T23:43:10Z
---

# perf(filter): stop reading every Entry for each filter request

## Overview

`GET /api/filter` (`OpenLibrary::filter`,
`backend/crates/apps/coffret-device/src/browse/filter.rs`) reads every Entry
of the Index and normalizes every path on each request, and the explorer
asks it on every keystroke (debounced) and again each time it re-lists while
a filter is on. Against a Library of about a million files
(`make large-measure LARGE_FILES=1000000 LARGE_MEASURE=filter`) a request
takes 2 to 3 seconds. The same queries over paths that were read and
normalized once and kept in memory (`coffret-measure`'s `held.rs`) take
30 to 90 ms for a name, and well under a millisecond for the most recent
books. This change makes the server answer that way. The answers stay what
spec LA-40 to LA-42 says they are, byte for byte; only how they are computed
changes.

1. **Names kept in memory.** The open Library keeps every current Entry's
   path, normalized as `coffret_usecase::filter` normalizes it (the
   `normalize_name` / `NameQuery::matches_normalized_segment` functions),
   together with what the answer needs (its `deposited_at`). A name query
   scans what is kept instead of reading the Index. What is kept is built on
   the first filter request (not at unlock, so opening a Library does not get
   slower) and is thrown away and built again on the next request after the
   catalog changes. Use whatever already tells the server the catalog
   changed (a commit, catch-up or restore applied to the Index); if there is
   no such signal, add a counter the Index bumps when it applies a change,
   and explain the choice in the doc comment. A request that arrives while
   it is being built waits for it rather than building a second copy.
2. **The same question asked again.** When the catalog has not changed
   since the last answer, a filter with the same name and the same n is
   answered with the previous answer, without scanning. One remembered
   answer is enough.
3. **Recent n without reading every Entry.** Add a column to the
   device-local `folder_totals` table
   (`backend/crates/gateway/coffret-sqlite-index/src/schema/`) holding the
   newest `deposited_at` among the files directly in that folder (not at
   any depth), kept up to date wherever `folder_totals` is kept today, and
   filled for an existing Index by a schema migration, the way the table's
   other columns were added. Recent n (alone or within a name, LA-41/LA-42)
   reads the books from that column through an Index query instead of
   grouping every Entry. Files directly under the Library root count
   together as one book, as LA-41 says. `folder_totals` stays out of
   Storage and out of the Index Snapshot: it is built when the catalog is
   built and by the migration, as today.

Do not add an index of names (an n-gram table, FTS5): the scan over what is
kept is the design. Keep `coffret-measure` working; if its in-memory scan and
the server's now share code, have it use the shared code.

Out of scope: the explorer, the listing (`/api/list`), any change to what
LA-40 to LA-42 answer, and the Storage formats.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] The existing filter route tests and the LA-40 to LA-42 tests pass
      unchanged.
- [x] A test builds an Index with files in several folders and at the
      root, with distinct and equal `deposited_at`s, and checks that the
      new Recent n, name, and name-plus-n answers equal
      `filter_library` over all Entries, for several n and limits.
- [x] A test shows the kept names are rebuilt after the catalog changes: a
      filter answered before an Entry is added, renamed or removed answers
      differently after it, and an unchanged catalog answers a repeated
      question from the remembered answer (observable, e.g., through a
      counter of scans or of builds that the test can read).
- [x] The `folder_totals` column is filled by the migration for an Index
      made by the previous schema, and kept right by commit, catch-up and
      restore, with tests at the Index layer.

### Before merge (verified outside the check command)

- [x] Against the existing million-file Library from `make large-seed
      LARGE_FILES=1000000`, `make large-measure LARGE_FILES=1000000
      LARGE_MEASURE=filter` ran in this environment on this change (its
      server migrating that Index on first open), and the PR body carries
      the `GET /api/filter` medians and worsts beside the numbers before
      the change (by name: 2,825 to 2,905 ms; by Recent n, alone or with a
      name: 1,909 to 2,022 ms), with the time of the first request, which
      builds what is kept.
