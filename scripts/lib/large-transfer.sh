# shellcheck shell=bash
#
# What a change to a large Library transfers to Storage: `scripts/large.sh
# transfer`, which is `make large-transfer`. Sourced, not run, by
# scripts/large.sh, whose variables (the Library's directory, its MinIO, its
# Passphrase, the binaries) and functions (fail, need, start_minio,
# stop_minio) it uses; kept apart so that neither file grows past what one
# file should hold.
#
# A commit is meant to write its own batch and the Keyring segment the batch
# adds, and a checkpoint the Snapshot pieces whose ranges changed and a
# manifest: neither is to cost the whole Library's Index or key table. This
# measures what they write against a seeded large Library, in three steps,
# each beside the total it is to be compared with:
#
#   1. one book added: a few tiny pages generated into a new folder under
#      Added/ (mapped as the top-level folder `Added`) and frozen, which is one
#      commit. What that commit wrote, the Keyring replicas among it, beside
#      the Library's whole live Keyring;
#   2. the checkpoint that follows: what `coffret prune` writes before it
#      trashes the Journal it covers, the manifest and the pieces among it,
#      beside the Library's whole current Snapshot (its manifest and every
#      piece the manifest lists);
#   3. a new device joining: `coffret join` from the Recovery Code into a
#      state directory of its own, which restores the Snapshot the head rests
#      on and replays nothing past it, timed, with the bytes MinIO sent it, and
#      its catalog checked against the seeding device's, Entry for Entry.
#
# The Library is pruned first, so that the head is checkpointed and nothing
# the seed left behind is taken for part of the change. Bytes written are
# counted from Storage itself: the bucket is listed (every key, its size and
# its ETag) before and after each step, and what is new or written over is
# tallied by what its name says it is (`coffret-transfer`,
# backend/crates/apps/coffret-transfer/). The bytes a join reads are MinIO's
# own count of what it sent, from its metrics, which MinIO is started to
# answer without a token.
#
# A checkpoint is written after a commit only once the Journal past the newest
# one has grown past the checkpoint policy's threshold, so one book added does
# not write one by itself; `prune` is the operation that writes the
# checkpoint of the head on demand. Its time is the whole prune's, the trash
# moves after the checkpoint included, which the report counts beside it.
#
# It changes the Library, as using it would: every run prunes it and adds a
# book, `Added/Book <UTC time>`, and leaves both. What it keeps is under
# transfer/ in the Library's directory: the listings it took, what the
# command line answered and said, and the report, also printed.

readonly TRANSFER="$WORK/transfer"
readonly TRANSFER_REPORT="$TRANSFER/report.txt"
readonly TRANSFER_LOG="$TRANSFER/cli.log"
readonly JOINED_STATE="$TRANSFER/joined-state"
readonly TRANSFER_TOOL="$TARGET/coffret-transfer"

# The top-level folder books are added under, and how many pages one has.
readonly ADDED="Added"
readonly BOOK_PAGES=8

# Seconds since the epoch, to the microsecond where bash keeps the time so,
# and in whole seconds where it is older than that.
moment() {
  local now="${EPOCHREALTIME:-$(date +%s)}"
  printf '%s\n' "${now/,/.}"
}

# The seconds since a moment.
since() {
  LC_ALL=C awk -v from="$1" -v to="$(moment)" 'BEGIN { printf "%.2f", to - from }'
}

# The command line, with the Passphrase on its standard input: its answer in
# the file $1, and what it says kept in the run's log.
transfer_cli() {
  local answer="$1"
  shift
  printf '%s\n' "$PASSPHRASE" |
    "$COFFRET" --json "$@" >"$answer" 2>>"$TRANSFER_LOG" ||
    fail "\`coffret $1\` failed while measuring the transfer. It answered:
$(head -c 2000 "$answer")
and what it said is in $TRANSFER_LOG."
}

# Lists the bucket into the file $1.
list_bucket() {
  minio_list_objects "$CONTAINER" "$ACCESS_KEY" "$SECRET_KEY" "$BUCKET" >"$1" ||
    fail "the bucket $BUCKET could not be listed, and the line above is the AWS CLI's own account of why."
}

# How many bytes MinIO has sent in answer to S3 requests since it started.
bytes_sent() {
  minio_traffic "$MINIO_PORT" sent ||
    fail "MinIO on port $MINIO_PORT did not answer its metrics with the bytes it sent."
}

transfer() {
  local index created_port started seconds stamp book code prefix sent_before sent joined_index
  need docker curl cargo jq
  [ -e "$SEEDED" ] || fail "there is no seeded Library under $WORK; \`make large-seed$NAMED\` makes one."
  created_port="$(cat "$SEEDED_PORT")"
  [ "$created_port" = "$MINIO_PORT" ] ||
    fail "the Library under $WORK was created against MinIO on port $created_port, and its settings
name that port. Pass LARGE_MINIO_PORT=$created_port."

  echo "--- building the command line, the fixture generator and the harness ---"
  (cd "$ROOT/backend" && cargo build --release -p coffret-cli -p coffret-fixtures -p coffret-transfer)

  index="$(find "$STATE/libraries" -mindepth 2 -maxdepth 2 -name index.sqlite | head -n 1)"
  [ -n "$index" ] || fail "no Index under $STATE/libraries."
  prefix="$(jq -r '.provider.prefix // empty' "$(dirname "$index")/settings.json")"
  [ -n "$prefix" ] || fail "the Library's settings under $(dirname "$index") name no S3 prefix."

  rm -rf "$TRANSFER"
  mkdir -p "$TRANSFER"
  trap stop_minio EXIT
  start_minio --env "MINIO_PROMETHEUS_AUTH_TYPE=public"

  {
    echo "=== what a change transfers, in a Library of $SIZE ==="
    echo
    echo "Machine: $(uname -sm), $(nproc 2>/dev/null || sysctl -n hw.ncpu) CPUs"
    echo "Seeded in $(cat "$SEEDED")s, not counting the build; $(du -sh "$WORK" | cut -f1) under $WORK."
    echo
  } >"$TRANSFER_REPORT"

  echo
  echo "--- pruning first, so that the head is checkpointed ---"
  started="$(moment)"
  transfer_cli "$TRANSFER/prune-first.json" prune --library "$LIBRARY" --passphrase-stdin
  seconds="$(since "$started")"
  echo "Pruned first, in ${seconds}s, so that what follows is the change alone." |
    tee -a "$TRANSFER_REPORT"

  echo
  echo "--- 1. one book added ---"
  list_bucket "$TRANSFER/before-commit.txt"
  stamp="$(date -u +%Y%m%dT%H%M%SZ)"
  book="$ADDED/Book $stamp"
  mkdir -p "$FOLDERS/$ADDED"
  transfer_cli "$TRANSFER/map.json" map --library "$LIBRARY" --prefix "$ADDED" "$FOLDERS/$ADDED"
  "$FIXTURES" --out "$FOLDERS/$book" --photos 0 --pages "$BOOK_PAGES" --page-size 12x18 >/dev/null
  started="$(moment)"
  transfer_cli "$TRANSFER/freeze.json" freeze --library "$LIBRARY" --under "$book" --passphrase-stdin
  seconds="$(since "$started")"
  list_bucket "$TRANSFER/after-commit.txt"
  {
    echo
    echo "1. One book added: $BOOK_PAGES pages frozen into \"$book\" and committed, in ${seconds}s"
    "$TRANSFER_TOOL" commit \
      --before "$TRANSFER/before-commit.txt" \
      --after "$TRANSFER/after-commit.txt" \
      --index "$index"
  } | tee -a "$TRANSFER_REPORT"

  echo
  echo "--- 2. the checkpoint that follows ---"
  started="$(moment)"
  transfer_cli "$TRANSFER/prune.json" prune --library "$LIBRARY" --passphrase-stdin
  seconds="$(since "$started")"
  [ "$(jq -r '.answer.wrote_snapshot' "$TRANSFER/prune.json")" = true ] ||
    fail "the prune after the book was added found the head checkpointed already, so it wrote no
checkpoint to measure: $(head -c 2000 "$TRANSFER/prune.json")"
  list_bucket "$TRANSFER/after-checkpoint.txt"
  {
    echo
    echo "2. The checkpoint that follows, written by \`coffret prune\` before it trashes what the"
    echo "   checkpoint covers: ${seconds}s for the whole prune, its trash moves included"
    "$TRANSFER_TOOL" checkpoint \
      --before "$TRANSFER/after-commit.txt" \
      --after "$TRANSFER/after-checkpoint.txt" \
      --index "$index"
  } | tee -a "$TRANSFER_REPORT"

  echo
  echo "--- 3. a new device joining ---"
  transfer_cli "$TRANSFER/recovery-code.json" recovery-code --library "$LIBRARY" --passphrase-stdin
  code="$(jq -r '.answer.recovery_code // empty' "$TRANSFER/recovery-code.json")"
  [ -n "$code" ] || fail "the seeding device answered no Recovery Code."
  rm -f "$TRANSFER/recovery-code.json"
  rm -rf "$JOINED_STATE"
  sent_before="$(bytes_sent)"
  started="$(moment)"
  printf '%s\n%s\n' "$code" "$PASSPHRASE" |
    COFFRET_STATE_DIR="$JOINED_STATE" "$COFFRET" --json join \
      --s3 \
      --bucket "$BUCKET" \
      --prefix "$prefix" \
      --endpoint "http://127.0.0.1:$MINIO_PORT" \
      --path-style \
      --recovery-code-stdin \
      --passphrase-stdin >"$TRANSFER/join.json" 2>>"$TRANSFER_LOG" ||
    fail "\`coffret join\` failed. It answered:
$(head -c 2000 "$TRANSFER/join.json")
and what it said is in $TRANSFER_LOG."
  seconds="$(since "$started")"
  sent="$(bytes_sent)"
  sent=$((sent - sent_before))
  joined_index="$(find "$JOINED_STATE/libraries" -mindepth 2 -maxdepth 2 -name index.sqlite | head -n 1)"
  [ -n "$joined_index" ] || fail "the join left no Index under $JOINED_STATE/libraries."
  {
    echo
    echo "3. A new device joining from the Recovery Code and catching up from the checkpoint:"
    echo "   ${seconds}s for the whole \`coffret join\`"
    LC_ALL=C awk -v sent="$sent" 'BEGIN {
      printf "   %-44s%31d bytes (%.2f MiB)\n", "read from Storage (what MinIO sent)", sent, sent / 1048576
    }'
    "$TRANSFER_TOOL" same-catalog --index "$index" --joined "$joined_index"
  } | tee -a "$TRANSFER_REPORT"
  # Nothing of it is wanted once compared: it holds a Master Key of its own.
  rm -rf "$JOINED_STATE"

  echo
  echo "--- the report, also in $TRANSFER_REPORT ---"
  cat "$TRANSFER_REPORT"
}
