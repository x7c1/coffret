---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, user-experience]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make e2e-it'
assignee: null
branch: task/1202-0401-freeze-reads-keyring-like-commit
created_at: 2026-12-01T19:01:15Z
updated_at: 2026-12-01T20:25:38Z
---

# fix(freeze): check the Keyring the way a commit does, and offer to pack again after a refused freeze

## Overview

Two changes to the freeze flow.

1. **A freeze reads every live Keyring segment on every run.** Before it
   scans, `freeze::run` reads the committed Keyring
   (`read_keyring` in `backend/crates/domain/coffret-usecase/src/freeze/run.rs`,
   which calls `commit::keyring::read_keyring::read_committed`) to learn
   which Containers are key-lost (KL-7) and whether the set is short (KL-15).
   That read fetches and decrypts a replica of every live segment. With
   150,000 Containers it comes to about 41 MiB per freeze, however small the
   freeze is.

   A commit no longer does this. It checks the committed replicas from the
   control listing and the provider's digests
   (`backend/crates/domain/coffret-usecase/src/commit/keyring/examined/`,
   `check_segment.rs`), and opens Containers with the envelopes this device
   keeps in the Index (`container_envelopes`, KL-19). It reads a segment
   only when the check finds something to repair.

   Make the freeze check the Keyring the same way. Reuse the commit's check
   rather than writing a second one. The freeze must still:
   - learn which Containers are key-lost;
   - say a short set (the existing `ShortKeyring` finding) when it has one;
   - not say a short set twice when the commit that follows examines the same
     generation (`KeyringFindings`).

   If key-lost markers cannot be learned without reading a segment, read only
   what is needed, and say in the PR what the freeze still reads and why.
   Keep the spec rules the freeze cites (PK-11, PK-13, PK-14, KL-7, KL-15,
   KL-19) true, and describe the new read where a rule names it.

   Tests (usecase, in-memory store with a counting wrapper as the existing
   commit conformance tests use) assert all of these:
   - a freeze over a Library with a complete Keyring reads no Keyring segment
     object;
   - a freeze still treats a key-lost Container as unreadable;
   - a freeze still reports a short set.

2. **After a refused freeze, the Activity panel offers no way to pack again.**
   When a freeze is refused because a file and a folder share a path (EP-6,
   PK-17), its row in the Activity panel says to rename the file "then pack
   again". To do that, the person has to find the folder and open its Pack
   dialog again. `frontend/packages/apps/web/src/retry.ts` and
   `activity.ts` decide which stopped or refused runs get a retry button
   ("pack again", `retryAs`).

   Give a refused freeze's row the same "pack again" button a stopped freeze
   gets, so that pressing it after the rename runs the freeze of that folder
   again. Pressing it before the rename meets the same refusal, which is shown
   the way any refused press is (`Trouble`). The decisions to keep:
   - `epoch`, `library_predates_format` and `locked` still get no button;
   - while the Library is locked, *Unlock* stands in for the button.

   Unit tests in `retry.test.ts` and `ActivityPanel.test.tsx` cover the
   button for each of:
   - a refused freeze;
   - a stopped freeze;
   - a freeze refused for each kind that offers none.

   An `e2e-it` journey refuses a freeze of a folder holding a file and a
   folder at one path, renames the file, presses "pack again" in the
   Activity panel, and sees the folder packed.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A freeze over a Library whose committed Keyring is complete reads no
      Keyring segment object from Storage; a test counts the reads.
- [x] A freeze still treats a key-lost Container as unreadable and still
      reports a short Keyring set, with tests for each.
- [x] A freeze refused because a file and a folder share a path has a
      "pack again" button in the Activity panel, and the kinds that offer no
      retry still offer none; unit tests cover each.
- [x] An `e2e-it` journey refuses a freeze for a file and a folder at one
      path, renames the file, presses "pack again", and sees the folder packed.
