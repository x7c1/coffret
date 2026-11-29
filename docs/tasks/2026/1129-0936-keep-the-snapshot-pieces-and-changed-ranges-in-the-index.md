---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, schema-design, concept-alignment, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1129-0936-keep-the-snapshot-pieces-and-changed-ranges-in-the-index
created_at: 2026-11-29T09:36:04Z
updated_at: 2026-11-29T10:30:25Z
---

# feat(index): keep the Index Snapshot pieces and the changed ranges in the Index

## Overview

The format now defines an Index Snapshot as a manifest listing immutable
pieces, each holding a contiguous range of Entries in Entry Path order (FM-16,
`coffret-format`'s `snapshot_manifest` and `snapshot_piece`). For a checkpoint
to write only what changed, a device has to know which pieces the last
checkpoint it knows of is made of, and which ranges of the catalog have
changed since. This change gives the device that knowledge and the machinery
to rebuild only the changed pieces. No device writes or reads the new form
yet: switching checkpoint, catch-up and restore over is the next change, so
this one must not change what any operation writes to Storage.

1. **The boundary rule.** A piece ends right after an Entry whose Entry Path
   hash meets a condition, so a boundary depends on that Entry alone and an
   addition or removal elsewhere never moves it. Choose the hash (a keyed or
   plain hash of the canonical path bytes, EP-3; say which and why) and the
   condition so pieces average about 2,000 Entries, with a minimum and a
   maximum Entry count that force or suppress a cut. These are writer
   parameters, not format constants: put them where the pack policy's
   parameters live (or beside them), with a one-line reason each, and test
   that one catalog cuts the same way on every run and that adding a run of
   consecutive paths (one book) changes at most the one or two pieces around
   it.
2. **Index tables.** Add, with a schema migration to the next version:
   - the device's current piece list — for each piece, the Entry Path its
     range starts at, its object name (generation and digest), its Entry
     count, and the checkpoint generation it belongs to — the list of the
     latest manifest this device wrote or adopted. It is device state like
     `folder_totals` (CK-7): never in Storage, never in a Snapshot.
   - the marks of changed ranges: every catalog write (commit applied
     locally, catch-up, restore, rename, removal) marks, in the same
     transaction, the piece range each changed Entry Path falls in, so the
     next checkpoint knows which pieces to rebuild. An Index migrated from
     the previous schema has no piece list; treat that as "every range
     changed" (the first checkpoint in the new form writes everything).
   Keep each table to one concept (schema-design), and state the units.
3. **Rebuilding the marked ranges.** A function (in the usecase layer, behind
   the Index port) that, given the catalog, the current piece list and the
   marks, produces the new piece list: unchanged pieces kept as they are,
   marked ranges recut by the boundary rule and turned into `SnapshotPiece`
   values with their Containers, ready to encode. The result for a catalog
   must equal cutting the whole catalog from scratch by the same rule (a
   property test or an exhaustive small test). Clearing the marks happens
   when a checkpoint is written, which is the next change; expose what it
   will need, and test it at the Index layer.

Out of scope: writing pieces or manifests to Storage, adopting a manifest on
catch-up or restore, rewriting missing pieces, `prune`, and measurement. Do
not change any FM rule; CK-7's statement that a Snapshot carries no device
state already covers the new tables, and the boundary rule is a writer
parameter, so it needs a spec rule only if a reader depends on it (it does
not).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] The same catalog is cut into the same pieces on every run, pieces stay
      between the minimum and maximum Entry counts (except a last piece
      shorter than the minimum), and adding a book's run of consecutive
      paths changes at most two pieces (unit tests).
- [x] The Index keeps the piece list and the marks in new tables added by a
      migration; every catalog write marks the ranges it touches in the
      same transaction, and an Index migrated from the previous schema
      reports every range as changed (Index-layer tests).
- [x] Recutting only the marked ranges gives the same piece list as cutting
      the whole catalog from scratch, for a catalog changed by additions,
      removals and renames (tests).
- [x] No operation writes anything new to Storage: the existing commit,
      checkpoint, catch-up and restore conformance suites pass unchanged
      (`make check`).
