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
branch: task/1129-2135-write-keyring-segments
created_at: 2026-11-29T21:35:25Z
updated_at: 2026-11-30T00:09:29Z
---

# feat(keyring): commit only the Keyring segment a batch adds, and check replicas by listing and digest

## Overview

The format already defines the Keyring as live segments (FM-15 record fields
`keyring_added` / `keyring_removed`, FM-16 manifest segment list, FM-17,
KL-20), and devices keep every Container's envelope in the Index
(x7c1/coffret#522), so fetch no longer reads the key table. But every commit
still writes the whole-Keyring record form (schema 4) and a new Keyring
generation holding every Container, so a commit's Keyring upload grows with
the Library rather than with the batch. This change switches the writer to
segments.

1. **Commit writes the segment it adds.** A commit that adds Containers
   writes one new segment holding the elements of the Containers it adds
   (replicas, individual nonces, write and read back before the Journal
   commit, as today per segment), and a record of schema 6 carrying
   `keyring_added` / `keyring_removed`. A commit that adds no Container writes
   no Keyring object and adds no segment (generation 0 excepted, as FM-15
   says). The set of live segments after a record is the one before it with
   the record's lists applied (KL-20); keep it in the Index next to the
   envelopes, so a commit and a catch-up know it without reading Storage.
   The Library's existing whole Keyring generation is read as one live
   segment and is not rewritten just to split it.
2. **Rebuilding segments within a commit.** Writer parameters (beside the
   pack policy's, each with a one-line reason): a segment's element cap
   (initially 4,096), the count of segments under half the cap past which
   they are merged (initially 16), and rebuilding a segment more than half of
   whose elements are no longer current. A merge or rebuild is carried by the
   same record as added and removed segments. A key-lost marker (KL-7) is a
   replacement of the segment holding that Container, carried the same way.
3. **The pre-write check by listing and digest.** Before each commit, confirm
   from the control-object listing (never listing Containers) that every
   replica of every live segment is present. The device records, for each
   replica whose content it read and verified, the digest the provider
   reports in the listing; a replica whose listed digest is unchanged is not
   read again. A replica seen for the first time, one whose digest changed,
   one a merge needs, and every replica on a provider that reports no digest
   are read as today. Missing or invalid replicas are repaired before writing
   as today, and the write is refused when they cannot be (KL-11, KL-16): a
   device at the head can rewrite a segment's current elements from its own
   envelopes; a segment that lost every replica is replaced by a new segment
   holding its current elements.
4. **Readers and checkpoints.** Catch-up, restore and fetch read the live
   segments a record or a manifest names; a manifest may now list more than
   one live segment, so remove the step-over and corruption handling that
   treated more than one live segment as unreadable (CK-9 and CK-11
   sub-items about "more than one live segment"), and let a checkpoint's
   manifest carry the live segment list. The gate of `prune` (CK-5) keeps
   requiring a complete replica set of every live segment; disposing of
   removed segments' objects is the next change, so `prune` must not delete
   a live segment's replica and need not yet trash removed ones.
5. **Spec.** Bring the rules this changes into line with what the code now
   does: FM-15, FM-16, FM-17, KL-20 (drop their "not yet implemented" notes),
   CP-2, CP-8, CP-9, CP-10 (the digest binds the segment, not the complete key
   table), KL-2, KL-6, KL-7, KL-9, KL-11, KL-13, KL-15, KL-16, CK-3, CK-9,
   CK-11, RV-2, and the Keyring concept doc's present tense. State the
   behaviour the code has; keep each statement in one rule and cite rather
   than restate. `make spec-check` must pass and every rule this makes
   testable names its test.

Out of scope: `prune` trashing removed segments and its full read of live
segments (the next change), measurement, Master Key rotation, and removing
the code that reads the whole-Keyring record form and whole Snapshots (kept in
its own module and fixtures).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A commit that adds one Container to a Library of many writes one
      segment holding that Container's element only (replica count as
      configured) and a schema-6 record; a commit that adds none writes no
      Keyring object (tests counting writes by object name).
- [x] A Library whose Keyring is a single whole generation opens, commits in
      the new form without rewriting that generation, and another device
      catches up and fetches every Container (tests, including the
      conformance suites).
- [x] The pre-write check reads no replica whose listed digest is unchanged
      since it verified it, reads it when the digest changed, and reads every
      replica on a store that reports no digest (tests).
- [x] A missing replica is rewritten before the commit; a segment with every
      replica lost is replaced by a segment of its current elements carried
      in the record; merging small segments and rebuilding a mostly
      non-current one are carried by one record (tests).
- [x] A manifest listing several live segments is adopted by catch-up and
      restore (tests).
- [x] The spec rules this change touches pass `make spec-check`, and the full
      gate passes (`make check`).
