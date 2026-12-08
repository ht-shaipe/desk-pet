#!/usr/bin/env python3
"""GitHub Release notes 的「marker 段」管理（共享模块）。

Release notes 由多个脚本分段维护（体积表、VirusTotal 报告……），每段以
HTML 注释 marker 开头，正文渲染时不可见。段与段必须互不干扰：
只替换自己的段，保留其他段与原始正文。

段边界约定：marker 所在行起，到下一个已知 marker 或正文结尾。
所有段按 SECTION_MARKERS 中的固定顺序排列，重跑任何脚本顺序不变。
"""

import json
import os
import subprocess

# 已知的段 marker，按 notes 中的固定排列顺序（新增段落在此登记）
SECTION_MARKERS = [
    "<!-- size-report -->",
    "<!-- virustotal -->",
]


def set_section(body: str, marker: str, section: str) -> str:
    """把 body 中 marker 对应的段替换为 section，保留其他段与正文。

    body 中尚无该 marker 时按固定顺序追加；其他段不存在时保持不存在。
    """
    if marker not in SECTION_MARKERS:
        raise ValueError(f"unknown section marker: {marker}")
    positions = sorted(
        (body.find(m), m) for m in SECTION_MARKERS if body.find(m) != -1
    )
    sections: dict = {}
    if positions:
        preamble = body[: positions[0][0]].rstrip()
        for i, (pos, m) in enumerate(positions):
            end = positions[i + 1][0] if i + 1 < len(positions) else len(body)
            sections[m] = body[pos:end].strip()
    else:
        preamble = body.rstrip()
    sections[marker] = section.strip()
    parts = [preamble] if preamble else []
    parts.extend(sections[m] for m in SECTION_MARKERS if m in sections)
    return "\n\n".join(parts)


def load_body(tag: str, repo: str) -> str:
    """读取 release notes 正文。"""
    raw = subprocess.check_output(
        ["gh", "release", "view", tag, "--repo", repo, "--json", "body"],
        text=True,
    )
    return json.loads(raw).get("body") or ""


def save_body(tag: str, repo: str, body: str) -> None:
    """写回 release notes 正文。"""
    subprocess.run(
        ["gh", "release", "edit", tag, "--repo", repo, "--notes", body],
        check=True,
    )


def update_section(marker: str, section: str, tag_env: str = "TAG",
                   repo_env: str = "REPO") -> None:
    """一站式：读 notes → 替换段 → 写回。"""
    tag = os.environ[tag_env]
    repo = os.environ[repo_env]
    body = set_section(load_body(tag, repo), marker, section)
    save_body(tag, repo, body)
