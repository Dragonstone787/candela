#!/usr/bin/env python3
"""Checks that the Linux programs start with an older glibc, and makes them do so.

Usage: python3 scripts/check-glibc.py [--fix] <file>...
(package-release.sh runs it with --fix on candela and candelaw)

The programs are built on a new Linux (GitHub's Ubuntu 24.04 runner), and the linker
writes down the glibc version of every function as that system has it. The guide
promises glibc 2.35 (Ubuntu 22.04, Debian 12, Mint 21); a program that names a newer
version doesn't start there at all ("version `GLIBC_2.39' not found").

Rust's own library asks for two newer functions (pidfd_spawnp, pidfd_getpid), but
only weakly: it looks whether they are there and does without them. The version they
belong to is still a hard requirement, though. When every function of such a version
is a weak one, --fix lets those functions take whatever version the system has and
drops the version from the program's needs (marking it weak would work too, but then
the loader of an older system prints "weak version not found" at every start).
Anything else that wants more than MAX (a function of C code built against the new
headers, say) stops the build here, by its name.

Something new here? Build it against the older glibc, or make the C code ask for an
older function; raising MAX means the guide's promise changes too
(docs/guide/install-linux.md and README.md).
"""

import struct
import sys

MAX = (2, 35)

SHT_DYNSYM = 11
SHT_GNU_VERNEED = 0x6FFFFFFE
SHT_GNU_VERSYM = 0x6FFFFFFF
VER_NDX_GLOBAL = 1
STB_WEAK = 2
SHN_UNDEF = 0


def glibc_version(name):
    """(2, 39) for "GLIBC_2.39", None for anything else."""
    if not name.startswith("GLIBC_"):
        return None
    try:
        return tuple(int(part) for part in name[6:].split("."))
    except ValueError:
        return None


def cstr(data, offset):
    return data[offset:data.index(b"\0", offset)].decode()


def check(path, fix):
    """Problems of one file as lines of text; with fix, weak-only versions are dropped."""
    with open(path, "rb") as f:
        data = bytearray(f.read())
    if data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
        return [f"{path}: not a 64-bit little-endian ELF file"]
    shoff, = struct.unpack_from("<Q", data, 0x28)
    shentsize, shnum = struct.unpack_from("<HH", data, 0x3A)
    sections = []
    for i in range(shnum):
        _, kind, _, _, offset, size, link, info, _, entsize = struct.unpack_from(
            "<IIQQQQIIQQ", data, shoff + i * shentsize)
        sections.append((kind, offset, size, link, info, entsize))
    def find(kind):
        return next((s for s in sections if s[0] == kind), None)
    verneed, versym, dynsym = find(SHT_GNU_VERNEED), find(SHT_GNU_VERSYM), find(SHT_DYNSYM)
    if verneed is None:
        return []
    if versym is None or dynsym is None:
        return [f"{path}: has version needs but no symbol versions"]

    # Each symbol of the program: its name, whether it is a weak undefined one, and the
    # version index it asks for.
    symstr = sections[dynsym[3]][1]
    users = {}
    for i in range(dynsym[2] // 24):
        name, info, _, shndx = struct.unpack_from("<IBBH", data, dynsym[1] + i * 24)
        index, = struct.unpack_from("<H", data, versym[1] + i * 2)
        weak = info >> 4 == STB_WEAK and shndx == SHN_UNDEF
        users.setdefault(index & 0x7FFF, []).append((cstr(data, symstr + name), weak, i))

    problems = []
    strings = sections[verneed[3]][1]
    need = verneed[1]
    for _ in range(verneed[4]):
        _, count, _, aux, next_need = struct.unpack_from("<HHIII", data, need)
        at, before = need + aux, None
        for _ in range(count):
            _, _, other, name, next_aux = struct.unpack_from("<IHHII", data, at)
            version_name = cstr(data, strings + name)
            version = glibc_version(version_name)
            dropped = False
            if version is not None and version > MAX:
                symbols = users.get(other, [])
                strong = sorted(name for name, weak, _ in symbols if not weak)
                if strong:
                    problems.append(f"{path}: needs {version_name} for {', '.join(strong)}"
                                    f" (the guide promises glibc {MAX[0]}.{MAX[1]})")
                elif fix:
                    for _, _, i in symbols:
                        struct.pack_into("<H", data, versym[1] + i * 2, VER_NDX_GLOBAL)
                    # Out of the chain: the one before skips it (or the file's entry
                    # starts after it), and the file has one version fewer.
                    skip = next_aux and (at - (before if before is not None else need)) + next_aux
                    if before is None:
                        struct.pack_into("<I", data, need + 8, skip)
                    else:
                        struct.pack_into("<I", data, before + 12, skip)
                    count -= 1
                    struct.pack_into("<H", data, need + 2, count)
                    dropped = True
                else:
                    weak = ", ".join(sorted(name for name, _, _ in symbols))
                    problems.append(f"{path}: needs {version_name} only for weak {weak or 'nothing'};"
                                    " --fix drops it")
            if not dropped:
                before = at
            if not next_aux:
                break
            at += next_aux
        if not next_need:
            break
        need += next_need
    if fix and not problems:
        with open(path, "r+b") as f:
            f.write(data)
    return problems


def main(args):
    fix = "--fix" in args
    files = [a for a in args if a != "--fix"]
    if not files:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    problems = [p for path in files for p in check(path, fix)]
    for p in problems:
        print("error:", p, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
