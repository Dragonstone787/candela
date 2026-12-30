#!/bin/sh
# Records the data of the website's demo (web/demo/) from the real demo service, again
# whenever the API's answers change:
#
#   scripts/record-demo.sh [candela program]
#
# Without a program it takes the newest one built here. The service runs with
# `--demo --no-hid`, in an empty environment of its own, for about 15 seconds; nothing
# of this PC gets into the files (web/demo/tools/record.js says how, and stops when
# something would). The result is in web/demo/data/; look at `git diff` before you
# commit it.
set -eu
cd "$(dirname "$0")/.."
program=${1:-}
if [ -z "$program" ]; then
  program=$(ls -t "${CARGO_TARGET_DIR:-target}"/release/candela "${CARGO_TARGET_DIR:-target}"/debug/candela 2>/dev/null | head -n 1)
fi
if [ -z "$program" ]; then
  echo "No candela program found: build it first (cargo build), or name one." >&2
  exit 1
fi
exec node web/demo/tools/record.js "$program"
