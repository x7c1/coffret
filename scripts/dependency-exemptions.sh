#!/usr/bin/env bash
#
# Run a dependency check and hold its advisory exemptions to account.
#
#   dependency-exemptions.sh deny  [root]   cargo deny over backend/
#   dependency-exemptions.sh audit [root]   pnpm audit over frontend/
#
# An exemption — an entry of `[advisories] ignore` in backend/deny.toml, or of
# `auditConfig.ignoreGhsas` in frontend/pnpm-workspace.yaml — is meant to be
# temporary, and nothing about the tool makes anyone look at one again. So,
# besides running the tool, this fails the run in two cases:
#
#   - An exemption past its review date. Every exemption carries a line
#     `# review-by: YYYY-MM-DD` in the comment block above it; entries that
#     follow one another with no comment between them share that block's line.
#     A list written on one line — `ignore = [ "RUSTSEC-…" ]`, or the YAML flow
#     form `ignoreGhsas: [GHSA-…]` — takes the block right above that line,
#     and ends at its closing bracket, so `ignore = []` holds nothing.
#     The run fails when today (UTC) is after the date, or when the block has no
#     such line, more than one, or one that is not a date. Each failure names
#     the exemption, its date and what to do about it.
#   - An exemption that no longer matches. For cargo-deny that is its own
#     setting, `unused-ignored-advisory = "deny"`, which this refuses to run
#     without. pnpm says nothing about an ignored id it no longer finds — its
#     JSON report leaves ignored ids out altogether — so the lockfile and the
#     workspace file are copied to a throwaway directory with `ignoreGhsas`
#     removed, `pnpm audit --json` is asked there, and every exempted id the
#     answer does not name fails the run.
#
# Every failure is reported before the run ends, the tool's own included, so
# one run says everything that needs doing.
#
# For the test (scripts/dependency-exemptions-test.sh), `root` stands in for
# the repository, COFFRET_EXEMPTIONS_TODAY for today's date,
# and COFFRET_EXEMPTIONS_CARGO and COFFRET_EXEMPTIONS_PNPM for the two tools.
# The `audit` check needs jq.

set -euo pipefail

usage() {
  echo "usage: $0 deny|audit [root]" >&2
  exit 2
}

[ "$#" -ge 1 ] && [ "$#" -le 2 ] || usage
readonly MODE="$1"
ROOT="${2:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
ROOT="$(cd "$ROOT" && pwd)"
readonly ROOT
TODAY="${COFFRET_EXEMPTIONS_TODAY:-$(date -u +%Y-%m-%d)}"
readonly TODAY
readonly CARGO="${COFFRET_EXEMPTIONS_CARGO:-cargo}"
readonly PNPM="${COFFRET_EXEMPTIONS_PNPM:-pnpm}"

failures=0

fail() {
  echo "dependency-exemptions: $*" >&2
  failures=$((failures + 1))
}

# Prints one line per exemption in file $2 (format $1, `toml` or `yaml`):
# the id, a tab, and what its comment block says of its review date — the date
# as written, `none` where the block has no review-by line, `many` where it has
# more than one, or `malformed:<the line>` where the line is not
# `# review-by: <date>`. A review-by line is a comment line whose text begins
# with `review-by`, so a comment that only mentions the word is not one.
#
# The list is read in either form. Written over several lines, an entry takes
# the comment block above it among the list's lines. Written with entries on
# the line that opens it — `ignore = [ "RUSTSEC-…" ]` in TOML, or the YAML
# flow form `ignoreGhsas: [GHSA-…]` — those entries take the comment block
# right above that line. Either way the list ends at its closing bracket, on
# whichever line that is (`ignore = []` ends where it starts), or, for the YAML
# block form, at the first line indented no deeper than the key that is not an
# item. Only what is outside comments counts as an entry, and in TOML only a
# quoted string that is an id as a whole, so an id named in a `reason` or a
# comment is not taken for one.
exemptions() {
  awk -v format="$1" '
    function indent(s) { match(s, /^[ \t]*/); return RLENGTH }
    function reset() { date = "none"; dates = 0; after_entry = 0 }
    # A comment line: starts a new block where it follows an entry, and is
    # the block'"'"'s review-by line where its text begins with review-by.
    function note(line) {
      if (after_entry) reset()
      if (line !~ /^[ \t]*#[ \t]*review-by/) return
      dates++
      if (dates > 1) {
        date = "many"
      } else if (line ~ /^[ \t]*#[ \t]*review-by: [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9][ \t]*$/) {
        date = line
        sub(/^[ \t]*#[ \t]*review-by: /, "", date)
        sub(/[ \t]*$/, "", date)
      } else {
        date = line
        sub(/^[ \t]*/, "", date)
        date = "malformed:" date
      }
    }
    # The part of s before a comment or the closing bracket of the list,
    # quoted strings kept whole; sets closed where it meets the bracket.
    function code(s,   out, c, i, j) {
      out = ""
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (c == "\"" || c == "\047") {
          j = index(substr(s, i + 1), c)
          if (j == 0) return out substr(s, i)
          out = out substr(s, i, j + 1)
          i += j
        } else if (c == "#") {
          break
        } else if (c == "]") {
          closed = 1
          break
        } else {
          out = out c
        }
      }
      return out
    }
    # Prints each entry in s, a stretch of the list, with the block'"'"'s
    # date, and says whether there was one.
    function entries(s,   id, found) {
      s = code(s)
      found = 0
      while (match(s, format == "toml" ? id_quoted : id_plain)) {
        id = substr(s, RSTART, RLENGTH)
        gsub(/["\047]/, "", id)
        print id "\t" date
        found = 1
        s = substr(s, RSTART + RLENGTH)
      }
      if (found) after_entry = 1
      return found
    }
    BEGIN {
      id_plain = "(RUSTSEC|GHSA|CVE)-[A-Za-z0-9-]+"
      id_quoted = "\"" id_plain "\"|\047" id_plain "\047"
      inside = 0; flow = 0; section = ""; reset()
    }
    {
      line = $0
      if (line ~ /^[ \t]*$/) next
      if (inside && format == "yaml" && !flow && indent(line) <= key_indent && line !~ /^[ \t]*-/) {
        inside = 0
      }
      if (line ~ /^[ \t]*#/) { note(line); next }
      closed = 0
      if (inside) {
        entries(line)
        if (closed && (format == "toml" || flow)) inside = 0
        next
      }
      opens = 0
      if (format == "toml") {
        if (line ~ /^[ \t]*\[[^]]*\][ \t]*$/) {
          section = line
          gsub(/[ \t\[\]]/, "", section)
        } else if (section == "advisories" && match(line, /^[ \t]*ignore[ \t]*=[ \t]*\[/)) {
          opens = 1
          rest = substr(line, RSTART + RLENGTH)
        }
      } else if (match(line, /^[ \t]*ignoreGhsas:[ \t]*/)) {
        rest = substr(line, RSTART + RLENGTH)
        key_indent = indent(line)
        if (rest ~ /^\[/) {
          opens = 1; flow = 1; rest = substr(rest, 2)
        } else if (rest ~ /^(#.*)?$/) {
          opens = 1; flow = 0; rest = ""
        }
      }
      if (!opens) { reset(); next }
      inside = 1
      if (!entries(rest)) reset()
      if (closed) inside = 0
    }
  ' "$2"
}

# Whether $1, of the form YYYY-MM-DD, is a day of the calendar.
is_date() {
  local y m d last
  y=$((10#${1:0:4}))
  m=$((10#${1:5:2}))
  d=$((10#${1:8:2}))
  case "$m" in
    1 | 3 | 5 | 7 | 8 | 10 | 12) last=31 ;;
    4 | 6 | 9 | 11) last=30 ;;
    2)
      if { [ $((y % 4)) -eq 0 ] && [ $((y % 100)) -ne 0 ]; } || [ $((y % 400)) -eq 0 ]; then
        last=29
      else
        last=28
      fi
      ;;
    *) return 1 ;;
  esac
  [ "$d" -ge 1 ] && [ "$d" -le "$last" ]
}

readonly TODO="upgrade the dependency and drop the entry, or re-check its path and reason and move the date 15 days on"

# Fails each exemption in file $2 (format $1) whose review date has passed or
# cannot be read.
check_review_dates() {
  local format="$1" file="$2" name id date
  name="${file#"$ROOT"/}"
  while IFS=$'\t' read -r id date; do
    case "$date" in
      none)
        fail "$name: $id has no \`# review-by: YYYY-MM-DD\` line in the comment above it; add one 15 days from today once its path and reason are checked"
        ;;
      many)
        fail "$name: $id has more than one review-by line in the comment above it; keep one"
        ;;
      malformed:*)
        fail "$name: $id has a review-by line that is not \`# review-by: YYYY-MM-DD\`: ${date#malformed:}"
        ;;
      *)
        if ! is_date "$date"; then
          fail "$name: $id has review-by $date, which is not a date"
        elif [[ "$TODAY" > "$date" ]]; then
          fail "$name: $id was to be reviewed by $date (today is $TODAY): $TODO"
        fi
        ;;
    esac
  done < <(exemptions "$format" "$file")
}

if ! [[ "$TODAY" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] || ! is_date "$TODAY"; then
  echo "dependency-exemptions: today, $TODAY, is not a date" >&2
  exit 2
fi

case "$MODE" in
  deny)
    config="$ROOT/backend/deny.toml"
    check_review_dates toml "$config"
    if ! grep -Eq '^[[:space:]]*unused-ignored-advisory[[:space:]]*=[[:space:]]*"deny"' "$config"; then
      fail "backend/deny.toml: [advisories] must set unused-ignored-advisory = \"deny\", so that an ignored advisory the tree no longer reports fails the run"
    fi
    (cd "$ROOT/backend" && "$CARGO" deny --locked check) || fail "cargo deny failed; its report is above"
    ;;
  audit)
    config="$ROOT/frontend/pnpm-workspace.yaml"
    check_review_dates yaml "$config"
    (cd "$ROOT/frontend" && "$PNPM" audit) || fail "pnpm audit failed; its report is above"

    exempted="$(exemptions yaml "$config" | cut -f1)"
    if [ -n "$exempted" ]; then
      work="$(mktemp -d)"
      trap 'rm -rf "$work"' EXIT
      cp "$ROOT/frontend/package.json" "$ROOT/frontend/pnpm-lock.yaml" "$work/"
      # The workspace file without the ignoreGhsas key and everything under it.
      awk '
        function indent(s) { match(s, /^[ \t]*/); return RLENGTH }
        skipping && ($0 ~ /^[ \t]*$/ || indent($0) > key || $0 ~ /^[ \t]*-/) { next }
        { skipping = 0 }
        /^[ \t]*ignoreGhsas:/ { skipping = 1; key = indent($0); next }
        { print }
      ' "$config" >"$work/pnpm-workspace.yaml"
      report="$work/audit.json"
      # pnpm audit exits non-zero whenever it finds anything, which without
      # the exemptions it should; what it found is read from the report.
      (cd "$work" && "$PNPM" audit --json >"$report") || true
      if ! found="$(jq -r '.advisories | to_entries[] | .value.github_advisory_id' "$report" 2>/dev/null)"; then
        fail "pnpm audit --json without the exemptions gave no report of advisories, so it is unknown which exemptions still match:"
        sed 's/^/    /' "$report" >&2
      else
        for id in $exempted; do
          if ! grep -qxF -- "$id" <<<"$found"; then
            fail "frontend/pnpm-workspace.yaml: $id is exempted, but pnpm audit no longer reports it; remove the entry"
          fi
        done
      fi
    fi
    ;;
  *) usage ;;
esac

if [ "$failures" -gt 0 ]; then
  echo "dependency-exemptions: $MODE failed in $failures place(s)" >&2
  exit 1
fi
