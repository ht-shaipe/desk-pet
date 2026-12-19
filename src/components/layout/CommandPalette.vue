<script setup lang="ts">
import type { Component } from "vue";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessageBox } from "element-plus";
import {
  ChatDotRound,
  CopyDocument,
  Delete,
  Fold,
  Grid,
  Key,
  Monitor,
  Moon,
  Refresh,
  RefreshLeft,
  Search,
  Setting,
  Star,
  Suitcase,
  Sunny,
  SwitchButton,
  Timer,
  User,
  VideoPause,
  VideoPlay,
} from "@element-plus/icons-vue";
import { useUiStore, type PanelView } from "@/stores/ui";
import { useConfigStore } from "@/stores/config";
import { usePomodoroStore } from "@/stores/pomodoro";
import { useClipboardStore } from "@/stores/clipboard";
import { TOOLBOX_TOOLS } from "@/components/toolbox/registry";
import { appExit, quicksearchToggle } from "@/api/system";

const ui = useUiStore();
const config = useConfigStore();
const pomodoro = usePomodoroStore();
const clipboard = useClipboardStore();
const { t } = useI18n();

/** 命令面板里一条可执行命令。keywords 仅供检索（含中英别名），不展示。 */
interface PaletteCommand {
  id: string;
  groupKey: string;
  label: string;
  keywords: string;
  icon: Component;
  danger?: boolean;
  run: () => void | Promise<void>;
}

const query = ref("");
const highlight = ref(0);
const inputRef = ref<HTMLInputElement | null>(null);
const listRef = ref<HTMLDivElement | null>(null);

const viewDefs: Array<{ view: PanelView; tabKey: string; icon: Component }> = [
  { view: "chat", tabKey: "tabs.chat", icon: ChatDotRound },
  { view: "clipboard", tabKey: "tabs.clipboard", icon: CopyDocument },
  { view: "stash", tabKey: "tabs.stash", icon: Star },
  { view: "passwords", tabKey: "tabs.passwords", icon: Key },
  { view: "toolbox", tabKey: "tabs.toolbox", icon: Suitcase },
  { view: "launcher", tabKey: "tabs.launcher", icon: Grid },
  { view: "pomodoro", tabKey: "tabs.pomodoro", icon: Timer },
  { view: "account", tabKey: "tabs.account", icon: User },
  { view: "settings", tabKey: "tabs.settings", icon: Setting },
];

const commands = computed<PaletteCommand[]>(() => {
  const list: PaletteCommand[] = [];
  for (const def of viewDefs) {
    list.push({
      id: `view:${def.view}`,
      groupKey: "palette.groups.view",
      label: t(def.tabKey),
      keywords: `${def.view} ${def.tabKey}`,
      icon: def.icon,
      run: () => ui.setActiveView(def.view),
    });
  }
  list.push({
    id: "action:collapse",
    groupKey: "palette.groups.panel",
    label: t("palette.actions.collapse"),
    keywords: "collapse fold 收起",
    icon: Fold,
    run: () => ui.collapse(),
  });
  const themes: Array<{ mode: "light" | "dark" | "auto"; key: string; icon: Component }> = [
    { mode: "light", key: "themeLight", icon: Sunny },
    { mode: "dark", key: "themeDark", icon: Moon },
    { mode: "auto", key: "themeAuto", icon: Monitor },
  ];
  for (const th of themes) {
    list.push({
      id: `theme:${th.mode}`,
      groupKey: "palette.groups.theme",
      label: t(`palette.actions.${th.key}`),
      keywords: `theme ${th.mode} 主题 外观`,
      icon: th.icon,
      run: () => void config.setTheme(th.mode),
    });
  }
  list.push(
    {
      id: "pomo:start",
      groupKey: "palette.groups.pomodoro",
      label: t("palette.actions.pomoStart"),
      keywords: "pomodoro focus start 番茄钟 专注 开始",
      icon: VideoPlay,
      run: () => pomodoro.start(),
    },
    {
      id: "pomo:pause",
      groupKey: "palette.groups.pomodoro",
      label: t("palette.actions.pomoPause"),
      keywords: "pomodoro pause 番茄钟 暂停",
      icon: VideoPause,
      run: () => pomodoro.pause(),
    },
    {
      id: "pomo:reset",
      groupKey: "palette.groups.pomodoro",
      label: t("palette.actions.pomoReset"),
      keywords: "pomodoro reset 番茄钟 重置",
      icon: RefreshLeft,
      run: () => pomodoro.reset(),
    },
    {
      id: "clipboard:clear",
      groupKey: "palette.groups.clipboard",
      label: t("palette.actions.clipboardClear"),
      keywords: "clipboard clear history 清空 剪贴板",
      icon: Delete,
      danger: true,
      run: async () => {
        try {
          await ElMessageBox.confirm(t("palette.confirmClear"), t("common.confirm"), {
            type: "warning",
            confirmButtonText: t("common.confirm"),
            cancelButtonText: t("common.cancel"),
          });
          await clipboard.clearAll();
        } catch {
          // 用户取消
        }
      },
    },
    {
      id: "app:quicksearch",
      groupKey: "palette.groups.app",
      label: t("palette.actions.quicksearch"),
      keywords: "quicksearch spotlight 快捷搜索 搜索",
      icon: Search,
      run: () => void quicksearchToggle(),
    },
  );
  for (const tool of TOOLBOX_TOOLS) {
    list.push({
      id: `tool:${tool.id}`,
      groupKey: "palette.groups.toolbox",
      label: t(tool.titleKey),
      keywords: `tool ${tool.id} 工具`,
      icon: tool.icon,
      run: () => ui.openToolboxTool(tool.id),
    });
  }
  list.push(
    {
      id: "app:update",
      groupKey: "palette.groups.app",
      label: t("palette.actions.checkUpdate"),
      keywords: "update check version 检查 更新 版本",
      icon: Refresh,
      run: () => {
        ui.settingsTab = "about";
        ui.setActiveView("settings");
      },
    },
    {
      id: "app:exit",
      groupKey: "palette.groups.app",
      label: t("palette.actions.exit"),
      keywords: "exit quit 退出",
      icon: SwitchButton,
      danger: true,
      run: async () => {
        try {
          await ElMessageBox.confirm(t("palette.confirmExit"), t("common.confirm"), {
            type: "warning",
            confirmButtonText: t("common.confirm"),
            cancelButtonText: t("common.cancel"),
          });
          await appExit();
        } catch {
          // 用户取消
        }
      },
    },
  );
  return list;
});

/** 过滤 + 简单排序：前缀命中 > 包含标签 > 关键词命中。 */
const filtered = computed<PaletteCommand[]>(() => {
  const q = query.value.trim().toLowerCase();
  const all = commands.value;
  if (!q) {
    return all;
  }
  const scored: Array<{ cmd: PaletteCommand; score: number }> = [];
  for (const cmd of all) {
    const label = cmd.label.toLowerCase();
    let score = -1;
    if (label.startsWith(q)) {
      score = 0;
    } else if (label.includes(q)) {
      score = 1;
    } else if (cmd.keywords.toLowerCase().includes(q)) {
      score = 2;
    }
    if (score >= 0) {
      scored.push({ cmd, score });
    }
  }
  scored.sort((a, b) => a.score - b.score);
  return scored.map((entry) => entry.cmd);
});

watch(filtered, () => {
  highlight.value = 0;
});

watch(
  () => ui.commandPaletteOpen,
  (open) => {
    if (open) {
      query.value = "";
      highlight.value = 0;
      void nextTick(() => inputRef.value?.focus());
    }
  },
);

function run(cmd: PaletteCommand) {
  ui.closeCommandPalette();
  void cmd.run();
}

function onInputKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    ui.closeCommandPalette();
    return;
  }
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const count = filtered.value.length;
    if (!count) {
      return;
    }
    highlight.value = e.key === "ArrowDown" ? (highlight.value + 1) % count : (highlight.value - 1 + count) % count;
    void nextTick(() => {
      listRef.value
        ?.querySelector(`[data-idx="${highlight.value}"]`)
        ?.scrollIntoView({ block: "nearest" });
    });
    return;
  }
  if (e.key === "Enter") {
    e.preventDefault();
    const cmd = filtered.value[highlight.value];
    if (cmd) {
      run(cmd);
    }
  }
}

/** Cmd/Ctrl+Shift+P 开关（仅展开态：折叠时面板不可见，交给其他全局入口）。 */
function onGlobalKeydown(e: KeyboardEvent) {
  if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.code === "KeyP") {
    if (!ui.expanded) {
      return;
    }
    e.preventDefault();
    ui.toggleCommandPalette();
  }
}

onMounted(() => {
  window.addEventListener("keydown", onGlobalKeydown);
});

onUnmounted(() => {
  window.removeEventListener("keydown", onGlobalKeydown);
});
</script>

<template>
  <div
    v-if="ui.commandPaletteOpen"
    class="absolute inset-0 z-40 flex justify-center pt-9 bg-black/25 backdrop-blur-[2px] animate-panel-in"
    @pointerdown.self="ui.closeCommandPalette()"
  >
    <div class="w-[86%] max-w-[420px] h-fit bg-dp-card-bg border border-dp-card-border rounded-xl shadow-dp-panel overflow-hidden">
      <div class="flex items-center gap-2 px-3 h-9 border-b border-dp-divider">
        <el-icon :size="13" class="text-dp-muted shrink-0"><Search /></el-icon>
        <input
          ref="inputRef"
          v-model="query"
          class="flex-1 min-w-0 bg-transparent outline-none text-[12px] text-dp-primary placeholder:text-dp-tertiary"
          :placeholder="t('palette.placeholder')"
          @keydown="onInputKeydown"
        />
        <span class="shrink-0 text-[10px] text-dp-tertiary tabular-nums">⌘⇧P</span>
      </div>
      <div ref="listRef" class="max-h-[300px] overflow-y-auto py-1">
        <button
          v-for="(cmd, i) in filtered"
          :key="cmd.id"
          :data-idx="i"
          class="w-full flex items-center gap-2.5 px-3 h-[30px] text-left cursor-pointer bg-transparent transition-[background] duration-100 [&:not(.active)]:hover:bg-dp-btn-bg"
          :class="i === highlight ? 'active bg-dp-btn-bg' : ''"
          @mouseenter="highlight = i"
          @click="run(cmd)"
        >
          <el-icon :size="13" class="shrink-0 text-dp-muted"><component :is="cmd.icon" /></el-icon>
          <span class="flex-1 min-w-0 truncate text-[11.5px]" :class="cmd.danger ? 'text-[var(--el-color-danger,#f56c6c)]' : 'text-dp-primary'">
            {{ cmd.label }}
          </span>
          <span class="shrink-0 text-[9.5px] text-dp-tertiary">{{ t(cmd.groupKey) }}</span>
        </button>
        <div v-if="!filtered.length" class="px-3 py-4 text-center text-[11px] text-dp-tertiary">
          {{ t("palette.empty") }}
        </div>
      </div>
      <div class="px-3 h-6 flex items-center border-t border-dp-divider text-[9.5px] text-dp-tertiary">
        {{ t("palette.hint") }}
      </div>
    </div>
  </div>
</template>
