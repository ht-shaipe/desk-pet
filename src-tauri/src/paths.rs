use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

/// 应用数据目录（不存在则创建）。
/// 便携/多实例：设置 `DESKPET_DATA_DIR` 时改用该目录（如绿色版数据放 U 盘）。
pub(crate) fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(custom) = std::env::var("DESKPET_DATA_DIR") {
        let custom = custom.trim();
        if !custom.is_empty() {
            let dir = PathBuf::from(custom);
            fs::create_dir_all(&dir).map_err(|e| format!("无法创建便携数据目录: {e}"))?;
            return Ok(dir);
        }
    }
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建应用数据目录: {e}"))?;
    Ok(dir)
}
