#!/usr/bin/env python3
"""Builds the static pages in public/ from src/layout.html + src/pages/*.html.

Each page starts with a front-matter comment:

    <!--
    title: Platform · FLUXORYN
    description: ...
    nav: platform            (which nav item is current; empty for none)
    close: yes               (render the shared footer close; default yes)
    body_class: page-lab     (optional)
    head: <link ...>         (optional, extra head markup, may repeat)
    script: /js/hero.js      (optional, may repeat; ES modules use "module:/js/x.js")
    -->

Usage: python3 tools/build_pages.py   (run from the frontend/ directory)
The generated HTML is committed, so the container needs no build step.
"""
from __future__ import annotations

import html
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
OUT = ROOT / "public"

NAV = [
    ("platform", "/platform", "Platform"),
    ("consulting", "/consulting", "Consulting"),
    ("solutions", "/solutions", "Solutions"),
    ("broadcast", "/broadcast", "Broadcast"),
    ("perspectives", "/perspectives", "Perspectives"),
    ("company", "/company", "Company"),
]

CLOSE = """      <div class="close">
        <div>
          <p class="eyebrow">FLUXORYN</p>
          <h2>The Future Is Not Planned.<br />It Is Orchestrated.</h2>
        </div>
        <div>
          <p>Tomorrow's supply chains will not simply process more data. They will understand what is changing, anticipate what comes next, evaluate alternatives, make better decisions, learn from outcomes and continuously adapt.</p>
          <p class="strong close-note">This is not the next generation of planning. This is what comes after planning.</p>
          <div class="cta-row"><a class="cta on-dark" href="/contact">Start a Conversation <span class="arrow" aria-hidden="true">→</span></a></div>
        </div>
      </div>"""

FRONT = re.compile(r"^\s*<!--(.*?)-->\s*", re.S)


def parse(text: str) -> tuple[dict[str, list[str]], str]:
    m = FRONT.match(text)
    if not m:
        raise ValueError("missing front matter")
    meta: dict[str, list[str]] = {}
    for line in m.group(1).strip().splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        meta.setdefault(key.strip(), []).append(value.strip())
    return meta, text[m.end():]


def build() -> list[str]:
    layout = (SRC / "layout.html").read_text()
    written = []
    for page in sorted((SRC / "pages").glob("*.html")):
        meta, body = parse(page.read_text())
        first = lambda k, d="": meta.get(k, [d])[0]  # noqa: E731
        active = first("nav")
        nav = "\n".join(
            f'        <a href="{href}"{" aria-current=\"page\"" if key == active else ""}>{label}</a>'
            for key, href, label in NAV
        )
        scripts = []
        for s in meta.get("script", []):
            if s.startswith("module:"):
                scripts.append(f'  <script type="module" src="{s[7:]}"></script>')
            else:
                scripts.append(f'  <script src="{s}" defer></script>')
        out = (
            layout.replace("{{title}}", html.escape(first("title", "FLUXORYN"), quote=True))
            .replace("{{description}}", html.escape(first("description"), quote=True))
            .replace("{{body_class}}", first("body_class"))
            .replace("{{head_extra}}", "\n".join(f"  {h}" for h in meta.get("head", [])))
            .replace("{{nav}}", nav)
            .replace("{{close}}", CLOSE if first("close", "yes") == "yes" else "")
            .replace("{{scripts}}", "\n".join(scripts))
            .replace("{{content}}", body.rstrip())
        )
        leftover = re.findall(r"\{\{\w+\}\}", out)
        if leftover:
            raise ValueError(f"{page.name}: unreplaced {leftover}")
        target = OUT / page.name
        target.write_text(out)
        written.append(target.name)
    return written


if __name__ == "__main__":
    files = build()
    print("built:", ", ".join(files))
    sys.exit(0)
