<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { Box, DataAnalysis, Delete, InfoFilled, Loading, WarningFilled } from "@element-plus/icons-vue";
import { homeDir } from "@tauri-apps/api/path";
import {
  cancelDiskCleanup,
  cleanAppCache as cleanAppCacheCmd,
  deleteDiskCleanup,
  getDiskUsage,
  openFullDiskAccess,
  planDiskCleanup,
  scanAppCache as scanAppCacheCmd,
  scanDiskCleanup,
} from "@/api/cleanup";
import { openDiskAnalyzer } from "@/api/disk";
import { getPlatform } from "@/api/system";
import type {
  AppCacheScanResult,
  CleanupEvent,
  CleanupRemovalMode,
  DiskCandidate,
  DiskUsage,
  RemovalPlan,
} from "@/types";

const { t } = useI18n();

type Phase = "idle" | "scanning" | "scanned" | "deleting" | "done";
/** 快速清理的三类内容：Rust target 构建目录 / 缓存 / 全部日志 */
type QuickCategory = "target" | "cache" | "logs";
/** 归入「缓存」的额外规则（npm 的 _cacache 分类是 toolchain，但语义是缓存） */
const CACHE_RULE_IDS = new Set(["npm-cacache"]);

const phase = ref<Phase>("idle");
const root = ref("");
const logDays = ref(7);

// 快速清理：勾选类别 → 扫描 → 自动勾选命中项 → 打开复核清单（删除仍需确认）
const quickTarget = ref(true);
const quickCache = ref(true);
const quickLogs = ref(true);
/** 当前扫描是否由快速清理发起（scanDone 时据此自动勾选与复核） */
const quickMode = ref(false);
/** 深度扫描（完整遍历）；关闭时用更浅的深度与更小的访问预算换取速度。偏好持久化。 */
const DEEP_SCAN_KEY = "deskpet.cleanup.deepScan";
const deepScan = ref(localStorage.getItem(DEEP_SCAN_KEY) !== "0");
watch(deepScan, (value) => localStorage.setItem(DEEP_SCAN_KEY, value ? "1" : "0"));
const QUICK_KEYS: QuickCategory[] = ["target", "cache", "logs"];

function quickEnabled(key: QuickCategory): boolean {
  return key === "target" ? quickTarget.value : key === "cache" ? quickCache.value : quickLogs.value;
}

function toggleQuick(key: QuickCategory) {
  if (key === "target") {
    quickTarget.value = !quickTarget.value;
  } else if (key === "cache") {
    quickCache.value = !quickCache.value;
  } else {
    quickLogs.value = !quickLogs.value;
  }
}
const candidates = ref<DiskCandidate[]>([]);
const stats = reactive({
  count: 0,
  bytes: 0,
  errors: 0,
  truncated: false,
  complete: true,
  durationMs: 0,
  walkMs: 0,
  resolveMs: 0,
});
const progress = reactive({ dirs: 0, files: 0, bytes: 0, current: "" });
const removal = reactive({
  removed: 0,
  failed: 0,
  bytes: 0,
  freedBytes: 0,
  freeBefore: 0,
  freeAfter: 0,
  failures: [] as { path: string; error: string }[],
});

// 勾选待清理项（key 为展示路径；Set 变更时整体替换以触发更新）
const selectedPaths = ref(new Set<string>());

// 复核清单：删除计划 + 模式（默认回收站，可恢复）
const reviewOpen = ref(false);
const planLoading = ref(false);
const plan = ref<RemovalPlan | null>(null);
const removalMode = ref<CleanupRemovalMode>("trash");
// 删除计划序号：选择变化或关闭复核后，旧请求的响应必须丢弃。
let planSeq = 0;

// 复核清单区块（打开时滚动到可见区，避免长列表下区块渲染在视口外像"没反应"）
const reviewSectionRef = ref<HTMLElement | null>(null);

watch(reviewOpen, (open) => {
  if (!open) {
    return;
  }
  void nextTick(() => {
    reviewSectionRef.value?.scrollIntoView({ behavior: "smooth", block: "start" });
  });
});

function invalidatePlan() {
  planSeq += 1;
  reviewOpen.value = false;
  planLoading.value = false;
  plan.value = null;
}

const activeJobId = ref("");
const scanJobId = ref("");
const stream = ref<EventSource | null>(null);

// 扫描目录所在卷的磁盘占用，进入工具/切换目录时异步刷新
const disk = ref<DiskUsage | null>(null);
const diskLoading = ref(false);
let diskSeq = 0;

// 可扫描卷（外接/网络卷；根分区不允许整卷扫描）
// 实时预览（扫描中只读）
const scanningPreview = ref<{ name: string; bytes: number; files: number }[]>([]);
const isMac = ref(false);

// 手动输入路径（目录选择器看不到 /tmp 等隐藏目录时直接粘贴路径）
let homeDirCache = "";

// 应用缓存：AI 工具 / 编辑器的缓存目录（只清缓存，不动配置 / 登录态 / 会话）
const appCache = ref<AppCacheScanResult | null>(null);
const appCacheScanning = ref(false);
const appCacheCleaning = ref(false);
const appCacheSelected = ref(new Set<string>());

async function scanAppCache() {
  if (appCacheScanning.value) {
    return;
  }
  appCacheScanning.value = true;
  try {
    appCache.value = await scanAppCacheCmd();
    // 默认不勾选：缓存目录旁边可能就是登录态，必须显式选择
    appCacheSelected.value = new Set();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    appCacheScanning.value = false;
  }
}

function toggleAppCache(path: string) {
  const next = new Set(appCacheSelected.value);
  if (next.has(path)) {
    next.delete(path);
  } else {
    next.add(path);
  }
  appCacheSelected.value = next;
}

async function cleanAppCache() {
  const paths = [...appCacheSelected.value];
  if (paths.length === 0 || appCacheCleaning.value) {
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("toolbox.tools.cleanup.appCache.confirm", { n: paths.length }),
      t("common.confirm"),
      {
        type: "warning",
        confirmButtonText: t("common.confirm"),
        cancelButtonText: t("common.cancel"),
      },
    );
  } catch {
    return;
  }
  appCacheCleaning.value = true;
  try {
    const removed = await cleanAppCacheCmd(paths);
    ElMessage.success(t("toolbox.tools.cleanup.appCache.cleaned", { n: removed }));
    await scanAppCache();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    appCacheCleaning.value = false;
  }
}

const busy = computed(() => phase.value === "scanning" || phase.value === "deleting");
const statusVisible = computed(() => phase.value !== "idle");

/** 快速清理启用的类别（顺序即展示顺序）。 */
const quickCategories = computed<QuickCategory[]>(() =>
  (["target", "cache", "logs"] as QuickCategory[]).filter((category) =>
    category === "target" ? quickTarget.value : category === "cache" ? quickCache.value : quickLogs.value,
  ),
);

function isQuickMatch(item: DiskCandidate, category: QuickCategory): boolean {
  switch (category) {
    case "target":
      return item.ruleId === "rust-target";
    case "cache":
      return (
        item.reclaim !== "trash" &&
        item.ruleId !== "log-files" &&
        item.ruleId !== "logs-upper" &&
        item.ruleId !== "logs-lower" &&
        (item.category === "cache" || CACHE_RULE_IDS.has(item.ruleId))
      );
    case "logs":
      // *.log 文件 + Logs/logs 目录（目录命中后其内部不再单独产出候选，必须整体纳入才算“全部日志”）
      return item.ruleId === "log-files" || item.ruleId === "logs-upper" || item.ruleId === "logs-lower";
  }
}

function quickMatches(item: DiskCandidate): boolean {
  return quickCategories.value.some((category) => isQuickMatch(item, category));
}

/** 快速清理结果按类别汇总（数量 + 字节）。 */
const quickSummary = computed(() =>
  quickCategories.value.map((category) => {
    const items = candidates.value.filter((item) => isQuickMatch(item, category));
    return {
      category,
      count: items.length,
      bytes: items.reduce((sum, item) => sum + item.bytes, 0),
    };
  }),
);

const quickTotalCount = computed(() =>
  quickSummary.value.reduce((sum, row) => sum + row.count, 0),
);

/** 扫描结果的分类汇总（按大小降序，最多 6 类）。 */
const categorySummary = computed(() => {
  const map = new Map<string, { count: number; bytes: number }>();
  for (const item of candidates.value) {
    const row = map.get(item.category) ?? { count: 0, bytes: 0 };
    row.count += 1;
    row.bytes += item.bytes;
    map.set(item.category, row);
  }
  return [...map.entries()]
    .map(([category, row]) => ({ category, ...row }))
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, 6);
});

const totalBytes = computed(() =>
  phase.value === "done" ? removal.bytes : stats.bytes || progress.bytes,
);

/** 实测释放与估算明显不符时（<90%）给出解释。 */
const freedExplainVisible = computed(
  () =>
    phase.value === "done" &&
    removalMode.value === "permanent" &&
    removal.freedBytes > 0 &&
    removal.freedBytes < removal.bytes * 0.9,
);

const diskPercent = computed(() => {
  if (!disk.value || disk.value.total <= 0) {
    return 0;
  }
  const used = disk.value.total - disk.value.available;
  return Math.min(100, (used / disk.value.total) * 100);
});

/** 用量条颜色：≥90% 红、≥75% 橙，其余走强调色渐变。 */
const diskBarClass = computed(() => {
  if (diskPercent.value >= 90) {
    return "bg-[var(--el-color-danger)]";
  }
  if (diskPercent.value >= 75) {
    return "bg-[var(--el-color-warning)]";
  }
  return "bg-[linear-gradient(90deg,var(--dp-accent),var(--dp-accent-deep,#2f7de1))]";
});

const phaseText = computed(() => {
  switch (phase.value) {
    case "scanning":
      return t("toolbox.tools.cleanup.scanning");
    case "deleting":
      return t("toolbox.tools.cleanup.deleting");
    case "scanned":
      return t("toolbox.tools.cleanup.scanned");
    case "done":
      return t("toolbox.tools.cleanup.done");
    default:
      return "";
  }
});

/** 状态点颜色：删除中/部分失败橙色，完成绿色，其余强调色。 */
const statusDotClass = computed(() => {
  if (phase.value === "deleting" || (phase.value === "done" && removal.failed > 0)) {
    return "bg-[var(--el-color-warning)]";
  }
  if (phase.value === "scanned" || phase.value === "done") {
    return "bg-[var(--el-color-success)]";
  }
  return "bg-dp-accent";
});

/** 预览条宽度：按当前预览里的最大字节占比。 */
function previewPercent(bytes: number): number {
  const max = Math.max(...scanningPreview.value.map((item) => item.bytes), 1);
  return Math.max(4, Math.round((bytes / max) * 100));
}

function fmt(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value >= 100 || index === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[index]}`;
}

/** 异步查询扫描目录所在卷的磁盘占用；序号防竞态，失败时静默收起用量条。 */
async function loadDiskUsage(path: string) {
  const seq = ++diskSeq;
  diskLoading.value = true;
  try {
    const usage = await getDiskUsage(path);
    if (seq === diskSeq) {
      disk.value = usage;
    }
  } catch {
    if (seq === diskSeq) {
      disk.value = null;
    }
  } finally {
    if (seq === diskSeq) {
      diskLoading.value = false;
    }
  }
}

async function onOpenAnalyzer() {
  try {
    await openDiskAnalyzer();
  } catch (e) {
    ElMessage.error(t("toolbox.tools.cleanup.failed", { err: String(e) }));
  }
}

async function onOpenFullDiskAccess() {
  try {
    await openFullDiskAccess();
  } catch (e) {
    ElMessage.error(t("toolbox.tools.cleanup.failed", { err: String(e) }));
  }
}

function closeStream() {
  stream.value?.close();
  stream.value = null;
}

function resetResults() {
  if (busy.value) {
    return;
  }
  closeStream();
  phase.value = "idle";
  candidates.value = [];
  selectedPaths.value = new Set();
  planSeq += 1;
  reviewOpen.value = false;
  planLoading.value = false;
  plan.value = null;
  removalMode.value = "trash";
  Object.assign(stats, {
    count: 0,
    bytes: 0,
    errors: 0,
    truncated: false,
    complete: true,
    durationMs: 0,
    walkMs: 0,
    resolveMs: 0,
  });
  Object.assign(progress, { dirs: 0, files: 0, bytes: 0, current: "" });
  scanningPreview.value = [];
  Object.assign(removal, {
    removed: 0,
    failed: 0,
    bytes: 0,
    freedBytes: 0,
    freeBefore: 0,
    freeAfter: 0,
    failures: [],
  });
  scanJobId.value = "";
  activeJobId.value = "";
}

function connect(jobId: string, url: string) {
  closeStream();
  activeJobId.value = jobId;
  const source = new EventSource(url);
  stream.value = source;
  source.onmessage = (event) => {
    let data: CleanupEvent;
    try {
      data = JSON.parse(event.data) as CleanupEvent;
    } catch {
      return;
    }
    handleEvent(data);
  };
  source.onerror = () => {
    // 正常结束时前端会主动 close；走到这里说明连接意外中断
    if (phase.value === "scanning") {
      closeStream();
      candidates.value = [];
      phase.value = "idle";
      ElMessage.error(t("toolbox.tools.cleanup.connectFail"));
    } else if (phase.value === "deleting") {
      closeStream();
      const jobId = activeJobId.value;
      if (jobId) {
        void cancelDiskCleanup(jobId).catch(() => {});
      }
      phase.value = "done";
      ElMessage.error(t("toolbox.tools.cleanup.connectFail"));
    }
  };
}

/** 删除过程中磁盘统计的防抖刷新：每删一项都会逼近真实占用，但连续删除时合并请求。 */
let diskRefreshTimer: ReturnType<typeof setTimeout> | undefined;

function scheduleDiskUsageRefresh(): void {
  if (diskRefreshTimer !== undefined || !root.value) {
    return;
  }
  diskRefreshTimer = setTimeout(() => {
    diskRefreshTimer = undefined;
    // 回调里读实时 root.value：挂起期间用户切换了目录也不会刷错对象
    void loadDiskUsage(root.value ?? "");
  }, 220);
}

function handleEvent(data: CleanupEvent) {
  switch (data.type) {
    case "started":
      progress.current = data.root;
      break;
    case "progress":
      progress.dirs = data.dirs;
      progress.files = data.files;
      progress.bytes = data.bytes;
      progress.current = data.current;
      break;
    case "found":
      candidates.value.push(...data.items);
      break;
    case "preview":
      scanningPreview.value = data.entries;
      break;
    case "scanDone":
      Object.assign(stats, {
        count: data.count,
        bytes: data.bytes,
        errors: data.errors,
        truncated: data.truncated,
        complete: data.complete,
        durationMs: data.durationMs,
        walkMs: data.walkMs ?? 0,
        resolveMs: data.resolveMs ?? 0,
      });
      progress.files = data.files;
      progress.bytes = data.bytes;
      if (quickMode.value) {
        // 快速清理：只勾选 target / 缓存 / 日志三类命中项，并直接进入复核
        const quick = candidates.value.filter(quickMatches);
        selectedPaths.value = new Set(quick.map((item) => item.path));
        phase.value = "scanned";
        closeStream();
        if (quick.length > 0) {
          void openReview();
        } else {
          ElMessage.info(t("toolbox.tools.cleanup.quick.empty"));
        }
        break;
      }
      // 默认只勾选规则表标记的安全项（Risky/Caution 需用户手动选）
      selectedPaths.value = new Set(
        candidates.value
          .filter((item) => item.defaultSelected && item.risk === "safe")
          .map((item) => item.path),
      );
      phase.value = "scanned";
      closeStream();
      break;
    case "deleting":
      progress.current = data.path;
      break;
    case "deleted":
      if (data.ok) {
        removal.removed += 1;
        removal.bytes += data.bytes;
        // 每删一项刷新上方磁盘占用，让清理进度更直观
        scheduleDiskUsageRefresh();
        // 已删除项退出勾选集
        const next = new Set(selectedPaths.value);
        next.delete(data.path);
        selectedPaths.value = next;
      } else {
        removal.failed += 1;
      }
      break;
    case "deleteDone":
      removal.removed = data.removed;
      removal.failed = data.failed;
      removal.bytes = data.bytes;
      removal.freedBytes = data.freedBytes;
      removal.freeBefore = data.freeBefore;
      removal.freeAfter = data.freeAfter;
      removal.failures = data.failures;
      phase.value = "done";
      quickMode.value = false;
      invalidatePlan();
      closeStream();
      // 收尾兜底：防抖窗口内的最后几条删除也要体现在磁盘统计里
      scheduleDiskUsageRefresh();
      if (data.failed > 0) {
        ElMessage.warning(
          t("toolbox.tools.cleanup.deletePartial", {
            count: data.removed,
            failed: data.failed,
            size: fmt(data.bytes),
          }),
        );
      } else {
        ElMessage.success(
          t("toolbox.tools.cleanup.deleteDone", {
            count: data.removed,
            size: fmt(data.freedBytes || data.bytes),
          }),
        );
      }
      break;
    case "cancelled":
      closeStream();
      invalidatePlan();
      if (data.mode === "scan") {
        candidates.value = [];
        phase.value = "idle";
        quickMode.value = false;
      } else {
        phase.value = "done";
      }
      ElMessage.info(t("toolbox.tools.cleanup.cancelled"));
      break;
    case "failed":
      closeStream();
      invalidatePlan();
      if (data.mode === "scan") {
        candidates.value = [];
        phase.value = "idle";
        quickMode.value = false;
      } else {
        phase.value = "done";
      }
      ElMessage.error(data.error);
      break;
  }
}

/**
 * 快速清理：以当前用户目录为根扫描，日志时间设为「全部」，
 * 扫描完成后自动勾选 target / 缓存 / 日志并打开复核清单。
 */
async function startQuickScan() {
  if (busy.value) {
    return;
  }
  if (quickCategories.value.length === 0) {
    ElMessage.warning(t("toolbox.tools.cleanup.quick.noneSelected"));
    return;
  }
  // 快速清理固定以当前用户目录为根（与普通扫描的目录选择无关）
  const home = homeDirCache || (await homeDir().catch(() => ""));
  if (home) {
    root.value = home;
  }
  if (!root.value) {
    ElMessage.warning(t("toolbox.tools.cleanup.rootInvalid"));
    return;
  }
  if (quickLogs.value) {
    // 「所有的 log 文件」：0 = 不限修改时间
    logDays.value = 0;
  }
  await beginScan(true);
}

/** 退出快速模式（丢弃待复核的计划，保留扫描结果）。 */
function exitQuick() {
  if (busy.value) {
    return;
  }
  invalidatePlan();
  quickMode.value = false;
}

async function beginScan(quick: boolean) {
  if (!root.value) {
    ElMessage.warning(t("toolbox.tools.cleanup.rootInvalid"));
    return;
  }
  resetResults();
  quickMode.value = quick;
  phase.value = "scanning";
  try {
    const job = await scanDiskCleanup(root.value, logDays.value, deepScan.value);
    scanJobId.value = job.jobId;
    connect(job.jobId, job.url);
  } catch (e) {
    phase.value = "idle";
    quickMode.value = false;
    ElMessage.error(t("toolbox.tools.cleanup.failed", { err: String(e) }));
  }
}

/** 打开复核清单：后端权威计算 targets/covered/blocked。 */
async function openReview() {
  if (!scanJobId.value || selectedPaths.value.size === 0) {
    return;
  }
  const seq = ++planSeq;
  const requested = [...selectedPaths.value];
  reviewOpen.value = true;
  planLoading.value = true;
  plan.value = null;
  try {
    const nextPlan = await planDiskCleanup(scanJobId.value, requested);
    if (
      seq !== planSeq ||
      selectedPaths.value.size !== requested.length ||
      !requested.every((path) => selectedPaths.value.has(path))
    ) {
      return;
    }
    plan.value = nextPlan;
  } catch (e) {
    if (seq === planSeq) {
      reviewOpen.value = false;
      plan.value = null;
      ElMessage.error(t("toolbox.tools.cleanup.planFailed", { err: String(e) }));
    }
  } finally {
    if (seq === planSeq) {
      planLoading.value = false;
    }
  }
}

/** 复核确认：只删除计划里的 targets（covered 已被吸收，blocked 已被拒绝）。 */
async function confirmReview() {
  const currentPlan = plan.value;
  if (!currentPlan || currentPlan.targets.length === 0) {
    return;
  }
  const paths = currentPlan.targets.map((target) => target.path);
  const permanent = removalMode.value === "permanent";
  try {
    await ElMessageBox.confirm(
      permanent
        ? t("toolbox.tools.cleanup.review.confirmPermanent", {
            count: paths.length,
            size: fmt(currentPlan.reclaim),
          })
        : t("toolbox.tools.cleanup.review.confirmTrash", {
            count: paths.length,
            size: fmt(currentPlan.reclaim),
          }),
      t("toolbox.tools.cleanup.confirmTitle"),
      {
        type: permanent ? "warning" : "info",
        confirmButtonText: permanent
          ? t("toolbox.tools.cleanup.deletePermanently")
          : t("toolbox.tools.cleanup.moveToTrash"),
        cancelButtonText: t("common.cancel"),
      },
    );
  } catch {
    return;
  }

  phase.value = "deleting";
  reviewOpen.value = false;
  Object.assign(removal, {
    removed: 0,
    failed: 0,
    bytes: 0,
    freedBytes: 0,
    freeBefore: 0,
    freeAfter: 0,
    failures: [],
  });
  try {
    const job = await deleteDiskCleanup(scanJobId.value, paths, removalMode.value);
    connect(job.jobId, job.url);
  } catch (e) {
    phase.value = "scanned";
    ElMessage.error(t("toolbox.tools.cleanup.failed", { err: String(e) }));
  }
}

async function stop() {
  const wasScanning = phase.value === "scanning";
  const jobId = activeJobId.value;
  closeStream();
  if (jobId) {
    try {
      await cancelDiskCleanup(jobId);
    } catch {
      // 任务可能已经结束，忽略取消失败
    }
  }
  invalidatePlan();
  if (wasScanning) {
    candidates.value = [];
    phase.value = "idle";
  } else if (phase.value === "deleting") {
    phase.value = "done";
  }
  ElMessage.info(t("toolbox.tools.cleanup.cancelled"));
}

onMounted(async () => {
  try {
    homeDirCache = await homeDir();
    root.value = homeDirCache;
  } catch {
    // 取不到用户目录时由用户手动选择
  }
  isMac.value = (await getPlatform()) === "macos";
});

// 进入工具后刷新家目录所在卷的磁盘占用
watch(root, (value) => {
  if (value) {
    void loadDiskUsage(value);
  }
});

onBeforeUnmount(() => {
  const jobId = activeJobId.value;
  const running = busy.value;
  closeStream();
  if (diskRefreshTimer !== undefined) {
    clearTimeout(diskRefreshTimer);
    diskRefreshTimer = undefined;
  }
  if (running && jobId) {
    void cancelDiskCleanup(jobId).catch(() => {});
  }
});
</script>

<template>
  <div class="flex h-full min-h-0 flex-col">
    <!-- 磁盘占用传送到工具箱标题栏右侧显示 -->
    <Teleport to="#toolbox-toolbar-extra">
      <el-icon v-if="diskLoading" class="is-loading shrink-0 text-dp-accent" :size="12">
        <Loading />
      </el-icon>
      <template v-else-if="disk">
        <div class="h-1 w-14 shrink-0 overflow-hidden rounded-[99px] bg-dp-btn-bg" aria-hidden="true">
          <span
            class="block h-full rounded-[99px] transition-[width] duration-300 motion-reduce:transition-none motion-reduce:opacity-70"
            :class="diskBarClass"
            :style="{ width: `${diskPercent.toFixed(1)}%` }"
          />
        </div>
        <span
          class="min-w-0 truncate text-[10px] text-dp-tertiary"
          :title="t('toolbox.tools.cleanup.diskFree', { size: fmt(disk.available) })"
        >
          {{
            t("toolbox.tools.cleanup.diskUsed", {
              used: fmt(disk.total - disk.available),
              total: fmt(disk.total),
            })
          }}
        </span>
      </template>
    </Teleport>
    <el-scrollbar class="view-scroll">
      <!-- 快速清理：一键扫描并勾选 target / 缓存 / 日志，删除仍走复核清单 -->
      <section
        class="mb-2 rounded-[10px] border border-[color-mix(in_srgb,var(--dp-accent)_30%,var(--dp-card-border))] bg-dp-card-bg px-2.5 py-[9px]"
      >
        <div class="flex items-start gap-2">
          <span
            class="inline-flex size-6 shrink-0 items-center justify-center rounded-dp-md bg-dp-tag-soft text-dp-accent"
          >
            <el-icon :size="13"><Delete /></el-icon>
          </span>
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-1.5">
              <span class="text-[11px] font-semibold text-dp-secondary">
                {{ t("toolbox.tools.cleanup.quick.title") }}
              </span>
              <span
                v-if="quickMode"
                class="ml-auto shrink-0 rounded-full bg-dp-tag-soft px-1.5 py-[1px] text-[10px] text-dp-accent"
              >
                {{ t("toolbox.tools.cleanup.quick.badge") }}
              </span>
            </div>
            <div class="mt-0.5 text-[10px] leading-[1.45] text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.quick.hint") }}
            </div>
          </div>
        </div>
        <div class="mt-2 flex flex-wrap items-center gap-1">
          <button
            v-for="key in QUICK_KEYS"
            :key="key"
            type="button"
            class="focus-ring cursor-pointer rounded-full border px-2 py-[2px] text-[10px] leading-none transition-dp active:scale-[0.95] disabled:cursor-not-allowed disabled:opacity-60"
            :class="
              quickEnabled(key)
                ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[color-mix(in_srgb,var(--dp-accent)_70%,var(--dp-text-primary))]'
                : 'border-dp-card-border bg-dp-card-bg text-dp-muted hover:text-dp-primary'
            "
            :aria-pressed="quickEnabled(key)"
            :disabled="busy"
            @click="toggleQuick(key)"
          >
            {{ t(`toolbox.tools.cleanup.quick.${key}`) }}
          </button>
        </div>
        <div class="mt-1.5 flex items-center gap-1.5">
          <el-checkbox
            v-model="deepScan"
            size="small"
            :disabled="busy"
            class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0"
          >
            {{ t("toolbox.tools.cleanup.quick.deep") }}
          </el-checkbox>
          <span class="text-[10px] text-dp-tertiary">
            {{ t("toolbox.tools.cleanup.quick.deepHint") }}
          </span>
        </div>
        <template v-if="quickMode && phase === 'scanned'">
          <div class="mt-2 flex flex-col gap-[3px] border-t border-dashed border-dp-divider pt-1.5">
            <div
              v-for="row in quickSummary"
              :key="row.category"
              class="flex items-center gap-1.5 text-[10px]"
            >
              <span class="text-dp-muted">{{ t(`toolbox.tools.cleanup.quick.${row.category}`) }}</span>
              <span class="ml-auto tabular-nums text-dp-tertiary">{{ row.count }} · {{ fmt(row.bytes) }}</span>
            </div>
            <div v-if="quickTotalCount === 0" class="text-[10px] text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.quick.empty") }}
            </div>
            <div class="mt-1 flex items-center gap-1.5">
              <el-button size="small" text @click="exitQuick">
                {{ t("toolbox.tools.cleanup.quick.exit") }}
              </el-button>
              <el-button
                size="small"
                type="primary"
                class="ml-auto"
                :disabled="selectedPaths.size === 0 || busy"
                @click="openReview"
              >
                {{ t("toolbox.tools.cleanup.quick.review") }}
              </el-button>
            </div>
          </div>
        </template>
        <el-button
          v-else
          size="small"
          type="primary"
          class="focus-ring mt-2 w-full active:scale-[0.99]"
          :loading="busy && quickMode"
          :disabled="busy"
          @click="startQuickScan"
        >
          {{ t("toolbox.tools.cleanup.quick.start") }}
        </el-button>
        <div
          v-if="!busy"
          class="mt-1.5 flex items-center gap-1 text-[10px] leading-[1.4] text-dp-tertiary"
        >
          <el-icon :size="10" class="shrink-0"><InfoFilled /></el-icon>
          <span class="min-w-0 flex-1">{{ t("toolbox.tools.cleanup.quick.footnote") }}</span>
        </div>
      </section>

      <!-- 应用缓存：AI 工具 / 编辑器的缓存目录，只清缓存不动配置与会话 -->
      <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]">
        <div class="flex items-start gap-2">
          <span
            class="inline-flex size-6 shrink-0 items-center justify-center rounded-dp-md bg-dp-tag-soft text-dp-accent"
          >
            <el-icon :size="13"><Box /></el-icon>
          </span>
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-1.5">
              <span class="text-[11px] font-semibold text-dp-secondary">
                {{ t("toolbox.tools.cleanup.appCache.title") }}
              </span>
              <span v-if="appCache" class="ml-auto shrink-0 text-[10px] tabular-nums text-dp-tertiary">
                {{ fmt(appCache.totalBytes) }}
              </span>
            </div>
            <div class="mt-0.5 text-[10px] leading-[1.45] text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.appCache.hint") }}
            </div>
          </div>
        </div>
        <div
          v-if="appCache"
          class="mt-2 max-h-48 overflow-y-auto rounded-[8px] bg-dp-btn-bg px-1.5 py-1"
        >
          <div
            v-for="entry in appCache.entries"
            :key="entry.path"
            class="flex items-center gap-1.5 rounded-[6px] px-1 py-0.5 hover:bg-dp-hover-bg"
            :title="entry.path"
          >
            <el-checkbox
              class="shrink-0 [&_.el-checkbox\_\_label]:p-0"
              :model-value="appCacheSelected.has(entry.path)"
              :disabled="appCacheCleaning"
              @change="toggleAppCache(entry.path)"
            />
            <span class="shrink-0 text-[10px] font-medium text-dp-muted">{{ entry.tool }}</span>
            <span class="min-w-0 flex-1 truncate text-[10px] text-dp-tertiary">{{ entry.name }}</span>
            <span class="shrink-0 text-[10px] tabular-nums text-dp-tertiary">{{ fmt(entry.bytes) }}</span>
          </div>
          <div v-if="appCache.entries.length === 0" class="py-1 text-center text-[10px] text-dp-tertiary">
            {{ t("toolbox.tools.cleanup.appCache.empty") }}
          </div>
        </div>
        <div class="mt-2 flex gap-1.5">
          <el-button size="small" class="flex-1" :loading="appCacheScanning" @click="scanAppCache">
            {{ t("toolbox.tools.cleanup.appCache.scan") }}
          </el-button>
          <el-button
            v-if="appCacheSelected.size > 0"
            size="small"
            type="danger"
            plain
            class="flex-1"
            :loading="appCacheCleaning"
            @click="cleanAppCache"
          >
            {{ t("toolbox.tools.cleanup.appCache.clean", { n: appCacheSelected.size }) }}
          </el-button>
        </div>
      </section>

      <section
        v-if="statusVisible"
        aria-live="polite"
        class="mb-2 rounded-[10px] border border-[color-mix(in_srgb,var(--dp-accent)_35%,var(--dp-card-border))] bg-dp-card-bg px-2.5 py-[9px]"
      >
        <div class="flex items-center gap-1.5">
          <span class="size-1.5 shrink-0 rounded-full" :class="statusDotClass" aria-hidden="true" />
          <span class="text-xs font-semibold text-dp-secondary">{{ phaseText }}</span>
          <el-icon v-if="busy" class="is-loading text-dp-accent" :size="12"><Loading /></el-icon>
          <span
            class="ml-auto text-[11px] font-semibold tabular-nums text-dp-accent"
            :title="t('toolbox.tools.cleanup.reclaimableHint')"
          >
            {{ fmt(totalBytes) }}
          </span>
        </div>
        <div class="mt-[5px] flex flex-wrap gap-x-2.5 gap-y-1 text-[11px] text-dp-muted">
          <span>
            {{ t("toolbox.tools.cleanup.found") }}
            <span class="tabular-nums">{{ phase === "scanned" ? stats.count : candidates.length }}</span>
          </span>
          <span v-if="phase === 'scanning'">
            {{ progress.dirs }} {{ t("toolbox.tools.cleanup.dirs") }} ·
            {{ progress.files }} {{ t("toolbox.tools.cleanup.files") }}
          </span>
          <span v-if="phase === 'scanned' && stats.durationMs > 0" class="tabular-nums">
            {{ t("toolbox.tools.cleanup.duration") }} {{ (stats.durationMs / 1000).toFixed(1) }}s
          </span>
          <span v-if="phase === 'done'">
            {{ t("toolbox.tools.cleanup.removed") }} <span class="tabular-nums">{{ removal.removed }}</span>
            <template v-if="removal.failed > 0"> · {{ t("toolbox.tools.cleanup.failedCount") }} <span class="tabular-nums">{{ removal.failed }}</span></template>
          </span>
          <span v-if="phase === 'deleting'">
            {{ t("toolbox.tools.cleanup.removed") }} <span class="tabular-nums">{{ removal.removed }}</span> / <span class="tabular-nums">{{ plan?.targets.length ?? candidates.length }}</span>
          </span>
        </div>
        <!-- 分类汇总：扫描完成后按类别展示数量与大小 -->
        <div
          v-if="phase === 'scanned' && categorySummary.length > 0"
          class="mt-1 flex flex-col gap-[2px] border-t border-dashed border-dp-divider pt-1"
        >
          <div
            v-for="row in categorySummary"
            :key="row.category"
            class="flex items-center gap-1.5 text-[10px]"
          >
            <span class="text-dp-muted">{{ t(`toolbox.tools.cleanup.category.${row.category}`) }}</span>
            <span class="ml-auto tabular-nums text-dp-tertiary">{{ row.count }} · {{ fmt(row.bytes) }}</span>
          </div>
        </div>
        <!-- 实测释放：statvfs 前后差值，与估算不等时解释原因 -->
        <div
          v-if="phase === 'done' && removalMode === 'permanent' && removal.freedBytes > 0"
          class="mt-[5px] flex flex-wrap items-center gap-x-2 text-[11px]"
        >
          <span class="font-semibold text-[var(--el-color-success)]">
            {{ t("toolbox.tools.cleanup.freedActual", { size: fmt(removal.freedBytes) }) }}
          </span>
          <span v-if="freedExplainVisible" class="text-[10px] leading-[1.45] text-dp-tertiary">
            {{ t("toolbox.tools.cleanup.freedExplain") }}
          </span>
        </div>
        <div
          class="mt-[5px] truncate rounded-[5px] bg-dp-btn-bg px-1.5 py-0.5 font-[ui-monospace,SFMono-Regular,Menlo,monospace] text-[10px] leading-[1.5] text-dp-tertiary"
          :title="progress.current"
        >
          {{ progress.current }}
        </div>
        <div v-if="busy" class="mt-2 h-[3px] overflow-hidden rounded-[99px] bg-dp-btn-bg" aria-hidden="true">
          <span
            class="block h-full w-[32%] rounded-[99px] bg-[linear-gradient(90deg,var(--dp-accent),var(--dp-accent-deep,#2f7de1))] animate-cleanup-slide motion-reduce:h-full motion-reduce:w-full motion-reduce:opacity-50 motion-reduce:animate-none"
          />
        </div>
        <div v-if="stats.truncated" class="mt-[5px] text-[10px] leading-[1.45] text-[var(--el-color-warning)]">
          {{ t("toolbox.tools.cleanup.truncated") }}
        </div>
        <!-- 扫描预算耗尽：总量是下界，必须显式标注 -->
        <div v-if="!stats.complete && phase === 'scanned'" class="mt-[5px] text-[10px] leading-[1.45] text-[var(--el-color-warning)]">
          {{ t("toolbox.tools.cleanup.incomplete") }}
        </div>
        <div
          v-if="stats.errors > 0 && !busy"
          class="mt-[5px] text-[10px] leading-[1.45] text-[var(--el-color-warning)]"
        >
          {{ t("toolbox.tools.cleanup.errors", { n: stats.errors }) }}
        </div>
        <!-- 实时预览：扫描中只读（完成后才可操作） -->
        <template v-if="phase === 'scanning' && scanningPreview.length > 0">
          <div class="mt-2 flex items-center gap-1.5 text-[10px] text-dp-tertiary">
            {{ t("toolbox.tools.cleanup.scanPreview") }}
          </div>
          <div class="mt-1 flex flex-col gap-[3px]">
            <div v-for="entry in scanningPreview.slice(0, 6)" :key="entry.name" class="flex items-center gap-1.5">
              <span class="min-w-0 flex-1 truncate text-[10px] text-dp-muted" :title="entry.name">
                {{ entry.name || t("toolbox.tools.cleanup.previewOverflow") }}
              </span>
              <div class="h-[3px] w-16 shrink-0 overflow-hidden rounded-[99px] bg-dp-btn-bg" aria-hidden="true">
                <div
                  class="h-full rounded-[99px] bg-dp-accent"
                  :style="{ width: `${previewPercent(entry.bytes)}%` }"
                />
              </div>
              <span class="w-14 shrink-0 text-right text-[10px] text-dp-tertiary">{{ fmt(entry.bytes) }}</span>
            </div>
          </div>
        </template>
      </section>

      <!-- Full Disk Access 引导：权限不足时错误计数偏高（仅 macOS） -->
      <section
        v-if="isMac && stats.errors >= 10 && !busy"
        class="mb-2 rounded-[10px] border border-[color-mix(in_srgb,var(--el-color-warning)_33%,transparent)] bg-dp-card-bg px-2.5 py-[9px]"
      >
        <div class="text-[11px] leading-[1.5] text-dp-muted">
          {{ t("toolbox.tools.cleanup.fdaHint") }}
        </div>
        <el-button size="small" text type="primary" class="mt-1" @click="onOpenFullDiskAccess">
          {{ t("toolbox.tools.cleanup.fdaOpen") }}
        </el-button>
      </section>

      <!-- 复核清单：targets / covered / blocked + 删除方式 -->
      <section
        v-if="reviewOpen"
        ref="reviewSectionRef"
        class="mb-2 rounded-[10px] border border-[color-mix(in_srgb,var(--el-color-warning)_33%,transparent)] bg-dp-card-bg px-2.5 py-[9px]"
      >
        <div class="flex items-center gap-1.5">
          <span class="text-[11px] font-semibold text-dp-secondary">
            {{ t("toolbox.tools.cleanup.review.title") }}
          </span>
          <el-icon v-if="planLoading" class="is-loading text-dp-accent" :size="12"><Loading /></el-icon>
          <el-button size="small" text class="ml-auto" :disabled="planLoading" @click="invalidatePlan">
            {{ t("common.cancel") }}
          </el-button>
        </div>
        <template v-if="plan">
          <div class="mt-1.5 flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
            <span class="text-[16px] font-semibold tabular-nums text-dp-accent">{{ fmt(plan.reclaim) }}</span>
            <span class="text-[11px] text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.review.count", { n: plan.targets.length }) }}
            </span>
            <span v-if="disk" class="w-full text-[10px] text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.review.afterSpace", { size: fmt(disk.available + plan.reclaim) }) }}
            </span>
          </div>
          <div class="mt-1 max-h-24 overflow-y-auto rounded-[8px] bg-dp-btn-bg px-2 py-1">
            <div
              v-for="target in plan.targets.slice(0, 50)"
              :key="target.path"
              class="flex items-center gap-2 text-[10px] leading-[1.5]"
            >
              <span
                class="min-w-0 flex-1 truncate font-[ui-monospace,SFMono-Regular,Menlo,monospace] text-dp-muted"
                :title="target.path"
              >{{ target.path }}</span>
              <span class="shrink-0 tabular-nums text-dp-tertiary">{{ fmt(target.bytes) }}</span>
            </div>
            <div v-if="plan.targets.length > 50" class="text-[10px] text-dp-tertiary">
              …
            </div>
          </div>
          <div v-if="plan.covered.length > 0" class="mt-1 text-[10px] leading-[1.45] text-dp-tertiary">
            {{ t("toolbox.tools.cleanup.review.covered", { n: plan.covered.length }) }}
          </div>
          <template v-if="plan.blocked.length > 0">
            <div class="mt-1 text-[10px] font-semibold text-[var(--el-color-warning)]">
              {{ t("toolbox.tools.cleanup.review.blocked", { n: plan.blocked.length }) }}
            </div>
            <div class="mt-0.5 max-h-20 overflow-y-auto">
              <div
                v-for="blocked in plan.blocked"
                :key="blocked.path"
                class="truncate text-[10px] leading-[1.5] text-dp-tertiary"
                :title="`${blocked.path}: ${blocked.error}`"
              >
                {{ blocked.path }} — {{ blocked.error }}
              </div>
            </div>
          </template>
          <div class="mt-2 border-t border-dashed border-dp-divider pt-1.5">
            <div class="text-[11px] font-semibold text-dp-tertiary">
              {{ t("toolbox.tools.cleanup.review.mode") }}
            </div>
            <div class="mt-1 grid grid-cols-2 gap-1.5">
              <button
                type="button"
                class="cursor-pointer rounded-[8px] border px-2 py-1.5 text-left transition-[border-color,background-color] duration-150 active:scale-[0.98]"
                :class="
                  removalMode === 'trash'
                    ? 'border-[color-mix(in_srgb,var(--dp-accent)_55%,transparent)] bg-dp-tag-soft'
                    : 'border-dp-card-border bg-transparent hover:border-dp-card-hover-border'
                "
                :aria-pressed="removalMode === 'trash'"
                @click="removalMode = 'trash'"
              >
                <span
                  class="flex items-center gap-1 text-[11px] leading-none"
                  :class="removalMode === 'trash' ? 'font-semibold text-dp-accent' : 'text-dp-secondary'"
                >
                  <el-icon :size="11"><Delete /></el-icon>
                  {{ t("toolbox.tools.cleanup.moveToTrash") }}
                </span>
                <span class="mt-1 block text-[10px] leading-[1.4] text-dp-tertiary">
                  {{ t("toolbox.tools.cleanup.review.trashHint") }}
                </span>
              </button>
              <button
                type="button"
                class="cursor-pointer rounded-[8px] border px-2 py-1.5 text-left transition-[border-color,background-color] duration-150 active:scale-[0.98]"
                :class="
                  removalMode === 'permanent'
                    ? 'border-[color-mix(in_srgb,var(--el-color-danger)_40%,transparent)] bg-[color-mix(in_srgb,var(--el-color-danger)_8%,transparent)]'
                    : 'border-dp-card-border bg-transparent hover:border-dp-card-hover-border'
                "
                :aria-pressed="removalMode === 'permanent'"
                @click="removalMode = 'permanent'"
              >
                <span
                  class="flex items-center gap-1 text-[11px] leading-none"
                  :class="removalMode === 'permanent' ? 'font-semibold text-[var(--el-color-danger)]' : 'text-dp-secondary'"
                >
                  <el-icon :size="11"><WarningFilled /></el-icon>
                  {{ t("toolbox.tools.cleanup.deletePermanently") }}
                </span>
                <span class="mt-1 block text-[10px] leading-[1.4] text-dp-tertiary">
                  {{ t("toolbox.tools.cleanup.review.permanentHint") }}
                </span>
              </button>
            </div>
            <el-button
              :type="removalMode === 'permanent' ? 'danger' : 'primary'"
              class="mt-2 w-full [&_.el-button]:ml-0"
              :disabled="plan.targets.length === 0"
              @click="confirmReview"
            >
              {{
                removalMode === "permanent"
                  ? t("toolbox.tools.cleanup.review.confirmPermanent", {
                      count: plan.targets.length,
                      size: fmt(plan.reclaim),
                    })
                  : t("toolbox.tools.cleanup.review.confirmTrash", {
                      count: plan.targets.length,
                      size: fmt(plan.reclaim),
                    })
              }}
            </el-button>
          </div>
        </template>
      </section>
    </el-scrollbar>

    <div class="flex shrink-0 gap-2 border-t border-dp-divider px-px pb-0.5 pt-[7px] [&_.el-button]:ml-0">
      <el-button v-if="busy" plain type="danger" class="flex-1" @click="stop">
        {{ t("toolbox.tools.cleanup.stop") }}
      </el-button>
      <el-button v-else class="flex-1" :icon="DataAnalysis" @click="onOpenAnalyzer">
        {{ t("toolbox.tools.cleanup.deepAnalyze") }}
      </el-button>
    </div>
  </div>
</template>
