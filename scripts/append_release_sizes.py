#!/usr/bin/env python3
"""把各平台安装包体积表追加到 GitHub Release notes（幂等）。

体积门禁（check_artifact_size.py）的透明化部分：门禁只挡超限，体积表让
每次发版的体积变化在 Release 页面直接可见。

体积段以 HTML 注释 marker 界定（relnotes.set_section），重跑时替换旧段
而非重复追加，且不影响 VirusTotal 等其他脚本维护的段。
环境变量：TAG（如 v0.2.0）、REPO（owner/name）、GH_TOKEN（gh 自行读取）。
"""

import json
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relnotes

MARKER = "<!-- size-report -->"


def main() -> int:
    tag = os.environ["TAG"]
    repo = os.environ["REPO"]

    raw = subprocess.check_output(
        ["gh", "release", "view", tag, "--repo", repo, "--json", "assets,body"],
        text=True,
    )
    data = json.loads(raw)
    # 排除签名/清单/fragment 等非安装包资产
    sizes = [
        (a["name"], a["size"])
        for a in data["assets"]
        if not a["name"].endswith((".sig", ".json"))
    ]
    table = "| 文件 | 体积 |\n|---|---|\n" + "".join(
        f"| {name} | {size / 1048576:.1f} MB |\n" for name, size in sorted(sizes)
    )
    section = f"{MARKER}\n\n## 安装包体积\n\n{table}"
    body = relnotes.set_section(data.get("body") or "", MARKER, section)
    subprocess.run(
        ["gh", "release", "edit", tag, "--repo", repo, "--notes", body],
        check=True,
    )
    print(f"OK release notes updated with {len(sizes)} artifact sizes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
