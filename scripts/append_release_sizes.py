#!/usr/bin/env python3
"""把各平台安装包体积表追加到 GitHub Release notes（幂等）。

体积门禁（check_artifact_size.py）的透明化部分：门禁只挡超限，体积表让
每次发版的体积变化在 Release 页面直接可见。

体积段以 HTML 注释 marker 界定，重跑时替换旧段而非重复追加。
环境变量：TAG（如 v0.2.0）、REPO（owner/name）、GH_TOKEN（gh 自行读取）。
"""

import json
import os
import subprocess
import sys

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
    body = data.get("body") or ""
    head = body.split(MARKER)[0].rstrip() if MARKER in body else body.rstrip()
    table = "| 文件 | 体积 |\n|---|---|\n" + "".join(
        f"| {name} | {size / 1048576:.1f} MB |\n" for name, size in sorted(sizes)
    )
    new_body = f"{head}\n\n{MARKER}\n\n## 安装包体积\n\n{table}"
    subprocess.run(
        ["gh", "release", "edit", tag, "--repo", repo, "--notes", new_body],
        check=True,
    )
    print(f"OK release notes updated with {len(sizes)} artifact sizes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
