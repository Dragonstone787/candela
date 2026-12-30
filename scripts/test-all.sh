#!/bin/sh
# Runs the tests and clippy of all three workspaces: the main one (crates/), the
# tray app (app/candela-app) and Setup (app/candela-setup). `cargo test --workspace`
# alone misses the last two, which are workspaces of their own. They build into the
# main target folder (or CARGO_TARGET_DIR), so no extra one appears. On Linux the
# app and Setup run their tests of the parts shared with Windows; CI runs everything
# on Windows too (.github/workflows/ci.yml).
#
# Usage: scripts/test-all.sh [--no-clippy]
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
target_dir=${CARGO_TARGET_DIR:-$root/target}
clippy=true
case ${1:-} in
    --no-clippy) clippy=false ;;
    "") ;;
    *) echo "usage: $0 [--no-clippy]" >&2; exit 2 ;;
esac

run() {
    echo "+ $*"
    "$@"
}

run python3 scripts/test-check-glibc.py
# Every crate, also after one that fails, so one run shows everything that is wrong.
# (scripts/cargo-test.sh gives the few that failed a second try, alone.)
run sh scripts/cargo-test.sh --workspace --locked
# Measures real time to a few milliseconds, so nothing may run beside it.
run cargo test -p candela-daemon --bin candela --locked -- --ignored --exact \
    devices::pacing_tests::slow_devices_show_the_lighting_for_the_moment_each_write_goes_out
run cargo test -p candela-daemon --bin candela --locked -- --ignored --exact \
    devices::pacing_tests::a_device_of_25_a_second_moves_as_evenly_with_the_loop_at_40_as_at_60
if $clippy; then
    run cargo clippy --workspace --all-targets --locked -- -D warnings
fi
# The microphone effects' engine and noise removers are features of candela-micfx
# that nothing in the workspace builds on Linux (only the audio plugin on Windows):
# their tests and clippy run on their own, with the plugin's, which then run the
# real noise removers through its timing.
run sh scripts/cargo-test.sh -p candela-micfx -p candela-apo --all-features --locked
if $clippy; then
    run cargo clippy -p candela-micfx -p candela-apo --all-features --all-targets --locked -- -D warnings
fi
for app in app/candela-app app/candela-setup; do
    run sh scripts/cargo-test.sh --manifest-path "$app/Cargo.toml" --target-dir "$target_dir" --locked
    if $clippy; then
        run cargo clippy --manifest-path "$app/Cargo.toml" --target-dir "$target_dir" --all-targets --locked -- -D warnings
    fi
done
echo "All three workspaces pass."
