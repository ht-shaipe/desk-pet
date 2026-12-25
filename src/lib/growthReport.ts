import type { DiskGrowthEntry, DiskGrowthLevel, DiskGrowthReport } from "@/types";

/** 导出报告的文案（由调用方用 i18n 提供，纯函数不依赖 vue-i18n）。 */
export interface GrowthReportLabels {
  title: string;
  root: string;
  previous: string;
  current: string;
  totalBefore: string;
  totalAfter: string;
  change: string;
  path: string;
  level: string;
  diff: string;
  empty: string;
  levels: Record<DiskGrowthLevel, string>;
}

/** 分级色：增长暖色、减少绿色、新增强调色。与界面色一致。 */
const LEVEL_COLORS: Record<DiskGrowthLevel, string> = {
  significant: "#f56c6c",
  fast: "#e6a23c",
  minor: "#409eff",
  new: "#409eff",
  decreased: "#67c23a",
  stable: "#909399",
};

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

function fmtBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = Math.abs(bytes);
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  const text = `${value >= 100 || index === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[index]}`;
  return bytes < 0 ? `-${text}` : text;
}

function signed(bytes: number): string {
  return bytes > 0 ? `+${fmtBytes(bytes)}` : bytes < 0 ? `-${fmtBytes(-bytes)}` : fmtBytes(0);
}

function row(item: DiskGrowthEntry, labels: GrowthReportLabels): string {
  const color = LEVEL_COLORS[item.level];
  return `<tr>
    <td class="path" title="${escapeHtml(item.path)}">${escapeHtml(item.path)}</td>
    <td><span class="dot" style="background:${color}"></span>${escapeHtml(labels.levels[item.level])}</td>
    <td class="num" style="color:${item.diff > 0 ? "#d48806" : item.diff < 0 ? "#389e0d" : "#8c8c8c"}">${escapeHtml(signed(item.diff))}</td>
    <td class="num muted">${escapeHtml(fmtBytes(item.oldSize))}</td>
    <td class="num muted">${escapeHtml(fmtBytes(item.newSize))}</td>
  </tr>`;
}

/** 生成自包含的空间变化 HTML 报告（无外部资源，可直接打开 / 打印）。 */
export function buildGrowthReportHtml(
  report: DiskGrowthReport,
  labels: GrowthReportLabels,
): string {
  const totalDiff = report.totalNew - report.totalOld;
  const rows = report.entries.map((item) => row(item, labels)).join("\n");
  return `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>${escapeHtml(labels.title)} · ${escapeHtml(report.root)}</title>
<style>
  :root { color-scheme: light dark; }
  * { box-sizing: border-box; }
  body { margin: 0; padding: 32px; font: 14px/1.6 -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif; background: #f6f8fb; color: #1f2937; }
  main { max-width: 960px; margin: 0 auto; }
  h1 { margin: 0 0 4px; font-size: 20px; letter-spacing: .2px; }
  .root { margin: 0 0 20px; font-family: ui-monospace, Menlo, monospace; font-size: 12px; color: #5b6779; word-break: break-all; }
  .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin-bottom: 20px; }
  .card { padding: 12px 14px; border: 1px solid #e4e9f0; border-radius: 10px; background: #fff; }
  .card .k { font-size: 11px; color: #5b6779; }
  .card .v { margin-top: 2px; font-size: 18px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .card .sub { font-size: 11px; color: #8b95a7; }
  table { width: 100%; border-collapse: collapse; background: #fff; border: 1px solid #e4e9f0; border-radius: 10px; overflow: hidden; }
  th, td { padding: 7px 10px; border-top: 1px solid #eef1f6; text-align: left; vertical-align: top; }
  th { border-top: 0; font-size: 11px; font-weight: 600; color: #5b6779; background: #fafbfd; }
  td { font-size: 12px; }
  td.path { font-family: ui-monospace, Menlo, monospace; max-width: 380px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  td.num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
  td.muted { color: #8b95a7; }
  .dot { display: inline-block; width: 7px; height: 7px; margin-right: 6px; border-radius: 99px; vertical-align: 1px; }
  .empty { padding: 24px; text-align: center; color: #8b95a7; }
  footer { margin-top: 14px; font-size: 11px; color: #8b95a7; }
  @media (prefers-color-scheme: dark) {
    body { background: #17181c; color: #e8ecf4; }
    .card, table { background: #22242a; border-color: #3b414e; }
    th { background: #262830; color: #939db4; }
    th, td { border-color: #31353e; }
    .root, .card .k, .card .sub, footer { color: #939db4; }
  }
</style>
</head>
<body>
<main>
  <h1>${escapeHtml(labels.title)}</h1>
  <p class="root">${escapeHtml(labels.root)}: ${escapeHtml(report.root)}</p>
  <div class="cards">
    <div class="card">
      <div class="k">${escapeHtml(labels.previous)}</div>
      <div class="v">${escapeHtml(report.previous.date)}</div>
      <div class="sub">${escapeHtml(fmtBytes(report.totalOld))}</div>
    </div>
    <div class="card">
      <div class="k">${escapeHtml(labels.current)}</div>
      <div class="v">${escapeHtml(report.current.date)}</div>
      <div class="sub">${escapeHtml(fmtBytes(report.totalNew))}</div>
    </div>
    <div class="card">
      <div class="k">${escapeHtml(labels.change)}</div>
      <div class="v" style="color:${totalDiff > 0 ? "#d48806" : totalDiff < 0 ? "#389e0d" : "inherit"}">${escapeHtml(signed(totalDiff))}</div>
      <div class="sub">${escapeHtml(labels.totalBefore)} → ${escapeHtml(labels.totalAfter)}</div>
    </div>
  </div>
  ${
    report.entries.length === 0
      ? `<div class="empty">${escapeHtml(labels.empty)}</div>`
      : `<table>
    <thead><tr><th>${escapeHtml(labels.path)}</th><th>${escapeHtml(labels.level)}</th><th style="text-align:right">${escapeHtml(labels.diff)}</th><th style="text-align:right">${escapeHtml(labels.previous)}</th><th style="text-align:right">${escapeHtml(labels.current)}</th></tr></thead>
    <tbody>
${rows}
    </tbody>
  </table>`
  }
  <footer>Desk Pet · disk growth report</footer>
</main>
</body>
</html>
`;
}
