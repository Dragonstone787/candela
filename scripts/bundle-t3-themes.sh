#!/bin/sh
# Makes T3 Code's colour themes, crates/candela-daemon/src/themes/t3/*.json, from
# T3 Code's own palette file. t3.rs pins the commit (COMMIT) and the files read
# there with their SHA-256 (PINNED: the licence and
# packages/shared/src/themePalettes.ts). Each is downloaded from GitHub into a
# temporary folder and checked against its SHA-256, then the service's converter
# (t3.rs, tests::bless) reads the palette file as data, converts its colours with
# the mapping written down there and writes the theme files. Nothing in the files
# is run, and nothing is edited by hand.
#
# To update the themes: change the commit and the SHA-256s in t3.rs, run this,
# read the diff, and change THIRD-PARTY-NOTICES.md (the commit; the licence or
# copyright if they changed: a test checks the notices).
#
# Usage: scripts/bundle-t3-themes.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
source="$root/crates/candela-daemon/src/themes/t3.rs"
files=$(mktemp -d)
trap 'rm -rf "$files"' EXIT

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
else
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

commit=$(sed -n 's/^pub const COMMIT: &str = "\([0-9a-f]\{40\}\)";$/\1/p' "$source")
if [ -z "$commit" ]; then
    echo "no commit found in $source" >&2
    exit 1
fi

# One "path sha256" line per file.
sed -n 's/^ *Pinned { path: "\([A-Za-z0-9_./-]*\)", sha256: "\([0-9a-f]\{64\}\)" },$/\1 \2/p' "$source" >"$files/list"
if [ ! -s "$files/list" ]; then
    echo "no pinned files found in $source" >&2
    exit 1
fi

while read -r path pinned; do
    name=$(basename "$path")
    echo "downloading $path at $commit"
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-filesize 2000000 --max-time 120 --output "$files/$name" \
        "https://raw.githubusercontent.com/pingdotgg/t3code/$commit/$path"
    got=$(sha256 "$files/$name")
    if [ "$got" != "$pinned" ]; then
        echo "$path is not the pinned file: its SHA-256 is $got, not $pinned" >&2
        exit 1
    fi
done <"$files/list"

cd "$root"
CANDELA_T3_SOURCE="$files" CANDELA_BLESS_THEMES=1 \
    cargo test -p candela-daemon --bin candela --locked themes::t3::tests::bless -- --ignored --exact
echo "wrote crates/candela-daemon/src/themes/t3/: read the diff before committing"
