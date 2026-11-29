import { invoke } from "@tauri-apps/api/core";

/** 按应用聚合的内存占用（字节）。`bundle` 为 `.app` 包路径，用于提取图标。 */
export interface AppMemory {
  name: string;
  memory: number;
  bundle: string | null;
}

/** 内存占用最高的应用（同一 `.app` 的主进程与 Helper 已合并）。 */
export const appMemoryTop = (limit = 12) =>
  invoke<AppMemory[]>("app_memory_top", { limit });

/** 释放内存（macOS `purge`，需管理员授权）。返回 false 表示用户取消。 */
export const memoryRelease = () => invoke<boolean>("memory_release");

/** 结束指定 `.app` 包的全部进程（直接退出，不弹保存对话框）。 */
export const appTerminate = (bundle: string) =>
  invoke<boolean>("app_terminate", { bundle });

/** 关闭状态浮层（失焦 / Esc）。 */
export const statusPopoverClose = () => invoke<void>("status_popover_close");
