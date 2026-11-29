---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, user-experience, spec-alignment]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make e2e-it && make e2e-electron && ! grep -rn "is asking for the Passphrase in its own window" backend/crates frontend/packages --include=*.rs --include=*.ts --include=*.tsx --exclude-dir=node_modules'
assignee: null
branch: task/1129-0737-bring-the-passphrase-window-only-when-asked
created_at: 2026-11-29T07:37:05Z
updated_at: 2026-11-29T09:35:25Z
---

# fix(desktop): bring the Passphrase window forward only when Unlock is pressed

## Overview

When the Library locks itself after the idle interval, the explorer's page
asks the server to unlock on its own, once per lock, while somebody is looking
at it (`UnlockPrompting` in `frontend/packages/apps/web/src/lock.ts`, wired in
`App.tsx`), and the desktop app answers by bringing its Passphrase window to
the front. A window that jumps up by itself reads as being rushed, and is
noisy: the person only needs the Passphrase when they mean to use the
Library again, and *Unlock* is right there.

Change it so that the Passphrase window comes forward only when the person
asks for it: a press of *Unlock* in the explorer's locked state, or the tray's
*Unlock…*. That the Library locked is shown by the explorer's locked state
alone; nothing else announces it — no window, no notification.

1. **The page stops asking on its own.** Remove the ask the page makes
   without a press (`UnlockPrompting` and its wiring and tests). The press of
   *Unlock* (`askForUnlock`) and the tray's *Unlock…* keep working as they
   do. The page still hears the lock and the unlock through the work answer
   (`lockLanded`, `unlockLanded`, `lockUnheard`) exactly as before.
2. **The words follow.** The server's answer to `POST /api/unlock`
   (`backend/crates/apps/coffret-server/src/routes/unlock.rs`, today "the
   Coffret app is asking for the Passphrase in its own window") is written as
   if the app asked by itself. Reword it so it reads as the answer to the
   person's press (for example, that the Passphrase window is open and takes
   the Passphrase), and bring `Locked.tsx`, `lock.ts`, their tests, and any
   other copy of the sentence into line. Do not change the shape of the
   answer (status code, `library` field).
3. **The rules and guides follow.** DK-1 in
   `docs/spec/device-key-custody/README.md` lists "the explorer asking on its
   own once it sees the Library locked" among what brings the window forward;
   remove that case, and check the other DK and LA rules and the desktop
   comments (`frontend/packages/apps/desktop/src/desktop.ts` "or the page
   seeing the idle lock") for the same. Update
   `docs/guides/environments.md` (the desktop app section, which says the
   Passphrase window comes back when the explorer sees the idle lock) and the
   `e2e-electron` description in the `Makefile`.
4. **The desktop journey follows.** The Electron journey
   (`frontend/packages/apps/e2e/electron/desktop.spec.ts`) waits out the idle
   lock and expects the window to come back. Change it so that after the idle
   lock the Passphrase window stays hidden and the explorer shows its locked
   state with *Unlock*, and the window comes forward only when the journey
   presses *Unlock*; the unlock then lands in place as before.

Out of scope: the idle interval itself, what the tray offers, and the
Passphrase window's own page.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] The explorer's page no longer asks for the unlock without a press:
      `UnlockPrompting` is gone, and a web test shows that a page that sees
      the lock land while visible makes no `POST /api/unlock` until *Unlock*
      is pressed (`make check` runs the web tests).
- [x] The Electron journey shows that after the idle lock the Passphrase
      window is not shown until *Unlock* is pressed in the explorer, and that
      the unlock then lands in place (`make e2e-electron`).
- [x] The unlock answer's message no longer says the app is asking by
      itself, and no copy of the old sentence is left:
      the check ends with a `grep` for the old sentence that must find
      nothing, and the server's route test checks the new message.
- [x] DK-1 no longer lists the explorer asking on its own, the guide and the
      `Makefile` describe the new behaviour, and the spec checks pass
      (`make check` runs them).
