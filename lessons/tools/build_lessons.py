# SPDX-License-Identifier: MIT OR Apache-2.0
"""Renders the lessons' pictures with ProtoStar itself, and makes the book.

    python -I lessons/tools/build_lessons.py              # both
    python -I lessons/tools/build_lessons.py --book       # only the book
    python -I lessons/tools/build_lessons.py mattes       # one lesson's pictures, and the book

It needs target/release/protostar (cargo build --release -p protostar-cli).
The book, lessons/book.html, is one file with its pictures in it.
Python's standard library only.
"""

import base64
import html
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LESSONS = ROOT / "lessons"
EXE = ROOT / "target" / "release" / ("protostar.exe" if os.name == "nt" else "protostar")


def order():
    """The lessons in order, from the one list there is."""
    source = (ROOT / "crates/protostar-commands/src/lessons.rs").read_text(encoding="utf-8")
    return re.findall(r'"([a-z-]+)"', re.search(r"lessons!\[(.*?)\];", source, re.S)[1])


def pictures(lesson):
    plan = json.loads((LESSONS / lesson / "lesson.json").read_text(encoding="utf-8"))
    for p in plan["pictures"]:
        # A comp of its own, so one picture's changes aren't in the next.
        requests = [{"cmd": "lesson.open", "id": lesson}]
        requests += plan["solution"] if p.get("solved") else []
        requests += p.get("do", [])
        frame = p.get("frame", plan["comp"]["frame"])
        path = (LESSONS / lesson / p["file"]).as_posix()
        requests.append({"cmd": "render.frame", "node": p["node"], "frame": frame, "path": path})
        text = "\n".join(map(json.dumps, requests)) + "\n"
        out = subprocess.run([str(EXE), "run"], input=text, capture_output=True, text=True, encoding="utf-8")
        for line in out.stdout.splitlines():
            if not json.loads(line)["ok"]:
                sys.exit(f"{lesson}/{p['file']}: {line}")
        if out.returncode:
            sys.exit(out.stderr)
        print(f"{lesson}/{p['file']}")


def inline(text):
    """Code, bold, emphasis and links in a line of markdown."""
    parts = re.split(r"(`[^`]+`)", text)
    for i, part in enumerate(parts):
        if part.startswith("`"):
            parts[i] = f"<code>{html.escape(part[1:-1])}</code>"
            continue
        part = html.escape(part, quote=False)
        part = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", part)
        part = re.sub(r"\*(.+?)\*", r"<em>\1</em>", part)
        # Another lesson is a place in the book; anything else is left as words.
        part = re.sub(r"\[([^\]]+)\]\(\.\./([a-z-]+)/lesson\.md(?:#[a-z-]+)?\)", r'<a href="#\2">\1</a>', part)
        part = re.sub(r"\[([^\]]+)\]\((https?://[^)]+)\)", r'<a href="\2">\1</a>', part)
        parts[i] = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", part)
    return "".join(parts)


def to_html(markdown, folder):
    """The markdown the lessons use: headings, lists, tables, code, pictures."""
    out = []
    for block in re.split(r"\n\s*\n", markdown.strip()):
        lines = block.split("\n")
        first = lines[0]
        if first.startswith("```"):
            out.append("<pre>" + html.escape("\n".join(lines[1:-1])) + "</pre>")
        elif m := re.match(r"(#+) (.*?)(?: \{#([\w-]+)\})?$", first):
            level = len(m[1])
            out.append(f"<h{level}>{inline(m[2])}</h{level}>")
            if len(lines) > 1:
                out.append(to_html("\n".join(lines[1:]), folder))
        elif first.startswith("!["):
            figures = []
            for line in lines:
                alt, name = re.match(r"!\[(.*?)\]\((.*?)\)", line).groups()
                data = base64.b64encode((folder / name).read_bytes()).decode()
                figures.append(
                    f'<figure><img alt="{html.escape(alt)}" src="data:image/jpeg;base64,{data}">'
                    f"<figcaption>{inline(alt)}</figcaption></figure>"
                )
            out.append(f'<div class="row n{len(figures)}">' + "".join(figures) + "</div>")
        elif first.startswith("|"):
            rows = [[inline(c.strip()) for c in line.strip("|").split("|")] for line in lines]
            head = "".join(f"<th>{c}</th>" for c in rows[0])
            body = "".join("<tr>" + "".join(f"<td>{c}</td>" for c in r) + "</tr>" for r in rows[2:])
            out.append(f"<table><tr>{head}</tr>{body}</table>")
        elif m := re.match(r"(-|\d+\.) ", first):
            tag = "ul" if m[1] == "-" else "ol"
            items = re.split(r"\n(?=(?:-|\d+\.) )", block)
            items = [re.sub(r"^(?:-|\d+\.) ", "", i).replace("\n", " ") for i in items]
            items = [re.sub(r" +", " ", i) for i in items]
            out.append(f"<{tag}>" + "".join(f"<li>{inline(i)}</li>" for i in items) + f"</{tag}>")
        else:
            out.append(f"<p>{inline(' '.join(lines))}</p>")
    return "\n".join(out)


STYLE = """
:root{color-scheme:dark}
body{margin:0;background:#161617;color:#f1f0ee;font:17px/1.6 Inter,"Segoe UI",system-ui,sans-serif}
main{max-width:800px;margin:0 auto;padding:40px 20px 120px}
h1{font-size:34px;line-height:1.2;margin:0 0 12px}h2{margin:36px 0 8px;font-size:22px}h3{margin:28px 0 4px;font-size:18px}
a{color:#ffb454}code{font:14px "JetBrains Mono",Consolas,monospace;background:#29292c;padding:2px 5px;border-radius:4px}
pre{font:14px/1.5 "JetBrains Mono",Consolas,monospace;background:#1e1e20;padding:14px 16px;border-radius:8px;overflow:auto}
table{border-collapse:collapse;margin:16px 0;width:100%}th,td{text-align:left;padding:8px 10px;border-bottom:1px solid #404045;vertical-align:top}
th{color:#a8a7a4;font-weight:600}
section{border-top:1px solid #404045;margin-top:72px;padding-top:40px}.muted,figcaption{color:#a8a7a4}
.row{display:grid;gap:12px;margin:20px 0}.n2{grid-template-columns:1fr 1fr}.n3{grid-template-columns:1fr 1fr 1fr}
figure{margin:0}img{width:100%;display:block;border-radius:8px}figcaption{font-size:14px;line-height:1.4;margin-top:6px}
.contents li{margin:8px 0}
@media(max-width:600px){.n2,.n3{grid-template-columns:1fr}}
"""


def book(lessons):
    contents, sections = [], []
    for number, lesson in enumerate(lessons, 1):
        folder = LESSONS / lesson
        plan = json.loads((folder / "lesson.json").read_text(encoding="utf-8"))
        comp = plan["comp"]
        contents.append(
            f'<li><a href="#{lesson}">{html.escape(comp["label"])}</a> '
            f'<span class="muted">{plan["minutes"]} min. {html.escape(comp["summary"])}</span></li>'
        )
        text = to_html((folder / "lesson.md").read_text(encoding="utf-8"), folder)
        sections.append(
            f'<section id="{lesson}"><p class="muted">Lesson {number} of {len(lessons)}, about {plan["minutes"]} minutes</p>'
            f'{text}<p class="muted">Its comp: Menu, File, Open a lesson, {html.escape(comp["label"])}.</p></section>'
        )
    page = (
        '<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">'
        f"<title>Compositing, with ProtoStar</title><style>{STYLE}</style></head><body><main>"
        "<h1>Compositing, with ProtoStar</h1><p>The ideas of 2D compositing, in order. Each lesson has a small comp "
        "to try it on, and a task. Open it from ProtoStar's menu, and Check it tells you how you did.</p>"
        f'<ol class="contents">{"".join(contents)}</ol>{"".join(sections)}</main></body></html>'
    )
    (LESSONS / "book.html").write_text(page, encoding="utf-8", newline="\n")
    print(f"lessons/book.html, {len(page) / 1e6:.1f} MB")


def main():
    lessons = order()
    asked = [a for a in sys.argv[1:] if not a.startswith("--")]
    for a in asked:
        if a not in lessons:
            sys.exit(f"There is no lesson called {a}: {', '.join(lessons)}")
    if "--book" not in sys.argv:
        for lesson in asked or lessons:
            pictures(lesson)
    book(lessons)


if __name__ == "__main__":
    main()
