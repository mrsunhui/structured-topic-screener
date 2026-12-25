#!/usr/bin/env python3
# -*- coding: utf-8 -*-
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

from docx import Document
from pypdf import PdfReader

HERE = Path(__file__).resolve().parent
DOCX = HERE / "结构化选题成熟度筛查表_量化设计与验证方案_讨论稿v0.1.docx"
PDF = HERE / "quant_preview.pdf"
TOC_JSON = HERE / "toc_pages_quant.json"


def norm(s: str) -> str:
    return re.sub(r"\s+", "", s).replace("\u3000", "").replace("\xa0", "")


def main():
    info = json.loads(TOC_JSON.read_text(encoding="utf-8"))
    titles = info["titles"]
    reader = PdfReader(str(PDF))
    texts = [norm((p.extract_text() or "")) for p in reader.pages]

    usage_idx = next(i for i, t in enumerate(texts) if "这份文件把" in t)
    start_idx = next(i for i, t in enumerate(texts) if "原指南把选题论证拆成" in t)

    pages = {"摘要与使用说明": usage_idx + 1}
    cursor = start_idx
    missing = []
    for title in titles[1:]:
        n = norm(title)
        found = next((i for i in range(cursor, len(texts)) if n in texts[i]), None)
        if found is None:
            missing.append(title)
        else:
            pages[title] = found + 1
            cursor = found

    if missing:
        print("MISSING:", missing)
        sys.exit(1)

    for t in titles:
        print(f"{pages[t]:>3}  {t}")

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
    info["pages"] = pages
    TOC_JSON.write_text(json.dumps(info, ensure_ascii=False, indent=2), encoding="utf-8")
    print("replaced", replaced)


if __name__ == "__main__":
    main()
