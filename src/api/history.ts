import { invoke } from "@tauri-apps/api/core";
import type { AppMemory } from "@/api/statusPop";

/** 历史时间范围 */
export type HistoryRange = "1h" | "6h" | "24h" | "7d" | "30d";

/** 一次历史采样点（camelCase，与 deskpet_store::metrics::MetricPoint 对齐） */
export interface HistoryPoint {
  tsMs: number;
  cpu: number;
  memUsed: number;
  memTotal: number;
  netUp: number;
  netDown: number;
  cpuTempC: number | null;
}

/** 历史查询结果：降采样后的点列 */
export interface HistoryQueryResult {
  points: HistoryPoint[];
}

/** 查询历史采样点（范围窗口 = [now - range, now]，超 300 点时后端已桶聚合） */
export const historyQuery = (range: HistoryRange) =>
  invoke<HistoryQueryResult>("history_query", { range });

/** 某时刻的 Top 应用内存快照（后端取该时刻附近最近一条采样） */
export const historyAppsAt = (tsMs: number) =>
  invoke<AppMemory[]>("history_apps_at", { tsMs });
