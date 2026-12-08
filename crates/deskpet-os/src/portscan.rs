//! 端口扫描（TCP connect）：IP 范围 / 端口列表解析、单目标扫描、本机出口 IP 探测。
//! 工具箱「端口工具」的扫描页签使用；解析为纯函数可测，扫描是阻塞调用，由命令层放线程池。

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// 解析上限：IP 数（约一个 /20 网段），防止误输入大网段展开过多目标。
pub const MAX_IPS: usize = 4096;
/// 解析上限：端口数。
pub const MAX_PORTS: usize = 1024;
/// 解析上限：目标总数（IP × 端口），前端并发扫描的规模上限。
pub const MAX_TARGETS: usize = 8192;

/// 单个目标的扫描结果。
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub open: bool,
    pub latency_ms: Option<u64>,
}

/// 解析 IP 范围字符串：单 IP（`192.168.1.1`）、尾段范围（`192.168.1.1-254`）
/// 或完整范围（`192.168.1.1-192.168.1.50`）。
pub fn parse_ip_range(range: &str) -> Result<Vec<Ipv4Addr>, String> {
    let range = range.trim();
    if range.is_empty() {
        return Err("IP 范围为空".to_string());
    }

    if !range.contains('-') {
        let ip: Ipv4Addr = range.parse().map_err(|e| format!("无效 IP: {}", e))?;
        return Ok(vec![ip]);
    }

    let parts: Vec<&str> = range.split('-').map(str::trim).collect();
    if parts.len() != 2 {
        return Err("IP 范围格式错误".to_string());
    }

    let start: Ipv4Addr = parts[0]
        .parse()
        .map_err(|e| format!("无效起始 IP: {}", e))?;
    let end: Ipv4Addr = if parts[1].contains('.') {
        parts[1]
            .parse()
            .map_err(|e| format!("无效结束 IP: {}", e))?
    } else {
        // 仅末段数字：继承起始 IP 前三段
        let last: u8 = parts[1]
            .parse()
            .map_err(|e| format!("无效 IP 结束值: {}", e))?;
        let mut octets = start.octets();
        octets[3] = last;
        Ipv4Addr::from(octets)
    };

    let start_u32 = u32::from(start);
    let end_u32 = u32::from(end);
    if start_u32 > end_u32 {
        return Err("起始 IP 大于结束 IP".to_string());
    }
    let count = (end_u32 - start_u32 + 1) as usize;
    if count > MAX_IPS {
        return Err(format!("IP 数量超过上限 {}", MAX_IPS));
    }
    Ok((start_u32..=end_u32).map(Ipv4Addr::from).collect())
}

/// 解析端口列表：`80`、`80,443`、`80-100`、`80,443,8080-8090`（保序去重）。
pub fn parse_ports(ports_str: &str) -> Result<Vec<u16>, String> {
    let s = ports_str.trim();
    if s.is_empty() {
        return Err("端口列表为空".to_string());
    }

    let mut ports: Vec<u16> = Vec::new();
    for part in s.split(',') {
        let part = part.trim();
        if part.contains('-') {
            let range: Vec<&str> = part.split('-').map(str::trim).collect();
            if range.len() != 2 {
                return Err(format!("端口范围格式错误: {}", part));
            }
            let start: u16 = range[0].parse().map_err(|e| format!("无效端口: {}", e))?;
            let end: u16 = range[1].parse().map_err(|e| format!("无效端口: {}", e))?;
            if start > end {
                return Err(format!("端口范围起始大于结束: {}", part));
            }
            ports.extend(start..=end);
        } else {
            let port: u16 = part.parse().map_err(|e| format!("无效端口: {}", e))?;
            ports.push(port);
        }
    }

    ports.dedup();
    ports.sort_unstable();
    ports.dedup();
    if ports.len() > MAX_PORTS {
        return Err(format!("端口数量超过上限 {}", MAX_PORTS));
    }
    Ok(ports)
}

/// TCP connect 扫描单目标；超时下限 50ms 防呆。
pub fn scan_port(ip: Ipv4Addr, port: u16, timeout_ms: u64) -> ScanResult {
    let addr = SocketAddr::new(IpAddr::V4(ip), port);
    let timeout = Duration::from_millis(timeout_ms.max(50));
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, timeout) {
        Ok(_) => ScanResult {
            ip,
            port,
            open: true,
            latency_ms: Some(start.elapsed().as_millis() as u64),
        },
        Err(_) => ScanResult {
            ip,
            port,
            open: false,
            latency_ms: None,
        },
    }
}

/// 本机出口 IPv4（UDP connect 默认路由，不实际发包；扫描页默认网段预填用）。
pub fn local_ipv4() -> Result<Ipv4Addr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect("8.8.8.8:80").map_err(|e| e.to_string())?;
    let local = socket.local_addr().map_err(|e| e.to_string())?;
    match local.ip() {
        IpAddr::V4(v4) => Ok(v4),
        IpAddr::V6(_) => Err("未检测到 IPv4 地址".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parse_ip_range_single() {
        let ips = parse_ip_range(" 192.168.1.5 ").unwrap();
        assert_eq!(ips, vec!["192.168.1.5".parse::<Ipv4Addr>().unwrap()]);
    }

    #[test]
    fn parse_ip_range_last_octet() {
        let ips = parse_ip_range("192.168.1.1-3").unwrap();
        let expected: Vec<Ipv4Addr> = ["192.168.1.1", "192.168.1.2", "192.168.1.3"]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(ips, expected);
    }

    #[test]
    fn parse_ip_range_full() {
        let ips = parse_ip_range("192.168.1.250-192.168.2.2").unwrap();
        // 250..=255 共 6 个 + 192.168.2.0..=2 共 3 个
        assert_eq!(ips.len(), 9);
        assert_eq!(ips.first().unwrap().to_string(), "192.168.1.250");
        assert_eq!(ips.last().unwrap().to_string(), "192.168.2.2");
    }

    #[test]
    fn parse_ip_range_errors() {
        assert!(parse_ip_range("").is_err());
        assert!(parse_ip_range("abc").is_err());
        assert!(parse_ip_range("192.168.1.5-2").is_err());
        assert!(parse_ip_range("192.168.1.1-2-3").is_err());
        // 超出 IP 上限：1.0.0.0-1.0.16.255 共 4352 个
        assert!(parse_ip_range("1.0.0.0-1.0.16.255").is_err());
    }

    #[test]
    fn parse_ports_mixed() {
        let ports = parse_ports("443, 80, 8080-8082").unwrap();
        assert_eq!(ports, vec![80, 443, 8080, 8081, 8082]);
        // 重复端口去重
        let dup = parse_ports("80,80,80").unwrap();
        assert_eq!(dup, vec![80]);
    }

    #[test]
    fn parse_ports_errors() {
        assert!(parse_ports("").is_err());
        assert!(parse_ports("80-70").is_err());
        assert!(parse_ports("abc").is_err());
        assert!(parse_ports("80-70-60").is_err());
        assert!(parse_ports("1-2000").is_err());
    }

    #[test]
    fn scan_port_open_and_closed() {
        // 本地监听端口应开放
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let r = scan_port(Ipv4Addr::LOCALHOST, port, 1000);
        assert!(r.open);
        assert!(r.latency_ms.is_some());

        // 127.0.0.1 上未监听端口大概率关闭（connect 立即 RST）
        let closed = scan_port(Ipv4Addr::LOCALHOST, 1, 200);
        assert!(!closed.open);
    }
}
