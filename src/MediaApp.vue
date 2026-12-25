<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { useI18n } from "vue-i18n";
import { VideoCamera } from "@element-plus/icons-vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setAppLocale } from "@/i18n";
import { getSettings } from "@/api/settings";
import { applyAccentColor, applyTheme } from "@/lib/theme";
import { startWindowResize, type ResizeDirection } from "@/lib/windowCtl";
import WindowHeader from "@/components/window/WindowHeader.vue";
import VideoTab from "@/components/media/VideoTab.vue";
import SpeechTab from "@/components/media/SpeechTab.vue";

const { t } = useI18n();

const MEDIA_MIN = { width: 760, height: 540 };

/* ---------- 外观同步 ---------- */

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

/** 当前激活标签:video / speech */
const activeTab = ref("video");

/* ---------- 窗口控制 ---------- */

async function closeWindow() {
  try {
    await getCurrentWindow().close();
  } catch {
    // 窗口可能已被销毁
  }
}

function startResize(direction: ResizeDirection, event: PointerEvent) {
  startWindowResize(direction, event, MEDIA_MIN);
}

void syncAppearance();
// 聚焦时重读设置:系统亮暗切换或主窗口改主题后,本窗口打开期间无法被动收到通知
window.addEventListener("focus", syncAppearance);
onBeforeUnmount(() => {
  window.removeEventListener("focus", syncAppearance);
});
</script>

<template>
  <div class="w-screen h-screen bg-[var(--el-bg-color)] text-dp-primary overflow-hidden select-none flex flex-col">
    <!-- 顶栏(拖拽区) -->
    <WindowHeader :title="t('media.title')" :icon="VideoCamera" @close="closeWindow" />

    <el-scrollbar class="flex-1 min-h-0 view-scroll">
      <div class="max-w-[860px] mx-auto px-4 py-3.5 flex flex-col gap-3">
        <!-- 标签页:视频处理 / 语音处理;环境检测与安装在各标签内 -->
        <el-tabs v-model="activeTab" class="media-tabs">
          <el-tab-pane name="video">
            <template #label>
              <span class="text-[13px]">{{ t("media.tabVideo") }}</span>
            </template>
            <VideoTab />
          </el-tab-pane>
          <el-tab-pane name="speech" lazy>
            <template #label>
              <span class="text-[13px]">{{ t("media.tabSpeech") }}</span>
            </template>
            <SpeechTab />
          </el-tab-pane>
        </el-tabs>
      </div>
    </el-scrollbar>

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
