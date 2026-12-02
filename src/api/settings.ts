import { invoke } from "@tauri-apps/api/core";
import type { AppSettings } from "@/types";

export const getSettings = () => invoke<AppSettings>("get_settings");
export const saveSettings = (settings: AppSettings) => invoke<void>("save_settings", { settings });
/** 运行时热更新全局快捷键（panel/search 传空串禁用；持久化由前端 settings 保存负责）。 */
export const setShortcuts = (panel: string, search: string) =>
  invoke<void>("set_shortcuts", { panel, search });
export const setPetAvatar = (src: string) => invoke<string>("set_pet_avatar", { src });
export const resetPetAvatar = () => invoke<void>("reset_pet_avatar");
