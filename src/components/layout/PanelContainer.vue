<script setup lang="ts">
import type { Component } from "vue";
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Calendar, ChatDotRound, Check, Close, CopyDocument, EditPen, Grid, Hide, Key, Minus, Plus, RefreshRight, Setting, Star, Suitcase, Timer, User } from "@element-plus/icons-vue";
import { useUiStore, type PanelView } from "@/stores/ui";
import { useConfigStore } from "@/stores/config";
import { usePomodoroStore } from "@/stores/pomodoro";
import { panelClearance } from "@/lib/windowCtl";
import { listSchedules, markScheduleStatus, scheduleOpen } from "@/api/schedule";
import type { ScheduleEntry } from "@/types";
import CommandPalette from "@/components/layout/CommandPalette.vue";
import Launcher from "@/views/Launcher.vue";
import Pomodoro from "@/views/Pomodoro.vue";
import Clipboard from "@/views/Clipboard.vue";
import Favorites from "@/views/Favorites.vue";
import Passwords from "@/views/Passwords.vue";
import Toolbox from "@/views/Toolbox.vue";
import SchedulePanel from "@/views/SchedulePanel.vue";
import Chat from "@/views/Chat.vue";
import Account from "@/views/Account.vue";
import Settings from "@/views/Settings.vue";

const ui = useUiStore();
const config = useConfigStore();
const pomodoro = usePomodoroStore();
const { t } = useI18n();

/* ---------- 导航布局编辑器（借鉴 Arke 布局编辑器：拖拽排序 / 隐藏 / 重置） ---------- */

/** 全量导航定义（顺序即默认顺序）。 */
const ALL_TABS: Array<{ view: PanelView; label: () => string; icon: Component }> = [
  { view: "chat", label: () => t("tabs.chat"), icon: ChatDotRound },
  { view: "clipboard", label: () => t("tabs.clipboard"), icon: CopyDocument },
  { view: "stash", label: () => t("tabs.stash"), icon: Star },
  { view: "passwords", label: () => t("tabs.passwords"), icon: Key },
  { view: "toolbox", label: () => t("tabs.toolbox"), icon: Suitcase },
  { view: "launcher", label: () => t("tabs.launcher"), icon: Grid },
  { view: "pomodoro", label: () => t("tabs.pomodoro"), icon: Timer },
  { view: "schedule", label: () => t("tabs.schedule"), icon: Calendar },
  { view: "account", label: () => t("tabs.account"), icon: User },
  { view: "settings", label: () => t("tabs.settings"), icon: Setting },
];

const DEFAULT_ORDER: PanelView[] = ALL_TABS.map((tab) => tab.view);

/** 导航布局：order 恒为全量视图（含隐藏项），hidden 为隐藏子集——恢复隐藏时按原位插回。 */
interface NavLayout {
  order: PanelView[];
  hidden: PanelView[];
}

const NAV_LAYOUT_KEY = "panel.navLayout";

function loadNavLayout(): NavLayout {
  const fallback: NavLayout = { order: DEFAULT_ORDER, hidden: [] };
  try {
    const raw = localStorage.getItem(NAV_LAYOUT_KEY);
    if (!raw) {
      return fallback;
    }
    const parsed = JSON.parse(raw) as Partial<NavLayout>;
    const known = new Set<PanelView>(DEFAULT_ORDER);
    const order = (parsed.order ?? []).filter((view): view is PanelView => known.has(view));
    for (const view of DEFAULT_ORDER) {
      if (!order.includes(view)) {
        order.push(view);
      }
    }
    const hidden = (parsed.hidden ?? []).filter(
      (view): view is PanelView => known.has(view) && order.includes(view),
    );
    // 至少保留一个可见 tab
    if (hidden.length >= order.length) {
      hidden.length = 0;
    }
    return { order, hidden };
  } catch {
    return fallback;
  }
}

const navEditing = ref(false);
const navLayout = ref<NavLayout>(loadNavLayout());

watch(
  navLayout,
  (layout) => {
    localStorage.setItem(NAV_LAYOUT_KEY, JSON.stringify(layout));
    // 隐藏了当前视图：切到第一个可见 tab
    if (layout.hidden.includes(ui.activeView)) {
      const firstVisible = layout.order.find((view) => !layout.hidden.includes(view));
      if (firstVisible) {
        ui.setActiveView(firstVisible);
      }
    }
  },
  { deep: true },
);

const tabByView = computed(() => new Map(ALL_TABS.map((tab) => [tab.view, tab])));

/** 可见 tab（按 order 排序）。 */
const tabs = computed(() =>
  navLayout.value.order
    .filter((view) => !navLayout.value.hidden.includes(view))
    .map((view) => {
      const def = tabByView.value.get(view);
      return def
        ? { view, label: def.label(), icon: def.icon }
        : { view, label: view, icon: Setting };
    }),
);

/** 编辑态的隐藏 tab 列表（按 order 排序）。 */
const hiddenTabs = computed(() =>
  navLayout.value.order
    .filter((view) => navLayout.value.hidden.includes(view))
    .map((view) => {
      const def = tabByView.value.get(view);
      return def
        ? { view, label: def.label(), icon: def.icon }
        : { view, label: view, icon: Setting };
    }),
);

function toggleNavEditing() {
  navEditing.value = !navEditing.value;
}

function resetNavLayout() {
  navLayout.value = { order: [...DEFAULT_ORDER], hidden: [] };
}

/** 编辑态隐藏一个 tab（最后一个可见项不允许隐藏）。 */
function hideTab(view: PanelView) {
  if (tabs.value.length <= 1) {
    return;
  }
  if (!navLayout.value.hidden.includes(view)) {
    navLayout.value.hidden = [...navLayout.value.hidden, view];
  }
}

function restoreTab(view: PanelView) {
  navLayout.value.hidden = navLayout.value.hidden.filter((hidden) => hidden !== view);
}

/** 拖拽排序：把 fromView 移到 toView 前面（在含隐藏项的全量 order 上原位重排）。 */
function moveTabBefore(fromView: PanelView, toView: PanelView) {
  if (fromView === toView) {
    return;
  }
  const order = [...navLayout.value.order];
  const from = order.indexOf(fromView);
  if (from < 0) {
    return;
  }
  order.splice(from, 1);
  const to = order.indexOf(toView);
  order.splice(to < 0 ? order.length : to, 0, fromView);
  navLayout.value = { ...navLayout.value, order };
}

let dragFromView: PanelView | null = null;

function onTabDragStart(view: PanelView, e: DragEvent) {
  dragFromView = view;
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", view);
  }
}

function onTabDrop(view: PanelView) {
  if (dragFromView) {
    moveTabBefore(dragFromView, view);
  }
  dragFromView = null;
}

const activeIndex = computed(() => Math.max(0, tabs.value.findIndex((tab) => tab.view === ui.activeView)));

/** 界面缩放（80%-150%）：内容层整体 zoom，宽高按 100/zoom 补偿后恰好铺满外壳。 */
const uiZoom = computed(() => (config.settings.ui_scale ?? 100) / 100);

/** 头部让位间距：精灵调大后顶边下移、左内边距加宽，避免图标压住标题与导航按钮。
 *  值为物理像素（精灵不随界面缩放），用在 zoom 内容层内需除以 uiZoom 换算。 */
const clearance = computed(() => panelClearance(config.settings.sprite_size));

const win = getCurrentWindow();

/** 头部空白区拖动窗口：位移超过阈值才交给原生拖拽；折叠按钮及其内部元素不触发。
 *  macOS 陷阱（勿回退成 pointerdown 立即拖拽）：accessory 应用 + acceptFirstMouse 下，
 *  点击激活窗口与 startDragging 同时触发，原生拖拽事件会携带错误坐标，
 *  面板瞬间飞到光标处（点击位置变成窗口左上角）。改为 4px 位移阈值后，
 *  普通点击不再触发拖拽，真实拖动才走原生逻辑。 */
const HEADER_DRAG_THRESHOLD = 4;
let headerDragOrigin: { x: number; y: number } | null = null;

function onHeaderPointerdown(e: PointerEvent) {
  if (e.button !== 0) {
    headerDragOrigin = null;
    return;
  }
  const target = e.target as HTMLElement;
  if (target.closest(".collapse-btn")) {
    headerDragOrigin = null;
    return;
  }
  headerDragOrigin = { x: e.clientX, y: e.clientY };
}

function onHeaderPointermove(e: PointerEvent) {
  if (!headerDragOrigin) {
    return;
  }
  const dx = e.clientX - headerDragOrigin.x;
  const dy = e.clientY - headerDragOrigin.y;
  if (Math.sqrt(dx * dx + dy * dy) > HEADER_DRAG_THRESHOLD) {
    headerDragOrigin = null;
    void win.startDragging();
  }
}

function onHeaderPointerend() {
  headerDragOrigin = null;
}

/** 番茄钟计时中时，在标签提示里附带剩余时间。 */
function tabTip(label: string, view: PanelView): string {
  return view === "pomodoro" && pomodoro.running ? `${label} · ${pomodoro.display}` : label;
}

/** 隐藏 Dock（accessory）模式下应用点击不会自动激活，键盘输入失效；点击面板内容时主动取焦点。 */
function onBodyPointerdown() {
  void win.setFocus();
}

function fmtClock(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/* ---------- 顶部常驻日程栏目（点击打开日程独立窗口） ---------- */
const scheduleToday = ref<ScheduleEntry[]>([]);
const scheduleLoading = ref(false);

async function loadScheduleToday() {
  const now = new Date();
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0).getTime();
  const end = start + 24 * 60 * 60 * 1000;
  scheduleLoading.value = true;
  try {
    scheduleToday.value = (await listSchedules(start, end)).filter((i) => i.status === "todo");
  } catch {
    scheduleToday.value = [];
  } finally {
    scheduleLoading.value = false;
  }
}

async function toggleScheduleDone(item: ScheduleEntry) {
  try {
    await markScheduleStatus(item.id, "done");
    scheduleToday.value = scheduleToday.value.filter((i) => i.id !== item.id);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function openScheduleWindow() {
  try {
    await scheduleOpen();
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

void loadScheduleToday();
</script>

<template>
  <div
    class="absolute inset-x-2 bottom-2 panel-bg border border-dp-panel-border rounded-2xl shadow-dp-panel flex flex-col overflow-hidden animate-panel-in"
    :style="{ top: `${clearance.top}px` }"
  >
    <!-- 界面缩放层：zoom + 宽高按 100/zoom 补偿，内容层恰好铺满外壳；外壳（圆角/阴影/定位）不缩放 -->
    <div
      class="flex flex-col w-full h-full min-h-0"
      :style="{ zoom: uiZoom, width: `${100 / uiZoom}%`, height: `${100 / uiZoom}%` }"
    >
    <div
      class="flex items-center pt-3 pr-3.5 pb-2.5 shrink-0"
      :style="{ paddingLeft: `${clearance.headerPl / uiZoom}px` }"
      @pointerdown="onHeaderPointerdown"
      @pointermove="onHeaderPointermove"
      @pointerup="onHeaderPointerend"
      @pointercancel="onHeaderPointerend"
      @pointerleave="onHeaderPointerend"
    >
      <div class="inline-flex items-center gap-2 mr-auto">
        <span
          class="w-[7px] h-[7px] rounded-full bg-[linear-gradient(135deg,var(--dp-accent),var(--dp-accent-deep))] shadow-[0_0_0_3px_var(--dp-tag-soft)]"
          aria-hidden="true"
        />
        <span class="text-[11px] font-bold tracking-[1.5px] uppercase text-dp-muted">{{ config.settings.app_name ?? "Desk Pet" }}</span>
      </div>
      <!-- teleported=false：跟随面板隐藏，避免收起时 popper 锚点归零、闪现在宠物小窗位置 -->
      <el-tooltip
        :content="t('panel.editNav')"
        placement="bottom"
        :show-after="300"
        :teleported="false"
        effect="light"
        popper-class="dp-tip"
      >
        <button
          class="collapse-btn inline-flex items-center justify-center w-[26px] h-[26px] p-0 rounded-[9px] bg-transparent cursor-pointer transition-[background,color] duration-180 ease-[ease] hover:bg-dp-btn-bg focus-visible:[outline:2px_solid_var(--dp-accent)] focus-visible:outline-offset-1"
          :class="navEditing ? 'text-dp-accent bg-dp-btn-bg' : 'text-dp-muted hover:text-dp-primary'"
          :aria-label="t('panel.editNav')"
          :aria-pressed="navEditing"
          @click="toggleNavEditing"
        >
          <el-icon :size="13"><EditPen /></el-icon>
        </button>
      </el-tooltip>
      <el-tooltip
        :content="t('panel.collapse')"
        placement="bottom"
        :show-after="300"
        :teleported="false"
        effect="light"
        popper-class="dp-tip"
      >
        <button
          class="collapse-btn inline-flex items-center justify-center w-[26px] h-[26px] p-0 rounded-[9px] bg-transparent text-dp-muted cursor-pointer transition-[background,color] duration-180 ease-[ease] hover:bg-dp-btn-bg hover:text-dp-primary focus-visible:[outline:2px_solid_var(--dp-accent)] focus-visible:outline-offset-1"
          :aria-label="t('panel.collapse')"
          @click="ui.collapse()"
        >
          <el-icon :size="13"><Minus /></el-icon>
        </button>
      </el-tooltip>
    </div>
    <!-- 导航布局编辑器（借鉴 Arke 布局编辑器）：编辑态可拖拽排序、点 ✕ 隐藏、恢复隐藏项、一键重置 -->
    <div v-if="navEditing" class="mx-1.5 mb-1.5 px-2.5 py-2 border border-dashed border-dp-card-border card-alpha">
      <div class="flex items-center gap-1.5 mb-1.5">
        <span class="text-[10px] text-dp-tertiary flex-1">{{ t("panel.editNavHint") }}</span>
        <button
          class="inline-flex items-center gap-1 px-1.5 h-[18px] rounded-md text-[10px] bg-dp-btn-bg text-dp-muted hover:text-dp-primary cursor-pointer border-none"
          @click="resetNavLayout"
        >
          <el-icon :size="10"><RefreshRight /></el-icon>
          {{ t("panel.resetNav") }}
        </button>
      </div>
      <div v-if="hiddenTabs.length" class="flex flex-wrap gap-1.5 mb-1.5">
        <button
          v-for="tab in hiddenTabs"
          :key="tab.view"
          class="inline-flex items-center gap-1 px-1.5 h-[20px] rounded-md text-[10px] bg-dp-tab-hover-bg text-dp-muted hover:text-dp-primary cursor-pointer border-none"
          :aria-label="t('panel.restoreNav', { name: tab.label })"
          @click="restoreTab(tab.view)"
        >
          <el-icon :size="10"><component :is="tab.icon" /></el-icon>
          {{ tab.label }}
          <el-icon :size="9"><Plus /></el-icon>
        </button>
      </div>
    </div>
    <nav
      class="relative grid mx-1.5 mb-1.5 p-1 border border-dp-tabbar-border rounded-[13px] bg-dp-tabbar-bg shrink-0"
      :class="navEditing ? 'border-dashed border-dp-accent/50' : ''"
      :style="{ gridTemplateColumns: `repeat(${tabs.length}, minmax(0, 1fr))` }"
    >
      <span
        v-if="!navEditing"
        class="absolute top-1 left-1 h-8 rounded-[9px] bg-dp-accent bg-[linear-gradient(180deg,rgba(255,255,255,0.18),rgba(255,255,255,0)_60%)] shadow-[0_3px_9px_-2px_color-mix(in_srgb,var(--dp-accent)_60%,transparent),inset_0_1px_0_rgba(255,255,255,0.22)] transition-transform duration-300 ease-[cubic-bezier(0.34,1.15,0.64,1)] pointer-events-none"
        aria-hidden="true"
        :style="{
          width: `calc((100% - 8px) / ${tabs.length})`,
          transform: `translateX(${activeIndex * 100}%)`,
        }"
      />
      <el-tooltip
        v-for="tab in tabs"
        :key="tab.view"
        :content="navEditing ? t('panel.dragNav') : tabTip(tab.label, tab.view)"
        placement="bottom"
        :show-after="250"
        :teleported="false"
        effect="light"
        popper-class="dp-tip"
      >
        <button
          :draggable="navEditing"
          class="relative z-1 inline-flex items-center justify-center w-full h-8 p-0 rounded-[9px] bg-transparent text-dp-muted transition-[background,color] duration-180 ease-[ease] focus-visible:[outline:2px_solid_var(--dp-accent)] focus-visible:outline-offset-1 [&_.el-icon]:transition-transform [&_.el-icon]:duration-180 [&_.el-icon]:ease-[ease] [&:active_.el-icon]:scale-[0.98]"
          :class="[
            navEditing ? 'cursor-grab active:cursor-grabbing' : 'cursor-pointer',
            !navEditing && ui.activeView === tab.view ? 'active text-white' : '',
            !navEditing ? 'not-[.active]:hover:text-dp-primary not-[.active]:hover:bg-dp-tab-hover-bg' : 'hover:text-dp-primary',
          ]"
          :aria-label="tab.label"
          :aria-current="!navEditing && ui.activeView === tab.view ? 'page' : undefined"
          @dragstart="onTabDragStart(tab.view, $event)"
          @dragover.prevent
          @drop.prevent="onTabDrop(tab.view)"
          @click="navEditing ? hideTab(tab.view) : ui.setActiveView(tab.view)"
        >
          <el-icon :size="16"><component :is="tab.icon" /></el-icon>
          <el-icon
            v-if="navEditing"
            class="absolute top-0.5 right-0.5 text-dp-tertiary"
            :size="9"
          >
            <Close />
          </el-icon>
          <span
            v-if="!navEditing && tab.view === 'pomodoro' && pomodoro.running"
            class="absolute top-1.5 right-[7px] w-[5px] h-[5px] rounded-full animate-pip-pulse pointer-events-none"
            :class="ui.activeView === tab.view ? 'bg-white shadow-none' : 'bg-dp-accent shadow-[0_0_0_2px_var(--dp-tabbar-bg)]'"
          />
        </button>
      </el-tooltip>
    </nav>
    <!-- 顶部日程栏目：可隐藏，隐藏后经导航栏日程入口打开 -->
    <div
      v-if="!ui.scheduleBarHidden && scheduleToday.length"
      class="mx-1.5 mb-1.5 shrink-0 rounded-[12px] border border-dp-card-border card-alpha px-3 py-2 shadow-dp-card"
    >
      <div class="flex items-center gap-2">
        <el-icon :size="16" class="shrink-0 text-dp-accent"><Calendar /></el-icon>
        <span class="text-[12px] font-semibold text-dp-primary">{{ t("dashboard.todaySchedule") }}</span>
        <span class="ml-auto rounded-full bg-dp-tag-soft px-2 py-px text-[10px] text-[var(--dp-accent-text)] tabular-nums">
          {{ t("dashboard.todayCount", { n: scheduleToday.length }) }}
        </span>
        <el-tooltip
          :content="t('dashboard.hideSchedule')"
          placement="bottom"
          :show-after="300"
          :teleported="false"
          effect="light"
          popper-class="dp-tip"
        >
          <el-button
            size="small"
            text
            :icon="Hide"
            class="!mr-1"
            @click="ui.toggleScheduleBar()"
          />
        </el-tooltip>
        <el-tooltip
          :content="ui.scheduleReminderEnabled ? t('dashboard.reminderOn') : t('dashboard.reminderOff')"
          placement="bottom"
          :show-after="300"
          :teleported="false"
          effect="light"
          popper-class="dp-tip"
        >
          <el-switch
            v-model="ui.scheduleReminderEnabled"
            size="small"
            class="!mr-1.5 !h-[18px] !min-w-0"
            @change="ui.toggleScheduleReminder()"
          />
        </el-tooltip>
        <el-button type="primary" size="small" :icon="Calendar" @click="openScheduleWindow">
          {{ t("dashboard.openSchedule") }}
        </el-button>
      </div>
      <div class="mt-1.5 flex flex-col gap-1">
        <template v-if="scheduleToday.length">
          <div
            v-for="item in scheduleToday.slice(0, 3)"
            :key="item.id"
            class="flex items-center gap-2 text-[11px]"
          >
            <span class="w-[38px] shrink-0 tabular-nums text-dp-muted">
              {{ item.all_day ? t("schedule.allDay") : fmtClock(item.start_at) }}
            </span>
            <span class="truncate text-dp-secondary">{{ item.title }}</span>
            <el-button
              size="small"
              text
              :icon="Check"
              :title="t('schedule.markDone')"
              @click="toggleScheduleDone(item)"
            />
          </div>
          <div v-if="scheduleToday.length > 3" class="text-[10px] text-dp-tertiary">
            {{ t("dashboard.more", { n: scheduleToday.length - 3 }) }}
          </div>
        </template>
        <div v-else-if="!scheduleLoading" class="text-[11px] text-dp-tertiary">
          {{ t("dashboard.noSchedule") }}
        </div>
      </div>
    </div>
    <div class="flex-1 min-h-0 px-1.5 pb-1.5 flex flex-col" @pointerdown="onBodyPointerdown">
      <Transition
        mode="out-in"
        enter-active-class="transition-[opacity,transform] duration-160 ease-[ease]"
        leave-active-class="transition-[opacity,transform] duration-160 ease-[ease]"
        enter-from-class="opacity-0 translate-y-1"
        leave-to-class="opacity-0 -translate-y-1"
      >
        <Launcher v-if="ui.activeView === 'launcher'" />
        <Pomodoro v-else-if="ui.activeView === 'pomodoro'" />
        <SchedulePanel v-else-if="ui.activeView === 'schedule'" />
        <Clipboard v-else-if="ui.activeView === 'clipboard'" />
        <Favorites v-else-if="ui.activeView === 'stash'" />
        <Passwords v-else-if="ui.activeView === 'passwords'" />
        <Toolbox v-else-if="ui.activeView === 'toolbox'" />
        <Chat v-else-if="ui.activeView === 'chat'" />
        <Account v-else-if="ui.activeView === 'account'" />
        <Settings v-else />
      </Transition>
    </div>
    <!-- 命令面板（Cmd/Ctrl+Shift+P）：覆盖整个面板的浮层 -->
    <CommandPalette />
    </div>
  </div>
</template>
