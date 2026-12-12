#!/usr/bin/env python3
"""Subset the first-screen glyphs of every page into a tiny inline woff2.

The theme vendors LXGW WenKai GB Screen as 259 unicode-range subsets; even
preloading the ones a page needs leaves a window where a slow connection
paints a fallback face first. This script reads the `critical_text` front
matter written by the converter, merges the vendored subsets, and emits one
base64 woff2 per page containing exactly the glyphs of its first screen.

Usage: python critical-fonts.py <content-dir> <gb-screen-fonts-dir> <out.json>
"""

import base64
import io
import json
import os
import re
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from fontTools import subset
from fontTools.merge import Merger
from fontTools.ttLib import TTFont

TEXT_RE = re.compile(r'^critical_text = ("(?:[^"\\]|\\.)*")$', re.MULTILINE)
RANGE_RE = re.compile(
    r'url\("\.\./fonts/lxgw-wenkai-gb-screen/(\d+)\.woff2"\).*?unicode-range:([^;]+);'
)
def parse_front(path: Path) -> str:
    raw = path.read_text(encoding="utf-8", errors="replace")
    if not raw.startswith("+++"):
        return ""
    end = raw.find("\n+++", 3)
    if end < 0:
        return ""
    match = TEXT_RE.search(raw[: end + 4])
    if not match:
        return ""
    try:
        return json.loads(match.group(1))
    except json.JSONDecodeError:
        return ""


def subset_ranges(css: Path) -> list[tuple[int, list[tuple[int, int]]]]:
    text = css.read_text(encoding="utf-8")
    out = []
    for match in RANGE_RE.finditer(text):
        ranges = []
        for part in match.group(2).split(","):
            value = part.strip().lower().removeprefix("u+")
            if not value:
                continue
            if "-" in value:
                start, end = value.split("-")
                ranges.append((int(start, 16), int(end, 16)))
            else:
                code = int(value, 16)
                ranges.append((code, code))
        out.append((int(match.group(1)), ranges))
    return out


def needed_subsets(text: str, ranges) -> list[int]:
    codes = {ord(ch) for ch in text}
    needed = set()
    for index, spans in ranges:
        for start, end in spans:
            if any(start <= code <= end for code in codes):
                needed.add(index)
                break
    return sorted(needed)


def subset_page(task):
    path, text, vocab_path = task
    font = TTFont(vocab_path)
    options = subset.Options()
    options.flavor = "woff2"
    options.desubroutinize = True
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(text=text)
    subsetter.subset(font)
    buffer = io.BytesIO()
    font.flavor = "woff2"
    font.save(buffer)
    return path, base64.b64encode(buffer.getvalue()).decode("ascii")


def main():
    if len(sys.argv) != 4:
        raise SystemExit("usage: critical-fonts.py <content-dir> <fonts-dir> <out.json>")
    content = Path(sys.argv[1]).resolve()
    fonts_dir = Path(sys.argv[2]).resolve()
    out_path = Path(sys.argv[3]).resolve()

    pages = []
    for path in sorted(content.rglob("*.md")):
        if any(part.startswith(".") for part in path.relative_to(content).parts):
            continue
        text = parse_front(path)
        if text.strip():
            pages.append((str(path), text))
    if not pages:
        out_path.write_text("{}", encoding="utf-8")
        return

    vocab = "".join(sorted({ch for _, text in pages for ch in text}))
    css_path = fonts_dir.parent.parent / "css" / "fonts.css"
    ranges = subset_ranges(css_path) if css_path.exists() else []
    needed = set(needed_subsets(vocab, ranges)) if ranges else set()

    files = sorted(
        (p for p in fonts_dir.glob("*.woff2") if p.stem.isdigit()),
        key=lambda p: int(p.stem),
    )
    if needed:
        files = [p for p in files if int(p.stem) in needed]
    sources = []
    for path in files:
        font = TTFont(path)
        font.flavor = None
        sources.append(font)
    merged = Merger().merge(sources)

    options = subset.Options()
    options.flavor = "woff2"
    options.desubroutinize = True
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(text=vocab)
    subsetter.subset(merged)

    handle, vocab_path = tempfile.mkstemp(suffix=".ttf")
    os.close(handle)
    merged.flavor = None
    merged.save(vocab_path)

    jobs = min(8, os.cpu_count() or 1)
    results = {}
    try:
        with ProcessPoolExecutor(max_workers=jobs) as pool:
            for path, data in pool.map(
                subset_page, [(path, text, vocab_path) for path, text in pages], chunksize=8
            ):
                results[path] = data
    finally:
        try:
            os.unlink(vocab_path)
        except OSError:
            pass

    out_path.write_text(json.dumps(results), encoding="utf-8")


if __name__ == "__main__":
    main()
