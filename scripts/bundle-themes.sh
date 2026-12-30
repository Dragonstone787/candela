#!/bin/sh
# Makes the bundled colour themes, crates/candela-daemon/src/themes/bundled/*.json,
# from the extensions' own packages. Each package that bundled.rs pins (ORIGINS:
# namespace, name, version and SHA-256) is downloaded from Open VSX into a
# temporary folder and checked against its SHA-256, then the service's own import
# reads it like any other package and writes the theme file. Nothing in a package
# is run, and nothing is edited by hand.
#
# To update a theme: change its version and SHA-256 in bundled.rs, run this, read
# the diff, and change THIRD-PARTY-NOTICES.md if its licence or copyright changed
# (a test checks that the notices name every package and copyright line).
#
# Usage: scripts/bundle-themes.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
origins="$root/crates/candela-daemon/src/themes/bundled.rs"
packages=$(mktemp -d)
trap 'rm -rf "$packages"' EXIT

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
else
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

# One "namespace name version sha256" line per package (two themes can share one).
sed -n 's/^ *Origin { id: "[^"]*", namespace: "\([A-Za-z0-9_-]*\)", name: "\([A-Za-z0-9_-]*\)", version: "\([0-9A-Za-z.+-]*\)", sha256: "\([0-9a-f]\{64\}\)".*/\1 \2 \3 \4/p' "$origins" |
    sort -u >"$packages/list"
if [ ! -s "$packages/list" ]; then
    echo "no packages found in $origins" >&2
    exit 1
fi

while read -r namespace name version pinned; do
    file="$namespace.$name-$version.vsix"
    echo "downloading $file"
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --max-filesize 20000000 --max-time 120 --output "$packages/$file" \
        "https://open-vsx.org/api/$namespace/$name/$version/file/$file"
    got=$(sha256 "$packages/$file")
    if [ "$got" != "$pinned" ]; then
        echo "$file is not the pinned package: its SHA-256 is $got, not $pinned" >&2
        exit 1
    fi
done <"$packages/list"

cd "$root"
CANDELA_THEME_PACKAGES="$packages" CANDELA_BLESS_THEMES=1 \
    cargo test -p candela-daemon --bin candela --locked themes::bundled::tests::bless -- --ignored --exact
echo "wrote crates/candela-daemon/src/themes/bundled/: read the diff before committing"
