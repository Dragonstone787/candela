#!/usr/bin/env python3
"""Checks that the Windows programs and libraries load only DLLs every Windows has.

Usage: python3 scripts/check-imports.py <file>... (build-windows.sh runs it on what it built)

A DLL that isn't there keeps a program from starting at all, and one that a build
pulled in unnoticed (MinGW's libgcc or libwinpthread, a Visual C++ runtime) is on the
computer that built it, so nobody sees it there. Setup and the uninstaller have a
shorter list: they run from the Downloads folder, where a DLL of the right name beside
them would be loaded instead of Windows' own, but for the ones Windows always takes from
its own folder (its "known DLLs", and comctl32 through the manifest).

Something new here? If the DLL is part of Windows 10, add it to WINDOWS.
"""

import os
import struct
import sys

KNOWN = {
    "advapi32", "bcryptprimitives", "combase", "comctl32", "gdi32", "kernel32", "msvcrt",
    "ntdll", "ole32", "oleaut32", "shell32", "shlwapi", "user32", "ws2_32",
}
WINDOWS = KNOWN | {
    "avrt", "bcrypt", "cfgmgr32", "crypt32", "d3d11", "dwmapi", "dxgi", "dxva2", "hid", "imm32",
    "iphlpapi", "mmdevapi", "msimg32", "pdh", "powrprof", "propsys", "psapi", "setupapi",
    "tdh", "userenv", "wevtapi", "wintrust", "winusb", "wtsapi32",
}
# What a file may load besides, because it ships next to it.
BESIDE = {"candela-app.exe": {"webview2loader"}}
STRICT = ("setup", "uninstall")


def imports(data):
    """The names of the DLLs a PE file loads as it starts, or as it first calls them."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[:2] != b"MZ" or data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("not a Windows program")
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    head = pe + 24
    directories = head + (112 if struct.unpack_from("<H", data, head)[0] == 0x20B else 96)
    sections = [struct.unpack_from("<4I", data, head + optional + 40 * i + 8) for i in range(count)]

    def at(rva):
        for size, start, raw_size, raw in sections:
            if start <= rva < start + max(size, raw_size):
                return rva - start + raw
        raise ValueError(f"address {rva:#x} is in no section")

    names = set()
    # The import table (entries of 20 bytes, the name at 12) and the delayed one (32, 4).
    for index, entry, name_at in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from("<I", data, directories + 8 * index)[0]
        place = at(rva) if rva else None
        while place is not None:
            name = struct.unpack_from("<I", data, place + name_at)[0]
            if name == 0:
                break
            start = at(name)
            names.add(data[start : data.index(b"\0", start)].decode("ascii").lower())
            place += entry
    return names


def unexpected(file, names):
    """What it shouldn't load, and why not."""
    base = os.path.basename(file).lower()
    if any(word in base for word in STRICT):
        allowed, why = KNOWN, "which a file beside Setup could stand in for"
    else:
        allowed, why = WINDOWS | BESIDE.get(base, set()), "which isn't on every Windows"
    wrong = sorted(n for n in names if n.removesuffix(".dll") not in allowed and not n.startswith("api-ms-win-"))
    return [f"{file} loads {n}, {why} (scripts/check-imports.py)" for n in wrong]


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__.split("\n\n")[1])
    bad = False
    for file in sys.argv[1:]:
        with open(file, "rb") as f:
            names = imports(f.read())
        if not names:
            print(f"error: {file}: no imports found", file=sys.stderr)
            bad = True
        for problem in unexpected(file, names):
            print(f"error: {problem}", file=sys.stderr)
            bad = True
    if bad:
        sys.exit(1)
    print(f"{len(sys.argv) - 1} files load only Windows' own DLLs.")


if __name__ == "__main__":
    main()
