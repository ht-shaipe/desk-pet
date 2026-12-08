import { invoke } from "@tauri-apps/api/core";

/** 内置 MCP 服务端状态（设置页「AI 接入」区块） */
export interface McpBuiltinStatus {
  enabled: boolean;
  /** desk-pet-mcp 绝对路径（不存在为空串） */
  binaryPath: string;
}

/** 查询内置 MCP 服务端状态（开关 + 二进制路径） */
export const mcpBuiltinStatus = () =>
  invoke<McpBuiltinStatus>("mcp_builtin_status");

/** 设置内置服务端开关（写 settings 的 mcp_server_enabled），返回写入后的值 */
export const mcpBuiltinSetEnabled = (enabled: boolean) =>
  invoke<boolean>("mcp_builtin_set_enabled", { enabled });
