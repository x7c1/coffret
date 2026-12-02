---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1202-0526-keep-the-opens-finding-until-said
created_at: 2026-12-01T20:26:34Z
updated_at: 2026-12-01T21:01:14Z
---

# fix: say what an open's catch-up found exactly once, whichever run comes first

## Overview

When a device opens a Library, the open's catch-up may find the committed
Keyring set short (KL-15). `OpenLibrary` holds that finding
(`backend/crates/apps/coffret-device/src/open_library/found_opening.rs`).
KL-15 (`docs/spec/keyring-lifecycle/README.md`) says how it is handed on:

- the first catch-up or fetch over the Library says it, once;
- a write run reads the set itself (KL-11), so the open's finding goes
  unsaid there, rather than said after a repair may have mended the set.

Two paths do not do this yet.

1. **Sync and rename keep the finding.** Delete, freeze and repack drop it
   when they run (`let _superseded = self.found_opening.take();` in
   `run_delete.rs`, `run_freeze.rs`, `run_repack.rs` under
   `backend/crates/apps/coffret-device/src/`). Sync and rename also commit,
   and so examine and repair the set, but `run_sync.rs` and
   `run_rename.rs` keep the finding. On a server, open → sync (which
   repairs) → fetch therefore says the open's finding after it may have been
   mended. Drop it in sync and rename the same way. Look for any other
   committing run in `coffret-device` that keeps it, and drop it there too.

2. **The server's file route loses the finding.** `fetch_one` takes the
   open's finding into `fetched.short` (`run_fetch_entry.rs`). Then
   `backend/crates/apps/coffret-server/src/routes/file.rs` discards
   `fetched.short` in two branches:
   - `EntryFetch::AlreadyPresent`, which the run itself can return
     (`fetch/entry_run/mod.rs`);
   - `EntryFetch::Surfaced`.

   When the first fetch after an open ends in either branch, the open's
   finding is taken and never said. In both branches, hand a finding the run
   carries to `state.read_findings.hear`, as the `Placed` branch does, so
   the work answer says it (LA-33). The refusal of a declined Entry stays
   exactly as it is (`ApiError::declined`). Rewrite the comments above these
   branches (\"has nothing to carry\", \"the next file opened that is placed
   meets it again\") to say what the code now does.

KL-15 already states the intended behaviour. Adjust its text only if the
wording does not match the code once this change is done.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] A sync and a rename over a Library whose open found the Keyring set
      short do not leave the open's finding to the next fetch or catch-up;
      device tests assert it for both, as for delete, freeze and repack.
- [x] Over the server, a file request whose fetch answers already-present,
      or declined, after an open that found the set short still says the
      open's finding in the work answer's findings; a server test asserts it
      for both branches.
- [x] The refusal a declined Entry is answered with is unchanged; the
      existing declined-Entry route tests still pass.
