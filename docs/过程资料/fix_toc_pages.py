#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Read the rendered preview PDF, find H1 pages, and replace TOC placeholders."""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

from docx import Document
from pypdf import PdfReader

HERE = Path(__file__).resolve().parent
DOCX = HERE / "手术护理方向专业期刊选题指南_修订版_v2.docx"
PDF = HERE / "preview_v2.pdf"
TOC_JSON = HERE / "toc_pages.json"


def norm(s: str) -> str:
    return re.sub(r"\s+", "", s).replace("\u3000", "").replace("\xa0", "")


def main():
    info = json.loads(TOC_JSON.read_text(encoding="utf-8"))
    titles = info["titles"]
    reader = PdfReader(str(PDF))
    texts = [norm((p.extract_text() or "")) for p in reader.pages]

    # usage page: body-specific sentence
    usage_idx = next(i for i, t in enumerate(texts) if "这本手册不替你决定写什么" in t)
    # content starts on the first page containing the opening sentence of ch.1
    start_idx = next(i for i, t in enumerate(texts) if "手术护理方向的选题" in t and "一个题目能否" in t)

    pages = {}
    pages["使用说明"] = usage_idx + 1
    cursor = start_idx
    missing = []
    for title in titles[1:]:
        n = norm(title)
        found = None
        for i in range(cursor, len(texts)):
            if n in texts[i]:
                found = i
                break
        if found is None:
            missing.append(title)
        else:
            pages[title] = found + 1
            cursor = found
    if missing:
        print("MISSING:", missing)
        # print table of contents pages and a short snippet around body starts for debugging
        for i, t in enumerate(texts[:8]):
            print(i + 1, t[:120])
        sys.exit(1)

    # Report
    for t in titles:
        print(f"{pages[t]:>3}  {t}")

    # Replace placeholder runs
    doc = Document(str(DOCX))
    replaced = 0
    for p in doc.paragraphs:
        for r in p.runs:
            m = re.fullmatch(r"@@TOCPAGE(\d+)@@", r.text.strip())
            if m:
                i = int(m.group(1))
                r.text = str(pages[titles[i]])
                replaced += 1
    assert replaced == len(titles), (replaced, len(titles))

    doc.save(str(DOCX))
    # update page map json for later checks
    info["pages"] = pages
    TOC_JSON.write_text(json.dumps(info, ensure_ascii=False, indent=2), encoding="utf-8")
    print("replaced", replaced, "TOC page number runs in", DOCX)


if __name__ == "__main__":
    main()
