#!/bin/sh
# Publishes dist/release/ (from scripts/package-release.sh, signed by
# scripts/sign-release.sh) as the GitHub release v<version>, creating it with the
# notes in docs/releases/v<version>.md. The files of a release that exists already
# are only replaced where GitHub allows it: ours can't be changed once they are
# published. A version with a pre-release part (`0.1.18-nightly.20261211`,
# `0.2.0-rc.1`) is published as a GitHub pre-release.
#
# Before anything is uploaded, dist/release/VERSION must name this version and the
# commit checked out, the files must be the ones SHA256SUMS lists, and a tag
# v<version> that already exists must be of that commit (see
# scripts/release-common.sh). --allow-other-commit publishes a build of another
# commit, under a tag of another commit too.
#
# Usage: scripts/publish-release.sh [--allow-other-commit] [owner/repo]
#        (default repository: the origin remote)
# Needs the GitHub CLI, signed in with access to the repository (GH_TOKEN works).
set -eu

allow_other_commit=false
if [ "${1:-}" = --allow-other-commit ]; then
    allow_other_commit=true
    shift
fi
case ${1:-} in
    -*) echo "usage: $0 [--allow-other-commit] [owner/repo]" >&2; exit 2 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
. "$root/scripts/release-common.sh"
read_version
tag="v$version"
repo=${1:-}
repo_arg=${repo:+--repo "$repo"}
out="$root/dist/release"
notes="$root/docs/releases/$tag.md"
assets="$out/candela-windows-x64.zip $out/Candela-Setup.exe $out/candela-linux-x64.zip $out/SHA256SUMS"
for f in $assets; do
    [ -f "$f" ] || { echo "missing $f: run scripts/package-release.sh first" >&2; exit 1; }
done
# The macOS packages, when scripts/package-release.sh added them (SHA256SUMS lists
# them then).
for f in "$out/candela-macos-arm64.zip" "$out/candela-macos-x64.zip"; do
    if [ -f "$f" ]; then
        assets="$assets $f"
    fi
done
# Builds with the release key only install releases whose SHA256SUMS it signed.
if [ -f "$out/SHA256SUMS.minisig" ]; then
    assets="$assets $out/SHA256SUMS.minisig"
elif grep -q '[^[:space:]]' crates/candela-daemon/release-signing.pub 2>/dev/null; then
    echo "SHA256SUMS is not signed, and Candela installs only signed updates: run scripts/sign-release.sh first" >&2
    exit 1
fi

# These files are this version's, built from the commit checked out, and unchanged.
check_release "$out" "$allow_other_commit"
# Every package that goes up is one SHA256SUMS lists: the updater installs no other.
for f in $assets; do
    name=${f##*/}
    case $name in SHA256SUMS | SHA256SUMS.minisig) continue ;; esac
    grep -q "  $name\$" "$out/SHA256SUMS" || {
        echo "error: SHA256SUMS doesn't list $name: run scripts/package-release.sh again" >&2
        exit 1
    }
done
# A tag that is already there names a commit: the one these packages were built
# from, or they would be published as another commit's. ({owner}/{repo}: gh fills
# in the origin remote's.)
slug=$repo
[ -n "$slug" ] || slug='{owner}/{repo}'
# A missing tag fails, and some gh versions print the error to stdout: keep
# nothing then.
tag_commit=$(gh api "repos/$slug/commits/$tag" --jq .sha 2>/dev/null) || tag_commit=
if [ -n "$tag_commit" ] && [ "$tag_commit" != "$release_commit" ]; then
    if $allow_other_commit; then
        echo "note: tag $tag is commit $tag_commit, the packages are a build of $release_commit" >&2
    else
        echo "error: tag $tag is commit $tag_commit, but the packages are a build of $release_commit: check out the tag's commit and run scripts/package-release.sh again (or pass --allow-other-commit)" >&2
        exit 1
    fi
fi

# shellcheck disable=SC2086
if gh release view "$tag" $repo_arg >/dev/null 2>&1; then
    if [ "$(gh api "repos/$slug/releases/tags/$tag" --jq .immutable 2>/dev/null)" = true ]; then
        echo "error: $tag is published, and its files can't be changed any more: publish a new version" >&2
        exit 1
    fi
    gh release upload "$tag" $assets --clobber $repo_arg
    # Releases before the installer had the bare program; Candela-Setup.exe replaces it.
    if gh release view "$tag" --json assets --jq '.assets[].name' $repo_arg | grep -qx candela.exe; then
        gh release delete-asset "$tag" candela.exe --yes $repo_arg
    fi
    echo "Replaced the files of $tag"
else
    [ -f "$notes" ] || { echo "write the release notes in $notes first" >&2; exit 1; }
    case $version in
        *-*) pre=--prerelease ;;
        *) pre= ;;
    esac
    gh release create "$tag" $assets --title "Candela $version" --notes-file "$notes" \
        --target "$release_commit" $pre $repo_arg
    echo "Published $tag"
fi
