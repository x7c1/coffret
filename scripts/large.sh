#!/usr/bin/env bash
#
# A Library of about a hundred thousand files, or of about a million, and the
# measurements a filter for the explorer would rest on, taken against it; and
# what a change to such a Library transfers to Storage.
#
#   scripts/large.sh seed <minio-port>
#   scripts/large.sh measure <port> <web-port> <minio-port>
#   scripts/large.sh transfer <minio-port>
#   scripts/large.sh down
#   scripts/large.sh reset
#
# Two variables choose which Library and which measurements:
#
#   LARGE_FILES    100000 (the default), 1000000 or 150000: the Library.
#                  100000 and 1000000 are books frozen into Packs; 150000 is
#                  small photos synced, a Container each, for the commit's
#                  Keyring transfer to be measured against a Library of that
#                  many Containers. Each is a Library of its own, in a
#                  directory of its own (.tmp/large/, .tmp/large-million/ and
#                  .tmp/large-containers/), with a MinIO container of its own,
#                  so they never mix and any can be kept while another is made
#                  or removed. Every command works on the one LARGE_FILES
#                  names.
#   LARGE_MEASURE  all (the default) or filter: `filter` takes the
#                  measurements of the filter alone (1 to 3 below) and leaves
#                  out the browser's (4 and 5), so it runs where no browser
#                  does.
#
# `seed` creates the Library the way `make local` creates its own — MinIO in a
# container, a device state under .tmp/, a fixed Passphrase — and fills it
# with the `large` scenario of `coffret-fixtures`
# (backend/crates/apps/coffret-fixtures/src/large.rs), or its `large-million`
# one: about a hundred thousand, or a million, tiny pages in books and series,
# every one frozen into Packs and committed, so that the Index and the listing
# are what a device holds. The freezes run one series, author, magazine year
# or archive collection at a time (the loose scans in one), in an order
# mixing the parts, and each commits at its own moment, which is what spreads
# the Library's deposit times. With LARGE_FILES=150000 it fills it with the
# `large-containers` scenario instead
# (backend/crates/apps/coffret-fixtures/src/synced.rs): a hundred and fifty
# thousand tiny photos, a top-level folder a year, each year mapped and synced
# in its own run, so that every photo is a Container of its own. Where the
# Library is seeded already, `seed` says so and does nothing.
#
# `measure` takes the measurements and prints them as one report:
#
#   1. the full-scan match and the n most recent books, timed by
#      `coffret-measure` over the Index file read-only, before anything serves
#      the Library;
#   2. the same names and n most recent books, and the two together, over the
#      paths read and normalized once and held in memory — the time to hold
#      them, once, and of each query over what is held — also by
#      `coffret-measure`, which checks each answer against the full scan's;
#   3. the filter the explorer asks for (`GET /api/filter`), by a name, by the
#      n most recent books and by both, through the development host with a
#      browser token of its own, timed by curl to the answer's last byte;
#   4. the folder listing the explorer uses (`GET /api/list`), at the root and
#      at the folder with the most rows, asked from the explorer's own tab;
#   5. the tree's `↓` with about 5,000 and then about 20,000 rows open, from
#      the key press to the frame that paints the new focus, in Playwright's
#      Chromium, headless.
#
# For 3 to 5 it starts MinIO, the server, the explorer's build and the
# development host, as `make local` does (by scripts/dev.sh), and stops all of
# them again when it is done, however it ends. The report is also left in
# report.txt in the Library's directory.
#
# `transfer` adds one book to the Library and measures what that change
# transfers: what the commit wrote, the Keyring among it; what the checkpoint
# that follows wrote; and how long a new device takes to join and catch up —
# each beside the total it is to be compared with. scripts/lib/large-transfer.sh
# is where it is, and says how.
#
# `down` stops whatever an interrupted `seed`, `measure` or `transfer` left
# running and
# keeps the Library, and `reset` is `down`, then the Library's directory
# removed.
#
# Everything lives under .tmp/large/ (or .tmp/large-million/), apart from
# `make local`'s .tmp/local/:
#
#   minio/        MinIO's data, bind-mounted into the container
#   state/        the device's state directory: the Library's catalog, its keys
#   library/      the folders the Library is mapped to, one per top-level part
#   logs/         the binaries' logs, and seed.log, what the seed's commands said
#   run/          the pid files and the output of the server, build and host
#   minio-port    the port MinIO was published on when the Library was created,
#                 which its settings name as the endpoint
#   freeze-units  the folders the seed freezes, one per line, in order
#                 (sync-units, the top-level folders it syncs, for 150000)
#   seeded        there once the seed has finished; it holds how many seconds
#                 the seed took
#   largest-folder  the folder with the most rows, as `coffret-measure` found
#                 it, where `measure` times the listing besides the root
#   playwright/   Playwright's own traces and failure shots from `measure`
#   filter-answer.json  the last answer of `GET /api/filter` `measure` read
#   report.txt    the last report `measure` printed
#   transfer/     what `transfer` keeps: the listings of the bucket it took
#                 and the last report it printed, transfer/report.txt
#
# The Passphrase is fixed and in the clear, for the reason scripts/local.sh
# gives for its own: the Library holds nothing but generated pictures, in a
# container bound to the loopback address, under a directory `reset` throws
# away.

set -euo pipefail

# Physical, as in scripts/local.sh: scripts/dev.sh recognises its processes by
# this path.
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
readonly ROOT

# shellcheck source=scripts/lib/minio.sh
source "$ROOT/scripts/lib/minio.sh"

usage() {
  echo "usage: scripts/large.sh seed <minio-port>
       scripts/large.sh measure <port> <web-port> <minio-port>
       scripts/large.sh transfer <minio-port>
       scripts/large.sh down | scripts/large.sh reset" >&2
  exit 2
}

fail() {
  echo "error: $*" >&2
  exit 1
}

[ $# -ge 1 ] || usage
readonly COMMAND="$1"
PORT=""
WEB_PORT=""
MINIO_PORT=""
case "$COMMAND" in
  seed | transfer)
    [ $# -eq 2 ] || usage
    MINIO_PORT="$2"
    ;;
  measure)
    [ $# -eq 4 ] || usage
    PORT="$2"
    WEB_PORT="$3"
    MINIO_PORT="$4"
    ;;
  down | reset)
    [ $# -eq 1 ] || usage
    ;;
  *)
    usage
    ;;
esac
readonly PORT WEB_PORT MINIO_PORT

# Which Library: its directory, the scenario that fills it and how the seed
# carries it in (`freeze` or `sync`), its container, and what to add to a
# `make` command to name it again.
FILES="${LARGE_FILES:-100000}"
case "$FILES" in
  100000)
    WORK="$ROOT/.tmp/large"
    SCENARIO="large"
    CARRY="freeze"
    DEFAULT_CONTAINER="coffret-minio-large"
    SIZE="a hundred thousand files"
    NAMED=""
    ;;
  1000000)
    WORK="$ROOT/.tmp/large-million"
    SCENARIO="large-million"
    CARRY="freeze"
    DEFAULT_CONTAINER="coffret-minio-large-million"
    SIZE="a million files"
    NAMED=" LARGE_FILES=1000000"
    ;;
  150000)
    WORK="$ROOT/.tmp/large-containers"
    SCENARIO="large-containers"
    CARRY="sync"
    DEFAULT_CONTAINER="coffret-minio-large-containers"
    SIZE="a hundred and fifty thousand files, a Container each"
    NAMED=" LARGE_FILES=150000"
    ;;
  *)
    fail "LARGE_FILES is $FILES; it is 100000 (the default), 1000000 or 150000, the three
Libraries the fixture generator lays out."
    ;;
esac
readonly FILES WORK SCENARIO CARRY SIZE NAMED

MEASURING="${LARGE_MEASURE:-all}"
case "$MEASURING" in
  all | filter) ;;
  *)
    fail "LARGE_MEASURE is $MEASURING; it is all (the default) or filter, the filter's
measurements alone, with no browser."
    ;;
esac
readonly MEASURING

readonly DATA="$WORK/minio"
readonly STATE="$WORK/state"
readonly FOLDERS="$WORK/library"
readonly LOG_DIR="$WORK/logs"
readonly RUN_DIR="$WORK/run"
readonly SEEDED="$WORK/seeded"
readonly SEED_LOG="$LOG_DIR/seed.log"
readonly SEEDED_PORT="$WORK/minio-port"
readonly UNITS="$WORK/$CARRY-units"
readonly REPORT="$WORK/report.txt"
readonly FILTER_ANSWER="$WORK/filter-answer.json"
readonly LARGEST="$WORK/largest-folder"
readonly TARGET="$ROOT/backend/target/release"
readonly COFFRET="$TARGET/coffret"
readonly FIXTURES="$TARGET/coffret-fixtures"
readonly MEASURE="$TARGET/coffret-measure"

CONTAINER="${COFFRET_LARGE_MINIO_CONTAINER:-$DEFAULT_CONTAINER}"
readonly CONTAINER

readonly LIBRARY="large"
readonly ACCESS_KEY="coffret-large"
readonly SECRET_KEY="coffret-large-secret"
readonly BUCKET="coffret-large"
readonly PASSPHRASE="a coffret Library of generated files"
readonly STARTUP_TIMEOUT_SECONDS=60

# The names measured: one in a great many Entries' paths (every comic's
# volume folder), one in a few (the one series whose name is written in
# full-width letters, typed here in half-width ones), and one in none. And the
# counts of most recent books.
readonly NAMES=("vol" "star lantern" "no such title")
readonly RECENTS=(5 50)

# How many times each `GET /api/filter` is asked.
readonly FILTER_RUNS=7

# The rows the tree is opened to before `↓` is timed, and how many presses
# each count is timed over.
readonly ROWS="${COFFRET_LARGE_ROWS:-5000,20000}"
readonly PRESSES="${COFFRET_LARGE_PRESSES:-15}"

export COFFRET_STATE_DIR="$STATE"
export COFFRET_LOG_DIR="$LOG_DIR"
export AWS_ACCESS_KEY_ID="$ACCESS_KEY"
export AWS_SECRET_ACCESS_KEY="$SECRET_KEY"
export AWS_REGION="us-east-1"

readonly DEV_OPTIONS=(--run-dir "$RUN_DIR" --down "make large-down$NAMED")

container_state() {
  docker inspect --format '{{.State.Status}}' "$CONTAINER" 2>/dev/null || true
}

# Whether the container by that name keeps its data in this checkout's
# directory, rather than another checkout's.
container_is_ours() {
  local mounted
  mounted="$(docker inspect --format \
    '{{range .Mounts}}{{if eq .Destination "'"$MINIO_DATA_IN_CONTAINER"'"}}{{.Source}}{{end}}{{end}}' \
    "$CONTAINER" 2>/dev/null || true)"
  [ "$mounted" = "$DATA" ]
}

# Any arguments go to `docker run` ahead of the image, as minio_run takes
# them.
start_minio() {
  if [ -n "$(container_state)" ]; then
    container_is_ours ||
      fail "a container named $CONTAINER is there, and it keeps its data somewhere other than
$DATA — most likely another checkout's. Stop it from there, or set
COFFRET_LARGE_MINIO_CONTAINER to another name."
    # Left by a run that was cut short: what it held is all in $DATA.
    docker rm --force "$CONTAINER" >/dev/null
  fi
  mkdir -p "$DATA"
  echo "Starting MinIO in $CONTAINER on port $MINIO_PORT, over $DATA."
  minio_run "$CONTAINER" "$MINIO_PORT" "$ACCESS_KEY" "$SECRET_KEY" \
    --user "$(id -u):$(id -g)" \
    --env "HOME=/tmp" \
    --volume "$DATA:$MINIO_DATA_IN_CONTAINER" \
    "$@" ||
    fail "MinIO could not be started, and the line above is docker's own account of why."
  minio_await "$CONTAINER" "$MINIO_PORT" "$STARTUP_TIMEOUT_SECONDS" ||
    fail "MinIO did not become healthy within ${STARTUP_TIMEOUT_SECONDS}s, and its own output is above."
}

stop_minio() {
  command -v docker >/dev/null 2>&1 || return 0
  [ -n "$(container_state)" ] || return 0
  if ! container_is_ours; then
    echo "Left $CONTAINER alone: it keeps its data somewhere other than $DATA."
    return 0
  fi
  docker rm --force "$CONTAINER" >/dev/null
  echo "Stopped MinIO ($CONTAINER); its data is kept in $DATA."
}

down() {
  "$ROOT/scripts/dev.sh" down "$LIBRARY" "${DEV_OPTIONS[@]}"
  stop_minio
}

need() {
  local tool
  for tool in "$@"; do
    command -v "$tool" >/dev/null 2>&1 ||
      fail "$tool is needed and was not found on PATH."
  done
  docker info >/dev/null 2>&1 ||
    fail "docker is on PATH but does not answer; start Docker first."
}

# The command line, for the seed: the Passphrase on its standard input, and
# what it says kept in the seed's log.
run_cli() {
  printf '%s\n' "$PASSPHRASE" |
    "$COFFRET" --json "$@" >>"$SEED_LOG" 2>&1 ||
    fail "\`coffret $1\` failed while seeding. It said:
$(tail -n 15 "$SEED_LOG")
The rest is in $SEED_LOG; the next \`make large-seed$NAMED\` starts the seed again."
}

seed() {
  local started dir unit units=0 total
  need docker curl cargo
  if [ -e "$SEEDED" ]; then
    echo "The large Library under $WORK is seeded already ($(cat "$SEEDED")s, when it was)."
    echo "\`make large-measure$NAMED\` and \`make large-transfer$NAMED\` measure it; \`make large-reset$NAMED\` removes it."
    return 0
  fi
  if [ -e "$WORK" ]; then
    echo "The Library under $WORK was never finished seeding; starting it again."
    down >/dev/null
    rm -rf "$WORK"
  fi
  mkdir -p "$WORK" "$LOG_DIR" "$STATE" "$FOLDERS"
  trap stop_minio EXIT

  echo "--- building the command line and the fixture generator ---"
  (cd "$ROOT/backend" && cargo build --release -p coffret-cli -p coffret-fixtures)

  # Timed from here, so that what the seed is said to take is the seed's own,
  # and not however much of the build was left to do.
  started="$(date +%s)"

  start_minio
  minio_create_bucket "$CONTAINER" "$ACCESS_KEY" "$SECRET_KEY" "$BUCKET" ||
    fail "the bucket $BUCKET could not be made in MinIO, and the line above is the AWS CLI's own account of why."

  echo "Creating the Library \"$LIBRARY\"."
  run_cli init \
    --name "$LIBRARY" \
    --s3 \
    --bucket "$BUCKET" \
    --endpoint "http://127.0.0.1:$MINIO_PORT" \
    --path-style \
    --passphrase-stdin
  printf '%s\n' "$MINIO_PORT" >"$SEEDED_PORT"

  echo "Generating what goes in it: $SIZE."
  "$FIXTURES" --scenario "$SCENARIO" --out "$FOLDERS" >"$UNITS"

  total="$(grep -c . "$UNITS")"
  case "$CARRY" in
    freeze)
      for dir in "$FOLDERS"/*/; do
        dir="${dir%/}"
        run_cli map --library "$LIBRARY" --prefix "$(basename "$dir")" "$dir"
      done
      while IFS= read -r unit <&3; do
        [ -n "$unit" ] || continue
        run_cli freeze --library "$LIBRARY" --under "$unit" --passphrase-stdin
        units=$((units + 1))
        printf '\rFroze %d of %d folders into Packs (%ds so far).' \
          "$units" "$total" "$(($(date +%s) - started))"
      done 3<"$UNITS"
      ;;
    sync)
      # A top-level folder mapped and synced at a time: each sync carries in
      # every mapped folder, so the ones before have nothing left to carry.
      while IFS= read -r unit <&3; do
        [ -n "$unit" ] || continue
        run_cli map --library "$LIBRARY" --prefix "$unit" "$FOLDERS/$unit"
        run_cli sync --library "$LIBRARY" --passphrase-stdin
        units=$((units + 1))
        printf '\rSynced %d of %d folders, a Container a file (%ds so far).' \
          "$units" "$total" "$(($(date +%s) - started))"
      done 3<"$UNITS"
      ;;
  esac
  echo

  echo "$(($(date +%s) - started))" >"$SEEDED"
  echo "Seeded in $(cat "$SEEDED")s, not counting the build; $(du -sh "$WORK" | cut -f1) under $WORK."
}

# The launch file the development host writes for the Library, which a tab
# opens to hold a session.
launch_dir() {
  local found
  found="$(find "$STATE/libraries" -mindepth 2 -maxdepth 2 -type d -name explorer-launch | head -n 1)"
  [ -n "$found" ] || fail "no explorer-launch directory under $STATE/libraries."
  echo "$found"
}

# A browser token for the development host, taken into TOKEN the way the
# explorer's page takes one: the one-time ticket in the launch file exchanged
# at `/auth/launch`. LAUNCHED is the ticket spent, which the host replaces.
TOKEN=""
LAUNCHED=""
take_browser_token() {
  local file="$1/explorer.html" ticket answer deadline
  deadline=$(($(date +%s) + 30))
  for (( ; ; )); do
    ticket="$(sed -n 's/.*#launch=\([A-Za-z0-9_-]*\).*/\1/p' "$file" 2>/dev/null | head -n 1)"
    if [ -n "$ticket" ] && answer="$(curl -sSf -X POST \
      -H "Authorization: Launch $ticket" \
      -H "Content-Type: application/json" \
      -H "Origin: http://127.0.0.1:$WEB_PORT" \
      -H "Sec-Fetch-Site: same-origin" \
      --data '{}' "http://127.0.0.1:$WEB_PORT/auth/launch" 2>/dev/null)"; then
      TOKEN="$(jq -r '.token // empty' <<<"$answer")"
      [ -n "$TOKEN" ] || fail "the host exchanged the launch ticket and answered no token: $answer"
      LAUNCHED="$ticket"
      return 0
    fi
    [ "$(date +%s)" -lt "$deadline" ] ||
      fail "no launch ticket in $file could be exchanged for a browser token within 30s.
What the host said is in $RUN_DIR."
    sleep 0.5
  done
}

# Waits for the host to write a launch file with a ticket other than the one
# spent, so the explorer's tab that opens it next is not handed a spent one.
await_fresh_launch() {
  local file="$1/explorer.html" ticket deadline
  deadline=$(($(date +%s) + 30))
  for (( ; ; )); do
    ticket="$(sed -n 's/.*#launch=\([A-Za-z0-9_-]*\).*/\1/p' "$file" 2>/dev/null | head -n 1)"
    [ -z "$ticket" ] || [ "$ticket" = "$LAUNCHED" ] || return 0
    [ "$(date +%s)" -lt "$deadline" ] ||
      fail "the host wrote no fresh launch file in $1 within 30s of its ticket being spent."
    sleep 0.2
  done
}

# Asks `GET /api/filter` FILTER_RUNS times with the parameters given, as curl
# --data-urlencode arguments, and reports the median and the worst of the
# times to the answer's last byte, with what the last answer held.
time_filter() {
  local what="$1" run answer code
  local millis=()
  shift
  for ((run = 0; run < FILTER_RUNS; run++)); do
    answer="$(curl -sS -G -o "$FILTER_ANSWER" -w '%{http_code} %{time_total}' "$@" \
      -H "Authorization: Bearer $TOKEN" \
      -H "Origin: http://127.0.0.1:$WEB_PORT" \
      -H "Sec-Fetch-Site: same-origin" \
      "http://127.0.0.1:$WEB_PORT/api/filter")" ||
      fail "GET /api/filter for $what could not be asked; curl's own account of why is above."
    code="${answer%% *}"
    [ "$code" = 200 ] ||
      fail "GET /api/filter for $what answered $code: $(head -c 500 "$FILTER_ANSWER")"
    millis+=("${answer#* }")
  done
  printf '%s\n' "${millis[@]}" | LC_ALL=C sort -g | LC_ALL=C awk \
    -v what="$what" \
    -v rows="$(jq '.rows | length' "$FILTER_ANSWER")" \
    -v total="$(jq .total "$FILTER_ANSWER")" '
      { ms[NR] = $1 * 1000 }
      END {
        median = NR % 2 ? ms[(NR + 1) / 2] : (ms[NR / 2] + ms[NR / 2 + 1]) / 2
        printf "   %-40s median %9.1f ms   worst %9.1f ms  (%d rows of %d)\n", what, median, ms[NR], rows, total
      }'
}

# The third measurement: the server's filter, asked as the explorer asks it.
measure_filter() {
  local name n
  echo
  echo "3. The filter the explorer asks for (GET /api/filter through the host, to the answer's last byte by curl, $FILTER_RUNS runs each)"
  for name in "${NAMES[@]}"; do
    time_filter "match \"$name\"" --data-urlencode "name=$name"
  done
  for n in "${RECENTS[@]}"; do
    time_filter "the $n most recent books" --data-urlencode "recent=$n"
  done
  for name in "${NAMES[@]}"; do
    for n in "${RECENTS[@]}"; do
      time_filter "\"$name\" in the $n most recent" \
        --data-urlencode "name=$name" --data-urlencode "recent=$n"
    done
  done
}

measure() {
  local index seeded_port name n launch
  local queries=()
  # node and pnpm for the explorer's build the host serves, which the filter's
  # measurements need too: the host is what they are asked through.
  need docker curl cargo node pnpm jq
  [ -e "$SEEDED" ] || fail "there is no seeded Library under $WORK; \`make large-seed$NAMED\` makes one."
  seeded_port="$(cat "$SEEDED_PORT")"
  [ "$seeded_port" = "$MINIO_PORT" ] ||
    fail "the Library under $WORK was created against MinIO on port $seeded_port, and its settings
name that port. Pass LARGE_MINIO_PORT=$seeded_port."

  # The server and the host are built by scripts/dev.sh as it starts them, each
  # on its own, as `make local` builds them: built here together, they would
  # be built a second time there with the features of each alone.
  echo "--- building the harness ---"
  (cd "$ROOT/backend" && cargo build --release -p coffret-measure)
  if [ "$MEASURING" = all ] && [ -z "${COFFRET_CHROMIUM:-}" ]; then
    (cd "$ROOT/frontend" && pnpm --filter @coffret/e2e exec playwright install chromium)
  fi

  index="$(find "$STATE/libraries" -mindepth 2 -maxdepth 2 -name index.sqlite | head -n 1)"
  [ -n "$index" ] || fail "no Index under $STATE/libraries."

  for name in "${NAMES[@]}"; do
    queries+=(--query "$name")
  done
  for n in "${RECENTS[@]}"; do
    queries+=(--recent "$n")
  done

  trap down EXIT
  {
    echo "=== the explorer against a Library of $SIZE ==="
    echo
    echo "Machine: $(uname -sm), $(nproc 2>/dev/null || sysctl -n hw.ncpu) CPUs"
    echo "Seeded in $(cat "$SEEDED")s, not counting the build; $(du -sh "$WORK" | cut -f1) under $WORK."
    if [ "$MEASURING" = filter ]; then
      echo "The filter's measurements alone (LARGE_MEASURE=filter): no listing, no tree."
    fi
    echo
  } >"$REPORT"

  echo
  echo "--- 1 and 2. the full-scan match and the filter over paths held in memory, over the Index alone ---"
  "$MEASURE" --index "$index" "${queries[@]}" \
    --largest-folder-out "$LARGEST" | tee -a "$REPORT"

  echo
  echo "--- 3. the filter the explorer asks for, through the server ---"
  start_minio
  "$ROOT/scripts/dev.sh" up "$LIBRARY" "$PORT" "$WEB_PORT" "${DEV_OPTIONS[@]}" --passphrase-stdin \
    <<<"$PASSPHRASE"
  launch="$(launch_dir)"
  take_browser_token "$launch"
  measure_filter | tee -a "$REPORT"

  if [ "$MEASURING" = all ]; then
    echo
    echo "--- 4 and 5. the listing and the tree, in the explorer ---"
    await_fresh_launch "$launch"
    (
      cd "$ROOT/frontend"
      COFFRET_LARGE_WEB_URL="http://127.0.0.1:$WEB_PORT/" \
        COFFRET_LARGE_LAUNCH_DIR="$launch" \
        COFFRET_LARGE_FOLDER="$(cat "$LARGEST")" \
        COFFRET_LARGE_ROWS="$ROWS" \
        COFFRET_LARGE_PRESSES="$PRESSES" \
        COFFRET_LARGE_REPORT="$REPORT" \
        COFFRET_LARGE_ARTIFACTS="$WORK/playwright" \
        pnpm --filter @coffret/e2e exec playwright test --config scale/playwright.config.ts
    )
  fi

  echo
  echo "--- the report, also in $REPORT ---"
  cat "$REPORT"
}

reset() {
  down
  rm -rf "$WORK"
  echo "Removed $WORK; the next \`make large-seed$NAMED\` seeds a fresh Library."
}

# shellcheck source=scripts/lib/large-transfer.sh
source "$ROOT/scripts/lib/large-transfer.sh"

case "$COMMAND" in
  seed) seed ;;
  measure) measure ;;
  transfer) transfer ;;
  down) down ;;
  reset) reset ;;
esac
