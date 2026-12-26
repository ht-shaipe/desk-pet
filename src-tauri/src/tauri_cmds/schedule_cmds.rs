use deskpet_store::{DueScheduleReminder, ScheduleEntry, ScheduleSubtask};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::state::AppState;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 校验前端传入的日期键（YYYY-MM-DD），非法值直接丢弃。
fn is_valid_date_key(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}

#[tauri::command]
pub fn schedule_list(
    app: AppHandle,
    range_start: Option<i64>,
    range_end: Option<i64>,
) -> Vec<ScheduleEntry> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_schedule_entries(range_start, range_end)
        .inspect_err(|e| eprintln!("[schedule] list failed: {e}"))
        .unwrap_or_default()
}

#[tauri::command]
pub fn schedule_upsert(app: AppHandle, mut item: ScheduleEntry) -> Result<ScheduleEntry, String> {
    if item.id.trim().is_empty() {
        item.id = format!("sch-{}", uuid::Uuid::new_v4());
    }
    let now = now_ms();
    if item.created_at == 0 {
        item.created_at = now;
    }
    item.updated_at = now;
    if item.title.trim().is_empty() {
        item.title = "Untitled".to_string();
    }
    // 结束时间不早于开始时间（前端也校验，这里兜底）
    if let Some(end) = item.end_at
        && end < item.start_at
    {
        item.end_at = Some(item.start_at);
    }
    // 状态白名单
    match item.status.as_str() {
        "todo" | "done" | "cancelled" => {}
        _ => item.status = "todo".into(),
    }
    // 开始提醒与结束提醒状态由前端按对应时间变更时清空；这里不强行重置，避免编辑备注时重复提醒。
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .upsert_schedule_entry(&item)
        .map_err(|e| e.to_string())?;
    Ok(item)
}

#[tauri::command]
pub fn schedule_delete(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_schedule_entry(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn schedule_mark_status(app: AppHandle, id: String, status: String) -> Result<(), String> {
    match status.as_str() {
        "todo" | "done" | "cancelled" => {}
        _ => return Err("invalid status".into()),
    }
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .mark_schedule_status(&id, &status, now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn schedule_due(app: AppHandle) -> Vec<DueScheduleReminder> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_due_schedule_reminders(now_ms())
        .inspect_err(|e| eprintln!("[schedule] due failed: {e}"))
        .unwrap_or_default()
}

#[tauri::command]
pub fn schedule_mark_reminded(
    app: AppHandle,
    id: String,
    reminder_kind: String,
) -> Result<(), String> {
    if !matches!(reminder_kind.as_str(), "start" | "end") {
        return Err("invalid reminder kind".into());
    }
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .mark_schedule_reminded(&id, &reminder_kind, now_ms())
        .map_err(|e| e.to_string())
}

/// 打开（或聚焦）日程独立窗口，返回是否为新创建。
/// 传 `date`（YYYY-MM-DD）时：新建窗口走 URL 参数定位；窗口已存在则发
/// `schedule://select-date` 事件让前端跳到该日。
#[tauri::command]
pub async fn schedule_open(app: AppHandle, date: Option<String>) -> Result<bool, String> {
    let date = date.filter(|d| is_valid_date_key(d));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        let exists = app_for_window.get_webview_window("schedule").is_some();
        let created = if exists {
            false
        } else {
            let url = match &date {
                Some(d) => format!("index.html?view=schedule&date={d}"),
                None => "index.html?view=schedule".to_string(),
            };
            WebviewWindowBuilder::new(&app_for_window, "schedule", WebviewUrl::App(url.into()))
                .title("日程")
                .inner_size(760.0, 780.0)
                .min_inner_size(640.0, 600.0)
                .resizable(true)
                .decorations(false)
                .transparent(true)
                .shadow(true)
                .build()
                .is_ok()
        };
        if let Some(window) = app_for_window.get_webview_window("schedule") {
            if let Some(d) = date {
                let _ = window.emit("schedule://select-date", d);
            }
            #[cfg(target_os = "macos")]
            if let Ok(ns_window) = window.ns_window() {
                unsafe {
                    deskpet_os::window::round_window(ns_window, 12.0);
                }
            }
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        let _ = tx.send(created);
    })
    .map_err(|err| err.to_string())?;
    rx.await.map_err(|err| err.to_string())
}

/* ---------- 日程子任务（kanri 式 Card.tasks） ---------- */

#[tauri::command]
pub fn schedule_list_subtasks(app: AppHandle, schedule_id: String) -> Vec<ScheduleSubtask> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_schedule_subtasks(&schedule_id)
        .inspect_err(|e| eprintln!("[schedule] list_subtasks failed: {e}"))
        .unwrap_or_default()
}

#[tauri::command]
pub fn schedule_list_all_subtasks(app: AppHandle) -> Vec<ScheduleSubtask> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_all_schedule_subtasks()
        .inspect_err(|e| eprintln!("[schedule] list_all_subtasks failed: {e}"))
        .unwrap_or_default()
}

#[tauri::command]
pub fn schedule_add_subtask(
    app: AppHandle,
    schedule_id: String,
    name: String,
) -> Result<ScheduleSubtask, String> {
    if name.trim().is_empty() {
        return Err("请输入子任务名称".into());
    }
    let now = now_ms();
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .add_schedule_subtask(&schedule_id, name.trim(), now)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn schedule_update_subtask(
    app: AppHandle,
    id: String,
    name: Option<String>,
    done: Option<bool>,
) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .update_schedule_subtask(&id, name.as_deref(), done)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn schedule_delete_subtask(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_schedule_subtask(&id)
        .map_err(|e| e.to_string())
}
