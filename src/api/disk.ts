import { invoke } from "@tauri-apps/api/core";
import type {
  AnalyzerInsight,
  CleanupRemovalMode,
  CleanupStream,
  DiskGrowthEntry,
  DiskGrowthReport,
  DiskLayout,
  DiskMarkInfo,
  DiskMetric,
  DiskSnapshotMeta,
  DiskSystemInfo,
  DiskTopFile,
  RemovalPlan,
} from "@/types";

/** 打开（或聚焦）磁盘分析窗口。 */
export const openDiskAnalyzer = () => invoke<boolean>("disk_analyzer_open");

/** 启动全树扫描（scanId 即返回的 jobId）。 */
export const scanDiskAnalyze = (root: string) =>
  invoke<CleanupStream>("disk_analyze_scan", { root });

/** 计算当前视图的 treemap tile。 */
export const layoutDiskAnalyze = (params: {
  scanId: string;
  path: string;
  width: number;
  height: number;
  maxDepth: number;
  metric: DiskMetric;
  filter?: string;
}) =>
  invoke<DiskLayout>("disk_analyze_layout", {
    scanId: params.scanId,
    path: params.path,
    width: params.width,
    height: params.height,
    maxDepth: params.maxDepth,
    metric: params.metric,
    filter: params.filter,
  });

/** 解析标记项在当前树中的大小（重扫后调用）。 */
export const marksDiskAnalyze = (scanId: string, paths: string[]) =>
  invoke<DiskMarkInfo[]>("disk_analyze_marks", { scanId, paths });

/** 计算标记的删除计划（复核清单）。 */
export const planDiskAnalyze = (scanId: string, paths: string[]) =>
  invoke<RemovalPlan>("disk_analyze_plan", { scanId, paths });

/** 删除标记项（trash/permanent），返回 SSE 进度地址。 */
export const deleteDiskAnalyze = (
  scanId: string,
  paths: string[],
  mode: CleanupRemovalMode
) => invoke<CleanupStream>("disk_analyze_delete", { scanId, paths, mode });

/** 分析侧栏"值得看看"：树上顶层可回收大目录。 */
export const insightsDiskAnalyze = (scanId: string) =>
  invoke<AnalyzerInsight[]>("disk_analyze_insights", { scanId });

/** 释放树缓存（窗口关闭时调用）。 */
export const closeDiskAnalyze = (scanId: string) =>
  invoke<void>("disk_analyze_close", { scanId });

/** 当前扫描结果里最大的单个文件（按大小降序，最多 200 个）。 */
export const topFilesDiskAnalyze = (scanId: string) =>
  invoke<DiskTopFile[]>("disk_analyze_top_files", { scanId });

/** 系统空间信息（只读）：本地 Time Machine 快照列表。 */
export const systemInfoDiskAnalyze = () => invoke<DiskSystemInfo>("disk_system_info");

/* ---------- 磁盘快照与空间变化 ---------- */

/** 列出已保存的磁盘快照（新→旧）。 */
export const listDiskSnapshots = () => invoke<DiskSnapshotMeta[]>("disk_snapshot_list");

/** 把当前扫描结果保存为快照（只保留最近 3 份）。 */
export const saveDiskSnapshot = (scanId: string) =>
  invoke<DiskSnapshotMeta>("disk_snapshot_save", { scanId });

/** 删除一份快照。 */
export const deleteDiskSnapshot = (file: string) =>
  invoke<void>("disk_snapshot_delete", { file });

/** 当前扫描结果与指定基线快照对比。 */
export const compareDiskGrowth = (scanId: string, baseline: string) =>
  invoke<DiskGrowthReport>("disk_growth_compare", { scanId, baseline });

/** 某个目录直接子文件的变化（分页下钻）。 */
export const fileDetailsDiskGrowth = (
  scanId: string,
  baseline: string,
  path: string,
  offset: number,
  limit: number
) =>
  invoke<DiskGrowthEntry[]>("disk_growth_file_details", {
    scanId,
    baseline,
    path,
    offset,
    limit,
  });

/** 导出空间变化 HTML 报告（系统保存对话框），返回保存路径，取消为 null。 */
export const exportDiskGrowthHtml = (content: string, defaultFileName: string) =>
  invoke<string | null>("disk_growth_export_html", { content, defaultFileName });

/** 某个目录直接子项的变化（分页下钻）。 */
export const detailsDiskGrowth = (
  scanId: string,
  baseline: string,
  path: string,
  offset: number,
  limit: number
) =>
  invoke<DiskGrowthEntry[]>("disk_growth_details", {
    scanId,
    baseline,
    path,
    offset,
    limit,
  });
