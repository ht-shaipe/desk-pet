import { invoke } from "@tauri-apps/api/core";

/** 导出统一备份（收藏/日程/设置）到指定文件。 */
export const backupExport = (path: string) => invoke<void>("backup_export", { path });

/** 从备份文件恢复（恢复前自动快照当前数据库到 before-restore/）。 */
export const backupImport = (path: string) => invoke<void>("backup_import", { path });
