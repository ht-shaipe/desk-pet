use deskpet_store::settings::AppSettings;
use std::path::PathBuf;
use tauri::AppHandle;

use crate::paths::data_dir;

#[tauri::command]
pub fn get_settings(app: AppHandle) -> AppSettings {
    let dir = data_dir(&app).unwrap_or_default();
    deskpet_store::settings::load(&dir)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: AppSettings) -> Result<(), String> {
    let dir = data_dir(&app)?;
    // device_id 由 Rust 侧 channel_start 生成并持久化；前端设置快照可能载于生成之前
    // （device_id 为 null），整存快照时保留磁盘已有值，避免设备指纹被清掉后
    // 下次启动重新生成、服务端把同一台设备当成新设备（补发任务错位）。
    let mut settings = settings;
    let disk = deskpet_store::settings::load(&dir);
    if settings.device_id.is_none() {
        settings.device_id = disk.device_id;
    }
    // embed / mcp_server_enabled / ai_messages 由后端专有命令管理
    // （embed_set_config / mcp_server_set_enabled / 启动迁移），前端 config store
    // 的整存快照不携带这三个字段（serde default → None/空）。若不保留磁盘值，
    // 任意一次前端设置变更（拖动桌宠、切主题等触发 persist）都会把已配置的
    // 语义搜索与 MCP 开关静默抹掉——曾导致本地模型已下载、3 万条向量已建库，
    // 搜索却报「语义搜索未启用」。
    if settings.embed.is_none() {
        settings.embed = disk.embed;
    }
    if settings.mcp_server_enabled.is_none() {
        settings.mcp_server_enabled = disk.mcp_server_enabled;
    }
    if settings.ai_messages.is_empty() {
        settings.ai_messages = disk.ai_messages;
    }
    deskpet_store::settings::save(&dir, &settings).map_err(|e| e.to_string())
}

/// 更换精灵头像：把用户选择的图片拷贝到 app data，返回新文件路径。
#[tauri::command]
pub fn set_pet_avatar(app: AppHandle, src: String) -> Result<String, String> {
    let dir = data_dir(&app)?;
    let dst = deskpet_store::avatar::set(&dir, &PathBuf::from(&src)).map_err(|e| e.to_string())?;
    Ok(dst.to_string_lossy().to_string())
}

/// 恢复默认头像：删除 app data 中的自定义头像文件。
#[tauri::command]
pub fn reset_pet_avatar(app: AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    deskpet_store::avatar::reset(&dir).map_err(|e| e.to_string())
}
