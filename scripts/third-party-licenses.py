#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: the licences of everything Candela's programs
contain or ship with, as their licences ask for when they are distributed.

- Every Rust crate the workspaces build (from `cargo metadata`, for every
  platform: so the crates of the Windows audio plugin candela_apo.dll are in, its
  noise removers nnnoiseless and tract among them), with the licence files from
  its package (identical texts are printed once and referred to). A package without
  one: scripts/licences/crates-without-a-file.txt has the text its licence asks for.
- Rust's standard library and the crates in it, which every program contains, from
  the licence page that comes with the toolchain.
- The runtime of MinGW-w64, which the Windows programs contain
  (scripts/licences/mingw-w64-runtime.txt, a copy, so the packages built on a Mac
  can list it as well).
- The material listed in the repository's NOTICE files (code adapted from
  lian-li-linux, the Barlow font, the PawnIO module, WebView2Loader.dll).

Usage: scripts/third-party-licenses.py OUTPUT [MANIFEST...]
       (manifests default to the main workspace, the tray app's and Setup's, whose
       program is also the uninstaller in the Windows package)
       scripts/third-party-licenses.py --crates-of MANIFEST PACKAGE TARGET OUTPUT
       (only the licences of the crates one package of another workspace is built
       from for TARGET: X870E-LCD-Tool's patcher, which ships as a program of its
       own, see scripts/x870e-patcher.sh)
"""

import hashlib
import html.parser
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LICENCE_NAMES = ("license", "licence", "copying", "notice", "unlicense", "copyright")


def packages(manifest):
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", manifest],
        check=True, capture_output=True, text=True, cwd=ROOT,
    ).stdout
    meta = json.loads(out)
    members = set(meta["workspace_members"])
    return [p for p in meta["packages"] if p["id"] not in members and p.get("source")]


def crates_of(manifest, name, target):
    """The crates (not the workspace's own) that package `name` is built from for
    `target`: its normal and build dependencies, and theirs."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", manifest,
         "--filter-platform", target],
        check=True, capture_output=True, text=True, cwd=ROOT,
    ).stdout
    meta = json.loads(out)
    by_id = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = [p["id"] for p in meta["packages"] if p["name"] == name and p["id"] in meta["workspace_members"]]
    if len(start) != 1:
        sys.exit(f"{manifest} has no workspace member {name}")
    seen, todo = set(), list(start)
    while todo:
        node = nodes[todo.pop()]
        for dep in node.get("deps", []):
            kinds = {k.get("kind") for k in dep.get("dep_kinds", [])}
            if kinds & {None, "build"} and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    return [by_id[i] for i in sorted(seen) if by_id[i].get("source")]


def licence_files(pkg):
    folder = os.path.dirname(pkg["manifest_path"])
    found = []
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if os.path.isfile(path) and name.lower().startswith(LICENCE_NAMES):
            found.append(path)
    if pkg.get("license_file"):
        extra = os.path.join(folder, pkg["license_file"])
        if os.path.isfile(extra) and extra not in found:
            found.append(extra)
    return found


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().strip() + "\n"


def inset(text):
    """A licence text whose own rules can't be taken for this file's: Candela's
    Settings divide the file into its parts at lines of 79 dashes or equals signs."""
    return re.sub(r"(?m)^(-{79}|={79})$", r" \1", text)


def texts_left_out():
    """Repository -> licence text, for crates whose packages have none in them."""
    page = read(os.path.join(ROOT, "scripts", "licences", "crates-without-a-file.txt"))
    parts = re.split(r"(?m)^== (\S+)\n", page)[1:]
    return {parts[i]: parts[i + 1].strip() + "\n" for i in range(0, len(parts), 2)}


def without_a_file(name, lic, repo, left_out):
    """What stands for a crate that brings no licence file: its text, or where it is."""
    if repo.removesuffix(".git") in left_out:
        return left_out[repo.removesuffix(".git")], None
    for spdx, title in (("Apache-2.0", "Apache License 2.0"), ("MPL-2.0", "Mozilla Public License 2.0")):
        if spdx in lic:
            return None, f"  No licence file in the package: used under the {title}, whose text is above\n  or below, for other crates."
    # A licence such as the MIT's asks for its text with the copyright line.
    sys.exit(f"{name} ({lic}) has no licence file: add its text to scripts/licences/crates-without-a-file.txt")


class LicencePage(html.parser.HTMLParser):
    """The text of the toolchain's licence page: `parts` holds its running text and,
    as (file name, text), each licence file it reproduces."""

    def __init__(self):
        super().__init__()
        self.parts, self.words, self.name, self.inside = [], [], "", None

    def flush(self):
        text = " ".join("".join(self.words).split())
        if text:
            self.parts.append(text)
        self.words = []

    def handle_starttag(self, tag, attrs):
        if tag in ("h1", "h2", "h3", "p", "li", "div", "details", "summary", "pre"):
            self.flush()
        if tag in ("summary", "pre", "title"):
            self.inside = tag

    def handle_endtag(self, tag):
        if tag == "summary":
            self.name = " ".join("".join(self.words).split())
        elif tag == "pre":
            self.parts.append((self.name, "".join(self.words).strip() + "\n"))
        if tag in ("summary", "pre", "title"):
            self.words, self.inside = [], None
        elif tag in ("h1", "h2", "h3", "p", "li", "div"):
            self.flush()

    def handle_data(self, data):
        self.words.append(data)


def standard_library_lines(texts):
    """The licences of Rust's standard library, from the toolchain that builds
    Candela; licence texts in `texts` already are referred to."""
    sysroot = subprocess.run(
        ["rustc", "--print", "sysroot"], check=True, capture_output=True, text=True, cwd=ROOT,
    ).stdout.strip()
    version = subprocess.run(
        ["rustc", "--version"], check=True, capture_output=True, text=True, cwd=ROOT,
    ).stdout.strip()
    page = LicencePage()
    page.feed(read(os.path.join(sysroot, "share", "doc", "rust", "COPYRIGHT-library.html")))
    # After the table of contents and the "short version", which repeat the rest.
    starts = [i for i, part in enumerate(page.parts) if part == "Longer version"]
    lines, crate = [f"Rust's standard library ({version})", ""], ""
    for part in page.parts[starts[-1] + 1:] if starts else []:
        if isinstance(part, str):
            # "📦 libc-0.2.185" heads what the page says of a crate.
            if part.startswith("\N{PACKAGE}"):
                crate = part[1:].strip()
                part = "\n" + crate
            lines.append(part)
            continue
        name, text = part
        key = hashlib.sha256(text.encode()).hexdigest()
        if key in texts:
            lines.append(f"  {name}: same text as for {texts[key]}")
        else:
            texts[key] = f"{crate} ({name})"
            lines += ["", f"  {name}:", "", inset(text)]
    if not crate:
        sys.exit("the toolchain's COPYRIGHT-library.html isn't laid out as this script expects")
    return lines + [""]


def crate_lines(crates, texts=None):
    """Each crate with its licence files; identical texts printed once."""
    texts = {} if texts is None else texts  # hash -> first crate
    left_out = texts_left_out()
    lines = []
    for (name, version), p in sorted(crates.items()):
        lic = p.get("license") or "see the licence text"
        repo = p.get("repository") or p.get("homepage") or ""
        lines.append("-" * 79)
        lines.append(f"{name} {version} ({lic}){'  ' + repo if repo else ''}")
        found = [(os.path.basename(f), read(f)) for f in licence_files(p)]
        if not found:
            text, where = without_a_file(name, lic, repo, left_out)
            if text:
                found.append(("from the project's repository", text))
            else:
                lines.append(where)
        for label, text in found:
            key = hashlib.sha256(text.encode()).hexdigest()
            if key in texts:
                lines.append(f"  {label}: same text as for {texts[key]}")
            else:
                texts[key] = f"{name} {version} ({label})"
                lines += ["", f"  {label}:", "", inset(text)]
        lines.append("")
    return lines, len(texts)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    if sys.argv[1] == "--crates-of":
        if len(sys.argv) != 6:
            sys.exit(__doc__)
        manifest, name, target, output = sys.argv[2:6]
        crates = {(p["name"], p["version"]): p for p in crates_of(manifest, name, target)}
        lines, distinct = crate_lines(crates)
        with open(output, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines))
        print(f"wrote {output}: {len(crates)} crates of {name}, {distinct} distinct licence texts")
        return
    output = sys.argv[1]
    manifests = sys.argv[2:] or [
        os.path.join(ROOT, "Cargo.toml"),
        os.path.join(ROOT, "app", "candela-app", "Cargo.toml"),
        os.path.join(ROOT, "app", "candela-setup", "Cargo.toml"),
    ]
    crates = {}
    for m in manifests:
        if os.path.exists(m):
            for p in packages(m):
                crates[(p["name"], p["version"])] = p
    lines = [
        "Third-party software in Candela",
        "===============================",
        "",
        "Candela's programs contain the open-source software listed below. Each part is",
        "under its own licence, reproduced here. Crates under the MPL-2.0 are used",
        "unmodified; their source code is available from https://crates.io under the",
        "name and version given.",
        "",
    ]
    notices = [
        os.path.join(ROOT, "crates", "candela-lcd", "NOTICE"),
        os.path.join(ROOT, "THIRD-PARTY-NOTICES.md"),
    ]
    for path in notices:
        if os.path.exists(path):
            lines += ["-" * 79, f"From {os.path.relpath(path, ROOT)}:", "", read(path)]
    mingw = os.path.join(ROOT, "scripts", "licences", "mingw-w64-runtime.txt")
    lines += ["-" * 79, read(mingw)]
    font = os.path.join(ROOT, "crates", "candela-lcd", "assets", "Barlow-OFL.txt")
    if os.path.exists(font):
        lines += ["-" * 79, "Barlow SemiBold font (embedded for the LCD dashboards):", "", read(font)]
    lines += [
        "-" * 79,
        "SmbusPIIX4.bin, AMDFamily17.bin, IntelMSR.bin, LpcIO.bin and Nvidia.bin are unmodified",
        "signed modules from PawnIO.Modules (https://github.com/namazso/PawnIO.Modules), licensed",
        "under the GNU LGPL 2.1 or later: see PawnIO-Modules-COPYING.txt and",
        "PawnIO-Modules-SOURCE.txt next to them, and their source in",
        "PawnIO-Modules-source.tar.gz.",
        "",
        "WebView2Loader.dll is Microsoft's redistributable WebView2 loader: see",
        "WebView2Loader-LICENSE.txt next to it.",
        "",
        "x870e-lcd-patcher.exe (Windows package only) is the patcher of X870E-LCD-Tool",
        "(https://github.com/FireRat666/X870E-LCD-Tool, GPL-3.0-or-later), built unchanged",
        "from the commit named in x870e-lcd-patcher-NOTICE.txt and shipped as a separate",
        "program that Candela starts; none of its code is in Candela's programs. Its",
        "licence is in x870e-lcd-patcher-COPYING.txt, the crates it is built from in",
        "x870e-lcd-patcher-NOTICE.txt, its source in x870e-lcd-patcher-source.tar.gz.",
        "",
        "=" * 79,
        "Rust crates",
        "=" * 79,
        "",
    ]
    texts = {}
    crate_text, _ = crate_lines(crates, texts)
    lines += crate_text
    lines += ["=" * 79, "Rust's standard library", "=" * 79, ""]
    lines += standard_library_lines(texts)
    distinct = len(texts)
    with open(output, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))
    print(f"wrote {output}: {len(crates)} crates, {distinct} distinct licence texts")


if __name__ == "__main__":
    main()
