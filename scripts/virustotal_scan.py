#!/usr/bin/env python3
"""把 release 安装包送 VirusTotal 扫描，报告链接写进 Release notes（幂等）。

背景（借鉴 rustyfiles 的 virustotal.yml）：安装包未购买代码签名时，
SmartScreen 拦截与杀软误报是用户第一痛点；把每个 release 的扫描报告
链接放在 Release 页面，用户可自行核验，比「请信任我」有说服力。

流程：
1. gh release download 拉取安装包资产（.dmg / .exe / .msi；
   .app.tar.gz 等更新器中间产物不扫，内容与安装包一致）。
2. 逐文件按 SHA-256 查 VirusTotal：已有报告直接取链接（免费 API 限流
   4 次/分钟，重复上传浪费配额），未知才上传；>32MB 先申请专用 upload_url。
3. 报告链接以 marker 段写回 Release notes（relnotes.set_section），
   不影响体积表等其他段。

设计取舍：扫描失败只告警不阻断——杀软误报本就常见，此脚本是透明化
手段而非门禁；VT_API_KEY 未配置时静默跳过。
环境变量：TAG、REPO、VT_API_KEY（必需）、GH_TOKEN（gh 自行读取）、
VT_API（可选，默认 https://www.virustotal.com/api/v3，测试时指向 mock）。
"""

import hashlib
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relnotes

MARKER = "<!-- virustotal -->"
DEFAULT_API = "https://www.virustotal.com/api/v3"
# 免费账号 4 请求/分钟，请求间隔留余量（测试时经 VT_REQUEST_INTERVAL 调小）
REQUEST_INTERVAL_SECONDS = float(os.environ.get("VT_REQUEST_INTERVAL", "16"))
# 超过该大小须先申请专用上传地址
LARGE_FILE_BYTES = 32 << 20
INSTALLER_PATTERNS = ["*.dmg", "*.exe", "*.msi"]


def vt_call(url: str, api_key: str, data=None, headers=None):
    """带限流的 VT API 调用，返回 (status, json_or_None)。"""
    time.sleep(REQUEST_INTERVAL_SECONDS)
    req = urllib.request.Request(
        url, data=data, headers={"x-apikey": api_key, **(headers or {})}
    )
    try:
        with urllib.request.urlopen(req, timeout=600) as r:
            import json
            return r.status, json.load(r)
    except urllib.error.HTTPError as e:
        return e.code, None


def vt_upload(path: str, api_key: str, api_base: str):
    """上传一个文件，返回 (status, analysis_id_or_None)。"""
    size = os.path.getsize(path)
    url = f"{api_base}/files"
    if size > LARGE_FILE_BYTES:
        code, j = vt_call(f"{api_base}/files/upload_url", api_key)
        if code != 200:
            return code, None
        url = j["data"]
    boundary = "deskpet-vt-upload"
    head = (
        f'--{boundary}\r\nContent-Disposition: form-data; name="file"; '
        f'filename="{os.path.basename(path)}"\r\n'
        "Content-Type: application/octet-stream\r\n\r\n"
    ).encode()
    with open(path, "rb") as f:
        body = head + f.read() + f"\r\n--{boundary}--\r\n".encode()
    return vt_call(
        url,
        api_key,
        body,
        {"Content-Type": f"multipart/form-data; boundary={boundary}"},
    )


def scan_file(path: str, api_key: str, api_base: str) -> str:
    """单文件：查已有报告 → 无则上传。返回报告链接，失败返回空串。"""
    with open(path, "rb") as f:
        sha = hashlib.sha256(f.read()).hexdigest()
    file_link = f"https://www.virustotal.com/gui/file/{sha}/detection"
    code, _ = vt_call(f"{api_base}/files/{sha}", api_key)
    if code == 200:
        print(f"  {os.path.basename(path)}: already known, reusing report")
        return file_link
    if code == 409:
        print(f"  {os.path.basename(path)}: analysis pending, reusing report")
        return file_link
    code, j = vt_upload(path, api_key, api_base)
    if code == 200 and j:
        print(f"  {os.path.basename(path)}: uploaded for analysis")
        return f"https://www.virustotal.com/gui/file-analysis/{j['data']['id']}/detection"
    print(
        f"::warning::{os.path.basename(path)}: VirusTotal answered {code}, no report link"
    )
    return ""


def main() -> int:
    api_key = os.environ.get("VT_API_KEY", "").strip()
    if not api_key:
        print("::warning::未配置 secrets.VT_API_KEY，跳过 VirusTotal 扫描")
        return 0
    tag = os.environ["TAG"]
    repo = os.environ["REPO"]
    api_base = os.environ.get("VT_API", DEFAULT_API).rstrip("/")

    patterns = list(INSTALLER_PATTERNS)
    for i, pat in enumerate(patterns):
        patterns[i] = f"--pattern={pat}"
    subprocess.check_call(
        ["gh", "release", "download", tag, "--repo", repo, "--dir", "vt"]
        + patterns
    )

    import glob

    paths = sorted(glob.glob("vt/*"))
    if not paths:
        print("::warning::未找到可扫描的安装包资产（.dmg/.exe/.msi）")
        return 0

    print(f"Scanning {len(paths)} installer(s) on VirusTotal…")
    links = []
    for path in paths:
        link = scan_file(path, api_key, api_base)
        if link:
            links.append((os.path.basename(path), link))

    if not links:
        print("::warning::没有任何安装包拿到 VirusTotal 报告链接")
        return 0

    rows = "\n".join(f"- [`{name}`]({link})" for name, link in links)
    section = (
        f"{MARKER}\n\n## 杀毒软件扫描（VirusTotal）\n\n"
        "安装包已送 [VirusTotal](https://www.virustotal.com) 扫描，"
        "点击查看各引擎检测结果：\n\n" + rows
    )
    body = relnotes.set_section(relnotes.load_body(tag, repo), MARKER, section)
    relnotes.save_body(tag, repo, body)
    print(f"OK VirusTotal report links added for {len(links)} installer(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
