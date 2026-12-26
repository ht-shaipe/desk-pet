<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import type { UnlistenFn } from "@tauri-apps/api/event";

import PetSprite from "@/components/pet/PetSprite.vue";
import PanelContainer from "@/components/layout/PanelContainer.vue";
import { useUiStore } from "@/stores/ui";
import { useConfigStore } from "@/stores/config";
import { usePomodoroStore } from "@/stores/pomodoro";
import { useClipboardStore } from "@/stores/clipboard";
import { useLauncherStore } from "@/stores/launcher";
import { useFavoritesStore } from "@/stores/favorites";
import {
  collapseWindow,
  expandWindow,
  rememberPanelSize,
  startWindowResize,
  syncPetWindowSize,
  type ResizeDirection,
} from "@/lib/windowCtl";
import { useUpdater } from "@/composables/useUpdater";
import { autoPullFavorites } from "@/composables/useStashCloud";
import { autoPullClipboard } from "@/composables/useClipboardCloud";
import { initChannelListeners } from "@/composables/useChannel";
import { channelStart } from "@/api/channel";

import { startScheduleReminder, stopScheduleReminder } from "@/composables/useScheduleReminder";

const ui = useUiStore();
const config = useConfigStore();
const pomo = usePomodoroStore();
const { t } = useI18n();
const win = getCurrentWindow();

// 日程提醒开关：主界面顶部可切换，watch 启停轮询
watch(
  () => ui.scheduleReminderEnabled,
  (enabled) => {
    if (enabled) {
      void startScheduleReminder();
    } else {
      stopScheduleReminder();
    }
  },
);

let unlistenMoved: UnlistenFn | undefined;
let unlistenResized: UnlistenFn | undefined;
let unlistenOpenView: UnlistenFn | undefined;
let unlistenTrashUnavailable: UnlistenFn | undefined;
/** 配置 init 完结后才允许 sprite watcher 驱动窗口几何（防与 initWindowPosition 竞态）。 */
let petGeomReady = false;

onMounted(() => {
  // 主窗口配置为 visible:false 启动：等首帧绘制完成再 show，避免透明窗首帧前的原生灰底闪现。
  // 兜底：macOS WKWebView 在窗口未显示时可能暂停 rAF（回调永不触发），超时后仍必须 show，
  // 否则主面板永远打不开。
  nextTick()
    .then(() => {
      const painted = new Promise<void>((resolve) => {
        requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
      });
      const timeout = new Promise<void>((resolve) => setTimeout(resolve, 400));
      return Promise.race([painted, timeout]);
    })
    .then(() => win.show())
    .catch(() => {
      win.show();
    });
  void useClipboardStore().init();
  void useLauncherStore().init();
  void useFavoritesStore().init().catch((err) => console.error("[favorites] init failed:", err));
  // app://open-view 深链（Rust main_open 唤起主窗口后发）：状态浮层等入口跳到指定视图/工具
  void listen<{ view?: string; tool?: string; tab?: string }>("app://open-view", (event) => {
    const { view, tool, tab } = event.payload;
    if (tool) {
      ui.openToolboxTool(tool);
    } else if (view) {
      if (view === "settings" && tab) {
        ui.settingsTab = tab;
      }
      ui.openView(view as Parameters<typeof ui.openView>[0]);
    }
  })
    .then((unlisten) => {
      unlistenOpenView = unlisten;
    })
    .catch(() => undefined);
  // 废纸篓不可读（缺少完全磁盘访问权限）：卸载残留提示无法工作，提示一次
  void listen("uninstall://trash-unavailable", () => {
    ElMessage.warning({ message: t("uninstall.trashUnavailable"), duration: 6000 });
  })
    .then((unlisten) => {
      unlistenTrashUnavailable = unlisten;
    })
    .catch(() => undefined);
  // 云同步开启时启动静默自动拉取：必须等 config.init() 载入开关/token 后再触发
  // （与收藏页开页共用 5 分钟节流，不会重复拉）
  // 启动静默检查更新 + 周期性检查；发现新版本时自动展开面板，直接打开设置-关于页处理下载
  const updater = useUpdater();
  updater.startPeriodicCheck();
  void updater
    .checkOnStartup(false)
    .then((hasUpdate) => {
      if (!hasUpdate) {
        return;
      }
      const version = updater.updateInfo.value?.version;
      // 用户忽略过的版本不再打扰（可在设置-关于手动更新）
      if (updater.isVersionSkipped(version)) {
        return;
      }
      if (ui.expanded) {
        ui.settingsTab = "about";
        ui.setActiveView("settings");
      } else {
        // 折叠态：独立更新弹窗承载提示与升级操作，不在小图标内渲染提示
        void updater.notifyUpdate();
      }
    })
    .catch(() => undefined);
  const configInited = config.init();
  // 精灵大小 watcher 的放行标记：init 内部替换 settings 也会触发 watcher（如保存值 48→80），
  // 此时 initWindowPosition 正在恢复位置/尺寸，syncPetWindowSize 不得并发介入（会把保存的位置顶偏），
  // 因此仅在 init 完结（成功或失败）后才允许 watcher 驱动窗口几何。
  void configInited
    .then(() => {
      petGeomReady = true;
    })
    .catch(() => {
      petGeomReady = true;
    });
  void configInited
    .then(() => win.onMoved((event) => config.onWindowMoved(event.payload)))
    .then((unlisten) => {
      unlistenMoved = unlisten;
    })
    .catch((err) => console.error("[desk-pet] 窗口位置初始化失败:", err));
  // 启动自动同步：设置载入完成后静默拉取云端收藏（云同步开启且已登录时才生效）
  void configInited.then(() => autoPullFavorites()).catch(() => undefined);
  // 启动静默拉取云端剪贴板（剪贴板云同步开启且已登录时才生效，与开页共用 5 分钟节流）
  void configInited.then(() => autoPullClipboard()).catch(() => undefined);
  // 日程提醒：启动补扫 + 30s 轮询（仅前端轮询，应用运行中生效）
  void configInited.then(() => startScheduleReminder()).catch(() => undefined);
  // 建立实时连接并注册事件监听（未登录也连：匿名设备身份，登录后带 token 重连）
  void configInited
    .then(() => {
      // 已登录时随 Hello 上报登录态用户资料（auth_user 记录的是登录手机号）
      const authUser = config.settings.auth_user ?? "";
      const user = authUser.trim() ? { userId: authUser.trim(), mobile: authUser.trim() } : null;
      void channelStart(config.settings.auth_token ?? "", user).catch(() => undefined);
      void initChannelListeners();
    })
    .catch(() => undefined);
  // CI 窗口截图模式（window-shots workflow）：后端 12s 后截全部自有窗口并退出；
  // 这里先等首屏稳定，再展开面板并打开各独立窗口，让截屏有内容
  void configInited
    .then(async () => {
      const { ciShotsDir } = await import("@/api/system");
      const dir = await ciShotsDir();
      if (!dir) {
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 2500));
      ui.expand();
      await new Promise((resolve) => setTimeout(resolve, 1500));
      await Promise.allSettled([
        import("@/api/images").then((m) => m.imagesOpen()),
        import("@/api/docs").then((m) => m.docsOpen()),
        import("@/api/toolbox").then((m) => m.httpOpen()),
        import("@/api/toolbox").then((m) => m.textDiffOpen()),
      ]);
    })
    .catch(() => undefined);
  win
    .onResized((event) => {
      if (ui.expanded) {
        rememberPanelSize({ width: event.payload.width, height: event.payload.height });
      }
    })
    .then((unlisten) => {
      unlistenResized = unlisten;
    })
    .catch((err) => console.error("[desk-pet] resize 监听注册失败:", err));
});

onUnmounted(() => {
  stopScheduleReminder();
  unlistenMoved?.();
  unlistenResized?.();
  unlistenOpenView?.();
  unlistenTrashUnavailable?.();
});

watch(
  () => ui.expanded,
  async (expanded) => {
    if (expanded) {
      await expandWindow();
    } else {
      await collapseWindow(
        config.settings.sprite_size,
        config.settings.pet_clock === true || pomo.running
      );
      // 就地收起可能改变了精灵位置：程序化 setPosition 不保证触发 onMoved，这里显式同步持久化
      const pos = await win.outerPosition();
      config.onWindowMoved({ x: pos.x, y: pos.y });
    }
  }
);

// 精灵大小 / 时钟 / 番茄倒计时状态变化：折叠态同步窗口尺寸并钉住视觉中心。
// petGeomReady=false（init 进行中）与展开态均跳过：前者防与 initWindowPosition 竞态，后者由收起逻辑兜底。
watch(
  () => [config.settings.sprite_size, config.settings.pet_clock === true || pomo.running] as const,
  ([sprite, withStatus]) => {
    if (!petGeomReady || ui.expanded) {
      return;
    }
    void syncPetWindowSize(sprite, withStatus)
      .then(async () => {
        const pos = await win.outerPosition();
        config.onWindowMoved({ x: pos.x, y: pos.y });
      })
      .catch(() => undefined);
  }
);

/** 边缘/四角手柄按下时交给窗口按对应方向进入 resize 拖拽。
 *  macOS 上原生 startResizeDragging 未实现（tao 返回 NotSupported 且错误被运行时吞掉），
 *  由 windowCtl 内部按平台分流：macOS 手动驱动，其余平台走原生。 */
function startResize(direction: ResizeDirection, event: PointerEvent) {
  startWindowResize(direction, event);
}
</script>

<template>
  <div class="fixed inset-0 overflow-hidden">
    <PanelContainer v-show="ui.expanded" />
    <PetSprite />

    <!-- 展开态窗口边缘缩放手柄：悬停时显示对应方向光标，按下拖动改变窗体大小。
         四周与四角均不做颜色高亮，悬停只切换对应方向光标。
         z-10 需低于 PetSprite（z-20）：宠物图标位于窗口左上角，必须保持可点击/可拖拽，
         否则左上角手柄会截胡点击宠物（并因 1px 位移误触发 NW resize）。 -->
    <div v-show="ui.expanded" class="fixed inset-0 z-10 pointer-events-none" aria-hidden="true">
      <!-- 四边 -->
      <div
        class="rs-hint left-0 right-0 top-0 h-[6px] cursor-ns-resize"
        @pointerdown.prevent="startResize('North', $event)"
      />
      <div
        class="rs-hint left-0 right-0 bottom-0 h-[6px] cursor-ns-resize"
        @pointerdown.prevent="startResize('South', $event)"
      />
      <div
        class="rs-hint left-0 top-0 bottom-0 w-[6px] cursor-ew-resize"
        @pointerdown.prevent="startResize('West', $event)"
      />
      <div
        class="rs-hint right-0 top-0 bottom-0 w-[6px] cursor-ew-resize"
        @pointerdown.prevent="startResize('East', $event)"
      />
      <!-- 四角 -->
      <div
        class="rs-hint left-0 top-0 w-[20px] h-[20px] cursor-nwse-resize"
        @pointerdown.prevent="startResize('NorthWest', $event)"
      />
      <div
        class="rs-hint right-0 top-0 w-[20px] h-[20px] cursor-nesw-resize"
        @pointerdown.prevent="startResize('NorthEast', $event)"
      />
      <div
        class="rs-hint left-0 bottom-0 w-[20px] h-[20px] cursor-nesw-resize"
        @pointerdown.prevent="startResize('SouthWest', $event)"
      />
      <div
        class="rs-hint right-0 bottom-0 w-[20px] h-[20px] cursor-nwse-resize"
        @pointerdown.prevent="startResize('SouthEast', $event)"
      />
    </div>
  </div>
</template>
