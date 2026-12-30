#!/usr/bin/env python3
"""Writes the list of supported devices in the user guide from the program itself.

    scripts/docs-devices.py --candela target/debug/candela           # writes both pages
    scripts/docs-devices.py --candela target/debug/candela --check   # compares them only

Every driver names the devices it knows (`GET /api/modules`, what the Modules page
shows), so the pages are made from that answer: docs/guide/devices-list.md, with every
model, and the table of brands between the two markers in docs/guide/devices.md. Run it
after a driver or a device was added.

It starts the program itself, in demo mode, without USB and with folders of its own, on
a free port. Only one Candela runs on a computer, so quit a running one first, or give
the answer of a running one instead: `--url http://127.0.0.1:7733`.
"""

import argparse
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

GUIDE = Path(__file__).resolve().parent.parent / "docs" / "guide"
LIST = GUIDE / "devices-list.md"
PAGE = GUIDE / "devices.md"
START, END = "<!-- brands: written by scripts/docs-devices.py -->", "<!-- /brands -->"

# The kinds of hardware in the order somebody looks for them; a new kind comes last.
ORDER = [
    "Fans and coolers", "Keyboards and mice", "Headsets", "Microphones and audio interfaces",
    "Motherboards", "Memory", "Graphics cards", "LED strips and controllers", "Screens",
    "Game controllers", "Sensors",
]
# The one feature of a model Candela names and does nothing with.
NOT_DRIVEN = ("Not driven",)
# How the same device is plugged in, not another device.
PLUGS = re.compile(r" \((?:wired|wireless|cable|receiver|USB cable|optical|SpeedNova receiver|Xbox receiver|second id)\)$")


def modules_from(url):
    with urllib.request.urlopen(url.rstrip("/") + "/api/modules", timeout=10) as answer:
        return json.load(answer)["modules"]


def modules_of(program):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    with tempfile.TemporaryDirectory(prefix="candela-docs-") as folder:
        env = dict(os.environ)
        for name in ("CONFIG", "DATA", "CACHE", "STATE"):
            env[f"XDG_{name}_HOME"] = f"{folder}/{name.lower()}"
        config = Path(folder, "config.json")
        config.write_text('{"updates": {"check": false, "auto_install": false}}')
        log = Path(folder, "log.txt")
        with log.open("wb") as out:
            run = subprocess.Popen(
                [str(Path(program).resolve()), "--demo", "--no-hid", "--open-local-api", "--config", str(config),
                 "--bind", f"127.0.0.1:{port}"], env=env, stdout=out, stderr=out)
            try:
                for _ in range(100):
                    try:
                        return modules_from(f"http://127.0.0.1:{port}")
                    except OSError:
                        if run.poll() is not None:
                            break
                        time.sleep(0.2)
            finally:
                run.terminate()
                run.wait(timeout=20)
        sys.exit(f"{program} didn't answer. Its log ends with:\n" + log.read_text(errors="replace")[-1500:])


def text(s):
    """A name as Markdown text."""
    return re.sub(r"([\\`*_|<\[\]])", r"\\\1", s)


def names(devices, vendor):
    """The models once each, without the brand and without how they are plugged in."""
    seen = {}
    for d in devices:
        name = PLUGS.sub("", d["name"].strip())
        if vendor and name.startswith(vendor + " "):
            name = name[len(vendor) + 1:]
        seen.setdefault(name.casefold(), name)
    return list(seen.values())


def words(features):
    s = ", ".join(f if f[:2].isupper() or f[0].isdigit() else f[0].lower() + f[1:] for f in features)
    return s[:1].upper() + s[1:]


def by_kind(modules):
    kinds = {}
    for m in modules:
        if m["devices"]:
            kinds.setdefault(m["category"], []).append(m)
    place = {k: i for i, k in enumerate(ORDER)}
    for k in sorted(kinds, key=lambda k: (place.get(k, len(ORDER)), k)):
        yield k, sorted(kinds[k], key=lambda m: m["name"].casefold())


def the_list(modules):
    out = [
        "# Every supported device",
        "",
        "<!-- Written by scripts/docs-devices.py from the program: don't edit it by hand. -->",
        "",
        "This is every model Candela's drivers name, by kind of hardware. Search the page with Ctrl+F for your",
        "model, without the brand. How to read the list, and what to do when your device isn't here, is on",
        "[Supported devices](devices.md).",
        "",
        "Everything here is **experimental**, which means untested, unless it says **tested**: turn on",
        "**Modules › Experimental drivers** to use it.",
    ]
    for kind, mods in by_kind(modules):
        out += ["", f"## {kind}"]
        if kind == "Graphics cards":
            out += ["", "Listed by maker and chip. Not every card with such a chip has lights: Candela knows the ones it can",
                    "light by their ids."]
        for m in mods:
            groups = {}
            for d in m["devices"]:
                groups.setdefault((d.get("via") or "", tuple(d["features"])), []).append(d)
            # A model is named once: an id of it that isn't driven (on the Modules page
            # with its USB id) isn't named again here when another id of it is.
            driven = {n.casefold() for (_, f), ds in groups.items() if f != NOT_DRIVEN for n in names(ds, "")}
            for key in [k for k in groups if k[1] == NOT_DRIVEN]:
                groups[key] = [d for d in groups[key] if names([d], "")[0].casefold() not in driven]
                if not groups[key]:
                    del groups[key]
            parts = []
            for (via, features), devices in groups.items():
                vendors = {d["vendor"] for d in devices}
                vendor = vendors.pop() if len(vendors) == 1 else ""
                tested = " (tested)" if all(d["tested"] for d in devices) else ""
                on = f" on {text(via)}" if via else ""
                parts.append(f"*{words(features)}{on}{tested}:* " + ", ".join(text(n) for n in names(devices, vendor)) + ".")
                some = [d for d in devices if d["tested"]]
                if some and not tested:
                    parts.append("*Tested:* " + ", ".join(text(n) for n in names(some, vendor)) + ".")
            out += ["", f"**{text(m['name'])}**<br>", *(x + "<br>" for x in parts[:-1]), parts[-1]]
    return "\n".join(out) + "\n"


def the_table(modules):
    out = [START, "", "| Kind | Brands |", "|---|---|"]
    for kind, mods in by_kind(modules):
        brands = {}
        for m in mods:
            for d in m["devices"]:
                for b in re.split(r", | / ", d["vendor"]):
                    brands.setdefault(b.casefold(), b)
        # "Any maker" is a standard, not a brand: it is named on the page itself.
        brands.pop("any maker", None)
        anchor = re.sub(r"[^\w\- ]", "", kind.lower()).replace(" ", "-")
        out.append(f"| [{kind}](devices-list.md#{anchor}) | " + ", ".join(brands[b] for b in sorted(brands)) + " |")
    return "\n".join(out + ["", END])


def main():
    args = argparse.ArgumentParser(description="Writes the user guide's list of supported devices from the program.")
    where = args.add_mutually_exclusive_group(required=True)
    where.add_argument("--candela", metavar="PROGRAM", help="the built program to start and ask")
    where.add_argument("--url", help="a running Candela to ask instead")
    args.add_argument("--check", action="store_true", help="change nothing: fail if the pages are out of date")
    a = args.parse_args()
    modules = modules_from(a.url) if a.url else modules_of(a.candela)

    page = PAGE.read_text(encoding="utf-8")
    if page.count(START) != 1 or page.count(END) != 1:
        sys.exit(f"{PAGE} needs both markers once: {START} and {END}")
    before, rest = page.split(START)
    after = rest.split(END)[1]
    stale = []
    for path, want in ((LIST, the_list(modules)), (PAGE, before + the_table(modules) + after)):
        if path.exists() and path.read_text(encoding="utf-8") == want:
            continue
        stale.append(path.name)
        if not a.check:
            path.write_text(want, encoding="utf-8")
    if a.check and stale:
        sys.exit(f"Out of date: {', '.join(stale)}. Run scripts/docs-devices.py without --check.")
    print(f"{sum(len(m['devices']) for m in modules)} device entries: " + (f"wrote {', '.join(stale)}" if stale else "up to date"))


if __name__ == "__main__":
    main()
