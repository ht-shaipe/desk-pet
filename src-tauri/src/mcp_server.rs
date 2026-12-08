//! Desk Pet 内置 MCP 服务端（只读）：本机 AI 客户端经 stdio JSON-RPC 查询系统状态。
//!
//! 入口为独立二进制 `desk-pet-mcp`（`src/bin/mcp_server.rs`），
//! 总开关由 settings.json 的 `mcp_server_enabled` 控制（默认关闭，未开启时启动即退出）。
//!
//! 传输：stdio 上每行一个 JSON-RPC 2.0 消息（MCP stdio 约定），
//! stdout 只输出协议响应，日志一律走 stderr。
//!
//! 工具集（全部只读）：
//! - `monitor_sample`：实时采样（CPU/内存/网络/磁盘卷/温度/风扇）
//! - `app_memory_top`：内存占用 Top 应用
//! - `app_cpu_top`：CPU 占用 Top 应用
//! - `disk_usage`：磁盘卷空间
//!
//! 不暴露：剪贴板内容、收藏、聊天记录、命令行参数、网络地址等敏感信息。

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};

use deskpet_os::monitor::Monitor;

/// 二进制名（mcp_server_cmds 拼接路径、前端复制配置用）。
pub const BIN_NAME: &str = "desk-pet-mcp";

/// 应用标识（与 tauri.conf.json 保持一致，独立定位数据目录用）。
pub const APP_IDENTIFIER: &str = "com.deskpet.desktop";

/// 协议版本（MCP 2024-11-05）。
const PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON-RPC 错误码。
const CODE_PARSE_ERROR: i32 = -32700;
const CODE_METHOD_NOT_FOUND: i32 = -32601;
const CODE_INVALID_PARAMS: i32 = -32602;
const CODE_INTERNAL_ERROR: i32 = -32603;

/// 不依赖 Tauri AppHandle 的数据目录定位。
/// macOS：`~/Library/Application Support/com.deskpet.desktop`。
/// 非 macOS 平台返回 None（本项目 macOS 为主平台）。
pub fn data_dir_standalone() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME").ok().map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(APP_IDENTIFIER)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// 服务端开关是否打开（读 settings.json 的 mcp_server_enabled）。
pub fn is_enabled() -> bool {
    data_dir_standalone()
        .map(|dir| deskpet_store::settings::load(&dir).mcp_server_enabled == Some(true))
        .unwrap_or(false)
}

/// stdio JSON-RPC 主循环，返回进程退出码。
/// 未开启时 stderr 提示后直接退出（退出码 0，不报错）；
/// 开启后逐行读取请求并输出响应，EOF 或读错误均正常退出。
pub fn run_stdio() -> i32 {
    if !is_enabled() {
        eprintln!("desk-pet MCP 服务端未开启：请在 Desk Pet 设置 → 通用 → AI 访问中打开");
        return 0;
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(response) = handle_line(&line) {
            let _ = writeln!(out, "{response}");
            // stdio 传输按行应答：每条响应必须立即冲刷，否则客户端会一直等待
            let _ = out.flush();
        }
    }
    0
}

/// 单条请求行 → 单条响应行（无响应时 None：通知或空行）。
fn handle_line(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        // JSON 解析失败：id 未知，按规范回 null
        Err(_) => {
            return Some(error_response(
                &Value::Null,
                CODE_PARSE_ERROR,
                "Parse error",
            ));
        }
    };
    let id = value.get("id").cloned();
    let request: JsonRpcRequest = match serde_json::from_value(value) {
        Ok(r) => r,
        // 结构不完整（如缺 method）：视为未知方法
        Err(_) => {
            return Some(error_response(
                &id.unwrap_or(Value::Null),
                CODE_METHOD_NOT_FOUND,
                "Method not found",
            ));
        }
    };
    // 无 id 即通知：按 JSON-RPC 约定不产生任何响应
    let id = id?;
    match request.method.as_str() {
        "initialize" => Some(ok_response(
            &id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "desk-pet", "version": env!("CARGO_PKG_VERSION") }
            }),
        )),
        "ping" => Some(ok_response(&id, json!({}))),
        "tools/list" => Some(ok_response(&id, json!({ "tools": tools_definition() }))),
        "tools/call" => Some(handle_tools_call(&id, request.params.as_ref())),
        _ => Some(error_response(
            &id,
            CODE_METHOD_NOT_FOUND,
            "Method not found",
        )),
    }
}

/// JSON-RPC 请求（id 在反序列化前单独提取，通知无 id）。
#[derive(Deserialize)]
struct JsonRpcRequest {
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

/// 成功响应。
fn ok_response(id: &Value, result: Value) -> String {
    let response = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    serde_json::to_string(&response).unwrap_or_default()
}

/// 错误响应。
fn error_response(id: &Value, code: i32, message: &str) -> String {
    let response = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    });
    serde_json::to_string(&response).unwrap_or_default()
}

/// tools/list 的工具清单（name/description/inputSchema）。
fn tools_definition() -> Value {
    let limit_schema = || {
        json!({
            "type": "object",
            "properties": {
                "limit": { "type": "number", "description": "返回条数（1-50，默认 10）" }
            },
            "additionalProperties": false
        })
    };
    let empty_schema = || {
        json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        })
    };
    json!([
        {
            "name": "monitor_sample",
            "description": "实时采样系统状态（CPU/内存/网络/磁盘/温度/风扇）",
            "inputSchema": empty_schema()
        },
        {
            "name": "app_memory_top",
            "description": "内存占用最高的应用列表",
            "inputSchema": limit_schema()
        },
        {
            "name": "app_cpu_top",
            "description": "CPU 占用最高的应用列表",
            "inputSchema": limit_schema()
        },
        {
            "name": "disk_usage",
            "description": "各磁盘卷的空间使用情况",
            "inputSchema": empty_schema()
        }
    ])
}

/// tools/call：分发工具执行，data 序列化为 text content。
/// 未知工具 → -32602；执行失败 → -32603。
fn handle_tools_call(id: &Value, params: Option<&Value>) -> String {
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let arguments = params
        .and_then(|p| p.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let known = [
        "monitor_sample",
        "app_memory_top",
        "app_cpu_top",
        "disk_usage",
    ];
    if !known.contains(&name.as_str()) {
        return error_response(id, CODE_INVALID_PARAMS, &format!("Unknown tool: {name}"));
    }
    match call_tool(&name, &arguments) {
        Ok(data) => {
            let text = serde_json::to_string(&data).unwrap_or_else(|_| "null".into());
            ok_response(id, json!({ "content": [{ "type": "text", "text": text }] }))
        }
        Err(err) => error_response(id, CODE_INTERNAL_ERROR, &format!("工具执行失败: {err}")),
    }
}

/// 执行一个工具并返回数据（独立进程内阻塞采样，无 UI 线程顾虑）。
fn call_tool(name: &str, arguments: &Value) -> Result<Value, String> {
    let mut monitor = Monitor::new();
    match name {
        "monitor_sample" => serde_json::to_value(monitor.sample()).map_err(|e| e.to_string()),
        "app_memory_top" => {
            let limit = parse_limit(arguments)?;
            serde_json::to_value(monitor.app_memory_top(limit)).map_err(|e| e.to_string())
        }
        "app_cpu_top" => {
            let limit = parse_limit(arguments)?;
            serde_json::to_value(monitor.app_cpu_top(limit)).map_err(|e| e.to_string())
        }
        "disk_usage" => {
            let sample = monitor.sample();
            serde_json::to_value(sample.volumes).map_err(|e| e.to_string())
        }
        _ => Err(format!("未知工具: {name}")),
    }
}

/// 解析可选的 limit 参数（默认 10，1-50 夹紧）。
fn parse_limit(arguments: &Value) -> Result<usize, String> {
    match arguments.get("limit") {
        None | Some(Value::Null) => Ok(10),
        Some(v) => v
            .as_u64()
            .map(|n| (n as usize).clamp(1, 50))
            .ok_or_else(|| "limit 必须为非负整数".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// handle_line 输出必须是单行合法 JSON。
    fn parse(response: Option<String>) -> Value {
        let raw = response.expect("应有响应");
        assert!(!raw.contains('\n'), "响应必须是单行");
        serde_json::from_str(&raw).expect("响应应为合法 JSON")
    }

    #[test]
    fn initialize_returns_protocol_and_capabilities() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        ));
        assert_eq!(resp["jsonrpc"], "2.0");
        assert_eq!(resp["id"], 1);
        assert_eq!(resp["result"]["protocolVersion"], "2024-11-05");
        assert!(resp["result"]["capabilities"]["tools"].is_object());
        assert_eq!(resp["result"]["serverInfo"]["name"], "desk-pet");
        assert!(resp["result"]["serverInfo"]["version"].is_string());
    }

    #[test]
    fn ping_returns_empty_result() {
        let resp = parse(handle_line(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#));
        assert_eq!(resp["id"], 7);
        assert!(resp["result"].is_object());
        assert_eq!(resp["result"].as_object().unwrap().len(), 0);
    }

    #[test]
    fn tools_list_contains_four_tools() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ));
        let tools = resp["result"]["tools"].as_array().expect("tools 应为数组");
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "monitor_sample",
                "app_memory_top",
                "app_cpu_top",
                "disk_usage"
            ]
        );
        for tool in tools {
            assert!(tool["description"].is_string(), "description 缺失");
            assert!(tool["inputSchema"].is_object(), "inputSchema 缺失");
        }
    }

    #[test]
    fn tools_call_monitor_sample_returns_content() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"monitor_sample","arguments":{}}}"#,
        ));
        assert_eq!(resp["id"], 3);
        let content = resp["result"]["content"]
            .as_array()
            .expect("content 应为数组");
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "text");
        let text = content[0]["text"].as_str().unwrap();
        let sample: Value = serde_json::from_str(text).expect("text 应为数据 JSON 字符串");
        assert!(sample["cpu"].is_object());
        assert!(sample["memory"].is_object());
        assert!(sample["volumes"].is_array());
    }

    #[test]
    fn tools_call_app_memory_top_honors_limit() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"app_memory_top","arguments":{"limit":3}}}"#,
        ));
        let content = resp["result"]["content"].as_array().unwrap();
        let list: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert!(list.as_array().unwrap().len() <= 3);
    }

    #[test]
    fn tools_call_unknown_tool_returns_invalid_params() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
        ));
        assert_eq!(resp["error"]["code"], -32602);
    }

    #[test]
    fn unknown_method_returns_32601() {
        let resp = parse(handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"no/such/method"}"#,
        ));
        assert_eq!(resp["id"], 4);
        assert_eq!(resp["error"]["code"], -32601);
        assert_eq!(resp["error"]["message"], "Method not found");
    }

    #[test]
    fn bad_json_returns_32700() {
        let resp = parse(handle_line("{not a json"));
        assert_eq!(resp["id"], Value::Null);
        assert_eq!(resp["error"]["code"], -32700);
    }

    #[test]
    fn notifications_produce_no_response() {
        assert!(handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert!(handle_line("").is_none());
        assert!(handle_line("   ").is_none());
    }
}
