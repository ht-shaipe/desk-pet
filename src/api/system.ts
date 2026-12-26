import { invoke } from "@tauri-apps/api/core";

export const quickAction = (action: string) => invoke<void>("quick_action", { action });
export const getPlatform = () => invoke<string>("get_platform");

/** 系统是否处于低电量模式（macOS Low Power Mode）；桌宠据此暂停装饰性动画。 */
export const isLowPowerMode = () => invoke<boolean>("is_low_power_mode");

/** 当前网络是否计量（热点/网络共享）；null = 未知，按不计量处理。 */
export const networkIsExpensive = () => invoke<boolean | null>("network_is_expensive");

/** CI 窗口截图模式（window-shots workflow）的输出目录；null = 非该模式。 */
export const ciShotsDir = () => invoke<string | null>("ci_shots_dir");

/** 系统开关状态项：dark（深浅模式）| mute（静音）| monitorbar（悬浮监控条）| keep-awake（保持唤醒）。 */
export type SystemStateName = "dark" | "mute" | "monitorbar" | "keep-awake";

/** 查询系统开关状态。 */
export const systemStateGet = (name: SystemStateName) =>
  invoke<boolean>("system_state_get", { name });

/** 设置系统开关状态（set 语义），返回设置后的状态。 */
export const systemStateSet = (name: SystemStateName, on: boolean) =>
  invoke<boolean>("system_state_set", { name, on });

/** 唤起主窗口并深链到指定视图 / 工具箱工具（tab 仅 settings 视图生效：设置页初始 tab）。 */
export const mainOpen = (view?: string, tool?: string, tab?: string) =>
  invoke<void>("main_open", { view: view ?? null, tool: tool ?? null, tab: tab ?? null });

/** 退出整个应用（清理后台资源后走 Tauri 退出流程）。 */
export const appExit = () => invoke<void>("app_exit");

/** 呼出 / 隐藏全局快捷搜索窗（设置页测试等入口用，快捷键由 Rust 侧直接分发）。 */
export const quicksearchToggle = () => invoke<void>("quicksearch_toggle");
/** 全屏自动隐藏桌宠：切换后台检测线程的启用状态（设置持久化走 saveSettings）。 */
export const setFullscreenHide = (enabled: boolean) =>
  invoke<void>("set_fullscreen_hide", { enabled });

/** 设置是否在 Dock 中显示（仅 macOS）。 */
export const setShowDock = (visible: boolean) =>
  invoke<void>("set_show_dock", { visible });
/** 写一行调试日志到 app data 的 debug.log（返回日志文件路径）。 */
export const debugLog = (scope: string, message: string) =>
  invoke<string>("debug_log", { scope, message });
