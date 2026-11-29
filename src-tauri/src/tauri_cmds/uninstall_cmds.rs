//! 废纸篓监控与应用卸载残留清理。
//!
//! 启动时轮询 `~/.Trash`（启动时已存在的 .app 为基线，不提示）；
//! 发现新移入的 .app → 弹出「卸载残留」提示窗列出关联数据 →
//! 用户确认后逐项移入废纸篓。应用被移出废纸篓（恢复/清倒）时自动关闭提示。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use deskpet_disk::uninstall::{clean_traces, scan_app_traces, AppTraces};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// 卸载提示窗 label。
pub const UNINSTALL_LABEL: &str = "uninstall";

/// 提示窗逻辑尺寸。
const UNINSTALL_WIDTH: f64 = 348.0;
const UNINSTALL_HEIGHT: f64 = 430.0;

/// 废纸篓轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// 当前正在提示的应用（废纸篓内路径）；应用被移出时据此关闭提示。
static SHOWN_BUNDLE: Mutex<Option<String>> = Mutex::new(None);

/// 弹窗载荷（bundle_path 供前端复查/清除）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPayload {
    pub name: String,
    pub bundle_path: String,
    pub bundle_id: String,
    pub traces: Vec<deskpet_disk::uninstall::AppTrace>,
    pub total_size: u64,
}

/// 启动废纸篓轮询（应用 setup 阶段调用，后台线程）。
pub fn start_trash_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        // 基线：启动时已在废纸篓里的应用不提示
        let mut seen = list_app_bundles();
        loop {
            std::thread::sleep(POLL_INTERVAL);
            let current = list_app_bundles();
            for path in &current {
                if !seen.contains(path) {
                    if let Err(err) = prompt_uninstall(app.clone(), Path::new(path)) {
                        eprintln!("[uninstall] 提示失败: {err}");
                    }
                }
            }
            // 正在提示的应用被移出废纸篓（恢复/清倒废纸篓）→ 关闭提示窗
            let shown = SHOWN_BUNDLE.lock().unwrap().clone();
            if let Some(shown) = shown {
                if !current.contains(&shown) {
                    *SHOWN_BUNDLE.lock().unwrap() = None;
                    let _ = app.emit_to(UNINSTALL_LABEL, "uninstall://dismissed", ());
                    if let Some(window) = app.get_webview_window(UNINSTALL_LABEL) {
                        let _ = window.close();
                    }
                }
            }
            seen = current;
        }
    });
}

/// 列出废纸篓里所有 `.app` 包路径（字符串集合，便于比对）。
fn list_app_bundles() -> HashSet<String> {
    let Some(trash) = trash_dir() else {
        return HashSet::new();
    };
    let Ok(entries) = std::fs::read_dir(&trash) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "app"))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path().to_string_lossy().into_owned())
        .collect()
}

/// 废纸篓目录（HOME/.Trash；读不到 HOME 返回 None）。
fn trash_dir() -> Option<PathBuf> {
    std::env::var("HOME")
        .ok()
        .map(|home| PathBuf::from(home).join(".Trash"))
}

/// 为一个废纸篓内的 .app 弹出提示窗：创建/复用窗口并发送扫描结果。
fn prompt_uninstall(app: AppHandle, bundle: &Path) -> Result<(), String> {
    let traces = scan_app_traces(bundle).ok_or("不是 .app 包或缺少 Info.plist")?;
    let name = bundle
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let payload = UninstallPayload {
        name,
        bundle_path: bundle.to_string_lossy().into_owned(),
        bundle_id: traces.bundle_id.clone(),
        traces: traces.traces.clone(),
        total_size: traces.total_size,
    };
    ensure_uninstall_window(&app)?;
    *SHOWN_BUNDLE.lock().unwrap() = Some(bundle.to_string_lossy().into_owned());
    app.emit_to(UNINSTALL_LABEL, "uninstall://app", &payload)
        .map_err(|err| err.to_string())
}

/// 确保提示窗存在（透明圆角小窗，右上角不抢焦点）。
fn ensure_uninstall_window(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(UNINSTALL_LABEL).is_some() {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        let created = (|| -> Result<(), String> {
            let window = WebviewWindowBuilder::new(
                &app_for_window,
                UNINSTALL_LABEL,
                WebviewUrl::App("index.html?view=uninstall".into()),
            )
            .title("卸载残留")
            .inner_size(UNINSTALL_WIDTH, UNINSTALL_HEIGHT)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .build()
            .map_err(|err| err.to_string())?;
            if let Ok(Some(monitor)) = window.primary_monitor() {
                let scale = monitor.scale_factor();
                let screen_w = f64::from(monitor.size().width) / scale;
                let x = (screen_w - UNINSTALL_WIDTH - 16.0).max(8.0);
                let _ = window.set_position(tauri::LogicalPosition::new(x, 44.0));
            }
            #[cfg(target_os = "macos")]
            if let Ok(ns_window) = window.ns_window() {
                unsafe {
                    deskpet_os::window::round_window(ns_window, 18.0);
                }
            }
            let _ = window.show();
            Ok(())
        })();
        let _ = tx.send(created);
    })
    .map_err(|err| err.to_string())?;
    rx.recv().map_err(|err| err.to_string())?
}

/// 重新扫描一个 .app 包的关联残留（前端打开/刷新时用）。
#[tauri::command]
pub async fn uninstall_rescan(bundle_path: String) -> Result<AppTraces, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scan_app_traces(Path::new(&bundle_path)).ok_or_else(|| "无法读取应用信息".to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 取当前正在提示的内容（前端挂载后拉取一次）。
/// 兜底竞态：提示窗创建早于前端监听注册，`uninstall://app` 事件可能丢，
/// 前端 mount 后用本命令补偿；无进行中的提示返回 None。
#[tauri::command]
pub async fn uninstall_current() -> Result<Option<UninstallPayload>, String> {
    let Some(bundle) = SHOWN_BUNDLE.lock().unwrap().clone() else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || {
        // 应用可能刚被恢复出废纸篓：扫描失败按无提示处理
        let Some(traces) = scan_app_traces(Path::new(&bundle)) else {
            return Ok(None);
        };
        let name = Path::new(&bundle)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Some(UninstallPayload {
            name,
            bundle_path: bundle,
            bundle_id: traces.bundle_id,
            traces: traces.traces,
            total_size: traces.total_size,
        }))
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 彻底清除：把选中的残留路径移入废纸篓。
/// 返回 (清除条数, 释放字节)；护栏在 disk crate（只接受最新扫描结果内的路径）。
#[tauri::command]
pub async fn uninstall_clean(
    app: AppHandle,
    bundle_path: String,
    paths: Vec<String>,
) -> Result<UninstallCleanOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let home = std::env::var("HOME").map_err(|_| "无法定位用户目录".to_string())?;
        let outcome =
            clean_traces(Path::new(&home), Path::new(&bundle_path), &paths).map_err(|e| e)?;
        let _ = app.emit_to(
            "main",
            "uninstall://cleaned",
            serde_json::json!({ "removed": outcome.0, "freed": outcome.1 }),
        );
        Ok(UninstallCleanOutcome {
            removed: outcome.0,
            freed: outcome.1,
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 清理结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallCleanOutcome {
    pub removed: usize,
    pub freed: u64,
}

/// 关闭卸载提示窗（前端完成/取消时调用）。
#[tauri::command]
pub fn uninstall_close(app: AppHandle) -> Result<(), String> {
    *SHOWN_BUNDLE.lock().unwrap() = None;
    if let Some(window) = app.get_webview_window(UNINSTALL_LABEL) {
        let _ = window.close();
    }
    Ok(())
}
