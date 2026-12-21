//! 废纸篓监控与应用卸载残留清理。
//!
//! 启动时轮询 `~/.Trash`（启动时已存在的 .app 为基线，不提示）；
//! 发现新移入的 .app → 弹出「卸载残留」提示窗列出关联数据 →
//! 用户确认后逐项移入废纸篓。应用被移出废纸篓（恢复/清倒）时自动关闭提示。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use deskpet_disk::uninstall::{AppTraces, clean_traces, scan_app_traces};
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
///
/// 已提示过的应用持久化到数据目录的 `uninstall_handled.json`：
/// - 首次运行以当前废纸篓内容为基线，不为历史残留弹窗；
/// - 之后即使 Desk Pet 没运行期间删除了应用，下次启动也会补提示；
/// - 应用离开废纸篓（恢复 / 清倒）后移除记录，再次删除会重新提示。
pub fn start_trash_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let handled_file = crate::paths::data_dir(&app)
            .ok()
            .map(|dir| dir.join("uninstall_handled.json"));
        // None = 还没有可用的基线（首次运行或废纸篓不可读）
        let mut handled = handled_file.as_deref().and_then(load_handled);
        let mut warned = false;
        loop {
            let (current, readable) = list_app_bundles();
            if !readable {
                // 废纸篓受系统隐私保护：没有完全磁盘访问权限时静默什么都看不到，必须提示一次
                if !warned {
                    warned = true;
                    eprintln!("[uninstall] 无法读取废纸篓（可能缺少完全磁盘访问权限）");
                    let _ = app.emit_to("main", "uninstall://trash-unavailable", ());
                }
            } else if handled.is_none() {
                // 首次可读：现有废纸篓内容作为基线，只记录不弹窗
                if let Some(file) = &handled_file {
                    save_handled(file, &current);
                }
                handled = Some(current.clone());
            } else {
                let handled = handled.as_mut().unwrap();
                let (new_apps, changed) = sync_handled(handled, &current);
                if changed && let Some(file) = &handled_file {
                    save_handled(file, handled);
                }
                for path in new_apps {
                    if let Err(err) = prompt_uninstall(app.clone(), Path::new(&path)) {
                        eprintln!("[uninstall] 提示失败: {err}");
                    }
                }
            }
            // 正在提示的应用被移出废纸篓（恢复/清倒废纸篓）→ 关闭提示窗；
            // 废纸篓不可读时不能据此判断，避免误关。
            let shown = SHOWN_BUNDLE.lock().unwrap().clone();
            if readable
                && let Some(shown) = shown
                && !current.contains(&shown)
            {
                *SHOWN_BUNDLE.lock().unwrap() = None;
                let _ = app.emit_to(UNINSTALL_LABEL, "uninstall://dismissed", ());
                if let Some(window) = app.get_webview_window(UNINSTALL_LABEL) {
                    let _ = window.close();
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    });
}

/// 同步已提示集合与当前废纸篓内容：返回需要新提示的应用（已排序）。
/// 新出现的加入集合；已离开废纸篓的移除。第二项表示集合是否变化。
fn sync_handled(handled: &mut HashSet<String>, current: &HashSet<String>) -> (Vec<String>, bool) {
    let mut new_apps: Vec<String> = current.difference(handled).cloned().collect();
    new_apps.sort();
    handled.extend(new_apps.iter().cloned());
    let before = handled.len();
    handled.retain(|path| current.contains(path));
    let changed = !new_apps.is_empty() || handled.len() != before;
    (new_apps, changed)
}

/// 读取已提示记录（文件不存在或损坏按 None 处理，调用方回退到基线逻辑）。
fn load_handled(path: &Path) -> Option<HashSet<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Vec<String>>(&text)
        .ok()
        .map(|list| list.into_iter().collect())
}

/// 写入已提示记录（排序后写，失败静默：下一次轮询会重试）。
fn save_handled(path: &Path, handled: &HashSet<String>) {
    let mut list: Vec<&String> = handled.iter().collect();
    list.sort();
    if let Ok(text) = serde_json::to_string(&list) {
        let _ = std::fs::write(path, text);
    }
}

/// 列出所有废纸篓中的 `.app` 包路径；第二项表示用户废纸篓是否可读
/// （macOS 隐私保护下未授予完全磁盘访问权限时不可读）。
fn list_app_bundles() -> (HashSet<String>, bool) {
    let mut bundles = HashSet::new();
    let mut readable = false;
    if let Some(trash) = home_trash() {
        match std::fs::read_dir(&trash) {
            Ok(entries) => {
                readable = true;
                collect_bundles(entries, &mut bundles);
            }
            // 目录不存在只是没有内容
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => readable = true,
            Err(_) => {}
        }
    }
    for trash in volume_trashes() {
        if let Ok(entries) = std::fs::read_dir(&trash) {
            collect_bundles(entries, &mut bundles);
        }
    }
    (bundles, readable)
}

fn collect_bundles(entries: std::fs::ReadDir, bundles: &mut HashSet<String>) {
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "app")
            && !entry.file_name().to_string_lossy().starts_with('.')
        {
            bundles.insert(path.to_string_lossy().into_owned());
        }
    }
}

/// 用户自己的废纸篓。
fn home_trash() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".Trash"))
}

/// 各卷的废纸篓 `.Trashes/<uid>`（从外接盘 / 磁盘映像删除的应用落在这里）。
fn volume_trashes() -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Vec::new();
        };
        // 当前用户 uid 取自家目录所有者，避免引入额外调用
        let Some(uid) = std::fs::metadata(&home).ok().map(|meta| meta.uid()) else {
            return Vec::new();
        };
        let mut dirs = vec![PathBuf::from(format!("/.Trashes/{uid}"))];
        if let Ok(volumes) = std::fs::read_dir("/Volumes") {
            for volume in volumes.flatten() {
                dirs.push(volume.path().join(format!(".Trashes/{uid}")));
            }
        }
        dirs
    }
    #[cfg(not(unix))]
    {
        Vec::new()
    }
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
        let outcome = clean_traces(Path::new(&home), Path::new(&bundle_path), &paths)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn sync_handled_prompts_only_new_apps() {
        let mut handled = set(&["/t/A.app"]);
        let (new_apps, changed) = sync_handled(&mut handled, &set(&["/t/A.app", "/t/B.app"]));
        assert_eq!(new_apps, vec!["/t/B.app".to_string()]);
        assert!(changed);
        assert_eq!(handled, set(&["/t/A.app", "/t/B.app"]));
    }

    #[test]
    fn sync_handled_forgets_apps_leaving_trash() {
        let mut handled = set(&["/t/A.app", "/t/B.app"]);
        let (new_apps, changed) = sync_handled(&mut handled, &set(&["/t/B.app"]));
        assert!(new_apps.is_empty());
        assert!(changed);
        // A 被恢复/清倒：再次删除时应重新提示
        assert_eq!(handled, set(&["/t/B.app"]));
        let (new_apps, _) = sync_handled(&mut handled, &set(&["/t/A.app", "/t/B.app"]));
        assert_eq!(new_apps, vec!["/t/A.app".to_string()]);
    }

    #[test]
    fn sync_handled_unchanged_is_not_dirty() {
        let mut handled = set(&["/t/A.app"]);
        let (new_apps, changed) = sync_handled(&mut handled, &set(&["/t/A.app"]));
        assert!(new_apps.is_empty());
        assert!(!changed);
    }
}
