import { invoke } from "@tauri-apps/api/core";
import type { CleanupRemovalMode, CleanupStream, DiskAnalysisStream, RemovalPlan } from "@/types";

/**
 * 启动通用磁盘分析（目录总大小 / 大文件 / 过期文件），返回 SSE 地址。
 *
 * - minLargeMb：大文件阈值（MiB），默认 100；
 * - oldDays：过期文件天数，默认 90（0 = 不收集）；
 * - maxDepth：最大递归深度，默认 30。
 */
export const startDiskAnalysis = (params: {
  root: string;
  minLargeMb?: number;
  oldDays?: number;
  maxDepth?: number;
}) => invoke<DiskAnalysisStream>("disk_analysis_start", params);

/** 取消分析任务（幂等；任务已结束时后端返回错误）。 */
export const cancelDiskAnalysis = (jobId: string) =>
  invoke<void>("disk_analysis_cancel", { jobId });

/**
 * 计算删除计划（复核清单）：targets / covered / blocked / reclaim。
 * 只接受本分析任务结果中的条目；未通过安全守卫的项会出现在 blocked。
 */
export const planDiskAnalysis = (jobId: string, paths: string[]) =>
  invoke<RemovalPlan>("disk_analysis_plan", { jobId, paths });

/**
 * 按分析结果执行删除（trash / permanent），返回清理 SSE 地址
 * （事件类型复用删除阶段：deleting / deleted / deleteDone / cancelled / failed）。
 */
export const deleteDiskAnalysis = (
  jobId: string,
  paths: string[],
  mode: CleanupRemovalMode
) => invoke<CleanupStream>("disk_analysis_delete", { jobId, paths, mode });
