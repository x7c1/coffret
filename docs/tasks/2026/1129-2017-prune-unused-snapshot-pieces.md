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
branch: task/1129-2017-prune-unused-snapshot-pieces
created_at: 2026-11-29T20:17:13Z
updated_at: 2026-11-29T21:21:09Z
---

# feat(prune): require every piece of the resting checkpoint and trash unused pieces and older checkpoints

## Overview

Checkpoints now write an Index Snapshot as a manifest and the pieces it lists,
and catch-up and restore read both that form and the whole form
(x7c1/coffret#526). `prune` still works as before: its gate (CK-5) checks the
Snapshot it rests on without looking at that Snapshot's pieces, and it deletes
only Journal records and superseded Keyring generations (CK-6, KL-18). So
pieces no manifest uses any more, and checkpoints older than the one `prune`
rests on, stay on Storage forever. This change makes `prune` collect them, and
makes its gate refuse to rest on a checkpoint a reader could not take.

1. **The gate.** Before deleting anything, `prune` confirms that every piece
   the checkpoint it rests on lists is present (by the control-object listing
   under the `piece-` prefix; never listing Containers) and is the piece the
   manifest names (opens under the piece purpose key and matches its digest),
   in addition to what CK-5 already requires. Where the checkpoint `prune`
   would rest on is a manifest with a missing or mismatching piece, `prune`
   refuses with a refusal of its own that names the pieces, and deletes
   nothing. A checkpoint `prune` writes itself before pruning (CK-8) already
   rewrites missing pieces it can reproduce, so a refusal means a piece the
   device cannot reproduce. A resting checkpoint in the whole form has no
   pieces to check.
2. **What it trashes.** After the Journal records and the superseded Keyring
   generations, `prune` trashes, by the same recoverable `trash` it uses for
   them:
   - every piece whose generation (the one in its name) is at or below the
     resting checkpoint's generation and which the resting checkpoint does not
     list. Pieces of a later generation are left alone: another device may be
     about to create a manifest that lists them;
   - every ordinary Index Snapshot (`idx-`, either form) older than the
     resting checkpoint. Do not trash an activation Snapshot under a `head-`
     name unless the rules already let `prune` remove that head object;
     whatever the head-chain rules say about `head-` objects stays as it is.
   Trashing a piece or an older checkpoint that is already gone is not an
   error (another device pruned first). A failure part-way leaves what is
   left for the next `prune`, and `prune` reports what it could not remove the
   way it already reports unremoved records and replicas.
3. **Spec.** Bring CK-5, CK-6 (and FM-12 / FM-16 where they say what may
   remove a piece or an older Snapshot) into line with what the code now does:
   the gate's new condition, what `prune` trashes and what it leaves, and why
   a later generation's pieces are left. State the behaviour the code has; keep
   each statement in one rule and cite rather than restate. `make spec-check`
   (part of `make check`) must pass, and every rule this change makes testable
   names its test.

Out of scope: the Keyring segment writer and its prune of removed segments,
measurement, and removing the code that reads the whole-Snapshot form. The
orphan-cleanup rules (OC) do not change: a piece is a control object, not an
orphan candidate.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] After several checkpoints, `prune` trashes the pieces the resting
      manifest does not list and the older `idx-` checkpoints, and leaves the
      resting manifest's pieces, the head record, and any piece of a later
      generation (test).
- [x] `prune` on a Library whose resting manifest lists a piece missing from
      Storage, or a piece whose digest does not match, refuses and deletes
      nothing (test).
- [x] After `prune`, a device with no Index catches up and restores from the
      resting checkpoint and holds the same Catalog as the device that pruned
      (test).
- [x] A Library that moved from whole Snapshots to the new form loses its old
      whole Snapshots below the resting manifest on `prune` (test).
- [x] The spec rules this change touches pass `make spec-check`, and the full
      gate passes (`make check`).
