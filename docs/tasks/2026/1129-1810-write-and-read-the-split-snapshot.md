---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, concept-alignment, error-type-design, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1129-1810-write-and-read-the-split-snapshot
created_at: 2026-11-29T18:02:09Z
updated_at: 2026-11-29T19:57:12Z
---

# feat(checkpoint): write the Index Snapshot as a manifest and changed pieces, and read both forms

## Overview

The format defines an Index Snapshot as a manifest listing immutable pieces
(FM-11, FM-12, FM-16, KD-4; `coffret-format`'s `snapshot_manifest` and
`snapshot_piece`), and the Index already keeps the device's current piece list
and the marks of changed ranges, with a function that recuts only the marked
ranges (x7c1/coffret#525).
Nothing writes or reads the new form yet: checkpoints still upload one whole
Snapshot. This change switches the writer and teaches every reader both forms,
so that a checkpoint uploads only the pieces that changed and the manifest.

1. **Checkpoint writes pieces, then the manifest.** At every moment CK-8 names
   that this build implements (after a commit past the threshold, after a
   catch-up that chooses to, before `prune`), the device recuts the marked
   ranges, writes each new piece under its content-derived name
   (`piece-<generation>-<digest>`) by an unconditional write (a duplicate of a
   content-named object is harmless), and only then creates the manifest at the
   head's `snapshot_slot` by conditional create. The manifest's creation is the
   checkpoint: CK-10 and CK-11 keep their meaning, and losing the conditional
   create to a valid manifest (or a valid whole-form Snapshot) of the same head
   is done, not a failure. Once the manifest is written (or found to be the
   same head's), the device records that manifest's piece list as its current
   one and clears the marks it covered, in one Index transaction. A failed
   piece or manifest upload leaves the commit valid and the marks in place, so
   the next qualifying moment writes them (CK-8). An Index with no piece list
   (migrated, or never checkpointed) writes every piece, which is how an
   existing Library moves to the new form on its next checkpoint. The
   manifest's list of live Keyring segments is what the head's record selects;
   while commits still write the whole-Keyring record form, that is the one
   tuple it names (do not change what commits write: that is a later change).
2. **Missing pieces are rewritten.** Before creating the manifest, the
   checkpoint writer lists the piece objects (by name prefix, the listing x7c1/coffret#519 and #521 added for
   control objects; it must not list Containers) and
   rewrites, under the same name, any piece the new manifest points to that is
   absent — a kept piece whose range is unchanged is derivable from the
   catalog. It never rewrites a piece it cannot reproduce exactly (a range its
   catalog no longer holds as the piece did).
3. **Catch-up and restore read both forms.** The walk down the checkpoint
   candidates (CK-9, RV-1) accepts a whole-form Snapshot or a manifest under
   both `idx-` and `head-` names. A manifest is a valid candidate only when
   every piece it lists is found, opens under the piece purpose key, matches
   the digest the manifest gives it, and the pieces together satisfy FM-16's
   reader checks (path order, no overlap, consistent Containers across pieces);
   a manifest that fails any of these is stepped over like any other invalid
   candidate (CK-9), with a length past a ceiling handled as FM-11 and CK-9
   say. Read the pieces one at a time; do not assemble the whole Library into
   one buffer when the format lets you avoid it, and keep CK-12's budgets
   meaning what they say. Adopting a manifest records its name as the adopted
   checkpoint (CK-9) and sets the device's current piece list to the manifest's,
   with no marks, so the next checkpoint reuses those pieces. Adopting a
   whole-form Snapshot leaves the device with no piece list (everything
   changed), as today's migrated Index does.
4. **Spec.** Bring CK-8, CK-9, CK-10, CK-11 and RV-1 (and any FM rule's
   "not yet implemented" note this change implements) into line with what the
   code now does: the order pieces-then-manifest, the rewrite of missing
   pieces and its limit, which candidates are valid, and what a device records
   on adopting each form. State the behaviour the code has; do not add or drop
   behaviour beyond what this task describes. Keep each statement in one rule
   and cite rather than restate. `make spec-check` (part of `make check`) must
   pass, and every rule this change makes testable names its test.

Out of scope: `prune` collecting unused pieces and old manifests and its gate
(CK-5, CK-6 — the next change; leave `prune` working on whatever it works on
today, and do not let it delete pieces), the Keyring segment writer, the
Snapshot at epoch activation where it is not implemented today, and
measurement. Keep the old-form decode in its own module and fixtures as it is
(it is removed later, after the person's Library has moved).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A checkpoint after one small commit on a Library that already has a
      manifest uploads only the pieces whose ranges changed plus the
      manifest; untouched pieces are not uploaded again (test against the
      in-memory or MinIO object store counting writes by object name).
- [x] A Library written with whole-form Snapshots opens, catches up and
      restores, and its next checkpoint writes the new form, after which
      another device catches up from the manifest and holds the same catalog
      (tests, including the conformance suites).
- [x] Losing the manifest's conditional create to the same head's manifest is
      reported as done, and anything else at the slot as corruption (CK-11
      tests for the new form).
- [x] A piece the newest manifest points to that is missing from Storage is
      rewritten by the next checkpoint under the same name (test).
- [x] A manifest with a missing piece, a piece whose digest does not match,
      or pieces that break FM-16's reader checks is stepped over and the walk
      takes the next older candidate (tests).
- [x] Adopting a manifest sets the device's piece list to it with no marks;
      adopting a whole-form Snapshot leaves every range changed (Index-layer
      tests).
- [x] The spec rules this change touches pass `make spec-check`, and the full
      gate passes (`make check`).
