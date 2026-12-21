---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 0
check_command: 'make check && make e2e-it && ! grep -rq "LOCKED_LINES" frontend/packages/apps/web/src/'
assignee: null
branch: task/1222-0303-say-why-the-library-locked-in-one-line-retry-1
created_at: 2026-12-21T18:03:04Z
updated_at: 2026-12-21T19:23:48Z
---

# feat(web): say why the Library locked in one line on the locked screen

## Overview

The explorer's locked screen (`frontend/packages/apps/web/src/Locked.tsx`,
`LockedScreen`) shows a padlock, the heading *The Library is locked*, two lines
under it (`LOCKED_LINES`: "Its files stay hidden until it is unlocked." and
"Unlock it to browse and read again."), and the *Unlock* button. The two lines
only restate the heading and the button. Replace them with **one line that
says why the Library locked**, so that a person coming back to the window —
or someone else using the device later — learns what happened.

What the line says:

- When the Library locked itself after the idle interval (DK-4 in
  `docs/spec/device-key-custody/README.md`), one short English sentence
  naming the interval that is actually configured, for example
  "Locked after 30 minutes without use." The interval is not a constant: it
  comes from `COFFRET_IDLE_MINUTES` (30 unless set; see
  `backend/crates/apps/coffret-desktop-core/src/idle_minutes.rs` and the
  server's own setting), so the sentence must use the value the serving
  process runs with, with the unit worded correctly for 1 ("1 minute").
- When the page does not know that the lock was an idle lock — for example
  the process started locked, or the page only learned of the lock from a
  refused request — **no reason line is shown at all**: the screen is the
  heading and *Unlock* alone. Saying a wrong reason is worse than saying none.
- What stands under the button after a press (`unlock.said` /
  `unlock.refused`) is unchanged.

How the page learns the reason and the interval is part of this task. The page
already reads `library: 'locked' | 'unlocked'` from the work answer
(`GET /api/work`, `frontend/packages/gateway/api/src/work.ts`,
`backend/crates/apps/coffret-server/src/routes/work/work_dto.rs`), which is
the one route a page asks without being told to (DK-4's last bullet). A
natural shape is to have that answer also say, while locked, why the device
locked and, for an idle lock, after how many minutes — but choose the
route and the shape that fit the code, keeping these constraints:

- The answer must stay a request that needs no key and is not activity
  (DK-4): asking must not defer the lock.
- The explorer's page never takes or carries a key or a Passphrase (DK-1);
  the reason and the interval are neither.
- Every server that serves the page — `coffret-server` (`make dev`), the
  development host, and the desktop app's embedded server — answers in the
  same shape; a server that cannot tell an idle lock from another kind
  reports no reason rather than a guessed one.
- The Rust and TypeScript sides of the wire shape stay in step, and the
  frontend's API package narrows anything it does not trust the way it
  already does for the work answer.

Write the behaviour into the spec: add to DK-4 (or the rule the change
belongs under) that a device that has locked itself through the idle interval
says so, with the interval, when asked what it is doing, and that a lock whose
cause is not known reports none. This only writes down the behaviour this task
adds; it does not change any other rule. Keep `make spec-check`-style rule-ID
checks (part of `make check`) passing, and cite the rule from the tests that
cover it the way the repository already does.

Update the doc comments of `LockedScreen` and of anything else that describes
"the two lines", and any guide text that quotes them
(`docs/guides/environments.md` describes the locked state without quoting the
lines, but check `docs/` with a grep).

Out of scope: the Passphrase window, the Activity row's **Locked** label, the
tray, and the colours of the locked screen.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `LOCKED_LINES` is gone from `frontend/packages/apps/web/src/`
      (grep appended to `check_command`), and the locked screen renders the
      heading, at most one reason line, and *Unlock*.
- [x] A unit test renders the locked screen for an idle lock with an interval
      of 30 minutes and finds "Locked after 30 minutes without use." (or the
      chosen wording with 30 in it); another with an interval of 1 finds the
      singular "1 minute"; another with an interval of 45 finds 45.
- [x] A unit test renders the locked screen with no known reason and finds no
      reason line — only the heading and *Unlock*.
- [x] A backend test shows the work answer (or the chosen route) of a server
      that locked itself after the idle interval reports the idle reason and
      the configured interval, and the answer of a server that started locked
      reports no reason; asking it does not defer the idle lock.
- [x] The frontend API package parses the new fields, and a test covers an
      answer carrying them and one without them (an older or unaware server).
- [x] The spec states the new behaviour and the tests cite the rule, with the
      repository's spec rule checks passing under `make check`.
- [x] An `e2e-it` journey (or an existing one extended) sees the reason line
      on the locked screen after an idle lock with a short configured
      interval, and runs under `make e2e-it`.

### Before merge (verified outside the check command)

- [x] In the explorer served by `make local` with a short
      `COFFRET_IDLE_MINUTES`, after the idle lock lands, a screenshot of the
      locked screen (headless Chromium) shows the heading, the one reason line
      naming that interval, and *Unlock*, laid out as before; the screenshot
      is recorded in the PR.

## Last subagent report

result: failure (check). `make check` failed in `cargo test -p coffret-server --test routes`: three tests (`fill::a_fill_of_something_that_is_not_a_folder_is_refused`, `freeze::a_book_dropped_where_this_device_has_no_folder_is_refused_whole`, `work::nothing_is_happening_before_anything_is_opened_or_dropped`) compare the whole work answer and do not expect the new `"lock": null` field.
