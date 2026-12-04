import { invoke } from "@tauri-apps/api/core";
import type { EmbedConfig, EmbedDownloadStartResult, EmbedStatus, SemanticHit } from "@/types";

export const embedGetConfig = () => invoke<EmbedConfig>("embed_get_config");
export const embedSetConfig = (config: EmbedConfig) => invoke<void>("embed_set_config", { config });
export const embedStatus = () => invoke<EmbedStatus>("embed_status");
export const embedLocalDownloadStart = () => invoke<EmbedDownloadStartResult>("embed_local_download_start");
export const embedLocalDownloadCancel = () => invoke<void>("embed_local_download_cancel");
export const embedBackfillStart = () => invoke<void>("embed_backfill_start");
export const embedBackfillCancel = () => invoke<void>("embed_backfill_cancel");
export const embedSearch = (query: string, topK?: number) =>
  invoke<SemanticHit[]>("embed_search", { query, topK });
