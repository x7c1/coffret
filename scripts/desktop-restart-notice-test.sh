#!/usr/bin/env bash
#
# Show that what `scripts/desktop.sh install` prints once it has installed asks
# for a restart exactly when the installed app is running: not when nothing is,
# when only the development app is, or when a bundle runs from another path;
# and that where the processes cannot be listed it gives the advice to restart
# anyway and still succeeds. The advice names Ctrl+Q beside the tray menu on
# Linux, where there may be no tray icon, and the tray menu alone on macOS.
#
# Each case runs that notice alone (`scripts/desktop.sh install-notice`), never
# an install, with a stand-in ps that prints a listing the case writes (or
# fails), handed over through the variables scripts/desktop.sh documents for
# its test. The platform is chosen by a variable too, so the Linux and the
# macOS cases both run on any host, and the host's own processes are never
# read.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
readonly DESKTOP="$ROOT/scripts/desktop.sh"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0

readonly NOTICE="Coffret is running the build from before this install."
readonly UNSURE="Could not tell whether Coffret is running"

# A stand-in ps: prints the listing file next to it, after checking it was
# asked for every process's command line; exits 1 where there is no listing.
cat >"$work/ps" <<'PS'
#!/usr/bin/env bash
[ "$*" = "-A -o args=" ] || {
  echo "unexpected arguments: $*" >&2
  exit 2
}
listing="$(dirname "$0")/listing"
[ -f "$listing" ] || {
  echo "ps: cannot list processes" >&2
  exit 1
}
cat "$listing"
PS
chmod 0755 "$work/ps"

# Runs the notice as case $1 for platform $2 and checks it prints what $4
# names: "notice" (once), "plain" or "unsure". $3 is "-" for the listing on
# standard input, "failing" for a ps that fails, or "missing" for no ps at all.
expect() {
  local name="$1" platform="$2" listing="$3" want="$4" log="$work/$1.log" count
  local ps="$work/ps"
  rm -f "$work/listing"
  case "$listing" in
    failing) ;;
    missing) ps="$work/no-such-ps" ;;
    *) cat >"$work/listing" ;;
  esac
  if ! COFFRET_INSTALL_PLATFORM="$platform" COFFRET_PS="$ps" \
    "$DESKTOP" install-notice >"$log" 2>&1; then
    echo "FAIL $name: the notice exited non-zero"
    cat "$log"
    failures=$((failures + 1))
    return
  fi
  count="$(grep -cF -- "$NOTICE" "$log" || true)"
  local ok=1
  case "$want" in
    notice) [ "$count" -eq 1 ] && ! grep -qF -- "$UNSURE" "$log" || ok=0 ;;
    plain) [ "$count" -eq 0 ] && ! grep -qiF -- "quit" "$log" && grep -qxF "Installed." "$log" || ok=0 ;;
    unsure) [ "$count" -eq 0 ] && grep -qF -- "$UNSURE" "$log" || ok=0 ;;
  esac
  if [ "$want" != plain ]; then
    grep -qF -- "Quit Coffret" "$log" || ok=0
    case "$platform" in
      Linux) grep -qF -- "Ctrl+Q" "$log" || ok=0 ;;
      Darwin) ! grep -qF -- "Ctrl+Q" "$log" || ok=0 ;;
    esac
  fi
  if [ "$ok" -eq 0 ]; then
    echo "FAIL $name: expected the $want output"
    cat "$log"
    failures=$((failures + 1))
    return
  fi
  if grep -q $'\e' "$log"; then
    echo "FAIL $name: printed terminal escapes to a file"
    cat "$log"
    failures=$((failures + 1))
    return
  fi
  echo "ok   $name"
}

readonly LINUX_BIN=/opt/Coffret/coffret-desktop
readonly MAC_APP=/Applications/Coffret.app
readonly DEV_ELECTRON=/home/someone/coffret/frontend/node_modules/.pnpm/electron@1.2.3/node_modules/electron/dist/electron

# Linux.

expect linux-installed-running Linux - notice <<LIST
/sbin/init splash
$LINUX_BIN
$LINUX_BIN --type=zygote --no-zygote-sandbox
$LINUX_BIN --type=zygote
$LINUX_BIN --type=gpu-process --enable-crash-reporter
$LINUX_BIN --type=renderer --enable-crash-reporter
LIST

expect linux-nothing-running Linux - plain <<LIST
/sbin/init splash
/usr/bin/gnome-shell
bash
LIST

expect linux-dev-app-running Linux - plain <<LIST
/sbin/init splash
$DEV_ELECTRON /home/someone/coffret/frontend/packages/apps/desktop
$DEV_ELECTRON --type=zygote
$DEV_ELECTRON --type=renderer
LIST

expect linux-extracted-deb-running Linux - plain <<LIST
/sbin/init splash
/tmp/try$LINUX_BIN --user-data-dir=/tmp/tmp.abc
/tmp/try$LINUX_BIN --type=zygote
${LINUX_BIN}-old
LIST

expect linux-listing-failing Linux failing unsure </dev/null
expect linux-listing-missing Linux missing unsure </dev/null

# macOS.

expect mac-installed-running Darwin - notice <<LIST
/sbin/launchd
$MAC_APP/Contents/MacOS/Coffret
$MAC_APP/Contents/Frameworks/Coffret Helper (GPU).app/Contents/MacOS/Coffret Helper (GPU) --type=gpu-process
$MAC_APP/Contents/Frameworks/Coffret Helper (Renderer).app/Contents/MacOS/Coffret Helper (Renderer) --type=renderer
LIST

expect mac-nothing-running Darwin - plain <<LIST
/sbin/launchd
/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
LIST

expect mac-dev-app-running Darwin - plain <<LIST
/sbin/launchd
/Users/someone/coffret/frontend/node_modules/.pnpm/electron@1.2.3/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron /Users/someone/coffret/frontend/packages/apps/desktop
/Users/someone/coffret/frontend/node_modules/.pnpm/electron@1.2.3/node_modules/electron/dist/Electron.app/Contents/Frameworks/Electron Helper.app/Contents/MacOS/Electron Helper --type=utility
LIST

expect mac-mounted-dmg-running Darwin - plain <<LIST
/sbin/launchd
/Volumes/Coffret 1.2.3-arm64/Coffret.app/Contents/MacOS/Coffret --user-data-dir=/tmp/tmp.abc
/Volumes/Coffret 1.2.3-arm64/Coffret.app/Contents/Frameworks/Coffret Helper.app/Contents/MacOS/Coffret Helper --type=utility
LIST

expect mac-listing-failing Darwin failing unsure </dev/null
expect mac-listing-missing Darwin missing unsure </dev/null

if [ "$failures" -ne 0 ]; then
  echo "desktop-restart-notice-test: $failures case(s) failed" >&2
  exit 1
fi
echo "desktop-restart-notice-test: every case answered as expected"
