//! 文件占用、端口连接查询与端口扫描命令（工具箱「文件占用」「端口工具」）。
//! 实现位于 `deskpet_os::lsof` / `deskpet_os::portscan`。

use deskpet_os::lsof::{self, FileHolder, PortConnection};
use deskpet_os::monitor::AppCpu;
use deskpet_os::portscan;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::path::Path;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// 查询占用某文件/目录的进程。lsof 为阻塞调用，放 spawn_blocking 执行。
#[tauri::command]
pub async fn file_lock_holders(path: String) -> Result<Vec<FileHolder>, String> {
    if path.trim().is_empty() {
        return Err("路径不能为空".into());
    }
    let path = Path::new(&path).to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        lsof::file_holders(&path).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 查询网络连接；port 为 None 时返回全部（TCP + UDP）。
#[tauri::command]
pub async fn port_connections(port: Option<u16>) -> Result<Vec<PortConnection>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        lsof::port_connections(port).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 结束进程（SIGTERM）。lsof/sysinfo 为阻塞调用，放 spawn_blocking 执行。
#[tauri::command]
pub async fn process_terminate(pid: u32) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        lsof::terminate_pid(pid).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 按应用聚合的 CPU 占用 Top（工具箱监控页；实现为 `Monitor::app_cpu_top`）。
#[tauri::command]
pub async fn app_cpu_top(app: AppHandle, limit: Option<usize>) -> Result<Vec<AppCpu>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state
            .monitor
            .lock()
            .unwrap()
            .app_cpu_top(limit.unwrap_or(10))
    })
    .await
    .map_err(|err| err.to_string())
}

/// 扫描目标（IP 范围 × 端口列表展开后的组合）。
#[derive(Debug, Serialize, Clone)]
pub struct PortScanTarget {
    pub ip: String,
    pub port: u16,
}

/// 单目标扫描结果。
#[derive(Debug, Serialize, Clone)]
pub struct PortScanItem {
    pub ip: String,
    pub port: u16,
    pub open: bool,
    pub latency_ms: Option<u64>,
}

/// 校验并展开扫描目标（IP × 端口；数量护栏见 `portscan` 上限常量）。
#[tauri::command]
pub fn port_scan_parse(ip_range: String, ports_str: String) -> Result<Vec<PortScanTarget>, String> {
    let ips = portscan::parse_ip_range(&ip_range)?;
    let ports = portscan::parse_ports(&ports_str)?;
    if ips.len().saturating_mul(ports.len()) > portscan::MAX_TARGETS {
        return Err(format!("目标总数超过上限 {}", portscan::MAX_TARGETS));
    }
    Ok(ips
        .iter()
        .flat_map(|ip| ports.iter().map(move |p| (ip, *p)))
        .map(|(ip, port)| PortScanTarget {
            ip: ip.to_string(),
            port,
        })
        .collect())
}

/// 单目标 TCP connect 扫描（前端并发调度以支持进度与取消）。
#[tauri::command]
pub async fn port_scan_single(
    ip: String,
    port: u16,
    timeout_ms: u64,
) -> Result<PortScanItem, String> {
    let ip: Ipv4Addr = ip.parse().map_err(|_| format!("无效 IP: {}", ip))?;
    tauri::async_runtime::spawn_blocking(move || {
        let r = portscan::scan_port(ip, port, timeout_ms);
        Ok(PortScanItem {
            ip: r.ip.to_string(),
            port: r.port,
            open: r.open,
            latency_ms: r.latency_ms,
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 本机出口 IPv4（扫描页默认网段预填用）。
#[tauri::command]
pub async fn port_scan_local_ip() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(portscan::local_ipv4)
        .await
        .map_err(|err| err.to_string())?
        .map(|ip| ip.to_string())
}
