#!/bin/sh
# Authenticode-signs Windows programs and libraries in place with osslsigncode, so
# Windows (SmartScreen, Setup's prompt, Task Manager) shows Candela's publisher
# instead of "unknown publisher". scripts/build-windows.sh calls it for each file
# it builds, right after building it: before the game libraries' hashes go into
# the service and before the package goes into Setup, so every copy is the signed
# one.
#
# Needs CANDELA_SIGN_PFX, a PKCS#12 file (.pfx) with the code-signing certificate
# (and its chain) and key, or CANDELA_SIGN_PFX_BASE64, such a file's contents in
# base64 (on disk only while this script runs), and CANDELA_SIGN_PASSWORD, its
# password if it has one. Without a certificate it signs nothing. The release
# workflow gives it the secrets AUTHENTICODE_PFX (base64) and AUTHENTICODE_PASSWORD
# in steps that run nothing else; see docs/develop/releasing.md.
#
# Usage: scripts/authenticode-sign.sh FILE...
#        scripts/authenticode-sign.sh --list LIST
# The second form signs the files named in LIST, one a line (what
# scripts/package-release.sh --stage leaves in dist/to-sign).
# CANDELA_SIGN_TIMESTAMP picks the RFC 3161 timestamp server (default DigiCert's),
# which keeps signatures valid after the certificate expires.
set -eu

if [ -z "${CANDELA_SIGN_PFX:-}${CANDELA_SIGN_PFX_BASE64:-}" ]; then
    echo "Authenticode: no certificate (CANDELA_SIGN_PFX is not set), nothing signed" >&2
    exit 0
fi
if [ "${1:-}" = --list ]; then
    [ $# -eq 2 ] && [ -s "$2" ] || { echo "Authenticode: no list of files to sign (${2:-})" >&2; exit 1; }
    list=$2
    set --
    while IFS= read -r file; do set -- "$@" "$file"; done < "$list"
fi
passfile=""
certificate=""
trap 'rm -f "$passfile" "$certificate"' EXIT
if [ -n "${CANDELA_SIGN_PFX_BASE64:-}" ]; then
    # Only the account may read it (mktemp's mode).
    certificate=$(mktemp)
    printf '%s' "$CANDELA_SIGN_PFX_BASE64" | base64 -d > "$certificate" ||
        { echo "Authenticode: CANDELA_SIGN_PFX_BASE64 is not base64" >&2; exit 1; }
    CANDELA_SIGN_PFX=$certificate
fi
[ -f "$CANDELA_SIGN_PFX" ] || { echo "Authenticode: $CANDELA_SIGN_PFX does not exist" >&2; exit 1; }
command -v osslsigncode >/dev/null || { echo "Authenticode: osslsigncode is not installed" >&2; exit 1; }

timestamp=${CANDELA_SIGN_TIMESTAMP:-http://timestamp.digicert.com}
# The password goes through a file, not the command line, where other processes
# could read it.
passfile=$(mktemp)
printf '%s' "${CANDELA_SIGN_PASSWORD:-}" > "$passfile"

for file in "$@"; do
    signed="$file.signed"
    osslsigncode sign -pkcs12 "$CANDELA_SIGN_PFX" -readpass "$passfile" \
        -n "Candela" -i "https://github.com/${CANDELA_REPOSITORY:-Dragonstone787/candela}" \
        -h sha256 -ts "$timestamp" -in "$file" -out "$signed"
    mv "$signed" "$file"
    # The chain check needs the certificate's root in the system's CA list, which
    # not every code-signing root is: a failure here doesn't undo the signature.
    osslsigncode verify -in "$file" >/dev/null 2>&1 ||
        echo "Authenticode: osslsigncode could not verify the chain of $file (it is signed)" >&2
    echo "Authenticode: signed $file"
done
