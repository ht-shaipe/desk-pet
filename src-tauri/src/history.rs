//! 历史性能采样后台任务：周期调用 deskpet-os 采样并写入 SQLite，
//! 供工具箱「系统监控 → 历史」页回溯查询。
//!
//! 采样间隔 30s，数据保留 30 天（写入时顺带清理）。

use std::time::Duration;

use deskpet_os::monitor::Monitor;
use deskpet_store::metrics::MetricSampleInput;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// 采样间隔（毫秒）。
const SAMPLE_INTERVAL_MS: u64 = 30_000;

/// 数据保留时长（毫秒，30 天）。
const RETENTION_MS: u64 = 30 * 24 * 3600 * 1000;

/// Top 应用内存快照每次采样保留的应用数。
const TOP_APPS_LIMIT: usize = 5;

/// 当前 Unix 时间戳（毫秒）。
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 启动采样循环（应用 setup 时调用一次，不阻塞）。
///
/// 与废纸篓轮询一致走独立线程：`sample()` 是阻塞调用
/// （CPU 刷新需保证最小间隔），无需占用异步运行时。
pub fn start_sampler(app: AppHandle) {
    std::thread::spawn(move || {
        // 自建 Monitor：与 AppState 里命令共用的实例隔离，
        // 避免两处采样互相触发 CPU 刷新最小间隔等待
        let mut monitor = Monitor::new();
        loop {
            std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_MS));
            if let Err(err) = sample_once(&app, &mut monitor) {
                eprintln!("[history] 采样入库失败: {err}");
            }
        }
    });
}

/// 采样一轮并写库：系统快照 + Top 应用内存快照入库，
/// 顺带清理 30 天前的超期数据。失败上抛由调用方记日志，循环不退出。
fn sample_once(app: &AppHandle, monitor: &mut Monitor) -> Result<(), String> {
    let now = now_ms();
    let sample = monitor.sample();
    let top_apps = monitor.app_memory_top(TOP_APPS_LIMIT);
    let top_apps_json =
        serde_json::to_string(&top_apps).map_err(|err| format!("快照序列化失败: {err}"))?;
    let input = MetricSampleInput {
        ts_ms: now,
        cpu: sample.cpu.usage,
        mem_used: sample.memory.used,
        mem_total: sample.memory.total,
        net_up: sample.network.up_rate,
        net_down: sample.network.down_rate,
        cpu_temp_c: sample.cpu_temp_c,
        fan_rpm: sample.fan_rpm,
        top_apps_json,
    };
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "存储状态锁异常".to_string())?;
    store
        .insert_metric_sample(&input)
        .map_err(|err| format!("采样写入失败: {err}"))?;
    store
        .delete_metric_before(now - RETENTION_MS as i64)
        .map_err(|err| format!("超期清理失败: {err}"))?;
    Ok(())
}
