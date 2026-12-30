# Sourced by scripts/build-windows.sh from the repository's top folder:
# X870E-LCD-Tool's patcher (https://github.com/FireRat666/X870E-LCD-Tool,
# GPL-3.0-or-later), which the Windows package ships as a separate program beside
# candela.exe (x870e-lcd-patcher.exe). Candela runs it, unchanged, to make the
# X870E Extreme LCD's streaming firmware (crates/candela-daemon/src/lcd/firmware_patch.rs);
# none of its code goes into Candela's own programs.
#
# Pinned to one commit of the project. The patcher crate is built from it with the
# project's own Cargo.lock (--locked), cross-compiled like Candela, and that commit's
# source goes into the package beside the program, as x870e-lcd-patcher-source.tar.gz
# (the GPL's Corresponding Source): whoever has the program has its source too, also
# when they pass Candela-Setup.exe on.
#
# Renewing the pin: a new commit can change the patch, and the service only takes
# the patcher's output when its SHA-256 is the one in
# docs/protocols/asus-rog-lcd-firmware.md (section 12.1, pinned in
# candela_lcd's asus_rog_lcd::firmware::PATCHER_OUTPUT_SHA256). Check the new
# commit's output for ASUS's 0109 first.

# The project and the commit: main's head on 2026-12-19, the commit the
# description's reader read the patcher's source at (section 15). Which release tag
# carries the Linux patcher the description hashes wasn't checked against it (an
# open question there, 14.15); the service's check of the output's SHA-256 holds
# whatever the commit builds.
x870e_repo=https://github.com/FireRat666/X870E-LCD-Tool.git
x870e_commit=7215fa5e53845906d90a4d67b7c7506d21d38cea
# The crate (its folder in the project's workspace) and its program.
x870e_crate=x870e-lcd-patcher
# Its source in the package. The name stays the same when the pin moves, so an update
# replaces the file; the folder inside it names the commit.
x870e_source_name=x870e-lcd-patcher-source.tar.gz

# x870e_fetch: sets $x870e_src to a checkout of exactly the pinned commit, kept in
# Candela's cache folder (outside the repository): fetched once, and fetched again
# when the copy there is anything else.
x870e_fetch() {
    x870e_src="${XDG_CACHE_HOME:-$HOME/.cache}/candela-x870e-lcd-tool/$x870e_commit"
    if [ -d "$x870e_src/.git" ] &&
        [ "$(git -C "$x870e_src" rev-parse --verify HEAD 2>/dev/null)" = "$x870e_commit" ] &&
        [ -z "$(git -C "$x870e_src" status --porcelain --untracked-files=all --ignored=no)" ]; then
        return 0
    fi
    echo "Fetching X870E-LCD-Tool at $x870e_commit into $x870e_src..."
    rm -rf "$x870e_src"
    mkdir -p "$x870e_src"
    git -C "$x870e_src" init -q
    git -C "$x870e_src" fetch -q --depth 1 "$x870e_repo" "$x870e_commit"
    git -C "$x870e_src" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD
    if [ "$(git -C "$x870e_src" rev-parse --verify HEAD)" != "$x870e_commit" ]; then
        echo "error: X870E-LCD-Tool's checkout isn't commit $x870e_commit" >&2
        exit 1
    fi
    # The build takes the project's own lock file (--locked), and the source
    # archive must hold it.
    git -C "$x870e_src" ls-files --error-unmatch Cargo.lock >/dev/null 2>&1 || {
        echo "error: X870E-LCD-Tool's commit $x870e_commit has no Cargo.lock, so the patcher can't be built --locked" >&2
        exit 1
    }
}

# x870e_licence: prints the path of the project's licence text (the GPL), and
# stops when there is none.
x870e_licence() {
    for _name in LICENSE LICENSE.md LICENSE.txt COPYING COPYING.md COPYING.txt; do
        if [ -f "$x870e_src/$_name" ] && grep -q "GNU GENERAL PUBLIC LICENSE" "$x870e_src/$_name" &&
            grep -q "Version 3" "$x870e_src/$_name"; then
            echo "$x870e_src/$_name"
            return 0
        fi
    done
    echo "error: no GPL-3.0 licence text at the top of X870E-LCD-Tool's commit $x870e_commit" >&2
    exit 1
}

# x870e_source_archive OUT: writes the pinned commit's source, as git has it (its
# Cargo.lock among it), to OUT/$x870e_source_name. The same bytes every time for
# the same commit (git archive's dates are the commit's; gzip without a name or
# time).
x870e_source_archive() {
    x870e_fetch
    git -C "$x870e_src" archive --format=tar --prefix="X870E-LCD-Tool-$x870e_commit/" "$x870e_commit" |
        gzip -n -9 > "$1/$x870e_source_name"
    tar -tzf "$1/$x870e_source_name" | grep -qx "X870E-LCD-Tool-$x870e_commit/Cargo.lock" || {
        echo "error: $1/$x870e_source_name has no Cargo.lock" >&2
        exit 1
    }
}
