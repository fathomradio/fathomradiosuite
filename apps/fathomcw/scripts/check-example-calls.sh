#!/usr/bin/env bash
# Every call-shaped word in the code, tests and docs must be one of the
# example calls listed in scripts/example-calls.txt: a fixed, fictional set,
# plus the misreadings of them that the tests feed the decoder, the NCDXF
# beacons Fathom recognises, and prefixes. A real person's call never belongs
# in this repository; add a fictional one to the list instead.
#
#   scripts/check-example-calls.sh          check, exit 1 on a stranger
#   scripts/check-example-calls.sh --list   print every call-shaped word found
set -euo pipefail
cd "$(dirname "$0")/.."
list=scripts/example-calls.txt
found=$(
  git ls-files -z -- . \
    ':!*.lock' ':!web/package-lock.json' ':!data/cty*' ':!*.png' ':!*.wav' ':!*.ico' ':!*.woff*' \
    ':!scripts/example-calls.txt' |
    xargs -0 grep -ohE '\b([A-Z][A-Z0-9]?|[0-9][A-Z])[0-9]{1,2}[A-Z]{1,4}\b' 2>/dev/null |
    grep -E '[A-Z]' | sort -u
)
if [ "${1:-}" = "--list" ]; then
  printf '%s\n' "$found"
  exit 0
fi
allowed=$(grep -vE '^\s*(#|$)' "$list" | tr -s ' \t' '\n' | sort -u)
strangers=$(comm -23 <(printf '%s\n' "$found") <(printf '%s\n' "$allowed"))
if [ -n "$strangers" ]; then
  echo "Call-shaped words that are not in $list:" >&2
  printf '  %s\n' $strangers >&2
  echo "Use a call from the list, or add a fictional one to it." >&2
  exit 1
fi
echo "Example calls: all $(printf '%s\n' "$found" | wc -l) call-shaped words are listed."
