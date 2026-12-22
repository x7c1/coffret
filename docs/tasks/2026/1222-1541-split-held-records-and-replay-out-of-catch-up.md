---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, rust-module-structure]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && [ "$(wc -l < backend/crates/domain/coffret-usecase/src/commit/catch_up/mod.rs)" -lt 500 ] && grep -rq "fn a_length_this_build_cannot_address_is_not_stepped_over(" backend/crates/domain/coffret-usecase/src/commit/catch_up/ && grep -rq "fn a_record_larger_than_the_whole_budget_is_never_kept(" backend/crates/domain/coffret-usecase/src/commit/catch_up/ && grep -rq "fn a_refused_rename_is_reported_as_it_stands(" backend/crates/domain/coffret-usecase/src/commit/catch_up/ && grep -rq "fn a_walk_longer_than_the_count_keeps_the_count_and_no_more(" backend/crates/domain/coffret-usecase/src/commit/catch_up/ && grep -rq "fn a_walk_stops_keeping_once_the_records_come_to_too_much(" backend/crates/domain/coffret-usecase/src/commit/catch_up/ && grep -rq "fn the_slower_of_two_replayers_steps_over_what_the_faster_applied(" backend/crates/domain/coffret-usecase/src/commit/catch_up/'
assignee: null
branch: task/1222-1541-split-held-records-and-replay-out-of-catch-up
created_at: 2026-12-22T06:41:38Z
updated_at: 2026-12-22T06:57:43Z
---

# refactor(usecase): split held records and replay out of the catch-up module

## Overview

`backend/crates/domain/coffret-usecase/src/commit/catch_up/mod.rs` is about
750 lines. Beside the catch-up flow itself (`catch_up`, `read_records`,
`CaughtUp`), it holds two concerns that can stand on their own:

- **holding** records that arrived ahead of the head they extend: `Held`
  and its `impl`, with `MAX_HELD_RECORDS`;
- **replay** of a record onto the Index: `Replayed` and the code that
  produces it (and `Reading` if it belongs with it).

Move each into a sibling module under `commit/catch_up/` (for example
`held.rs` and `replay.rs`), beside the existing `adopt.rs` and
`candidates.rs`, and keep `mod.rs` to the flow that uses them. Choose the
seams from what the code does; a type goes with the functions that own its
invariants.

The tests at the bottom of `mod.rs` reach both concerns through
`use super::*`. Move each test to the module whose behaviour it checks (a
`#[cfg(test)] mod tests` in that module, or a `tests.rs` beside it, as the
crate already does elsewhere); a test that drives the whole catch-up stays
with `mod.rs`. No test is dropped or weakened: the same test functions exist
afterwards, under the same names.

Behaviour does not change. Visibility stays as narrow as it is now
(`pub(super)`/`pub(crate)` only where the code outside already needs it,
`MAX_HELD_RECORDS` keeps its current visibility from its callers' point of
view). Doc comments and spec-rule citations move with the code they describe.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `commit/catch_up/mod.rs` is under 500 lines (gate appended to
      `check_command`), with holding and replay in sibling modules.
- [x] Every test that was in `catch_up/mod.rs` still exists under the same
      name and passes under `make check`.
