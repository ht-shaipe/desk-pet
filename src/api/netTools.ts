import { invoke } from "@tauri-apps/api/core";

/** 占用某文件/目录的进程 */
export interface FileHolder {
  pid: number;
  /** 进程名（lsof COMMAND 列） */
  pname: string;
  /** 所属 `.app` 包路径；非应用进程为 null */
  bundle: string | null;
}

/** 一条网络连接 */
export interface PortConnection {
  pid: number;
  pname: string;
  /** "TCP" / "UDP" */
  proto: string;
  /** 本地地址（host:port） */
  local: string;
  /** 远程地址（未连接为空串） */
  remote: string;
  /** TCP 状态（LISTEN / ESTABLISHED / …；UDP 为空串） */
  state: string;
}

/** 按应用聚合的 CPU 占用（%）。`bundle` 为 `.app` 包路径。 */
export interface AppCpuTop {
  name: string;
  cpu: number;
  bundle: string | null;
}

/** 扫描目标（IP × 端口展开后的组合） */
export interface PortScanTarget {
  ip: string;
  port: number;
}

/** 单目标扫描结果 */
export interface PortScanItem {
  ip: string;
  port: number;
  open: boolean;
  latency_ms: number | null;
}

/** 查询占用某文件/目录的进程 */
export const fileLockHolders = (path: string) =>
  invoke<FileHolder[]>("file_lock_holders", { path });

/** 查询网络连接；port 省略时返回全部 */
export const portConnections = (port: number | null = null) =>
  invoke<PortConnection[]>("port_connections", { port });

/** 结束进程（SIGTERM；系统进程后端拒绝） */
export const processTerminate = (pid: number) =>
  invoke<boolean>("process_terminate", { pid });

/** CPU 占用 Top 应用 */
export const appCpuTop = (limit = 10) =>
  invoke<AppCpuTop[]>("app_cpu_top", { limit });

/** 校验并展开扫描目标（IP 范围 × 端口列表；数量超限后端报错） */
export const portScanParse = (ipRange: string, portsStr: string) =>
  invoke<PortScanTarget[]>("port_scan_parse", { ipRange, portsStr });

/** 单目标 TCP connect 扫描（前端并发调度支持进度与取消） */
export const portScanSingle = (ip: string, port: number, timeoutMs: number) =>
  invoke<PortScanItem>("port_scan_single", { ip, port, timeoutMs });

/** 本机出口 IPv4（扫描页默认网段预填用） */
export const portScanLocalIp = () => invoke<string>("port_scan_local_ip");
