#!/bin/sh
# Builds the release packages into dist/release/:
#   candela-windows-x64.zip  candela.exe, candelaw.exe, the tray app candela-app.exe
#                            with WebView2Loader.dll, the uninstaller uninstall.exe,
#                            the game libraries (Razer Chroma, Logitech, LightFX)
#                            for 64- and 32-bit games, the audio
#                            plugin for the microphone effects (candela_apo.dll),
#                            the PawnIO modules (RAM lighting, CPU temperature),
#                            X870E-LCD-Tool's patcher x870e-lcd-patcher.exe (GPL,
#                            a separate program, with its licence and notice), the
#                            source of the modules and the patcher, which their
#                            licences ask for (so every copy of the package and of
#                            Setup carries it, and no release file of its own does)
#                            and the third-party licences (the package the updater
#                            installs on Windows)
#   Candela-Setup.exe        the Windows installer: that package and its uninstaller
#                            in one program (app/candela-setup)
#   candela-linux-x64.zip    candela and candelaw for Linux (x86_64), with the
#                            third-party licences; they need glibc 2.35 at most
#                            (scripts/check-glibc.py)
#   candela-macos-arm64.zip  candela and candelaw for macOS on Apple silicon and on
#   candela-macos-x64.zip    Intel, when dist/macos/ has them: they are built on
#                            GitHub's macOS runner (scripts/package-macos.sh in
#                            .github/workflows/macos.yml) and downloaded with
#                            scripts/fetch-macos.sh; they must be builds of this
#                            version and of the commit checked out
#                            (--allow-other-macos takes another commit's).
#                            CANDELA_MACOS=required fails without them.
#   SHA256SUMS               checksums of all of them (the updater checks them)
#   VERSION                  the version and commit they are builds of, which
#                            scripts/sign-release.sh and scripts/publish-release.sh
#                            check before they act (see scripts/release-common.sh)
#
# A release is a build of one commit: the script stops when the working tree holds
# anything else (changed files, or new files git doesn't ignore). --allow-dirty
# builds it anyway and says so in VERSION; the release workflow uses it for a
# nightly, whose version it writes into Cargo.toml.
#
# The programs' build paths (this folder's and cargo's) are replaced by /candela
# and /cargo in them, so a release doesn't carry the builder's folder names.
#
# Usage: scripts/package-release.sh [--allow-dirty] [--allow-other-macos]
#                                   [--stage libraries|programs|setup|finish]
# Then sign SHA256SUMS (scripts/sign-release.sh) and publish with
# scripts/publish-release.sh, or let the release workflow do all of it. With
# CANDELA_SIGN_PFX set, the Windows programs are Authenticode-signed as they are
# built (see scripts/authenticode-sign.sh).
#
# --stage does the same in four runs, one after the other, so that signing can be a
# step of its own between them, whose secrets no build ever sees (the release
# workflow). Each of the first three leaves the files to sign in dist/to-sign:
#   libraries   the checks, and the libraries whose hashes go into the service
#   programs    the Windows programs (with the libraries as they are by then), Linux
#   setup       the packages, and Candela-Setup.exe around the Windows one
#   finish      macOS, the last checks, SHA256SUMS and VERSION
# Nothing is signed by the stages themselves, and without a signing step between
# them they make what a run without --stage makes.
set -eu

# The files of the Windows package (and so of what Candela-Setup.exe installs), from
# dist/windows/ where scripts/build-windows.sh puts them. The package also gets a
# README.txt. All at the top level: the updater and the installer ignore subfolders.
# The updater installs every file of the package, so updates replace uninstall.exe
# too.
windows_files="candela.exe candelaw.exe candela-app.exe WebView2Loader.dll WebView2Loader-LICENSE.txt
    uninstall.exe candela-chroma64.dll candela-chroma32.dll candela-logiled64.dll candela-logiled32.dll
    candela-lightfx64.dll candela-lightfx32.dll candela_apo.dll
    SmbusPIIX4.bin AMDFamily17.bin IntelMSR.bin LpcIO.bin Nvidia.bin
    PawnIO-Modules-COPYING.txt PawnIO-Modules-SOURCE.txt PawnIO-Modules-source.tar.gz
    x870e-lcd-patcher.exe x870e-lcd-patcher-COPYING.txt x870e-lcd-patcher-NOTICE.txt
    x870e-lcd-patcher-source.tar.gz
    THIRD-PARTY-LICENSES.txt LICENSE.txt NOTICE.txt"

allow_dirty=false
allow_other_macos=false
stage=all
usage="usage: $0 [--allow-dirty] [--allow-other-macos] [--stage libraries|programs|setup|finish]"
while [ $# -gt 0 ]; do
    case $1 in
        --allow-dirty) allow_dirty=true ;;
        --allow-other-macos) allow_other_macos=true ;;
        --stage)
            shift
            case ${1:-} in
                libraries | programs | setup | finish) stage=$1 ;;
                *) echo "$usage" >&2; exit 2 ;;
            esac ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
    shift
done
# Whether this run does the part named (all of them without --stage).
does() { [ "$stage" = all ] || [ "$stage" = "$1" ]; }
# Only the signing script gets the certificate, never a build (cargo runs the build
# scripts of every crate): scripts/build-windows.sh passes it on.
sign_pfx=${CANDELA_SIGN_PFX:-}
sign_password=${CANDELA_SIGN_PASSWORD:-}
unset CANDELA_SIGN_PFX CANDELA_SIGN_PASSWORD
build_windows() {
    CANDELA_SIGN_PFX="$sign_pfx" CANDELA_SIGN_PASSWORD="$sign_password" scripts/build-windows.sh "$@"
}

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
. "$root/scripts/release-common.sh"
read_version
head=$(head_commit)
out="$root/dist/release"

# Only what the commit holds is built, before anything is deleted or built.
state=""
changes=$(tree_changes)
if [ -n "$changes" ]; then
    if $allow_dirty; then
        state=dirty
        echo "note: building from files that differ from commit $head (--allow-dirty):" >&2
        echo "$changes" >&2
    else
        echo "error: the working tree differs from commit $head, so the packages wouldn't be a build of it:" >&2
        echo "$changes" >&2
        echo "Commit (or remove) these first, or pass --allow-dirty to build them as they are." >&2
        exit 1
    fi
fi
# A stage goes on from the one before it, of the same commit.
if [ "$stage" != all ]; then
    [ -z "$sign_pfx" ] || {
        echo "error: --stage signs nothing: sign the files in dist/to-sign after each stage (scripts/authenticode-sign.sh --list)" >&2
        exit 1
    }
    case $stage in
        libraries) before="" ;;
        programs) before=libraries ;;
        setup) before=programs ;;
        finish) before=setup ;;
    esac
    done_file="$root/dist/stage"
    if [ -n "$before" ] && [ "$(cat "$done_file" 2>/dev/null)" != "$before $version $head" ]; then
        echo "error: scripts/package-release.sh --stage $before must run first, for commit $head" >&2
        exit 1
    fi
    mkdir -p "$root/dist"
    rm -f "$done_file" "$root/dist/to-sign"
    CANDELA_SIGN_LIST="$root/dist/to-sign"
    export CANDELA_SIGN_LIST
fi
if does libraries; then
    rm -rf "$out"
    mkdir -p "$out"
fi

# macOS, checked before the long build: this version's packages, or none.
macos_dir="$root/dist/macos"
macos=""
if ! does libraries && ! does finish; then
    :
elif [ -f "$macos_dir/VERSION" ]; then
    read -r macos_version macos_commit < "$macos_dir/VERSION"
    if [ "$macos_version" != "$version" ]; then
        echo "error: dist/macos/ holds the macOS packages of Candela $macos_version, not $version: run scripts/fetch-macos.sh again, or delete dist/macos/ to release without them" >&2
        exit 1
    fi
    if [ "$macos_commit" != "$head" ]; then
        if $allow_other_macos; then
            echo "note: the macOS packages are a build of $macos_commit, not of HEAD ($head) (--allow-other-macos)" >&2
        else
            echo "error: dist/macos/ holds a build of $macos_commit, not of the commit checked out ($head): run the macOS workflow for it and scripts/fetch-macos.sh again, delete dist/macos/ to release without macOS packages, or pass --allow-other-macos to take these" >&2
            exit 1
        fi
    fi
    macos="candela-macos-arm64.zip candela-macos-x64.zip"
    for f in $macos; do
        [ -f "$macos_dir/$f" ] || { echo "error: dist/macos/$f is missing: run scripts/fetch-macos.sh again" >&2; exit 1; }
    done
elif [ "${CANDELA_MACOS:-}" = required ]; then
    echo "error: no macOS packages in dist/macos/ (scripts/fetch-macos.sh downloads them)" >&2
    exit 1
else
    echo "No macOS packages in dist/macos/ (scripts/fetch-macos.sh downloads them): this release has none."
fi

# The builder's folder names stay out of the programs (panic messages and debug
# paths name source files): this folder becomes /candela, cargo's /cargo. Only
# here, for the release's builds; RUSTFLAGS takes no folder names with spaces.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
case "$root$cargo_home" in
    *[[:space:]]*)
        echo "note: a build folder's name has a space in it, so the programs keep their build paths" >&2 ;;
    *)
        RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/candela --remap-path-prefix=$cargo_home=/cargo"
        export RUSTFLAGS ;;
esac

# Windows (cross-compiled with MinGW; also fetches the PawnIO module and builds
# X870E-LCD-Tool's patcher).
case $stage in
    all) build_windows ;;
    libraries | programs) build_windows --stage "$stage" ;;
esac

# Linux.
target_dir=${CARGO_TARGET_DIR:-target}
if does programs; then
cargo build --release --locked -p candela-daemon
mkdir -p "$root/dist/linux"
cp "$target_dir/release/candela" "$target_dir/release/candelaw" "$root/dist/linux/"
# They must start on glibc 2.35 (Ubuntu 22.04, Debian 12) as the guide says: the two
# newer functions Rust's library only tries lose their version, anything else that
# asks for more stops the release.
python3 "$root/scripts/check-glibc.py" --fix "$root/dist/linux/candela" "$root/dist/linux/candelaw"
cp "$root/dist/windows/THIRD-PARTY-LICENSES.txt" "$root/dist/linux/"
cp "$root/LICENSE" "$root/dist/linux/LICENSE.txt"
cp "$root/NOTICE" "$root/dist/linux/NOTICE.txt"
fi

if does setup; then
python3 - "$root" "$out" "$version" "$windows_files" <<'PY'
import os, sys, zipfile
root, out, version, windows_files = sys.argv[1:5]
windows_readme = (
    f"Candela {version}\n\n"
    "Start candela-app.exe. It puts an icon in the taskbar, starts the service and shows\n"
    "Candela in its own window. `candela install` starts both when you sign in.\n"
    "Candela looks for updates by itself (Settings > Updates).\n"
)
linux_readme = (
    f"Candela {version}\n\n"
    "Install it as described on https://candelapc.com/docs/install-linux/: a folder of\n"
    "its own for the programs, access to your devices, and a service that starts Candela\n"
    "when you sign in. Then `candela open` shows Candela's page in your browser.\n"
    "Candela looks for updates by itself (Settings > Updates).\n"
)
def pack(name, folder, files, modes, readme):
    path = os.path.join(out, name)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in files:
            info = zipfile.ZipInfo(f"candela/{f}", date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = (modes.get(f, 0o644) & 0xFFFF) << 16
            with open(os.path.join(folder, f), "rb") as src:
                z.writestr(info, src.read())
        info = zipfile.ZipInfo("candela/README.txt", date_time=(2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        z.writestr(info, readme)
    print("packed", path)
win = os.path.join(root, "dist", "windows")
pack("candela-windows-x64.zip", win, windows_files.split(), {}, windows_readme)
lin = os.path.join(root, "dist", "linux")
pack("candela-linux-x64.zip", lin, ["candela", "candelaw", "THIRD-PARTY-LICENSES.txt", "LICENSE.txt", "NOTICE.txt"], {"candela": 0o755, "candelaw": 0o755}, linux_readme)
PY

# The installer, around the Windows package just made.
build_windows --setup "$out/candela-windows-x64.zip" "$out/Candela-Setup.exe"
fi

if [ "$stage" != all ] && [ "$stage" != finish ]; then
    echo "$stage $version $head" > "$done_file"
    echo "Stage $stage of Candela $version is done; the files to sign are in dist/to-sign."
    exit 0
fi

for f in $macos; do
    cp "$macos_dir/$f" "$out/"
done

# The build took a while: the packages are still a build of the commit and the
# files it started from.
now=$(head_commit)
if [ "$now" != "$head" ]; then
    echo "error: commit $now was checked out while $head was being built: run scripts/package-release.sh again" >&2
    exit 1
fi
if [ -z "$state" ] && [ -n "$(tree_changes)" ]; then
    echo "error: files changed while the packages were being built:" >&2
    tree_changes >&2
    echo "Run scripts/package-release.sh again." >&2
    exit 1
fi

# shellcheck disable=SC2086
(cd "$out" && sha256sum candela-windows-x64.zip Candela-Setup.exe candela-linux-x64.zip $macos > SHA256SUMS)
# What these packages are, for the scripts that sign and publish them.
echo "$version $head${state:+ $state}" > "$out/VERSION"
echo "Candela $version packages:"
ls -l "$out"
