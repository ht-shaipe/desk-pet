//! MCP 服务端设置命令（设置页「AI 访问」区块）。
//! 服务端实现位于 `crate::mcp_server`（独立二进制 desk-pet-mcp）。
//! 注意：与 mcp_cmds.rs（MCP 客户端）区分，命令前缀用 mcp_builtin_*。

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::mcp_server::BIN_NAME;
use crate::paths::data_dir;

/// 内置 MCP 服务端状态：开关 + 二进制绝对路径（复制进 AI 客户端配置用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpBuiltinStatus {
    pub enabled: bool,
    /// desk-pet-mcp 绝对路径（不存在时为空串，前端给出安装提示）
    pub binary_path: String,
}

/// 查询内置服务端状态：开关来自 settings.mcp_server_enabled，
/// 路径 = 当前进程 exe 同目录下的 `desk-pet-mcp`。
#[tauri::command]
pub async fn mcp_builtin_status(app: AppHandle) -> Result<McpBuiltinStatus, String> {
    let dir = data_dir(&app)?;
    let settings = deskpet_store::settings::load(&dir);
    let binary_path = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join(BIN_NAME)))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(McpBuiltinStatus {
        enabled: settings.mcp_server_enabled == Some(true),
        binary_path,
    })
}

/// 设置内置服务端开关（写 settings.json 的 mcp_server_enabled）。
/// 返回写入后的开关值。与设置页保存一致的简单读改存模式（并发写竞态可接受）。
#[tauri::command]
pub async fn mcp_builtin_set_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let dir = data_dir(&app)?;
    let mut settings = deskpet_store::settings::load(&dir);
    settings.mcp_server_enabled = Some(enabled);
    deskpet_store::settings::save(&dir, &settings).map_err(|e| e.to_string())?;
    Ok(enabled)
}
