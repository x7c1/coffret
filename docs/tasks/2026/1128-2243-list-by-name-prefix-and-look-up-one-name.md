---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make s3-store-it && ! git diff --name-only origin/main -- backend/crates/domain/coffret-usecase/src/commit backend/crates/domain/coffret-usecase/src/catch_up backend/crates/domain/coffret-usecase/src/fetch | grep -q .'
assignee: null
branch: task/1128-2243-list-by-name-prefix-and-look-up-one-name
created_at: 2026-11-28T22:43:07Z
updated_at: 2026-11-28T23:09:43Z
---

# feat(storage): list objects by name prefix and look one name up

## Overview

`ObjectStore::list` (`backend/crates/domain/coffret-usecase/src/object_store.rs`)
has no way to narrow what it returns: Drive answers with the whole Library
folder and S3 with the whole live prefix, so a caller that only wants the
control objects (`head-`, `idx-`, `key-`) pages through every Container
too. Container names are 32 hex digits (spec FM-3) and never start with one
of those prefixes. This change adds the two port operations that later
changes will use to stop listing Containers. It does not change any caller:
`ControlListing::read`, fetch, catch-up and the rest keep using `list` as
today, and no behaviour a user can see changes.

What to add, to the port and to every adapter (in-memory, S3, Google Drive):

1. **A listing narrowed by name prefix.** One page of the live objects whose
   name starts with a given prefix, resuming from a page token, with the
   same paging contract as `list` (trashed objects never appear; walking the
   pages over a listing nothing writes to yields each matching object exactly
   once). Allow several prefixes in one call if that keeps the callers to one
   walk (the control objects have three), or one prefix per call; choose and
   say why in the doc comment.
   - S3: `ListObjectsV2`'s `prefix`, combined with the live prefix the
     adapter already uses.
   - Drive: `name contains '<prefix>'` in the files query, the way
     `check_any_head_or_snapshot` and `name_prefixes_query` already narrow
     (`backend/crates/gateway/google-drive-store/src/`). Drive's `contains`
     on `name` matches from the start of a word, so the adapter must still
     keep only the names that really start with the prefix, and the doc
     comment says so.
2. **A lookup of one name.** The handle(s) of the live object(s) called
   exactly `name`, or none. On S3 the name is the key, so at most one; on a
   store that mints identifiers (Drive) names are not unique, so say in the
   doc comment what the caller gets when there are several and why.
   Drive uses `name = '<name>'` (with the quoting the adapter already
   applies). The in-memory store follows the S3 semantics unless the
   in-memory store already imitates minted identifiers somewhere, in which
   case follow that.

Add both to the shared `ObjectStore` conformance suite, so in-memory, the S3
suite against MinIO (`make s3-store-it`) and the Drive suite
(`make drive-store-it`) all run the same cases: a prefix that matches
some objects among Container-shaped names, one that matches none, paging
across more than one page, trashed objects left out, a name that is a prefix
of another name, and a lookup that finds, does not find, and does not
return a trashed object. Do not run `make drive-store-it`: it needs a
Google account and a consent given at a browser; the cases only have to
compile and be wired the way the existing Drive conformance cases are.
Update the Drive adapter's own unit tests for the query strings.

Out of scope: changing `ControlListing::read` or any other caller, the
Storage layout or names, and the spec's Storage rules beyond describing the
two new operations where the spec already describes `list` (if it does).

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `ObjectStore` has the prefix listing and the one-name lookup, and the
      in-memory, S3 and Drive adapters implement them (`make check`
      compiles every crate).
- [x] The shared conformance suite has cases for both operations covering a
      prefix among Container-shaped names, no match, more than one page,
      trashed objects, a name that is a prefix of another, and a lookup that
      finds, misses and skips a trashed object; they pass for the in-memory
      store (`make check`) and against MinIO (`make s3-store-it`).
- [x] The Drive adapter's query construction for both operations is unit
      tested, including the filter that keeps only names that really start
      with the prefix.
- [x] No caller of `ObjectStore::list` changes: the diff touches no file
      under `backend/crates/domain/coffret-usecase/src/commit/`,
      `backend/crates/domain/coffret-usecase/src/catch_up/` or
      `backend/crates/domain/coffret-usecase/src/fetch/`.
