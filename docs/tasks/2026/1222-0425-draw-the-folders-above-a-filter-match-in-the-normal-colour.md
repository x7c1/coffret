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
branch: task/1222-0425-draw-the-folders-above-a-filter-match-in-the-normal-colour
created_at: 2026-12-21T19:25:01Z
updated_at: 2026-12-21T19:39:14Z
---

# fix(web): draw the folders above a filter's matches in the normal colour

## Overview

While a filter is on, the explorer's tree shows the rows the filter kept and,
open above them, the folders those rows stand under. Those path folders are
marked `above: true` (`frontend/packages/apps/web/src/tree.ts`, the
`TreeRow` field and where `treeRows` sets it) and `TreeTable` draws their
names in `COLOR.faint` (`frontend/packages/apps/web/src/TreeTable.tsx`, the
name's `color`, the `folder.above === true` branch), while the matched rows
are drawn in `COLOR.text`. To a person looking at the tree, the difference in
weight between a matched book and the folder above it reads as a distinction
whose rule they cannot see. Draw the path folders in the same normal colour as
every other row. (The size column's `COLOR.faint` for every folder row is a
separate thing and stays.)

Keep unchanged the colours of everything else that is deliberately dimmed or
tinted: a row being moved (`row.moving`), a folder the Library does not hold
yet or a stranded one (`prospective` / `stranded`), the folder of a book whose
freeze has not committed, and a file that cannot be opened.

Whether the `above` mark stays on `TreeRow` is up to the implementation: keep
it if something still needs to tell a path folder from a matched one (tests
and `tree.test.ts`'s rendering of rows use it), drop it if nothing does. Update
the doc comments that say these folders are "dimmed" (`TreeTable`'s doc,
`TreeRow.above`'s doc, and any other under `frontend/packages/apps/web/src/`
— grep for "dimmed" next to "filter") and the test in
`frontend/packages/apps/web/src/filteredTree.test.tsx` that expects
`COLOR.faint` for `folder:comics` and `folder:novels/スターフォール`. Check
`docs/` for prose that says the path folders are dimmed; the spec (LA-40 to
LA-42) does not describe their colour and needs no change.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `filteredTree.test.tsx` expects the folders above a match
      (`folder:comics`, `folder:novels/スターフォール`) to be inked in
      `COLOR.text`, the same as the matched rows.
- [x] Existing tests that pin the colours of a moving row, a folder not in the
      Library, a stranded folder, an uncommitted freeze's folder and a file
      that cannot be opened still pass unchanged under `make check`.

### Before merge (verified outside the check command)

- [x] In the explorer served by `make local`, with a name filter that matches
      books a few folders deep, a headless-Chromium screenshot shows the
      folders above the matches in the same colour as the matched rows; the
      observation is recorded in the PR.
