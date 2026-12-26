import { invoke } from "@tauri-apps/api/core";
import type {
  ImageDetail,
  ImageDirInfo,
  ImageDupGroup,
  ImagePage,
  ImageQueryDto,
  ImageSavedView,
  ImageTagInfo,
} from "@/types";

export const imagesOpen = (view?: string) =>
  invoke<boolean>("images_open", { view: view ?? null });
export const imagesAddDir = (path: string) =>
  invoke<ImageDirInfo>("images_add_dir", { path });
export const imagesListDirs = () => invoke<ImageDirInfo[]>("images_list_dirs");
export const imagesRemoveDir = (id: number) => invoke<void>("images_remove_dir", { id });
export const imagesScanStart = (dirId: number) => invoke<void>("images_scan_start", { dirId });
export const imagesTaskCancel = (taskKey: number) =>
  invoke<void>("images_task_cancel", { taskKey });
export const imagesQuery = (query: ImageQueryDto) => invoke<ImagePage>("images_query", { query });
export const imagesDetail = (id: number) => invoke<ImageDetail | null>("images_detail", { id });
export const imagesSetFav = (id: number, fav: boolean) =>
  invoke<void>("images_set_fav", { id, fav });
export const imagesDeleteItem = (id: number) => invoke<void>("images_delete_item", { id });
export const imagesOpenPath = (path: string) => invoke<void>("images_open_path", { path });
export const imagesRevealPath = (path: string) => invoke<void>("reveal_path", { path });

export const imagesListTags = () => invoke<ImageTagInfo[]>("images_list_tags");
export const imagesItemTagPairs = () =>
  invoke<{ itemId: number; tagId: number }[]>("images_item_tag_pairs");
export const imagesAddTag = (name: string, color: string, parentId = 0) =>
  invoke<ImageTagInfo>("images_add_tag", { name, color, parentId });
export const imagesRenameTag = (id: number, name: string, color: string, parentId = 0) =>
  invoke<void>("images_rename_tag", { id, name, color, parentId });
export const imagesDeleteTag = (id: number) => invoke<void>("images_delete_tag", { id });
export const imagesSetItemTag = (itemId: number, tagId: number, on: boolean) =>
  invoke<void>("images_set_item_tag", { itemId, tagId, on });

export const imagesListSavedViews = () => invoke<ImageSavedView[]>("images_list_saved_views");
export const imagesAddSavedView = (name: string, query: string) =>
  invoke<ImageSavedView>("images_add_saved_view", { name, query });
export const imagesDeleteSavedView = (id: number) =>
  invoke<void>("images_delete_saved_view", { id });

export const imagesDedupStart = () => invoke<void>("images_dedup_start");
export const imagesDupGroups = () => invoke<ImageDupGroup[]>("images_dup_groups");
export const imagesDeletePaths = (paths: string[], ids: number[]) =>
  invoke<void>("images_delete_paths", { paths, ids });

const IS_WIN = navigator.userAgent.includes("Windows");

/** img:// 自定义协议地址(Windows 经 http://img.localhost 代理,其余平台直接 scheme)。
 *  thumb=网格缩略图, preview=查看器预览, full=原图；v 参数取文件 mtime/缓存版本。 */
export function imgSrc(kind: "thumb" | "preview" | "full", id: number, v: number | string): string {
  const base = IS_WIN ? `http://img.localhost/${kind}/${id}` : `img://localhost/${kind}/${id}`;
  return `${base}?v=${v}`;
}

export const imagesPhashStart = () => invoke<void>("images_phash_start");

export const imagesSimilarGroups = (threshold?: number) =>
  invoke<ImageDupGroup[]>("images_similar_groups", { threshold: threshold ?? 8 });
