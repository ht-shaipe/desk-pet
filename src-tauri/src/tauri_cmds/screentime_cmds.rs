//! 屏幕使用时间：每 30 秒采样一次前台应用名并入库，保留 14 天；
//! 聚合（按本地日期分天）在前端完成，避免后端依赖时区库。

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

const SAMPLE_SECS: u64 = 30;
const KEEP_DAYS: i64 = 14;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenSample {
    pub app: String,
    /// Unix 秒
    pub at: i64,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 取 since_ms 之后的采样（前端按本地日期聚合）。
#[tauri::command]
pub fn screen_time_samples(app: AppHandle, since_ms: i64) -> Vec<ScreenSample> {
    let since = (since_ms / 1000).max(0);
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_screen_time_samples(since)
        .unwrap_or_default()
        .into_iter()
        .map(|(app, at)| ScreenSample { app, at })
        .collect()
}

#[tauri::command]
pub fn screen_time_clear(app: AppHandle) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .clear_screen_time()
        .map_err(|e| e.to_string())
}

/// 启动前台应用采样线程。
pub fn start_sampler(app: AppHandle) {
    std::thread::spawn(move || {
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(SAMPLE_SECS));
            if let Some(name) = deskpet_os::screentime::frontmost_app()
                && !matches!(name.as_str(), "loginwindow" | "ScreenSaverEngine" | "Dock")
            {
                let state = app.state::<AppState>();
                let store = state.store.lock().unwrap();
                let _ = store.add_screen_time_sample(&name, now_secs());
            }
            tick += 1;
            // 每小时清理一次 14 天前的采样
            if tick.is_multiple_of(120) {
                let state = app.state::<AppState>();
                let store = state.store.lock().unwrap();
                let _ = store.prune_screen_time(now_secs() - KEEP_DAYS * 86_400);
            }
        }
    });
}
