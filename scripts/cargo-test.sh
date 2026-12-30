#!/bin/sh
# `cargo test` with a second try: when up to five tests failed, they run once more,
# alone and one after the other. Some tests measure time or wait for a thread, and a
# busy computer (GitHub's Windows ones above all) now and then is too slow for one of
# them. What fails again, more failures than that, and a test program that crashed or
# didn't build fail the run. A test that only passed at the second try is named at the
# end, on GitHub as a warning: give it more time, or make it depend less on it.
#
# Usage: scripts/cargo-test.sh [what cargo test takes, without `--`]
set -eu

most=5
log=$(mktemp)
trap 'rm -f "$log" "$log.status"' EXIT INT TERM

# tests NAMES...: runs cargo test with `args`, shows it and keeps it in $log.
tests() {
    { "$@" 2>&1 && echo 0 > "$log.status" || echo $? > "$log.status"; } | tee "$log"
    status=$(cat "$log.status")
}

tests cargo test "$@" --no-fail-fast
[ "$status" -ne 0 ] || exit 0

failed=$(tr -d '\r' < "$log" | sed -n 's/^test \([^ ]*\) .*\.\.\. FAILED$/\1/p' | sort -u)
count=$(printf '%s' "$failed" | grep -c . || true)
# A test program that ends in another way than with failed tests (101) crashed.
crashed=$(grep "process didn't exit successfully" "$log" | grep -cv '(exit \(status\|code\): 101)' || true)
if [ "$count" -eq 0 ] || [ "$count" -gt "$most" ] || [ "$crashed" -ne 0 ]; then
    exit "$status"
fi

echo
echo "Failed, tried once more alone:" $failed
# shellcheck disable=SC2086 # one word for each name
tests cargo test "$@" --no-fail-fast -- --exact $failed --test-threads=1
[ "$status" -eq 0 ] || exit "$status"
for name in $failed; do
    tr -d '\r' < "$log" | grep -F "test $name " | grep -q '\.\.\. ok$' || {
        echo "error: $name failed and didn't run again" >&2
        exit 1
    }
done
for name in $failed; do
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        echo "::warning title=Passed only at the second try::$name"
    else
        echo "Passed only at the second try: $name"
    fi
done
