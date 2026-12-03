#!/usr/bin/env bash
#
# Show that dependency-exemptions.sh refuses what it exists to refuse.
#
# `make deny` and `make audit` pass on the repository as it stands, which says
# nothing about whether they would refuse anything, and they ask the network.
# So the script is run here against throwaway trees of its own, holding only
# backend/deny.toml or frontend/'s package.json, lockfile and workspace file,
# with stand-ins for cargo and pnpm handed over through the variables the
# script reads for this test, and today's date set through
# COFFRET_EXEMPTIONS_TODAY so that no case depends on the clock. The cargo
# stand-in exits with STUB_STATUS; the pnpm one answers `pnpm audit` with
# STUB_STATUS and `pnpm audit --json` with a report naming the ids in
# STUB_FOUND, and refuses to answer the latter where the workspace file it is
# run beside still holds the exemptions. Each case says which answer it
# expected when it does not get it.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
readonly CHECK="$ROOT/scripts/dependency-exemptions.sh"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0

readonly CARGO="$work/cargo"
cat >"$CARGO" <<'STUB'
#!/usr/bin/env bash
[ "$*" = "deny --locked check" ] || { echo "cargo stand-in: unexpected arguments: $*" >&2; exit 64; }
exit "${STUB_STATUS:-0}"
STUB
chmod +x "$CARGO"

readonly PNPM="$work/pnpm"
cat >"$PNPM" <<'STUB'
#!/usr/bin/env bash
case "$*" in
  audit) exit "${STUB_STATUS:-0}" ;;
  "audit --json")
    if grep -q 'ignoreGhsas' pnpm-workspace.yaml; then
      echo "pnpm stand-in: asked for the report with the exemptions still in place" >&2
      exit 64
    fi
    if [ "${STUB_FOUND:-}" = garbled ]; then
      echo "not a report"
      exit 1
    fi
    printf '{"advisories":{'
    n=0
    for id in ${STUB_FOUND:-}; do
      [ "$n" -eq 0 ] || printf ','
      n=$((n + 1))
      printf '"%s":{"github_advisory_id":"%s"}' "$n" "$id"
    done
    printf '},"metadata":{}}\n'
    [ "$n" -eq 0 ] || exit 1
    ;;
  *)
    echo "pnpm stand-in: unexpected arguments: $*" >&2
    exit 64
    ;;
esac
STUB
chmod +x "$PNPM"

# A tree whose backend/deny.toml ignores two advisories, each reviewed by the
# date $2 (a review-by line is written as given, so a case can break it).
deny_tree() {
  local dir="$work/$1"
  mkdir -p "$dir/backend"
  cat >"$dir/backend/deny.toml" <<EOF
[graph]
all-features = false

[advisories]
# The rule, which mentions review-by: YYYY-MM-DD without being one.
ignore = [
  # Why the first is here.
  # review-by: $2
  { id = "RUSTSEC-2026-0001", reason = "the first" },
  # Why the second is here, over
  # two lines.
  # review-by: $2
  "RUSTSEC-2026-0002",
]
unused-ignored-advisory = "deny"
yanked = "deny"

[bans]
deny = []
EOF
  printf '%s\n' "$dir"
}

# A tree whose frontend/pnpm-workspace.yaml exempts three advisories: one under
# a comment of its own, and two that share the comment above them. Each is
# reviewed by the date $2.
audit_tree() {
  local dir="$work/$1"
  mkdir -p "$dir/frontend"
  printf '{"name":"fixture","private":true}\n' >"$dir/frontend/package.json"
  printf "lockfileVersion: '9.0'\n" >"$dir/frontend/pnpm-lock.yaml"
  cat >"$dir/frontend/pnpm-workspace.yaml" <<EOF
packages:
  - 'packages/*/*'

# The rule, which mentions review-by: YYYY-MM-DD without being one.
auditConfig:
  ignoreGhsas:
    # Why the first is here.
    # review-by: $2
    - GHSA-aaaa-aaaa-aaaa
    # Why the other two are here.
    # review-by: $2
    - GHSA-bbbb-bbbb-bbbb
    - GHSA-cccc-cccc-cccc

# A comment after the list.
overrides:
  some-package: 1.0.0
EOF
  printf '%s\n' "$dir"
}

# A tree whose backend/deny.toml writes `[advisories] ignore` on one line as
# $2, under a comment block reviewed by the date $3, and names advisory ids
# after it, in comments and beside values of later sections, none of which is
# an exemption.
deny_one_line_tree() {
  local dir="$work/$1"
  mkdir -p "$dir/backend"
  cat >"$dir/backend/deny.toml" <<EOF
[advisories]
# The rule, which mentions review-by: YYYY-MM-DD without being one.
# Why anything below is here.
# review-by: $3
$2
# RUSTSEC-2026-0097 is named here without being ignored.
unused-ignored-advisory = "deny"

[licenses]
# Neither is RUSTSEC-2026-0098.
allow = [
  "MIT", # nor RUSTSEC-2026-0099
]

[bans]
deny = []
EOF
  printf '%s\n' "$dir"
}

# A tree whose frontend/pnpm-workspace.yaml exempts two advisories in the YAML
# flow form, on the key's own line, under a comment reviewed by the date $2.
audit_flow_tree() {
  local dir="$work/$1"
  mkdir -p "$dir/frontend"
  printf '{"name":"fixture","private":true}\n' >"$dir/frontend/package.json"
  printf "lockfileVersion: '9.0'\n" >"$dir/frontend/pnpm-lock.yaml"
  cat >"$dir/frontend/pnpm-workspace.yaml" <<EOF
auditConfig:
  # Why both are here.
  # review-by: $2
  ignoreGhsas: [GHSA-aaaa-aaaa-aaaa, 'GHSA-bbbb-bbbb-bbbb'] # not GHSA-eeee-eeee-eeee

overrides:
  some-package: 1.0.0
EOF
  printf '%s\n' "$dir"
}

# Writes, in file $1, the text $3 on lines of its own after the line $2.
insert_after() {
  awk -v at="$2" -v text="$3" '{ print } $0 == at { print text }' "$1" >"$1.new"
  mv "$1.new" "$1"
}

# Removes, from file $1, the $2th line holding the text $3.
remove_nth() {
  awk -v n="$2" -v text="$3" '!(index($0, text) && ++seen == n)' "$1" >"$1.new"
  mv "$1.new" "$1"
}

readonly ALL_FOUND="GHSA-aaaa-aaaa-aaaa GHSA-bbbb-bbbb-bbbb GHSA-cccc-cccc-cccc GHSA-dddd-dddd-dddd"

# Runs the check in mode $2 on tree $3 for case $1, with the variables after
# them (NAME=value) set, and holds its exit status and output against what the
# case expects: status $4, and $5 somewhere in what it says.
expect() {
  local name="$1" mode="$2" dir="$3" want_status="$4" want_text="$5" status=0 said
  shift 5
  said="$(env COFFRET_EXEMPTIONS_TODAY=2026-12-02 \
    COFFRET_EXEMPTIONS_CARGO="$CARGO" COFFRET_EXEMPTIONS_PNPM="$PNPM" \
    STUB_FOUND="$ALL_FOUND" "$@" "$CHECK" "$mode" "$dir" 2>&1)" || status=$?
  if [ "$status" -ne "$want_status" ]; then
    echo "FAIL $name: exit $status, expected $want_status"
    printf '%s\n' "$said" | sed 's/^/    /'
    failures=$((failures + 1))
  elif [ -n "$want_text" ] && ! grep -qF -- "$want_text" <<<"$said"; then
    echo "FAIL $name: output does not say \"$want_text\""
    printf '%s\n' "$said" | sed 's/^/    /'
    failures=$((failures + 1))
  else
    echo "ok   $name"
  fi
}

# deny

expect "deny: a review date in the future passes" deny "$(deny_tree deny-future 2026-12-17)" 0 ""
expect "deny: a review date of today passes" deny "$(deny_tree deny-today 2026-12-02)" 0 ""

past="$(deny_tree deny-past 2026-12-01)"
expect "deny: a review date in the past fails, naming the first" deny "$past" 1 \
  "backend/deny.toml: RUSTSEC-2026-0001 was to be reviewed by 2026-12-01 (today is 2026-12-02)"
expect "deny: a review date in the past fails, naming the second" deny "$past" 1 \
  "RUSTSEC-2026-0002 was to be reviewed by 2026-12-01"
expect "deny: a review date in the past says what to do" deny "$past" 1 \
  "move the date 15 days on"
expect "deny: the date is compared with today as set" deny "$past" 0 "" \
  COFFRET_EXEMPTIONS_TODAY=2026-11-30

missing="$(deny_tree deny-missing 2026-12-17)"
remove_nth "$missing/backend/deny.toml" 2 "review-by: 2026-12-17"
expect "deny: an entry without a review-by line fails" deny "$missing" 1 \
  "RUSTSEC-2026-0002 has no \`# review-by: YYYY-MM-DD\` line"

expect "deny: a review-by line that is not a date fails" deny "$(deny_tree deny-malformed 17/12/2026)" 1 \
  "RUSTSEC-2026-0001 has a review-by line that is not \`# review-by: YYYY-MM-DD\`: # review-by: 17/12/2026"
expect "deny: a review-by day not in the calendar fails" deny "$(deny_tree deny-no-such-day 2026-02-29)" 1 \
  "RUSTSEC-2026-0001 has review-by 2026-02-29, which is not a date"

twice="$(deny_tree deny-twice 2026-12-17)"
insert_after "$twice/backend/deny.toml" "  # Why the first is here." "  # review-by: 2026-12-18"
expect "deny: two review-by lines over one entry fail" deny "$twice" 1 \
  "RUSTSEC-2026-0001 has more than one review-by line"

unmatched="$(deny_tree deny-unmatched-warns 2026-12-17)"
remove_nth "$unmatched/backend/deny.toml" 1 "unused-ignored-advisory"
expect "deny: an unmatched ignore that would only warn is refused" deny "$unmatched" 1 \
  'must set unused-ignored-advisory = "deny"'
expect "deny: cargo deny failing fails the run" deny "$(deny_tree deny-cargo-fails 2026-12-17)" 1 \
  "cargo deny failed" STUB_STATUS=1

expect "deny: an empty one-line ignore list ends there, taking no id named after it" deny \
  "$(deny_one_line_tree deny-one-line-empty 'ignore = []' 2026-12-01)" 0 ""
one_line="$(deny_one_line_tree deny-one-line-entry 'ignore = [ { id = "RUSTSEC-2026-0003", reason = "the one" } ]' 2026-12-01)"
expect "deny: an exemption in a one-line ignore list takes its block's review date" deny "$one_line" 1 \
  "backend/deny.toml: RUSTSEC-2026-0003 was to be reviewed by 2026-12-01"
expect "deny: a one-line ignore list ends at its bracket, taking no id named after it" deny "$one_line" 0 "" \
  COFFRET_EXEMPTIONS_TODAY=2026-11-30

# audit

expect "audit: a review date in the future passes" audit "$(audit_tree audit-future 2026-12-17)" 0 ""

past="$(audit_tree audit-past 2026-12-01)"
expect "audit: a review date in the past fails" audit "$past" 1 \
  "frontend/pnpm-workspace.yaml: GHSA-aaaa-aaaa-aaaa was to be reviewed by 2026-12-01 (today is 2026-12-02)"
expect "audit: ids under one comment share its review date" audit "$past" 1 \
  "GHSA-cccc-cccc-cccc was to be reviewed by 2026-12-01"

missing="$(audit_tree audit-missing 2026-12-17)"
insert_after "$missing/frontend/pnpm-workspace.yaml" "    - GHSA-cccc-cccc-cccc" \
  "    # A later entry with a comment of its own and no date.
    - GHSA-dddd-dddd-dddd"
expect "audit: an entry whose comment has no review-by line fails" audit "$missing" 1 \
  "GHSA-dddd-dddd-dddd has no \`# review-by: YYYY-MM-DD\` line"

expect "audit: a review-by line that is not a date fails" audit "$(audit_tree audit-malformed 2026-12)" 1 \
  "GHSA-aaaa-aaaa-aaaa has a review-by line that is not \`# review-by: YYYY-MM-DD\`"

unmatched="$(audit_tree audit-unmatched 2026-12-17)"
expect "audit: an exempted id the lockfile no longer reports fails, naming it" audit "$unmatched" 1 \
  "GHSA-bbbb-bbbb-bbbb is exempted, but pnpm audit no longer reports it; remove the entry" \
  STUB_FOUND="GHSA-aaaa-aaaa-aaaa GHSA-cccc-cccc-cccc"
expect "audit: no report from pnpm is a failure, not a pass" audit "$unmatched" 1 \
  "gave no report of advisories" STUB_FOUND=garbled
expect "audit: pnpm audit failing fails the run" audit "$(audit_tree audit-pnpm-fails 2026-12-17)" 1 \
  "pnpm audit failed" STUB_STATUS=1

flow="$(audit_flow_tree audit-flow 2026-12-01)"
expect "audit: exemptions in the flow form take their block's review date" audit "$flow" 1 \
  "frontend/pnpm-workspace.yaml: GHSA-bbbb-bbbb-bbbb was to be reviewed by 2026-12-01"
expect "audit: the flow form takes no id from a comment beside it" audit "$flow" 0 "" \
  COFFRET_EXEMPTIONS_TODAY=2026-11-30 STUB_FOUND="GHSA-aaaa-aaaa-aaaa GHSA-bbbb-bbbb-bbbb"
expect "audit: an exempted id in the flow form the lockfile no longer reports fails" audit "$flow" 1 \
  "GHSA-aaaa-aaaa-aaaa is exempted, but pnpm audit no longer reports it" \
  COFFRET_EXEMPTIONS_TODAY=2026-11-30 STUB_FOUND="GHSA-bbbb-bbbb-bbbb"

if [ "$failures" -gt 0 ]; then
  echo "dependency-exemptions.sh did not answer as expected in $failures case(s)"
  exit 1
fi
