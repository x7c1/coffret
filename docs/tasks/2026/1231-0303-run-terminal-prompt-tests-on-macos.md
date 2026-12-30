---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 2
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1231-0303-run-terminal-prompt-tests-on-macos
created_at: 2026-12-30T18:03:38Z
updated_at: 2026-12-30T18:40:00Z
---

# ci(bundle): run the terminal prompt tests on macOS after a push to main

## Overview

`coffret-shell`'s `terminal_prompts` tests (DK-10) prove at a pseudo-terminal
that the Passphrase and Recovery Code prompts do not echo. They run only on
Linux in CI. macOS is a supported desktop, and its terminal handling
(`openpt`, `TIOCSCTTY`, `termios`) differs, so the same tests should run there.

GitHub often has no macOS runner to give, which is why `bundle.yml` keeps the
macOS bundle off pull requests and builds it only on a push to `main`. Run the
tests in that same place:

- Add a step to the `bundle` job of `.github/workflows/bundle.yml` that runs
  `cargo test -p coffret-shell terminal_prompts` (from `backend/`), only when
  the event is a push to `main` and the runner is macOS. It does not run on
  pull requests, on the Release workflow's call, or on a manual dispatch.
  Put it before the bundle is built, so a failure is reported as the test's.
- Review the `changes` job's path filter so that a change to
  `backend/crates/apps/coffret-shell/` also starts the job. `coffret-shell` is
  a dependency of `coffret-desktop-core`, so it is compiled into the addon
  the bundle runs; adding it to the filter also makes such a pull request
  build the Linux bundle, which is accepted.
- Update the comments in `bundle.yml` and the "Desktop bundles" section of
  `docs/guides/release.md` (and any guide that says where these tests run) to
  say that the macOS run on `main` also runs the terminal prompt tests.
- The tests have never run on macOS, so they may fail there on the first push.
  That is expected to be seen after merge, not fixed blindly in this change;
  do not add `cfg` that skips them on macOS.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make check` passes.

### Before merge (verified outside the check command)

(none)
