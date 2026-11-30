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
branch: task/1130-1805-prune-removed-keyring-segments
created_at: 2026-11-30T18:02:00Z
updated_at: 2026-11-30T18:55:48Z
---

# feat(prune): trash the Keyring segments a record removed while an older one stays live

## Overview

Commits now write only the Keyring segment a batch adds, merge and rebuild
segments, and replace a segment when a Container's key is recorded as lost
(x7c1/coffret#528). A record that does so adds a new segment and removes the
generations it replaces, so the live segments are no longer every generation
from the oldest live one up. `prune` still disposes only of the generations
below the oldest live segment the resting Snapshot records
(`superseded_below` and `dispose_of_superseded` in
`backend/crates/domain/coffret-usecase/src/prune/run.rs`). A segment a record
removed above the oldest live one therefore stays on Storage forever. KL-18
names this as not yet implemented.

This change makes `prune` dispose of those segments too.

1. **What it trashes.** In the first Master Key epoch, after every eligible
   Journal record is gone (as now), `prune` trashes every replica of every
   Keyring generation that is at or below the resting checkpoint's head
   generation and is not one of the live segments that checkpoint records.
   This includes everything the current rule trashes (below the oldest live
   segment) and adds the removed segments between and above the live ones.
   The live segments are never touched. Generations above the head are left
   alone: another device may be writing a candidate there that a later record
   commits. Confirm from the format spec (FM) and the commit code how a
   Keyring generation number relates to the Journal generation of the record
   that commits it; if the head is not the right upper bound, use the bound
   that leaves every possibly-uncommitted candidate alone and say why in the
   PR. Every set listed under a disposable number goes, whatever its
   digest, for the reason the existing doc comment gives (KL-14). A Library
   past its first epoch still keeps every generation (rotation is not
   implemented).
2. **The gate stays as it is.** CK-5 already requires that the resting
   Snapshot records exactly the head's live segments and that each live
   segment's replica set is complete (`shortfall` over the committed
   Keyring). Confirm that this holds for a Keyring of several segments, and
   add a test if none covers a gate over more than one live segment.
3. **Reporting.** Removed segment replicas are reported the same way the
   superseded generations below the oldest live one already are (the
   `removed_replicas` / `unremoved_replicas` of the outcome, and the CLI's
   "superseded Keyring replica(s)" wording). A replica that is already gone is
   not an error; one the provider will not trash is reported and left for the
   next `prune`.
4. **Spec.** Remove the "not yet implemented: … of a segment a record removed
   while an older one stays live" clause from KL-18 and state the disposal the
   code now does, including why generations above the head are left. Update
   CK-6 and any FM / KL rule that says what `prune` may dispose of, so each
   statement lives in one rule and the others cite it. `make spec-check`
   (part of `make check`) must pass, and every rule this change makes testable
   names its test.

Out of scope: the measurement of the Keyring transfer, removing the code that
reads the whole-Snapshot or older record forms, Master Key rotation, and the
orphan-cleanup rules (OC): a removed segment was committed, so it is
superseded, not an orphan (KL-12). No Storage format changes.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] After commits that merge or replace Keyring segments so that a removed
      segment's generation sits above the oldest live one, `prune` trashes
      every replica of the removed generation and leaves every replica of each
      live segment (test).
- [x] `prune` leaves the replicas of a Keyring generation above the head
      (an uncommitted candidate) (test).
- [x] After `prune`, a device with no Index catches up and restores from the
      resting checkpoint, opens every current Container, and holds the same
      Catalog as the device that pruned (test).
- [x] Where an eligible Journal record could not be removed, no Keyring
      generation is disposed of, removed segments included (test).
- [x] The spec rules this change touches pass `make spec-check`, and the full
      gate passes (`make check`).
