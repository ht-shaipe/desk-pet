//! 历史性能查询命令（工具箱「系统监控 → 历史」页）。

use std::time::{SystemTime, UNIX_EPOCH};

use deskpet_os::monitor::AppMemory;
use deskpet_store::metrics::HistoryQueryResult;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// 时间范围：`"1h" | "6h" | "24h" | "7d" | "30d"`。
fn range_to_ms(range: &str) -> Option<i64> {
    let (num, unit) = range.split_at(range.len().checked_sub(1)?);
    let num: i64 = num.parse().ok()?;
    match unit {
        "h" => Some(num * 3600 * 1000),
        "d" => Some(num * 24 * 3600 * 1000),
        _ => None,
    }
}

/// 当前 Unix 时间戳（毫秒）。
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 历史采样点查询（范围窗口 = [now - range, now]，超 300 点后端已桶聚合降采样）。
#[tauri::command]
pub async fn history_query(app: AppHandle, range: String) -> Result<HistoryQueryResult, String> {
    let range_ms = range_to_ms(&range).ok_or("不支持的时间范围")?;
    let now = now_ms();
    // SQLite 查询是阻塞调用，丢到阻塞线程池执行
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state
            .store
            .lock()
            .map_err(|_| "存储状态锁异常".to_string())?;
        store
            .query_metric_range(now - range_ms, now)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 某时刻的 Top 应用内存快照（取 ts_ms 附近最近一条采样）。
#[tauri::command]
pub async fn history_apps_at(app: AppHandle, ts_ms: i64) -> Result<Vec<AppMemory>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state
            .store
            .lock()
            .map_err(|_| "存储状态锁异常".to_string())?;
        let snaps = store
            .top_metric_apps_at(ts_ms)
            .map_err(|err| err.to_string())?;
        // 历史快照只存 name/memory，bundle 无从恢复，恒为 None
        Ok(snaps
            .into_iter()
            .map(|s| AppMemory {
                name: s.name,
                memory: s.memory,
                bundle: None,
            })
            .collect())
    })
    .await
    .map_err(|err| err.to_string())?
}
