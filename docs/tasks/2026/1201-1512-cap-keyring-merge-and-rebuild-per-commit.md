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
branch: task/1201-1512-cap-keyring-merge-and-rebuild-per-commit
created_at: 2026-12-01T06:02:46Z
updated_at: 2026-12-01T08:08:46Z
---

# feat(commit): cap the Keyring elements one commit merges and rebuilds at one segment

## Overview

A commit that adds Containers writes only the Keyring segment its batch adds
(FM-15, KL-20), but once more than `small_segment_limit` (16) small segments
are live it merges **every** small segment in one go, and it rebuilds **every**
mostly stale segment it finds
(`backend/crates/domain/coffret-usecase/src/commit/keyring/replicate/rebuild_and_merge.rs`).
Measured with `make large-transfer LARGE_FILES=150000`, the commit after the
seed's per-year syncs wrote 7.44 MiB of Keyring (7 segments, 21 replicas)
because it merged everything the seed had left small. The intended bound is
that any commit's Keyring upload stays about one segment's worth (~1 MB), so
merging and rebuilding have to be spread over several commits.

This change bounds what one commit carries over from existing segments.

1. **The budget.** The current elements one commit carries over from segments
   it merges and from segments it rebuilds, together, are at most
   `element_cap` (4,096 by default). The batch's own added elements are not
   counted against it. Keep the existing choice of *which* segments qualify
   (`is_small`, `is_stale`, the `small_segment_limit` trigger, and the bar on
   merging or rebuilding in a commit that adds no Container). A segment that
   lost every replica is replaced regardless of the budget, as now (KL-16);
   decide whether its carried elements count against the budget and say why in
   the PR.
2. **Which segments go first.** Rebuild and merge candidates are taken until
   the next one would exceed the budget. Small segments are taken smallest
   first (by element count; ties by generation, so the choice is
   deterministic). Decide the order between rebuilding and merging and how a
   single stale segment whose current elements alone exceed the remaining
   budget is handled (skip it this commit, or take it alone when nothing else
   was taken), and say why in the PR. A merge only happens when it actually
   reduces the number of live small segments (taking a single small segment
   alone into the batch's segment is still a reduction only if the batch adds
   one; keep the existing `adding + small.len() > 1` intent).
3. **What is left.** Segments not taken stay live and are considered again by
   the next commit that adds a Container. So more than `small_segment_limit`
   small segments may stay live for a while. Update FM-17's "at most 16 small
   segments ... live at once" so it states the limit as the point at which a
   writer starts merging, and that one commit carries over at most one
   segment's worth of elements from merges and rebuilds; check KL-19, KL-20,
   FM-15 and the doc comments on `SegmentPolicy` and `rebuild_and_merge` for
   wording that implies everything is merged at once, and keep each statement
   in one rule.
4. **No format change.** This is a writer parameter change only; records,
   segments and replica payloads keep their form, and readers are untouched.

Out of scope: re-running the transfer measurement (a separate change), Master
Key rotation, removing the code that reads older forms.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] With more than `small_segment_limit` small segments live whose elements
      total more than `element_cap`, a commit that adds a Container merges only
      the smallest ones whose elements fit in `element_cap`, leaves the rest
      live, and a following commit that adds a Container merges more of them
      (commit conformance test, run against every store the suite covers).
- [x] A commit whose candidates include mostly stale segments and small
      segments carries over at most `element_cap` elements from them in total
      (test).
- [x] After a sequence of such commits, every current Container is mapped by
      exactly one live segment and a device with no Index catches up and opens
      every current Container (test).
- [x] A commit that adds no Container still merges and rebuilds nothing
      (existing test keeps passing).
- [x] The spec rules this change touches pass `make spec-check`, and the full
      gate passes (`make check`).
