import { invoke } from "@tauri-apps/api/core";
import type { ScreenSample } from "@/types";

/** 取 sinceMs 之后的前台应用采样（前端按本地日期聚合）。 */
export const screenTimeSamples = (sinceMs: number) =>
  invoke<ScreenSample[]>("screen_time_samples", { sinceMs });

export const screenTimeClear = () => invoke<void>("screen_time_clear");
