//! 文件暂存架：只记录文件路径（原文件不动），用于"先放这里，稍后拖到别处"。
//! 拖出/拖动复制依赖系统拖拽能力，暂由"打开/定位"替代；拖入由前端 Tauri 拖放事件写入。

use std::path::Path;

use deskpet_store::ShelfItem;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

fn filename_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

#[tauri::command]
pub fn shelf_list(app: AppHandle) -> Vec<ShelfItem> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_shelf()
        .unwrap_or_default()
}

#[tauri::command]
pub fn shelf_add(app: AppHandle, paths: Vec<String>) -> Result<Vec<ShelfItem>, String> {
    {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        for path in paths {
            let path = path.trim();
            if path.is_empty() {
                continue;
            }
            store
                .add_shelf_item(path, &filename_of(path))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(shelf_list(app))
}

#[tauri::command]
pub fn shelf_remove(app: AppHandle, id: i64) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .remove_shelf_item(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn shelf_clear(app: AppHandle) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .clear_shelf()
        .map_err(|e| e.to_string())
}

/// 用系统默认程序打开暂存文件。
#[tauri::command]
pub fn shelf_open(path: String) {
    deskpet_os::files::open_path(Path::new(&path));
}

/// 空格预览：macOS 用 Quick Look（qlmanage -p），其他平台回退系统默认打开。
#[tauri::command]
pub fn preview_path(path: String) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("qlmanage")
            .arg("-p")
            .arg(&path)
            .spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        deskpet_os::files::open_path(Path::new(&path));
    }
}

/// 把文件引用放到剪贴板（拖拽导出的实用替代）：Finder 里 ⌘V 即可粘贴/移动。
#[tauri::command]
pub fn copy_file_to_clipboard(path: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("set the clipboard to (POSIX file \"{escaped}\")");
        let out = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .output()
            .map_err(|e| format!("复制文件失败: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // 非 macOS 退化为复制路径文本
        deskpet_os::clipboard::copy_text(&path).map_err(|e| e.to_string())
    }
}
