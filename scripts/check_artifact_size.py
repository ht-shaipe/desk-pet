#!/usr/bin/env python3
"""产物体积门禁：各平台安装包超基线即 fail，防依赖膨胀悄悄推大体积。

借鉴 WallpaperRust 项目 CI 的体积硬门禁（size gate）：依赖体积上涨是渐进的，
没有门禁时某个依赖让安装包翻倍很难被及时发觉。基线取 v0.1.39 各产物实测
体积 ×1.15（见 artifact-size-budget.json），体积表追加写入 GITHUB_STEP_SUMMARY。
新增依赖/功能导致体积上涨属预期时，更新基线文件后重新发版即可。

用法：check_artifact_size.py <target-triple> <bundle-dir>
"""

import glob
import json
import os
import sys

# Windows runner 的 Python stdout 默认 cp1252，print 中文会 UnicodeEncodeError
# （v0.1.40 的 Windows 发布即死在「体积门禁通过」这行成功消息上），强制 UTF-8。
for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8")

BUDGET_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "artifact-size-budget.json")

# 各 target 关心的产物与 bundle 目录下的匹配 glob（与 release.yml
# "Upload release assets" 的收集逻辑保持一致）
PATTERNS = {
    "aarch64-apple-darwin": [
        ("app.tar.gz", "macos/*.app.tar.gz"),
        ("dmg", "dmg/*.dmg"),
    ],
    "x86_64-apple-darwin": [
        ("app.tar.gz", "macos/*.app.tar.gz"),
        ("dmg", "dmg/*.dmg"),
    ],
    "x86_64-pc-windows-msvc": [
        ("msi", "msi/*.msi"),
        ("nsis-exe", "nsis/*-setup.exe"),
    ],
}


def mb(num_bytes: float) -> str:
    return f"{num_bytes / 1048576:.1f} MB"


def main() -> int:
    if len(sys.argv) != 3:
        print(f"usage: {sys.argv[0]} <target-triple> <bundle-dir>", file=sys.stderr)
        return 2
    target, bundle_dir = sys.argv[1], sys.argv[2]
    if target not in PATTERNS:
        print(f"::error::unknown target {target}")
        return 2

    with open(BUDGET_FILE, encoding="utf-8") as fh:
        budgets = json.load(fh)[target]

    rows, over = [], []
    for kind, pattern in PATTERNS[target]:
        matches = sorted(glob.glob(os.path.join(bundle_dir, pattern)))
        if not matches:
            print(f"::warning::{kind} 产物缺失（{pattern}），跳过该类体积检查")
            continue
        budget = int(budgets[kind])
        for path in matches:
            size = os.path.getsize(path)
            rows.append((os.path.basename(path), size, budget))
            if size > budget:
                over.append((os.path.basename(path), size, budget))

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary and rows:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(f"\n## 产物体积门禁（{target}）\n\n")
            fh.write("| 产物 | 实际 | 基线(+15%) | 占比 |\n|---|---|---|---|\n")
            for name, size, budget in rows:
                fh.write(f"| {name} | {mb(size)} | {mb(budget)} | {size / budget * 100:.0f}% |\n")

    if over:
        for name, size, budget in over:
            print(
                f"::error::{name} 体积 {size} 字节（{mb(size)}）超基线 {budget} 字节"
                f"（{mb(budget)}，{size / budget * 100:.0f}%）"
            )
        print(
            "::error::体积门禁未通过。若本次体积上涨属预期，"
            "请更新 scripts/artifact-size-budget.json 后重新发版。"
        )
        return 1

    print(f"体积门禁通过：{len(rows)} 个产物均在基线内")
    return 0


if __name__ == "__main__":
    sys.exit(main())
