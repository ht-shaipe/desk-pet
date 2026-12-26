import { invoke } from "@tauri-apps/api/core";
import type { ShelfItem } from "@/types";

export const shelfList = () => invoke<ShelfItem[]>("shelf_list");
export const shelfAdd = (paths: string[]) => invoke<ShelfItem[]>("shelf_add", { paths });
export const shelfRemove = (id: number) => invoke<void>("shelf_remove", { id });
export const shelfClear = () => invoke<void>("shelf_clear");
export const shelfOpen = (path: string) => invoke<void>("shelf_open", { path });
/** 空格预览：macOS Quick Look，其他平台回退默认打开。 */
export const previewPath = (path: string) => invoke<void>("preview_path", { path });
/** 把文件引用放到剪贴板（拖拽导出的实用替代，Finder 里 ⌘V 可粘贴）。 */
export const copyFileToClipboard = (path: string) =>
  invoke<void>("copy_file_to_clipboard", { path });
