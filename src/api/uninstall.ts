import { invoke } from "@tauri-apps/api/core";

/** 单条卸载残留数据。 */
export interface AppTrace {
  path: string;
  size: number;
  /** 残留类别（preferences/caches/support/containers/...） */
  kind: string;
}

/** 一个应用的全部关联残留。 */
export interface AppTraces {
  bundleId: string;
  name: string;
  traces: AppTrace[];
  totalSize: number;
}

/** 卸载提示窗载荷（Rust UninstallPayload）。 */
export interface UninstallPayload {
  name: string;
  bundlePath: string;
  bundleId: string;
  traces: AppTrace[];
  totalSize: number;
}

/** 重新扫描一个 .app 包（废纸篓内路径）的关联残留。 */
export const uninstallRescan = (bundlePath: string) =>
  invoke<AppTraces>("uninstall_rescan", { bundlePath });

/** 取当前正在提示的内容（窗口挂载后拉取一次，兜底事件时序竞态）。 */
export const uninstallCurrent = () =>
  invoke<UninstallPayload | null>("uninstall_current");

/** 彻底清除：把选中残留路径移入废纸篓，返回 (清除条数, 释放字节)。 */
export const uninstallClean = (bundlePath: string, paths: string[]) =>
  invoke<{ removed: number; freed: number }>("uninstall_clean", {
    bundlePath,
    paths,
  });

/** 关闭卸载提示窗。 */
export const uninstallClose = () => invoke<void>("uninstall_close");
