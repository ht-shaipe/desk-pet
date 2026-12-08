//! 全局快捷键：面板显隐与快捷搜索呼出的注册、热更新（设置页可自定义）。
//! 当前生效的两个 accelerator 保存在进程内静态槽，快捷键事件按其分发。

use std::sync::Mutex;

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

/// 面板显隐默认快捷键。
pub const DEFAULT_PANEL_SHORTCUT: &str = "CmdOrCtrl+Shift+P";
/// 快捷搜索默认快捷键：macOS 用 Option+Space，Windows 的 Alt+Space 会撞系统窗口菜单。
pub const DEFAULT_SEARCH_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Alt+Space"
} else {
    "Alt+Z"
};

/// 当前生效的（面板, 搜索）快捷键；None 表示该项被禁用（空串配置）。
static ACTIVE: Mutex<(Option<Shortcut>, Option<Shortcut>)> = Mutex::new((None, None));

fn parse(accel: Option<&str>, fallback: &str) -> Result<Option<Shortcut>, String> {
    let s = accel.unwrap_or(fallback).trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<Shortcut>()
        .map(Some)
        .map_err(|_| format!("无法识别的快捷键: {s}"))
}

fn register_all(
    app: &AppHandle,
    panel: Option<Shortcut>,
    search: Option<Shortcut>,
) -> Result<(), String> {
    let gs = app.global_shortcut();
    gs.unregister_all().map_err(|e| e.to_string())?;
    let mut ok: Vec<Shortcut> = Vec::new();
    for sc in [panel, search].into_iter().flatten() {
        match gs.register(sc) {
            Ok(()) => ok.push(sc),
            Err(err) => {
                // 回滚：任一注册失败（如与其他应用冲突）则恢复已注册项，保证热更不丢原有键
                for done in ok {
                    let _ = gs.unregister(done);
                }
                return Err(format!("快捷键注册失败: {err}"));
            }
        }
    }
    *ACTIVE.lock().unwrap() = (panel, search);
    Ok(())
}

/// 应用启动与设置变更共用的注册入口；accel 为 None 时用默认值，空串表示禁用。
pub fn apply_shortcuts(
    app: &AppHandle,
    panel: Option<&str>,
    search: Option<&str>,
) -> Result<(), String> {
    let p = parse(panel, DEFAULT_PANEL_SHORTCUT)?;
    let s = parse(search, DEFAULT_SEARCH_SHORTCUT)?;
    register_all(app, p, s)
}

/// 全局快捷键事件分发：命中返回 true（lib.rs 的 with_handler 调用）。
pub fn handle_shortcut(app: &AppHandle, shortcut: &Shortcut) -> bool {
    let (panel, search) = ACTIVE.lock().map(|slot| *slot).unwrap_or((None, None));
    if panel == Some(*shortcut) {
        crate::tray::toggle_main(app);
        return true;
    }
    if search == Some(*shortcut) {
        super::quicksearch_cmds::toggle_quicksearch(app);
        return true;
    }
    false
}

/// 设置页热更新快捷键（持久化由前端 settings 保存流程负责，这里只改运行态）。
#[tauri::command]
pub fn set_shortcuts(
    app: AppHandle,
    panel: Option<String>,
    search: Option<String>,
) -> Result<(), String> {
    apply_shortcuts(&app, panel.as_deref(), search.as_deref())
}
