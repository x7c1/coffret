---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, concept-alignment, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && ! grep -rn "JournalRecord<" backend/crates --include=*.rs'
assignee: null
branch: task/1202-0637-docs-and-structure-before-release
created_at: 2026-12-01T21:37:02Z
updated_at: 2026-12-01T22:10:45Z
---

# refactor: bring the Keyring docs up to segments and tidy what the segment work left

## Overview

Several documents and modules have fallen behind the move to Keyring segments
and the removal of the old Snapshot and record forms. None of these changes
alter behaviour. They are grouped here because each restores agreement
between the code, its docs and the spec after the same piece of work.

**Documents**

1. **The Keyring concept doc has not caught up with segments**
   (`docs/concepts/keyring/README.md`, its Collocations):
   - *supersede* does not say that a superseded segment is one that is no
     longer live;
   - *replicate* and the Journal entry speak of a single Keyring where
     records now add and remove segments;
   - there is no entry for *replace*;
   - *rebuild* is used in two senses, RV-8's and FM-17's.

   Bring the Collocations in line with `docs/spec/keyring-lifecycle/` and
   FM-15/FM-17, and keep the two senses of *rebuild* apart (by distinct
   wording or an explicit note).
2. **The docs of `EntryFetchOutcome::short` and `EntryFetchOutcome::of` are
   stale** (`backend/crates/domain/coffret-usecase/src/fetch/entry_fetch.rs`).
   A fetch now opens Containers with the envelopes this device keeps (KL-19),
   and it carries the catch-up's finding. Make the docs say so.
3. **No rule defines the freeze preview's answer.** `GET /api/freeze` has
   none, while the delete preview (LA-46) and the move preview (LA-30) do.
   Add one to `docs/spec/loopback-access/README.md` that describes the
   current answer: its fields and their meaning, what it counts, and how it
   reports files it would refuse (EP-6). Name the new rule ID from the
   route's tests. Describe only what the code does now.
4. **The doc summary of `prune_journal` leaves out CK-6's conditions**
   (`backend/crates/domain/coffret-usecase/src/prune/run.rs`): that the
   Snapshot is ordinary, and that its pieces are at or below the head. Add
   them.
5. **CK-8's Form does not record a future hazard.** If an activation
   Snapshot were ever written as a manifest, prune would discard the pieces
   it lists that the resting manifest does not
   (`backend/crates/domain/coffret-usecase/src/prune/snapshot_disposal.rs`).
   No code writes activation Snapshots yet, so this cannot happen today. Add
   a note to CK-8's Form in `docs/spec/checkpoint-and-prune/README.md`, so
   the piece handling is decided together with CK-6 when activation
   Snapshots are written. Do not change what CK-8 requires.

**Structure**

6. **Remove the type parameter `K` from `JournalRecord<K>`, and from
   `body::read`/`write`** (`coffret-model/src/journal_record/mod.rs`,
   `coffret-format/src/control/journal_record/body.rs`). It existed so
   that two record forms could share one type, and only one form is left.
   In the same change, fix a naming mismatch:
   `coffret-format/src/control/journal_record/segments.rs` holds the encode
   and decode of the whole record, not only of segments; rename or move it
   so its name matches what it holds. No `JournalRecord<` may remain
   (gated in `check_command`). The encoded bytes must not change: the
   existing format tests and fixtures must pass untouched.
7. **Three cases in `merges.rs` repeat the same fixture code**
   (`backend/crates/domain/coffret-usecase/src/commit_conformance/segments/merges.rs`):
   each commits four elements in one batch with its own copy. Extract one
   helper and use it in all three.
8. **`commit/catch_up.rs` is 977 lines**, about 680 without tests
   (`backend/crates/domain/coffret-usecase/src/commit/catch_up.rs`). Split
   adopting a checkpoint from scanning the candidates into modules of their
   own under `commit/catch_up/`. This is a pure move: no behaviour change,
   and docs move with their items.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `JournalRecord` has no type parameter, and no `JournalRecord<`
      remains under `backend/crates` (grep gate in `check_command`). The
      existing record encode/decode tests and fixtures pass unchanged.
- [x] The file holding the whole record's encode and decode is named for
      what it holds.
- [x] `merges.rs`'s three four-element cases use one shared fixture helper.
- [x] `commit/catch_up.rs` is split so that adopting a checkpoint and
      scanning the candidates live in separate modules; the catch-up tests
      pass unchanged.
- [x] A loopback-access rule describes the freeze preview's answer, and a
      route test names it (`make spec-rule-ids` passes).
- [x] CK-8's Form notes how an activation Snapshot written as a manifest
      would interact with prune's handling of pieces. The Keyring concept
      doc's Collocations cover segments (supersede, replicate, Journal,
      replace) and keep the two senses of *rebuild* apart. The docs of
      `EntryFetchOutcome::short`/`of` and `prune_journal` match the code.
      `make spec-citations` passes.
