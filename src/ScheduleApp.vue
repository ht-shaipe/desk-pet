<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { useI18n } from "vue-i18n";
import { Calendar, Plus, Sunny, TrendCharts } from "@element-plus/icons-vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setAppLocale } from "@/i18n";
import { getSettings } from "@/api/settings";
import { applyAccentColor, applyTheme } from "@/lib/theme";
import { startWindowResize, type ResizeDirection } from "@/lib/windowCtl";
import WindowHeader from "@/components/window/WindowHeader.vue";
import Schedule from "@/views/Schedule.vue";

const { t } = useI18n();

const SCHEDULE_MIN = { width: 460, height: 560 };

/** 主面板日历点击某天打开窗口时通过 URL `?date=YYYY-MM-DD` 传入初始日期 */
const initialDate = new URLSearchParams(location.search).get("date");

type ScheduleTab = "today" | "calendar" | "review";

/** 顶栏视图切换与新建入口（避免窗口内再叠一条重复标题的工具栏） */
const activeTab = ref<ScheduleTab>("today");
const newNonce = ref(0);
const tabs = computed(() => [
  { id: "today" as const, label: t("schedule.tabs.today"), icon: Sunny },
  { id: "calendar" as const, label: t("schedule.tabs.calendar"), icon: Calendar },
  { id: "review" as const, label: t("schedule.tabs.review"), icon: TrendCharts },
]);

async function syncAppearance() {
  try {
    const settings = await getSettings();
    applyTheme(settings.theme);
    applyAccentColor(settings.accent_color);
    if (settings.locale === "zh-CN" || settings.locale === "en") {
      setAppLocale(settings.locale);
    }
  } catch {
    // 读取失败时保持默认外观
  }
}

async function closeWindow() {
  try {
    await getCurrentWindow().close();
  } catch {
    // 窗口可能已被销毁
  }
}

function startResize(direction: ResizeDirection, event: PointerEvent) {
  startWindowResize(direction, event, SCHEDULE_MIN);
}

void syncAppearance();
window.addEventListener("focus", syncAppearance);
onBeforeUnmount(() => {
  window.removeEventListener("focus", syncAppearance);
});
</script>

<template>
  <div class="w-screen h-screen panel-bg text-dp-primary overflow-hidden select-none flex flex-col">
    <WindowHeader :title="t('schedule.title')" :icon="Calendar" @close="closeWindow">
      <div class="ml-2 flex items-center gap-0.5 rounded-dp-md bg-dp-btn-bg p-0.5">
        <button
          v-for="tab in tabs"
          :key="tab.id"
          type="button"
          class="inline-flex items-center gap-1 rounded-dp-sm px-2 py-1 text-[12px] transition-dp focus-ring"
          :class="activeTab === tab.id
            ? 'bg-dp-card-bg font-medium text-dp-primary shadow-dp-card'
            : 'text-dp-tertiary hover:text-dp-secondary'"
          @click="activeTab = tab.id"
        >
          <el-icon :size="12"><component :is="tab.icon" /></el-icon>
          {{ tab.label }}
        </button>
      </div>
      <template #actions>
        <el-button size="small" type="primary" :icon="Plus" @click="newNonce += 1">
          {{ t("schedule.new") }}
        </el-button>
      </template>
    </WindowHeader>

    <div class="flex-1 min-h-0">
      <Schedule :initial-date="initialDate" v-model:tab="activeTab" :new-nonce="newNonce" />
    </div>

    <!-- resize 手柄 -->
    <div class="rs-hint left-0 right-0 top-0 h-[5px] cursor-ns-resize" @pointerdown.prevent="startResize('North', $event)" />
    <div class="rs-hint left-0 right-0 bottom-0 h-[5px] cursor-ns-resize" @pointerdown.prevent="startResize('South', $event)" />
    <div class="rs-hint bottom-0 left-0 top-0 w-[5px] cursor-ew-resize" @pointerdown.prevent="startResize('West', $event)" />
    <div class="rs-hint bottom-0 right-0 top-0 w-[5px] cursor-ew-resize" @pointerdown.prevent="startResize('East', $event)" />
    <div class="rs-hint left-0 top-0 h-[18px] w-[18px] cursor-nwse-resize" @pointerdown.prevent="startResize('NorthWest', $event)" />
    <div class="rs-hint right-0 top-0 h-[18px] w-[18px] cursor-nesw-resize" @pointerdown.prevent="startResize('NorthEast', $event)" />
    <div class="rs-hint bottom-0 left-0 h-[18px] w-[18px] cursor-nesw-resize" @pointerdown.prevent="startResize('SouthWest', $event)" />
    <div class="rs-hint bottom-0 right-0 h-[18px] w-[18px] cursor-nwse-resize" @pointerdown.prevent="startResize('SouthEast', $event)" />
  </div>
</template>
