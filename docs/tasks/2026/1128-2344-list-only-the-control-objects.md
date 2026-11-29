---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make s3-store-it'
assignee: null
branch: task/1128-2344-list-only-the-control-objects
created_at: 2026-11-28T23:44:24Z
updated_at: 2026-11-29T00:17:13Z
---

# perf(storage): list only the control objects when committing, catching up and polling

## Overview

`ControlListing::read`
(`backend/crates/domain/coffret-usecase/src/commit/control_listing.rs`) walks
the whole Storage listing to its last page. Its callers are the commit's
catch-up (`commit/catch_up.rs`), the remote-head poll that runs every three
minutes (`catch_up/remote_head.rs`), fetch (`fetch/entry_run/listed.rs`),
the slot check (`commit/slot_occupant.rs`) and the first head
(`commit/first_head.rs`). Since Drive answers with the whole Library folder
and S3 with the whole live prefix, every Container is listed too, so each of
these costs a number of round trips that grows with the number of Containers
(a thousand pages for a million Containers on Drive). What they need from the
listing is the control objects (`head-`, `idx-`, `key-`), plus a
Container's handle where the catalog has no `object_ref` for it. Container
names are 32 hex digits (spec FM-3) and never start with a control prefix.

`ObjectStore` now has `list_by_prefix` and `objects_named`
(`backend/crates/domain/coffret-usecase/src/object_store.rs`). Use them:

1. **`ControlListing::read` lists only the control prefixes.** One walk of
   `list_by_prefix` per prefix (`head-`, `idx-`, `key-`), keeping
   everything it keeps today about those objects (heads, snapshots, Keyring
   replicas and their copies, handles), with the same page cap and the same
   errors. Keep the prefixes in one place, next to the control object names
   they come from (`coffret_model::ControlObjectName` or wherever those names
   are spelled), so a new kind of control object cannot be forgotten here.
2. **A Container's handle comes from the catalog, then from one lookup.**
   Where a caller now takes a Container's handle from the listing (fetch, the
   sync settle, read-modify-replace, the trash after a commit,
   `after_commit.rs`), it keeps using `containers.object_ref` from the
   catalog first, as today, and where there is none it asks
   `objects_named(<container name>)` instead of the listing. Where several
   objects carry the name (a store that mints identifiers), keep what the
   caller does today when the listing shows several.
3. **Only the explicit operations walk everything.** Orphan reporting and
   clean-up (spec OC) and recovery (spec RV) keep walking the whole listing
   with `list`, as they do today. Name the full walk for what it is, so it
   is not reached for by accident.

The Storage layout and names do not change, and neither does any behaviour
a user can see: what a commit, a catch-up, a poll or a fetch decides is the
same, only fewer objects are listed to decide it. If making this change
needs a spec rule to say something different about behaviour, stop and say
so instead of changing the rule; spec text that describes which objects are
listed may be brought in line.

Do not run `make drive-store-it` (it needs a Google account).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `ControlListing::read` asks Storage only through `list_by_prefix` with
      the control prefixes, and a test with a store holding many Containers
      and a few control objects shows commit, catch-up, the remote-head poll
      and fetch never call the unnarrowed `list` and never receive a
      Container name from a listing.
- [x] A test shows that a Container with no `object_ref` in the catalog is
      still fetched, settled and trashed, by its handle from `objects_named`,
      on a name-keyed store and on a store that mints identifiers.
- [x] Orphan reporting and clean-up, and recovery, still see every object:
      their existing tests pass unchanged.
- [x] The existing commit, catch-up and fetch conformance suites pass for the
      in-memory stores (`make check`) and against MinIO
      (`make s3-store-it`).
