<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import {
  Bottom,
  Box,
  ChatDotRound,
  Cpu,
  Moon,
  Mute,
  Odometer,
  Setting,
  Timer,
  Top,
} from "@element-plus/icons-vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getAppIconPath } from "@/api/launcher";
import { monitorSample } from "@/api/monitor";
import { appExit, mainOpen, systemStateGet, systemStateSet, type SystemStateName } from "@/api/system";
import { appMemoryTop, appTerminate, memoryRelease, statusPopoverClose, type AppMemory } from "@/api/statusPop";
import { getSettings } from "@/api/settings";
import { setAppLocale } from "@/i18n";
import { applyAccentColor, applyTheme, normalizeTheme, type ThemeMode } from "@/lib/theme";
import { fmtBytes, fmtRate, levelOf, type MonitorLevel } from "@/lib/monitorFormat";
import type { MonitorSample } from "@/types";
import { useUpdater } from "@/composables/useUpdater";

const { t } = useI18n();
const win = getCurrentWindow();

type TabId = "clean" | "system";

interface AppRow extends AppMemory {
  key: string;
  icon: string | null;
}

const activeTab = ref<TabId>("clean");
const sample = ref<MonitorSample | null>(null);
const apps = ref<AppRow[]>([]);
const releasing = ref(false);
/** 正在结束中的应用（行 key 集合），按钮置灰防重复点击。 */
const quitting = ref(new Set<string>());
/** 网络速率历史（供趋势图），保留最近 60 个采样点（约 3 分钟）。 */
const netHistory = ref<Array<{ down: number; up: number }>>([]);

const iconCache = new Map<string, string | null>();
let pollTimer: ReturnType<typeof setInterval> | undefined;
let unlistenFocus: (() => void) | undefined;
let unlistenShown: (() => void) | undefined;
let closing = false;
let mountedAt = 0;

// ---------- 外观同步（与 HttpApp 等独立窗口同一模式） ----------

const darkMedia = window.matchMedia("(prefers-color-scheme: dark)");
/** 当前主题模式（设置里 light/dark/auto，默认 auto 跟随系统）。 */
const themeMode = ref<ThemeMode>("auto");
/** 暗色与否：卡片阴影等少量差异样式用。 */
const isDarkMode = ref(false);

function resolveIsDark(mode: ThemeMode): boolean {
  return mode === "dark" || (mode === "auto" && darkMedia.matches);
}

function onMediaChange() {
  if (themeMode.value === "auto") {
    isDarkMode.value = darkMedia.matches;
  }
}

/** 同步应用外观：主题/主题色/语言（设置里保存的偏好优先，读取失败回退系统外观）。 */
async function syncAppearance() {
  try {
    const settings = await getSettings();
    themeMode.value = normalizeTheme(settings.theme);
    applyTheme(settings.theme);
    applyAccentColor(settings.accent_color);
    isDarkMode.value = resolveIsDark(themeMode.value);
    if (settings.locale === "zh-CN" || settings.locale === "en") {
      setAppLocale(settings.locale);
    }
  } catch {
    themeMode.value = "auto";
    applyTheme(null);
    isDarkMode.value = darkMedia.matches;
  }
}

const memPercent = computed(() => {
  const memory = sample.value?.memory;
  if (!memory || memory.total <= 0) {
    return 0;
  }
  return Math.min(100, Math.round((memory.used / memory.total) * 100));
});

/** 内存水位三色档位（与悬浮条/菜单栏芯片同一组阈值）。 */
const memLevel = computed<MonitorLevel>(() => levelOf(memPercent.value));

/** 水位色：超阈值红/黄报警，常态用主题橙。 */
const memLevelColor = computed(() => {
  if (memLevel.value === "danger") return "#f56c6c";
  if (memLevel.value === "warn") return "#e6a23c";
  return "#f5a623";
});

const heroTitle = computed(() => {
  if (memPercent.value >= 88) return t("statusPop.heroBusyTitle");
  if (memPercent.value >= 75) return t("statusPop.heroWarnTitle");
  return t("statusPop.heroCleanTitle");
});

const heroDesc = computed(() => {
  if (memPercent.value >= 88) return t("statusPop.heroBusyDesc");
  if (memPercent.value >= 75) return t("statusPop.heroWarnDesc");
  return t("statusPop.heroCleanDesc");
});

const tabs = computed<Array<{ id: TabId; label: string }>>(() => [
  { id: "clean", label: t("statusPop.tabs.cleanup") },
  { id: "system", label: t("statusPop.tabs.system") },
]);

// ---------- 系统功能页：顶部指标 / 磁盘 / 网络 ----------

/** 主磁盘卷：优先挂载点 "/"，缺失时取容量最大的卷。 */
const mainVolume = computed(() => {
  const volumes = sample.value?.volumes ?? [];
  return volumes.find((v) => v.mount === "/") ?? volumes[0] ?? null;
});

const diskUsedPercent = computed(() => {
  const v = mainVolume.value;
  if (!v || v.total <= 0) return 0;
  return Math.min(100, Math.round(((v.total - v.available) / v.total) * 100));
});

const tempText = computed(() =>
  // ℃ 单字形：PingFang 下 "°C" 两个字符会被拆开渲染出空隙
  sample.value?.cpuTempC != null ? `${Math.round(sample.value.cpuTempC)}℃` : "--",
);
const fanText = computed(() =>
  sample.value?.fanRpm != null ? `${sample.value.fanRpm} R` : "--",
);
const diskPercentText = computed(() =>
  sample.value ? `${diskUsedPercent.value}%` : "--",
);
const diskFreeText = computed(() =>
  mainVolume.value ? fmtBytes(mainVolume.value.available) : "--",
);
const diskTotalText = computed(() =>
  mainVolume.value ? fmtBytes(mainVolume.value.total) : "--",
);
const netUpText = computed(() =>
  sample.value ? fmtRate(sample.value.network.upRate) : "--",
);
const netDownText = computed(() =>
  sample.value ? fmtRate(sample.value.network.downRate) : "--",
);

/** Catmull-Rom 样条转三次贝塞尔（端点虚拟邻点收口），输出平滑曲线。 */
function smoothLine(pts: Array<{ x: number; y: number }>): string {
  if (pts.length < 2) return "";
  const seg: string[] = [`M${pts[0].x.toFixed(1)},${pts[0].y.toFixed(1)}`];
  for (let i = 0; i < pts.length - 1; i++) {
    const p0 = pts[i - 1] ?? pts[i];
    const p1 = pts[i];
    const p2 = pts[i + 1];
    const p3 = pts[i + 2] ?? p2;
    // 张力系数 1/6：标准 Catmull-Rom → Bezier 换算
    const c1x = p1.x + (p2.x - p0.x) / 6;
    const c1y = p1.y + (p2.y - p0.y) / 6;
    const c2x = p2.x - (p3.x - p1.x) / 6;
    const c2y = p2.y - (p3.y - p1.y) / 6;
    seg.push(
      `C${c1x.toFixed(1)},${c1y.toFixed(1)} ${c2x.toFixed(1)},${c2y.toFixed(1)} ${p2.x.toFixed(1)},${p2.y.toFixed(1)}`,
    );
  }
  return seg.join("");
}

/** 采样序列 → SVG 面积/顶线路径（viewBox 320×72），数据不足时返回空路径。 */
function netPaths(series: number[]): { line: string; area: string } {
  const w = 320;
  const h = 72;
  if (series.length < 2) return { line: "", area: "" };
  // 至少按 1KB/s 归一化，避免全零时图形抖动
  const max = Math.max(...series, 1024);
  const step = w / (series.length - 1);
  const pts = series.map((v, i) => ({
    x: i * step,
    y: h - (Math.min(v, max) / max) * (h - 6) - 2,
  }));
  const line = smoothLine(pts);
  return { line, area: `${line}L${w},${h}L0,${h}Z` };
}

const downPaths = computed(() => netPaths(netHistory.value.map((p) => p.down)));
const upPaths = computed(() => netPaths(netHistory.value.map((p) => p.up)));

// ---------- 系统功能页：隐私开关网格（真实系统开关） ----------

type ToggleKey = Extract<SystemStateName, "dark" | "mute" | "monitorbar" | "keep-awake">;

const toggleItems = computed<Array<{ key: ToggleKey; label: string; icon: typeof Moon }>>(() => [
  { key: "dark", label: t("statusPop.system.appearance"), icon: Moon },
  { key: "mute", label: t("statusPop.system.mute"), icon: Mute },
  { key: "monitorbar", label: t("statusPop.system.monitorbar"), icon: Odometer },
  { key: "keep-awake", label: t("statusPop.system.keepAwake"), icon: Timer },
]);

const toggles = ref<Record<ToggleKey, boolean | null>>({
  dark: null,
  mute: null,
  monitorbar: null,
  "keep-awake": null,
});

/** 读取四个开关的当前状态（单项失败置 null，界面按未开启展示）。 */
async function loadSystemStates() {
  const keys: ToggleKey[] = ["dark", "mute", "monitorbar", "keep-awake"];
  const results = await Promise.allSettled(keys.map((k) => systemStateGet(k)));
  const next = { ...toggles.value };
  results.forEach((r, i) => {
    if (r.status === "fulfilled") {
      next[keys[i]] = r.value;
    }
  });
  toggles.value = next;
}

async function onToggle(key: ToggleKey, on: boolean) {
  const prev = toggles.value[key];
  toggles.value = { ...toggles.value, [key]: on }; // 乐观更新，失败回滚
  try {
    const state = await systemStateSet(key, on);
    toggles.value = { ...toggles.value, [key]: state };
  } catch (err) {
    toggles.value = { ...toggles.value, [key]: prev ?? false };
    ElMessage.error(t("statusPop.actionFail", { err: String(err) }));
  }
}

// ---------- 网络测速 ----------

const speedTesting = ref(false);

/** Cloudflare 测速端点：下载 8MB 计算吞吐，12s 超时兜底。 */
async function onSpeedTest() {
  if (speedTesting.value) return;
  speedTesting.value = true;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 12000);
  try {
    const started = performance.now();
    const res = await fetch("https://speed.cloudflare.com/__down?bytes=8000000", {
      signal: controller.signal,
    });
    const buf = await res.arrayBuffer();
    const secs = Math.max((performance.now() - started) / 1000, 0.1);
    const mbps = (buf.byteLength * 8) / secs / 1e6;
    ElMessage.success(t("statusPop.speedResult", { mbps: mbps.toFixed(1) }));
  } catch {
    ElMessage.error(t("statusPop.speedFail"));
  } finally {
    clearTimeout(timer);
    speedTesting.value = false;
  }
}

/** 字节 → 人类可读（与截图一致的 GB / MB 一位小数）。 */
function fmtMem(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 MB";
  }
  const gb = bytes / 1024 ** 3;
  if (gb >= 1) {
    return `${gb.toFixed(1)} GB`;
  }
  return `${Math.round(bytes / 1024 ** 2)} MB`;
}

/** 应用图标：按 bundle 缓存，避免轮询时重复请求。 */
async function loadIcon(bundle: string): Promise<string | null> {
  if (iconCache.has(bundle)) {
    return iconCache.get(bundle) ?? null;
  }
  let url: string | null = null;
  try {
    const path = await getAppIconPath(bundle);
    url = path ? convertFileSrc(path) : null;
  } catch {
    url = null;
  }
  iconCache.set(bundle, url);
  return url;
}

async function refreshSample() {
  try {
    const next = await monitorSample();
    sample.value = next;
    netHistory.value = [
      ...netHistory.value.slice(-59),
      { down: next.network.downRate, up: next.network.upRate },
    ];
  } catch {
    // 采样失败保持上一次结果，下轮重试
  }
}

async function refreshApps() {
  try {
    const list = await appMemoryTop(14);
    const rows = await Promise.all(
      list.map(async (item) => ({
        ...item,
        key: item.bundle ?? `proc:${item.name}`,
        icon: item.bundle ? await loadIcon(item.bundle) : null,
      })),
    );
    apps.value = rows;
  } catch {
    // 列表失败时保留旧数据
  }
}

async function refreshAll() {
  await Promise.all([refreshSample(), refreshApps()]);
}

async function closeSelf() {
  if (closing) {
    return;
  }
  closing = true;
  try {
    await statusPopoverClose();
  } catch {
    try {
      await win.close();
    } catch {
      // 窗口可能已销毁
    }
  } finally {
    // 窗口常驻复用（后端只 hide 不销毁），标志必须复位，
    // 否则第二次失焦关闭会被直接吞掉
    closing = false;
  }
}

async function onRelease() {
  if (releasing.value) {
    return;
  }
  releasing.value = true;
  try {
    const released = await memoryRelease();
    if (released) {
      ElMessage.success(t("statusPop.releaseDone"));
      await refreshAll();
    } else {
      ElMessage.info(t("statusPop.releaseCanceled"));
    }
  } catch (err) {
    ElMessage.error(t("statusPop.releaseFail", { err: String(err) }));
  } finally {
    releasing.value = false;
    // 授权弹窗关闭后把焦点还给浮层，避免紧接着触发失焦关闭
    void win.setFocus().catch(() => undefined);
  }
}

/** 结束应用（直接退出，不弹保存对话框）：成功后稍候刷新列表。 */
async function onQuit(app: AppRow) {
  if (!app.bundle || quitting.value.has(app.key)) {
    return;
  }
  quitting.value.add(app.key);
  try {
    const done = await appTerminate(app.bundle);
    if (done) {
      ElMessage.success(t("statusPop.quitDone", { name: app.name }));
    } else {
      ElMessage.info(t("statusPop.quitNone"));
    }
  } catch (err) {
    ElMessage.error(t("statusPop.quitFail", { err: String(err) }));
  } finally {
    quitting.value.delete(app.key);
    // 进程退出到列表消失有延迟，稍候再刷新
    setTimeout(() => void refreshApps(), 800);
  }
}

// ---------- ⚙️ 设置弹出菜单 ----------

type MenuKey = "update" | "about" | "preferences" | "exit-popover" | "exit-app";

const menuOpen = ref(false);
const checkingUpdate = ref(false);
const updater = useUpdater();

const menuItems = computed<Array<{ key: MenuKey; label: string }>>(() => [
  { key: "update", label: t("statusPop.system.checkUpdate") },
  { key: "about", label: t("statusPop.system.about") },
  { key: "preferences", label: t("statusPop.system.preferences") },
  { key: "exit-popover", label: t("statusPop.system.exitPopover") },
  { key: "exit-app", label: t("statusPop.system.exitApp") },
]);

function onMenuAction(key: MenuKey) {
  menuOpen.value = false;
  switch (key) {
    case "update":
      void onCheckUpdate();
      break;
    case "about":
      void mainOpen("settings", undefined, "about");
      break;
    case "preferences":
      void mainOpen("settings");
      break;
    case "exit-popover":
      void closeSelf();
      break;
    case "exit-app":
      void onExitApp();
      break;
  }
}

/** 检查更新：有新版本确认后深链到设置-关于页（那边承载下载/安装）；无则提示已最新。 */
async function onCheckUpdate() {
  if (checkingUpdate.value) {
    return;
  }
  checkingUpdate.value = true;
  try {
    const has = await updater.checkForUpdate(true);
    if (has) {
      const version = updater.updateInfo.value?.version ?? "";
      try {
        await ElMessageBox.confirm(t("statusPop.updateFound", { version }), t("statusPop.system.checkUpdate"), {
          confirmButtonText: t("statusPop.updateGo"),
          cancelButtonText: t("statusPop.updateLater"),
          type: "info",
        });
      } catch {
        return; // 用户选择稍后
      }
      void mainOpen("settings", undefined, "about");
    } else {
      ElMessage.success(t("update.upToDate"));
    }
  } catch (err) {
    ElMessage.error(t("update.updateFail", { err: String(err) }));
  } finally {
    checkingUpdate.value = false;
    // 授权/弹窗交互后把焦点还给浮层，避免误触发失焦关闭
    void win.setFocus().catch(() => undefined);
  }
}

/** 退出整个应用：确认后走 Rust 退出流程（清理 caffeinate 等后台资源）。 */
async function onExitApp() {
  try {
    await ElMessageBox.confirm(t("statusPop.exitAppConfirm"), t("statusPop.exitAppTitle"), {
      confirmButtonText: t("statusPop.confirm"),
      cancelButtonText: t("statusPop.cancel"),
      type: "warning",
    });
  } catch {
    return; // 用户取消
  }
  void appExit();
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    // 菜单打开时 Esc 先收起菜单，再按一次才关浮层
    if (menuOpen.value) {
      menuOpen.value = false;
      return;
    }
    void closeSelf();
  }
}

onMounted(async () => {
  mountedAt = Date.now();
  darkMedia.addEventListener("change", onMediaChange);
  window.addEventListener("keydown", onKeydown);
  try {
    unlistenFocus = await win.onFocusChanged(({ payload }) => {
      // 刚创建时的初始事件与授权弹窗期间不关闭
      if (!payload && !releasing.value && Date.now() - mountedAt > 400) {
        void closeSelf();
      }
    });
  } catch {
    unlistenFocus = undefined;
  }
  void refreshAll();
  void loadSystemStates();
  // 常驻窗口被后端重新 show 时广播此事件：隐藏期间主题/数据可能已变，
  // 重显时重新同步外观并立即拉取一轮（定时器虽在后台持续，这里保证可见即刻新鲜）
  try {
    unlistenShown = await listen("statuspop://shown", () => {
      void syncAppearance();
      void refreshAll();
    });
  } catch {
    unlistenShown = undefined;
  }
  // 两个 tab 都持续采样（系统页指标/趋势图需要），应用列表仅清理页消费
  pollTimer = setInterval(() => {
    void refreshSample();
    if (activeTab.value === "clean") {
      void refreshApps();
    }
  }, 3000);
  // 首次创建（此后窗口常驻，后端 hide/show 复用，不再走这里）：后端建为不可见，
  // 这里等外观同步 + 首帧绘制完成后才 show，避免新建 WKWebView 首帧未应用
  // 透明/主题时闪一下默认底色。
  // 双层 requestAnimationFrame 确保至少一帧已提交；show 失败由后端 1.2s 兜底。
  await syncAppearance();
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      void win.show().then(() => win.setFocus()).catch(() => {
        // 显示失败（窗口已被关等）忽略：后端兜底会再试
      });
    });
  });
});

// 切到系统页时刷新开关状态（外部可能改过：托盘开关监控条、系统设置切外观等）
watch(activeTab, (tab) => {
  if (tab === "system") {
    void loadSystemStates();
  }
});

onBeforeUnmount(() => {
  if (pollTimer !== undefined) {
    clearInterval(pollTimer);
    pollTimer = undefined;
  }
  darkMedia.removeEventListener("change", onMediaChange);
  unlistenFocus?.();
  unlistenShown?.();
  window.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div class="relative h-screen w-screen select-none overflow-hidden px-[6px] pt-[10px] pb-[6px]">
    <!-- 指向菜单栏芯片的箭头：置于卡片之上，底边盖住卡片上边框线，轮廓连成一体 -->
    <div
      class="absolute top-[3px] left-1/2 z-10 h-[14px] w-[14px] -translate-x-1/2 rotate-45 rounded-[3px] border-t border-l border-dp-card-border bg-dp-card-bg"
    />
    <div
      class="relative flex h-full flex-col overflow-hidden rounded-[12px] border border-dp-card-border bg-dp-card-bg text-dp-primary"
      :class="isDarkMode ? 'shadow-[0_14px_34px_rgba(0,0,0,0.5)]' : 'shadow-[0_12px_32px_rgba(15,23,42,0.18)]'"
    >
      <header class="flex h-11 shrink-0 items-center gap-5 px-5">
        <button
          v-for="tab in tabs"
          :key="tab.id"
          class="relative flex h-full cursor-pointer items-center border-0 bg-transparent p-0 text-[13.5px] transition-colors duration-150 motion-reduce:transition-none"
          :class="activeTab === tab.id ? 'font-semibold text-dp-primary' : 'text-dp-muted hover:text-dp-secondary'"
          @click="activeTab = tab.id"
        >
          {{ tab.label }}
          <span
            v-if="activeTab === tab.id"
            class="absolute bottom-0 left-0 h-[2px] w-full rounded-full bg-[#f5a623]"
          />
        </button>
      </header>

      <!-- 清理释放 -->
      <div v-if="activeTab === 'clean'" class="flex min-h-0 flex-1 flex-col">
        <section class="flex shrink-0 items-center gap-4 px-5 pt-1.5 pb-4">
          <svg viewBox="0 0 64 64" class="h-14 w-14 shrink-0" aria-hidden="true">
            <defs>
              <linearGradient id="dp-hex" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0%" stop-color="#ffd66b" />
                <stop offset="100%" stop-color="#dd8a1c" />
              </linearGradient>
            </defs>
            <path
              d="M32 3 57 17v30L32 61 7 47V17z"
              fill="none"
              stroke="url(#dp-hex)"
              stroke-width="3.4"
              stroke-linejoin="round"
            />
            <path
              d="M32 13 49 23v18L32 51 15 41V23z"
              fill="rgba(245,166,35,0.08)"
              stroke="rgba(245,166,35,0.35)"
              stroke-width="1.6"
              stroke-linejoin="round"
            />
            <g stroke="#f5a623" stroke-width="2.2" fill="none" stroke-linecap="round">
              <circle cx="32" cy="32" r="7" />
              <path d="M32 18.5v4M32 41.5v4M18.5 32h4M41.5 32h4M22.5 22.5l3 3M38.5 38.5l3 3M41.5 22.5l-3 3M25.5 38.5l-3 3" />
            </g>
          </svg>
          <div class="min-w-0">
            <div class="text-[19px] leading-[1.25] font-bold">{{ heroTitle }}</div>
            <div class="mt-1 text-[12.5px] text-dp-muted">{{ heroDesc }}</div>
          </div>
        </section>

        <div class="h-px shrink-0 bg-dp-divider" />

        <div class="shrink-0 px-5 pt-3 pb-3.5">
          <div class="flex items-center gap-2">
            <el-icon class="text-dp-muted" :size="15"><Cpu /></el-icon>
            <span class="text-[13px] text-dp-secondary">{{ t("statusPop.memoryUsage") }}</span>
            <span
              class="text-[16px] font-semibold tabular-nums"
              :style="{ color: memLevelColor }"
              >{{ memPercent }}%</span
            >
            <button
              class="ml-auto cursor-pointer border-0 bg-transparent p-0 text-[13px] text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep disabled:cursor-default disabled:opacity-50 motion-reduce:transition-none"
              :disabled="releasing"
              @click="onRelease"
            >
              {{ releasing ? t("statusPop.releasing") : t("statusPop.release") }}
            </button>
          </div>
          <!-- 内存水位条：随三色档位变色 -->
          <div class="mt-2.5 h-[3px] overflow-hidden rounded-full bg-dp-divider">
            <div
              class="h-full rounded-full transition-[width] duration-300 motion-reduce:transition-none"
              :style="{ width: `${memPercent}%`, backgroundColor: memLevelColor }"
            />
          </div>
        </div>

        <div
          class="min-h-0 flex-1 overflow-y-auto px-2 pb-2 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <div
            v-for="app in apps"
            :key="app.key"
            class="group relative flex h-9 items-center gap-2.5 rounded-[6px] px-3 transition-colors duration-120 hover:bg-dp-hover-bg motion-reduce:transition-none"
          >
            <span
              class="absolute top-1/2 left-0 h-[18px] w-[3px] -translate-y-1/2 rounded-full bg-[#f5a623] opacity-0 transition-opacity duration-120 group-hover:opacity-100 motion-reduce:transition-none"
            />
            <img
              v-if="app.icon"
              :src="app.icon"
              alt=""
              class="h-[20px] w-[20px] shrink-0 rounded-[4px] object-contain"
            />
            <span
              v-else
              class="flex h-[20px] w-[20px] shrink-0 items-center justify-center rounded-[5px] bg-dp-hover-bg text-[10px] font-semibold text-dp-secondary"
            >
              {{ app.name.slice(0, 1).toUpperCase() }}
            </span>
            <span class="min-w-0 flex-1 truncate text-[13px] text-dp-primary">{{ app.name }}</span>
            <!-- 非应用进程（无 .app 包）无法安全结束：始终只显示内存 -->
            <span
              v-if="!app.bundle"
              class="text-[12.5px] font-semibold tabular-nums text-dp-primary"
              >{{ fmtMem(app.memory) }}</span
            >
            <!-- 应用行悬停：内存数值切换为「关闭 + ⓘ」，与设计稿一致 -->
            <template v-else>
              <span
                class="text-[12.5px] font-semibold tabular-nums text-dp-primary group-hover:hidden"
                >{{ fmtMem(app.memory) }}</span
              >
              <span class="hidden items-center gap-1 group-hover:flex">
                <button
                  class="flex cursor-pointer items-center border-0 bg-transparent p-0 text-[13px] leading-none text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep disabled:cursor-default disabled:opacity-50 motion-reduce:transition-none"
                  :disabled="quitting.has(app.key)"
                  @click="onQuit(app)"
                >
                  {{ quitting.has(app.key) ? t("statusPop.quitting") : t("statusPop.quit") }}
                </button>
                <el-tooltip
                  effect="dark"
                  placement="bottom"
                  :offset="7"
                  :show-after="120"
                  popper-class="!rounded-[7px] !border-none !bg-[#141416] !px-3 !py-2 !text-[12.5px] !font-medium !leading-[1.5] !text-[#f5f7fa] [&_.el-popper\_\_arrow:before]:!border-[#141416] [&_.el-popper\_\_arrow:before]:!bg-[#141416]"
                >
                  <template #content>{{ t("statusPop.quitWarn") }}</template>
                  <!-- EP 无描边版 Info 图标：内联 SVG 描边圆 + i，与设计稿一致 -->
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    aria-hidden="true"
                    class="h-[14px] w-[14px] cursor-help text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep motion-reduce:transition-none"
                  >
                    <circle cx="12" cy="12" r="9" stroke-width="1.6" />
                    <circle cx="12" cy="8.1" r="1.05" fill="currentColor" stroke="none" />
                    <path d="M12 11.2v5.2" stroke-width="1.8" stroke-linecap="round" />
                  </svg>
                </el-tooltip>
              </span>
            </template>
          </div>
          <div v-if="apps.length === 0" class="py-8 text-center text-[12px] text-dp-tertiary">
            {{ t("statusPop.noProcess") }}
          </div>
        </div>
      </div>

      <!-- 系统功能 -->
      <div v-else class="flex min-h-0 flex-1 flex-col">
        <!-- 顶部指标：温度 / 风扇 / 磁盘占用 -->
        <section class="grid shrink-0 grid-cols-3 px-3 pt-4 pb-3.5">
          <div class="text-center">
            <div class="text-[22px] leading-none font-bold">{{ tempText }}</div>
            <div class="mt-1.5 text-[12px] text-dp-muted">{{ t("statusPop.system.cpuTemp") }}</div>
          </div>
          <div class="text-center">
            <div class="text-[22px] leading-none font-bold">{{ fanText }}</div>
            <div class="mt-1.5 text-[12px] text-dp-muted">{{ t("statusPop.system.fanSpeed") }}</div>
          </div>
          <div class="text-center">
            <div class="text-[22px] leading-none font-bold">{{ diskPercentText }}</div>
            <div class="mt-1.5 text-[12px] text-dp-muted">{{ t("statusPop.system.diskUsage") }}</div>
          </div>
        </section>

        <div class="h-px shrink-0 bg-dp-divider" />

        <!-- 磁盘 / 网络行 -->
        <section class="shrink-0 px-3 pt-3.5">
          <div class="flex items-center gap-2.5">
            <el-icon :size="16" class="shrink-0 text-dp-tertiary"><Box /></el-icon>
            <span class="min-w-0 truncate text-[13px] text-dp-secondary">
              {{ t("statusPop.system.diskAvail", { free: diskFreeText, total: diskTotalText }) }}
            </span>
            <button
              class="ml-auto shrink-0 cursor-pointer border-0 bg-transparent p-0 text-[13px] text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep motion-reduce:transition-none"
              @click="mainOpen(undefined, 'monitor')"
            >
              {{ t("statusPop.system.hardwareInfo") }}
            </button>
          </div>
          <div class="mt-2.5 flex items-center gap-2.5">
            <!-- EP 无 Globe 图标：内联 SVG 描边地球 -->
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              aria-hidden="true"
              class="h-[16px] w-[16px] shrink-0 text-dp-tertiary"
            >
              <circle cx="12" cy="12" r="9" stroke-width="1.6" />
              <ellipse cx="12" cy="12" rx="4" ry="9" stroke-width="1.3" />
              <path d="M3 12h18" stroke-width="1.3" />
            </svg>
            <span class="flex min-w-0 items-center gap-1.5 text-[13px]">
              <el-icon :size="13" class="shrink-0 text-[#3d8bfd]"><Top /></el-icon>
              <span class="font-medium tabular-nums text-dp-secondary">{{ netUpText }}</span>
              <el-icon :size="13" class="ml-1 shrink-0 text-[#34d399]"><Bottom /></el-icon>
              <span class="font-medium tabular-nums text-dp-secondary">{{ netDownText }}</span>
            </span>
            <button
              class="ml-auto shrink-0 cursor-pointer border-0 bg-transparent p-0 text-[13px] text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep disabled:cursor-default disabled:opacity-50 motion-reduce:transition-none"
              :disabled="speedTesting"
              @click="onSpeedTest"
            >
              {{ speedTesting ? t("statusPop.speedTesting") : t("statusPop.system.speedTest") }}
            </button>
          </div>
        </section>

        <!-- 网络速率趋势图（下载蓝 / 上传绿） -->
        <div class="shrink-0 px-3 pt-2.5">
          <svg
            viewBox="0 0 320 72"
            preserveAspectRatio="none"
            class="h-[72px] w-full"
            aria-hidden="true"
          >
            <defs>
              <linearGradient id="dp-net-down" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="rgba(61,139,253,0.32)" />
                <stop offset="100%" stop-color="rgba(61,139,253,0.02)" />
              </linearGradient>
              <linearGradient id="dp-net-up" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="rgba(52,211,153,0.28)" />
                <stop offset="100%" stop-color="rgba(52,211,153,0.02)" />
              </linearGradient>
            </defs>
            <path v-if="upPaths.area" :d="upPaths.area" fill="url(#dp-net-up)" />
            <path v-if="downPaths.area" :d="downPaths.area" fill="url(#dp-net-down)" />
            <path
              v-if="upPaths.line"
              :d="upPaths.line"
              fill="none"
              stroke="#34d399"
              stroke-width="1.4"
            />
            <path
              v-if="downPaths.line"
              :d="downPaths.line"
              fill="none"
              stroke="#3d8bfd"
              stroke-width="1.4"
            />
          </svg>
        </div>

        <!-- 系统开关网格 -->
        <section
          class="min-h-0 flex-1 overflow-y-auto px-3 pt-2.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <div class="grid grid-cols-2 gap-2">
            <div
              v-for="item in toggleItems"
              :key="item.key"
              class="flex items-center gap-2 rounded-[10px] border border-dp-card-border bg-dp-btn-bg px-2.5 py-2.5"
            >
              <el-icon :size="16" class="shrink-0 text-[#f5a623]">
                <component :is="item.icon" />
              </el-icon>
              <div class="min-w-0 flex-1">
                <div class="truncate text-[12.5px] leading-[1.2] text-dp-primary">{{ item.label }}</div>
                <div
                  class="mt-0.5 text-[11px] leading-[1.2]"
                  :class="toggles[item.key] ? 'text-[#34d399]' : 'text-[#f5a623]'"
                >
                  {{ toggles[item.key] ? t("statusPop.system.on") : t("statusPop.system.off") }}
                </div>
              </div>
              <el-switch
                size="small"
                style="--el-switch-on-color: #f5a623"
                :model-value="toggles[item.key] === true"
                @change="(v: string | number | boolean) => onToggle(item.key, Boolean(v))"
              />
            </div>
          </div>
        </section>

      </div>

      <!-- 底栏：设置 / 打开主面板 / 反馈（两个 tab 共用） -->
      <footer
        class="flex h-[52px] shrink-0 items-center justify-between border-t border-dp-tabbar-border bg-dp-tabbar-bg px-4"
      >
        <button
          class="flex h-8 w-8 cursor-pointer items-center justify-center border-0 bg-transparent p-0 transition-colors duration-150 motion-reduce:transition-none"
          :class="menuOpen ? 'text-dp-primary' : 'text-dp-tertiary hover:text-dp-primary'"
          :title="t('statusPop.system.openSettings')"
          @click="menuOpen = !menuOpen"
        >
          <el-icon :size="17"><Setting /></el-icon>
        </button>
        <button
          class="cursor-pointer rounded-[8px] border-0 bg-dp-btn-bg px-9 py-2 text-[13px] font-medium text-dp-primary transition-colors duration-150 hover:bg-dp-btn-hover-bg motion-reduce:transition-none"
          @click="mainOpen()"
        >
          {{ t("statusPop.system.openPet") }}
        </button>
        <button
          class="flex h-8 w-8 cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-dp-tertiary transition-colors duration-150 hover:text-dp-primary motion-reduce:transition-none"
          :title="t('statusPop.system.feedback')"
          @click="mainOpen('chat')"
        >
          <el-icon :size="17"><ChatDotRound /></el-icon>
        </button>
      </footer>

      <!-- ⚙️ 弹出菜单：浮层窗口内手绘（设计稿样式），遮罩点击/ Esc 关闭 -->
      <div v-if="menuOpen" class="fixed inset-0 z-40" @click="menuOpen = false" />
      <div
        v-if="menuOpen"
        class="absolute bottom-[58px] left-3 z-50 w-[196px] overflow-hidden rounded-[10px] border border-dp-card-border bg-dp-panel-bg py-1 shadow-[0_12px_32px_rgba(0,0,0,0.25)]"
      >
        <template v-for="(item, i) in menuItems" :key="item.key">
          <div v-if="i > 0" class="mx-3 h-px bg-dp-divider" />
          <button
            class="flex w-full cursor-pointer items-center border-0 bg-transparent px-4 py-2.5 text-left text-[13.5px] leading-[1.4] text-dp-primary transition-colors duration-150 hover:bg-dp-hover-bg motion-reduce:transition-none"
            @click="onMenuAction(item.key)"
          >
            {{ item.label }}
          </button>
        </template>
      </div>
    </div>
  </div>
</template>
