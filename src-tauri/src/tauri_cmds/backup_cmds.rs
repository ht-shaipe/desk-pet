//! 统一备份/恢复：收藏(含笔记)、日程(含子任务)、设置打成一个 JSON 文件。
//! 恢复前先把当前数据库快照到 `before-restore/`，误恢复也能找回原数据。

use std::fs;
use std::path::Path;

use deskpet_store::settings::AppSettings;
use deskpet_store::{Favorite, ScheduleEntry, ScheduleSubtask};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::paths::data_dir;
use crate::state::AppState;

#[derive(Serialize, Deserialize)]
struct BackupBundle {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    favorites: Vec<Favorite>,
    #[serde(default)]
    schedules: Vec<ScheduleEntry>,
    #[serde(default)]
    subtasks: Vec<ScheduleSubtask>,
    #[serde(default)]
    settings: Option<AppSettings>,
}

/// 导出备份到指定文件。
#[tauri::command]
pub fn backup_export(app: AppHandle, path: String) -> Result<(), String> {
    let dir = data_dir(&app)?;
    let (favorites, schedules, subtasks) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let favorites = store.get_favorites().map_err(|e| e.to_string())?;
        let schedules = store
            .list_schedule_entries(None, None)
            .map_err(|e| e.to_string())?;
        let mut subtasks = Vec::new();
        for s in &schedules {
            subtasks.extend(
                store
                    .list_schedule_subtasks(&s.id)
                    .map_err(|e| e.to_string())?,
            );
        }
        (favorites, schedules, subtasks)
    };
    let settings = deskpet_store::settings::load(&dir);
    let bundle = BackupBundle {
        version: 1,
        favorites,
        schedules,
        subtasks,
        settings: Some(settings),
    };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("写入备份失败: {e}"))?;
    Ok(())
}

/// 恢复备份：先快照当前 DB，再用备份替换收藏与日程、并写回设置。
#[tauri::command]
pub fn backup_import(app: AppHandle, path: String) -> Result<(), String> {
    let json = fs::read_to_string(&path).map_err(|e| format!("读取备份失败: {e}"))?;
    let bundle: BackupBundle =
        serde_json::from_str(&json).map_err(|e| format!("备份格式无效: {e}"))?;
    let dir = data_dir(&app)?;
    snapshot_db(&dir)?;
    {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.clear_favorites().map_err(|e| e.to_string())?;
        if let Ok(existing) = store.list_schedule_entries(None, None) {
            for s in existing {
                let _ = store.delete_schedule_entry(&s.id);
            }
        }
        store
            .upsert_favorites(&bundle.favorites)
            .map_err(|e| e.to_string())?;
        for s in &bundle.schedules {
            store.upsert_schedule_entry(s).map_err(|e| e.to_string())?;
        }
        for st in &bundle.subtasks {
            store
                .upsert_schedule_subtask(st)
                .map_err(|e| e.to_string())?;
        }
    }
    if let Some(mut settings) = bundle.settings {
        // 设备指纹不跨机拷贝；缺失时保留本机已有值
        let disk = deskpet_store::settings::load(&dir);
        if settings.device_id.is_none() {
            settings.device_id = disk.device_id;
        }
        deskpet_store::settings::save(&dir, &settings).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 恢复前快照当前数据库到 `before-restore/deskpet-<秒>.db`。
fn snapshot_db(dir: &Path) -> Result<(), String> {
    let db = dir.join("deskpet.db");
    if !db.exists() {
        return Ok(());
    }
    let snap_dir = dir.join("before-restore");
    fs::create_dir_all(&snap_dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let target = snap_dir.join(format!("deskpet-{stamp}.db"));
    fs::copy(&db, &target).map_err(|e| format!("快照当前数据失败: {e}"))?;
    Ok(())
}
