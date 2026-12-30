#!/bin/sh
# Builds the documentation (docs/) as a website into target/docs, or into another
# folder. It fetches two tools once into a cache folder, at pinned versions with
# their checksums: mdBook (MPL-2.0), which makes the pages, and Mermaid (MIT), which
# draws the pictures in them. Neither is part of Candela, and nothing is installed.
#
# Usage: scripts/build-docs.sh [OUT]
# Linux x86_64. Elsewhere install mdBook 0.5 yourself and name it in CANDELA_MDBOOK.
set -eu

mdbook_version=0.5.4
mdbook_sha256=5222beabd3e37dc5be0d18ff99b79058469354db5c220153a1b92db5ba12be89
mermaid_version=13.0.0
mermaid_sha256=b53f1c4cf2da9c6c17fc1f09c47e5468a53df95b946bf971de53fcd675e0400f

root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$root/target/docs}
case $out in /*) ;; *) out=$(pwd)/$out ;; esac
cache=${CANDELA_DOCS_CACHE:-"${XDG_CACHE_HOME:-$HOME/.cache}/candela-docs"}

# fetch URL SHA256 FOLDER: downloads an archive, checks it and unpacks it.
fetch() {
    [ -d "$3" ] && return
    echo "Fetching $1 (once)..."
    mkdir -p "$cache"
    rm -rf "$3.part" && mkdir "$3.part"
    curl -fsSL --proto =https -o "$3.part/archive.tgz" "$1"
    echo "$2  $3.part/archive.tgz" | sha256sum -c --quiet -
    tar -xzf "$3.part/archive.tgz" -C "$3.part"
    rm "$3.part/archive.tgz"
    mv "$3.part" "$3"
}

mdbook=${CANDELA_MDBOOK:-}
if [ -z "$mdbook" ]; then
    fetch "https://github.com/rust-lang/mdBook/releases/download/v$mdbook_version/mdbook-v$mdbook_version-x86_64-unknown-linux-musl.tar.gz" \
        "$mdbook_sha256" "$cache/mdbook-$mdbook_version"
    mdbook=$cache/mdbook-$mdbook_version/mdbook
fi
fetch "https://registry.npmjs.org/mermaid/-/mermaid-$mermaid_version.tgz" \
    "$mermaid_sha256" "$cache/mermaid-$mermaid_version"

"$mdbook" build "$root/docs" --dest-dir "$out"
mermaid=$cache/mermaid-$mermaid_version/package
cp "$mermaid/dist/mermaid.min.js" "$out/"
# Its licence asks for these beside every copy.
cp "$mermaid/LICENSE" "$out/mermaid-LICENSE.txt"
cp "$mermaid/THIRD_PARTY_NOTICES" "$out/mermaid-THIRD-PARTY-NOTICES.txt"
echo "Open $out/index.html"
