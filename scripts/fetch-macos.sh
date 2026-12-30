#!/bin/sh
# Downloads the macOS packages (candela-macos-arm64.zip, candela-macos-x64.zip and
# their VERSION file) from a run of the macOS workflow (.github/workflows/macos.yml,
# on its own or inside the release workflow) into dist/macos/, where
# scripts/package-release.sh adds them to the release and to SHA256SUMS.
#
# Only a run that succeeded, of the commit checked out: a release's packages are all
# builds of one commit, and a failed run's packages were never tested.
# --allow-other-commit takes a successful run of another commit (then
# scripts/package-release.sh needs --allow-other-macos).
#
# Usage: scripts/fetch-macos.sh [--allow-other-commit] [RUN-ID | BRANCH]
#   RUN-ID  that run (the number in its address, …/actions/runs/<id>)
#   BRANCH  the newest successful run of the macOS workflow on that branch for the
#           commit checked out
#   (none)  the same, on the branch checked out
# Needs the GitHub CLI, signed in with access to the repository. Start a run with
#   gh workflow run macos.yml --ref <branch>
set -eu

allow_other_commit=false
if [ "${1:-}" = --allow-other-commit ]; then
    allow_other_commit=true
    shift
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
. "$root/scripts/release-common.sh"
read_version
head=$(head_commit)
which=${1:-$(git branch --show-current)}
case $which in
    "" | -*) echo "usage: $0 [--allow-other-commit] [RUN-ID | BRANCH]" >&2; exit 2 ;;
    *[!0-9]*)
        if $allow_other_commit; then
            run=$(gh run list --workflow macos.yml --branch "$which" --status success --limit 1 \
                --json databaseId --jq '.[0].databaseId // empty')
        else
            run=$(gh run list --workflow macos.yml --branch "$which" --status success --commit "$head" \
                --limit 1 --json databaseId --jq '.[0].databaseId // empty')
        fi
        [ -n "$run" ] || {
            if $allow_other_commit; then
                echo "no successful run of the macOS workflow on $which" >&2
            else
                echo "no successful run of the macOS workflow on $which for the commit checked out ($head): push it and start one with gh workflow run macos.yml --ref $which" >&2
            fi
            exit 1
        }
        ;;
    *)
        run=$which
        read -r conclusion run_commit <<RUN
$(gh run view "$run" --json conclusion,headSha --jq '"\(.conclusion // "" | if . == "" then "unfinished" else . end) \(.headSha)"')
RUN
        if [ "$conclusion" != success ]; then
            echo "run $run did not succeed ($conclusion): its packages are not released" >&2
            exit 1
        fi
        if [ "$run_commit" != "$head" ] && ! $allow_other_commit; then
            echo "run $run built commit $run_commit, not the commit checked out ($head): start a run for it, or pass --allow-other-commit" >&2
            exit 1
        fi
        ;;
esac

out="$root/dist/macos"
rm -rf "$out"
mkdir -p "$out"
echo "Downloading the macOS packages of run $run"
gh run download "$run" --name candela-macos --dir "$out"
[ -f "$out/VERSION" ] || { rm -rf "$out"; echo "run $run has no macOS packages" >&2; exit 1; }
read -r got commit < "$out/VERSION"
# The packages say themselves what they are builds of.
if [ "$commit" != "$head" ] && ! $allow_other_commit; then
    rm -rf "$out"
    echo "the packages of run $run are a build of $commit, not of the commit checked out ($head)" >&2
    exit 1
fi
echo "Candela $got for macOS, built from $commit:"
ls -l "$out"
if [ "$got" != "$version" ]; then
    echo "warning: Cargo.toml here is version $version; scripts/package-release.sh only takes packages of the same version" >&2
fi
if [ "$commit" != "$head" ]; then
    echo "warning: built from $commit, not the commit checked out ($head); scripts/package-release.sh takes them only with --allow-other-macos" >&2
fi
