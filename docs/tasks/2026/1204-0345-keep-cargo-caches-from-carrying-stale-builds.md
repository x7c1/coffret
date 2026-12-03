---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1204-0345-keep-cargo-caches-from-carrying-stale-builds
created_at: 2026-12-03T18:34:35Z
updated_at: 2026-12-03T18:43:42Z
---

# ci: keep the cargo caches from carrying stale builds forward

## Overview

Four jobs of `.github/workflows/ci.yml` (`backend`, `interop`, `s3-store` and
`e2e`) cache `~/.cargo/registry`, `~/.cargo/git` and `backend/target` under a
key made of the job's name and the hash of `backend/Cargo.lock`, with the
job's name alone as the restore key. When `Cargo.lock` changes, the job
restores the previous lockfile's cache, builds the new versions beside the old
ones, and saves the whole `backend/target` under the new key. Nothing ever
removes the builds of versions no longer in the lockfile, so every lockfile
change makes the cache bigger: the `s3-store` cache reached about 2.4 GB, and
restoring it took about nine minutes, which put the job past its 15-minute
`timeout-minutes` and failed it on a pull request that did not touch the
backend.

Make each of these caches hold what the current lockfile builds and not
much more, so its size stops growing with the number of lockfile changes
behind it, while a run whose lockfile matches a saved cache still starts
warm. How is for you to choose and to explain in the PR; constraints:

- No third-party action: the workflow deliberately takes nothing but GitHub's
  own actions and what it builds itself (see the comment above the
  `Install cargo-deny` step). A script under `scripts/` is fine.
- Keep `scripts/forget-workspace-builds.sh` and the reason it exists (a
  restored target holding builds of the workspace's own crates newer than the
  checkout) working.
- If the change adds logic in a script (for example pruning `backend/target`
  of what the current build did not produce or use before the cache is
  saved), give it a test the way `scripts/dependency-exemptions-test.sh`
  tests its script, run by `make check`, and say in the script's header why
  it exists.
- A cache that starts cold once after a lockfile change is acceptable if the
  PR says so; one that grows without bound is not.

Change only the cache handling; do not change the jobs' `timeout-minutes` to
make room for a big cache.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make check` passes, including the test of any script the change adds.

### Before merge

(none)
