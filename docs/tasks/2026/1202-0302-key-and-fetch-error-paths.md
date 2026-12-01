---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, error-type-design]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1202-0302-key-and-fetch-error-paths
created_at: 2026-12-01T18:02:26Z
updated_at: 2026-12-01T19:00:00Z
---

# fix: report old Snapshots, Keyring gaps found on join, and unopenable Container handles the way the rules say

## Overview

Three error paths around the Keyring and fetch do not do what the spec and the
rest of the code do. Each is small; they share the rule that a refusal or a
finding reaches the person in the form the Library's state calls for, rather
than as a generic corruption or a log line.

1. **A whole-Library Snapshot is reported as corruption, not as a Library that
   predates this format.** Since the old forms stopped being read, a Snapshot
   of schema below 6 is refused by `coffret-format` as
   `Error::UnsupportedIndexSnapshotSchema`
   (`backend/crates/domain/coffret-format/src/control/snapshot_manifest/decode.rs`).
   Catch-up wraps that refusal as
   `CommitError::CorruptControlObject { fault: ControlObjectFault::Unopenable(..) }`
   (`backend/crates/domain/coffret-usecase/src/commit/catch_up.rs`,
   `adoptable`), so the server answers `unverified` and the CLI a corruption
   kind. A Journal record below the lowest schema this build reads
   (`FormatError::UnsupportedJournalRecordSchema`) is answered
   `library_predates_format` instead, in both
   `backend/crates/apps/coffret-server/src/api_error/from_error.rs`
   (`from_commit`) and `backend/crates/apps/coffret-cli/src/answer/failure.rs`.
   Make catch-up and restore answer an old-form Snapshot the same way as an
   old-form record: `library_predates_format` over HTTP and on the CLI. Reuse
   the existing `library_predates_format` kind; add no new CLI kind, exit code
   or HTTP response shape. Whether the error stays wrapped in
   `CorruptControlObject` (and the mappings look through it) or reaches the
   mapping as a `Format` error is the implementer's choice; say in the PR
   which, and why. Cover catch-up and restore (join) with tests that assert the
   kind each layer answers (`snapshot_schema_tests.rs` already builds a
   whole-Library Snapshot).

2. **A Keyring gap found by the catch-up that join, or opening a Library that
   has no name yet, runs reaches only a warn log.**
   `backend/crates/apps/coffret-device/src/join_library/name_from_catalog.rs`
   and `backend/crates/apps/coffret-device/src/open_library/named.rs` run a
   catch-up to read the Library's name. That catch-up keeps the Container
   envelopes it read, so the next fetch opens with the envelopes it holds and
   does not read the replica again, and the KL-15 notice that a replica is
   missing elements is never shown. Other catch-ups hand such findings on to
   the person (look at how the server's and the CLI's catch-ups surface
   catch-up findings, and use the same carrier). Carry the findings of these
   two catch-ups to the person the same way: the join's answer (CLI JSON and
   the HTTP join if there is one) and the open's. Tests assert that a Keyring
   with a missing element, met by the join's catch-up, produces the finding in
   the join's result.

3. **fetch does not fall back to a lookup by name when the catalog's
   `object_ref` does not open.** FM-15 (`docs/spec/format/README.md`, the
   `object_ref` bullet) says `object_ref` is a cache, and "a reader that
   cannot open the object it names falls back to the lookup rather than
   failing". `backend/crates/domain/coffret-usecase/src/fetch/` uses the
   handle and fails when the object behind it is gone. When a Container's
   handle answers not found (or the Storage refuses that handle as missing),
   look the Container's name (FM-3) up with `ObjectStore::objects_named`
   (as `commit/control_listing.rs` does for control objects), fetch by the
   handle found, and only fail as today when the name finds nothing (or more
   than one, following the existing duplicate rule). Tests with the in-memory
   store: a catalog whose `object_ref` names an object that no longer exists
   while the Container exists under its name is fetched; one whose name is
   absent too still fails as before.

Spec: describing these behaviours in the rules (FM-15/FM-16, CK-9, RV-1,
KL-15 and the loopback-access rules for the error kinds) is in scope where a
rule does not say it yet; do not change what a rule requires beyond these
three points.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A catch-up that meets a whole-Library Snapshot (schema below 6) is
      answered `library_predates_format` by the server's error mapping and
      by the CLI's failure classification, and a restore (join) that meets
      one likewise; tests assert each.
- [x] No new CLI kind, exit code or HTTP error code is added: the answers use
      the existing `library_predates_format`.
- [x] Findings (a Keyring replica missing elements, KL-15) met by the
      catch-up that join and the unnamed-Library open run reach the result
      the person sees, not only the log; a test asserts it for join.
- [x] fetch falls back to a lookup of the Container's name when the
      catalog's `object_ref` does not open, and fetches the Container found;
      a test asserts it, and another that a Container absent under both still
      fails as before.
