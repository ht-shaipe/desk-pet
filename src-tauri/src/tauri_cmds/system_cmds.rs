use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};

use crate::paths::data_dir;
use crate::state::{AppState, KeepAwakeGuard};

/// debug.log 大小上限：超过后保留尾部一半，防止无限增长。
const DEBUG_LOG_MAX_BYTES: usize = 512 * 1024;

/// UTC 时间戳（YYYY-MM-DDTHH:MM:SSZ），debug.log 行前缀用。
fn log_time() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = (secs / 86400, secs % 86400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z",
        h = rem / 3600,
        m = rem % 3600 / 60,
        s = rem % 60
    )
}

#[tauri::command]
pub fn get_platform() -> String {
    std::env::consts::OS.to_string()
}

/// 系统是否处于低电量模式（macOS Low Power Mode）；桌宠据此暂停装饰性动画。
#[tauri::command]
pub fn is_low_power_mode() -> bool {
    deskpet_os::power::is_low_power_mode()
}

/// 当前网络是否计量（热点/网络共享）：更新下载前的流量守卫。
/// `null` = 未知（未探测到/非 macOS），前端按不计量处理。
#[tauri::command]
pub fn network_is_expensive() -> Option<bool> {
    deskpet_os::network::is_network_expensive()
}

/// CI 窗口截图模式（window-shots workflow）：读取 DESKPET_CI_SHOTS 环境变量。
/// 返回截图输出目录；非 CI 场景返回 null，前端据此跳过演示开窗逻辑。
#[tauri::command]
pub fn ci_shots_dir() -> Option<String> {
    std::env::var("DESKPET_CI_SHOTS")
        .ok()
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty())
}

/// 前端调试日志：追加一行带时间戳的文本到 app data 的 debug.log，返回日志文件路径。
#[tauri::command]
pub fn debug_log(app: AppHandle, scope: String, message: String) -> Result<String, String> {
    let dir = data_dir(&app)?;
    let path: PathBuf = dir.join("debug.log");
    let bytes = std::fs::read(&path).unwrap_or_default();
    if bytes.len() > DEBUG_LOG_MAX_BYTES {
        let start = bytes.len() - DEBUG_LOG_MAX_BYTES / 2;
        let start = bytes[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|i| start + i + 1)
            .unwrap_or(start);
        std::fs::write(&path, &bytes[start..]).map_err(|e| e.to_string())?;
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    writeln!(f, "[{}] [{}] {}", log_time(), scope, message).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn quick_action(action: String) -> Result<(), String> {
    deskpet_os::actions::quick_action(&action).map_err(|e| e.to_string())
}

/// 查询系统开关状态：dark（深浅模式）| mute（静音）| monitorbar（悬浮监控条）| keep-awake（保持唤醒）。
#[tauri::command]
pub async fn system_state_get(app: AppHandle, name: String) -> Result<bool, String> {
    match name.as_str() {
        // defaults/osascript 查询有数十毫秒进程开销，丢到阻塞线程池
        #[cfg(target_os = "macos")]
        "dark" => tauri::async_runtime::spawn_blocking(deskpet_os::actions::appearance_is_dark)
            .await
            .map_err(|err| err.to_string()),
        #[cfg(target_os = "macos")]
        "mute" => tauri::async_runtime::spawn_blocking(deskpet_os::actions::is_muted)
            .await
            .map_err(|err| err.to_string()),
        "monitorbar" => Ok(app
            .get_webview_window(crate::tauri_cmds::monitor_cmds::MONITORBAR_LABEL)
            .is_some()),
        #[cfg(target_os = "macos")]
        "keep-awake" => Ok(app.state::<AppState>().keep_awake.lock().unwrap().is_some()),
        #[cfg(not(target_os = "macos"))]
        "dark" | "mute" | "keep-awake" => Err("仅 macOS 支持该状态项".to_string()),
        other => Err(format!("未知状态项: {other}")),
    }
}

/// 设置系统开关状态（set 语义而非切换），返回设置后的状态。
#[tauri::command]
pub async fn system_state_set(app: AppHandle, name: String, on: bool) -> Result<bool, String> {
    match name.as_str() {
        #[cfg(target_os = "macos")]
        "dark" => {
            deskpet_os::actions::set_dark_mode(on).map_err(|e| e.to_string())?;
            Ok(on)
        }
        #[cfg(target_os = "macos")]
        "mute" => {
            deskpet_os::actions::set_muted(on).map_err(|e| e.to_string())?;
            Ok(on)
        }
        "monitorbar" => {
            let exists = app
                .get_webview_window(crate::tauri_cmds::monitor_cmds::MONITORBAR_LABEL)
                .is_some();
            if on && !exists {
                crate::tauri_cmds::monitor_cmds::open_monitorbar(&app).await?;
            } else if !on && exists {
                crate::tauri_cmds::monitor_cmds::close_monitorbar(&app);
            }
            Ok(on)
        }
        #[cfg(target_os = "macos")]
        "keep-awake" => {
            let state = app.state::<AppState>();
            let mut guard = state.keep_awake.lock().unwrap();
            if on && guard.is_none() {
                let child = std::process::Command::new("caffeinate")
                    .arg("-i")
                    .spawn()
                    .map_err(|e| e.to_string())?;
                *guard = Some(KeepAwakeGuard(child));
            } else if !on && guard.is_some() {
                // Drop 时自动 kill 子进程
                *guard = None;
            }
            Ok(on)
        }
        #[cfg(not(target_os = "macos"))]
        "dark" | "mute" | "keep-awake" => Err("仅 macOS 支持该状态项".to_string()),
        other => Err(format!("未知状态项: {other}")),
    }
}

/// 唤起主窗口并深链到指定视图 / 工具箱工具（状态浮层跳转用）。
/// `view` 为前端 PanelView id；`tool` 优先于 view（映射到工具箱工具详情）；
/// `tab` 仅在 view=settings 时生效（设置页初始 tab，如 about）。
#[tauri::command]
pub fn main_open(
    app: AppHandle,
    view: Option<String>,
    tool: Option<String>,
    tab: Option<String>,
) -> Result<(), String> {
    crate::tray::show_main(&app);
    app.emit_to(
        "main",
        "app://open-view",
        serde_json::json!({ "view": view, "tool": tool, "tab": tab }),
    )
    .map_err(|e| e.to_string())
}

/// 退出整个应用：先显式清理保持唤醒子进程（退出路径不保证托底 Drop），
/// 再走 Tauri 退出流程（托盘/窗口随进程结束回收）。
#[tauri::command]
pub fn app_exit(app: AppHandle) -> Result<(), String> {
    if let Some(state) = app.try_state::<AppState>() {
        *state.keep_awake.lock().unwrap() = None;
    }
    app.exit(0);
    Ok(())
}

/// 激活策略切换后，macOS 可能把主窗口隐藏或重置层级，这里重新拉起。
#[cfg(target_os = "macos")]
fn ensure_main_visible(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.set_always_on_top(true);
        let _ = main.set_visible_on_all_workspaces(true);
    }
}

/// 设置是否在 Dock 中显示（仅 macOS，其它平台为空操作）。
#[tauri::command]
pub fn set_show_dock(app: AppHandle, visible: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app.set_dock_visibility(visible)
            .map_err(|e| e.to_string())?;
        ensure_main_visible(&app);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, visible);
    }
    Ok(())
}
