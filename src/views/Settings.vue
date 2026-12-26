<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { appExit, quicksearchToggle } from "@/api/system";
import { setShortcuts } from "@/api/settings";
import { backupExport, backupImport } from "@/api/backup";
import {
  embedBackfillCancel,
  embedBackfillStart,
  embedGetConfig,
  embedLocalDownloadCancel,
  embedLocalDownloadStart,
  embedSetConfig,
  embedStatus,
} from "@/api/embed";
import type {
  EmbedBackfillProgress,
  EmbedConfig,
  EmbedDownloadProgress,
  EmbedStatus,
} from "@/types";
import ShortcutRecorder from "@/components/ShortcutRecorder.vue";
import McpServerSettings from "@/components/settings/McpServerSettings.vue";
import { useConfigStore } from "@/stores/config";
import { useUiStore } from "@/stores/ui";
import { useUpdater } from "@/composables/useUpdater";

const { t } = useI18n();
const config = useConfigStore();
const ui = useUiStore();
const activeTab = ref(ui.settingsTab);
// 其它模块（如启动检查到更新）通过 ui.settingsTab 指定要打开的 tab
watch(
  () => ui.settingsTab,
  (tab) => {
    if (tab && tab !== activeTab.value) {
      activeTab.value = tab;
    }
  }
);
const autostart = ref(false);
const presetColors = ["#6366f1", "#7265e6", "#67c23a", "#e6a23c", "#f56c6c", "#00a2ae", "#eb2f96"];

async function onChangeAvatar() {
  const picked = await open({
    multiple: false,
    filters: [{ name: t("settings.avatarFilter"), extensions: ["png", "jpg", "jpeg", "gif", "webp", "bmp"] }],
  });
  if (typeof picked !== "string" || !picked) {
    return;
  }
  try {
    await config.changePetAvatar(picked);
    ElMessage.success(t("settings.avatarChanged"));
  } catch (e) {
    ElMessage.error(t("settings.avatarFail", { err: String(e) }));
  }
}

async function onResetAvatar() {
  await config.resetPetAvatarConfig();
  ElMessage.success(t("settings.avatarResetOk"));
}

const themeModel = computed({
  get: () => config.settings.theme ?? "auto",
  set: (val: string) => void config.setTheme(val),
});

const spriteSizeModel = computed({
  get: () => config.settings.sprite_size ?? 48,
  set: (val: number | number[]) => void config.setSpriteSize(Array.isArray(val) ? val[0] : val),
});

const uiScaleModel = computed({
  get: () => config.settings.ui_scale ?? 100,
  set: (val: number | number[]) => void config.setUiScale(Array.isArray(val) ? val[0] : val),
});

const accentModel = computed({
  get: () => config.settings.accent_color ?? "#6366f1",
  set: (val: string | null) => void config.setAccentColor(val),
});

onMounted(async () => {
  try {
    autostart.value = await isEnabled();
  } catch {
    autostart.value = false;
  }
  appNameModel.value = config.settings.app_name ?? "";
  try {
    const { getVersion } = await import("@tauri-apps/api/app");
    version.value = await getVersion();
  } catch {
    version.value = "?";
  }
});

async function onAlwaysOnTop(val: string | number | boolean) {
  await config.setAlwaysOnTop(Boolean(val));
}

async function onHideOnFullscreen(val: string | number | boolean) {
  await config.setHideOnFullscreen(Boolean(val));
}

async function onLocaleChange(val: string | number | boolean) {
  await config.setLocale(String(val));
}

async function onAppNameChange() {
  const name = (appNameModel.value ?? "").trim();
  if (!name || name === config.settings.app_name) {
    appNameModel.value = config.settings.app_name ?? "";
    return;
  }
  await config.setAppName(name);
  ElMessage.success(t("settings.appNameOk"));
}

const appNameModel = ref("");

const updater = useUpdater();
const version = ref("...");
const updateBtnDisabled = computed(
  () => updater.status.value === "checking" || updater.status.value === "downloading"
);

/** 检查更新按钮文案状态 */
const updateBtnText = computed(() => {
  switch (updater.status.value) {
    case "checking":
      return t("settings.updateChecking");
    case "downloading":
      return `${updater.downloadProgress.value}%`;
    case "ready":
      return t("settings.updateRestart");
    default:
      return t("settings.checkUpdate");
  }
});

async function onCheckUpdate() {
  if (updater.status.value === "ready") {
    await updater.relaunchApp();
    return;
  }
  if (updater.status.value === "checking" || updater.status.value === "downloading") {
    return;
  }
  const found = await updater.checkForUpdate();
  if (!found) {
    if (updater.status.value === "up-to-date") {
      ElMessage.success(t("settings.upToDate"));
    } else {
      ElMessage.error(t("settings.updateFail", { err: updater.errorMsg.value }));
    }
  } else {
    await updater.startUpdateFromNotification();
  }
}

/** 退出整个应用：确认后走 Rust 退出流程（清理 caffeinate 等后台资源，同状态浮层菜单）。 */
async function onQuitApp() {
  try {
    await ElMessageBox.confirm(t("settings.quitAppDesc"), t("settings.quitAppTitle"), {
      confirmButtonText: t("common.confirm"),
      cancelButtonText: t("common.cancel"),
      type: "warning",
    });
  } catch {
    return; // 用户取消
  }
  void appExit();
}

/* ---------- 统一备份 ---------- */
const backupBusy = ref(false);

async function onBackupExport() {
  try {
    const path = await saveDialog({
      defaultPath: `deskpet-backup-${new Date().toISOString().slice(0, 10)}.json`,
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!path) {
      return;
    }
    backupBusy.value = true;
    await backupExport(path);
    ElMessage.success(t("settings.backupDone"));
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    backupBusy.value = false;
  }
}

async function onBackupRestore() {
  try {
    const picked = await open({
      multiple: false,
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (typeof picked !== "string" || !picked) {
      return;
    }
    try {
      await ElMessageBox.confirm(t("settings.backupRestoreConfirm"), t("settings.backupRestore"), {
        confirmButtonText: t("common.confirm"),
        cancelButtonText: t("common.cancel"),
        type: "warning",
      });
    } catch {
      return;
    }
    backupBusy.value = true;
    await backupImport(picked);
    ElMessage.success(t("settings.backupRestoreDone"));
    setTimeout(() => window.location.reload(), 600);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    backupBusy.value = false;
  }
}

async function onAutostart(val: string | number | boolean) {
  try {
    if (Boolean(val)) {
      await enable();
    } else {
      await disable();
    }
    autostart.value = await isEnabled();
  } catch (e) {
    ElMessage.error(t("settings.autostartFail", { err: String(e) }));
  }
}

/* ---------- 全局快捷键自定义（ZTools 式） ---------- */

/** 平台默认快捷键（清空/恢复默认时用，与 Rust shortcut_cmds 常量一致）。
 * 须用 computed：setup 时 config.init 可能尚未完成，platform 检测是异步的。 */
const defaultPanelShortcut = "CmdOrCtrl+Shift+P";
const defaultSearchShortcut = computed(() =>
  config.platform === "macos" ? "Alt+Space" : "Alt+Z",
);

/** 空串 = 禁用；null = 默认。录制产出后先运行时注册，成功才落盘。 */
async function applyShortcuts(kind: "panel" | "search", value: string) {
  const panel = kind === "panel" ? value : (config.settings.shortcut_panel ?? "");
  const search = kind === "search" ? value : (config.settings.shortcut_search ?? "");
  try {
    await setShortcuts(panel, search);
    if (kind === "panel") {
      await config.setShortcutPanel(value || null);
    } else {
      await config.setShortcutSearch(value || null);
    }
    ElMessage.success(value ? t("settings.shortcutApplied") : t("settings.shortcutDisabledOk"));
  } catch (e) {
    ElMessage.error(t("settings.shortcutApplyFail", { err: String(e) }));
  }
}

/** 恢复两个快捷键为平台默认值。 */
async function resetShortcuts() {
  try {
    await setShortcuts(defaultPanelShortcut, defaultSearchShortcut.value);
    await config.setShortcutPanel(defaultPanelShortcut);
    await config.setShortcutSearch(defaultSearchShortcut.value);
    ElMessage.success(t("settings.shortcutApplied"));
  } catch (e) {
    ElMessage.error(t("settings.shortcutApplyFail", { err: String(e) }));
  }
}

/* ---------- 语义搜索 ---------- */

const DEFAULT_EMBED_CFG: EmbedConfig = {
  source: "off",
  api_base_url: "",
  api_key: "",
  api_model: "",
  download_base: null,
};

const embedCfg = ref<EmbedConfig>({ ...DEFAULT_EMBED_CFG });
const embedStat = ref<EmbedStatus | null>(null);
const embedSaving = ref(false);
/** 模型下载（0-100；下载中才有意义） */
const downloadPct = ref(0);
const downloadFile = ref("");
const downloadRunning = ref(false);
/** 向量化进度 */
const backfillDone = ref(0);
const backfillTotal = ref(0);
const backfillRunning = ref(false);
let embedUnlisteners: UnlistenFn[] = [];

async function refreshEmbedStatus() {
  try {
    embedStat.value = await embedStatus();
    downloadRunning.value = embedStat.value.downloadRunning;
    backfillRunning.value = embedStat.value.backfillRunning;
  } catch {
    embedStat.value = null;
  }
}

/** 保存语义搜索配置并立即生效（Rust 侧持久化 + 增量向量化）。 */
async function saveEmbedConfig() {
  embedSaving.value = true;
  try {
    const cfg: EmbedConfig = { ...embedCfg.value };
    await embedSetConfig(cfg);
    // 同步前端设置快照，防止后续整存 settings 时用旧值覆盖 Rust 侧配置
    config.settings.embed = cfg;
    ElMessage.success(t("settings.embedSaved"));
    await refreshEmbedStatus();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    embedSaving.value = false;
  }
}

async function startModelDownload() {
  try {
    const r = await embedLocalDownloadStart();
    // 命令返回即已受理：立即切下载中状态，不等首个进度事件，避免无反馈期间被重复点击
    downloadRunning.value = true;
    downloadPct.value = 0;
    if (r.started) {
      ElMessage.success(t("settings.embedDownloadStarted"));
    } else {
      ElMessage.info(t("settings.embedDownloadAlreadyRunning"));
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function cancelModelDownload() {
  try {
    await embedLocalDownloadCancel();
  } catch {
    // 忽略
  }
}

async function startBackfill() {
  try {
    await embedBackfillStart();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function cancelBackfill() {
  try {
    await embedBackfillCancel();
  } catch {
    // 忽略
  }
}

onMounted(async () => {
  try {
    embedCfg.value = { ...DEFAULT_EMBED_CFG, ...(await embedGetConfig()) };
  } catch {
    embedCfg.value = { ...DEFAULT_EMBED_CFG };
  }
  await refreshEmbedStatus();
  embedUnlisteners.push(
    await listen<EmbedDownloadProgress>("embed://download-progress", (e) => {
      const p = e.payload;
      if (p.finished) {
        downloadRunning.value = false;
        downloadPct.value = 0;
        if (p.error) {
          ElMessage.error(p.error);
        } else {
          ElMessage.success(t("settings.embedModelReady"));
        }
        void refreshEmbedStatus();
      } else {
        downloadRunning.value = true;
        downloadFile.value = p.file;
        downloadPct.value = p.total > 0 ? Math.round((p.downloaded / p.total) * 100) : 0;
      }
    }),
  );
  embedUnlisteners.push(
    await listen<EmbedBackfillProgress>("embed://backfill-progress", (e) => {
      const p = e.payload;
      if (p.finished) {
        backfillRunning.value = false;
        if (p.error) {
          ElMessage.error(p.error);
        } else {
          ElMessage.success(t("settings.embedBackfillDone"));
        }
        void refreshEmbedStatus();
      } else {
        backfillRunning.value = true;
        backfillDone.value = p.done;
        backfillTotal.value = p.total;
      }
    }),
  );
});

onUnmounted(() => {
  for (const fn of embedUnlisteners) {
    fn();
  }
  embedUnlisteners = [];
});
</script>

<template>
  <div class="view-root">
    <!-- <div class="view-toolbar">
      <span class="toolbar-title">{{ t("settings.title") }}</span>
    </div> -->
    <el-tabs
      v-model="activeTab"
      class="flex-1 min-h-0 flex flex-col [&_.el-tabs\_\_header]:mx-2 [&_.el-tabs\_\_header]:mb-2 [&_.el-tabs\_\_content]:flex-1 [&_.el-tabs\_\_content]:min-h-0 [&_.el-tab-pane]:h-full"
    >
      <el-tab-pane :label="t('settings.groupGeneral')" name="general">
        <el-scrollbar class="view-scroll">
          <div class="py-1.5 px-0.5">
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.appName") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.appNameDesc") }}</div>
              </div>
              <el-input
                v-model="appNameModel"
                size="small"
                maxlength="24"
                class="w-[150px]"
                :placeholder="config.settings.app_name ?? 'Desk Pet'"
                @change="onAppNameChange"
              />
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.lang") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.langDesc") }}</div>
              </div>
              <el-select
                :model-value="config.settings.locale"
                size="small"
                style="width: 120px"
                @change="onLocaleChange"
              >
                <el-option label="中文" value="zh-CN" />
                <el-option label="English" value="en" />
              </el-select>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.alwaysOnTop") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.alwaysOnTopDesc") }}</div>
              </div>
              <el-switch
                :model-value="config.settings.always_on_top"
                @change="onAlwaysOnTop"
              />
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.hideOnFullscreen") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.hideOnFullscreenDesc") }}</div>
              </div>
              <el-switch
                :model-value="config.settings.hide_on_fullscreen === true"
                @change="onHideOnFullscreen"
              />
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.autostart") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.autostartDesc") }}</div>
              </div>
              <el-switch v-model="autostart" @change="onAutostart" />
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.shortcutPanel") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.shortcutPanelDesc") }}</div>
              </div>
              <div class="flex items-center gap-1.5">
                <el-button size="small" text @click="resetShortcuts">
                  {{ t("settings.shortcutReset") }}
                </el-button>
                <ShortcutRecorder
                  :model-value="config.settings.shortcut_panel ?? ''"
                  :platform="config.platform"
                  @update:model-value="(v: string) => applyShortcuts('panel', v)"
                />
                <el-button
                  v-if="config.settings.shortcut_panel"
                  size="small"
                  text
                  @click="applyShortcuts('panel', '')"
                >
                  {{ t("settings.shortcutClear") }}
                </el-button>
              </div>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.shortcutSearch") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.shortcutSearchDesc") }}</div>
              </div>
              <div class="flex items-center gap-1.5">
                <ShortcutRecorder
                  :model-value="config.settings.shortcut_search ?? ''"
                  :platform="config.platform"
                  @update:model-value="(v: string) => applyShortcuts('search', v)"
                />
                <el-button
                  v-if="config.settings.shortcut_search"
                  size="small"
                  text
                  @click="applyShortcuts('search', '')"
                >
                  {{ t("settings.shortcutClear") }}
                </el-button>
                <el-button size="small" @click="quicksearchToggle">
                  {{ t("settings.shortcutTest") }}
                </el-button>
              </div>
            </div>
            <div
              v-if="config.platform === 'macos'"
              class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg"
            >
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.dock") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.dockDesc") }}</div>
              </div>
              <el-switch
                :model-value="config.settings.show_dock ?? true"
                @change="(v: string | number | boolean) => config.setShowDock(Boolean(v))"
              />
            </div>
          </div>
        </el-scrollbar>
      </el-tab-pane>
      <el-tab-pane :label="t('settings.groupSearch')" name="search">
        <el-scrollbar class="view-scroll">
          <div class="py-1.5 px-0.5">
            <div class="px-2.5 py-2">
              <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.embedTitle") }}</div>
              <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.embedDesc") }}</div>
            </div>
            <div class="h-px my-1 bg-dp-divider" />
            <div class="px-2.5 py-3">
              <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.embedSource") }}</div>
              <el-radio-group v-model="embedCfg.source" size="small" class="mt-2">
                <el-radio-button value="off">{{ t("settings.embedOff") }}</el-radio-button>
                <el-radio-button value="api">{{ t("settings.embedApi") }}</el-radio-button>
                <el-radio-button value="local">{{ t("settings.embedLocal") }}</el-radio-button>
              </el-radio-group>
            </div>
            <div v-if="embedCfg.source === 'api'" class="px-2.5 pb-3 space-y-2">
              <div>
                <div class="text-xs text-dp-secondary mb-1">{{ t("settings.embedApiUrl") }}</div>
                <el-input v-model="embedCfg.api_base_url" size="small" :placeholder="t('settings.embedApiUrlPh')" clearable />
              </div>
              <div>
                <div class="text-xs text-dp-secondary mb-1">{{ t("settings.embedApiKey") }}</div>
                <el-input v-model="embedCfg.api_key" size="small" type="password" show-password clearable />
              </div>
              <div>
                <div class="text-xs text-dp-secondary mb-1">{{ t("settings.embedApiModel") }}</div>
                <el-input v-model="embedCfg.api_model" size="small" placeholder="text-embedding-3-small" clearable />
              </div>
            </div>
            <div v-else-if="embedCfg.source === 'local'" class="px-2.5 pb-3">
              <template v-if="embedStat?.localModelReady">
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-secondary">{{ t("settings.embedModelReadyOk") }}</span>
                </div>
                <div class="mt-1.5">
                  <div class="text-xs text-dp-secondary mb-0.5">{{ t("settings.embedModelPath") }}</div>
                  <div class="text-xs text-dp-tertiary break-all leading-5">{{ embedStat?.localModelDir ?? "-" }}</div>
                </div>
              </template>
              <template v-else>
                <div class="flex items-center gap-2">
                  <template v-if="downloadRunning">
                    <span class="text-xs text-dp-secondary mr-auto">
                      {{ t("settings.embedDownloading", { pct: downloadPct }) }}
                    </span>
                    <el-button size="small" text @click="cancelModelDownload">
                      {{ t("common.cancel") }}
                    </el-button>
                  </template>
                  <template v-else>
                    <span class="text-xs text-dp-secondary mr-auto">{{ t("settings.embedModelMissing") }}</span>
                    <el-button size="small" @click="startModelDownload">
                      {{ t("settings.embedDownloadBtn") }}
                    </el-button>
                  </template>
                </div>
                <div v-if="downloadRunning" class="mt-2">
                  <el-progress :percentage="downloadPct" :stroke-width="6" :show-text="false" />
                </div>
                <div class="mt-2">
                  <div class="text-xs text-dp-secondary mb-1">{{ t("settings.embedMirror") }}</div>
                  <el-input v-model="embedCfg.download_base" size="small" :placeholder="t('settings.embedMirrorPh')" clearable />
                </div>
              </template>
            </div>
            <div v-if="embedCfg.source !== 'off'" class="px-2.5 py-2 flex justify-end">
              <el-button size="small" type="primary" :loading="embedSaving" @click="saveEmbedConfig">
                {{ t("settings.embedSave") }}
              </el-button>
            </div>
            <div v-if="embedStat && embedStat.source !== 'off'" class="h-px my-1 bg-dp-divider" />
            <div v-if="embedStat && embedStat.source !== 'off'" class="px-2.5 py-3">
              <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.embedStatusTitle") }}</div>
              <div class="text-xs text-dp-tertiary mt-1 leading-5">
                {{ t("settings.embedStatusInfo", { n: embedStat.cached, d: embedStat.dims }) }}
              </div>
              <div class="mt-2 flex items-center gap-2">
                <template v-if="backfillRunning">
                  <span class="text-xs text-dp-secondary mr-auto">
                    {{ t("settings.embedBackfilling", { d: backfillDone, n: backfillTotal }) }}
                  </span>
                  <el-button size="small" text @click="cancelBackfill">
                    {{ t("common.cancel") }}
                  </el-button>
                </template>
                <template v-else>
                  <span class="text-xs text-dp-tertiary mr-auto truncate max-w-[160px]">{{ embedStat.modelLabel }}</span>
                  <el-button size="small" @click="startBackfill">
                    {{ t("settings.embedBackfillNow") }}
                  </el-button>
                </template>
              </div>
              <div v-if="backfillRunning && backfillTotal > 0" class="mt-2">
                <el-progress
                  :percentage="Math.round((backfillDone / backfillTotal) * 100)"
                  :stroke-width="6"
                  :show-text="false"
                />
              </div>
            </div>
            <!-- 内置 MCP 服务端开关（AI 客户端只读查询系统状态） -->
            <div class="h-px my-1 bg-dp-divider" />
            <McpServerSettings />
          </div>
        </el-scrollbar>
      </el-tab-pane>
      <el-tab-pane :label="t('settings.groupAppearance')" name="appearance">
        <el-scrollbar class="view-scroll">
          <div class="py-1.5 px-0.5">
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.theme") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.themeDesc") }}</div>
              </div>
              <el-select v-model="themeModel" size="small" style="width: 120px">
                <el-option :label="t('settings.themeAuto')" value="auto" />
                <el-option :label="t('settings.themeLight')" value="light" />
                <el-option :label="t('settings.themeDark')" value="dark" />
              </el-select>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.avatar") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.avatarDesc") }}</div>
              </div>
              <div class="flex items-center gap-2">
                <el-button size="small" @click="onChangeAvatar">{{ t("settings.avatarChange") }}</el-button>
                <el-button
                  v-if="config.settings.pet_avatar"
                  size="small"
                  text
                  @click="onResetAvatar"
                >
                  {{ t("settings.avatarReset") }}
                </el-button>
              </div>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.accent") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.accentDesc") }}</div>
              </div>
              <div class="flex items-center gap-2">
                <el-color-picker v-model="accentModel" size="small" :predefine="presetColors" />
                <el-button
                  v-if="config.settings.accent_color"
                  size="small"
                  text
                  @click="accentModel = null"
                >
                  {{ t("settings.accentReset") }}
                </el-button>
              </div>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.spriteSize") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.spriteSizeDesc") }}</div>
              </div>
              <el-slider
                v-model="spriteSizeModel"
                :min="32"
                :max="96"
                :step="2"
                size="small"
                style="width: 130px; --el-slider-height: 16px"
              />
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.uiScale") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.uiScaleDesc") }}</div>
              </div>
              <div class="flex items-center gap-2">
                <span class="text-xs text-dp-secondary w-[34px] text-right">{{ uiScaleModel }}%</span>
                <el-slider
                  v-model="uiScaleModel"
                  :min="80"
                  :max="150"
                  :step="5"
                  size="small"
                  style="width: 110px; --el-slider-height: 16px"
                />
                <el-button
                  v-if="uiScaleModel !== 100"
                  size="small"
                  text
                  @click="uiScaleModel = 100"
                >
                  {{ t("settings.uiScaleReset") }}
                </el-button>
              </div>
            </div>
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.petClock") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.petClockDesc") }}</div>
              </div>
              <el-switch
                :model-value="config.settings.pet_clock ?? true"
                @change="(v: string | number | boolean) => config.setPetClock(Boolean(v))"
              />
            </div>
          </div>
        </el-scrollbar>
      </el-tab-pane>
      <el-tab-pane :label="t('settings.groupAbout')" name="about">
        <el-scrollbar class="view-scroll">
          <div class="py-1.5 px-0.5">
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.about") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">Desk Pet v{{ version }} · {{ config.platform || "..." }}</div>
              </div>
              <el-button size="small" :disabled="updateBtnDisabled" @click="onCheckUpdate">
                {{ updateBtnText }}
              </el-button>
            </div>
            <div class="h-px my-1 bg-dp-divider" />
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.backup") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.backupDesc") }}</div>
              </div>
              <el-button size="small" :loading="backupBusy" @click="onBackupExport">
                {{ t("settings.backupExport") }}
              </el-button>
              <el-button size="small" plain :loading="backupBusy" @click="onBackupRestore">
                {{ t("settings.backupRestore") }}
              </el-button>
            </div>
            <div class="h-px my-1 bg-dp-divider" />
            <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
              <div class="mr-auto">
                <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.quitApp") }}</div>
                <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.quitAppDesc") }}</div>
              </div>
              <el-button size="small" type="danger" plain @click="onQuitApp">
                {{ t("settings.quitApp") }}
              </el-button>
            </div>
          </div>
        </el-scrollbar>
      </el-tab-pane>
    </el-tabs>
  </div>
</template>
