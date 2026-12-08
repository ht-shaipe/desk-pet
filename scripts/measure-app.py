#!/usr/bin/env python3
"""desk-pet 自身常驻性能度量：冷启动 + 空闲占用采样。

借鉴 Pane 项目 measure-* 脚本体系的核心思想：把「常驻占用尽量低」从口号
变成可重复测量、可看趋势的数字。只做记录不做门禁——CI runner 与本机
噪声都大，绝对值没意义，跨版本趋势才有意义。

度量口径（macOS）：
- 冷启动：--app 模式经 LaunchServices `open` 启动（部分系统 app 绕过
  LaunchServices 直接 exec 会被 SIGKILL），从发起到 pgrep 发现进程为
  t_alive；启动回落 t_settle 为 CPU 持续回落的时刻（UI/托盘/WebView
  初始化完成的行为学代理——无障碍权限拿不到窗口事件，CPU 回落是稳定
  可测的近似）；
- 空闲占用：settle 后持续采样 RSS（ps rss）与 CPU（cputime 差分 /
  墙钟差分 = 单核百分比），报告均值与峰值。

用法：
  python3 scripts/measure-app.py --app "target/aarch64-apple-darwin/release/bundle/macos/Desk Pet.app" --seconds 15
  python3 scripts/measure-app.py --binary target/release/desk-pet
输出：人读摘要；--json <path> 落盘；设置 GITHUB_STEP_SUMMARY 时追加表格。
"""

import argparse
import json
import os
import plistlib
import re
import subprocess
import sys
import time

SAMPLE_INTERVAL = 0.5  # 秒
ALIVE_TIMEOUT = 10.0  # open 后等待进程出现的秒数


def sh(*args):
    return subprocess.run(args, capture_output=True, text=True)


def resolve_executable(app: str | None, binary: str | None) -> tuple[str, str]:
    """返回 (可执行文件路径, 进程名)；--app 与 --binary 二选一。"""
    if binary:
        return binary, os.path.basename(binary)
    plist_path = os.path.join(app, "Contents", "Info.plist")
    with open(plist_path, "rb") as fh:
        exe_name = plistlib.load(fh).get("CFBundleExecutable")
    if not exe_name:
        raise SystemExit(f"::error::{plist_path} 缺 CFBundleExecutable")
    return os.path.join(app, "Contents", "MacOS", exe_name), exe_name


def instance_running(exe_name: str) -> bool:
    return sh("pgrep", "-x", exe_name).returncode == 0


def launch(app: str | None, exe_path: str, exe_name: str) -> tuple[int | None, object, float, float | None]:
    """启动目标，返回 (pid, popen句柄或None, t0, t_alive)。"""
    t0 = time.perf_counter()
    if app:
        # 经 LaunchServices 启动：部分系统 app 直接 exec 会被 SIGKILL，
        # 且 open 路径与用户双击一致，冷启动数字更真实
        result = sh("open", app)
        if result.returncode != 0:
            raise SystemExit(f"::error::open 失败：{result.stderr.strip()}")
        while time.perf_counter() - t0 < ALIVE_TIMEOUT:
            out = sh("pgrep", "-x", exe_name).stdout.strip()
            if out:
                return int(out.splitlines()[0]), None, t0, time.perf_counter() - t0
            time.sleep(0.1)
        raise SystemExit(
            f"::error::{ALIVE_TIMEOUT}s 内未发现 {exe_name} 进程"
            "（启动失败，或单实例插件把启动转给了既有实例）"
        )
    proc = subprocess.Popen(
        [exe_path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    return proc.pid, proc, t0, None


def read_proc(pid: int) -> tuple[int, float] | None:
    """(rss_kb, cpu_seconds)；进程退出返回 None。"""
    result = sh("ps", "-o", "rss=,time=", "-p", str(pid))
    if result.returncode != 0 or not result.stdout.strip():
        return None
    parts = result.stdout.split()
    if len(parts) < 2:
        return None
    return int(parts[0]), parse_cputime(parts[1])


def parse_cputime(text: str) -> float:
    """ps time 格式：[DD-]HH:MM:SS 或 MM:SS.ss。"""
    m = re.match(r"(?:(\d+)-)?(\d+):(\d{1,2}):(\d{1,2}(?:\.\d+)?)", text)
    if m:
        d, h, mi, s = (float(x) if x else 0 for x in m.groups())
        return d * 86400 + h * 3600 + mi * 60 + s
    m = re.match(r"(\d+):(\d{1,2}(?:\.\d+)?)", text)
    if m:
        return float(m.group(1)) * 60 + float(m.group(2))
    return 0.0


def sample_loop(pid, proc, t0, t_alive, settle_cpu: float, idle_seconds: float):
    """采样到 settle 后再采 idle_seconds；返回指标字典。"""
    rss_series, cpu_series = [], []
    prev = None  # (wall, rss, cpu)
    t_settle = None
    settled_at = None
    low_streak = 0
    while True:
        if proc is not None and proc.poll() is not None:
            # 僵尸进程在 ps 里仍有条目（rss=0），必须以 poll() 为准判定存活
            raise SystemExit(
                f"::error::进程提前退出（退出码 {proc.returncode}）。"
                "可能触发了单实例插件（先退出运行中的实例）。"
            )
        now = time.perf_counter()
        snap = read_proc(pid)
        if snap is None:
            if proc is None:
                raise SystemExit("::error::进程已退出（open 启动后被系统或单实例插件终止）")
            time.sleep(SAMPLE_INTERVAL)
            continue
        rss, cpu = snap
        if t_alive is None:
            t_alive = now - t0
        if prev is not None:
            wall = now - prev[0]
            cpu_pct = max(0.0, (cpu - prev[2]) / wall * 100) if wall > 0 else 0.0
            cpu_series.append(cpu_pct)
            rss_series.append(rss)
            if t_settle is None:
                # 至少先采 4 个样本（覆盖启动尖峰），再等连续 2 个样本低于阈值
                if len(cpu_series) >= 4:
                    if cpu_pct < settle_cpu:
                        low_streak += 1
                        if low_streak >= 2:
                            t_settle = now - t0
                            settled_at = now
                    else:
                        low_streak = 0
        prev = (now, rss, cpu)
        # 兜底：60s 内 settle 不下来（异常环境）就按当前数据出报告
        if t_settle is None and now - t0 > 60:
            t_settle = now - t0
            settled_at = now
        if t_settle is not None and now - settled_at >= idle_seconds:
            break
        time.sleep(SAMPLE_INTERVAL)
    return {
        "t_alive_s": round(t_alive, 3),
        "t_settle_s": round(t_settle, 3),
        "rss_avg_mb": round(sum(rss_series) / len(rss_series) / 1024, 1),
        "rss_peak_mb": round(max(rss_series) / 1024, 1),
        "cpu_avg_pct": round(sum(cpu_series) / len(cpu_series), 2),
        "cpu_peak_pct": round(max(cpu_series), 2),
        "samples": len(cpu_series),
    }


def stop(pid, proc) -> None:
    if proc is not None:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)
        return
    sh("kill", str(pid))
    for _ in range(10):
        probe = sh("ps", "-o", "pid=", "-p", str(pid))
        if probe.returncode != 0 or not probe.stdout.strip():
            return
        time.sleep(0.5)
    sh("kill", "-9", str(pid))


def main() -> int:
    parser = argparse.ArgumentParser(description="desk-pet 常驻性能度量")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--app", help=".app 包路径（经 LaunchServices 启动）")
    group.add_argument("--binary", help="可执行文件路径（直接 exec）")
    parser.add_argument("--seconds", type=float, default=15.0, help="空闲采样时长（默认 15s）")
    parser.add_argument("--settle-cpu", type=float, default=5.0, help="settle 判定的 CPU 阈值（单核 %%，默认 5）")
    parser.add_argument("--json", dest="json_out", help="指标 JSON 落盘路径")
    args = parser.parse_args()

    exe_path, exe_name = resolve_executable(args.app, args.binary)
    if not os.path.isfile(exe_path):
        raise SystemExit(f"::error::可执行文件不存在：{exe_path}")
    if instance_running(exe_name):
        raise SystemExit(
            f"::error::检测到正在运行的 {exe_name} 实例，单实例插件会让新进程立即退出；请先退出再度量。"
        )

    print(f"度量对象：{exe_path}")
    print(f"冷启动中（settle 判定：连续 2 样本 CPU < {args.settle_cpu}%）…")
    pid, proc, t0, t_alive = launch(args.app, exe_path, exe_name)
    try:
        metrics = sample_loop(pid, proc, t0, t_alive, args.settle_cpu, args.seconds)
    finally:
        stop(pid, proc)

    if metrics["rss_avg_mb"] == 0.0:
        print("::warning::RSS 采样全为 0，进程可能未正常运行（如无窗口会话的环境）")
    label = os.path.basename(exe_path.rstrip("/"))
    print(
        f"进程可见：{metrics['t_alive_s']}s\n"
        f"启动回落（settle）：{metrics['t_settle_s']}s\n"
        f"空闲 RSS：均值 {metrics['rss_avg_mb']}MB / 峰值 {metrics['rss_peak_mb']}MB\n"
        f"空闲 CPU：均值 {metrics['cpu_avg_pct']}% / 峰值 {metrics['cpu_peak_pct']}%（单核=100%）\n"
        f"样本数：{metrics['samples']}"
    )

    if args.json_out:
        metrics["target"] = exe_path
        with open(args.json_out, "w", encoding="utf-8") as fh:
            json.dump(metrics, fh, ensure_ascii=False, indent=2)
        print(f"JSON 已写入 {args.json_out}")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(f"\n## 常驻性能度量（{label}）\n\n")
            fh.write("| 指标 | 值 |\n|---|---|\n")
            fh.write(f"| 进程可见 | {metrics['t_alive_s']} s |\n")
            fh.write(f"| 启动回落 | {metrics['t_settle_s']} s |\n")
            fh.write(f"| 空闲 RSS 均值/峰值 | {metrics['rss_avg_mb']} / {metrics['rss_peak_mb']} MB |\n")
            fh.write(f"| 空闲 CPU 均值/峰值 | {metrics['cpu_avg_pct']}% / {metrics['cpu_peak_pct']}% |\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
