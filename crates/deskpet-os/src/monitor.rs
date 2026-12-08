//! 系统运行状态采样：CPU、内存、网络速率、磁盘卷空间。
//!
//! 参考 LiteMonitor 的监控项设计，但只保留跨平台可采集的指标
//! （CPU/GPU 温度、功耗等驱动级读数在 macOS 上不可用，不在范围内）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, Networks, Pid, ProcessesToUpdate, Signal, System, MINIMUM_CPU_UPDATE_INTERVAL};

/// CPU 采样：总体使用率与每核使用率（0-100）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuSample {
    pub usage: f32,
    pub cores: Vec<f32>,
}

/// 内存采样（字节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySample {
    pub used: u64,
    pub total: u64,
}

/// 网络采样：上下行速率（字节/秒）与开机以来累计流量（字节），已排除回环接口。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSample {
    pub down_rate: u64,
    pub up_rate: u64,
    pub total_down: u64,
    pub total_up: u64,
}

/// 磁盘卷空间采样（字节）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeSample {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
}

/// 一次系统采样快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSample {
    pub cpu: CpuSample,
    pub memory: MemorySample,
    pub network: NetworkSample,
    pub volumes: Vec<VolumeSample>,
    /// CPU 温度（°C，SMC 读取；机型未暴露传感器或读取失败为 None）
    pub cpu_temp_c: Option<f32>,
    /// 风扇转速（RPM，F0Ac；无风扇机型为 None）
    pub fan_rpm: Option<u32>,
}

/// 按应用聚合后的内存占用（字节）。同一 `.app` 包内的主进程与 Helper 合并统计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMemory {
    pub name: String,
    pub memory: u64,
    /// `.app` 包路径（用于提取图标）；非应用进程为 `None`
    pub bundle: Option<String>,
}

/// 按应用聚合后的 CPU 占用（%）。同一 `.app` 包内进程合并统计。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCpu {
    pub name: String,
    pub cpu: f32,
    /// `.app` 包路径；非应用进程为 `None`
    pub bundle: Option<String>,
}

/// 有状态采样器：跨两次 `sample` 保存内部计数，
/// 用于计算 CPU 使用率与网络速率（两者都需要相邻两次采样的差值）。
pub struct Monitor {
    sys: System,
    nets: Networks,
    disks: Disks,
    last_cpu: Option<Instant>,
    last_net: Option<Instant>,
    /// `.app` 包路径 → 显示名缓存（Info.plist 解析较慢，避免每次采样重复读盘）
    app_names: HashMap<PathBuf, String>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

fn is_loopback(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "lo" || lower == "lo0" || lower.starts_with("loopback")
}

fn clamp_percent(value: f32) -> f32 {
    value.clamp(0.0, 100.0)
}

/// SMC 热量读数：温度 + 风扇转速（非 macOS 或读取失败 → (None, None)）。
#[cfg(target_os = "macos")]
fn sample_thermal() -> (Option<f32>, Option<u32>) {
    crate::smc::thermal_snapshot()
}

#[cfg(not(target_os = "macos"))]
fn sample_thermal() -> (Option<f32>, Option<u32>) {
    (None, None)
}

/// 从可执行文件路径回溯所属 `.app` 包（macOS），非 bundle 内进程返回 `None`。
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_path_buf)
}

impl Monitor {
    /// sysinfo 0.40 起构造器返回 Result，但仅在系统 API 异常时失败，
    /// 这里保持不可失败签名，出错即 panic（应用启动期即可暴露）。
    pub fn new() -> Self {
        Self {
            sys: System::new().expect("sysinfo System 初始化失败"),
            nets: Networks::new_with_refreshed_list().expect("sysinfo Networks 初始化失败"),
            disks: Disks::new_with_refreshed_list().expect("sysinfo Disks 初始化失败"),
            last_cpu: None,
            last_net: None,
            app_names: HashMap::new(),
        }
    }

    /// 按应用聚合内存占用，返回占用最高的 `limit` 项（过滤 <20MB 的碎片进程）。
    /// 同一 `.app` 包的主进程与 Helper 合并，避免列表被重复条目占满。
    pub fn app_memory_top(&mut self, limit: usize) -> Vec<AppMemory> {
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        // 先拷贝出进程信息，避免聚合过程中再次借用 self.sys
        let procs: Vec<(String, u64, Option<PathBuf>)> = self
            .sys
            .processes()
            .values()
            .filter_map(|p| {
                let memory = p.memory();
                if memory == 0 {
                    return None;
                }
                let exe = p.exe().map(Path::to_path_buf);
                Some((p.name().to_string_lossy().into_owned(), memory, exe))
            })
            .collect();

        let mut groups: HashMap<String, (String, u64, Option<PathBuf>)> = HashMap::new();
        for (name, memory, exe) in procs {
            let bundle = exe.as_deref().and_then(app_bundle);
            let key = bundle
                .as_ref()
                .map(|b| b.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("proc:{name}"));
            let display = match &bundle {
                Some(b) => self.app_display_name(b),
                None => name,
            };
            let entry = groups
                .entry(key)
                .or_insert_with(|| (display, 0, bundle));
            entry.1 += memory;
        }

        let mut list: Vec<AppMemory> = groups
            .into_values()
            .filter(|(_, memory, _)| *memory >= 20 * 1024 * 1024)
            .map(|(name, memory, bundle)| AppMemory {
                name,
                memory,
                bundle: bundle.map(|b| b.to_string_lossy().into_owned()),
            })
            .collect();
        list.sort_by(|a, b| b.memory.cmp(&a.memory).then_with(|| a.name.cmp(&b.name)));
        list.truncate(limit);
        list
    }

    /// 按应用聚合 CPU 占用（%），返回占用最高的 `limit` 项。
    /// 聚合模式与 `app_memory_top` 相同（`.app` 包合并、proc: 前缀聚合非应用进程），
    /// 过滤 <0.5% 的碎片进程。
    pub fn app_cpu_top(&mut self, limit: usize) -> Vec<AppCpu> {
        // 进程 CPU 使用率是相邻两次刷新的差值：首次刷新只建立基线（全 0），
        // 间隔 MINIMUM_CPU_UPDATE_INTERVAL 再刷新一次才有有效读数（与 sample_cpu 的补齐等待同理）
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        // 先拷贝出进程信息，避免聚合过程中再次借用 self.sys
        let procs: Vec<(String, f32, Option<PathBuf>)> = self
            .sys
            .processes()
            .values()
            .map(|p| {
                (
                    p.name().to_string_lossy().into_owned(),
                    p.cpu_usage(),
                    p.exe().map(Path::to_path_buf),
                )
            })
            .collect();

        let mut groups: HashMap<String, (String, f32, Option<PathBuf>)> = HashMap::new();
        for (name, cpu, exe) in procs {
            let bundle = exe.as_deref().and_then(app_bundle);
            let key = bundle
                .as_ref()
                .map(|b| b.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("proc:{name}"));
            let display = match &bundle {
                Some(b) => self.app_display_name(b),
                None => name,
            };
            let entry = groups
                .entry(key)
                .or_insert_with(|| (display, 0.0, bundle));
            entry.1 += cpu;
        }

        let mut list: Vec<AppCpu> = groups
            .into_values()
            .filter(|(_, cpu, _)| *cpu >= 0.5)
            .map(|(name, cpu, bundle)| AppCpu {
                name,
                // 多进程应用聚合后可能超过 100%（多核满载），钳制为总容量百分比
                cpu: clamp_percent(cpu),
                bundle: bundle.map(|b| b.to_string_lossy().into_owned()),
            })
            .collect();
        list.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
        list.truncate(limit);
        list
    }

    /// 结束指定 `.app` 包内的全部进程：先发 SIGTERM 给应用自行清理，
    /// 约 1.2s 后仍未退出的进程用 SIGKILL 兜底。返回是否有进程被结束。
    pub fn app_terminate(&mut self, bundle: &str) -> bool {
        let bundle_path = PathBuf::from(bundle);
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        let pids: Vec<Pid> = self
            .sys
            .processes()
            .values()
            .filter(|p| p.exe().is_some_and(|exe| exe.starts_with(&bundle_path)))
            .map(|p| p.pid())
            .collect();
        if pids.is_empty() {
            return false;
        }
        let mut signaled = false;
        for pid in &pids {
            if let Some(proc) = self.sys.process(*pid) {
                // signals feature 缺失或信号不受支持时回退 SIGKILL
                if proc.kill_with(Signal::Term).unwrap_or_else(|| proc.kill()) {
                    signaled = true;
                }
            }
        }
        // 轮询等待退出，存活者强杀（「关闭」承诺直接退出，不能久等）
        for _ in 0..6 {
            self.sys.refresh_processes(ProcessesToUpdate::Some(&pids), true);
            if pids.iter().all(|pid| self.sys.process(*pid).is_none()) {
                return signaled;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let mut killed = false;
        for pid in &pids {
            if let Some(proc) = self.sys.process(*pid) {
                if proc.kill() {
                    killed = true;
                }
            }
        }
        signaled || killed
    }

    /// 应用显示名：优先 Info.plist 的 `CFBundleDisplayName` / `CFBundleName`，回退包名。
    fn app_display_name(&mut self, bundle: &Path) -> String {
        if let Some(name) = self.app_names.get(bundle) {
            return name.clone();
        }
        let from_plist = plist::Value::from_file(bundle.join("Contents/Info.plist"))
            .ok()
            .and_then(|value| {
                let dict = value.as_dictionary()?;
                dict.get("CFBundleDisplayName")
                    .or_else(|| dict.get("CFBundleName"))
                    .and_then(|v| v.as_string())
                    .map(str::to_string)
            })
            .filter(|s| !s.is_empty());
        let name = from_plist
            .or_else(|| bundle.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default();
        self.app_names.insert(bundle.to_path_buf(), name.clone());
        name
    }

    /// 采样一次。首次调用时 CPU 使用率为 0、网络速率为 0（差值需要两个采样点）。
    pub fn sample(&mut self) -> SystemSample {
        let cpu = self.sample_cpu();
        let memory = self.sample_memory();
        let network = self.sample_network();
        let volumes = self.sample_volumes();
        let (cpu_temp_c, fan_rpm) = sample_thermal();
        SystemSample {
            cpu,
            memory,
            network,
            volumes,
            cpu_temp_c,
            fan_rpm,
        }
    }

    fn sample_cpu(&mut self) -> CpuSample {
        // 相邻两次 refresh_cpu_usage 间隔不得小于 MINIMUM_CPU_UPDATE_INTERVAL，
        // 否则使用率无意义；不足时补齐等待（前端轮询间隔 ≥1s，通常不会触发）
        let since_last = self
            .last_cpu
            .map(|t| t.elapsed())
            .unwrap_or(MINIMUM_CPU_UPDATE_INTERVAL);
        if since_last < MINIMUM_CPU_UPDATE_INTERVAL {
            std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL - since_last);
        }
        self.sys.refresh_cpu_usage();
        self.last_cpu = Some(Instant::now());
        CpuSample {
            usage: clamp_percent(self.sys.global_cpu_usage()),
            cores: self
                .sys
                .cpus()
                .iter()
                .map(|cpu| clamp_percent(cpu.usage()))
                .collect(),
        }
    }

    fn sample_memory(&mut self) -> MemorySample {
        self.sys.refresh_memory();
        MemorySample {
            used: self.sys.used_memory(),
            total: self.sys.total_memory(),
        }
    }

    fn sample_network(&mut self) -> NetworkSample {
        let elapsed = self.last_net.map(|t| t.elapsed());
        self.nets.refresh(true);
        self.last_net = Some(Instant::now());
        let mut sample = NetworkSample::default();
        for (name, data) in self.nets.iter() {
            if is_loopback(&name.to_string_lossy()) {
                continue;
            }
            sample.total_down += data.total_received();
            sample.total_up += data.total_transmitted();
            // sysinfo 只给两次刷新间的字节数，速率需除以实际间隔
            if let Some(dt) = elapsed {
                let secs = dt.as_secs_f64();
                if secs > 0.0 {
                    sample.down_rate += (data.received() as f64 / secs).round() as u64;
                    sample.up_rate += (data.transmitted() as f64 / secs).round() as u64;
                }
            }
        }
        sample
    }

    fn sample_volumes(&mut self) -> Vec<VolumeSample> {
        // 重新扫描挂载点（true=清除已卸载的卷、纳入新挂载的卷）
        self.disks.refresh(true);
        let mut volumes: Vec<VolumeSample> = self
            .disks
            .iter()
            .map(|disk| VolumeSample {
                name: disk.name().to_string_lossy().into_owned(),
                mount: disk.mount_point().display().to_string(),
                total: disk.total_space(),
                available: disk.available_space(),
            })
            .collect();
        volumes.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.mount.cmp(&b.mount)));
        volumes
    }
}

/// 两次采样之间的最小间隔，测试用。
pub const MIN_SAMPLE_INTERVAL: Duration = MINIMUM_CPU_UPDATE_INTERVAL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sample_reports_memory_and_volumes() {
        let mut monitor = Monitor::new();
        let sample = monitor.sample();
        assert!(sample.memory.total > 0, "内存总量应大于 0");
        assert!(sample.memory.used <= sample.memory.total, "已用内存不应超过总量");
        assert!(!sample.volumes.is_empty(), "至少应有一个磁盘卷");
        assert!(
            sample
                .volumes
                .iter()
                .all(|v| v.total > 0 && v.available <= v.total),
            "卷空间应满足 0 < available <= total"
        );
    }

    #[test]
    fn second_sample_reports_cpu_within_range() {
        let mut monitor = Monitor::new();
        let _ = monitor.sample();
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        let sample = monitor.sample();
        assert!((0.0..=100.0).contains(&sample.cpu.usage));
        assert!(!sample.cpu.cores.is_empty(), "应能读到核心数");
        assert!(
            sample.cpu.cores.iter().all(|c| (0.0..=100.0).contains(c)),
            "每核使用率应在 0-100"
        );
    }

    #[test]
    fn consecutive_samples_sleep_to_minimum_interval() {
        let mut monitor = Monitor::new();
        let _ = monitor.sample();
        // 上一次 CPU 刷新刚发生，本次采样应自动补齐等待而不产生异常值
        let sample = monitor.sample();
        assert!((0.0..=100.0).contains(&sample.cpu.usage));
    }

    #[test]
    fn network_totals_accumulate() {
        let mut monitor = Monitor::new();
        let first = monitor.sample();
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        let second = monitor.sample();
        assert!(second.network.total_down >= first.network.total_down);
        assert!(second.network.total_up >= first.network.total_up);
    }

    #[test]
    fn loopback_detection() {
        assert!(is_loopback("lo"));
        assert!(is_loopback("lo0"));
        assert!(is_loopback("Loopback Pseudo-Interface 1"));
        assert!(!is_loopback("en0"));
        assert!(!is_loopback("eth0"));
        assert!(!is_loopback("wlan0"));
    }

    #[test]
    fn terminate_unknown_bundle_is_noop() {
        let mut monitor = Monitor::new();
        assert!(!monitor.app_terminate("/definitely/not/exist.app"));
    }

    #[test]
    fn app_cpu_top_reports_bounded_values() {
        let mut monitor = Monitor::new();
        let top = monitor.app_cpu_top(5);
        // CI 环境进程可能很少，不硬断言非空，只校验条目数与数值范围
        assert!(top.len() <= 5, "返回条目数不应超过 limit");
        assert!(
            top.iter().all(|a| (0.0..=100.0).contains(&a.cpu)),
            "每个应用的 CPU 占用应在 0-100：{top:?}"
        );
    }
}
