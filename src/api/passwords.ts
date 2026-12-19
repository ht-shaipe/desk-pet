import { invoke } from "@tauri-apps/api/core";
import type { PasswordEntry } from "@/types";

export const listPasswords = () => invoke<PasswordEntry[]>("list_passwords");

export const upsertPassword = (entry: PasswordEntry) =>
  invoke<PasswordEntry>("upsert_password", { entry });

export const deletePassword = (id: string) => invoke<number>("delete_password", { id });

export const renamePasswordCategory = (old: string, newCategory: string) =>
  invoke<number>("rename_password_category", { old, new: newCategory });

/** 删除分类：条目迁回默认分类。 */
export const deletePasswordCategory = (name: string) =>
  invoke<number>("delete_password_category", { name });

/** 复制密码：不进剪贴板历史，ttlMs 毫秒后剪贴板内容未变则自动清空。 */
export const copyPasswordSecret = (text: string, ttlMs: number) =>
  invoke<void>("copy_password_secret", { text, ttlMs });

/** 导出全部密码为加密备份 JSON（口令 PBKDF2 + AES-256-GCM，前端拿不到明文）。 */
export const exportPasswords = (passphrase: string) =>
  invoke<string>("export_passwords", { passphrase });

/** 解析加密备份并导入（错误口令报错），返回导入条数。 */
export const importPasswords = (content: string, passphrase: string) =>
  invoke<number>("import_passwords", { content, passphrase });

/** 导入 Chrome/Edge 密码 CSV，返回导入条数。 */
export const importPasswordsCsv = (content: string) =>
  invoke<number>("import_passwords_csv", { content });

/** 读取用户通过文件对话框选择的导入文件（限 16MB）。 */
export const readPasswordImportFile = (path: string) =>
  invoke<string>("read_password_import_file", { path });

/** 写出加密备份。 */
export const writePasswordExportFile = (path: string, content: string) =>
  invoke<void>("write_password_export_file", { path, content });
