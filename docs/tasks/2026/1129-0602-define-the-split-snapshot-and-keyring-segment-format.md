---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, schema-design, spec-alignment, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1129-0602-define-the-split-snapshot-and-keyring-segment-format
created_at: 2026-11-29T06:02:50Z
updated_at: 2026-11-29T07:35:15Z
---

# feat(format): define the Index Snapshot manifest and pieces, and Keyring segments

## Overview

Two Storage costs grow with the size of the whole Library rather than with
what changed:

- An ordinary Index Snapshot (FM-16) is one control object holding every
  current Entry, about 110 bytes each, so a checkpoint uploads the whole
  catalog (about 110 MB at a million Entries) whatever was added, and the
  512 MiB ceiling of FM-11 is the ceiling of a Library.
- A Keyring generation (FM-17) holds the key table of every current
  Container, and each commit writes and reads it back in full.

Both are being replaced, in this order of PRs: this one defines the new
**format** (encoding, decoding, the spec's format rules, interop fixtures);
later PRs add the Index tables, switch the writers and readers, and extend
`prune`. This PR is the only one that changes the Storage format, so every
format change of both features lands here at once and the payload schemas
move once.

### What the new format is

1. **Index Snapshot pieces.** A new control-object kind (a new kind byte in
   FM-11) with a purpose key of its own (a new info string in KD-4). A piece
   holds a contiguous range of Entries in Entry Path order (EP-3) and is
   never rewritten after it is made. It is self-contained: it carries its
   own table of the Containers its Entries belong to (no index into a
   Library-wide table), and a Container whose Entries span two pieces
   appears in each with identical content; a reader refuses a disagreement
   between them. A reader verifies that a piece's Entries are in path order
   and fall inside the range the manifest gives it.
2. **The manifest.** The ordinary checkpoint at `idx-<generation>` (the
   `snapshot_slot`, CK-10) becomes a manifest: the checkpoint it stands at
   (CK-1 to CK-3), the Library name as FM-16 carries it today, and the list
   of pieces — for each, the Entry Path its range starts at, the piece's
   object name, the digest of its content, and its Entry count. A reader
   verifies that the list is in path order and the ranges do not overlap.
   The manifest also carries the list of **live Keyring segments** (below)
   in place of today's single Keyring tuple. Decide whether the activation
   Index Snapshot (kind `0x04`) becomes a manifest too or keeps its whole
   form, and write the reason in the PR body; whichever it is, CK-9's rule
   that a `head-` object whose header says activation is a checkpoint
   candidate keeps working.
3. **Piece names.** A new role in FM-12's table. The name carries the
   generation of the checkpoint that first wrote the piece and a digest of
   its content, so the same content has one name and a listing can tell
   which pieces exist without opening them. A piece listed twice under one
   name is not a fault (as KL-14 has it for a Keyring replica): either copy
   that is valid is the piece. Define the name's spelling the way FM-12
   spells the others (decimal with no leading zeros, lowercase hex).
4. **Keyring segments.** A segment is a Keyring object with today's name and
   FM-17 payload; what changes is its range: it holds the elements of the
   Containers one commit added rather than every current Container.
   - A Journal record (FM-15) carries the adoption tuples (generation,
     replica count, set digest) of the segments the commit **added**, and
     the segments it **removed**, in place of today's single
     `keyring_generation` / `keyring_replica_count` / `keyring_set_digest`.
     A commit that adds no Container adds no segment.
   - The key table is the union of the live segments. A reader refuses a
     live set in which one current Container appears in two segments.
     Elements of Containers that are no longer current may remain in a
     segment and are ignored. Write the rule that the live segments together
     cover every current Container exactly once (KL-7's obligation).
5. **Reading the old form.** A reader still takes today's forms: a whole
   Index Snapshot of schema 4 or 5, and a record (and Snapshot) carrying one
   Keyring tuple, which reads as "the live segments are this one". Keep the
   decoding of the old forms in modules and fixtures of their own, apart
   from the new form's, so that a later PR can delete them in one piece (the
   old form is read only to migrate an existing Library). A decoded old
   form and a decoded new form reach the caller as the same domain values
   where they mean the same thing.

### Decisions this PR makes

Decide these in the spec, and write the chosen form and the reason in the PR
body:

- **The digest in a piece's name.** A digest of the plaintext would let the
  Storage provider confirm a guess at a piece's content. Prefer a keyed hash
  under a key derived from the Master Key (a new KD-4 purpose), and say how
  a rotation (a new epoch) affects it.
- **What a piece's header and payload carry** so that old-epoch cleanup
  (MR-3) can classify a piece from its plaintext header alone, as it does
  every other control object.
- **How a record spells the removed segments** — by generation alone, or by
  the full adoption tuple.
- **The form of a key-lost marker in a segment world**: a Container appears
  in one live segment only, so turning its envelope into a marker means the
  commit writes a replacement for the segment that holds it (adding the new
  segment and removing the old one). State this in the format rules as far
  as the format needs it.
- **How a commit replaces a segment that lost every replica** — it adds a
  new segment with the current elements and removes the lost one. The gate
  that admits such a commit (KL-16 asks for a complete set) is a behaviour
  rule; write the format's half here (a record can add and remove segments
  in one commit) and leave the gate's wording to the writer PR, noting it in
  the PR body.

### Spec rules

Update the format and key rules the change defines: FM-11 (the new kind,
its ceiling, and the manifest's ceiling), FM-12 (the piece role and name),
FM-13 (the piece's generation and epoch), FM-15 (the record's Keyring
fields), FM-16 (the manifest and the piece payloads), FM-17 (a segment's
range; the digest rule is unchanged), KD-4 (the new purposes), and the
definitions in `docs/spec/keyring-lifecycle/` of what a Keyring and its
key table are (live segments, the union, the exactly-once rule). Raise the
payload `schema` numbers once, for every payload this changes. Rules that
describe what a commit, checkpoint, catch-up, restore or `prune` **does**
(CP-8 to CP-10, CK-5, CK-6, CK-8 to CK-11, KL-11, KL-13, KL-18, RV-1, RV-2,
RV-7, RV-8, MR-3) change in the later PRs that change that behaviour; this
PR may add a sentence to them only where the format change would otherwise
make them wrong, and must not change what any device does.

The concept docs under `docs/concepts/` that define the Index Snapshot and
the Keyring get the manifest, piece and segment vocabulary.

Out of scope: the Index tables of pieces and changed ranges, the boundary
rule (the path-hash cut and the target size are writer parameters, not
format constants), switching commit, checkpoint, catch-up, restore or fetch
to the new form, `prune`, and measurement. The usecase layer keeps writing
today's forms until the writer PR; the encoders it uses stay available for
that, next to the old-form decoders.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A piece and a manifest round-trip through encode and decode in
      `coffret-format`, and the decoder refuses: a piece whose Entries are
      out of path order or outside its range, two pieces that disagree on a
      shared Container, a manifest whose pieces are out of order or overlap,
      a piece presented under a name of another role, and a header kind the
      name does not admit (unit tests).
- [x] A Journal record carrying added and removed segments round-trips, a
      live-segment list naming one current Container in two segments is
      refused, and an element of a Container that is not current is ignored
      (unit tests).
- [x] A record and a whole Index Snapshot in today's form (one Keyring
      tuple, `schema` 5) still decode, through modules of their own, into
      the same domain values the new form gives (one live segment), and
      their fixtures sit apart from the new form's (unit tests).
- [x] The interop fixtures cover a piece, a manifest, and a record with
      added and removed segments, and `make interop` (run by `make check`)
      verifies them.
- [x] The new and changed FM, KD and KL rules exist in `docs/spec/`, every
      `(Form: test)` rule names a test, and the spec checks pass
      (`make check` runs `spec-rule-ids` and `spec-citations`).
- [x] The field-number registry gives every new field a number, and the
      field-numbers guard passes (`make check` runs it).
