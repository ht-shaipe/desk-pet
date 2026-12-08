#!/usr/bin/env python3
"""发布产物机密扫描：安装包/更新包解包后多编码扫描，命中规则即 fail。

借鉴 Pane 项目 forbidden-scan 的两点核心做法：
1. 多编码解码扫描——同一份字节流按 latin-1（覆盖 ASCII/UTF-8 字节）与
   UTF-16LE（Windows 二进制常见宽字符串）各扫一遍，防止靠编码差异绕过；
2. 解包后再扫——压缩容器（tar.gz / NSIS exe / MSI）先解包，裸扫压缩流
   会漏掉真实内容（Pane 原话：「避免压缩掩盖泄漏」）。

规则见 scripts/secret-scan-rules.txt（每行一条正则，忽略大小写）；
已知误报可把匹配文本的稳定子串加进 scripts/secret-scan-allow.txt。

用法：scan-release.py <bundle-dir-or-artifact>...
  - 目录（含 .app）：递归走查其中文件
  - .tar.gz/.tgz：解包到临时目录后走查
  - .exe/.msi：7z 解包（7z 不可用或解包失败时退回裸扫）
  - .dmg：跳过（内容与同目录 .app 一致，已走查）
"""

import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

# Windows runner 的 Python stdout 默认 cp1252，print 中文会 UnicodeEncodeError，
# 与 check_artifact_size.py 同样强制 UTF-8。
for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8")

HERE = os.path.dirname(os.path.abspath(__file__))
RULES_FILE = os.path.join(HERE, "secret-scan-rules.txt")
ALLOW_FILE = os.path.join(HERE, "secret-scan-allow.txt")

# 单文件扫描上限（防止意外扫到超大镜像拖死 CI；desk-pet 产物最大 ~30MB）
MAX_SCAN_BYTES = 256 * 1024 * 1024


def load_rules():
    rules = []
    with open(RULES_FILE, encoding="utf-8") as fh:
        for lineno, line in enumerate(fh, 1):
            text = line.strip()
            if not text or text.startswith("#"):
                continue
            rules.append((lineno, text))
    if not rules:
        raise SystemExit(f"::error::规则文件为空：{RULES_FILE}")
    # 合成一条 alternation 正则，单趟扫描；named group 定位命中的规则行号
    parts = [f"(?P<r{i}>{pattern})" for i, (_, pattern) in enumerate(rules)]
    combined = re.compile("|".join(parts), re.IGNORECASE)
    allows = []
    with open(ALLOW_FILE, encoding="utf-8") as fh:
        allows = [line.strip() for line in fh if line.strip() and not line.strip().startswith("#")]
    return rules, combined, allows


def mask(matched: str) -> str:
    """脱敏展示：只给前 8 个字符与长度，绝不把完整机密打进日志。"""
    if len(matched) <= 8:
        return "*" * len(matched)
    return f"{matched[:8]}…(len={len(matched)})"


def find_7z() -> str | None:
    exe = shutil.which("7z") or shutil.which("7z.exe")
    if exe:
        return exe
    win_candidate = r"C:\Program Files\7-Zip\7z.exe"
    if os.path.isfile(win_candidate):
        return win_candidate
    return None


def extract_with_7z(tool: str, archive: str, dest: str) -> bool:
    result = subprocess.run(
        [tool, "x", "-y", f"-o{dest}", archive],
        capture_output=True,
        text=True,
        timeout=600,
    )
    return result.returncode == 0 and len(os.listdir(dest)) > 0


def extract_tar(archive: str, dest: str) -> None:
    with tarfile.open(archive, "r:*") as tar:
        try:
            tar.extractall(dest, filter="data")
        except TypeError:  # Python < 3.12 无 filter 参数
            tar.extractall(dest)


def collect_files(path: str, work_root: str, pending: list) -> None:
    """把输入路径展开成待扫描的普通文件列表；容器解包到 work_root 下的临时目录。"""
    name = os.path.basename(path)
    lower = path.lower()
    if os.path.isdir(path):
        for root, _dirs, files in os.walk(path):
            # 目录内的容器（tar.gz/exe/msi/dmg）也要递归走分类器，
            # 直接 append 会把压缩包当普通文件裸扫（曾因此漏扫 tar.gz 内的 PEM）
            for f in files:
                collect_files(os.path.join(root, f), work_root, pending)
    elif lower.endswith((".tar.gz", ".tgz")):
        dest = tempfile.mkdtemp(dir=work_root)
        extract_tar(path, dest)
        for root, _dirs, files in os.walk(dest):
            for f in files:
                pending.append(os.path.join(root, f))
    elif lower.endswith((".exe", ".msi")):
        tool = find_7z()
        if tool:
            dest = tempfile.mkdtemp(dir=work_root)
            if extract_with_7z(tool, path, dest):
                for root, _dirs, files in os.walk(dest):
                    for f in files:
                        pending.append(os.path.join(root, f))
                return
            print(f"::warning::{name} 7z 解包失败，退回裸扫（压缩内容可能扫不到）")
        else:
            print(f"::warning::未找到 7z，{name} 只做裸扫（NSIS/MSI 压缩内容可能扫不到）")
        pending.append(path)
    elif lower.endswith(".dmg"):
        print(f"跳过 {name}（压缩镜像，内容与同目录 .app 一致，.app 已走查）")
    elif os.path.isfile(path):
        pending.append(path)
    else:
        raise SystemExit(f"::error::路径不存在：{path}")


def scan_file(path: str, combined: re.Pattern, allows: list) -> tuple | None:
    """单文件双编码扫描；返回 (规则行号, 规则, 编码, 脱敏串) 或 None。"""
    try:
        size = os.path.getsize(path)
    except OSError:
        return None
    if size == 0 or size > MAX_SCAN_BYTES:
        return None
    with open(path, "rb") as fh:
        data = fh.read()
    for encoding in ("latin-1", "utf-16-le"):
        text = data.decode(encoding, "ignore")
        m = combined.search(text)
        while m:
            matched = m.group(0)
            # allow 子串在命中点 ±64 字符窗口内查找：规则常只匹配片段
            # （如 PEM 头行），allow 需要能引用命中文本之外的上下文
            window = text[max(0, m.start() - 64) : m.end() + 64]
            if not any(a in window for a in allows):
                rule_index = int(m.lastgroup[1:])
                return (rule_index, encoding, mask(matched))
            m = combined.search(text, m.end())
    return None


def main() -> int:
    if len(sys.argv) < 2:
        print(f"usage: {sys.argv[0]} <bundle-dir-or-artifact>...", file=sys.stderr)
        return 2
    rules, combined, allows = load_rules()
    hits = []
    scanned = 0
    total_bytes = 0
    with tempfile.TemporaryDirectory(prefix="deskpet-scan-") as work_root:
        pending = []
        for arg in sys.argv[1:]:
            collect_files(arg, work_root, pending)
        for path in pending:
            result = scan_file(path, combined, allows)
            scanned += 1
            total_bytes += os.path.getsize(path) if os.path.exists(path) else 0
            if result:
                rule_index, encoding, masked = result
                lineno, pattern = rules[rule_index]
                rel = os.path.relpath(path, work_root) if path.startswith(work_root) else path
                hits.append((rel, lineno, pattern, encoding, masked))
    if hits:
        for rel, lineno, pattern, encoding, masked in hits:
            print(f"::error::{rel} 命中规则第 {lineno} 行（{encoding}）：{masked}")
        print(f"::error::机密扫描未通过：{len(hits)} 个命中。确认为误报时，把匹配文本的稳定子串加入 scripts/secret-scan-allow.txt。")
        return 1
    print(f"机密扫描通过：{scanned} 个文件，{total_bytes / 1048576:.1f} MB，{len(rules)} 条规则，双编码，0 命中")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(f"\n## 机密扫描\n\n{scanned} 个文件 / {total_bytes / 1048576:.1f} MB / {len(rules)} 条规则 / 0 命中\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
