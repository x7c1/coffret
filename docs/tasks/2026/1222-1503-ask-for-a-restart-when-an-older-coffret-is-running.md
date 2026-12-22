---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, user-experience]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check && make desktop-restart-notice-test && ! grep -q "If Coffret is running, quit it from its tray icon" scripts/desktop.sh'
assignee: null
branch: task/1222-1503-ask-for-a-restart-when-an-older-coffret-is-running
created_at: 2026-12-22T06:03:22Z
updated_at: 2026-12-22T06:21:55Z
---

# feat(desktop): ask for a restart after `make desktop` only when the installed app is running

## Overview

`make desktop` (`scripts/desktop.sh install`, `install_app`) ends every
install with the same line, "Installed. If Coffret is running, quit it from its
tray icon and start it again to use the new build.", whether or not the app is
running. Because it is always there, it is easy to skip, and in practice the
person kept using the old build for days after installing a new one: the
running app keeps the code it started with until it is quit.

Change the end of `install_app` so that, after a successful install, it
looks for a running **installed** app and only then prints a notice that stands
out from the install's own output: that the Coffret now running is the build
from before this install, and to quit it with *Quit Coffret* in its tray menu
and start it again. Make it visible — for example a blank line, a framed or
otherwise set-off block, and emphasis (bold or colour) only when standard
output is a terminal (`[ -t 1 ]`), so a log or pipe gets plain text. When the
installed app is not running, print a plain "Installed." (or similar) with no
restart advice.

How the running installed app is recognised:

- Linux: a process whose executable is the installed binary,
  `/opt/Coffret/coffret-desktop` (Electron's helper processes run from the
  same path; count the app once however many processes it has).
- macOS: a process running `/Applications/Coffret.app/Contents/MacOS/Coffret`
  (helpers under `Contents/Frameworks/` count as the same app, or are
  ignored — either way the app is reported once).
- The development app (`make desktop-dev`, `io.github.x7c1.coffret.dev`,
  which runs the checkout's Electron under `frontend/node_modules/`) must
  **not** count, nor must a bundle tried from a mounted `.dmg` or an extracted
  `.deb` elsewhere (see "Trying a bundle without installing it" in
  `docs/guides/environments.md`).

Guards:

- The script never stops, signals or restarts any process; it only looks.
- The install's outcome does not depend on the check: a failed or missing
  process listing tool must not fail `make desktop` (exit 0 after a
  successful install), and in that case print the old, unconditional advice
  rather than claiming nothing is running.
- Do not add version reporting (which version is running vs. installed); that
  is out of scope.

Make the detection testable without a running app, the way
`scripts/desktop-dev-sandbox-test.sh` tests `check_dev_sandbox`: give
`scripts/desktop.sh` a subcommand that runs only the post-install notice
(for example `install-notice`), and variables documented in the script's
header comment, "exist only for its test", that point it at a stand-in
process listing and at the installed binary's path. Add
`scripts/desktop-restart-notice-test.sh` and a `desktop-restart-notice-test`
target in the `Makefile` (with a `## ` help comment like its neighbours),
and add it to `make check`'s prerequisites and to the `check` help line.
The test must cover, on both the Linux and macOS paths (choose the path by a
variable rather than `uname`, so both run on any host):

- the installed app running (several processes of it): the restart notice is
  printed once;
- nothing running: no restart advice;
- only the development app running: no restart advice;
- a bundle running from another path (an extracted `.deb` / a mounted
  `.dmg`): no restart advice;
- the process listing failing: the unconditional advice, and exit status 0.

Update `docs/guides/environments.md` where it describes `make desktop` (the
"production Library" section says to quit the running app first, and the
targets table) so it says that `make desktop` tells you when the build you
were running is still the old one. Keep `scripts/shell-lint` (part of
`make check`) passing.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `make desktop-restart-notice-test` passes and covers, for Linux and
      macOS, the installed app running (notice printed once), nothing running,
      only the development app running, a bundle from another path running
      (no notice in each of those three), and a failing process listing
      (unconditional advice, exit 0).
- [x] `make check` runs `desktop-restart-notice-test`.
- [x] The old unconditional sentence no longer appears in
      `scripts/desktop.sh` (grep appended to `check_command`).
- [x] `docs/guides/environments.md` describes the notice.
