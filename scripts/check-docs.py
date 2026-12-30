#!/usr/bin/env python3
"""Checks the documentation: Markdown files in docs/ and at the top of the repository.

- Links: every relative link leads to a file or folder of this repository, and its
  #anchor to a heading there (by GitHub's rules for anchors).
- Table of contents: every page of docs/ is in docs/SUMMARY.md, once, and every entry
  exists. A title with an empty link is a page still to be written.
- Length: no page of the guide or of develop/ is over 400 lines, except references.
- Examples: every block marked ```json is JSON.
- API: every route of the service, with its method, is described in docs/develop/api/,
  and those pages name no route that is gone. Their list of what only works from the PC
  Candela runs on is the one the service's tests keep.
- Pointers: a "docs/….md" in the code, the website, a script or a workflow leads to a
  page, and a heading named with it (docs/develop/api/alerts.md, "Alerts") is there.
- Working notes: the folders in NOTES aren't in the public repository, so no page links
  to them. Comments in the code may name them, and are only checked where the notes are.

It needs Python 3.9 and git, reads files only, and never goes online: links to other
websites aren't followed.

Usage: scripts/check-docs.py          (exit code 1 when something is wrong)
"""

import html
import json
import os
import re
import subprocess
import sys
import urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SUMMARY = "docs/SUMMARY.md"
MAX_LINES = 400
# Folders with a limit on the length of a page. The rest is notes and old pages.
SHORT = ("docs/guide/", "docs/develop/", "docs/README.md")
# References: looked things up in, not read, so they may be longer.
REFERENCES = ("docs/develop/games/adapter-reference.md", "docs/develop/api/", "docs/guide/devices-list.md")
# Working notes that aren't published.
NOTES = ("docs/protocols/", "docs/research/", "docs/design/")
# Not in the table of contents: a page for every release, and the notes.
NOT_LISTED = (SUMMARY, "docs/releases/", *NOTES)
# Links of our own that name the repository on GitHub.
OWN_URL = re.compile(r"https://github\.com/Dragonstone787/candela/(?:blob|tree)/main/([^\s)\"'`<>]+)")
# Files whose "docs/…" may be another project's.
FOREIGN = ("docs/", "web/vendor/", "THIRD-PARTY", "scripts/check-docs.py")
# Pages of other projects that our code names as its source, and one example.
NOT_OURS = ("docs/wireless.md", "docs/user/leddevices/network/philipshue.md", "docs/protocols/x.md")
# Here a name in quotes after the page is a short name for it, not a heading.
SHORT_NAMES = ("docs/protocols/",)

# The API: its pages, the service's code, and the test that says who may do what.
API = "docs/develop/api/"
SERVICE = "crates/candela-daemon/src/"
WHO_MAY = "crates/candela-daemon/src/web/tests/security.rs"
METHODS = "GET|POST|PUT|PATCH|DELETE"
ROUTE = re.compile(r"\.route\(\s*\"(/api/[^\"]+)\"\s*,")
# `GET /api/x`, and also `PUT` and `DELETE /api/x` or `GET|POST /api/x`.
DESCRIBED = re.compile(rf"\b((?:{METHODS})(?:(?:`?,? (?:or|and) `?|, |[|/])(?:{METHODS}))*) (/api/[\w{{}}/.%-]*[\w}}])")

FENCE = re.compile(r"^\s*(?:>\s*)*(`{3,}|~{3,})\s*(.*?)\s*$")
HEADING = re.compile(r"^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$")
INLINE_CODE = re.compile(r"(`+)(.+?)\1", re.S)
# [text](target "title"), with one level of brackets inside the target.
LINK = re.compile(r"\]\(\s*(<[^>\n]*>|(?:[^\s()]|\([^\s()]*\))*)(?:\s+(?:\"[^\"]*\"|'[^']*'))?\s*\)")
DEFINITION = re.compile(r"^ {0,3}\[[^\]\n]+\]:[ \t]*(\S+)[ \t]*(?:[\"'(].*)?$", re.M)
ATTRIBUTE = re.compile(r"\b(?:href|src|srcset)\s*=\s*[\"']([^\"']+)[\"']", re.I)
LEAD = re.compile(r"^(?:[-*|] |\d+\. )?\*\*(.+?)\*\*", re.M | re.S)
EXPLICIT_ID = re.compile(r"<[a-z][^>]*\b(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
POINTER = re.compile(r"(?<![\w/.:-])docs/[\w./-]*\w\.(?:md|json|py|toml)\b")
# The heading named with a pointer: docs/x.md, "Alerts" or docs/x.md ("Alerts"), and "Alerts" in docs/x.md.
NAMED = re.compile(r"^[`)]*(?:,?\s+|\s*\()[\"“]([^\"”]{2,80})[\"”]")
NAMED_BEFORE = re.compile(r"[\"“]([^\"”]{2,80})[\"”]\s+in\s+`?$")


def repository_files():
    """Every file git knows or would add, with "/" between folders."""
    out = subprocess.run(
        ["git", "-C", ROOT, "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        check=True, capture_output=True).stdout.decode()
    return {f for f in out.split("\0") if f and os.path.exists(os.path.join(ROOT, f))}


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8", errors="replace") as f:
        return f.read()


def blank(match):
    """The same number of lines, without the text."""
    return "\n" * match.group(0).count("\n") or " "


class Page:
    """A Markdown file: its text without code, its anchors and its code blocks."""

    def __init__(self, path):
        self.path = path
        text = read(path)
        self.lines = text.count("\n") + (not text.endswith("\n"))
        self.blocks = []  # (line, what the fence says, text)
        self.headings = []
        prose, fence, block = [], None, None
        for number, line in enumerate(text.split("\n"), 1):
            mark = FENCE.match(line)
            if fence:
                if mark and mark.group(1).startswith(fence) and not mark.group(2):
                    self.blocks.append((block[0], block[1], "\n".join(block[2])))
                    fence = None
                else:
                    block[2].append(line)
                prose.append("")
            elif mark:
                fence, block = mark.group(1), (number, mark.group(2), [])
                prose.append("")
            else:
                prose.append(line)
        self.unclosed = block[0] if fence else None
        for line in prose:
            heading = HEADING.match(line)
            if heading:
                self.headings.append(plain(heading.group(2)))
        prose = re.sub(r"<!--.*?-->", blank, "\n".join(prose), flags=re.S)
        self.anchors = anchors(self.headings) | set(EXPLICIT_ID.findall(prose))
        # What a pointer may name: a heading, or bold words that begin a paragraph.
        self.names = self.headings + [plain(m) for m in LEAD.findall(prose)]
        self.prose = INLINE_CODE.sub(blank, prose)

    def links(self):
        """(line, target) of every link and picture."""
        for pattern in (LINK, DEFINITION, ATTRIBUTE):
            for m in pattern.finditer(self.prose):
                line = self.prose.count("\n", 0, m.start()) + 1
                target = m.group(1).strip("<>")
                if pattern is ATTRIBUTE and m.group(0).lower().startswith("srcset"):
                    for part in target.split(","):
                        yield line, part.split()[0]
                else:
                    yield line, html.unescape(target)


def plain(heading):
    """A heading as it is read: no links, code marks or emphasis."""
    heading = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    heading = re.sub(r"<[^>]+>", "", heading)
    return html.unescape(re.sub(r"[`*]", "", heading)).strip()


def anchors(headings):
    """The anchors GitHub gives the headings of one page."""
    found, seen = set(), {}
    for heading in headings:
        slug = re.sub(r"[^\w\- ]", "", heading.lower()).replace(" ", "-")
        count = seen.get(slug, 0)
        seen[slug] = count + 1
        found.add(f"{slug}-{count}" if count else slug)
    return found


def routes(text):
    """The routes in a file of the service: (path, method)."""
    tests = text.find("#[cfg(test)]\nmod tests {")
    text = text if tests < 0 else text[:tests]
    for m in ROUTE.finditer(text):
        depth, end = 1, m.end()
        while depth and end < len(text):
            depth += {"(": 1, ")": -1}.get(text[end], 0)
            end += 1
        for method in re.findall(r"\b(get|post|put|patch|delete)\(", text[m.end():end]):
            yield m.group(1), method.upper()


def route_of(path, known):
    """The route that answers a path written with names or with examples in it."""
    parts = urllib.parse.unquote(path.split("?")[0]).split("/")
    fits = [r for r in known if len(r.split("/")) == len(parts)
            and all(a == b or a.startswith("{") for a, b in zip(r.split("/"), parts))]
    return min(fits, key=lambda r: r.count("{"), default=None)


class Check:
    def __init__(self):
        self.files = repository_files()
        self.folders = {os.path.dirname(f) for f in self.files}
        for folder in list(self.folders):
            while folder:
                folder = os.path.dirname(folder)
                self.folders.add(folder)
        self.pages = {}
        self.problems = []
        self.counts = {"links": 0, "examples": 0, "pointers": 0, "routes": 0}

    def page(self, path):
        if path not in self.pages:
            self.pages[path] = Page(path)
        return self.pages[path]

    def problem(self, path, line, text):
        self.problems.append((path, line, text))

    def target(self, path, line, target, base):
        """One link of a page, or one of our own links on GitHub."""
        self.counts["links"] += 1
        name, _, anchor = target.partition("#")
        name = urllib.parse.unquote(name)
        there = path if not name else os.path.normpath(os.path.join(base, name)).replace(os.sep, "/")
        there = "" if there == "." else there
        if (there + "/").startswith(NOTES) and path.endswith(".md") and not path.startswith((*NOTES, "docs/releases/")):
            self.problem(path, line, f"{target}: {there} isn't in the public repository")
            return
        if there not in self.files:
            if there not in self.folders:
                self.problem(path, line, f"{target}: there is no {there}")
            return
        if anchor and there.endswith(".md"):
            if urllib.parse.unquote(anchor) not in self.page(there).anchors:
                self.problem(path, line, f"{target}: {there} has no heading #{anchor}")

    def links(self, path):
        for line, target in self.page(path).links():
            own = OWN_URL.match(target)
            if own:
                self.target(path, line, own.group(1), "")
            elif target.startswith("/"):
                self.problem(path, line, f"{target}: write it relative to this page")
            elif target and not re.match(r"[a-z][a-z0-9+.-]*:|//", target, re.I):
                self.target(path, line, target, os.path.dirname(path))

    def length(self, path):
        lines = self.page(path).lines
        if path.startswith(SHORT) and not path.startswith(REFERENCES) and lines > MAX_LINES:
            self.problem(path, lines, f"{lines} lines; split it, {MAX_LINES} is the most")

    def examples(self, path):
        page = self.page(path)
        if page.unclosed:
            self.problem(path, page.unclosed, "this code block has no end")
        for line, info, text in page.blocks:
            if info.split()[:1] == ["json"]:
                self.counts["examples"] += 1
                try:
                    json.loads(text)
                except ValueError as e:
                    self.problem(path, line, f"this block is marked json and isn't: {e}")

    def contents(self):
        """docs/SUMMARY.md against the pages there are."""
        if SUMMARY not in self.files:
            self.problem(SUMMARY, 1, "it is missing")
            return 0, 0
        listed, drafts = {}, 0
        for line, target in self.page(SUMMARY).links():
            if not target:
                drafts += 1
                continue
            path = os.path.normpath(os.path.join("docs", target)).replace(os.sep, "/")
            if path in listed:
                self.problem(SUMMARY, line, f"{target} is already in line {listed[path]}")
            listed.setdefault(path, line)
        for path in sorted(self.files):
            if path.startswith("docs/") and path.endswith(".md") and not path.startswith(NOT_LISTED):
                if path not in listed:
                    title = (self.page(path).headings or ["Title"])[0]
                    self.problem(SUMMARY, 1, f"{path} is missing; add: - [{title}]({path[5:]})")
        return len(listed), drafts

    def api(self):
        """The routes in the code against the pages about them."""
        known = {}
        for path in sorted(self.files):
            if path.startswith(SERVICE) and path.endswith(".rs") and "/tests" not in path:
                for route, method in routes(read(path)):
                    known.setdefault(route, {})[method] = path
        self.counts["routes"] = sum(map(len, known.values()))
        said, front = set(), ""
        for path in sorted(f for f in self.files if f.startswith(API) and f.endswith(".md")):
            text = read(path)
            for m in DESCRIBED.finditer(re.sub(r"\s+", " ", text)):
                route = route_of(m.group(2), known)
                for method in re.findall(METHODS, m.group(1)):
                    if route and method in known[route]:
                        said.add((route, method))
                    else:
                        line = text.count("\n", 0, max(text.find(m.group(2)), 0)) + 1
                        self.problem(path, line, f"{method} {m.group(2)}: the service has no such route")
            if path == API + "README.md":
                front = text
        for route, methods in sorted(known.items()):
            for method, path in sorted(methods.items()):
                if (route, method) not in said:
                    self.problem(path, 1, f"{method} {route} isn't described in {API}")
        # What only works from this PC: the front page's list against the test's.
        listed = {(route_of(m.group(2), known), method)
                  for m in DESCRIBED.finditer(re.sub(r"\s+", " ", front.partition("### This PC only")[2].partition("Some of these")[0]))
                  for method in re.findall(METHODS, m.group(1))}
        tested = {(route_of(uri, known), method)
                  for block in re.findall(r"const THIS_PC_ONLY\w*:.*?\n\];", read(WHO_MAY), re.S)
                  for method, uri in re.findall(r"\(\s*\"(\w+)\"\s*,\s*\"([^\"]+)\"", block)}
        for route, method in sorted(tested - listed, key=str):
            self.problem(API + "README.md", 1, f"{method} {route} is missing under “This PC only”")
        # Reads needn't be in the test.
        for route, method in sorted((x for x in listed - tested if x[1] != "GET"), key=str):
            self.problem(API + "README.md", 1, f"{method} {route} is under “This PC only”, but not in {WHO_MAY}")

    def pointers(self, path):
        """What the code, the website and the scripts say about docs/."""
        text = read(path)
        # A comment's text over several lines, as one: the pointers wrap.
        text = re.sub(r"\n[ \t]*(?://[/!]?|#|\*|--)?[ \t]*", "\n", text)
        for m in OWN_URL.finditer(text):
            self.target(path, text.count("\n", 0, m.start()) + 1, m.group(1).rstrip(".,;"), "")
        for m in POINTER.finditer(text):
            line, there = text.count("\n", 0, m.start()) + 1, m.group(0)
            if there in NOT_OURS or there.startswith(NOTES) and "/".join(there.split("/")[:2]) not in self.folders:
                continue
            self.counts["pointers"] += 1
            if there not in self.files:
                self.problem(path, line, f"{there}: there is no such page")
                continue
            named = (NAMED.match(text[m.end():m.end() + 120])
                     or NAMED_BEFORE.search(text[max(0, m.start() - 100):m.start()]))
            if named and there.endswith(".md") and not there.startswith(SHORT_NAMES):
                name = " ".join(named.group(1).split())
                if not any(h.lower().startswith(name.lower()) for h in self.page(there).names):
                    self.problem(path, line, f"{there} has no heading “{name}”")

    def run(self):
        ours = sorted(f for f in self.files if f.endswith(".md")
                      and (f.startswith("docs/") or "/" not in f or f.startswith(".github/")))
        for path in ours:
            self.links(path)
            self.length(path)
            if path.startswith(SHORT):
                self.examples(path)
        listed, drafts = self.contents()
        self.api()
        for path in sorted(self.files):
            if path.startswith(FOREIGN) or not path.endswith((
                    ".rs", ".js", ".mjs", ".css", ".html", ".sh", ".py", ".ps1", ".yml", ".toml", ".txt", ".md")):
                continue
            self.pointers(path)
        for path, line, text in self.problems:
            print(f"{path}:{line}: {text}")
        counts = self.counts
        print(f"{len(ours)} pages, {counts['links']} links, {counts['examples']} JSON examples, "
              f"{counts['pointers']} pointers from the code, {counts['routes']} routes; {listed} pages in the table of contents, "
              f"{drafts} still to be written: "
              + (f"{len(self.problems)} problems." if self.problems else "all right."))
        return 1 if self.problems else 0


if __name__ == "__main__":
    if len(sys.argv) > 1:
        print(__doc__)
        sys.exit(0 if sys.argv[1] in ("-h", "--help") else 2)
    sys.exit(Check().run())
