//! 文件占用与网络连接查询：`lsof` 封装（macOS 为主平台）。
//!
//! 服务于工具箱「文件占用」「端口工具」两个工具。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessesToUpdate, Signal, System};

use crate::{OsError, Result};

/// 占用某文件/目录的进程。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHolder {
    pub pid: u32,
    /// 进程名（lsof COMMAND 列）
    pub pname: String,
    /// 所属 `.app` 包路径（可回溯到应用时），非应用进程为 None
    pub bundle: Option<String>,
}

/// 一条网络连接。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortConnection {
    pub pid: u32,
    pub pname: String,
    /// "TCP" / "UDP"
    pub proto: String,
    /// 本地地址（host:port）
    pub local: String,
    /// 远程地址（UDP/未连接为空串）
    pub remote: String,
    /// TCP 状态（LISTEN / ESTABLISHED / …；UDP 为空串）
    pub state: String,
}

/// 从可执行路径回溯所属 `.app` 包（macOS），非 bundle 内进程返回 `None`。
/// 与 monitor.rs 的私有 `app_bundle` 同逻辑，此处独立实现避免跨模块暴露。
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_path_buf)
}

/// 用 sysinfo 查各 pid 的可执行路径并回溯 `.app` 包，返回 pid → 包路径。
fn app_bundles(pids: &[u32]) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    if pids.is_empty() {
        return map;
    }
    let Ok(mut sys) = System::new() else {
        return map;
    };
    let targets: Vec<Pid> = pids.iter().map(|pid| Pid::from_u32(*pid)).collect();
    sys.refresh_processes(ProcessesToUpdate::Some(&targets), true);
    for (i, pid) in targets.iter().enumerate() {
        if let Some(exe) = sys.process(*pid).and_then(|p| p.exe())
            && let Some(bundle) = app_bundle(exe)
        {
            map.insert(pids[i], bundle.to_string_lossy().into_owned());
        }
    }
    map
}

/// 运行 lsof 并返回 stdout 文本。
/// lsof 缺失/执行失败返回描述性错误；无匹配时 lsof 以 1 退出且无输出，视为空结果；
/// 空输出但 stderr 有内容（如查询目标不存在）时把首行作为错误上报。
fn run_lsof(args: &[String]) -> Result<String> {
    let output = std::process::Command::new("lsof")
        .args(args)
        .output()
        .map_err(|err| OsError::Other(format!("lsof 不可用：{err}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !stdout.is_empty() || output.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(msg) => Err(OsError::Other(format!("lsof 执行失败：{msg}"))),
        None => Ok(String::new()),
    }
}

/// lsof -F 机器可读输出中的一个「文件集」：`f` 行开始、到下一个 `f`/`p` 行为止。
struct LsofFile {
    /// 块内其余字段，按出现顺序（如 `('n', path)`、`('T', "ST=LISTEN")`）
    fields: Vec<(char, String)>,
}

impl LsofFile {
    /// 取首个指定字段的值。
    fn value_of(&self, id: char) -> Option<&str> {
        self.fields
            .iter()
            .find(|(f, _)| *f == id)
            .map(|(_, v)| v.as_str())
    }

    /// 取全部指定字段的值（按出现顺序）。
    fn values_of(&self, id: char) -> Vec<&str> {
        self.fields
            .iter()
            .filter(|(f, _)| *f == id)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// 组装为一条网络连接；非网络文件（无 `P` 字段）返回 `None`。
    fn to_connection(&self, pid: u32, pname: &str) -> Option<PortConnection> {
        let proto = self.value_of('P')?.to_string();
        let (local, remote) = split_addr(&self.values_of('n'));
        // TCP 状态行形如 `TST=LISTEN`（T 为字段标识、ST= 为 T 字段值前缀）；UDP 无状态行
        let state = self
            .fields
            .iter()
            .find(|(f, v)| *f == 'T' && v.starts_with("ST="))
            .map(|(_, v)| v["ST=".len()..].to_string())
            .unwrap_or_default();
        Some(PortConnection {
            pid,
            pname: pname.to_string(),
            proto,
            local,
            remote,
            state,
        })
    }
}

/// lsof -F 机器可读输出中的一个「进程集」：`p` 行开始、到下一个 `p` 行为止。
struct LsofProc {
    pid: u32,
    /// COMMAND（`c` 字段）
    pname: String,
    files: Vec<LsofFile>,
}

/// 解析 lsof -F 机器可读输出为进程集列表（纯字符串解析，便于固定样本单测）。
/// `p` 行开新进程集、`f` 行开新文件集（`f` 字段被 lsof 强制输出，无需显式选择）；
/// pid 无法解析的进程集整块丢弃，不报错。
fn parse_lsof_output(output: &str) -> Vec<LsofProc> {
    let mut procs: Vec<LsofProc> = Vec::new();
    for line in output.lines() {
        let mut chars = line.chars();
        let (id, value) = match (chars.next(), chars.as_str()) {
            (Some(id), value) => (id, value),
            (None, _) => continue,
        };
        match id {
            'p' => {
                if let Ok(pid) = value.parse::<u32>() {
                    procs.push(LsofProc {
                        pid,
                        pname: String::new(),
                        files: Vec::new(),
                    });
                }
            }
            'f' => {
                if let Some(proc) = procs.last_mut() {
                    proc.files.push(LsofFile { fields: Vec::new() });
                }
            }
            'c' => {
                if let Some(proc) = procs.last_mut() {
                    proc.pname = value.to_string();
                }
            }
            // 其余字段归入当前文件集；无打开文件集时丢弃
            _ => {
                if let Some(proc) = procs.last_mut()
                    && let Some(file) = proc.files.last_mut()
                {
                    file.fields.push((id, value.to_string()));
                }
            }
        }
    }
    procs
}

/// 从文件集的 `n` 字段解析（本地, 远程）地址。
/// 连接态地址单行输出 `本地->远程`（IPv6 地址不含 `->`，可安全切分一次）；
/// LISTEN/UDP 仅有本地地址（远程为空串）；兼容本地、远程分居两行 `n` 字段的极端输出。
fn split_addr(names: &[&str]) -> (String, String) {
    let first = match names.first() {
        Some(first) => *first,
        None => return (String::new(), String::new()),
    };
    match first.split_once("->") {
        Some((local, remote)) => (local.to_string(), remote.to_string()),
        None => {
            let remote = names.get(1).map(|s| (*s).to_string()).unwrap_or_default();
            (first.to_string(), remote)
        }
    }
}

/// 取地址串的端口（`host:port`，IPv6 形如 `[...]:port`）；`*` 等非数字端口返回 `None`。
fn addr_port(addr: &str) -> Option<u16> {
    addr.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
}

/// 查询占用 `path` 的进程（文件与目录均可）。
/// `lsof -n -F pcn -- <path>` 机器可读输出：`p`=pid、`c`=command、`n`=路径；
/// 同一 pid 多个 fd 指向同一路径时按 pid 去重保首个；bundle 由可执行路径回溯 `.app` 包。
pub fn file_holders(path: &Path) -> Result<Vec<FileHolder>> {
    let output = run_lsof(&[
        "-n".into(),
        "-F".into(),
        "pcn".into(),
        "--".into(),
        path.to_string_lossy().into_owned(),
    ])?;
    let mut seen: HashSet<u32> = HashSet::new();
    let mut holders: Vec<FileHolder> = Vec::new();
    for proc in &parse_lsof_output(&output) {
        // lsof 只输出持有匹配文件的进程；无文件集的进程集防御性跳过
        if proc.files.is_empty() || !seen.insert(proc.pid) {
            continue;
        }
        // 空命令回退 pid，避免前端显示空白
        let pname = if proc.pname.is_empty() {
            proc.pid.to_string()
        } else {
            proc.pname.clone()
        };
        holders.push(FileHolder {
            pid: proc.pid,
            pname,
            bundle: None,
        });
    }
    let bundles = app_bundles(&holders.iter().map(|h| h.pid).collect::<Vec<_>>());
    for holder in &mut holders {
        if let Some(bundle) = bundles.get(&holder.pid) {
            holder.bundle = Some(bundle.clone());
        }
    }
    Ok(holders)
}

/// 查询网络连接；`port` 为 Some 时只保留本地或远程端口等于它的连接。
/// `lsof -i -n -P -F pcnPnT` 机器可读输出：`P`=协议、`n`=地址、`T`=状态；
/// 端口过滤优先 `-iTCP:<port>` / `-iUDP:<port>` 下推给 lsof（-i 匹配本地或远程任一端），
/// 解析后再按本地/远程端口兜底过滤一次。
pub fn port_connections(port: Option<u16>) -> Result<Vec<PortConnection>> {
    let mut args: Vec<String> = ["-n", "-P", "-F", "pcnPnT"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    match port {
        Some(p) => {
            args.push(format!("-iTCP:{p}"));
            args.push(format!("-iUDP:{p}"));
        }
        None => args.push("-i".into()),
    }
    let output = run_lsof(&args)?;
    let mut conns: Vec<PortConnection> = Vec::new();
    for proc in &parse_lsof_output(&output) {
        // 空命令回退 pid，避免前端显示空白
        let pname = if proc.pname.is_empty() {
            proc.pid.to_string()
        } else {
            proc.pname.clone()
        };
        for file in &proc.files {
            let Some(conn) = file.to_connection(proc.pid, &pname) else {
                continue;
            };
            // 兜底过滤：本地或远程端口等于目标端口
            if let Some(p) = port
                && addr_port(&conn.local) != Some(p)
                && addr_port(&conn.remote) != Some(p)
            {
                continue;
            }
            // 同一连接可能挂在多个 fd 上（如 dup/重定向），按字段完全相同去重
            if !conns.contains(&conn) {
                conns.push(conn);
            }
        }
    }
    Ok(conns)
}

/// 结束进程：优先 SIGTERM 让其自行清理，不做 SIGKILL 轮询（温和结束）。
/// `pid <= 1` 或即当前进程自身时拒绝。
pub fn terminate_pid(pid: u32) -> Result<bool> {
    if pid <= 1 {
        return Err(OsError::Other("拒绝结束系统进程".into()));
    }
    if pid == std::process::id() {
        return Err(OsError::Other("拒绝结束当前进程".into()));
    }
    let Ok(mut sys) = System::new() else {
        return Err(OsError::Other("sysinfo 初始化失败".into()));
    };
    let pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    match sys.process(pid) {
        Some(proc) => Ok(proc.kill_with(Signal::Term).unwrap_or_else(|| proc.kill())),
        // 进程已不存在：无可结束，静默返回 false
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminate_pid_rejects_system_processes() {
        assert!(terminate_pid(0).is_err());
        assert!(terminate_pid(1).is_err());
    }

    #[test]
    fn terminate_pid_rejects_self() {
        // 必须先于任何信号发出被拒绝，否则测试进程自身会被杀掉
        assert!(terminate_pid(std::process::id()).is_err());
    }

    #[test]
    fn parse_file_holders_output() {
        // lsof -n -F pcn -- <path> 的典型输出（f 字段被 lsof 强制输出）
        let sample = "\
p42117
czsh
fcwd
n/private/tmp
p42120
clsof
f9
n/private/tmp/held.txt
f10
n/private/tmp/held.txt
";
        let procs = parse_lsof_output(sample);
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0].pid, 42117);
        assert_eq!(procs[0].pname, "zsh");
        assert_eq!(procs[0].files.len(), 1);
        assert_eq!(procs[0].files[0].value_of('n'), Some("/private/tmp"));
        // 同一进程多个 fd 指向同一路径：均应解析出来（去重在 file_holders 里做）
        assert_eq!(procs[1].pid, 42120);
        assert_eq!(procs[1].pname, "lsof");
        assert_eq!(procs[1].files.len(), 2);
        assert_eq!(
            procs[1].files[1].value_of('n'),
            Some("/private/tmp/held.txt")
        );
    }

    #[test]
    fn parse_port_connections_output() {
        // lsof -i -n -P -F pcnPnT 的典型输出（-P 保持数字端口、-n 跳过域名解析）
        let sample = "\
p662
cidentityservicesd
f38
PUDP
n*:*
f39
PTCP
n[fe80::17::7788:1c7:630d]:1025->[fe80::17::18d6:1578:3987:f5cc]:1028
TST=ESTABLISHED
TQR=0
TQS=0
p668
cControlCenter
f11
PTCP
n*:7000
TST=LISTEN
";
        let procs = parse_lsof_output(sample);
        assert_eq!(procs.len(), 2);
        let mut conns: Vec<PortConnection> = Vec::new();
        for proc in &procs {
            for file in &proc.files {
                if let Some(conn) = file.to_connection(proc.pid, &proc.pname) {
                    conns.push(conn);
                }
            }
        }
        assert_eq!(conns.len(), 3);
        // UDP：无 T 状态行，远程为空串
        assert_eq!(conns[0].proto, "UDP");
        assert_eq!(conns[0].local, "*:*");
        assert_eq!(conns[0].remote, "");
        assert_eq!(conns[0].state, "");
        // TCP 已连接：单行 n 内以 -> 分隔本地/远程，状态取 T 字段的 ST= 前缀
        assert_eq!(conns[1].proto, "TCP");
        assert_eq!(conns[1].pid, 662);
        assert_eq!(conns[1].pname, "identityservicesd");
        assert_eq!(conns[1].local, "[fe80::17::7788:1c7:630d]:1025");
        assert_eq!(conns[1].remote, "[fe80::17::18d6:1578:3987:f5cc]:1028");
        assert_eq!(conns[1].state, "ESTABLISHED");
        // TCP LISTEN：仅本地地址
        assert_eq!(conns[2].state, "LISTEN");
        assert_eq!(conns[2].local, "*:7000");
        assert_eq!(conns[2].remote, "");
    }

    #[test]
    fn addr_port_parsing() {
        assert_eq!(addr_port("*:7000"), Some(7000));
        assert_eq!(addr_port("127.0.0.1:8080"), Some(8080));
        assert_eq!(addr_port("[fe80::1]:1025"), Some(1025));
        assert_eq!(addr_port("*:*"), None);
        assert_eq!(addr_port(""), None);
    }

    #[test]
    fn split_addr_handles_two_line_form() {
        // 极端情况：本地、远程分居两行 n 字段
        let (local, remote) = split_addr(&["10.0.0.1:1234", "10.0.0.2:5678"]);
        assert_eq!(
            (local.as_str(), remote.as_str()),
            ("10.0.0.1:1234", "10.0.0.2:5678")
        );
        // 单行无远程（LISTEN/UDP）
        let (local, remote) = split_addr(&["*:7000"]);
        assert_eq!((local.as_str(), remote.as_str()), ("*:7000", ""));
    }

    #[test]
    fn file_holders_finds_holding_process() {
        let dir = tempfile::tempdir().expect("临时目录创建失败");
        let path = dir.path().join("held.txt");
        std::fs::write(&path, b"probe").expect("临时文件写入失败");
        // 保持文件打开，让本测试进程出现在 lsof 结果中
        let held = std::fs::File::open(&path).expect("临时文件打开失败");
        let holders = match file_holders(&path) {
            Ok(holders) => holders,
            // 无 lsof 的环境（部分 CI）跳过
            Err(err) => {
                eprintln!("跳过 file_holders 集成用例：{err}");
                return;
            }
        };
        let self_pid = std::process::id();
        assert!(
            holders.iter().any(|h| h.pid == self_pid),
            "持有打开文件的测试进程应出现在结果中：{holders:?}"
        );
        drop(held);
    }
}
