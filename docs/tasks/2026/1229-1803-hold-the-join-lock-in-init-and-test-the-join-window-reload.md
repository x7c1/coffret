---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [rust-module-structure, completeness, clarity]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1229-1803-hold-the-join-lock-in-init-and-test-the-join-window-reload
created_at: 2026-12-29T18:03:36Z
updated_at: 2026-12-29T18:50:11Z
---

# fix(device): hold the join lock while creating a Library, and test the join window's reload

## Overview

Two gaps left by joining a Library from the desktop app.

**`coffret init` and a join can run at once.** A join holds `join.lock`
(`backend/crates/apps/coffret-device/src/join_library/join_lock.rs`) from
before it touches its staging directory and the new account's directory until
the last of them is published or removed, so that a second join cannot delete
what the first builds in (spec: LA-50). Creating a Library
(`backend/crates/apps/coffret-device/src/create_library/`) builds in the same
new account's working directory and takes no lock, so an `init` started while a
join runs — or the other way round — can delete the other's directory. The
Library's keys are not mixed, but either flow can fail or leave its account
half built.

Make `create_library` take the same lock, for the same span (from before the
first shared directory is touched until its own staging is published or
removed), and refuse while it is held, before it asks for the Passphrase or
reads any secret and without touching anything of the holder. A join started
while an `init` runs is refused the same way. The lock goes however its holder
ends, as it does today.

- Rename what is shared so it no longer says "join" only where that would
  mislead (the lock type, its module, its doc comments), but keep the file name
  `join.lock` on disk and the state directory layout in `coffret-device`'s
  crate docs accurate.
- The refusal's sentence must make sense for both: it says that another join or
  another Library being created is running on this device, and to wait for it
  or end it. Keep the existing error variant and the command line's answer kind
  `another_join_running` (do not rename or split the kind the CLI reports); only
  the wording may widen.
- Extend spec rule LA-50's "one join is under way at a time" bullet in
  `docs/spec/loopback-access/README.md` so that it says creating a Library takes
  the same hold, and update any other spec, concept or guide text that says the
  lock is held by joins alone. Keep rule IDs as they are.

**The join window's `reload` is tested only on one branch.**
`reload(sentence)` in
`backend/crates/apps/coffret-desktop-core/src/door/page/unlock.js` asks the door
afresh what the window is for and puts `sentence` under whichever form comes of
it. Only "a refused join goes back to the join form with the sentence" is
exercised (by the Electron journey, which is outside `make check`). The other
outcomes have no automated test:

- the door now describes an ordinary window (a Library is on the device — the
  join that ended put it there but it did not open, or the command line put one
  there meanwhile): the ordinary form is shown, listing the Library, and the
  sentence is under the ordinary form, not the join form
- the ordinary form is shown but nothing can be opened (`open` stays disabled):
  the sentence is not shown
- the reload itself ends the window (the door does not answer, or refuses the
  window's token): the window says that instead, and the sentence is dropped
- the door reports a join under way again: the window follows it, and the
  sentence is not shown

Add automated tests for these branches that run under `make check`. Choose the
harness that fits the repository (for example a DOM test of the page script
with a stubbed `fetch` in an existing test runner of the workspace, or a test
next to the door's own page tests); do not add a new browser download to
`make check`. If testing needs the script restructured, keep its behaviour and
its Content-Security-Policy constraints (it is served as the door's own script,
LA-22) unchanged.

Out of scope: any change to what a join or an `init` does besides taking the
lock, and the Electron journey.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `create_library` is refused with the "another join running" error, before
      the Passphrase callback is called and without touching the holder's
      directories, while a join holds the lock; a test pins this.
- [x] A join is refused the same way while `create_library` holds the lock; a
      test pins this.
- [x] After `create_library` ends — succeeded or failed — the lock can be taken
      again; a test pins this.
- [x] The refusal's sentence (CLI and the desktop's join window) names both a
      join and a Library being created, and the CLI's answer kind stays
      `another_join_running`.
- [x] LA-50 and any other document describing the lock say that creating a
      Library holds it too.
- [x] Each `reload` branch listed above has an automated test that runs under
      `make check`.
- [x] `make check` passes.

### Before merge (verified outside the check command)

(none)
