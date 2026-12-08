use deskpet_store::ChatEntry;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

#[tauri::command]
pub fn get_chat_messages(app: AppHandle) -> Vec<ChatEntry> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .list_chat_messages()
        .unwrap_or_default()
}

#[tauri::command]
pub fn add_chat_message(
    app: AppHandle,
    role: String,
    content: String,
    tool_calls: Option<String>,
    tool_call_id: Option<String>,
) -> Result<ChatEntry, String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .add_chat_message(
            &role,
            &content,
            tool_calls.as_deref(),
            tool_call_id.as_deref(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_chat_message(app: AppHandle, id: i64) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_chat_message(id)
        .map_err(|e| e.to_string())
}

/// 删除指定 id 及其之后的全部消息（含该条），用于用户消息「重新执行」。
#[tauri::command]
pub fn delete_chat_messages_from(app: AppHandle, id: i64) -> Result<usize, String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .delete_chat_messages_from(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn clear_chat_messages(app: AppHandle) -> Result<(), String> {
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .clear_chat_messages()
        .map_err(|e| e.to_string())
}
