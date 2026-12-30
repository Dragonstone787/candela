#!/bin/sh
# The website's browser tests (web/test/browser) as CI runs them, with a second try:
# when tests failed in one or two files, those files run once more. A test that waits
# for the browser can be too impatient for a busy computer. What fails again fails the
# run; a file that only passed at the second try is named, on GitHub as a warning.
#
# Usage: scripts/browser-tests.sh [PART/OF]   e.g. 2/4: the second quarter of the files
set -eu

cd "$(dirname "$0")/../web"
most=2
log=$(mktemp)
trap 'rm -f "$log" "$log.status"' EXIT INT TERM

tests() {
    { node --test --test-reporter=tap --test-concurrency=1 "$@" 2>&1 && echo 0 > "$log.status" || echo $? > "$log.status"; } | tee "$log"
    status=$(cat "$log.status")
}

tests ${1:+--test-shard="$1"} "test/browser/*.test.js"
[ "$status" -ne 0 ] || exit 0

files=$(grep -A 8 '^ *not ok ' "$log" | sed -n "s/^ *location: '\(.*\.test\.js\):[0-9]*:[0-9]*'\$/\1/p" | sort -u)
count=$(printf '%s' "$files" | grep -c . || true)
if [ "$count" -eq 0 ] || [ "$count" -gt "$most" ]; then
    exit "$status"
fi

echo
echo "Failed, tried once more:" $files
# shellcheck disable=SC2086 # one word for each file
tests $files
[ "$status" -eq 0 ] || exit "$status"
for file in $files; do
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        echo "::warning title=Passed only at the second try::${file##*/}"
    else
        echo "Passed only at the second try: ${file##*/}"
    fi
done
