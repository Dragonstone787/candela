#!/bin/sh
# Builds the macOS packages into dist/macos/, on a Mac (the macOS workflow,
# .github/workflows/macos.yml, runs it on GitHub's macOS runner; Apple's licence
# allows its SDK on Apple hardware only, so they can't be built on Linux):
#   candela-macos-arm64.zip  candela and candelaw for Apple silicon (aarch64-apple-darwin)
#   candela-macos-x64.zip    the same for Intel Macs (x86_64-apple-darwin)
#   VERSION                  the version and commit they are builds of, which
#                            scripts/package-release.sh checks before it adds them
#
# Two packages rather than one universal program: each download is half the size,
# and the updater picks its own by processor (update.rs, package_for). Both contain
# the files the Linux package has, with a README.txt for macOS. The programs are
# signed ad hoc only (no Apple Developer ID, not notarized): README.txt says how to
# open them. The tray app is Windows' only; on macOS the website opens in the
# browser (`candela open`).
#
# Usage: scripts/package-macos.sh
# Needs the Xcode command line tools (hidapi's IOKit backend and ring are C) and
# both Rust targets: rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
. "$root/scripts/release-common.sh"
read_version
commit=$(git rev-parse HEAD 2>/dev/null || echo unknown)
target_dir=${CARGO_TARGET_DIR:-target}
out="$root/dist/macos"
rm -rf "$out"
mkdir -p "$out"
# macOS 11 (Big Sur, the first with Apple silicon) and later, for both.
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-11.0}

python3 -I "$root/scripts/third-party-licenses.py" "$out/THIRD-PARTY-LICENSES.txt"
cp "$root/LICENSE" "$out/LICENSE.txt"
cp "$root/NOTICE" "$out/NOTICE.txt"

for pair in aarch64-apple-darwin:arm64 x86_64-apple-darwin:x64; do
    target=${pair%%:*}
    arch=${pair#*:}
    cargo build --release --locked -p candela-daemon --target "$target"
    stage="$out/$arch"
    mkdir -p "$stage"
    for bin in candela candelaw; do
        cp "$target_dir/$target/release/$bin" "$stage/$bin"
        # Stripping can leave the linker's ad-hoc signature stale, and Apple silicon
        # runs no program without a valid one.
        codesign --force --sign - "$stage/$bin"
        codesign --verify "$stage/$bin"
    done
    cp "$out/THIRD-PARTY-LICENSES.txt" "$out/LICENSE.txt" "$out/NOTICE.txt" "$stage/"
done

python3 - "$out" "$version" <<'PY'
import os, sys, zipfile
out, version = sys.argv[1:3]
readme = f"""Candela {version} for macOS

Start candela and open http://127.0.0.1:7733, or run `./candela open`, which starts
the service in the background and opens the website in your browser.

Opening it the first time
-------------------------
First move this candela folder where you want to keep it, for example to
/Applications/candela. Updates replace the programs in that folder (Settings >
General), so it must be one your account can write to.

This build isn't signed with an Apple Developer ID or notarized by Apple, so macOS
won't start it straight after a download. Either:

- in Terminal, take the download mark off the folder, then start it:
    xattr -dr com.apple.quarantine /Applications/candela
    /Applications/candela/candela
- or in Finder, Control-click (right-click) candela, choose Open, and confirm Open.
  On macOS 15 and later: try to open it once, then go to System Settings >
  Privacy & Security and click "Open Anyway".

Starting at login
-----------------
Save this as ~/Library/LaunchAgents/candela.plist (with the path to your candela):

<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>candela</string>
  <key>ProgramArguments</key>
  <array><string>/Applications/candela/candela</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict>
</plist>

then run: launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/candela.plist
(launchctl bootout gui/$(id -u)/candela stops it).

Where things are
----------------
Settings: ~/Library/Application Support/candela/config.json
Log (with --background): ~/Library/Logs/candela/candela.log

What works on macOS
-------------------
USB lighting and AIO controllers (HID), network lights, OpenRGB servers, the
website and its API, profiles and effects, the sensor history, Home Assistant
(MQTT), CPU load and memory. Not on macOS: RAM and graphics card lighting over
SMBus, GPU readings (NVML, ADL), temperatures (the Mac's SMC sensors are not read
yet), the on-screen display, screen and audio effects, media information, device
capture and the tray app. If macOS asks to allow "Input Monitoring" for a
keyboard or mouse, Candela needs it to set that device's lighting.
"""
for arch in ("arm64", "x64"):
    stage = os.path.join(out, arch)
    path = os.path.join(out, f"candela-macos-{arch}.zip")
    files = ["candela", "candelaw", "THIRD-PARTY-LICENSES.txt", "LICENSE.txt", "NOTICE.txt"]
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in files:
            info = zipfile.ZipInfo(f"candela/{f}", date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            mode = 0o755 if f in ("candela", "candelaw") else 0o644
            info.external_attr = (0o100000 | mode) << 16
            with open(os.path.join(stage, f), "rb") as src:
                z.writestr(info, src.read())
        info = zipfile.ZipInfo("candela/README.txt", date_time=(2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = (0o100644) << 16
        z.writestr(info, readme)
    print("packed", path)
PY

rm -rf "$out/arm64" "$out/x64" "$out/THIRD-PARTY-LICENSES.txt" "$out/LICENSE.txt" "$out/NOTICE.txt"
printf '%s %s\n' "$version" "$commit" > "$out/VERSION"
(cd "$out" && shasum -a 256 candela-macos-arm64.zip candela-macos-x64.zip)
echo "Candela $version for macOS: $out"
ls -l "$out"
