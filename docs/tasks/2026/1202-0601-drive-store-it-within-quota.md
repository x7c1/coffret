---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1202-0601-drive-store-it-within-quota
created_at: 2026-12-01T21:01:50Z
updated_at: 2026-12-01T21:36:14Z
---

# test(drive): keep drive-store-it inside Drive's per-minute quota

## Overview

`make drive-store-it` runs the ObjectStore and commit conformance suites
against a real Google Drive folder. It hits Drive's per-user query quota and
is slow.

- **It fails when run in parallel.** A listing in `commit_conformance`
  failed with `403 rateLimitExceeded` on the "Total Query Cost, units per
  minute per user" limit. The test harness does not retry a refused call; it
  panics on the spot (for example `Library::read` in
  `backend/crates/domain/coffret-usecase/src/commit_conformance/library.rs`).
- **It is slow when run one at a time.** With `RUST_TEST_THREADS=1` there
  is no failure, but about 80 cases take around an hour.
- **Why.** Both suites list with a page size of 2 (`PAGE_SIZE` in
  `backend/crates/gateway/google-drive-store/tests/conformance.rs` and
  `tests/commit_conformance.rs`). That exists for the pagination cases, but
  every listing in every other case then takes objects ÷ 2 requests.
  Listings make up 37% of the calls.

Make two changes:

1. **Use a page size of 2 only in the pagination cases.** Every other case
   lists at Drive's default page size. If the suites share one store
   constructor, give the pagination cases their own store, or a parameter,
   with the small page size, so they still page. Keep the same
   cases running against Drive: do not narrow which cases run.
2. **Wait and retry when a test's Storage call is rate limited.** When a
   Storage call made by the test harness itself (not by the code under test)
   is refused as `RateLimited` by the ObjectStore error type, wait and try
   again a bounded number of times, then fail as now. These are the reads the
   suites make to inspect what a case left: listing, reading an object,
   uploading a fixture. If a retry policy already exists in the gateway or
   usecase (for example `RetryPolicy`), reuse it rather than write another.
   The code under test keeps its own retry behaviour unchanged.

The in-memory and MinIO runs of the same suites (`make check`, CI) must
behave as before. Agents never run `make drive-store-it`, because it needs a
person's OAuth grant; the person runs it after merge. Update the comment
above the `drive-store-it` target in the `Makefile` if what it says about
time or page size changes.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Only the pagination cases list with a page size of 2; the rest of the
      Drive suites list at the provider's default. A test, or the existing
      in-memory runs of the suites, shows the pagination cases still page.
- [x] A Storage call the suites make for themselves that is refused as rate
      limited is retried after a wait, up to a bound, and then fails as
      before; a unit test drives a store double that refuses twice and then
      answers.
- [x] The in-memory runs of the ObjectStore and commit suites in
      `make check` pass unchanged.
