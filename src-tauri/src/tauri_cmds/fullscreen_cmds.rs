//! 全屏自动隐藏桌宠：检测到其他 App 的全屏窗口铺满主屏时隐藏主窗口，退出全屏后恢复。
//! 默认关闭（设置项 hide_on_fullscreen），避免误判让桌宠消失。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};

/// 是否启用（由设置初始化 + 前端切换时更新）。
pub static HIDE_ON_FULLSCREEN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn set_fullscreen_hide(enabled: bool) {
    HIDE_ON_FULLSCREEN.store(enabled, Ordering::Relaxed);
}

/// 启动全屏检测线程（每 2 秒采样一次）。
pub fn start_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut hidden_by_us = false;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let enabled = HIDE_ON_FULLSCREEN.load(Ordering::Relaxed);
            #[cfg(target_os = "macos")]
            let full = enabled && deskpet_os::window::frontmost_fullscreen();
            #[cfg(not(target_os = "macos"))]
            let full = false;

            if full && !hidden_by_us {
                hidden_by_us = true;
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(w) = a.get_webview_window("main") {
                        let _ = w.hide();
                    }
                });
            } else if !full && hidden_by_us {
                hidden_by_us = false;
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(w) = a.get_webview_window("main") {
                        let _ = w.show();
                    }
                });
            }
        }
    });
}
