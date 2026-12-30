#!/bin/sh
# Cross-compiles Candela for Windows (x86_64) on Ubuntu/Debian without root:
# fetches the MinGW-w64 toolchain packages once into a cache folder, then builds
# candela.exe, candelaw.exe, the tray app candela-app.exe (with the WebView2 loader
# it needs) and the uninstaller uninstall.exe (app/candela-setup without a package)
# into dist/windows/, next to the signed PawnIO modules (LGPL-2.1, from
# PawnIO.Modules) that RAM lighting (SmbusPIIX4.bin), the CPU temperature
# (AMDFamily17.bin on AMD, IntelMSR.bin on Intel), the motherboard's fan headers
# and sensors (LpcIO.bin) and an NVIDIA card's hot spot and memory temperatures
# (Nvidia.bin) need, and the game libraries that games load in place of a
# maker's: for Razer Chroma (crates/candela-chroma) candela-chroma64.dll, for
# Logitech's LED SDK (crates/candela-logiled) candela-logiled64.dll and for
# Alienware's LightFX (crates/candela-lightfx) candela-lightfx64.dll, each also as
# …32.dll for 32-bit games (built with the
# 32-bit MinGW-w64 toolchain, fetched the same way), and Candela's audio plugin for
# the microphone effects (crates/candela-apo): candela_apo.dll, which the service
# copies into Program Files for Windows' audio engine when the user adds the
# effects to a microphone, and X870E-LCD-Tool's patcher x870e-lcd-patcher.exe
# (GPL-3.0-or-later, built unchanged from a pinned commit of the project, see
# scripts/x870e-patcher.sh), a separate program the service runs to make the X870E
# Extreme LCD's streaming firmware, with its licence and notice. The source of the
# PawnIO modules and of the patcher, which their licences ask for, goes beside them.
#
# Usage: scripts/build-windows.sh [--stage libraries|programs] [cargo build options for the service]
#        scripts/build-windows.sh --setup PACKAGE.zip OUT.exe
# The second form builds the installer (app/candela-setup) around a Windows package
# made by scripts/package-release.sh: Candela-Setup.exe, with the package and the
# package's uninstaller embedded (so Setup and updates leave the same uninstall.exe).
# Honours CARGO_TARGET_DIR. With CANDELA_SIGN_PFX (and CANDELA_SIGN_PASSWORD) set,
# every program and library built here is Authenticode-signed right after it is
# built (scripts/authenticode-sign.sh); without them nothing is signed.
#
# With CANDELA_SIGN_LIST (a file) set instead, nothing is signed here: the files to
# sign are added to that list, one a line, for a signing step of its own between
# two builds (scripts/package-release.sh --stage). `--stage libraries` stops where
# the libraries must be signed, before their hashes go into the service, and
# `--stage programs` goes on from there with the libraries as they then are.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
caller=$(pwd)
cache=${CANDELA_MINGW_CACHE:-"${XDG_CACHE_HOME:-$HOME/.cache}/candela-mingw"}
mingw="$cache/root/usr"

if [ ! -x "$mingw/bin/x86_64-w64-mingw32-gcc-win32" ]; then
    echo "Fetching the MinGW-w64 toolchain into $cache (once)..."
    mkdir -p "$cache/debs"
    (cd "$cache/debs" && apt-get download \
        gcc-mingw-w64-x86-64-win32 gcc-mingw-w64-x86-64-win32-runtime gcc-mingw-w64-base \
        binutils-mingw-w64-x86-64 mingw-w64-x86-64-dev mingw-w64-common)
    for deb in "$cache"/debs/*.deb; do dpkg -x "$deb" "$cache/root"; done
fi
# windres (the tray app's icon, manifest and version) preprocesses with
# x86_64-w64-mingw32-gcc, a name the packages' alternatives would create; dpkg -x
# skips those.
[ -e "$mingw/bin/x86_64-w64-mingw32-gcc" ] ||
    ln -s x86_64-w64-mingw32-gcc-win32 "$mingw/bin/x86_64-w64-mingw32-gcc"

rustup target add x86_64-pc-windows-gnu >/dev/null

# rustc calls x86_64-w64-mingw32-dlltool from PATH for raw-dylib imports.
export PATH="$mingw/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$mingw/bin/x86_64-w64-mingw32-gcc-win32"
export CC_x86_64_pc_windows_gnu="$mingw/bin/x86_64-w64-mingw32-gcc-win32"
export AR_x86_64_pc_windows_gnu="$mingw/bin/x86_64-w64-mingw32-ar"

cd "$root"
target_dir=${CARGO_TARGET_DIR:-target}
# Authenticode signatures, only with a certificate (see the notes above). Only the
# signing script gets it: cargo runs the build scripts of every crate, which could
# read it from the environment.
sign_pfx=${CANDELA_SIGN_PFX:-}
sign_password=${CANDELA_SIGN_PASSWORD:-}
unset CANDELA_SIGN_PFX CANDELA_SIGN_PASSWORD
sign() {
    if [ -n "${CANDELA_SIGN_LIST:-}" ]; then
        for file in "$@"; do
            case $file in /*) echo "$file" ;; *) echo "$root/$file" ;; esac >> "$CANDELA_SIGN_LIST"
        done
    elif [ -n "$sign_pfx" ]; then
        CANDELA_SIGN_PFX="$sign_pfx" CANDELA_SIGN_PASSWORD="$sign_password" \
            sh "$root/scripts/authenticode-sign.sh" "$@"
    fi
}

if [ "${1:-}" = --setup ]; then
    [ $# -eq 3 ] || { echo "usage: $0 --setup PACKAGE.zip OUT.exe" >&2; exit 2; }
    # Paths as the caller meant them (build.rs needs the package's absolute path).
    case $2 in /*) package=$2 ;; *) package="$caller/$2" ;; esac
    case $3 in /*) setup_out=$3 ;; *) setup_out="$caller/$3" ;; esac
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
    # Never a package of another version inside this version's Setup.
    python3 - "$package" "$version" <<'PY'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
names = z.namelist()
readme = z.read("candela/README.txt").decode() if "candela/README.txt" in names else ""
first = (readme.splitlines() or [""])[0]
if "candela/candela.exe" not in names or first != "Candela " + sys.argv[2]:
    sys.exit(f"{sys.argv[1]} is not the Windows package of Candela {sys.argv[2]} ({first!r})")
PY
    setup_manifest=app/candela-setup/Cargo.toml
    release="$target_dir/x86_64-pc-windows-gnu/release"
    mkdir -p "$release"
    uninstaller="$(cd "$release" && pwd)/candela-uninstaller.exe"
    # 1. The uninstaller: the package's own (the same file updates install), or for
    #    a package without one, the program built without a package.
    if ! python3 - "$package" "$uninstaller" <<'PY'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
if "candela/uninstall.exe" not in z.namelist():
    sys.exit(1)
open(sys.argv[2], "wb").write(z.read("candela/uninstall.exe"))
PY
    then
        [ -z "${CANDELA_SIGN_LIST:-}" ] || {
            echo "error: $package has no uninstall.exe, which would have to be signed before it goes into Setup" >&2
            exit 1
        }
        (unset CANDELA_SETUP_PAYLOAD CANDELA_SETUP_UNINSTALLER
         cargo build --release --locked --target x86_64-pc-windows-gnu \
            --manifest-path "$setup_manifest" --target-dir "$target_dir")
        cp "$release/candela-setup.exe" "$uninstaller"
        sign "$uninstaller"
    fi
    # 2. Setup: the same program with the package and the uninstaller inside.
    CANDELA_SETUP_PAYLOAD="$package" CANDELA_SETUP_UNINSTALLER="$uninstaller" \
        cargo build --release --locked --target x86_64-pc-windows-gnu \
        --manifest-path "$setup_manifest" --target-dir "$target_dir"
    python3 "$root/scripts/check-imports.py" "$release/candela-setup.exe"
    cp "$release/candela-setup.exe" "$setup_out"
    sign "$setup_out"
    echo "Built: $setup_out (Candela $version)"
    exit 0
fi

# Which part to build: all of it, or one side of where the libraries are signed.
stage=all
if [ "${1:-}" = --stage ]; then
    case ${2:-} in
        libraries | programs) stage=$2 ;;
        *) echo "usage: $0 --stage libraries|programs" >&2; exit 2 ;;
    esac
    shift 2
fi

# The game libraries (the service puts copies where games look for the makers'),
# first: 64-bit, then 32-bit with the 32-bit toolchain, fetched once like the 64-bit
# one. The service is built with their SHA-256, and only ever copies files with
# exactly those hashes into Windows' system folders.
chroma64="$target_dir/x86_64-pc-windows-gnu/release/candela_chroma.dll"
chroma32="$target_dir/i686-pc-windows-gnu/release/candela_chroma.dll"
logiled64="$target_dir/x86_64-pc-windows-gnu/release/candela_logiled.dll"
logiled32="$target_dir/i686-pc-windows-gnu/release/candela_logiled.dll"
lightfx64="$target_dir/x86_64-pc-windows-gnu/release/candela_lightfx.dll"
lightfx32="$target_dir/i686-pc-windows-gnu/release/candela_lightfx.dll"
# The audio plugin (crates/candela-apo), below.
apo="$target_dir/x86_64-pc-windows-gnu/release/candela_apo.dll"
if [ "$stage" != programs ]; then
cargo build --release --locked --target x86_64-pc-windows-gnu \
    -p candela-chroma -p candela-logiled -p candela-lightfx
if [ ! -x "$mingw/bin/i686-w64-mingw32-gcc-win32" ]; then
    echo "Fetching the 32-bit MinGW-w64 toolchain into $cache (once)..."
    mkdir -p "$cache/debs-i686"
    (cd "$cache/debs-i686" && apt-get download \
        gcc-mingw-w64-i686-win32 gcc-mingw-w64-i686-win32-runtime \
        binutils-mingw-w64-i686 mingw-w64-i686-dev)
    for deb in "$cache"/debs-i686/*.deb; do dpkg -x "$deb" "$cache/root"; done
fi
# windres again: the Logitech library carries version numbers.
[ -e "$mingw/bin/i686-w64-mingw32-gcc" ] ||
    ln -s i686-w64-mingw32-gcc-win32 "$mingw/bin/i686-w64-mingw32-gcc"
rustup target add i686-pc-windows-gnu >/dev/null
CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER="$mingw/bin/i686-w64-mingw32-gcc-win32" \
CC_i686_pc_windows_gnu="$mingw/bin/i686-w64-mingw32-gcc-win32" \
AR_i686_pc_windows_gnu="$mingw/bin/i686-w64-mingw32-ar" \
    cargo build --release --locked --target i686-pc-windows-gnu \
    -p candela-chroma -p candela-logiled -p candela-lightfx
# Logitech's loaders read the library's version numbers; its build script only warns
# when it can't add them.
for dll in "$logiled64" "$logiled32"; do
    "$mingw/bin/x86_64-w64-mingw32-objdump" -h "$dll" | grep -q '\.rsrc' || {
        echo "error: $dll has no version numbers (windres failed?)" >&2
        exit 1
    }
done
# The audio plugin: no manifest in it (the engine loads it into its own process), and
# nothing but Windows' own DLLs among its imports.
cargo build --release --locked --target x86_64-pc-windows-gnu -p candela-apo
# Signed before their hashes are taken: the service only copies files with them.
sign "$chroma64" "$chroma32" "$logiled64" "$logiled32" "$lightfx64" "$lightfx32" "$apo"
fi
[ "$stage" != libraries ] || exit 0

for library in "$chroma64" "$chroma32" "$logiled64" "$logiled32" "$lightfx64" "$lightfx32" "$apo"; do
    [ -f "$library" ] || { echo "error: $library isn't built: run $0 --stage libraries first" >&2; exit 1; }
done
CANDELA_CHROMA64_SHA256=$(sha256sum "$chroma64" | cut -d ' ' -f 1)
CANDELA_CHROMA32_SHA256=$(sha256sum "$chroma32" | cut -d ' ' -f 1)
CANDELA_LOGILED64_SHA256=$(sha256sum "$logiled64" | cut -d ' ' -f 1)
CANDELA_LOGILED32_SHA256=$(sha256sum "$logiled32" | cut -d ' ' -f 1)
CANDELA_LIGHTFX64_SHA256=$(sha256sum "$lightfx64" | cut -d ' ' -f 1)
CANDELA_LIGHTFX32_SHA256=$(sha256sum "$lightfx32" | cut -d ' ' -f 1)
export CANDELA_CHROMA64_SHA256 CANDELA_CHROMA32_SHA256
export CANDELA_LOGILED64_SHA256 CANDELA_LOGILED32_SHA256
export CANDELA_LIGHTFX64_SHA256 CANDELA_LIGHTFX32_SHA256

# The audio plugin the same way: the service is built with its SHA-256, and only ever
# copies a file with exactly that hash into Program Files, where Windows' audio
# engine loads it.
CANDELA_APO_SHA256=$(sha256sum "$apo" | cut -d ' ' -f 1)
export CANDELA_APO_SHA256

# X870E-LCD-Tool's patcher (scripts/x870e-patcher.sh): the project's own crate from
# the pinned commit, with its own lock file, into a target folder of its own under
# ours. Not signed: it ships as the project builds it, and the service runs it only
# when its SHA-256 is the one it is built with.
. "$root/scripts/x870e-patcher.sh"
x870e_fetch
x870e_target="$target_dir/x870e-lcd-patcher"
x870e_flags=${RUSTFLAGS:-}
case $x870e_src in
    *[[:space:]]*) ;;
    *) x870e_flags="$x870e_flags --remap-path-prefix=$x870e_src=/x870e-lcd-tool" ;;
esac
RUSTFLAGS="$x870e_flags" cargo build --release --locked --target x86_64-pc-windows-gnu \
    --manifest-path "$x870e_src/Cargo.toml" -p "$x870e_crate" --target-dir "$x870e_target"
x870e_program="$x870e_target/x86_64-pc-windows-gnu/release/$x870e_crate.exe"
[ -f "$x870e_program" ] || {
    echo "error: building $x870e_crate made no $x870e_program" >&2
    exit 1
}
CANDELA_X870E_PATCHER_SHA256=$(sha256sum "$x870e_program" | cut -d ' ' -f 1)
export CANDELA_X870E_PATCHER_SHA256

cargo build --release --locked --target x86_64-pc-windows-gnu -p candela-daemon "$@"
# The tray app is a workspace of its own (app/candela-app), so its WebView2 and
# tray crates stay out of the Linux build; it shares the target folder.
cargo build --release --locked --target x86_64-pc-windows-gnu \
    --manifest-path app/candela-app/Cargo.toml --target-dir "$target_dir"

out="$root/dist/windows"
mkdir -p "$out"
release="$target_dir/x86_64-pc-windows-gnu/release"
cp "$release/candela.exe" "$release/candelaw.exe" "$release/candela-app.exe" "$out/"
cp "$chroma64" "$out/candela-chroma64.dll"
cp "$chroma32" "$out/candela-chroma32.dll"
cp "$logiled64" "$out/candela-logiled64.dll"
cp "$logiled32" "$out/candela-logiled32.dll"
cp "$lightfx64" "$out/candela-lightfx64.dll"
cp "$lightfx32" "$out/candela-lightfx32.dll"
cp "$apo" "$out/candela_apo.dll"
cp "$x870e_program" "$out/x870e-lcd-patcher.exe"
# The uninstaller, Setup's program without a package: part of the package, so
# updates replace it along with the rest (Setup embeds this same file).
(unset CANDELA_SETUP_PAYLOAD CANDELA_SETUP_UNINSTALLER
 cargo build --release --locked --target x86_64-pc-windows-gnu \
    --manifest-path app/candela-setup/Cargo.toml --target-dir "$target_dir")
cp "$release/candela-setup.exe" "$out/uninstall.exe"
sign "$out/candela.exe" "$out/candelaw.exe" "$out/candela-app.exe" "$out/uninstall.exe"

# The GNU build loads the WebView2 loader from WebView2Loader.dll (MSVC builds link
# it in), so it ships next to candela-app.exe: the unmodified, Microsoft-signed file
# from the WebView2 SDK that the webview2-com-sys crate carries, with its licence.
loader=$(cargo metadata --format-version 1 --locked --manifest-path app/candela-app/Cargo.toml \
    --filter-platform x86_64-pc-windows-gnu | python3 -c '
import json, os, sys
packages = json.load(sys.stdin)["packages"]
sys_crate = next(p for p in packages if p["name"] == "webview2-com-sys")
print(os.path.join(os.path.dirname(sys_crate["manifest_path"]), "x64", "WebView2Loader.dll"))
')
cp "$loader" "$out/WebView2Loader.dll"
cp app/candela-app/resources/WebView2Loader-LICENSE.txt "$out/"

# The signed PawnIO modules, shipped unmodified with their licence (PawnIO only
# loads modules signed by its author, so they can't be rebuilt): the SMBus of AMD
# chipsets (RAM lighting), AMD's SMN and Intel's temperature MSRs (CPU
# temperature), the Super I/O chip's ports (motherboard fan headers), and the
# temperature registers of NVIDIA cards (it can only read).
modules_version=0.2.12
modules_commit=40a95f0c812b09f78e05b2d5aa4614cbcef67b0a # the tag $modules_version
modules_sha256=09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d
modules_zip="$cache/pawnio-modules-$modules_version.zip"
if [ ! -f "$modules_zip" ]; then
    curl -fsSL -o "$modules_zip.part" \
        "https://github.com/namazso/PawnIO.Modules/releases/download/$modules_version/release_$(echo $modules_version | tr . _).zip"
    mv "$modules_zip.part" "$modules_zip"
fi
echo "$modules_sha256  $modules_zip" | sha256sum -c --quiet - || {
    echo "PawnIO.Modules download does not match the expected checksum" >&2
    rm -f "$modules_zip"
    exit 1
}
python3 - "$modules_zip" "$out" <<'PY'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for name in ("SmbusPIIX4.bin", "AMDFamily17.bin", "IntelMSR.bin", "LpcIO.bin", "Nvidia.bin"):
    open(sys.argv[2] + "/" + name, "wb").write(z.read(name))
open(sys.argv[2] + "/PawnIO-Modules-COPYING.txt", "wb").write(z.read("COPYING"))
PY
# Their source (the LGPL asks for it beside the modules), as git has the version's
# commit: the compiler's packages the project builds them with are in it. The same
# bytes every time (git archive's dates are the commit's; gzip without a name or time).
modules_src="$cache/pawnio-modules-source/$modules_commit"
if [ "$(git -C "$modules_src" rev-parse --verify HEAD 2>/dev/null)" != "$modules_commit" ]; then
    echo "Fetching the source of PawnIO.Modules $modules_version..."
    rm -rf "$modules_src"
    mkdir -p "$modules_src"
    git -C "$modules_src" init -q
    git -C "$modules_src" fetch -q --depth 1 https://github.com/namazso/PawnIO.Modules.git "$modules_commit"
    git -C "$modules_src" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD
fi
git -C "$modules_src" archive --format=tar --prefix="PawnIO.Modules-$modules_version/" "$modules_commit" |
    gzip -n -9 > "$out/PawnIO-Modules-source.tar.gz"
for name in SmbusPIIX4 AMDFamily17 IntelMSR LpcIO Nvidia; do
    tar -tzf "$out/PawnIO-Modules-source.tar.gz" | grep -qx "PawnIO.Modules-$modules_version/$name.p" || {
        echo "error: PawnIO-Modules-source.tar.gz has no $name.p" >&2
        exit 1
    }
done
cat > "$out/PawnIO-Modules-SOURCE.txt" <<TXT
SmbusPIIX4.bin, AMDFamily17.bin, IntelMSR.bin, LpcIO.bin and Nvidia.bin are unmodified signed
modules from PawnIO.Modules $modules_version, licensed under the GNU LGPL 2.1 or later (see
PawnIO-Modules-COPYING.txt).
Source: PawnIO-Modules-source.tar.gz next to this file, which is commit
$modules_commit of
https://github.com/namazso/PawnIO.Modules/tree/$modules_version
PawnIO itself is installed separately: https://pawnio.eu (winget install namazso.PawnIO)
TXT

# The patcher's licence (the GPL, from the project), its source, and what it is and
# the licences of the crates it is built from.
cp "$(x870e_licence)" "$out/x870e-lcd-patcher-COPYING.txt"
x870e_source_archive "$out"
x870e_crates=$(mktemp)
python3 -I "$root/scripts/third-party-licenses.py" --crates-of "$x870e_src/Cargo.toml" "$x870e_crate" \
    x86_64-pc-windows-gnu "$x870e_crates"
{
    cat <<TXT
x870e-lcd-patcher.exe is the patcher of X870E-LCD-Tool by FireRat666
(https://github.com/FireRat666/X870E-LCD-Tool), licensed under the GNU General
Public License version 3 or later: see x870e-lcd-patcher-COPYING.txt.

It is a separate program. Candela runs it unchanged to make the X870E Extreme LCD's
streaming firmware from ASUS's firmware 0109; none of its code is in Candela's own
programs, and Candela's licence doesn't apply to it.

Built from commit $x870e_commit of
https://github.com/FireRat666/X870E-LCD-Tool, unmodified, with the project's own
Cargo.lock:

    cargo build --release --locked --target x86_64-pc-windows-gnu -p $x870e_crate

(cross-compiled on Linux with MinGW-w64; Candela's scripts/build-windows.sh).

Source: $x870e_source_name next to this file is the complete
source of that commit. It is also at
https://github.com/FireRat666/X870E-LCD-Tool/tree/$x870e_commit

The crates it is built from, with their licences:

TXT
    cat "$x870e_crates"
} > "$out/x870e-lcd-patcher-NOTICE.txt"
rm -f "$x870e_crates"

# Candela's own licence (Apache 2.0) and notice.
cp "$root/LICENSE" "$out/LICENSE.txt"
cp "$root/NOTICE" "$out/NOTICE.txt"

# The licences of everything the programs contain (Rust crates, the font, adapted
# code) and ship with.
python3 -I "$root/scripts/third-party-licenses.py" "$out/THIRD-PARTY-LICENSES.txt"

python3 "$root/scripts/check-imports.py" "$out"/*.exe "$out"/*.dll

echo "Built: $out (candela.exe, candelaw.exe, candela-app.exe, uninstall.exe, candela-chroma64.dll, candela-chroma32.dll, candela-logiled64.dll, candela-logiled32.dll, candela-lightfx64.dll, candela-lightfx32.dll, candela_apo.dll, x870e-lcd-patcher.exe, WebView2Loader.dll, SmbusPIIX4.bin, AMDFamily17.bin, IntelMSR.bin, LpcIO.bin, Nvidia.bin, PawnIO-Modules-source.tar.gz, $x870e_source_name, THIRD-PARTY-LICENSES.txt, LICENSE.txt, NOTICE.txt)"
