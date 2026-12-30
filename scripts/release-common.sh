# Shared by the release scripts (package-release.sh, sign-release.sh,
# publish-release.sh, fetch-macos.sh, package-macos.sh), which source it from the
# repository's top folder: the version, what the working tree holds beyond its
# commit, and the note in dist/release/ of what was packaged.
#
# dist/release/VERSION is that note: one line, `<version> <commit>`, with a third
# word `dirty` when the packages were built with --allow-dirty from files that
# differ from the commit. Signing and publishing check it, so the files of one
# version or commit are never signed or uploaded as another's.

# Sets $version from Cargo.toml; stops when there is none (a tag `v` and a release
# without a version would follow).
read_version() {
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
    if [ -z "$version" ]; then
        echo "error: no version in Cargo.toml (a line version = \"…\" under [workspace.package])" >&2
        exit 1
    fi
}

# Prints the commit checked out; stops outside a git checkout.
head_commit() {
    git rev-parse --verify HEAD 2>/dev/null || {
        echo "error: this folder is not a git checkout with a commit, so a release can't name what it was built from" >&2
        exit 1
    }
}

# Prints what the working tree holds that the commit doesn't: changed, added and
# deleted files, and new files git doesn't ignore.
tree_changes() {
    git status --porcelain 2>/dev/null || true
}

# check_release OUT ALLOW_OTHER_COMMIT: stops unless the packages in OUT are this
# version's ($version), built from the commit checked out (ALLOW_OTHER_COMMIT=true
# only notes another commit), and still the files SHA256SUMS lists. Sets
# $release_commit to the commit they were built from.
check_release() {
    _out=$1
    _allow=$2
    for _f in VERSION SHA256SUMS; do
        [ -f "$_out/$_f" ] || { echo "error: missing $_out/$_f: run scripts/package-release.sh first" >&2; exit 1; }
    done
    _state=""
    read -r _version release_commit _state < "$_out/VERSION" || true
    if [ -z "$_version" ] || [ -z "$release_commit" ]; then
        echo "error: $_out/VERSION doesn't name a version and a commit: run scripts/package-release.sh again" >&2
        exit 1
    fi
    if [ "$_version" != "$version" ]; then
        echo "error: dist/release/ holds the packages of Candela $_version, but Cargo.toml here is version $version: run scripts/package-release.sh again" >&2
        exit 1
    fi
    _head=$(head_commit)
    if [ "$release_commit" != "$_head" ]; then
        if [ "$_allow" = true ]; then
            echo "note: the packages are a build of $release_commit, not of the commit checked out ($_head)" >&2
        else
            echo "error: dist/release/ holds a build of $release_commit, but $_head is checked out: run scripts/package-release.sh again (or pass --allow-other-commit to release that build)" >&2
            exit 1
        fi
    fi
    if [ "$_state" = dirty ]; then
        echo "note: the packages were built with --allow-dirty: from files that differ from commit $release_commit" >&2
    fi
    (cd "$_out" && sha256sum -c --quiet SHA256SUMS) || {
        echo "error: files in $_out are not the ones SHA256SUMS lists: run scripts/package-release.sh again" >&2
        exit 1
    }
}
