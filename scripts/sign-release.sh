#!/bin/sh
# Signs dist/release/SHA256SUMS (from scripts/package-release.sh) with the release
# key, writing SHA256SUMS.minisig next to it: the signature the updater checks in
# builds that carry the public key (crates/candela-daemon/release-signing.pub). The
# signature's trusted comment names the release's tag, which the updater checks too,
# so one release's signed checksums can't pass for another release's.
#
# The secret key is the file scripts/make-signing-key.sh made: its contents in
# MINISIGN_SECRET_KEY (how the release workflow passes the secret), or its path in
# MINISIGN_SECRET_KEY_FILE. Signs with minisign, or rsign2 (`cargo install rsign2`).
#
# - The repository has a public key but there is no secret key: fails, since every
#   build from this repository would refuse the release.
# - There is a secret key: signs, then checks the signature against the
#   repository's public key (fails when they aren't a pair).
# - Neither: nothing to do; the release is unsigned, as builds without a key expect.
#
# Before signing, dist/release/VERSION must name this version and the commit
# checked out, and the files must be the ones SHA256SUMS lists (see
# scripts/release-common.sh). --allow-other-commit signs a build of another commit.
#
# Usage: scripts/sign-release.sh [--allow-other-commit]
set -eu

allow_other_commit=false
case ${1:-} in
    "") ;;
    --allow-other-commit) allow_other_commit=true ;;
    *) echo "usage: $0 [--allow-other-commit]" >&2; exit 2 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
. "$root/scripts/release-common.sh"
read_version
tag="v$version"
sums="$root/dist/release/SHA256SUMS"
sig="$sums.minisig"
pub="$root/crates/candela-daemon/release-signing.pub"
# The spare key's public half: its signature counts as well (docs/develop/releasing.md).
spare="$root/crates/candela-daemon/release-signing-spare.pub"
has_pub=false
if grep -q '[^[:space:]]' "$pub" 2>/dev/null; then
    has_pub=true
fi

if [ -z "${MINISIGN_SECRET_KEY:-}" ] && [ -z "${MINISIGN_SECRET_KEY_FILE:-}" ]; then
    if $has_pub; then
        echo "error: $pub holds the release key, but the secret key is missing (the MINISIGN_SECRET_KEY secret): builds of this repository would refuse an unsigned release" >&2
        exit 1
    fi
    echo "No release signing key and no public key in the repository: SHA256SUMS stays unsigned."
    exit 0
fi
[ -f "$sums" ] || { echo "missing $sums: run scripts/package-release.sh first" >&2; exit 1; }
# The tag in the signature is this version's: so must the files be.
check_release "$root/dist/release" "$allow_other_commit"

if command -v minisign >/dev/null; then
    tool=minisign
elif command -v rsign >/dev/null; then
    tool=rsign
else
    echo "error: neither minisign nor rsign is installed (apt install minisign, or cargo install rsign2)" >&2
    exit 1
fi

key=${MINISIGN_SECRET_KEY_FILE:-}
if [ -z "$key" ]; then
    # The secret's contents into a file only this user can read, deleted on exit.
    key=$(mktemp)
    trap 'rm -f "$key"' EXIT
    printf '%s\n' "$MINISIGN_SECRET_KEY" > "$key"
fi

comment="Candela $tag SHA256SUMS"
rm -f "$sig"
case $tool in
    minisign) minisign -S -s "$key" -m "$sums" -x "$sig" -t "$comment" ;;
    # The key has no password (scripts/make-signing-key.sh); rsign must be told.
    rsign) rsign sign -W -s "$key" -x "$sig" -t "$comment" "$sums" ;;
esac

signed_by() { # public key file
    case $tool in
        minisign) minisign -V -q -p "$1" -m "$sums" -x "$sig" ;;
        rsign) rsign verify -q -p "$1" -x "$sig" "$sums" ;;
    esac
}

if $has_pub; then
    signed_by "$pub" || { [ -s "$spare" ] && signed_by "$spare" && echo "Signed with the spare key: this release must bring a new pair of keys."; } || {
        echo "error: the signature doesn't match $pub: the secret key is not the release key's other half" >&2
        rm -f "$sig"
        exit 1
    }
    echo "Signed $sums ($comment); it matches the release key."
else
    echo "warning: signed $sums, but $pub is empty, so builds of this repository don't check signatures yet (commit the public key)" >&2
fi
