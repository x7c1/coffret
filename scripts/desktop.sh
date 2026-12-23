#!/usr/bin/env bash
#
# The desktop app (frontend/packages/apps/desktop, on Electron): bundling it,
# installing it, and running the development app from the checkout. The
# Makefile's `desktop*` targets call this.
#
#   scripts/desktop.sh build       bundle the installed app for this host
#                                  under frontend/packages/apps/desktop/release/:
#                                  on macOS Coffret_<version>_aarch64.dmg (and
#                                  mac-arm64/Coffret.app), on Linux
#                                  coffret-desktop_<version>_amd64.deb
#   scripts/desktop.sh install     install what `build` bundled: on Linux the
#                                  newest .deb, through apt, from a copy in a
#                                  temporary directory apt can read; on macOS
#                                  /Applications/Coffret.app, replaced
#   scripts/desktop.sh dev-build   build what `dev` runs: the explorer, the
#                                  Node-API addon and the app's code
#   scripts/desktop.sh dev         run the app from the checkout, as the
#                                  development app
#   scripts/desktop.sh dev-sandbox-check
#                                  run only the check `dev` makes on Linux
#                                  before it starts the app (check_dev_sandbox),
#                                  on any host; scripts/desktop-dev-sandbox-test.sh
#                                  calls it
#   scripts/desktop.sh install-notice
#                                  print only what `install` prints once it has
#                                  installed (install_notice), on any host;
#                                  scripts/desktop-restart-notice-test.sh calls
#                                  it
#   scripts/desktop.sh place-addon place the Node-API addon Cargo built
#                                  (libcoffret_napi.dylib or .so) as
#                                  backend/target/release/coffret.node under a
#                                  new inode; `make napi-addon` calls it
#
# The app runs the server in its own process through the Node-API addon
# (coffret-napi, built by `make napi-addon` as backend/target/release/coffret.node
# with the explorer compiled in). `build` makes the explorer and the addon, the
# app's code, and then the bundle, with electron-builder and the configuration
# in the package (electron-builder.config.js), which says what the bundle
# carries and how it is signed and locked down. It then checks the bundle
# against that (scripts/check-desktop-bundle.sh).
#
# The bundle's version is the workspace version of backend/Cargo.toml, read
# through `cargo metadata` (scripts/workspace-version.sh) and handed to
# electron-builder as COFFRET_BUNDLE_VERSION; the package's own version is a
# placeholder. A release raises the workspace version, so the bundles of a
# release carry its number.
#
# Two apps, told apart by their identifier, which the app takes from how it is
# run (src/settings.ts). The installed one, from a bundle, is
# `io.github.x7c1.coffret`, and serves the Libraries under the binaries'
# default state directory, since nothing sets another. The development one,
# run from the checkout by `dev`, is `io.github.x7c1.coffret.dev`: it carries
# the badged icons, its own single-instance scope and its own app ID, so it
# runs beside the installed app rather than handing its launch over to it, and
# it serves the Libraries under COFFRET_STATE_DIR, which the Makefile exports
# as the development state directory (docs/guides/environments.md) and without
# which both `dev` and the app refuse to run.
#
# `place-addon` copies the library to a temporary name beside coffret.node and
# renames it over coffret.node, rather than copying onto coffret.node. A copy
# onto it rewrites the file under its old inode: on macOS a development app
# that has the addon loaded then holds a mapping whose file changed under it,
# and the kernel kills the next app started from that file (its code signature
# no longer matches the file it was recorded for). The rename makes the path a
# new file, so what has the old one mapped keeps it until it exits. This
# variable points it elsewhere, and exists only for its test
# (scripts/desktop-addon-test.sh):
#
#   COFFRET_ADDON_DIR              the directory that holds the library Cargo
#                                  built and receives coffret.node, by default
#                                  backend/target/release
#
# On Linux the addon is built with the system's C compiler, /usr/bin/cc,
# whatever PATH puts first, and refused where the system cannot load it
# (check_loadable): Electron is loaded by the distribution's dynamic loader, so
# the addon must be too. A compiler from a Nix profile, say, would make it ask
# for libraries the host's loader does not find.
#
# On Linux `dev` also refuses to start where Chromium's sandbox could not start
# (check_dev_sandbox). Ubuntu 24.04 and later set
# kernel.apparmor_restrict_unprivileged_userns to 1, so only a program an
# AppArmor profile allows may create the user namespaces the sandbox needs; the
# installed app's profile names /opt/Coffret/coffret-desktop alone, and
# Chromium would abort the development app with a message that points at a
# setuid chrome-sandbox instead. Where the restriction holds, the check wants
# the checkout's chrome-sandbox setuid root or a profile under /etc/apparmor.d/
# whose attachment matches the checkout's Electron binary, and otherwise prints
# the profile and the commands that install it, and stops. It never runs sudo
# itself. These variables point it elsewhere, and exist only for its test:
#
#   COFFRET_USERNS_RESTRICT_FILE   the restriction's file, by default
#                                  /proc/sys/kernel/apparmor_restrict_unprivileged_userns
#   COFFRET_APPARMOR_DIR           the profiles' directory, by default
#                                  /etc/apparmor.d
#   COFFRET_ELECTRON_BINARY        the Electron binary the development app
#                                  runs, by default the one the desktop
#                                  package's electron dependency resolves to
#   COFFRET_SANDBOX_HELPER_OWNER   the user ID a setuid chrome-sandbox must
#                                  belong to, by default 0 (root); the test
#                                  sets its own, since it cannot make a file
#                                  root's without root

# After installing, `install` looks for the installed app running
# (install_notice): a process whose command line starts with the installed
# binary, /opt/Coffret/coffret-desktop on Linux (Electron's helper processes
# run from the same path) or /Applications/Coffret.app/Contents/MacOS/Coffret on
# macOS (its helpers run from under Contents/Frameworks/ and are not looked
# for). The development app, which runs the checkout's Electron, and a bundle
# run from a mounted .dmg or an extracted .deb elsewhere run from other paths,
# so they do not count. A running app keeps the build it started with until it
# is quit, so where the installed app runs, it says so, set apart from the
# install's own output; where it does not, it says only that it installed.
# Where the processes cannot be listed, it gives the advice to restart without
# saying whether the app is running. It only looks: it never stops or signals
# a process, and it never fails the install. These variables point it
# elsewhere, and exist only for its test:
#
#   COFFRET_INSTALL_PLATFORM       the platform whose installed app is looked
#                                  for, Linux or Darwin, by default uname -s
#   COFFRET_INSTALLED_BINARY       the installed app's binary, by default the
#                                  platform's path above
#   COFFRET_PS                     the program that lists the processes, called
#                                  as `ps -A -o args=`, by default ps

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
cd "$ROOT"

readonly APP_DIR="$ROOT/frontend/packages/apps/desktop"
readonly RELEASE_DIR="$APP_DIR/release"
readonly NAPI_ADDON="$ROOT/backend/target/release/coffret.node"
readonly DEV_IDENTIFIER="io.github.x7c1.coffret.dev"
readonly SYSTEM_CC="/usr/bin/cc"

usage() {
  echo "usage: scripts/desktop.sh build|install|install-notice|dev-build|dev|dev-sandbox-check|place-addon" >&2
  exit 2
}

fail() {
  echo "error: $*" >&2
  exit 1
}

# On Linux, makes the builds that follow compile C and link with the system's
# compiler: CC for the build scripts that compile C, the linker for the addon.
use_system_toolchain() {
  [ "$(uname -s)" = Linux ] || return 0
  [ -x "$SYSTEM_CC" ] ||
    fail "$SYSTEM_CC is missing; the desktop app's addon links with the system's C compiler on Linux, so install it once with: sudo apt install build-essential"
  export CC="$SYSTEM_CC"
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$SYSTEM_CC"
}

# The program interpreter an ELF executable asks for, which must be the
# system's (under /lib64 or /lib, not /nix/store).
interpreter_of() {
  local bin="$1" headers interp
  # LC_ALL=C: a translated readelf words the interpreter line differently.
  headers="$(LC_ALL=C readelf -l "$bin")" || fail "readelf cannot read $bin as an ELF binary"
  interp="$(sed -n 's/.*Requesting program interpreter: \(.*\)]$/\1/p' <<<"$headers")"
  [ -n "$interp" ] || fail "$bin names no program interpreter"
  case "$interp" in
    /lib64/* | /lib/*) ;;
    *) fail "$bin asks for the program interpreter $interp, not the system's under /lib64 or /lib" ;;
  esac
  echo "$interp"
}

# Refuses, on Linux, an addon the app cannot load: every library it needs
# must resolve through the program interpreter of the executable that loads
# it, `electron`, from an empty environment, as when the app is started
# from the desktop. The loader's own exit status is what counts; its message
# for a missing library varies.
check_loadable() {
  local addon="$1" electron="$2" interp
  [ "$(uname -s)" = Linux ] || return 0
  command -v readelf >/dev/null 2>&1 ||
    fail "readelf is missing; install binutils once with: sudo apt install build-essential"
  [ -f "$addon" ] || fail "$addon is not built"
  [ -f "$electron" ] || fail "$electron is missing"
  interp="$(interpreter_of "$electron")"
  env -i "$interp" --list "$addon" >/dev/null ||
    fail "$addon does not load with the program interpreter $interp from an empty environment; a library it needs is missing, or it was linked with a compiler other than $SYSTEM_CC"
  echo "$addon loads with $interp"
}

# Places the library Cargo built in $COFFRET_ADDON_DIR (the .dylib on macOS,
# the .so on Linux) as coffret.node there, under a new inode: a copy under a
# temporary name in the same directory, so that the rename over coffret.node
# stays on one filesystem and is atomic.
place_addon() {
  local dir="${COFFRET_ADDON_DIR:-$ROOT/backend/target/release}" built="" candidate
  for candidate in "$dir/libcoffret_napi.dylib" "$dir/libcoffret_napi.so"; do
    if [ -f "$candidate" ]; then
      built="$candidate"
      break
    fi
  done
  [ -n "$built" ] || fail "the addon's library was not found under $dir"
  PLACING="$(mktemp "$dir/.coffret.node.XXXXXX")"
  trap remove_placing EXIT
  cp "$built" "$PLACING"
  # mktemp makes the file readable by its owner alone; give it the mode a
  # plain copy of the library would have.
  chmod 0755 "$PLACING"
  mv -f "$PLACING" "$dir/coffret.node"
  PLACING=""
  echo "Placed $built as $dir/coffret.node"
}

PLACING=""
remove_placing() {
  [ -z "$PLACING" ] || rm -f "$PLACING"
}

# The frontend's dependencies, electron and electron-builder among them.
require_frontend_dependencies() {
  [ -x "$APP_DIR/node_modules/.bin/electron" ] ||
    fail "the frontend's dependencies are not installed; run \`pnpm install\` in frontend/ first"
}

# The explorer, the addon with the explorer compiled in, and the app's code.
build_parts() {
  require_frontend_dependencies
  use_system_toolchain
  make --no-print-directory -C "$ROOT" napi-addon
  (cd "$ROOT/frontend" && pnpm --filter @coffret/desktop build)
}

# The installed app, bundled for this host. The release directory is emptied
# first, so that what is left in it is this build's alone.
build_app() {
  local version targets
  case "$(uname -s)" in
    Linux) targets=(--linux deb --x64) ;;
    Darwin) targets=(--mac dmg --arm64) ;;
    *) fail "the desktop app is bundled on Linux and macOS only" ;;
  esac
  version="$("$ROOT/scripts/workspace-version.sh" "$ROOT/backend")"
  build_parts
  rm -rf "$RELEASE_DIR"
  echo "Bundling Coffret $version"
  (cd "$APP_DIR" &&
    COFFRET_BUNDLE_VERSION="$version" pnpm exec electron-builder \
      --config electron-builder.config.js --publish never "${targets[@]}")
  if [ "$(uname -s)" = Linux ]; then
    check_loadable "$RELEASE_DIR/linux-unpacked/resources/coffret.node" \
      "$RELEASE_DIR/linux-unpacked/coffret-desktop"
  fi
  "$ROOT/scripts/check-desktop-bundle.sh" "$(the_bundle)" "$version"
}

# The one bundle `build` made, a .dmg on macOS and a .deb on Linux, refusing
# none or more than one.
the_bundle() {
  local bundles
  shopt -s nullglob
  bundles=("$RELEASE_DIR"/*.dmg "$RELEASE_DIR"/*.deb)
  shopt -u nullglob
  [ "${#bundles[@]}" -eq 1 ] ||
    fail "expected one .dmg or .deb under $RELEASE_DIR, found ${#bundles[@]}: ${bundles[*]}"
  echo "${bundles[0]}"
}

# A fresh directory apt's unprivileged `_apt` user can read, holding a copy of
# the .deb, so that apt does not warn that the download is performed unsandboxed
# because the file under the home directory is out of `_apt`'s reach. Prints
# the copy's path; the caller removes the directory. The steps are chained
# because the caller reads the path through a command substitution, where
# `set -e` does not hold: a failed copy must fail the substitution rather than
# print a path.
stage_deb() {
  local deb="$1" dir="$2"
  chmod 0755 "$dir" &&
    install -m 0644 "$deb" "$dir/" &&
    echo "$dir/$(basename "$deb")"
}

STAGE_DIR=""
remove_stage_dir() {
  [ -z "$STAGE_DIR" ] || rm -rf "$STAGE_DIR"
}

# --reinstall, because a local build keeps the release's version number, which
# apt would otherwise treat as already installed. The newest .deb is the one
# just built.
install_app() {
  case "$(uname -s)" in
    Linux)
      local deb
      deb="$(find "$RELEASE_DIR" -maxdepth 1 -name 'coffret-desktop_*.deb' -printf '%T@ %p\n' 2>/dev/null |
        sort -nr | head -n 1 | cut -d' ' -f2-)"
      [ -n "$deb" ] || fail "no coffret-desktop .deb under $RELEASE_DIR; run make desktop-build"
      # Under /tmp rather than TMPDIR, which may itself be private.
      STAGE_DIR="$(mktemp -d /tmp/coffret-desktop-install.XXXXXX)"
      trap remove_stage_dir EXIT
      # The addon the .deb carries, not the one in the target directory, which
      # a later build may have replaced.
      dpkg-deb -x "$deb" "$STAGE_DIR/root"
      check_loadable "$STAGE_DIR/root/opt/Coffret/resources/coffret.node" \
        "$STAGE_DIR/root/opt/Coffret/coffret-desktop"
      local staged
      staged="$(stage_deb "$deb" "$STAGE_DIR")"
      echo "Installing $deb"
      sudo apt install --reinstall "$staged"
      ;;
    Darwin)
      local app="$RELEASE_DIR/mac-arm64/Coffret.app"
      [ -d "$app" ] || fail "no $app; run make desktop-build"
      echo "Installing $app to /Applications"
      rm -rf /Applications/Coffret.app
      ditto "$app" /Applications/Coffret.app
      ;;
    *)
      fail "the desktop app installs on Linux and macOS only; make desktop-build bundles it"
      ;;
  esac
  install_notice
}

# Whether the installed app is running: 0 where it is, 1 where it is not, and
# 2 where the processes cannot be listed (or the platform has no installed
# app).
installed_app_running() {
  local platform="${COFFRET_INSTALL_PLATFORM:-$(uname -s)}" binary listing line
  case "$platform" in
    Linux) binary="${COFFRET_INSTALLED_BINARY:-/opt/Coffret/coffret-desktop}" ;;
    Darwin) binary="${COFFRET_INSTALLED_BINARY:-/Applications/Coffret.app/Contents/MacOS/Coffret}" ;;
    *) return 2 ;;
  esac
  listing="$("${COFFRET_PS:-ps}" -A -o args= 2>/dev/null)" || return 2
  [ -n "$listing" ] || return 2
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    case "$line" in
      "$binary" | "$binary "*) return 0 ;;
    esac
  done <<<"$listing"
  return 1
}

# What `install` prints once it has installed. It never fails: the install has
# already succeeded whatever it finds.
#
# Off macOS it names Ctrl+Q beside the tray menu: a Linux desktop may host no
# tray icon, and then the app has no tray menu to quit it from.
install_notice() {
  local running=0 platform="${COFFRET_INSTALL_PLATFORM:-$(uname -s)}"
  local quit="\"Quit Coffret\" in its tray menu"
  [ "$platform" = Darwin ] || quit+=" or Ctrl+Q in its window"
  installed_app_running || running=$?
  case "$running" in
    0)
      local on="" off=""
      if [ -t 1 ]; then
        on=$'\e[1;33m'
        off=$'\e[0m'
      fi
      echo "Installed."
      echo
      echo "${on}==================================================================${off}"
      echo "${on}  Coffret is running the build from before this install.${off}"
      echo "${on}  Quit it with $quit,${off}"
      echo "${on}  then start it again to use the new build.${off}"
      echo "${on}==================================================================${off}"
      ;;
    1)
      echo "Installed."
      ;;
    *)
      echo "Installed. Could not tell whether Coffret is running; if it is, quit it with $quit, then start it again to use the new build."
      ;;
  esac
}

dev_build() {
  build_parts
  if [ "$(uname -s)" = Linux ]; then
    # The Electron package fetches its binary only once it is first run, so
    # the system's own /bin/sh stands in for it here: Electron's release
    # binaries ask for the same program interpreter.
    check_loadable "$NAPI_ADDON" /bin/sh
  fi
}

# The Electron binary the development app runs: the electron package the
# desktop package depends on, resolved through pnpm's symlink, and dist/electron
# under it.
dev_electron_binary() {
  if [ -n "${COFFRET_ELECTRON_BINARY:-}" ]; then
    echo "$COFFRET_ELECTRON_BINARY"
    return
  fi
  local package
  package="$(readlink -f "$APP_DIR/node_modules/electron")" ||
    fail "cannot resolve $APP_DIR/node_modules/electron; run \`pnpm install\` in frontend/ first"
  echo "$package/dist/electron"
}

# Whether $1, the helper next to the Electron binary, is setuid and belongs to
# the user ID a setuid helper must belong to (root, unless the test says
# otherwise). `find -user -perm` rather than `stat`, whose flags differ between
# GNU and BSD.
is_setuid_helper() {
  local helper="$1" owner="${COFFRET_SANDBOX_HELPER_OWNER:-0}"
  [ -f "$helper" ] || return 1
  [ -n "$(find "$helper" -maxdepth 0 -user "$owner" -perm -4000 2>/dev/null)" ]
}

# The AppArmor glob $1 as an extended regular expression matching a whole path:
# `**` any characters, `*` any characters within one path component, `?` one
# character within it, `{a,b}` either alternative, `[...]` a character class, `\x`
# the character x. A variable (`@{...}`) cannot be read without the tunables,
# so a glob holding one prints nothing and fails.
apparmor_glob_regex() {
  local glob="$1" regex="" c i=0 depth=0 n
  case "$glob" in *'@{'*) return 1 ;; esac
  n="${#glob}"
  while [ "$i" -lt "$n" ]; do
    c="${glob:i:1}"
    case "$c" in
      '*')
        if [ "${glob:i+1:1}" = '*' ]; then
          regex+='.*'
          i=$((i + 1))
        else
          regex+='[^/]*'
        fi
        ;;
      '?') regex+='[^/]' ;;
      '{')
        regex+='('
        depth=$((depth + 1))
        ;;
      '}')
        [ "$depth" -gt 0 ] || return 1
        regex+=')'
        depth=$((depth - 1))
        ;;
      ',')
        if [ "$depth" -gt 0 ]; then regex+='|'; else regex+=','; fi
        ;;
      '[')
        local class="${glob:i}"
        class="${class%%]*}"
        [ "${#class}" -lt $((n - i)) ] || return 1
        regex+="$class]"
        i=$((i + ${#class}))
        ;;
      \\)
        i=$((i + 1))
        c="${glob:i:1}"
        case "$c" in
          [[:alnum:]/]) regex+="$c" ;;
          *) regex+="\\$c" ;;
        esac
        ;;
      [.+\(\)\|^\$]) regex+="\\$c" ;;
      *) regex+="$c" ;;
    esac
    i=$((i + 1))
  done
  [ "$depth" -eq 0 ] || return 1
  echo "^$regex\$"
}

# The attachments of the profiles in the files directly under $1, one per line:
# the path of `profile <name> <path> ... {`, the name of `profile /path ... {`,
# and the head of `/path ... {`. Read from the files' text, so it needs no root
# and says nothing of whether a profile is loaded; a rule never ends with `{`,
# so the lines that open a block are the ones looked at.
apparmor_attachments() {
  local dir="$1" file line rest token
  local quoted='^"([^"]*)"[[:space:]]*(.*)$' bare='^([^[:space:]]+)[[:space:]]*(.*)$'
  local files=()
  for file in "$dir"/*; do
    [ -f "$file" ] && files+=("$file")
  done
  [ "${#files[@]}" -gt 0 ] || return 0
  grep -hsE '^[[:space:]]*(profile[[:space:]]|"?/).*\{[[:space:]]*$' "${files[@]}" |
    while IFS= read -r line; do
      line="${line#"${line%%[![:space:]]*}"}"
      if [[ "$line" =~ ^profile[[:space:]]+(.*)$ ]]; then
        rest="${BASH_REMATCH[1]}"
        # The name, then the attachment if one follows it.
        if [[ "$rest" =~ $quoted ]] || [[ "$rest" =~ $bare ]]; then
          token="${BASH_REMATCH[1]}"
          rest="${BASH_REMATCH[2]}"
          if [[ "$rest" =~ $quoted ]] || [[ "$rest" =~ $bare ]]; then
            case "${BASH_REMATCH[1]}" in
              /*)
                echo "${BASH_REMATCH[1]}"
                continue
                ;;
            esac
          fi
          case "$token" in /*) echo "$token" ;; esac
        fi
      elif [[ "$line" =~ $quoted ]] || [[ "$line" =~ $bare ]]; then
        echo "${BASH_REMATCH[1]}"
      fi
    done
}

# Whether a profile under $1 attaches to the binary $2.
apparmor_attaches() {
  local dir="$1" binary="$2" attachment regex
  while IFS= read -r attachment; do
    regex="$(apparmor_glob_regex "$attachment")" || continue
    [[ "$binary" =~ $regex ]] && return 0
  done < <(apparmor_attachments "$dir")
  return 1
}

# Refuses to go on where Chromium's sandbox could not start in the development
# app: where unprivileged user namespaces are restricted to what an AppArmor
# profile allows, the checkout's chrome-sandbox is not setuid root, and no
# profile attaches to the checkout's Electron binary. The refusal prints the
# profile that lets the binary create user namespaces, for this checkout, and
# the commands that install and load it, for the developer to run.
check_dev_sandbox() {
  local restrict="${COFFRET_USERNS_RESTRICT_FILE:-/proc/sys/kernel/apparmor_restrict_unprivileged_userns}"
  local profiles="${COFFRET_APPARMOR_DIR:-/etc/apparmor.d}"
  local electron attachment checkout name file
  [ -f "$restrict" ] || return 0
  [ "$(cat "$restrict")" = 1 ] || return 0
  electron="$(dev_electron_binary)"
  is_setuid_helper "$(dirname "$electron")/chrome-sandbox" && return 0
  apparmor_attaches "$profiles" "$electron" && return 0

  # Any version of Electron, so the profile outlives an upgrade.
  attachment="$electron"
  local versioned='^(.*/)electron@[^/]*(/.*)$'
  if [[ "$electron" =~ $versioned ]]; then
    attachment="${BASH_REMATCH[1]}electron@*${BASH_REMATCH[2]}"
  fi
  case "$attachment" in *[[:space:]]*) attachment="\"$attachment\"" ;; esac
  checkout="${electron%%/frontend/node_modules/*}"
  [ "$checkout" != "$electron" ] || checkout="$ROOT"
  # A file of its own only where another checkout's already takes the name.
  name="coffret-desktop-dev"
  if [ -e "$profiles/$name" ]; then
    name="coffret-desktop-dev-$(basename "$checkout" | tr -c 'A-Za-z0-9._\n-' '-')"
    [ ! -e "$profiles/$name" ] ||
      name="coffret-desktop-dev-$(cksum <<<"$checkout" | cut -d' ' -f1)"
  fi
  file="$profiles/$name"
  cat >&2 <<MESSAGE
error: the development app cannot start Chromium's sandbox: this system lets a program create user namespaces only where an AppArmor profile allows it ($restrict is 1), and no profile under $profiles/ allows $electron.

An AppArmor profile like the installed app's, naming this checkout's Electron, lets it. Install and load it with:

sudo tee $file >/dev/null <<'PROFILE'
abi <abi/4.0>,
include <tunables/global>

profile $name $attachment flags=(unconfined) {
  userns,
}
PROFILE
sudo apparmor_parser -r $file

It confines nothing, and allows the binary to create user namespaces alone. It names any version of Electron, so it outlives an upgrade; another checkout or worktree needs a profile of its own, naming its path.

Then run \`make desktop-dev\` again. Should Chromium still abort, asking for chrome-sandbox to be setuid root, the profile is not loaded: see what apparmor_parser said. docs/guides/environments.md, "The development app's sandbox on Linux", says more.
MESSAGE
  exit 1
}

# The app from the checkout, in the foreground until it quits. The Electron
# package fetches its binary the first time it is run, so the first run needs
# the network.
dev() {
  [ -n "${COFFRET_STATE_DIR:-}" ] ||
    fail "COFFRET_STATE_DIR is not set; run this through make desktop-dev, which sets it to the development state directory"
  require_frontend_dependencies
  [ -f "$NAPI_ADDON" ] || fail "$NAPI_ADDON is not built; run make desktop-dev-build"
  [ -f "$APP_DIR/dist/main.js" ] || fail "the app's code is not built; run make desktop-dev-build"
  [ "$(uname -s)" != Linux ] || check_dev_sandbox
  echo "Starting $DEV_IDENTIFIER over the Libraries under $COFFRET_STATE_DIR"
  # Run from the repository root, so that a relative COFFRET_STATE_DIR or
  # COFFRET_LOG_DIR means a directory under it.
  exec "$APP_DIR/node_modules/.bin/electron" "$APP_DIR"
}

[ $# -eq 1 ] || usage
case "$1" in
  build) build_app ;;
  install) install_app ;;
  install-notice) install_notice ;;
  dev-build) dev_build ;;
  dev) dev ;;
  dev-sandbox-check) check_dev_sandbox ;;
  place-addon) place_addon ;;
  *) usage ;;
esac
