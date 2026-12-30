#!/usr/bin/env python3
"""A preprocessor for mdBook (docs/book.toml): the pages are written for GitHub, and
some things there don't work in a website made of docs/ alone.

- A link to a file outside docs/, or to one that isn't in the table of contents,
  becomes a link to that file on GitHub; one to a README.md goes to index.html.
- A ```mermaid block becomes the element that docs/assets/diagrams.js draws.

mdBook sends the whole book as JSON and reads it back. Standard library only.
"""

import html
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GITHUB = "https://github.com/Dragonstone787/candela"
MERMAID = re.compile(r"^```mermaid\n(.*?)^```$", re.M | re.S)
# Code first, so that a link inside it is left alone.
CODE_OR_LINK = re.compile(r"^(```+|~~~+).*?^\1`*~*$|(`+)[^`].*?\2|\]\(([^()\s]+)", re.M | re.S)


def chapters(items):
    for item in items:
        chapter = item.get("Chapter") if isinstance(item, dict) else None
        if chapter:
            yield chapter
            yield from chapters(chapter["sub_items"])


def link(target, folder, pages):
    """Where a link of a page in docs/<folder> has to go in the website."""
    name, hash_, anchor = target.partition("#")
    if not name or re.match(r"[a-z][a-z0-9+.-]*:|/", name, re.I):
        return target
    path = os.path.normpath(os.path.join("docs", folder, name)).replace(os.sep, "/")
    full = os.path.join(ROOT, path)
    inside = path.startswith("docs/") and (path[5:] in pages or not path.endswith(".md"))
    if inside and path.endswith("/README.md"):
        return f"{name[:-len('README.md')]}index.md{hash_}{anchor}"  # mdBook's name for it
    if (inside and os.path.isfile(full)) or not os.path.exists(full):
        return target
    kind = "tree" if os.path.isdir(full) else "blob"
    return f"{GITHUB}/{kind}/main/{path}{hash_}{anchor}"


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "supports":
        sys.exit(0 if sys.argv[2] == "html" else 1)
    _, book = json.load(sys.stdin)
    items = book["items"]
    pages = {c["source_path"] for c in chapters(items) if c.get("source_path")}
    for chapter in chapters(items):
        if not chapter.get("source_path"):
            continue
        folder = os.path.dirname(chapter["source_path"])
        text = MERMAID.sub(lambda m: f'<pre class="mermaid">{html.escape(m.group(1))}</pre>', chapter["content"])
        chapter["content"] = CODE_OR_LINK.sub(
            lambda m: "](" + link(m.group(3), folder, pages) if m.group(3) else m.group(0), text)
    json.dump(book, sys.stdout)


if __name__ == "__main__":
    main()
