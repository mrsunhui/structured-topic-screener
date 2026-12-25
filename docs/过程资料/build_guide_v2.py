#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Build the revised (v2) edition of 手术护理方向专业期刊选题指南.

The original DOCX is used as a style template: page size, headers, footers,
numbering and core styles are preserved. Body content is rebuilt and expanded.
"""

from __future__ import annotations

import copy
import json
import re
from pathlib import Path

from docx import Document
from docx.enum.table import WD_CELL_VERTICAL_ALIGNMENT, WD_TABLE_ALIGNMENT
from docx.enum.text import WD_ALIGN_PARAGRAPH, WD_BREAK, WD_TAB_ALIGNMENT, WD_TAB_LEADER
from docx.oxml import OxmlElement, parse_xml
from docx.oxml.ns import nsdecls, qn
from docx.shared import Pt, RGBColor, Twips

HERE = Path(__file__).resolve().parent
SRC = HERE / "原版_手术护理方向专业期刊选题指南.docx"
OUT = HERE / "手术护理方向专业期刊选题指南_修订版_v2.docx"
TOC_JSON = HERE / "toc_pages.json"

H1_TITLES = [
    "使用说明",
    "一、选题的五道关卡",
    "二、从临床现象中发现候选题",
    "三、五维筛选：这个问题值不值得研究",
    "四、把现象转化为研究问题",
    "五、证据检索：先把证据找全",
    "六、从证据比较到真实空白",
    "七、让创新落在实质内容上",
    "八、根据问题选择研究设计",
    "九、用结局指标支撑可信度",
    "十、样本量与统计分析计划",
    "十一、系统评估可行性",
    "十二、伦理审查、注册与数据治理",
    "十三、根据资源条件调整选题策略",
    "十四、目标期刊匹配",
    "十五、把研究写成规范题目",
    "十六、定题前的选题论证卡",
    "十七、完整示例：手术患者交接质量改进",
    "十八、专业期刊常见退稿风险",
    "结语",
    "附录A　一页纸选题论证卡（打印版）",
    "附录B　文献检索记录与证据矩阵",
    "附录C　结局指标定义与样本量计划",
    "附录D　目标期刊匹配表",
    "附录E　方法学工具与报告规范速查",
    "附录F　方法学依据与延伸阅读",
]

# ---------------------------------------------------------------------------
# Low-level helpers
# ---------------------------------------------------------------------------

doc: Document
H1_PPR = None
H2_PPR = None
BULLET_PPR = None
TABLE_NO = 0
_H1_SEEN: list[str] = []


def _set_run_font(run, size=11, east="SimSun", latin="Times New Roman",
                  bold=False, color=None, italic=False):
    run.font.name = latin
    rpr = run._element.get_or_add_rPr()
    rfonts = rpr.rFonts
    if rfonts is None:
        rfonts = OxmlElement("w:rFonts")
        rpr.insert(0, rfonts)
    rfonts.set(qn("w:ascii"), latin)
    rfonts.set(qn("w:hAnsi"), latin)
    rfonts.set(qn("w:eastAsia"), east)
    rfonts.set(qn("w:cs"), latin)
    run.font.size = Pt(size)
    run.font.bold = bool(bold)
    run.font.italic = bool(italic)
    if color:
        run.font.color.rgb = RGBColor.from_string(color)
    return run


def _add_rich_text(p, text, size=11, east="SimSun", latin="Times New Roman",
                   color=None, bold=False):
    """Add text to a paragraph. **text** means bold; \\n means a line break."""
    for li, line in enumerate(text.split("\n")):
        if li:
            r = p.add_run()
            _set_run_font(r, size=size, east=east, latin=latin,
                          bold=bold, color=color)
            r.add_break()
        for i, part in enumerate(line.split("**")):
            if not part:
                continue
            r = p.add_run(part)
            _set_run_font(r, size=size, east=east, latin=latin,
                          bold=bold or (i % 2 == 1), color=color)


def _set_ppr_child(p, child, after_tags):
    """Insert child into paragraph pPr before the first matching following tag."""
    ppr = p._p.get_or_add_pPr()
    ppr.insert_element_before(child, *after_tags)


def add_bottom_border(p, color="8A7050", sz="8", space="12"):
    ppr = p._p.get_or_add_pPr()
    old = ppr.find(qn("w:pBdr"))
    if old is not None:
        ppr.remove(old)
    pbdr = OxmlElement("w:pBdr")
    bottom = OxmlElement("w:bottom")
    bottom.set(qn("w:val"), "single")
    bottom.set(qn("w:color"), color)
    bottom.set(qn("w:sz"), sz)
    bottom.set(qn("w:space"), space)
    pbdr.append(bottom)
    ppr.insert_element_before(
        pbdr,
        "w:shd", "w:tabs", "w:suppressAutoHyphens", "w:kinsoku", "w:wordWrap",
        "w:overflowPunct", "w:topLinePunct", "w:autoSpaceDE", "w:autoSpaceDN",
        "w:bidi", "w:adjustRightInd", "w:snapToGrid", "w:spacing", "w:ind",
        "w:contextualSpacing", "w:mirrorIndents", "w:suppressOverlap", "w:jc",
        "w:textDirection", "w:textAlignment", "w:textboxTightWrap",
        "w:outlineLvl", "w:divId", "w:cnfStyle", "w:rPr", "w:sectPr",
        "w:pPrChange",
    )


def _add_outline_level(p, level):
    ppr = p._p.get_or_add_pPr()
    old = ppr.find(qn("w:outlineLvl"))
    if old is not None:
        ppr.remove(old)
    ol = OxmlElement("w:outlineLvl")
    ol.set(qn("w:val"), str(level))
    ppr.append(ol)


def h1(text):
    if text not in H1_TITLES:
        raise ValueError(f"未在 H1_TITLES 中登记: {text}")
    _H1_SEEN.append(text)
    p = doc.add_paragraph()
    p._p.insert(0, copy.deepcopy(H1_PPR))
    _add_rich_text(p, text, size=15.5, east="Microsoft YaHei", latin="Arial",
                   color="25383D", bold=True)
    _add_outline_level(p, 0)
    return p


def h2(text):
    p = doc.add_paragraph()
    p._p.insert(0, copy.deepcopy(H2_PPR))
    _add_rich_text(p, text, size=12.5, east="Microsoft YaHei", latin="Arial",
                   color="41656B", bold=True)
    _add_outline_level(p, 1)
    return p


def body(text, indent=True, size=11, color=None, after=6, before=0):
    p = doc.add_paragraph()
    pf = p.paragraph_format
    pf.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
    pf.line_spacing = 1.3333333333
    pf.space_after = Pt(after)
    if before:
        pf.space_before = Pt(before)
    if indent:
        pf.first_line_indent = Pt(22)
    _add_rich_text(p, text, size=size, color=color)
    return p


def lead(text):
    """Chapter-opening paragraph: no indent, slightly larger."""
    return body(text, indent=False, size=11.5, color="25383D", after=8)


def bullets(items, size=11):
    for t in items:
        p = doc.add_paragraph()
        p._p.insert(0, copy.deepcopy(BULLET_PPR))
        _add_rich_text(p, t, size=size)
    return None


def page_break():
    p = doc.add_paragraph()
    p.paragraph_format.space_after = Pt(0)
    r = p.add_run()
    r.add_break(WD_BREAK.PAGE)
    return p


def spacer(points=4):
    p = doc.add_paragraph()
    p.paragraph_format.space_after = Pt(0)
    p.paragraph_format.space_before = Pt(0)
    p.paragraph_format.line_spacing = Pt(max(points, 1))
    return p


# ---------------------------------------------------------------------------
# Tables
# ---------------------------------------------------------------------------

def _set_cell_shading(cell, fill):
    tcpr = cell._tc.get_or_add_tcPr()
    old = tcpr.find(qn("w:shd"))
    if old is not None:
        tcpr.remove(old)
    shd = OxmlElement("w:shd")
    shd.set(qn("w:val"), "clear")
    shd.set(qn("w:color"), "auto")
    shd.set(qn("w:fill"), fill)
    # shd comes before tcMar / vAlign etc.
    tcpr.insert_element_before(
        shd, "w:noWrap", "w:tcMar", "w:textDirection", "w:tcFitText",
        "w:vAlign", "w:hideMark", "w:headers", "w:cellIns", "w:cellDel",
        "w:cellMerge", "w:tcPrChange",
    )


def _set_table_borders(table, color="CBD8D9", sz="4", left_only=False):
    tblpr = table._tbl.tblPr
    old = tblpr.find(qn("w:tblBorders"))
    if old is not None:
        tblpr.remove(old)
    borders = OxmlElement("w:tblBorders")
    for edge in ["top", "left", "bottom", "right", "insideH", "insideV"]:
        el = OxmlElement(f"w:{edge}")
        if left_only and edge != "left":
            el.set(qn("w:val"), "nil")
        else:
            el.set(qn("w:val"), "single")
            el.set(qn("w:sz"), "18" if edge == "left" and left_only else sz)
            el.set(qn("w:space"), "0")
            el.set(qn("w:color"), "41656B" if edge == "left" and left_only else color)
        borders.append(el)
    tblpr.insert_element_before(
        borders, "w:shd", "w:tblLayout", "w:tblCellMar", "w:tblLook",
        "w:tblCaption", "w:tblDescription",
    )


def _set_table_cell_margins(table, top=60, left=120, bottom=60, right=120):
    tblpr = table._tbl.tblPr
    old = tblpr.find(qn("w:tblCellMar"))
    if old is not None:
        tblpr.remove(old)
    mar = OxmlElement("w:tblCellMar")
    for edge, w in (("top", top), ("left", left), ("bottom", bottom), ("right", right)):
        el = OxmlElement(f"w:{edge}")
        el.set(qn("w:w"), str(w))
        el.set(qn("w:type"), "dxa")
        mar.append(el)
    tblpr.insert_element_before(
        mar, "w:tblLook", "w:tblCaption", "w:tblDescription",
    )


def _row_cant_split(row, header=False):
    trpr = row._tr.get_or_add_trPr()
    cs = OxmlElement("w:cantSplit")
    if trpr.find(qn("w:cantSplit")) is None:
        trpr.insert_element_before(
            cs, "w:trHeight", "w:tblHeader", "w:tblCellSpacing", "w:jc",
            "w:hidden", "w:ins", "w:del", "w:trPrChange",
        )
    if header:
        th = OxmlElement("w:tblHeader")
        if trpr.find(qn("w:tblHeader")) is None:
            trpr.insert_element_before(
                th, "w:tblCellSpacing", "w:jc", "w:hidden", "w:ins",
                "w:del", "w:trPrChange",
            )


def add_table(caption, headers, rows, widths, *, size=9.5,
              first_col_bold=True, header_size=None,
              row_height=None, blank=False, table_label=None):
    """Add a styled table (with caption unless caption is None)."""
    global TABLE_NO
    TABLE_NO += 1
    label = table_label or f"表 {TABLE_NO}"
    if caption is not None:
        cp = doc.add_paragraph()
        cp.paragraph_format.space_before = Pt(9)
        cp.paragraph_format.space_after = Pt(4)
        cp.paragraph_format.keep_with_next = True
        cp.paragraph_format.line_spacing = 1.15
        _add_rich_text(cp, f"{label}　{caption}", size=9.5,
                       east="Microsoft YaHei", latin="Arial",
                       color="41656B", bold=True)

    table = doc.add_table(rows=1 + len(rows), cols=len(headers))
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    table.autofit = False
    _set_table_borders(table)
    _set_table_cell_margins(table)

    # set widths on both grid and cell
    for c, w in zip(table.columns, widths):
        c.width = Twips(w)

    headers = [str(h) for h in headers]
    hsize = header_size or size

    for j, txt in enumerate(headers):
        cell = table.rows[0].cells[j]
        cell.width = Twips(widths[j])
        _set_cell_shading(cell, "41656B")
        cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER
        p = cell.paragraphs[0]
        p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        p.paragraph_format.space_after = Pt(0)
        p.paragraph_format.line_spacing = 1.1
        _add_rich_text(p, txt, size=hsize, color="FFFFFF", bold=True)
    _row_cant_split(table.rows[0], header=True)

    for i, row in enumerate(rows):
        tr = table.rows[i + 1]
        tr.height = Twips(row_height or 300)
        from docx.enum.table import WD_ROW_HEIGHT_RULE
        tr.height_rule = WD_ROW_HEIGHT_RULE.AT_LEAST
        _row_cant_split(tr)
        for j, txt in enumerate(row):
            cell = tr.cells[j]
            cell.width = Twips(widths[j])
            cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER
            if i % 2 == 1:
                _set_cell_shading(cell, "F7F9F9")
            p = cell.paragraphs[0]
            p.alignment = WD_ALIGN_PARAGRAPH.LEFT
            p.paragraph_format.space_after = Pt(0)
            p.paragraph_format.line_spacing = 1.12
            _add_rich_text(p, str(txt), size=size,
                           color="25383D",
                           bold=(first_col_bold and j == 0))
    return table


def add_callout(label, text, size=10.5):
    """A one-cell shaded callout with a left rule."""
    table = doc.add_table(rows=1, cols=1)
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    table.autofit = False
    table.columns[0].width = Twips(9000)
    _set_table_borders(table, left_only=True)
    _set_table_cell_margins(table, top=100, left=180, bottom=100, right=150)
    cell = table.rows[0].cells[0]
    cell.width = Twips(9000)
    _set_cell_shading(cell, "EDF3F3")
    cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER
    p = cell.paragraphs[0]
    p.paragraph_format.space_after = Pt(2)
    p.paragraph_format.line_spacing = 1.1
    _add_rich_text(p, "▸ " + label, size=9, east="Microsoft YaHei",
                   latin="Arial", color="41656B", bold=True)
    for line in text.split("\n"):
        q = cell.add_paragraph()
        q.paragraph_format.space_after = Pt(0)
        q.paragraph_format.line_spacing = 1.28
        _add_rich_text(q, line, size=size, color="25383D")
    _row_cant_split(table.rows[0])
    # small empty paragraph after table to separate from following prose
    spacer(3)
    return table


# ---------------------------------------------------------------------------
# Cover, usage page, TOC, stage band
# ---------------------------------------------------------------------------

def add_cover():
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(92.5)
    p.paragraph_format.space_after = Pt(8)
    _add_rich_text(p, "手术护理方向", size=24, east="Microsoft YaHei",
                   latin="Arial", color="41656B", bold=True)

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(15)
    _add_rich_text(p, "专业期刊选题指南", size=28, east="Microsoft YaHei",
                   latin="Arial", color="25383D", bold=True)

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(18)
    _add_rich_text(p, "从临床问题到论文题目的系统方法", size=14,
                   east="Microsoft YaHei", latin="Arial", color="8A7050")
    add_bottom_border(p, color="8A7050", sz="8", space="12")

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(13)
    p.paragraph_format.space_after = Pt(6)
    _add_rich_text(p, "临床问题　｜　证据检索　｜　研究设计　｜　期刊匹配",
                   size=11, color="6D7C80")

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(60)
    p.paragraph_format.space_after = Pt(6)
    _add_rich_text(p, "实用工作手册", size=11, color="6D7C80")

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(26)
    _add_rich_text(p, "修订版　·　2026年12月", size=10.5, color="6D7C80")

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(0)
    _add_rich_text(p, "适用对象：手术室、麻醉恢复室、日间手术及围术期护理人员",
                   size=9.5, color="6D7C80")

    page_break()


def add_usage():
    h1("使用说明")
    lead("这本手册不替你决定写什么。它帮你把‘我觉得这个题可以做’变成一套能被导师、伦理委员会和期刊编辑检查的论证。")
    body("全书共18章，按四个阶段展开。每章末的【过关】用来判断能否进入下一步；【返工】提示回到哪一步。附录中的表格可直接复制使用。")

    h2("三种用法")
    add_table(
        "按当前状态选择入口",
        ["你现在的情况", "从哪里读起", "建议用时", "得到的产物"],
        [
            ["只有一个模糊想法", "第1–4章", "2–3小时", "一个经过初筛的PICO/PICo问题"],
            ["已有候选题，准备开题", "第5–16章 + 附录A", "1–2周", "证据矩阵、设计、样本量与论证卡"],
            ["论文写完，准备投稿", "第14、15、18章", "半天", "目标期刊匹配结论与投稿前核查"],
        ],
        [1600, 1700, 1100, 4600],
        size=9.5,
    )
    body("如果只有30分钟：读第1章的五道关卡，再用附录A的表格做一次快筛。")

    h2("四个阶段")
    add_table(
        "全书结构与各阶段的过关标准",
        ["阶段", "章节", "必须交出的东西", "过关标准"],
        [
            ["一　发现问题", "第1–4章", "1条临床现象 + 1个PICO/PICo问题 + 五维初筛",
             "能说清对象、问题、主要结局，且值得做"],
            ["二　证实空白", "第5–7章", "检索记录 + 证据矩阵 + 创新声明",
             "能说出与最相近3篇的实质差异"],
            ["三　定设计", "第8–12章", "设计、指标定义、样本量、可行性、伦理路径",
             "样本量做得到；主要结局能测；伦理能过"],
            ["四　定题与选刊", "第13–18章", "期刊匹配表 + 规范题目 + 论证卡",
             "题目不夸大；能与目标刊近2–3年文章对话"],
        ],
        [1250, 1100, 3050, 3600],
        size=9.2,
    )

    h2("本版改了什么")
    bullets([
        "新增：证据检索记录与质量评价、样本量与统计分析计划、伦理审查/注册/数据治理、目标期刊匹配表。",
        "扩充：研究设计从“类实验/ RCT”细化为适用条件与报告规范；结局指标增加操作性定义和偏倚控制；论证卡由14项增至18项。",
        "改写：把“五因素相乘”改为“五道关卡”；把“可干预性”改为“可研究性与可行动性”；用“证据检索”替代含义模糊的“文献查新”。",
        "新增：附录六张可直接使用的工作表，以及方法学依据与延伸阅读。",
    ])

    h2("使用边界")
    body("本手册是选题论证的辅助工具，不替代导师、统计顾问、伦理委员会和期刊编辑部的意见。引用方法学工具时，请使用其最新版本，并以所在机构的现行规定为准。")

    add_callout("四个不能省", "没有主要结局，不算题目。\n没有样本量，不算可行性。\n没有证据对比，不算创新。\n没有伦理路径，不算能开始。")

    page_break()


TOC_MARKERS = []


def add_toc():
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(6)
    p.paragraph_format.space_after = Pt(11)
    _add_rich_text(p, "目录", size=17, east="Microsoft YaHei", latin="Arial",
                   color="25383D", bold=True)

    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_after = Pt(20)
    _add_rich_text(p, "打开文档后，如页码未刷新，请右键目录 → 更新域（或按 F9）。",
                   size=9.5, color="6D7C80")

    for i, title in enumerate(H1_TITLES):
        p = doc.add_paragraph()
        pf = p.paragraph_format
        pf.line_spacing = 1.05
        pf.space_after = Pt(1.5)
        pf.tab_stops.add_tab_stop(Twips(9000), WD_TAB_ALIGNMENT.RIGHT,
                                  WD_TAB_LEADER.DOTS)
        # field begin / instruction / separator in the first entry
        if i == 0:
            r = p.add_run()
            fc = OxmlElement("w:fldChar")
            fc.set(qn("w:fldCharType"), "begin")
            fc.set(qn("w:dirty"), "true")
            r._r.append(fc)
            r = p.add_run()
            instr = OxmlElement("w:instrText")
            instr.set("{http://www.w3.org/XML/1998/namespace}space", "preserve")
            instr.text = ' TOC \\o "1-1" \\h \\z \\u '
            r._r.append(instr)
            r = p.add_run()
            fc2 = OxmlElement("w:fldChar")
            fc2.set(qn("w:fldCharType"), "separate")
            r._r.append(fc2)
        r = p.add_run(title)
        _set_run_font(r, size=10.5, color="25383D")
        r = p.add_run()
        r.add_tab()
        marker = f"@@TOCPAGE{i:02d}@@"
        TOC_MARKERS.append(marker)
        r = p.add_run(marker)
        _set_run_font(r, size=10.5, color="25383D")
        if i == len(H1_TITLES) - 1:
            r = p.add_run()
            fc3 = OxmlElement("w:fldChar")
            fc3.set(qn("w:fldCharType"), "end")
            r._r.append(fc3)

    page_break()


def stage_band(stage_no, title, scope):
    p = doc.add_paragraph()
    p.paragraph_format.space_before = Pt(0)
    p.paragraph_format.space_after = Pt(2)
    _add_rich_text(p, f"阶 段 {stage_no}", size=9.5,
                   east="Microsoft YaHei", latin="Arial",
                   color="8A7050", bold=True)

    p = doc.add_paragraph()
    p.paragraph_format.space_after = Pt(4)
    _add_rich_text(p, title, size=19, east="Microsoft YaHei", latin="Arial",
                   color="41656B", bold=True)

    p = doc.add_paragraph()
    p.paragraph_format.space_after = Pt(8)
    _add_rich_text(p, scope, size=9.5, color="6D7C80")
    add_bottom_border(p, color="8A7050", sz="6", space="8")


# ---------------------------------------------------------------------------
# Part 1 — chapters 1–4
# ---------------------------------------------------------------------------

def part1():
    stage_band("一", "发现问题", "第1–4章｜本阶段产物：一条经过五维初筛、能写进PICO/PICo的候选研究问题")

    h1("一、选题的五道关卡")
    lead("手术护理方向的选题，不是寻找一个热门名词，而是一个小型研究论证过程。一个题目能否实施、是否值得研究、能否形成论文，要同时回答四组问题。")

    h2("1.1 先回答四个问题")
    add_table(
        "任何候选题都要先过这四问",
        ["核心问题", "需要论证的内容"],
        [
            ["为什么值得研究？", "临床问题是否影响患者安全、康复、体验、护理效率或医疗质量。"],
            ["为什么还需要研究？", "已有研究解决了什么，仍有哪些证据空白或实践障碍。"],
            ["为什么你能完成？", "病例、数据、团队、时间、研究能力和伦理条件是否具备。"],
            ["为什么适合这本期刊？", "文章内容、研究类型和读者对象是否与期刊栏目及近年发文方向匹配。"],
        ],
        [2000, 7000],
    )
    body("这四问没有可以跳过的捷径。下面把它改写为五道按顺序通过的关卡。")

    h2("1.2 五道关卡：逐项通过，不能互相抵消")
    body("选题逻辑不是五项打分的乘积，而是逐道通过的闸门。上一道没有通过，不必急着做下一道。")
    add_table(
        "五道关卡及常见的不合格信号",
        ["关卡", "必须回答", "常见不合格信号"],
        [
            ["临床价值", "是否影响患者安全、康复、体验、护理效率或质量？", "只因“看起来新”、热门。"],
            ["证据空白", "最近的高质量证据做到哪一步？", "只写“没人做过”；漏掉指南和系统评价。"],
            ["方法可靠", "研究设计能回答这个问题吗？", "问题、设计、结论边界不匹配。"],
            ["实施可行", "病例、数据、时间、团队、伦理够吗？", "只写“病例应该够”。"],
            ["期刊匹配", "有合适的栏目、文章类型和读者吗？", "写完才找刊；只看影响因子。"],
        ],
        [1250, 3300, 4450],
    )
    body("五道关卡对应本手册的阅读顺序：第1–4章过问题关和证据关的前半，第5–8章过证据关和方法关，第9–12章做结局、样本量、可行性与伦理，第13–15章定资源匹配、选刊和题目。")

    h2("1.3 三条停止线")
    bullets([
        "指南或系统评价已给出明确、一致且可推广的结论 → 不再重复同题效果验证；改做实施、依从性或适用边界研究。",
        "按合理参数算出的样本量，在研究周期内招不到 → 缩小问题或改变设计，而不是降低把握度凑数。",
        "主要伦理或数据风险无法控制 → 改题或暂缓。",
    ])
    add_callout("过关标准", "能用一段话回答四个问题，并说出目前最不确定的一关是哪一关。若最弱的是“证据空白”或“病例与数据”，先别进入设计阶段。")

    # ---- chapter 2
    h1("二、从临床现象中发现候选题")
    lead("很多选题困难，是因为一开始就坐在电脑前想“写什么”。更可靠的方法，是从最近半年到一年反复出现的现象开始，把问题记录下来，再逐步形成规范题目。")

    h2("2.1 值得记录的临床线索")
    body("回顾近6–12个月的手术室、麻醉恢复室、日间手术或病房工作。可以从下面的问题里挑3–5条写下来：")
    bullets([
        "哪类患者最容易出现护理问题？",
        "哪项操作在不同护士之间做法差异较大？",
        "哪个环节经常返工、延误或发生信息遗漏？",
        "哪类患者或家属反复提出同样的困惑？",
        "哪项护理措施虽然写入制度，却执行不稳定？",
        "哪项指南推荐已经明确，但临床落实仍然存在差距？",
        "哪类不良事件虽然发生不多，但一旦发生后果严重？",
        "哪项工作占用了大量护理时间，却没有明显改善患者结局？",
    ])
    body("建议同时看三类信息：自己值班/交接时的观察；不良事件、质控和满意度反馈；反复发生的返工、复问、延误。不要只凭印象。")

    h2("2.2 先把现象记录成一句话")
    body("此阶段不必追求题目规范，更不要急于加入“精准护理”“人工智能”等概念。可以先用日常语言记录，例如：")
    bullets([
        "全麻患者进入麻醉恢复室时体温偏低。",
        "手术患者交接时，有些信息需要反复追问。",
        "日间手术患者回家后经常电话咨询同类问题。",
        "老年患者知道需要早期下床，但真正执行的人不多。",
        "术前宣教已经开展，但患者仍不清楚具体配合事项。",
    ])
    body("这些具体现象才是选题的原始来源。后续要做的，是判断其价值、查找证据、明确变量和选择研究设计。把“我觉得交接很乱”改写成“手术患者从手术室转往PACU时，特殊用药或管路信息有时需要电话补充”，才有可能被核实。")

    h2("2.3 用一个小预观察核实现象")
    body("在符合隐私与伦理要求的前提下，可以先用10–20次交接、10–20份病历或5–8次短访谈，核对三件事：①是否常见；②集中在哪些对象或环节；③后果是什么。预观察只用于提出问题，不能用来证明干预效果。")
    add_table(
        "把临床现象改写成可核实的问题",
        ["现象", "可能的研究关注点", "需要先核实"],
        [
            ["全麻患者入恢复室时体温偏低", "发生率、高风险人群、保温措施执行", "前3–6个月体温记录；现行保温流程"],
            ["手术患者交接时反复追问", "哪类信息易漏、哪类手术或班次、后果", "交接单；观察20次交接；补问记录"],
            ["日间手术患者回家后反复电话咨询", "常见问题、时点、可预测因素", "电话记录；随访清单；患者访谈"],
            ["老年患者知道要下床但不动", "知识、疼痛、害怕跌倒、家属支持等障碍", "5–8次访谈或现场观察；活动记录"],
        ],
        [2100, 3400, 3500],
    )
    add_callout("提醒", "预观察的数据不能当作研究结果；不要在未获许可时复制患者可识别信息。预观察后仍可能只是“一个现象”，不是“一个研究问题”——进入第3章筛选。")

    # ---- chapter 3
    h1("三、五维筛选：这个问题值不值得研究")
    lead("发现现象后，从重要性、规模与普遍性、可研究性与可行动性、可测量性和时效性五个维度做快速筛查。五维筛查用于决定“是否继续”，不是给题目打分。")

    h2("3.1 重要性：是否真正影响照护结果")
    body("重点考虑问题是否影响患者安全、术后康复、痛苦与焦虑、非计划就诊、住院时间、医疗费用、护理效率或医疗质量。例如，“患者对宣教形式不满意”可以研究；如果进一步聚焦“宣教不足是否影响术前准备缺陷、焦虑或术后配合”，临床价值会更清楚。")

    h2("3.2 规模与普遍性：是否达到值得系统研究的程度")
    body("偶尔发生的问题不一定不适合研究，但要选对设计。先用近6–12个月的排台、病历、质控或不良事件数据，了解大约发生多少例、涉及哪些手术或患者，是个别人员/班次的现象，还是流程性问题。")
    body("如果病例很少但后果严重，可以考虑病例系列、案例分析或安全管理研究，不必硬做大样本干预。把“少”写成“少见但严重”，并说明样本量限制。")

    h2("3.3 可研究性与可行动性：护理能否回答并改变")
    body("优先选择护理评估、决策、处置或流程能够改变的环节。例如，“手术患者术后并发症很多”过于宽泛；“术后早期活动执行率低”更接近护理可行动的问题；进一步分析患者知识、疼痛担忧、家属保护和护士评估不足，就能形成更清晰的方向。")
    body("但不要把所有研究都限定为“可干预”。描述性、质性或预测性研究也在回答重要问题。更合适的标准是：研究结果能否指向护理可采取的行动或决策。")

    h2("3.4 可测量性：用什么证明问题得到改善")
    body("研究交接质量，不能只写“提高交接满意度”，还可以测量交接信息遗漏率、交接耗时、补充询问次数、交接相关不良事件，以及交接双方对关键信息的一致率。如果一个问题完全无法定义和测量，就很难形成可信的研究结论。")

    h2("3.5 时效性：为什么现在值得研究")
    bullets([
        "新的手术模式带来新的护理需求。",
        "日间手术、加速康复或高龄患者增加，使原有流程不再完全适用。",
        "指南已经更新，但临床实践仍存在差距。",
        "新技术进入临床，但护理流程、人员能力或安全边界尚不明确。",
    ])

    h2("3.6 “so-what”检验")
    body("把选题写成一句：**如果研究结果是阳性、阴性或没有差异，谁会在哪个环节改变什么？** 如果答不出来，可能只是“有趣”或“好写”，还没到值得做的程度。")
    body("另一个快速检验：把题目中的病种、人群或技术换掉，观点是否仍然成立？如果仍然成立，说明它还太泛。")
    add_callout("过关标准", "五维里没有哪一维明显站不住；能说清“不研究会怎样”以及“研究结果将改变什么”。如果答案只是“别人都做”或“这是热点”，先回到第2章。")

    # ---- chapter 4
    h1("四、把现象转化为研究问题")
    lead("将现象转化为研究问题，可以借助结构化框架。框架的作用不是把题目填满，而是暴露含混：对象是谁、比较什么、结果是什么。")

    h2("4.1 先选对框架")
    add_table(
        "三个常用的问题框架",
        ["框架", "适合的研究问题", "要素"],
        [
            ["PICO(T)", "干预与比较的效果问题", "P：对象；I：干预；C：对照；O：结局；T：时间（可选）"],
            ["PICo", "体验、障碍、意义等质性研究", "P：对象；I：兴趣现象；Co：情境"],
            ["PEO", "暴露与结局的观察性研究", "P：对象；E：暴露；O：结局"],
        ],
        [900, 3000, 5100],
    )
    body("不是所有研究都必须具备四个要素，但用错框架会让问题无法回答。例如质性访谈硬套“比较对象”，就会把开放问题压成问卷。")

    h2("4.2 PICO每一格怎么写")
    add_table(
        "PICO的写法与示例",
        ["要素", "需要明确", "低体温示例"],
        [
            ["P 研究对象", "哪类患者、护士或护理场景；关键特征和排除标准", "≥65岁、择期、全麻手术患者"],
            ["I 干预或因素", "什么方案，包含什么，谁做，何时做，做多久", "风险分层 + 术前评估 + 术中主动保温 + 动态体温监测"],
            ["C 比较对象", "与什么比较：常规护理还是阳性对照", "现行常规保温流程"],
            ["O 结局指标", "一个主要结局 + 少量次要结局", "入PACU低体温发生率；寒战、热舒适度、保温执行率"],
            ["T 时间（可选）", "观察时间窗", "术中至入PACU 30分钟"],
        ],
        [1100, 3600, 4300],
    )
    body("注意：C栏应写“对照组接受什么”，不要写“实施前后”。“实施前后”是研究设计（前后对照），不是比较对象。把设计和比较对象混在一起，后面就选不清设计。")

    h2("4.3 示例：从“术中低体温”到研究问题")
    body("原始现象是部分全麻患者进入麻醉恢复室时体温偏低。进一步分析后，可以形成如下问题：")
    add_callout("示例问题", "在≥65岁择期全麻手术患者中，与现行常规保温流程相比，实施风险分层、术前评估、术中主动保温和动态体温监测组成的护理方案，能否降低入PACU时的低体温发生率，同时不明显增加护理工作量？")
    body("主要结局可设为入PACU时低体温发生率；次要结局可包括寒战、苏醒质量、患者热舒适度及保温措施执行率。把护理工作量作为平衡指标。此时仍不能直接确定题目，因为还要检索证据，判断已有研究做到哪一步，以及本研究能增加什么。")
    body("题目不是从名词中拼出来的，而是从“对象—问题—干预或因素—结局”的关系中逐步形成的。")

    h2("4.4 把问题压缩成三句话")
    bullets([
        "在【哪类对象、什么场景】中；",
        "【干预/暴露】与【对照】相比；",
        "能否改善【主要结局】，且不明显增加【平衡指标】？",
    ])
    body("再把这三句话压缩成一句PICO问题；最后才压缩成题目。")

    h2("4.5 用FINER做最后一遍检查")
    bullets([
        "F（Feasible）可行：病例、数据、时间、团队、伦理是否够；",
        "I（Interesting）有价值：临床或政策相关；",
        "N（Novel）有新意：与最相近研究有实质差异；",
        "E（Ethical）合伦理：风险可控，同意可行；",
        "R（Relevant）相关：对护理实践或患者结局有意义。",
    ])
    body("验证性研究再补一句方向性假设和预期效应量，例如“预计将低体温发生率从25%降至10%”。没有预期效应量，第10章的样本量就无从计算。")
    add_callout("过关标准", "能不看笔记说出P、I、C、O、T（或PICo/PEO对应要素），并说清为什么选这个框架。若连“比较什么”都说不清，回到检索之前的问题定义。")


# ---------------------------------------------------------------------------
# Part 2 — chapters 5–7
# ---------------------------------------------------------------------------

def part2():
    page_break()
    stage_band("二", "证实空白", "第5–7章｜本阶段产物：检索记录 + 证据矩阵 + 一句话创新声明")

    h1("五、证据检索：先把证据找全")
    lead("文献检索的重点不是“找几篇能引的文章”，而是确认现有证据到哪一步。先查指南和系统评价，再查原始研究；先记录检索过程，再谈创新。")

    h2("5.1 检索顺序：从证据金字塔上往下")
    body("建议按以下顺序：指南/专家共识 → 系统评价/Meta分析 → 原始研究（RCT、队列、病例对照、质性等）→ 灰色文献（注册平台、学位论文、会议摘要）。")
    body("先看指南和系统评价，可以快速知道证据的整体结论和不确定性；否则容易把别人十年前已经解决的问题当作空白。注意不同指南的质量和适用范围并不相同。")

    h2("5.2 把问题拆成可检索的词")
    body("以“老年全麻患者术中低体温风险分层护理”为例，把检索词拆成三组：")
    add_table(
        "检索词的三组拆法",
        ["关键词组", "示例"],
        [
            ["人群词", "老年、高龄、全麻、手术患者"],
            ["问题词", "低体温、体温管理、围术期保温"],
            ["干预词", "风险分层、集束化护理、主动保温、体温监测"],
        ],
        [1500, 7500],
    )
    body("每组都要补同义词、缩写和常用术式名；英文检索要同时用主题词（MeSH）和自由词。不要一次输入完整题目——条件太多会漏掉重要文献。")
    body("布尔逻辑示例（仅作思路，实际语法按数据库调整）：")
    body("中文：(手术 OR 围术期) AND (低体温 OR 体温管理) AND (风险分层 OR 集束化 OR 主动保温)", indent=False, size=10, color="41656B")
    body("英文：(hypothermia OR “temperature management”) AND (surgical OR perioperative) AND (“risk stratification” OR bundle OR “active warming”)", indent=False, size=10, color="41656B")
    body("再分别组合“手术患者＋低体温”“老年患者＋术中低体温”“低体温＋风险分层”“低体温＋集束化护理”“低体温＋循证实践”，逐步收窄。")

    h2("5.3 去哪些数据库和平台")
    add_table(
        "检索渠道（示例，不是穷尽清单）",
        ["类型", "可检索的渠道"],
        [
            ["中文文献", "中国知网（CNKI）、万方、维普、中国生物医学文献服务系统（SinoMed）、中华医学期刊全文数据库"],
            ["英文文献", "PubMed/MEDLINE、CINAHL、Embase、Cochrane Library、JBI EBP Database、Web of Science"],
            ["指南与证据", "医脉通指南、NICE、SIGN、专业学会网站；指南的参考文献"],
            ["注册与灰色文献", "ClinicalTrials.gov、中国临床试验注册中心（ChiCTR）、PROSPERO、学位论文、会议摘要"],
        ],
        [1300, 7700],
    )
    body("条件允许时，请至少检索2个中文数据库和2个英文数据库。如果做系统评价，方案应更完整，并请图书情报人员审核检索式。")

    h2("5.4 把检索过程记下来")
    body("没有记录，就无法复现，也无法让别人相信“空白”存在。至少保留：")
    bullets([
        "数据库与平台、检索日期；",
        "完整检索式（能直接复制重跑）；",
        "检索限定（年限、语种、文献类型）及理由；",
        "每一步命中数：检索、去重、标题摘要初筛、全文复筛、最终纳入。",
    ])
    body("检索记录表见附录B。投稿前6个月内最好重跑一次，确认没有新的关键文献。")

    h2("5.5 筛选和质量评价")
    body("先定纳入/排除标准，再由至少两人独立筛选；分歧要记录并讨论。筛选流程可以按“检索→去重→标题摘要初筛→全文复筛→纳入”画成流程图。")
    body("对纳入研究做质量评价：系统评价用AMSTAR 2，指南用AGREE II，RCT用RoB 2，非随机干预研究用ROBINS-I，质性研究可用JBI清单，证据总体确定性用GRADE。不要只抄作者结论。")
    body("如果目标是做系统评价，先检索PROSPERO是否已有同题注册，并预先写好方案。")

    h2("5.6 检索深度检查")
    bullets([
        "已检索指南、系统评价和试验注册平台，而不只是知网；",
        "用了主题词＋自由词＋同义词，而不是只搜题目；",
        "对三篇最相近文献做了引文追溯（看它们的参考文献和被谁引用）；",
        "记录了检索日期，检索式可复现；",
        "两位研究者独立筛选并记录分歧。",
    ])
    add_callout("过关标准", "别人可以照你的记录重跑检索；你能说清纳入了几篇、为什么纳入。若只有一句“检索了知网，没找到同题”，还不能算证据检索。")
    body("检索没有结果，不等于没人做过；只检索中文，不等于国际上没有研究。查新报告也不能代替完整的证据评价。")

    # ---- chapter 6
    h1("六、从证据比较到真实空白")
    lead("检索只是把文献找回来。真正决定选题的，是把它们放在一起比较，判断现有证据缺的是知识、实践，还是实施。")

    h2("6.1 建立文献对比表")
    body("把纳入研究的核心信息整理成一张表。不要只记作者和结论，要记能支持你判断的东西。")
    add_table(
        "文献对比表的记录项目",
        ["记录项目", "重点关注"],
        [
            ["研究对象", "年龄、手术类型、是否属于高风险人群"],
            ["研究场景", "术前、术中、麻醉恢复室、病房或居家随访"],
            ["干预内容", "单项还是组合，是否可复制；谁执行、剂量与频次"],
            ["研究设计", "调查、队列、类实验、RCT、质性或混合方法"],
            ["结局指标", "主要/次要结局、定义、时点、工具"],
            ["主要结果", "效应量、置信区间、是否达到预定义的主要结局"],
            ["证据质量", "偏倚风险、样本量、是否可推广"],
            ["主要不足", "样本、设计、指标、实施或推广方面的局限"],
            ["与本题差异", "准备新增什么，而不是简单更换医院重复"],
        ],
        [1500, 7500],
    )

    h2("6.2 三种“空白”不是一回事")
    add_table(
        "知识空白、实践差距与实施差距",
        ["类型", "你看到的证据", "适合的研究问题", "常见设计"],
        [
            ["知识空白", "没研究、结论冲突、证据质量低", "效果、机制、预测等", "原始研究、系统评价"],
            ["实践差距", "指南明确，但临床执行不足", "现状、障碍、依从性、质量改进", "横断面、质性、质量改进、实施研究"],
            ["实施差距", "有效方案已知，但不知如何落地/持续", "可接受性、保真度、成本、推广", "实施研究、混合方法"],
        ],
        [1000, 2300, 2700, 3000],
        size=9.2,
    )
    body("“本院没做过”是本地实践差距，不是学术空白。它可以成为研究动机之一，但不能单独作为创新主张。")
    body("如果证据已经明确且一致，不要重复做同题效果验证；应转向实施策略、依从性、适用边界或去实施（de-implementation）研究。")

    h2("6.3 从研究不足中找真实空白")
    bullets([
        "对象较笼统，某类高风险患者证据不足。",
        "干预可能有效，但执行流程、依从性和持续性不清楚。",
        "只关注并发症，没有关注患者体验或患者报告结局。",
        "方案复杂、成本高，普通病区或基层机构难以实施。",
        "风险预测与护理处置脱节，预测之后缺少行动路径。",
        "已有研究关注“是否有效”，缺少“对谁有效、为什么有效、怎样落地”的解释。",
    ])
    body("但“样本量小”“单中心”“缺乏长期随访”本身不是空白。你要说明：为什么这个限制会让现有证据不足以指导你的决策；为什么你的设计恰好能补上。")

    h2("6.4 用三篇最相近文献检验空白")
    body("找出最相近的3篇（对象、干预/暴露、结局最接近，优先近5–10年和高相关的研究）。逐篇问：")
    bullets([
        "它解决了什么？",
        "它的主要局限是什么？",
        "我准备新增什么？是人群、机制、结局、设计，还是实施方法？",
        "如果我的结果和它一致，还有价值吗？",
    ])
    body("如果三篇最相近文献都已解决同一问题，而你的答案只是“换一家医院”，那就不是空白。")
    add_callout("过关标准", "能用三句话写清：已有研究做到哪一步；空在哪一类；与最相近的3篇相比，本研究具体多出什么证据。")

    # ---- chapter 7
    h1("七、让创新落在实质内容上")
    lead("创新不是给题目加一个热词，也不是把“综合”改成“精细化”。创新要有实质内容，并且能用证据差异来说明。")

    h2("7.1 比较可靠的创新")
    bullets([
        "更精准的人群分层，而不是笼统纳入所有手术患者。",
        "更清楚的护理作用路径，能够解释干预为什么可能有效。",
        "更客观、更加患者中心的结局，而不是只使用满意度。",
        "更完整的循证转化过程，明确证据如何进入制度、流程与操作。",
        "评价方案执行率、可接受性、成本和推广障碍。",
        "将风险评估与具体护理措施连接，形成可执行的决策路径。",
        "采用纵向数据观察问题变化，而不是只测量一个时间点。",
    ])

    h2("7.2 创新性较弱的做法")
    bullets([
        "把“综合护理”改为“精细化护理”，但实质内容不变。",
        "把“常规宣教”改为“多元化宣教”，却没有明确新增内容。",
        "在题目中加入理论名称，正文却没有真正运用该理论。",
        "把多种护理措施简单叠加，无法解释每项措施的作用。",
        "仅因为本院没有开展过，就认定为创新。",
        "单纯加入“互联网＋”“人工智能”“精准护理”等热门词。",
    ])
    body("此外，重复验证也可以是重要研究——前提是上一个研究质量不足、结论冲突、情境变化，或者你能以更好的设计回答更明确的问题。“重复”必须有理由，不是简单加样本。")

    h2("7.3 五类可以辩护的创新")
    add_table(
        "把“创新”说成可比较的差异",
        ["创新类型", "要回答的问题", "示例"],
        [
            ["人群", "是否有一类人被忽略或混杂？", "高龄、衰弱、认知障碍、急诊、日间手术"],
            ["干预/因素", "是否把风险与措施真正连接？", "风险分层→措施包"],
            ["结局", "是否补充患者报告/功能/实施结局？", "热舒适度、出院准备度、执行率"],
            ["机制", "能否解释为什么有效、对谁有效？", "中介/调节、逻辑模型"],
            ["实施", "能否在真实病区持续执行？", "保真度、成本、可接受性"],
        ],
        [1100, 3300, 4600],
    )

    h2("7.4 一页逻辑模型")
    body("复杂护理干预建议画一页逻辑模型：输入（人、时间、材料）→活动（评估、宣教、保温）→产出（执行率）→短期结局（低体温、舒适度）→长期结局（康复、住院时间）。再写出每条因果链的假设与可能障碍。没有逻辑模型，方案很容易变成措施的堆叠。")
    body("不需要为了创新硬加理论名称。如果用一个理论，要说明它如何改变你的干预内容或变量，而不只是挂在题目上。")

    h2("7.5 一句话写清创新")
    add_callout("创新声明模板", "已有研究主要关注____，其局限是____。本研究在____（人群/结局/机制/实施）上新增____；如果成立，将支持____决策。")
    body("写不出来，就不必急着写“创新点”一栏。回到第6章。")


# ---------------------------------------------------------------------------
# Part 3 — chapters 8–12
# ---------------------------------------------------------------------------

def part3():
    page_break()
    stage_band("三", "定设计", "第8–12章｜本阶段产物：设计 + 结局定义 + 样本量 + 可行性判断 + 伦理路径")

    h1("八、根据问题选择研究设计")
    lead("同一个护理问题可以形成不同层次的课题。研究设计服从研究问题；最简单的合适设计，通常比复杂但不匹配的设计可靠。")

    h2("8.1 从问题到设计的决策表")
    add_table(
        "最想知道什么 → 适合的提问 → 可考虑的设计",
        ["目前最想知道", "适合的研究问题", "可考虑的研究设计", "报告规范"],
        [
            ["本院问题有多严重？", "发生率、执行率、缺陷类型？", "横断面调查、回顾性分析、基线调查", "STROBE"],
            ["哪些患者或环节风险更高？", "与什么因素相关？", "队列、病例对照、横断面多因素分析", "STROBE"],
            ["患者或护士为什么这样？", "体验、障碍、意义是什么？", "质性研究、混合方法", "COREQ / SRQR"],
            ["有指南，但落实不好", "怎样把证据变成稳定流程？", "实施研究、质量改进、前后对照", "SQUIRE 2.0"],
            ["有措施，但方案不系统", "措施如何组合、是否可行？", "证据总结、专家函询、预试验", "视阶段而定"],
            ["干预是否有效？", "是否改善患者或流程结局？", "RCT、整群RCT、阶梯楔形、类实验、中断时间序列", "CONSORT等"],
            ["能否提前识别高风险？", "预测模型能否开发/验证？", "预测模型研究", "TRIPOD"],
            ["证据分散、结论冲突", "现有证据总体说什么？", "系统评价/Meta分析、范围综述", "PRISMA 2020 / PRISMA-ScR"],
        ],
        [1450, 1650, 3200, 2700],
        size=8.7,
        header_size=8.8,
    )
    body("选择设计的三个原则：①问题决定设计，不是设计决定问题；②选择能控制主要偏倚的最简单设计；③在数据收集前写清设计、样本量和分析计划。")

    h2("8.2 类实验和前后对照：别把“弱设计”写强")
    body("类实验不是单一设计。简单的前后对照容易受到时间趋势、回归均值、同期其他干预的影响，因果解释很弱。如果只能做前后对照，至少：")
    bullets([
        "找一个同时期的对照（病区/科室），或采用中断时间序列；",
        "增加多个时间点（通常建议前后各至少12个时点，具体按统计顾问意见）；",
        "说明干预是否同时伴随其他变化；",
        "把结论写成“初步”“相关”，不要写成“证实有效”。",
    ])

    h2("8.3 随机对照及其变体")
    body("如果个体随机可行，RCT是因果推断较强的选择。设计时要写清：随机序列产生、分配隐藏、盲法（至少结局评估者）、意向性分析（ITT）、失访处理。")
    body("如果个体随机不可行，可以考虑整群随机、阶梯楔形设计等，但需要额外的统计和样本量考虑。不要用“类实验”一言蔽之。")

    h2("8.4 质性研究和混合方法")
    body("质性研究适合回答“为什么、怎样、什么体验”。要交代抽样策略（目的抽样、最大差异）、资料收集方法、资料饱和/信息效能判断、研究者反思与质量控制；报告规范用COREQ或SRQR。")
    body("混合方法不是“访谈＋问卷”就自动成立；要说明两部分的整合点（设计、采样、分析、解释）以及互相矛盾时怎么处理。")

    h2("8.5 质量改进与研究不是一回事")
    body("质量改进（QI）通常围绕本地流程做PDSA循环，目标是改善本地服务；科研追求可推广的知识。两者可交叉，但伦理、注册、报告和作者贡献要求不同。拟投稿的QI至少按SQUIRE 2.0报告，并向伦理委员会确认是否需要审查。")

    h2("8.6 “构建”与“验证”不是设计")
    body("方案构建设计链通常包括：证据总结/需求评估→专家函询（如德尔菲）定稿→可行性预试验→效果检验。每一步能写的表述不同：")
    add_table(
        "做到哪一步，就写到哪一步",
        ["做到哪一步", "可以怎么写", "不要写"],
        [
            ["证据总结 + 专家评审形成初稿", "方案构建 / 内容效度检验", "验证有效"],
            ["小样本单组可行性试验", "可行性研究 / 预试验", "效果评价 / 疗效验证"],
            ["前后对照 / 类实验", "初步应用 / 效果观察", "随机对照证实"],
            ["随机对照", "随机对照试验 / 效果评价", "治愈率 / 普遍推广"],
        ],
        [2400, 3300, 3300],
    )
    body("如果只做了方案构建，题目不应写“构建与验证”；若没有测依从性，题目也不应写“依从性研究”。")
    add_callout("过关标准", "能用一句话解释“为什么选这个设计而不是另一个”，并说出该设计最主要的偏倚与应对。若只能说“因为这个设计高级/好发文章”，退回第4章。")

    # ---- chapter 9
    h1("九、用结局指标支撑可信度")
    lead("主要结局直接回答核心研究问题。选题阶段就确定一个主要结局，再设置少量次要结局；指标必须有操作性定义，而不是一句口号。")

    h2("9.1 主要结局只能有一个")
    body("主要结局不宜多。若设多个主要结局，要事先说明多重性如何处理（如α分割）。低体温护理方案可把“入PACU低体温发生率”设为主要结局，寒战、热舒适度和执行率设为次要结局；交接质量可把“关键信息遗漏率”设为主要结局，交接耗时和补充询问次数设为次要结局。")
    body("主要结局必须与问题和样本量对应：样本量围绕它计算；统计检验围绕它做；讨论围绕它下结论。")

    h2("9.2 结局指标的类型")
    add_table(
        "常见结局类别",
        ["结局类别", "常见指标", "适用提示"],
        [
            ["患者临床结局", "低体温、压力性损伤、疼痛、恶心呕吐、非计划就诊", "价值较高；低发生率事件通常需要更大样本"],
            ["康复与功能结局", "首次下床时间、活动完成度、出院准备度、自我管理能力", "适合围术期康复与出院准备研究"],
            ["患者报告结局", "焦虑、口渴、热舒适度、症状困扰、照护体验", "选择适当测量工具，并注意量表使用条件"],
            ["流程与质量结局", "信息遗漏率、准备缺陷率、交接时间、措施执行率", "适合流程改进与护理管理研究"],
            ["实施结局", "可接受性、可行性、依从性、成本、工作负荷", "回答方案能否真正进入日常工作"],
        ],
        [1300, 3800, 3900],
        size=9.2,
    )

    h2("9.3 把每个结局写清楚")
    body("建议在选题阶段就把主要结局写成一张表。没有操作性定义，就没有可重复的指标。")
    add_table(
        "结局指标操作性定义示例",
        ["指标", "操作性定义", "数据源/工具", "时点", "测量者"],
        [
            ["主要：入PACU低体温", "核心体温<36.0°C（按本机构定义）", "电子麻醉记录单", "入PACU 5分钟内", "不知分组的助理"],
            ["主要：交接信息遗漏率", "遗漏或错误的应交接关键项数÷应交接关键项总数×100%", "观察 + 交接单（20项清单）", "每次交接结束", "两位独立观察者"],
            ["次要：热舒适度", "0–10分自评（或已验证量表）", "问卷", "入PACU 30分钟", "患者自评"],
            ["平衡：交接耗时", "从开始交接到双方确认结束", "秒表/观察", "每次交接", "研究助理"],
        ],
        [1300, 2500, 1900, 1100, 2200],
        size=8.6,
        header_size=8.8,
    )
    body("每个指标都要有：操作性定义（分子/分母、阈值）、数据源或工具、测量时点、测量者、信效度或最小临床重要差异（MCID）、缺失处理。主要结局要尽量客观，但不能忽略患者报告结局——两者互补。")

    h2("9.4 谨慎使用满意度")
    body("满意度可以作为补充，但通常不宜成为唯一核心指标。它容易受到服务态度、住院环境、患者期望等多种因素影响，未必能证明护理方案改善了患者结局。若确需使用，应说明测量工具、评价时间点和结果解释边界。")

    h2("9.5 同时关注平衡指标和安全指标")
    body("流程改进可能带来额外负担。例如，增加交接项目可能减少信息遗漏，但也可能延长交接时间。因此，除了效果指标，还应评价交接耗时、护士工作负荷或流程延误等平衡指标，以判断方案是否真正可持续。")
    body("安全性指标（如交接相关不良事件）常因发生率低而样本不足。不要在小样本研究中宣称“安全”；要说明这是初步观察，并报告所有严重不良事件。")

    h2("9.6 偏倚控制与干预保真度")
    body("指标定义之后，还要在设计里写好怎么减少偏倚：")
    bullets([
        "选择偏倚：连续/全部符合条件者入组，避免只选方便样本；RCT做好分配隐藏。",
        "实施偏倚：培训、书面流程、执行记录；测量干预保真度（培训是否到位、措施是否按计划执行、接受者是否实际接受）。",
        "测量偏倚：结局评估者尽可能不知分组；统一仪器、部位和时点；两人独立测量并报告一致性。",
        "失访/缺失：预先设定缺失处理和敏感性分析；报告失访原因。",
        "污染：对照组是否也接受了部分干预；多病区注意交叉。",
    ])
    body("流程改进还要评价过程：覆盖了谁、实际执行多少、接受者是否满意、成本和障碍。")
    add_callout("过关标准", "能用一张表写出主要结局的定义、时点、工具、测量者和缺失处理；并说出一个主要偏倚及应对。")

    # ---- chapter 10
    h1("十、样本量与统计分析计划")
    lead("可行性不是一句“病例应该够”。样本量由主要结局决定；没有参数和计算，就没有真正的可行性判断。")

    h2("10.1 先认清：病例数不等于样本量")
    body("每月有100例手术，不等于研究需要或能得到100例。你要先回答：主要结局是什么？预期基线是多少？想改变多少？α和把握度多少？预计失访多少？")

    h2("10.2 样本量估算六步")
    bullets([
        "确定唯一主要结局和研究设计。",
        "找基线：本院近6–12个月数据，或最相近研究。",
        "定最小临床重要差异（MCID）：来自指南、文献或临床专家/患者共识；不是“达到统计学显著”。",
        "设α（通常双侧0.05）和把握度（通常80%或90%）。",
        "按设计选公式或软件（PASS、nQuery、G*Power、R等）。",
        "加预计失访/缺失（常10%～20%，按情境），并向统计顾问复核。",
    ])
    add_callout("计算提示", "两组连续变量比较的近似式：n/组 = 2×(Z₁₋α/₂＋Z₁₋β)²×σ²/Δ²。率资料、配对或聚类设计的算法不同，请勿直接套此式。把输入参数和结果都写进论证卡。")

    h2("10.3 不同设计要交代的参数")
    add_table(
        "按设计选择样本量方法",
        ["研究情形", "关键参数/方法", "提醒"],
        [
            ["两组率", "p1、p2、α、把握度；率差公式或软件", "低发生率事件需要更大样本"],
            ["两组均数", "预期差值Δ、标准差σ、α、把握度", "Δ要用MCID，不是随意取"],
            ["前后配对", "差值均数、差值SD或配对相关系数；配对t/McNemar", "失访和配对缺失会影响"],
            ["中断时间序列", "基线水平/斜率、预期变化、时间点数、自相关", "通常需前后多个时点（多数建议前后各≥12个）"],
            ["质性研究", "信息效能/饱和、目的抽样、停止规则", "不用power；写清如何判断饱和"],
            ["预测模型", "事件数/预测变量、预期效应、内部验证", "可用Riley等样本量方法；预留外部验证"],
            ["预试验/可行性", "招募率、保真度、缺失率、可接受性；进展标准", "不用于检验效果；阈值必须事先设定"],
        ],
        [1400, 3900, 3700],
        size=8.9,
    )
    body("如果算出的样本量大到无法在周期内完成：修改主要结局（更常见或连续）、改设计（配对、减少组数）、延长周期、多中心合作，或明确改为预试验。不要直接缩小样本还宣称有把握检验效果。")

    h2("10.4 统计分析计划至少写五句")
    bullets([
        "描述：连续变量用均数±SD或中位数（IQR），分类变量用n（%）。",
        "主要分析：用什么检验比较，效应量（如率差、均数差、OR/RR）及95%CI。",
        "混杂：随机、分层、匹配还是多变量调整；调整变量要事先定。",
        "缺失：预期比例、原因、主要分析和敏感性分析怎么处理。",
        "亚组/敏感性：仅限少量预先设定的问题；说明多重性。",
    ])
    body("RCT还需说明ITT和方案偏离处理；整群随机需考虑聚类效应；中断时间序列需处理自相关和季节趋势。只写“用SPSS分析”不是分析计划。")

    h2("10.5 预试验看什么")
    body("预试验不是缩小版疗效试验。它主要回答“能不能做下去”：是否能招到人、方案是否被正确执行、数据是否完整、患者是否能接受、随访是否做得到。")
    body("事先写下进展标准，例如：4周内达到目标招募的80%；干预保真度≥80%；主要结局数据完整率≥90%；严重不良事件为0。以上例子不是通用标准，必须按研究情境预先设定，不能事后修改。")
    add_callout("过关标准", "能把主要结局的基线率（或均数/SD）、MCID、α、把握度、失访率和每组样本量写给别人复算；或能说明为什么本研究只算预试验。写不出，回第9章。")

    # ---- chapter 11
    h1("十一、系统评估可行性")
    lead("正式定题前，要先核算研究资源。可行性不是笼统的“病例应该够”，而要具体核实病例、数据、团队、时间、预算和伦理条件。")

    h2("11.1 病例来源")
    bullets([
        "每月符合条件的患者大约多少例，排除标准实施后还剩多少？",
        "研究期间能否获得足够样本，是否存在明显季节性？",
        "是否可能出现大量失访，是否需要多个病区协作？",
        "低发生率事件的样本量是否足以支持预定分析？",
        "把“每月量”乘研究月数，再乘同意率和（1−失访率），看是否达到第10章算出的样本量。",
    ])

    h2("11.2 数据条件")
    bullets([
        "体温、疼痛、交接缺陷等数据是否有常规记录，记录口径是否一致？",
        "回顾性数据是否存在大量缺失，关键时间点是否完整？",
        "是否需要增加随访，随访人员与联系方式是否可靠？",
        "能否获得客观指标，还是完全依赖护士或患者的主观评价？",
        "先抽10份病历做数据预提取，看关键时点是否完整、字段能否对齐。",
    ])

    h2("11.3 团队条件")
    bullets([
        "是否需要麻醉、外科、康复、营养或信息人员参与？",
        "谁负责干预培训，谁检查执行质量，谁负责数据统计？",
        "团队是否具备循证、质性研究、量表使用或统计分析经验？",
        "干预是否会增加临床人员负担，如何保证不同执行者的一致性？",
        "是否有统计/方法学顾问、图书情报人员或质性研究有经验者；没有的话能否找到。",
    ])

    h2("11.4 时间与预算")
    body("从截止日期倒排：伦理审批（1–2个月）→招募与数据收集（3–6个月）→分析（1–2个月）→撰写（1–2个月）→投稿与修回；至少留20%缓冲。")
    body("预算要列：研究助理或工时、印刷、电话/交通、量表授权、软件或数据库、统计咨询、英文润色、开放获取费（如适用）。没有预算的可行性，不是完整的可行性。")

    h2("11.5 预试验与进展标准")
    body("先用10–20例（或10–20次交接）做预试验，按第10.5节的进展标准判断是否继续。预试验的结果不是主要结局的疗效证据。")

    h2("11.6 三行风险表")
    body("写下三个最可能发生的风险和应对：如招募不足（增加病区/延长周期）、关键数据缺失（改数据源）、关键执行护士离开（培训两名骨干）。风险不是形式，要写到能采取行动。")
    add_callout("过关标准", "①按每月入组速度，研究周期内能获得的样本量≥所需（含失访）；②主要结局可从常规数据或可行随访中获得；③伦理路径和关键人员已确认。三项有一项不成立，先改设计，不要“先做了再说”。")

    # ---- chapter 12
    h1("十二、伦理审查、注册与数据治理")
    lead("伦理不是论文最后补的一段话。选题阶段要确认：伦理审查走不走、知情同意怎么做、数据怎么存、要不要注册、按哪个规范报告。")

    h2("12.1 先判断：研究还是质量改进")
    body("拟形成可推广的知识、对外发表、涉及患者可识别信息或额外数据收集，通常应按研究提交伦理审查。即使项目叫“质量改进”，也应向本院伦理委员会确认。最终以机构规定和伦理委员会意见为准。")

    h2("12.2 伦理送审前要能回答")
    bullets([
        "研究目的、设计、样本量和研究对象的选择标准；",
        "招募方式、知情同意过程；如何保护高龄、认知障碍等弱势人群；",
        "风险和获益、参与负担、安全监测安排；",
        "隐私和数据管理：收集哪些数据、谁可访问、存在哪里、保存多久、如何销毁；",
        "利益冲突和资助来源；",
        "是否存在对受试者的潜在伤害，或推迟常规治疗的风险。",
    ])

    h2("12.3 知情同意")
    body("知情同意不是签字，而是让人有足够时间、理解并自愿选择。应说明研究目的、自愿、可随时退出、可能风险和获益、替代方案。涉及高龄、认知障碍、儿童、急诊或依赖关系人群，需要额外保护；免除知情同意必须由伦理委员会批准，不能自己决定。")

    h2("12.4 数据治理")
    body("只收集研究需要的变量；以研究编号代替姓名；身份对应表单独加密保存；限定可访问人员；明确保存期限和销毁方式。去标识化不等于匿名化，仍可能有再识别风险。")

    h2("12.5 注册与方案")
    body("干预性试验应在首例受试者入组前完成注册：中国临床试验注册中心（ChiCTR）或ClinicalTrials.gov，并写明方案版本。系统评价应在PROSPERO注册，范围综述可在OSF等平台存档方案。观察性研究是否注册，按机构/期刊要求。注册不是保证发表，但能提高透明度。")

    h2("12.6 安全与报告")
    body("涉及干预的研究要预先定义不良事件、严重不良事件、报告路径和停止标准；高风险试验需要独立的数据安全监查。选题阶段就选择报告规范：RCT用CONSORT，观察性研究用STROBE，质性研究用COREQ/SRQR，系统评价用PRISMA 2020，质量改进用SQUIRE 2.0，干预描述用TIDieR，预测模型用TRIPOD，混合方法用GRAMMS。")
    body("不要让研究开始后才发现要补伦理、注册或报告标准。")
    add_callout("过关标准", "能说出：是否需伦理审查、谁审、何时提交；知情同意/豁免如何；数据存哪；是否注册；用哪份报告规范。若都不知道，找伦理办公室和导师确认。")


# ---------------------------------------------------------------------------
# Part 4 — chapters 13–18 and conclusion
# ---------------------------------------------------------------------------

def part4():
    page_break()
    stage_band("四", "定题与选刊", "第13–18章｜本阶段产物：资源匹配的设计 + 目标期刊匹配表 + 规范题目 + 填完的论证卡")

    h1("十三、根据资源条件调整选题策略")
    lead("选题要与资源匹配。不是降低要求，而是选一个能在你的时间、病例、团队和统计条件内完成的问题。")

    h2("13.1 不同资源下的较稳选择")
    add_table(
        "资源条件与研究选择的匹配",
        ["资源条件", "可优先考虑", "谨慎考虑"],
        [
            ["病例多、数据完整", "横断面、队列、预测模型、纵向研究", "复杂干预/大样本RCT（需团队）"],
            ["病例量一般、流程改进条件好", "结构化QI/实施研究、前后对照/ITS、现况调查", "RCT"],
            ["病例少", "质性、案例系列、个案、范围综述", "大样本干预"],
            ["随访困难", "住院期间可完成的结局", "长期居家结局"],
            ["科研/统计经验少", "问题清楚、变量少、干预标准化的小项目", "新量表编制、复杂预测模型、AI模型开发、多中心实施、大样本RCT"],
        ],
        [1600, 3500, 3900],
        size=8.9,
    )
    body("复杂风险预测模型、大样本RCT、新量表编制、人工智能模型开发和多中心实施研究并非不能做，但对方法学、样本和团队要求较高，不宜仅因为“看起来高级”作为首次课题。")

    h2("13.2 换资源，换设计，不换问题")
    body("同一个“交接质量”问题，可以有多种设计：横断面看现状，质性看原因，质量改进看流程，类实验或RCT看效果。如果资源不够做效果检验，可以先把问题做小到“现状＋障碍＋方案构建”，而不是硬撑着做“效果评价”。")

    h2("13.3 三个资源红线")
    bullets([
        "主要结局样本量达不到：缩小问题、改变设计或停止。",
        "没有统计支持：先找；否则不要设计多因素模型或复杂试验。",
        "伦理或数据不确定：先问，不要先收数据。",
    ])
    body("如果随访困难或科研经验较少，优先选择住院期间可完成的结局；先做问题清楚、变量较少、干预容易标准化的课题。")

    # ---- chapter 14
    h1("十四、目标期刊匹配")
    lead("目标期刊不是写完才去找的。选刊是选题论证的一部分：它决定你的问题如何表达、研究类型如何定位、结果对谁有意义。")

    h2("14.1 先定读者")
    body("先问：谁最需要读这篇文章？临床护士、护理管理者、护理教育者，还是研究者？答案决定你强调临床流程、管理成本、教学评价还是理论机制。")

    h2("14.2 从三篇最相近文章找期刊")
    body("把第6章的三篇最相近文章的期刊列出来；再查它们近2–3年是否继续发表同主题、同类型的文章。若没有，可能不是合适的目标刊。")

    h2("14.3 检查期刊的五件事")
    bullets([
        "是否有与本文匹配的栏目，读者主要是临床护士、护理管理者还是护理教育者？",
        "常见研究设计、样本规模、指标和统计方法是什么？",
        "是否有重点选题、专题征稿或栏目调整？",
        "我的文章更偏临床实践、护理管理、教育还是技术应用？",
        "文章类型和字数限制是否匹配；审稿周期和费用如何？",
    ])

    h2("14.4 期刊匹配表")
    add_table(
        "把候选期刊放在同一张表里比较",
        ["期刊", "栏目 / 近3年同题", "文章类型 / 字数", "设计与样本偏好", "审稿周期 / 费用", "匹配判断"],
        [
            ["（填写）", "（填写）", "（填写）", "（填写）", "（填写）", "主投/备选/冲刺/放弃"],
        ],
        [1100, 1800, 1400, 1700, 1300, 1700],
        size=8.5,
        header_size=8.6,
    )
    body("至少比较2–3本候选刊（目标刊、备选刊、冲刺刊），把每一行填完再决定。空白模板见附录D。")

    h2("14.5 这些信号说明不匹配")
    bullets([
        "近2–3年几乎没有同类研究；",
        "所有同题文章都属于另一种文章类型（如只发综述或管理经验）；",
        "常见样本量、设计与你差异很大；",
        "栏目/读者与你的问题无关；",
        "投稿要求（注册、伦理、数据共享）你无法满足。",
    ])

    h2("14.6 识别质量与风险")
    body("不要只看影响因子。核实期刊是否被权威数据库收录、是否在单位/学校的预警名单、官网是否有明确的同行评审和编委信息、APC是否合理、是否频繁“快速录用”。掠夺性期刊常以高额费用和虚假指标为特征。")

    h2("14.7 可先从这些期刊找起")
    body("下面仅作检索起点，不是推荐排名，也不是当前栏目承诺。请以期刊官网最新scope、投稿须知和近2–3年目录为准。")
    bullets([
        "围术期/手术室护理：AORN Journal；Journal of PeriAnesthesia Nursing；Journal of Perioperative Practice；Perioperative Care and Operating Room Management。",
        "综合护理：International Journal of Nursing Studies；Journal of Advanced Nursing；Journal of Clinical Nursing；BMC Nursing。",
        "中文护理期刊（示例）：中华护理杂志；护理学杂志；护理研究；中国护理管理；护理学报；中华现代护理杂志；护士进修杂志；中国实用护理杂志。",
    ], size=10)
    body("不同期刊对研究类型、样本量、统计报告的要求差异很大；请建立自己的“目标期刊表”。")
    add_callout("过关标准", "能说出目标期刊近2–3年发表的2篇同类型文章、匹配的栏目、你准备投的文章类型和字数；若不能，先别急着定题。")

    # ---- chapter 15
    h1("十五、把研究写成规范题目")
    lead("题目是研究问题的压缩表达。好的题目同时写清对象、干预/因素、结局（必要时含设计），并且不承诺没有做的事。")

    h2("15.1 题目通常需要写清什么")
    body("把PICO压缩成题目：对象＋干预/暴露＋主要结局（＋设计/时间）。常见的结构有：")
    bullets([
        "“【干预】对【对象】【主要结局】的影响：一项【设计】”",
        "“【对象】【问题/结局】的现状及影响因素：一项横断面研究”",
        "“【对象】【体验/障碍】的质性研究”",
        "“【方案】的构建：基于证据总结与专家函询”",
    ])
    body("例如：")
    bullets([
        "风险分层结构化交接方案对手术患者转运交接信息完整性的影响：一项前后对照研究",
        "手术患者转运交接关键信息遗漏的现状及影响因素：一项横断面研究",
        "手术患者转运交接关键信息遗漏的体验与障碍：一项质性研究",
    ], size=10)

    h2("15.2 题目不能超过实际完成的研究")
    body("最终采用哪个题目，取决于实际完成的研究内容和设计。若只实施方案而未开展规范构建过程，就不宜在题目中写“构建与验证”；若没有评价依从性，也不应为了吸引读者而增加这一表述。")
    body("题目中的“效果”通常意味着比较，需要对照；单组前后设计可谨慎写“初步应用”或“效果观察”，并在文中说明局限。")

    h2("15.3 最终题目检查")
    bullets([
        "对象是否足够具体，避免笼统写“手术患者”而没有关键特征？",
        "护理问题是否单一、明确，能够在研究周期内回答？",
        "干预或研究因素是否可定义、可操作、可记录？",
        "主要结局是否直接对应研究目的，并尽可能客观？",
        "研究设计是否与问题匹配，结论边界是否能够得到保证？",
        "创新是否来自实质内容，而不是更换名称或简单重复？",
        "题目是否准确反映实际完成的研究，没有夸大“构建、验证、效果”等表述？",
        "是否已对照目标期刊近年目录、栏目和投稿要求？",
        "题目中出现的每个名词，正文是否都有对应的变量、措施或结局？",
        "题目是否含未经证实的因果词（如仅前后对照却写“改善”）？",
    ])

    h2("15.4 用一句话把题目写出来")
    body("一个成熟的题目通常能用一句话说清楚：针对哪类对象，研究什么问题，采取什么干预或观察什么因素，用什么结局评价，并能为哪本期刊的读者提供什么新的实践依据。")
    add_callout("句式模板", "针对【对象】，研究【问题/干预】，采用【设计】，以【主要结局】评价，能为【目标读者】提供【新证据】。")
    add_callout("过关标准", "题目读起来像“对象＋因素＋结局＋设计”，不是一串名词；一个没读过全文的人也能说出你要做什么、比较什么、测什么。")

    # ---- chapter 16
    h1("十六、定题前的选题论证卡")
    lead("建议为每个候选题目填写一张论证卡。填写的目的不是增加文书工作，而是提前发现研究问题、创新、结局或资源方面的断点。")

    h2("16.1 18项论证卡")
    add_table(
        "选题论证卡：18项必须写清楚的内容",
        ["序号", "项目", "必须写清楚的内容", "不合格的写法"],
        [
            ["1", "临床现象", "我观察到的具体现象、场景、时间", "总觉得交接乱"],
            ["2", "问题严重性", "发生频率、后果、影响谁", "很重要"],
            ["3", "研究对象", "具体人群、场景、纳入/排除标准", "手术患者"],
            ["4", "核心问题", "描述、解释、预测还是改变什么", "探讨××的应用"],
            ["5", "已有研究", "最相近的3篇：作者/年/设计/主要结论", "有相关研究"],
            ["6", "研究空白", "证据不足/实践差距/实施差距；还缺什么证据", "没人做过"],
            ["7", "本题创新", "与最相近的3篇相比，实质差异", "首次、新理念"],
            ["8", "干预或变量", "定义、执行者、频次、如何保证一致", "精细化护理"],
            ["9", "主要结局", "操作性定义、工具、时点", "满意度提高"],
            ["10", "样本与数据", "算过的样本量、数据来源、可得性", "病例应该够"],
            ["11", "研究设计与分析", "设计名称、理由、主要偏倚、主要比较", "用问卷分析"],
            ["12", "伦理与知情同意", "是否审查、同意/豁免、弱势群体、风险", "还没想"],
            ["13", "注册与报告规范", "是否注册；按哪个规范报告", "投稿时再说"],
            ["14", "目标期刊", "期刊、近3年同类型文章、栏目/文章类型", "核心期刊"],
            ["15", "时间与预算", "周期倒排、关键里程碑、预算来源", "一年内做完"],
            ["16", "团队与分工", "谁负责；统计/方法学支持；培训", "我自己做"],
            ["17", "预期贡献", "若结果阳性/阴性，谁改变什么；so-what", "填补空白"],
            ["18", "返工/停止条件", "发生什么就缩小、改设计或停止", "不会停"],
        ],
        [500, 1100, 3800, 3600],
        size=8.5,
        header_size=8.7,
        first_col_bold=False,
    )
    body("核心五项为第5、6、7、9、10项。这五项写不清楚，说明选题尚未成熟；第8、11、12、14、15项也常常是真正的断点。")
    body("每一项都要写到“别人能核对”的程度，而不是写形容词。例如“有创新”不合格；“与最相近的3篇相比，本研究增加了×类患者的客观信息遗漏率，并评价执行保真度”才合格。")
    add_callout("用法", "先填完整版（本章），需要反复讨论时打印附录A的一页纸版本。一个候选题一张；写不清楚的格子就是下一步工作的清单。")

    # ---- chapter 17
    h1("十七、完整示例：手术患者交接质量改进")
    lead("以下示例用“手术患者交接质量改进”贯穿。为便于演示，文献A/B/C为假设编号；真实使用时必须换成检索到的可核对文献。")

    h2("17.1 第一步：确认问题")
    body("假设原始现象是：手术患者从手术室转往麻醉恢复室或病房时，交接信息偶尔遗漏，接收护士有时需要电话追问。")
    bullets([
        "交接遗漏主要发生在哪些信息上，是特殊用药、管路、皮肤情况，还是术中事件？",
        "是否集中在急诊、夜间、复杂手术或特定交接场景？",
        "遗漏是否造成重复询问、延误处置或患者安全风险？",
        "问题是工具缺失、内容不统一，还是人员执行不稳定？",
    ])

    h2("17.2 第二步：五维快筛与基线")
    add_table(
        "交接质量示例的五维快筛",
        ["维度", "初步判断", "需要先核实"],
        [
            ["重要性", "信息遗漏可能影响用药、管路、皮肤与术中事件安全", "是否造成延误或伤害"],
            ["规模", "还不清楚", "近6个月交接例数、关键项遗漏率"],
            ["可研究性", "可通过交接清单、风险分层、交接流程改变", "现有流程与交接记录"],
            ["可测量性", "关键信息遗漏率、交接耗时、补充询问次数", "定义关键项清单与观察方法"],
            ["时效性", "手术交接质量是科室关注点", "有无新制度、信息系统或质控要求"],
        ],
        [1100, 4000, 3900],
        size=9,
    )
    body("初步估计：每月约100次交接；关键信息遗漏率约25%（仅为演示假设，必须先做基线核实）。")

    h2("17.3 第三步：形成研究问题")
    body("可以形成如下问题：风险分层的结构化交接方案能否减少手术患者转运交接中的关键信息遗漏，同时避免明显增加交接时间？")
    bullets([
        "P：全麻术后由手术室转入PACU或病房的成年患者；",
        "I：风险分层结构化交接方案（交接前评估、风险分层、关键信息清单、口头＋书面、接收方复述确认）；",
        "C：现行交接流程；",
        "O（主要）：每例交接的关键信息遗漏率；",
        "O（次要/平衡）：交接耗时、补充询问次数、执行完整率；护士工作负荷、流程延误；交接相关不良事件。",
    ])

    h2("17.4 第四步：检索并比较已有研究（教学假设）")
    add_table(
        "三篇最相近文献的比较（假设示例）",
        ["文献", "他们做了什么", "局限"],
        [
            ["A", "引入标准化交接单，前后对照，主要看护士满意度", "无客观信息遗漏率"],
            ["B", "用SBAR交接培训，前后比较，信息遗漏减少", "未按风险分层，未评价执行持续性"],
            ["C", "结构化交接流程＋质性反馈", "样本少，执行依从性不清楚"],
        ],
        [500, 4800, 3700],
        size=9,
        first_col_bold=True,
    )
    body("假设检索提示：缺少“风险分层＋关键信息清单＋接收方确认”这一组合对客观信息遗漏率及效率的证据；本地基线也不清楚。创新声明可以写成：与A/B/C相比，本研究将风险分层与交接清单、接收方确认相连，并同时评价客观遗漏率、交接效率和执行情况。")
    body("注意：此处的文献A/B/C是教学用假设，不是可引用的真实研究；真正开题前必须用可核对文献替换。")

    h2("17.5 第五步：设计、样本量与可行性")
    body("研究设计：先做1个月横断面基线；如资源允许，采用多个时间点的中断时间序列或前后对照（最好有同期对照）。只做一次前后对照时，结论限定为“初步”。")
    add_callout("样本量（示意，必须重算）", "以每例交接为分析单位：假设基线关键信息遗漏率25%，目标降至10%，α=0.05（双侧），把握度0.80；两组率比较约需96–100例/组，加10%缺失约110例/组。若每月约100例交接，基线＋干预约需2.5–3个月。以上数字仅用于演示，必须按实际基线与设计重新计算。")
    bullets([
        "病例：每月约100例交接，3个月可完成；先核实排台与PACU交接记录。",
        "数据：关键项清单可从交接单/观察表获得；先试提取10例。",
        "团队：手术室护士2名、PACU护士1名、统计顾问1名；培训与保真度检查要写清。",
        "伦理：拟投稿，提交医院伦理审查；观察数据申请知情同意/豁免的依据。",
        "预算：观察表印刷、培训时间、统计咨询、研究者工时。",
    ])

    h2("17.6 第六步：伦理、注册和报告")
    body("这是拟投稿的研究，应提交伦理审查。若只是本地质量改进、不发表，按机构规定确认是否需备案；一旦要检验效果并对外发表，就按研究处理。若使用随机分配，应在首例入组前注册；若为质量改进，至少按SQUIRE 2.0报告，并在方案中写清数据和知情同意安排。")
    body("报告规范：横断面基线可用STROBE；若按质量改进做，可用SQUIRE 2.0；若最终设计为随机对照，则用CONSORT并注册。")

    h2("17.7 第七步：形成候选题目")
    bullets([
        "风险分层结构化交接方案对手术患者转运交接信息完整性的影响：一项前后对照研究",
        "手术患者转运交接关键信息遗漏的现状及影响因素：一项横断面研究",
        "风险分层结构化交接方案的构建：基于证据总结与专家函询",
    ])
    body("最终采用哪个题目，取决于实际完成的研究内容和设计。若只实施方案而未开展规范构建过程，就不宜在题目中写“构建与验证”；若没有评价依从性，也不应为了吸引读者而增加这一表述。")

    h2("17.8 第八步：把论证卡填完（节选）")
    add_table(
        "交接示例的论证卡填写（摘要）",
        ["项目", "本示例的填写"],
        [
            ["1 临床现象", "手术室→PACU/病房交接时关键信息偶尔遗漏，接收护士电话追问。"],
            ["2 问题严重性", "潜在用药、管路、皮肤和术中事件遗漏风险；先核实发生率与后果。"],
            ["3 研究对象", "全麻术后由手术室转入PACU/病房的成年患者；纳入/排除标准待定。"],
            ["4 核心问题", "比较风险分层结构化交接与现行流程，对关键信息遗漏率的影响。"],
            ["5 已有研究", "假设A/B/C：标准化交接单/培训为主，多关注满意度；需用真实检索替换。"],
            ["6 研究空白", "缺少风险分层＋结构化交接对客观信息遗漏率和交接效率的证据。"],
            ["7 本题创新", "把风险分层、关键信息清单与接收方确认连接，并评价客观遗漏率、效率和执行。"],
            ["8 干预或变量", "风险分层评估＋关键信息清单＋口头交接＋接收方复述确认；培训、频次、执行者写清。"],
            ["9 主要结局", "每例交接关键信息遗漏项数/应交接项数；20项清单；固定时点与观察员。"],
            ["10 样本与数据", "按基线25%→10%，α0.05，power0.80，约100例/组；每月约100例；数据来自交接观察和记录。"],
            ["11 设计与分析", "ITS/多时点前后对照为佳；一次前后对照只写初步。率差＋95%CI，考虑时间趋势。"],
            ["12 伦理与知情同意", "拟投稿→伦理审查；观察数据申请豁免/知情同意的依据；保护患者信息。"],
            ["13 注册与报告规范", "按机构要求确认注册；SQUIRE 2.0（QI）、STROBE（横断面基线）、RCT则CONSORT。"],
            ["14 目标期刊", "待选2–3本；需近3年同类型文章≥2篇、栏目匹配。"],
            ["15 时间与预算", "基线1月→干预3月→分析1月→写1–2月；统计咨询、观察表、培训时间。"],
            ["16 团队与分工", "手术室/PACU骨干各1–2名；统计顾问；数据审核员。"],
            ["17 预期贡献", "为交接流程提供可执行的分层清单；减少遗漏且不明显增加时间。"],
            ["18 返工/停止条件", "若每月<50例或关键项无法可靠观察，改横断面/质性；若执行率<60%，先做障碍研究。"],
        ],
        [1500, 7500],
        size=8.4,
        header_size=8.6,
    )

    # ---- chapter 18
    h1("十八、专业期刊常见退稿风险")
    lead("以下问题不一定都导致退稿，但容易在编辑初审或外审中暴露研究设计与论证不足。定题时就要提前规避。")

    h2("18.1 常见风险与改进方向")
    add_table(
        "常见退稿风险与定题阶段的改进",
        ["常见风险", "具体表现与改进方向"],
        [
            ["临床问题不明确", "只介绍工作做法，没有清楚的研究问题；应先说明现状、缺口和研究目的。"],
            ["干预内容无法复制", "只写“个体化、精细化、综合性护理”；应明确对象、步骤、频次、执行者和质量控制。"],
            ["对照组描述不清", "“常规护理”缺少具体内容；应说明既有流程和两组实际差异。"],
            ["结局指标过多", "希望一次证明所有方面都改善；应突出一个主要结局和少量关键次要结局。"],
            ["只比较培训成绩", "理论成绩变化不能充分证明临床能力或患者安全改善；应增加行为或流程指标。"],
            ["横断面数据解释因果", "相关性结果不宜写成“导致”；结论措辞应与研究设计一致。"],
            ["证据总结与实践脱节", "只汇总文献，没有形成可执行建议；应说明证据如何进入临床决策。"],
            ["病例数与设计不匹配", "事件很少却纳入大量因素；应根据样本与事件数控制分析复杂度。"],
            ["结论超出研究范围", "单中心、短期研究直接声称适合广泛推广；应明确外部验证和适用边界。"],
            ["护理属性不足", "核心干预和指标偏医疗，护理贡献不清；应突出护理评估、决策与处置价值。"],
            ["检索不系统", "只搜知网或完整题目，漏掉指南、系统评价和注册平台；应补检索记录和质量评价。"],
            ["样本量没有依据", "只写“病例够”；应写出基线、MCID、α、power、失访和样本量。"],
            ["伦理或注册补在最后", "伦理、知情同意、注册、数据管理应在选题阶段确认。"],
            ["统计分析计划缺失", "只写“用SPSS”；应写主要比较、效应量＋CI、混杂、缺失和敏感性分析。"],
            ["干预保真度未评价", "只报告效果，不报告是否按方案执行；应加过程评价和保真度。"],
            ["报告规范缺失", "不按研究设计报告；应按CONSORT/STROBE/COREQ/PRISMA/SQUIRE等规范报告。"],
        ],
        [1600, 7400],
        size=8.8,
    )

    h2("18.2 其他需要谨慎的题目")
    bullets([
        "使用自制问卷开展正式研究，却没有基本的测量学质量依据。",
        "在单中心、小样本、简单前后对照基础上作很强的疗效结论。",
        "同时堆叠多个热门概念，但没有真实技术或实施条件支撑。",
        "题目范围过大，如笼统讨论整个围术期优质护理，而缺少具体问题。",
        "重复开展已经非常普遍的护理模式比较，没有新人群、新机制或新结局。",
    ])

    h2("18.3 投稿前最后一轮检查")
    bullets([
        "题目、摘要和主要结局是否一致？",
        "是否说明了与最相近研究的差异，而不只是“本院首次”？",
        "样本量、主要结局、统计分析和伦理/注册信息是否齐？",
        "是否按相应报告规范核对过？",
        "是否读过目标期刊近2–3年的同类型文章和投稿须知？",
    ])

    # ---- conclusion
    h1("结语")
    lead("手术护理专业期刊选题的核心，不是先决定写哪种热门护理模式，而是找到值得解决的临床问题，通过文献确认真实空白，根据资源选择最简单且合适的研究设计，再用客观结局证明护理价值。")
    body("一个成熟的题目通常能够用一句话说清楚：针对哪类对象，研究什么问题，采取什么干预或观察什么因素，用什么结局评价，并能为哪本期刊的读者提供什么新的实践依据。做到这一步，题目才真正从“想法”变成了可以实施和论证的研究方案。")
    body("本版把四件事前置到了选题阶段：把证据检索做全，把样本量算清，把伦理和注册路径确认，把目标期刊读透。做到这四点，“方法可以吗”才不是一句自我感觉，而是一套能被别人复核的论证。")
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(18)
    p.paragraph_format.space_after = Pt(0)
    _add_rich_text(p, "从临床小切口进入，以患者价值为中心，以证据和方法保证可信度，以目标期刊检验表达与定位。",
                   size=11.5, east="Microsoft YaHei", latin="Arial",
                   color="25383D", bold=True)


# ---------------------------------------------------------------------------
# Appendices
# ---------------------------------------------------------------------------

def appendices():
    page_break()
    h1("附录A　一页纸选题论证卡（打印版）")
    lead("一个候选题一张。先填第1–10项；若第5–7、9–10项写不清，不要进入设计或投稿。使用时：先做五维快筛（第3章）→填本卡→找导师、统计/临床同事各看一次→再决定是否进入开题设计。")
    add_table(
        "一页纸选题论证卡",
        ["#", "论证项", "你的答案（写到别人能核对的证据或数字）"],
        [[str(i), item, ""] for i, item in enumerate([
            "临床现象", "问题严重性", "研究对象", "核心问题", "已有研究",
            "研究空白", "本题创新", "干预或变量", "主要结局", "样本与数据",
            "研究设计与分析", "伦理与知情同意", "注册与报告规范", "目标期刊",
            "时间与预算", "团队与分工", "预期贡献", "返工/停止条件",
        ], 1)],
        [500, 1650, 6850],
        size=9.5,
        header_size=9,
        first_col_bold=False,
        row_height=400,
        table_label="表A-1",
    )
    page_break()
    h1("附录B　文献检索记录与证据矩阵")
    lead("把正文第5–6章的检索与比较留在同一张表里。每完成一次检索就填入，不要等到写论文时补记。")

    h2("B1 检索记录表")
    add_table(
        "检索记录表（每次数据库检索填一行）",
        ["数据库/平台", "检索日期", "检索式（可直接复制）", "限定条件", "命中数", "去重后", "纳入数"],
        [["", "", "", "", "", "", ""] for _ in range(6)],
        [1200, 800, 3300, 1100, 700, 700, 1200],
        size=8.2,
        header_size=8.2,
        first_col_bold=False,
        row_height=450,
        table_label="表B-1",
    )
    body("筛选流程（填数字）：识别 ___ → 去重 ___ → 标题摘要初筛 ___ → 全文复筛 ___ → 纳入 ___。")
    body("同时记录：检索人、复核人；是否查阅指南/系统评价/注册平台；是否做引文追溯。")

    h2("B2 证据矩阵")
    add_table(
        "证据矩阵（每篇纳入研究一行）",
        ["文献（作者/年）", "设计/样本", "干预或对照", "主要结局与结果", "局限、与本题差异"],
        [["", "", "", "", ""] for _ in range(5)],
        [1200, 1200, 2300, 2100, 2200],
        size=8.3,
        header_size=8.3,
        first_col_bold=False,
        row_height=550,
        table_label="表B-2",
    )
    bullets([
        "□ 已检索 ≥2个中文数据库和 ≥2个英文数据库",
        "□ 已检索指南、系统评价及注册平台（ClinicalTrials.gov、ChiCTR、PROSPERO）",
        "□ 已使用主题词＋自由词＋同义词，不仅搜题目",
        "□ 已对三篇最相近文献做引文追溯",
        "□ 检索日期和检索式可复现，并由第二人复核",
    ], size=10)

    page_break()
    h1("附录C　结局指标定义与样本量计划")
    lead("先写清主要结局如何测量，再算需要多少例；两者是一张表上的两个部分。")

    h2("C1 结局指标定义表")
    add_table(
        "结局指标定义与测量表",
        ["指标（主要/次要/平衡）", "操作性定义", "数据源/工具", "时点", "测量者", "信效度/MCID/缺失"],
        [["", "", "", "", "", ""] for _ in range(4)],
        [1300, 2200, 1500, 1100, 1100, 1800],
        size=8.2,
        header_size=8.2,
        first_col_bold=False,
        row_height=520,
        table_label="表C-1",
    )

    h2("C2 样本量计划")
    add_table(
        "样本量估算记录",
        ["项目", "填写"],
        [
            ["主要结局", ""],
            ["研究设计", ""],
            ["基线率或均值（来源）", ""],
            ["MCID / 预期差值", ""],
            ["α（双侧）", ""],
            ["把握度", ""],
            ["预计失访率", ""],
            ["每组样本量", ""],
            ["总样本量", ""],
            ["软件及版本", ""],
            ["统计顾问复核", ""],
        ],
        [2200, 6800],
        size=9.2,
        first_col_bold=True,
        row_height=330,
        table_label="表C-2",
    )

    h2("C3 分析计划（至少写五句）")
    add_table(
        "统计分析计划速写",
        ["项目", "计划"],
        [
            ["描述统计", ""],
            ["主要比较（效应量 + 95%CI）", ""],
            ["混杂因素与调整", ""],
            ["缺失数据处理", ""],
            ["亚组 / 敏感性分析", ""],
        ],
        [2200, 6800],
        size=9.2,
        row_height=470,
        table_label="表C-3",
    )

    page_break()
    h1("附录D　目标期刊匹配表")
    lead("至少比较2–3本候选刊。以下几列全部填完，再决定“主投、备选、冲刺”。")
    add_table(
        "目标期刊匹配表（每刊一行）",
        ["期刊（ISSN/官网）", "栏目与近3年同题", "文章类型/字数", "设计/样本偏好", "周期/费用", "判断"],
        [["", "", "", "", "", ""] for _ in range(4)],
        [1400, 2500, 1400, 1800, 1100, 800],
        size=8.2,
        header_size=8.2,
        first_col_bold=False,
        row_height=570,
        table_label="表D-1",
    )
    body("我的选择：主投________________　备选________________　冲刺________________")
    body("投稿前核对：该刊近2–3年有同类型文章；栏目匹配；文章类型/字数符合；审稿周期和费用可接受；不在预警名单；投稿须知的伦理、注册、数据共享要求可满足。")
    add_callout("过关标准", "能说出目标期刊近2–3年发表的2篇同类型文章；能说清你的稿子属于哪种文章类型、预计字数；并能说清为何该刊读者会关心你的问题。")

    page_break()
    h1("附录E　方法学工具与报告规范速查")
    lead("先选设计，再选报告规范；在方案或数据收集前确定，不要等投稿时补。")
    add_table(
        "质量评价与证据分级工具",
        ["用途", "工具", "使用时机"],
        [
            ["指南质量评价", "AGREE II", "检索到指南后"],
            ["系统评价质量评价", "AMSTAR 2", "检索到系统评价后"],
            ["RCT偏倚风险", "RoB 2", "评价纳入RCT"],
            ["非随机干预研究偏倚风险", "ROBINS-I", "评价类实验/队列干预"],
            ["证据总体确定性", "GRADE", "汇总多个研究后"],
        ],
        [1800, 2200, 5000],
        size=9,
        table_label="表E-1",
    )
    add_table(
        "按研究类型选择报告规范",
        ["研究类型", "报告规范", "备注"],
        [
            ["随机对照试验", "CONSORT", "含扩展版（整群、非劣效、AI等）"],
            ["观察性研究", "STROBE", "队列、病例对照、横断面"],
            ["质性研究", "COREQ / SRQR", "访谈、焦点小组"],
            ["系统评价 / Meta分析", "PRISMA 2020", "另见PRISMA-ScR（范围综述）"],
            ["质量改进", "SQUIRE 2.0", "不是研究设计的替代"],
            ["干预描述", "TIDieR", "说明谁做、做什么、何时、多少次"],
            ["预测模型", "TRIPOD", "开发、验证、更新"],
            ["混合方法", "GRAMMS", "定量＋质性整合"],
            ["个案报告", "CARE", "少见事件、安全管理"],
            ["研究方案", "SPIRIT", "RCT方案"],
        ],
        [1900, 1800, 5300],
        size=8.8,
        table_label="表E-2",
    )
    h2("E3 注册平台与入口")
    bullets([
        "临床试验：中国临床试验注册中心（ChiCTR）；ClinicalTrials.gov。",
        "系统评价：PROSPERO；范围综述/其他方案：OSF等。",
        "报告规范门户：EQUATOR Network（www.equator-network.org）。",
    ], size=10)
    body("选择报告规范：先确认研究设计（RCT？观察性？质性？系统评价？QI？），再到EQUATOR Network或对应规范官网下载清单；投稿时附上填好的清单和页码。")

    h1("附录F　方法学依据与延伸阅读")
    lead("以下为本手册涉及的主要方法学依据。引用时请核对最新版本和原文；本手册不是系统综述。")

    h2("F1 报告规范与工具")
    refs = [
        "EQUATOR Network. Reporting guidelines. https://www.equator-network.org/",
        "Cochrane. Cochrane Handbook for Systematic Reviews of Interventions. https://training.cochrane.org/handbook",
        "JBI. JBI Manual for Evidence Synthesis. https://synthesismanual.jbi.global/",
        "Page MJ, et al. The PRISMA 2020 statement: an updated guideline for reporting systematic reviews. BMJ. 2021;372:n71.",
        "von Elm E, et al. The STROBE statement: guidelines for reporting observational studies. Lancet. 2007;370(9596):1453–1457.",
        "Tong A, Sainsbury P, Craig J. Consolidated criteria for reporting qualitative research (COREQ). Int J Qual Health Care. 2007;19(6):349–357.",
        "O'Brien BC, et al. Standards for Reporting Qualitative Research (SRQR). Acad Med. 2014;89(9):1245–1251.",
        "Ogrinc G, et al. SQUIRE 2.0. BMJ Qual Saf. 2016;25(12):986–992.",
        "Hoffmann TC, et al. Better reporting of interventions: TIDieR checklist and guide. BMJ. 2014;348:g1687.",
        "Collins GS, et al. TRIPOD: the TRIPOD statement. BMJ. 2015;350:g7594.",
        "Tricco AC, et al. PRISMA Extension for Scoping Reviews (PRISMA-ScR). Ann Intern Med. 2018;169(7):467–473.",
        "Chan AW, et al. SPIRIT 2013 explanation and elaboration. BMJ. 2013;346:e7586.",
    ]
    for r in refs:
        body(r, indent=False, size=9.4, after=4)

    h2("F2 质量评价、样本量与研究设计")
    refs2 = [
        "Shea BJ, et al. AMSTAR 2: a critical appraisal tool for systematic reviews. BMJ. 2017;358:j4008.",
        "Brouwers MC, et al. AGREE II. CMAJ. 2010;182(18):E839–E842.",
        "Guyatt GH, et al. GRADE: an emerging consensus on rating quality of evidence. BMJ. 2008;336(7650):924–926.",
        "Riley RD, et al. Calculating the sample size required for developing a clinical prediction model. BMJ. 2020;368:m441.",
        "Skivington K, et al. A new framework for developing and evaluating complex interventions: update of Medical Research Council guidance. BMJ. 2021;374:n2061.",
        "Schulz KF, Altman DG, Moher D. CONSORT 2010 statement. BMJ. 2010;340:c332.",
    ]
    for r in refs2:
        body(r, indent=False, size=9.4, after=4)

    h2("F3 伦理、注册与机构规定")
    refs3 = [
        "World Medical Association. Declaration of Helsinki – Ethical Principles for Medical Research Involving Human Participants（最新修订版）.",
        "国家卫生健康委、教育部、科技部、国家中医药局. 涉及人的生命科学和医学研究伦理审查办法. 2023.",
        "中国临床试验注册中心（ChiCTR）：https://www.chictr.org.cn/",
        "ClinicalTrials.gov：https://clinicaltrials.gov/",
        "PROSPERO：https://www.crd.york.ac.uk/prospero/",
    ]
    for r in refs3:
        body(r, indent=False, size=9.4, after=4)

    body("注：本手册为选题论证的实用工作手册，不是系统评价或临床指南。涉及伦理、注册、法规和期刊要求时，请以所在机构、伦理委员会、目标期刊和官方最新文件为准。", indent=False, size=9, color="6D7C80", after=0)


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def _clear_body(d):
    body_el = d.element.body
    for child in list(body_el):
        if child.tag == qn("w:sectPr"):
            continue
        body_el.remove(child)


def _update_header(d):
    sec = d.sections[0]
    for p in sec.header.paragraphs:
        for r in p.runs:
            if "选题指南" in r.text and "修订版" not in r.text:
                r.text = r.text.replace("选题指南", "选题指南 · 修订版")


def _add_toc_style(d):
    """Add a TOC 1 style so a Word-side field update keeps the manual look."""
    css = f'''
    <w:style {nsdecls("w")} w:type="paragraph" w:styleId="TOC1">
      <w:name w:val="toc 1"/>
      <w:basedOn w:val="Normal"/>
      <w:next w:val="Normal"/>
      <w:uiPriority w:val="39"/>
      <w:unhideWhenUsed/>
      <w:qFormat/>
      <w:pPr>
        <w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/></w:tabs>
        <w:spacing w:after="60" w:line="280" w:lineRule="auto"/>
      </w:pPr>
      <w:rPr>
        <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman"
                  w:eastAsia="SimSun" w:cs="Times New Roman"/>
        <w:color w:val="25383D"/>
        <w:sz w:val="21"/>
        <w:szCs w:val="21"/>
      </w:rPr>
    </w:style>
    '''
    existing = next(
        (s for s in d.styles.element.findall(qn("w:style"))
         if s.get(qn("w:styleId")) == "TOC1"),
        None,
    )
    if existing is None:
        d.styles.element.append(parse_xml(css))


def main():
    global doc, H1_PPR, H2_PPR, BULLET_PPR

    doc = Document(str(SRC))

    # Capture pPr templates from the original before clearing the body.
    for p in doc.paragraphs:
        name = p.style.name if p.style else None
        if name == "Heading 1" and H1_PPR is None:
            H1_PPR = copy.deepcopy(p._p.pPr)
        elif name == "Heading 2" and H2_PPR is None:
            H2_PPR = copy.deepcopy(p._p.pPr)
        elif name == "List Paragraph" and BULLET_PPR is None:
            BULLET_PPR = copy.deepcopy(p._p.pPr)

    assert H1_PPR is not None and H2_PPR is not None and BULLET_PPR is not None

    # Make sure the TOC rebuilds when the document is opened in Word.
    settings = doc.settings.element
    if settings.find(qn("w:updateFields")) is None:
        uf = OxmlElement("w:updateFields")
        settings.append(uf)

    _clear_body(doc)
    _update_header(doc)
    _add_toc_style(doc)

    doc.core_properties.title = "手术护理方向专业期刊选题指南（修订版）"
    doc.core_properties.subject = "从临床问题到论文题目的系统方法"
    doc.core_properties.comments = "修订版：新增证据检索、样本量与统计分析计划、伦理注册、期刊匹配等内容。"
    doc.core_properties.keywords = "手术护理；护理科研；选题；期刊；循证护理"
    doc.core_properties.revision = 2

    add_cover()
    add_usage()
    add_toc()
    part1()
    part2()
    part3()
    part4()
    appendices()

    if _H1_SEEN != H1_TITLES:
        raise AssertionError("H1 顺序与目录登记不一致\n" +
                             "\n".join(f"{i}: seen={a!r} / expected={b!r}"
                                       for i, (a, b) in enumerate(zip(_H1_SEEN, H1_TITLES)) if a != b))
    doc.save(str(OUT))
    json.dump({"titles": H1_TITLES,
               "markers": TOC_MARKERS},
              open(TOC_JSON, "w", encoding="utf-8"),
              ensure_ascii=False, indent=2)
    print("saved", OUT)
    print("tables", TABLE_NO, "h1", len(_H1_SEEN))


if __name__ == "__main__":
    main()
