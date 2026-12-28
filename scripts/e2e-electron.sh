#!/usr/bin/env bash
#
# The desktop app's journey, end to end: the Electron app itself, unpackaged,
# over a Library on MinIO.
#
# The browser journeys (`make e2e-it`, scripts/e2e-it.sh) walk the explorer in
# Chromium behind the development host. What only the desktop app does — the
# Passphrase window its door serves, the explorer in a window of its own, a
# drop taken by path, the idle lock and the unlock in place, and a quit that
# leaves nothing running — is walked here, by Playwright's Electron driver,
# in `frontend/packages/apps/e2e/electron/`.
#
# This builds what the app runs from a checkout (`make desktop-dev-build`: the
# explorer, the Node-API addon with the explorer compiled in, and the app's
# code), starts MinIO in Docker as scripts/e2e-it.sh does, creates a Library on
# it with the command line under a state directory of its own, and hands the
# suite the rest. The app is started with that state directory, a browser-data
# directory of its own and a one-minute idle interval, so it touches neither
# the development state directory nor an installed app's data, and runs beside
# either. A second, shorter journey starts it over a state directory with nothing
# in it, and walks the form that joins a Library up to the refusal of a
# malformed Recovery Code, which is made before anybody is asked for a consent.
#
# On Linux the app is started with `--no-sandbox`, for this run alone: the
# Electron binary of the npm package carries a `chrome-sandbox` that is not
# setuid root, and Ubuntu 24.04 refuses the unprivileged user namespaces that
# would stand in for it. Nothing in the app or its bundle turns the sandbox off.
#
# The app needs a display, and on Linux one that draws: where a GNOME session
# has blanked its screen, Chromium's `Page.captureScreenshot` never returns and
# the journey stops at its first picture. So on Linux the run picks where the
# app is shown before it builds anything:
#
# - the current display (DISPLAY, or WAYLAND_DISPLAY naming a socket that is
#   there) where there is one and the login session does not report itself
#   idle (`loginctl show-session <session> -p IdleHint`, the session being
#   XDG_SESSION_ID or else the user's graphical one), which is what a blanked
#   screen reports. `xvfb-run`, as CI runs this, gives it such a display;
# - otherwise a headless weston of its own (`weston --backend=headless`, on a
#   socket named after this run), with the app on Wayland
#   (`--ozone-platform=wayland`) and DISPLAY unset, where weston is on the
#   PATH. It is stopped on the way out, and what it said is in its log;
# - otherwise it refuses, saying why, rather than hang.
#
# COFFRET_E2E_ELECTRON_DISPLAY=current or =weston takes that choice instead;
# `scripts/e2e-electron.sh choose-display` makes the choice alone and prints
# it, which scripts/e2e-electron-display-test.sh runs over stand-ins.
#
# Nothing is left behind but the pictures under .tmp/e2e-electron/screenshots/
# and, for a run that failed, its logs, traces and pictures under
# .tmp/e2e-electron-failed/<when>/. MinIO is removed on the way out, and
# .tmp/e2e-electron/ is made again on every run.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT

readonly WORK="$ROOT/.tmp/e2e-electron"
readonly SCREENSHOTS="$WORK/screenshots"
readonly LOG_DIR="$WORK/logs"
readonly ARTIFACTS="$WORK/playwright"
readonly APP_DIR="$ROOT/frontend/packages/apps/desktop"

# A container and a port of its own, apart from scripts/e2e-it.sh's, so that
# the two targets can run one after the other without either finding the
# other's container in its way.
CONTAINER="${COFFRET_E2E_ELECTRON_MINIO_CONTAINER:-coffret-minio-e2e-electron}"
MINIO_PORT="${COFFRET_E2E_ELECTRON_MINIO_PORT:-19011}"
# scripts/lib/minio.sh reads the MinIO image and the AWS CLI image from their
# pins under docker/, and holds the way the container is started and the
# bucket made.
# shellcheck source=scripts/lib/minio.sh
source "$ROOT/scripts/lib/minio.sh"

# Credentials that only ever reach a container this script starts and stops.
readonly ACCESS_KEY="coffret-e2e"
readonly SECRET_KEY="coffret-e2e-secret"
readonly BUCKET="coffret-e2e-electron"

# A fixed test string, protecting a Library of generated JPEGs that is thrown
# away with the rest of .tmp/e2e-electron/.
readonly PASSPHRASE="a coffret desktop journey against MinIO"

readonly LIBRARY="main"
readonly PREFIX="runs"
readonly ALBUM="$PREFIX/album-000"
readonly FIRST_PHOTO="img-00000.jpg"

# The shortest idle interval the app takes: a whole number of minutes, at
# least one.
readonly IDLE_MINUTES=1

readonly STARTUP_TIMEOUT_SECONDS=60

fail() {
  echo "$*" >&2
  exit 1
}

# ---------------------------------------------------------------------------
# Where the app is shown.
# ---------------------------------------------------------------------------

# What the choice reads, each replaceable for the display test: the weston to
# start ("" for none) and the loginctl to ask.
WESTON="${COFFRET_E2E_WESTON-$(command -v weston || true)}"
LOGINCTL="${COFFRET_E2E_LOGINCTL:-loginctl}"

# Whether DISPLAY or WAYLAND_DISPLAY names a display this run can reach.
display_usable() {
  [ -n "${DISPLAY:-}" ] && return 0
  local wayland="${WAYLAND_DISPLAY:-}"
  [ -n "$wayland" ] || return 1
  case "$wayland" in
    /*) [ -S "$wayland" ] ;;
    *) [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -S "$XDG_RUNTIME_DIR/$wayland" ] ;;
  esac
}

# Whether the login session reports itself idle, which is what a blanked
# screen reports. A session that cannot be asked about (no loginctl, no
# session, a CI runner) is not taken as blanked.
screen_blanked() {
  local session="${XDG_SESSION_ID:-}" idle
  if [ -z "$session" ]; then
    session="$("$LOGINCTL" show-user "$(id -un)" -p Display --value 2>/dev/null)" || return 1
  fi
  [ -n "$session" ] || return 1
  idle="$("$LOGINCTL" show-session "$session" -p IdleHint --value 2>/dev/null)" || return 1
  [ "$idle" = yes ]
}

# Prints `current` or `weston`, and says why on standard error; refuses, saying
# why, where neither will do.
choose_display() {
  case "${COFFRET_E2E_ELECTRON_DISPLAY:-}" in
    current | weston)
      echo "the display is $COFFRET_E2E_ELECTRON_DISPLAY, as COFFRET_E2E_ELECTRON_DISPLAY says" >&2
      echo "$COFFRET_E2E_ELECTRON_DISPLAY"
      return
      ;;
    "") ;;
    *) fail "COFFRET_E2E_ELECTRON_DISPLAY is $COFFRET_E2E_ELECTRON_DISPLAY; it takes current or weston." ;;
  esac
  if [ "$(uname -s)" != Linux ]; then
    echo current
    return
  fi
  local why instead
  if ! display_usable; then
    why="there is no display (neither DISPLAY nor a WAYLAND_DISPLAY socket)"
    instead="install weston, or run this under xvfb-run as CI does"
  elif screen_blanked; then
    why="the login session reports the screen blanked (IdleHint=yes), where the app's screenshots never return"
    instead="install weston, wake the screen, or run this under xvfb-run with COFFRET_E2E_ELECTRON_DISPLAY=current"
  else
    echo "the app is shown on the current display" >&2
    echo current
    return
  fi
  if [ -n "$WESTON" ]; then
    echo "$why, so the app is shown on a headless weston of its own" >&2
    echo weston
    return
  fi
  fail "the desktop app's journey cannot run here: $why, and weston, which it would" \
    "show the app on instead, is not installed; $instead."
}

case "${1:-}" in
  choose-display)
    choose_display
    exit 0
    ;;
  "") ;;
  *) fail "usage: scripts/e2e-electron.sh [choose-display]" ;;
esac

SHOWN_ON="$(choose_display)"
readonly SHOWN_ON

for tool in docker curl jq pnpm cargo node; do
  command -v "$tool" >/dev/null 2>&1 ||
    fail "$tool is needed to run the desktop app's journey and is not on this PATH."
done

WESTON_PID=""

teardown() {
  if [ -n "$WESTON_PID" ]; then
    kill "$WESTON_PID" 2>/dev/null || true
    wait "$WESTON_PID" 2>/dev/null || true
  fi
  docker rm --force --volumes "$CONTAINER" >/dev/null 2>&1 || true
}

# Also clears a container left behind by a run that was killed outright.
trap teardown EXIT
teardown

rm -rf "$WORK"
readonly STATE_DIR="$WORK/state"
readonly USER_DATA_DIR="$WORK/user-data"
readonly JOINING_STATE_DIR="$WORK/joining/state"
readonly JOINING_USER_DATA_DIR="$WORK/joining/user-data"
readonly MAPPED_ROOT="$WORK/$PREFIX"
readonly SPARE="$WORK/spare"
readonly DROP_FILE="$WORK/dropped/dropped.jpg"
mkdir -p "$WORK" "$LOG_DIR" "$SCREENSHOTS" "$STATE_DIR" "$USER_DATA_DIR" \
  "$JOINING_STATE_DIR" "$JOINING_USER_DATA_DIR" \
  "$MAPPED_ROOT" "$SPARE" "$(dirname "$DROP_FILE")"

echo "=== the desktop app's journey, against MinIO ==="
echo
echo "Working directory:  $WORK"
echo "Screenshots:        $SCREENSHOTS"
echo "Logs:               $LOG_DIR"
echo "Shown on:           $SHOWN_ON"
echo

# ---------------------------------------------------------------------------
# What the run needs, built once and up front.
# ---------------------------------------------------------------------------

echo "--- building the command line, the fixtures and the desktop app ---"
(cd "$ROOT/backend" && cargo build --release -p coffret-cli -p coffret-fixtures)
readonly COFFRET="$ROOT/backend/target/release/coffret"
readonly FIXTURES="$ROOT/backend/target/release/coffret-fixtures"
make --no-print-directory -C "$ROOT" desktop-dev-build

# The Electron binary the desktop package runs on, fetched the first time it is
# asked for: the package resolves to its path, downloading it where it is not
# there yet. A download announces itself on standard output, so the first
# resolution, which may download, goes to standard error, and only the second,
# which cannot, is read as the path.
(cd "$APP_DIR" && node -e "require('electron')") >&2 ||
  fail "the desktop package's Electron binary could not be found or fetched."
ELECTRON_BIN="$(cd "$APP_DIR" && node -p "require('electron')")" ||
  fail "the desktop package's Electron binary could not be found or fetched."
[ -x "$ELECTRON_BIN" ] || fail "the Electron binary is not at $ELECTRON_BIN."
readonly ELECTRON_BIN

# One switch a line, as the suite reads them.
ELECTRON_SWITCHES=""
if [ "$(uname -s)" = Linux ]; then
  ELECTRON_SWITCHES="--no-sandbox"
fi
if [ "$SHOWN_ON" = weston ]; then
  ELECTRON_SWITCHES="$ELECTRON_SWITCHES"$'\n'"--ozone-platform=wayland"
fi
readonly ELECTRON_SWITCHES

# ---------------------------------------------------------------------------
# A headless weston, where the app is shown on one.
# ---------------------------------------------------------------------------

if [ "$SHOWN_ON" = weston ]; then
  [ -n "$WESTON" ] || fail "COFFRET_E2E_ELECTRON_DISPLAY is weston, and weston is not installed."
  [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -d "$XDG_RUNTIME_DIR" ] ||
    fail "weston needs XDG_RUNTIME_DIR to name a directory to put its socket in, and it does not."
  readonly WESTON_SOCKET="coffret-e2e-electron-$$"
  echo
  echo "--- starting a headless weston on $WESTON_SOCKET ---"
  "$WESTON" --backend=headless --no-config --socket="$WESTON_SOCKET" --width=1600 --height=1000 \
    --idle-time=0 >"$LOG_DIR/weston.log" 2>&1 &
  WESTON_PID=$!
  waited=0
  until [ -S "$XDG_RUNTIME_DIR/$WESTON_SOCKET" ]; do
    kill -0 "$WESTON_PID" 2>/dev/null ||
      fail "weston ended before it listened; what it said is in $LOG_DIR/weston.log"
    [ "$waited" -lt $((STARTUP_TIMEOUT_SECONDS * 10)) ] ||
      fail "weston did not listen on $WESTON_SOCKET within ${STARTUP_TIMEOUT_SECONDS}s; what it said is in $LOG_DIR/weston.log"
    sleep 0.1
    waited=$((waited + 1))
  done
  unset DISPLAY
  export WAYLAND_DISPLAY="$WESTON_SOCKET"
fi

# ---------------------------------------------------------------------------
# MinIO, as scripts/e2e-it.sh starts it.
# ---------------------------------------------------------------------------

echo
echo "--- starting MinIO in $CONTAINER on port $MINIO_PORT ---"
minio_run "$CONTAINER" "$MINIO_PORT" "$ACCESS_KEY" "$SECRET_KEY" ||
  fail "MinIO could not be started, and the line above is docker's own account of why."

minio_await "$CONTAINER" "$MINIO_PORT" "$STARTUP_TIMEOUT_SECONDS" ||
  fail "MinIO did not become healthy within ${STARTUP_TIMEOUT_SECONDS}s"

minio_create_bucket "$CONTAINER" "$ACCESS_KEY" "$SECRET_KEY" "$BUCKET" ||
  fail "the bucket ${BUCKET} could not be created in MinIO."

# What the Library signs with, the command line's and the app's alike: the
# SDK's own resolution reads the environment first.
export AWS_ACCESS_KEY_ID="$ACCESS_KEY"
export AWS_SECRET_ACCESS_KEY="$SECRET_KEY"
export AWS_REGION="us-east-1"
readonly ENDPOINT="http://127.0.0.1:${MINIO_PORT}"

# ---------------------------------------------------------------------------
# One Library, on one device.
# ---------------------------------------------------------------------------

# The command line, under the run's state directory, with the Passphrase on
# its standard input and the answer kept as JSON.
run_cli() {
  printf '%s\n' "$PASSPHRASE" |
    COFFRET_STATE_DIR="$STATE_DIR" COFFRET_LOG_DIR="$LOG_DIR" "$COFFRET" --json "$@" \
      >"$WORK/last-answer.json"
}

echo
echo "--- creating the Library $LIBRARY ---"
run_cli init --name "$LIBRARY" --s3 --bucket "$BUCKET" --endpoint "$ENDPOINT" \
  --path-style --passphrase-stdin || fail "the Library was not created."
echo "(The Recovery Code init printed is for a Library thrown away with this run.)"

"$FIXTURES" --out "$MAPPED_ROOT" --photos 3 --pages 0
"$FIXTURES" --out "$SPARE" --photos 1 --pages 0
cp "$SPARE/album-000/img-00000.jpg" "$DROP_FILE"

run_cli map --library "$LIBRARY" --prefix "$PREFIX" "$MAPPED_ROOT" ||
  fail "$PREFIX could not be mapped."
run_cli sync --library "$LIBRARY" --passphrase-stdin || fail "the first sync failed."
jq --exit-status '.answer.committed_head' "$WORK/last-answer.json" >/dev/null ||
  fail "the first sync committed nothing."

# ---------------------------------------------------------------------------
# The journey, in the app.
# ---------------------------------------------------------------------------

echo
echo "--- the desktop app, over $LIBRARY ---"
echo "It waits out a ${IDLE_MINUTES}-minute idle lock on the way."
echo
cd "$ROOT/frontend"
COFFRET_E2E_ELECTRON_BIN="$ELECTRON_BIN" \
  COFFRET_E2E_APP_DIR="$APP_DIR" \
  COFFRET_E2E_ELECTRON_SWITCHES="$ELECTRON_SWITCHES" \
  COFFRET_E2E_STATE_DIR="$STATE_DIR" \
  COFFRET_E2E_LOG_DIR="$LOG_DIR" \
  COFFRET_E2E_USER_DATA_DIR="$USER_DATA_DIR" \
  COFFRET_E2E_JOINING_STATE_DIR="$JOINING_STATE_DIR" \
  COFFRET_E2E_JOINING_USER_DATA_DIR="$JOINING_USER_DATA_DIR" \
  COFFRET_E2E_LIBRARY="$LIBRARY" \
  COFFRET_E2E_PASSPHRASE="$PASSPHRASE" \
  COFFRET_E2E_MAPPED="$PREFIX" \
  COFFRET_E2E_ALBUM="$ALBUM" \
  COFFRET_E2E_FIRST_PHOTO="$FIRST_PHOTO" \
  COFFRET_E2E_DROP_FILE="$DROP_FILE" \
  COFFRET_E2E_IDLE_MINUTES="$IDLE_MINUTES" \
  COFFRET_E2E_ARTIFACTS="$ARTIFACTS" \
  COFFRET_E2E_SCREENSHOTS="$SCREENSHOTS" \
  pnpm --filter @coffret/e2e run test:electron || {
  # The run's directory is made again by the next run, so what a failure
  # leaves to read — the app's log above all, which says what put the idle
  # lock off — is kept apart from it, one directory per failed run.
  kept="$ROOT/.tmp/e2e-electron-failed/$(date -u +%Y%m%dT%H%M%SZ)"
  mkdir -p "$kept"
  # A run that failed early may not have made all three; what is missing has
  # nothing to keep, and what could not be copied is said rather than claimed.
  missed=""
  for dir in "$LOG_DIR" "$ARTIFACTS" "$SCREENSHOTS"; do
    [ -d "$dir" ] || continue
    cp -r "$dir" "$kept/" || missed="$missed $dir"
  done
  [ -z "$missed" ] ||
    fail "the desktop app's journey failed, and$missed could not be kept under $kept (cp said why above)"
  fail "the desktop app's journey failed; its logs, traces and pictures are kept under $kept"
}

echo
echo "=== the desktop app's journey held ==="
echo
echo "Screenshots:  $SCREENSHOTS"
echo "Logs:         $LOG_DIR"
