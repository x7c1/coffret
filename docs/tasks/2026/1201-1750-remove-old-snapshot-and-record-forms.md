---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1201-1750-remove-old-snapshot-and-record-forms
created_at: 2026-12-01T08:41:41Z
updated_at: 2026-12-01T09:52:51Z
---

# feat(format)!: stop reading the whole-Library Snapshot and the whole-Keyring record forms

## Overview

The Index Snapshot is now written as a manifest and pieces, and a Journal
record now carries the Keyring segments it adds and removes (record schema 6).
Readers still accept the two forms that came before, so that a Library written
by an earlier build could be opened and moved forward:

- the **whole-Library Snapshot**: one Index Snapshot object carrying every
  Entry (FM-16's older form; `index_snapshot_payload.rs` and its callers in
  catch-up and restore, CK-9 and RV-1);
- the **whole-Keyring record**: a record of schema 4 or 5 that carries one
  committed Keyring tuple (`keyring_generation`, `keyring_replica_count`,
  `keyring_set_digest`) in place of the added/removed segment lists (FM-15's
  "whole-Keyring form").

A Library moves to the new forms once a current build commits once and
`prune` runs (the head becomes a schema-6 record, a manifest checkpoint is
written, and the old records and the old Snapshot are trashed). Libraries in
use have moved, so this change removes the reading of the old forms.

1. **Format (Rust).** Remove the decoding of the whole-Library Snapshot payload
   and of the whole-Keyring record fields, with their fixtures and tests. A
   record below schema 6, and a whole-Library Snapshot, are refused through the
   existing unsupported-schema / malformed-object rejection paths with an error
   that says the object is in a form this build no longer reads. Do not add a
   new CLI exit code or HTTP response shape: reuse what a too-old or unknown
   form already maps to, and say in the PR which error it is. Raise the lowest
   record schema a reader accepts accordingly (`LOWEST_READ_SCHEMA` in
   `coffret-format`'s journal record module).
2. **What stays.** A Keyring generation written before segments existed (one
   segment holding every Container of the Library at that time) is an ordinary
   segment object and keeps being read as one live segment; production
   Libraries carry one. Keep that path, and keep any test that commits beside
   such a segment, rewritten if it builds the segment through a removed record
   form. The activation Snapshot is a manifest already; keep it.
3. **Callers.** Remove the branches in the usecase (catch-up, restore, commit,
   prune, the Index's handling of a checkpoint that is not a manifest) and the
   model (`KeyringSelection` / `LiveKeyringSegments` constructors for the
   whole form, `SnapshotContent` or `IndexCheckpoint` variants that only the
   old form produced) that exist only to read the old forms. A catch-up or
   restore that meets an old-form object fails with the error from 1 rather
   than misreading it.
4. **Interop and TypeScript.** Remove the old forms from the interop generator
   and verifier (`coffret-interop`) and from the TypeScript format package
   (`frontend/packages/domain/format`) if it decodes them, so both sides agree.
5. **Measurement tools.** `coffret-transfer` and any other app that names the
   old Snapshot object by its own kind keep working against a Library in the
   new forms; drop what only handled the old one.
6. **Spec.** Remove from FM-15, FM-16, CK-9, RV-1 and any other rule the text
   that describes reading both forms or moving a Library from the old one, and
   state instead that a reader refuses a record below schema 6 and a
   whole-Library Snapshot. Keep each statement in one rule and cite it from the
   others. Keep FM-17's statement that a generation written before segments is
   read as one live segment.

Out of scope: Master Key rotation, the measurement figures, and any Storage
format change beyond no longer reading the old forms (nothing is written
differently).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A record of schema 4 or 5, and a whole-Library Index Snapshot, are
      refused by the decoder with the existing rejection error, and no code path
      reads either form (tests in the format crate).
- [x] A catch-up and a restore that meet an old-form head or Snapshot fail with
      that error and leave the Index unchanged (test).
- [x] A Library whose live Keyring includes a segment written before segments
      existed still commits, catches up, restores and prunes (existing or
      rewritten conformance test).
- [x] The Rust and TypeScript interop suites agree on the remaining forms.
- [x] The spec rules this change touches pass the spec checks, and the full
      gate passes (`make check`).
