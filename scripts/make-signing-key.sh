#!/bin/sh
# Makes Candela's release signing key pair (minisign; or rsign2, `cargo install
# rsign2`) and says what to commit and what to store as a GitHub secret. Run it
# once, on a computer you trust. The secret key never goes into the repository.
#
# The key is made without a password, so the release workflow can sign without
# anyone typing one; it lives only in the repository's secrets and in your backup.
#
# Usage: scripts/make-signing-key.sh [FOLDER]
#        (default: ~/.candela-signing, outside the repository)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:-$HOME/.candela-signing}
case $(cd "$(dirname "$dir")" 2>/dev/null && pwd)/ in
    "$root"/*) echo "error: keep the secret key outside the repository ($root)" >&2; exit 1 ;;
esac
pub="$dir/release-signing.pub"
sec="$dir/release-signing.key"
if [ -e "$sec" ]; then
    echo "error: $sec exists already; move it away first if you really mean to replace the release key" >&2
    exit 1
fi
mkdir -p "$dir"
chmod 700 "$dir"

if command -v minisign >/dev/null; then
    minisign -G -W -p "$pub" -s "$sec"
elif command -v rsign >/dev/null; then
    # rsign2 0.7 makes another kind of key (SLH-DSA) unless told; older ones know no -E.
    ed25519=
    if rsign generate --help | grep -q -- --ed25519; then ed25519=-E; fi
    rsign generate -W $ed25519 -p "$pub" -s "$sec"
else
    echo "error: install minisign (apt install minisign, winget install jedisct1.minisign, brew install minisign) or rsign2 (cargo install rsign2)" >&2
    exit 1
fi
chmod 600 "$sec"
# Candela checks Ed25519 signatures (minisign's kind; its keys start with RW) only.
if ! sed -n 2p "$pub" | grep -q '^RW'; then
    echo "error: $pub is not an Ed25519 key, so no Candela could check what it signs; delete $dir and use another tool" >&2
    exit 1
fi

cat <<EOF

Made the release signing key pair in $dir.

1. Commit the public key, so builds check every update's signature against it:

     cp "$pub" "$root/crates/candela-daemon/release-signing.pub"

   From the first release built with it on, Candela installs only updates whose
   SHA256SUMS this key signed. Releases before it don't have the key, so they keep
   installing the next release on checksums alone, the way they do today.

2. Store the secret key as the repository secret MINISIGN_SECRET_KEY, which the
   release workflow signs SHA256SUMS with (once the public key is committed, a
   release without the secret fails instead of publishing):

     gh secret set MINISIGN_SECRET_KEY < "$sec"

3. Keep a copy of $sec somewhere safe and offline, such as a password manager,
   then delete it here. Whoever holds it can sign updates that every Candela
   installs. If it is lost, installed copies can't take updates signed with a new
   key: they would need Candela-Setup.exe of a release built with the new key.
EOF
