<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch, type Component } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox, type TableInstance } from "element-plus";
import {
  Aim,
  ArrowDown,
  Close,
  Collection,
  CopyDocument,
  Delete,
  Document,
  Download,
  Files,
  Folder,
  FolderAdd,
  FolderOpened,
  Grid,
  Loading,
  Memo,
  Notebook,
  Reading,
  Refresh,
  Search,
} from "@element-plus/icons-vue";
import WindowHeader from "@/components/window/WindowHeader.vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { setAppLocale } from "@/i18n";
import { getSettings } from "@/api/settings";
import { applyAccentColor, applyTheme } from "@/lib/theme";
import { startWindowResize, type ResizeDirection } from "@/lib/windowCtl";
import { renderMarkdown } from "@/lib/md";
import { copyToClipboard } from "@/api/clipboard";
import { documentConvert, saveDocumentMarkdown } from "@/api/toolbox";
import { imagesOpenPath, imagesRevealPath } from "@/api/images";
import {
  docsAddDir,
  docsDeleteItem,
  docsListDirs,
  docsListExts,
  docsQuery,
  docsRemoveDir,
  docsScanStart,
  docsTaskCancel,
} from "@/api/docs";
import type { DocsScanProgress, DocDirInfo, DocExtStat, DocItemInfo } from "@/types";

const { t, locale } = useI18n();

const DOCS_MIN = { width: 860, height: 600 };
const PAGE_SIZE = 200;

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

async function closeWindow() {
  try {
    await getCurrentWindow().close();
  } catch {
    // 窗口可能已被销毁
  }
}

function startResize(direction: ResizeDirection, event: PointerEvent) {
  startWindowResize(direction, event, DOCS_MIN);
}

/* ---------- 数据状态 ---------- */
const dirs = ref<DocDirInfo[]>([]);
const searchInput = ref("");
const search = ref("");
const items = ref<DocItemInfo[]>([]);
const hasMore = ref(false);
const total = ref(0);
const loading = ref(false);

/** 各目录扫描进行态(事件驱动) */
const scanState = reactive<Record<number, { scanned: number }>>({});
/** 手动触发的扫描：完成后即使无变化也给出提示 */
const manualScanIds = new Set<number>();
const scanChip = computed(() => {
  let scanned = 0;
  for (const s of Object.values(scanState)) {
    scanned += s.scanned;
  }
  return { scanned, active: Object.keys(scanState).length > 0 };
});

const dirFilter = ref<number | null>(null);
const exts = ref<DocExtStat[]>([]);
const extFilter = ref<string | null>(null);
/** 表头排序(服务端执行,分页顺序一致) */
const sortBy = ref("mtime");
const sortOrder = ref<"asc" | "desc">("desc");
const tableRef = ref<TableInstance>();
/** 回写默认排序箭头时拦截由此触发的 sort-change,避免递归 */
let restoringSort = false;

/* ---------- 派生展示数据 ---------- */
const allCount = computed(() => exts.value.reduce((sum, e) => sum + e.count, 0));
const activeDir = computed(() => dirs.value.find((d) => d.id === dirFilter.value) ?? null);
const scopeTitle = computed(() => (activeDir.value ? baseName(activeDir.value.path) : t("docs.allDocs")));
const hasQueryFilter = computed(() => extFilter.value !== null || search.value !== "");
const hasActiveFilter = computed(() => dirFilter.value !== null || hasQueryFilter.value);

const statCards = computed(() => [
  { key: "docs", label: t("docs.statDocs"), value: String(total.value), icon: Files },
  { key: "dirs", label: t("docs.statDirs"), value: String(dirs.value.length), icon: Folder },
  { key: "types", label: t("docs.statTypes"), value: String(exts.value.length), icon: Collection },
]);

const onboardingSteps = computed(() => [
  { title: t("docs.step1"), desc: t("docs.step1Desc") },
  { title: t("docs.step2"), desc: t("docs.step2Desc") },
  { title: t("docs.step3"), desc: t("docs.step3Desc") },
]);

/** 表格主题变量：覆盖 EP table 默认的浅灰底/边框，跟 dp-* 语义色走 */
const tableVars: Record<string, string> = {
  "--el-table-bg-color": "var(--dp-card-bg)",
  "--el-table-tr-bg-color": "var(--dp-card-bg)",
  "--el-table-header-bg-color": "transparent",
  "--el-table-row-hover-bg-color": "var(--dp-hover-bg)",
  "--el-table-border-color": "var(--dp-divider)",
  "--el-table-text-color": "var(--dp-text-secondary)",
  "--el-table-header-text-color": "var(--dp-text-tertiary)",
};

function baseName(path: string): string {
  const parts = path.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function parentDir(path: string): string {
  const idx = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return idx > 0 ? path.slice(0, idx) : path;
}

/** 行位置：选中目录下显示相对子路径，否则显示完整目录 */
function rowLocation(row: DocItemInfo): string {
  const dir = parentDir(row.path);
  const base = activeDir.value?.path.replace(/[\\/]+$/, "");
  if (base && (dir === base || dir.startsWith(`${base}/`) || dir.startsWith(`${base}\\`))) {
    const rel = dir.slice(base.length).replace(/^[\\/]+/, "");
    return rel || ".";
  }
  return dir;
}

const EXT_ICONS: Record<string, Component> = {
  pdf: Document,
  doc: Memo,
  docx: Memo,
  odt: Memo,
  rtf: Memo,
  xls: Grid,
  xlsx: Grid,
  ods: Grid,
  csv: Grid,
  ppt: Reading,
  pptx: Reading,
  odp: Reading,
  md: Notebook,
  txt: Notebook,
  epub: Notebook,
};

function fileIcon(ext: string): Component {
  return EXT_ICONS[ext.toLowerCase()] ?? Files;
}

function onSortChange({ prop, order }: { prop: string; order: "ascending" | "descending" | null }) {
  if (restoringSort) {
    return;
  }
  if (!order) {
    // 点击表头取消排序:回退默认排序,并把箭头同步回默认列
    sortBy.value = "mtime";
    sortOrder.value = "desc";
    restoringSort = true;
    tableRef.value?.sort("mtime", "descending");
    void nextTick(() => {
      restoringSort = false;
    });
  } else {
    sortBy.value = prop;
    sortOrder.value = order === "ascending" ? "asc" : "desc";
  }
  void refresh();
}

let searchTimer: ReturnType<typeof setTimeout> | undefined;
watch(searchInput, (v) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    search.value = v.trim();
  }, 300);
});

async function loadDirs() {
  try {
    dirs.value = await docsListDirs();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function loadExts() {
  try {
    exts.value = await docsListExts();
    // 当前选中的类型已无文档时自动取消筛选
    if (extFilter.value && !exts.value.some((e) => e.ext === extFilter.value)) {
      extFilter.value = null;
    }
  } catch {
    // 类型列表属增强展示,失败静默
  }
}

/** 查询序号：筛选条件变化后丢弃旧请求的响应，避免慢请求覆盖新结果 */
let querySeq = 0;

async function loadMore() {
  if (loading.value) {
    return;
  }
  const seq = querySeq;
  loading.value = true;
  try {
    const page = await docsQuery({
      dirId: dirFilter.value ?? undefined,
      search: search.value,
      ext: extFilter.value ?? undefined,
      sortBy: sortBy.value,
      sortOrder: sortOrder.value,
      limit: PAGE_SIZE,
      offset: items.value.length,
    });
    if (seq !== querySeq) {
      return;
    }
    items.value.push(...page.items);
    hasMore.value = page.hasMore;
    total.value = page.total;
  } catch (e) {
    if (seq === querySeq) {
      ElMessage.error(String(e));
    }
  } finally {
    if (seq === querySeq) {
      loading.value = false;
    }
  }
}

async function refresh() {
  querySeq += 1;
  loading.value = false;
  items.value = [];
  hasMore.value = false;
  await loadMore();
}

async function refreshAll() {
  await Promise.all([loadDirs(), loadExts(), refresh()]);
}

function clearFilters() {
  dirFilter.value = null;
  extFilter.value = null;
  searchInput.value = "";
  search.value = "";
}

function onMainScroll(e: Event) {
  const el = e.target as HTMLElement;
  if (hasMore.value && !loading.value && el.scrollTop + el.clientHeight >= el.scrollHeight - 400) {
    void loadMore();
  }
}

watch([dirFilter, search, extFilter], () => {
  void refresh();
});

/* ---------- 目录管理 ---------- */
async function pickDir() {
  try {
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked !== "string" || !picked) {
      return;
    }
    const dir = await docsAddDir(picked);
    await loadDirs();
    dirFilter.value = dir.id;
    void docsScanStart(dir.id).catch((e) => ElMessage.error(String(e)));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function rescan(dirId: number) {
  if (scanState[dirId]) {
    return;
  }
  manualScanIds.add(dirId);
  scanState[dirId] = { scanned: 0 };
  try {
    await docsScanStart(dirId);
  } catch (e) {
    manualScanIds.delete(dirId);
    delete scanState[dirId];
    ElMessage.error(String(e));
  }
}

async function rescanActiveDir() {
  if (activeDir.value) {
    await rescan(activeDir.value.id);
  }
}

async function removeDir(dir: DocDirInfo) {
  try {
    await ElMessageBox.confirm(
      t("docs.removeDirConfirm", { n: dir.item_count }),
      t("docs.removeDir"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  try {
    await docsRemoveDir(dir.id);
    if (dirFilter.value === dir.id) {
      dirFilter.value = null;
    }
    await loadDirs();
    await loadExts();
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function cancelAllScans() {
  for (const k of Object.keys(scanState)) {
    try {
      await docsTaskCancel(Number(k));
    } catch {
      // 忽略
    }
  }
}

/* ---------- 事件监听 ---------- */
let unlisteners: UnlistenFn[] = [];

onMounted(async () => {
  await syncAppearance();
  await Promise.all([loadDirs(), loadExts(), refresh()]);
  unlisteners.push(
    await listen<DocsScanProgress>("docs://scan-progress", (e) => {
      const p = e.payload;
      if (p.done) {
        delete scanState[p.dirId];
        const manual = manualScanIds.delete(p.dirId);
        if (p.removed > 0 || p.added > 0 || p.updated > 0) {
          void refresh();
        }
        void loadDirs();
        void loadExts();
        // 无新增且无清理时不提示,避免进入页面自动重扫每次都弹结果；手动刷新始终给反馈
        if (p.added > 0 || p.removed > 0 || p.updated > 0) {
          ElMessage.success(
            t("docs.scanDone", { n: p.scanned, a: p.added, u: p.updated, r: p.removed }),
          );
        } else if (manual) {
          ElMessage.success(t("docs.scanNoChange", { n: p.scanned }));
        }
      } else {
        scanState[p.dirId] = { scanned: p.scanned };
      }
    }),
  );
  window.addEventListener("focus", syncAppearance);

  // 进入时对所有已配置目录自动触发一轮增量扫描(静默,已在扫描中的会被忽略)
  for (const d of dirs.value) {
    void docsScanStart(d.id).catch(() => {});
  }
});

onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  unlisteners.forEach((u) => u());
  window.removeEventListener("focus", syncAppearance);
});

/* ---------- 展示工具 ---------- */
function fmtBytes(n: number): string {
  if (n < 1024) {
    return `${n} B`;
  }
  if (n < 1024 * 1024) {
    return `${(n / 1024).toFixed(1)} KB`;
  }
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function fmtDate(ts: number): string {
  if (!ts) {
    return "-";
  }
  return new Intl.DateTimeFormat(locale.value === "en" ? "en-US" : "zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ts * 1000));
}

function onRowDblClick(row: DocItemInfo) {
  void imagesOpenPath(row.path).catch((e) => ElMessage.error(String(e)));
}

/* ---------- 转换 / 打开 / 删除 ---------- */
const convertingKey = ref("");
const convertResult = reactive({
  visible: false,
  name: "",
  markdown: "",
  chars: 0,
  lines: 0,
});
const convertView = ref<"preview" | "source">("preview");
const convertHtml = computed(() => renderMarkdown(convertResult.markdown));
const convertViews = computed(() => [
  { id: "preview" as const, label: t("docs.preview") },
  { id: "source" as const, label: t("docs.source") },
]);

async function convertRow(row: DocItemInfo) {
  convertingKey.value = row.path;
  try {
    const r = await documentConvert(row.path);
    if (r.needs_ocr) {
      ElMessage.warning(t("docs.needsOcr", { total: r.page_count }));
      return;
    }
    convertResult.name = row.name;
    convertResult.markdown = r.markdown;
    convertResult.chars = r.markdown.length;
    convertResult.lines = r.markdown ? r.markdown.split("\n").length : 0;
    convertView.value = "preview";
    convertResult.visible = true;
  } catch (e) {
    ElMessage.error(t("docs.convertFail", { err: String(e) }));
  } finally {
    convertingKey.value = "";
  }
}

async function copyMarkdown() {
  try {
    await copyToClipboard(convertResult.markdown);
    ElMessage.success(t("docs.copied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function downloadMarkdown() {
  try {
    const base = convertResult.name.replace(/\.[^.]*$/, "");
    const picked = await saveDialog({ defaultPath: `${base || "document"}.md` });
    if (!picked) {
      return;
    }
    await saveDocumentMarkdown(picked, convertResult.markdown);
    ElMessage.success(t("docs.saved", { path: picked }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function deleteRow(row: DocItemInfo) {
  try {
    await ElMessageBox.confirm(row.name, t("docs.deleteConfirm"), { type: "warning" });
  } catch {
    return;
  }
  try {
    await docsDeleteItem(row.id);
    items.value = items.value.filter((i) => i.id !== row.id);
    total.value = Math.max(0, total.value - 1);
    await loadDirs();
    await loadExts();
    ElMessage.success(t("docs.deleteDone"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}
</script>

<template>
  <div class="flex h-screen w-screen select-none flex-col overflow-hidden panel-bg text-dp-primary">
    <!-- 顶栏(拖拽区) -->
    <WindowHeader :title="t('docs.title')" :icon="Folder" @close="closeWindow">
      <template #actions>
        <el-input
          v-model="searchInput"
          size="small"
          clearable
          :prefix-icon="Search"
          :placeholder="t('docs.searchPh')"
          class="w-64 [&_.el-input\_\_wrapper]:!rounded-dp-md [&_.el-input\_\_inner]:text-[12px]"
        />
        <span
          v-if="scanChip.active"
          class="flex items-center gap-1.5 whitespace-nowrap rounded-full bg-dp-tag-soft px-2 py-1 text-[10px] text-[var(--dp-accent-text)]"
        >
          <el-icon class="is-loading" :size="11"><Loading /></el-icon>
          <span class="tabular-nums">{{ t("docs.scanChipIndex", { s: scanChip.scanned }) }}</span>
          <button
            type="button"
            class="inline-flex size-4 items-center justify-center rounded-full transition-dp hover:bg-[color-mix(in_srgb,var(--dp-accent)_18%,transparent)] focus-ring"
            :title="t('docs.scanCancel')"
            :aria-label="t('docs.scanCancel')"
            @click="cancelAllScans"
          >
            <el-icon :size="10"><Close /></el-icon>
          </button>
        </span>
      </template>
    </WindowHeader>

    <div class="flex min-h-0 flex-1">
      <!-- 侧边栏 -->
      <aside class="flex w-56 shrink-0 flex-col border-r border-dp-divider bg-[color-mix(in_srgb,var(--dp-card-bg)_72%,transparent)]">
        <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-2 py-2.5">
          <!-- 文档目录 -->
          <section>
            <div class="mb-1 flex items-center gap-1 px-1">
              <span class="flex-1 text-[10px] font-semibold tracking-wide text-dp-tertiary">
                {{ t("docs.libraries") }}
              </span>
              <el-tooltip
                :content="t('docs.addDir')"
                placement="bottom"
                effect="light"
                popper-class="dp-tip"
                :show-after="300"
              >
                <button
                  type="button"
                  class="inline-flex size-5 items-center justify-center rounded-dp-sm text-dp-tertiary transition-dp hover:bg-dp-hover-bg hover:text-dp-accent focus-ring"
                  :aria-label="t('docs.addDir')"
                  @click="pickDir"
                >
                  <el-icon :size="13"><FolderAdd /></el-icon>
                </button>
              </el-tooltip>
            </div>

            <!-- 全部文档 -->
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded-dp-md px-2 py-1.5 text-left transition-dp focus-ring"
              :class="dirFilter === null
                ? 'bg-dp-tag-soft text-[var(--dp-accent-text)]'
                : 'text-dp-secondary hover:bg-dp-hover-bg'"
              @click="dirFilter = null"
            >
              <el-icon :size="14" class="shrink-0"><Files /></el-icon>
              <span class="min-w-0 flex-1 truncate text-[12px] font-medium">{{ t("docs.allDocs") }}</span>
              <span
                class="shrink-0 rounded-full px-1.5 text-[10px] tabular-nums"
                :class="dirFilter === null
                  ? 'bg-[color-mix(in_srgb,var(--dp-accent)_16%,transparent)]'
                  : 'bg-dp-btn-bg text-dp-tertiary'"
              >
                {{ allCount }}
              </span>
            </button>

            <!-- 目录列表 -->
            <div
              v-for="d in dirs"
              :key="d.id"
              class="group relative mt-0.5 flex w-full cursor-pointer items-start gap-2 rounded-dp-md px-2 py-1.5 transition-dp focus-ring"
              :class="dirFilter === d.id ? 'bg-dp-tag-soft' : 'hover:bg-dp-hover-bg'"
              role="button"
              tabindex="0"
              :aria-pressed="dirFilter === d.id"
              @click="dirFilter = dirFilter === d.id ? null : d.id"
              @keydown.enter.prevent="dirFilter = dirFilter === d.id ? null : d.id"
              @keydown.space.prevent="dirFilter = dirFilter === d.id ? null : d.id"
            >
              <span
                v-if="dirFilter === d.id"
                class="absolute bottom-1.5 left-0 top-1.5 w-[2px] rounded-full bg-[var(--dp-accent)]"
              />
              <el-icon
                v-if="scanState[d.id]"
                class="is-loading mt-0.5 shrink-0 text-dp-accent"
                :size="13"
                :title="t('docs.scanning')"
              >
                <Loading />
              </el-icon>
              <el-icon
                v-else
                :size="13"
                class="mt-0.5 shrink-0"
                :class="dirFilter === d.id ? 'text-dp-accent' : 'text-dp-tertiary'"
              >
                <component :is="dirFilter === d.id ? FolderOpened : Folder" />
              </el-icon>
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-1">
                  <span
                    class="min-w-0 flex-1 truncate text-[12px] font-medium"
                    :class="dirFilter === d.id ? 'text-[var(--dp-accent-text)]' : 'text-dp-secondary'"
                    :title="d.path"
                  >
                    {{ baseName(d.path) }}
                  </span>
                  <span
                    class="shrink-0 text-[10px] tabular-nums"
                    :class="dirFilter === d.id ? 'text-[var(--dp-accent-text)]' : 'text-dp-tertiary'"
                  >
                    {{ d.item_count }}
                  </span>
                </div>
                <div class="truncate text-[10px] leading-[1.5] text-dp-tertiary" :title="d.path">
                  {{ d.path }}
                </div>
              </div>
              <!-- 悬停 / 聚焦时出现的目录操作 -->
              <div class="absolute right-1 top-1 hidden items-center gap-0.5 rounded-dp-sm border border-dp-card-border bg-dp-card-bg px-0.5 shadow-dp-card group-hover:flex group-focus-within:flex">
                <button
                  v-if="!scanState[d.id]"
                  type="button"
                  class="inline-flex size-4 items-center justify-center rounded-[4px] text-dp-tertiary transition-dp hover:text-dp-accent focus-ring"
                  :title="t('docs.rescan')"
                  :aria-label="t('docs.rescan')"
                  @click.stop="rescan(d.id)"
                >
                  <el-icon :size="11"><Refresh /></el-icon>
                </button>
                <button
                  type="button"
                  class="inline-flex size-4 items-center justify-center rounded-[4px] text-dp-tertiary transition-dp hover:text-[var(--el-color-danger)] focus-ring"
                  :title="t('docs.removeDir')"
                  :aria-label="t('docs.removeDir')"
                  @click.stop="removeDir(d)"
                >
                  <el-icon :size="11"><Close /></el-icon>
                </button>
              </div>
            </div>

            <div v-if="dirs.length === 0" class="px-2 py-1.5 text-[10px] leading-[1.6] text-dp-tertiary">
              {{ t("docs.noDirHint") }}
            </div>
          </section>

          <!-- 文档类型 -->
          <section v-if="exts.length">
            <div class="mb-1.5 px-1 text-[10px] font-semibold tracking-wide text-dp-tertiary">
              {{ t("docs.types") }}
            </div>
            <div class="flex flex-wrap gap-1">
              <button
                v-for="e in exts"
                :key="e.ext"
                type="button"
                class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] transition-dp focus-ring"
                :class="extFilter === e.ext
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted hover:border-dp-card-hover-border hover:text-dp-secondary'"
                @click="extFilter = extFilter === e.ext ? null : e.ext"
              >
                <span class="font-medium uppercase">{{ e.ext }}</span>
                <span class="tabular-nums opacity-70">{{ e.count }}</span>
              </button>
            </div>
          </section>
        </div>

        <div class="shrink-0 border-t border-dp-divider px-3 py-2 text-[10px] leading-[1.6] text-dp-tertiary">
          {{ t("docs.sidebarHint") }}
        </div>
      </aside>

      <!-- 主区 -->
      <main class="flex min-w-0 flex-1 flex-col">
        <!-- 内容工具栏 -->
        <div class="flex shrink-0 items-center gap-2 border-b border-dp-divider/70 px-4 py-2.5">
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-2">
              <h2 class="truncate text-[13px] font-semibold text-dp-primary" :title="scopeTitle">
                {{ scopeTitle }}
              </h2>
              <span class="shrink-0 rounded-full bg-dp-btn-bg px-2 py-0.5 text-[10px] tabular-nums text-dp-tertiary">
                {{ t("docs.totalCount", { n: total }) }}
              </span>
            </div>
            <div v-if="hasActiveFilter" class="mt-1 flex flex-wrap items-center gap-1">
              <span
                v-if="search"
                class="inline-flex items-center gap-1 rounded-full bg-dp-tag-soft px-1.5 py-px text-[10px] text-[var(--dp-accent-text)]"
              >
                {{ t("docs.searchChip", { q: search }) }}
                <button
                  type="button"
                  class="inline-flex size-3.5 items-center justify-center rounded-full hover:bg-[color-mix(in_srgb,var(--dp-accent)_18%,transparent)] focus-ring"
                  :aria-label="t('docs.clearFilters')"
                  @click="searchInput = ''; search = ''"
                >
                  <el-icon :size="9"><Close /></el-icon>
                </button>
              </span>
              <span
                v-if="extFilter"
                class="inline-flex items-center gap-1 rounded-full bg-dp-tag-soft px-1.5 py-px text-[10px] uppercase text-[var(--dp-accent-text)]"
              >
                {{ t("docs.typeChip", { ext: extFilter }) }}
                <button
                  type="button"
                  class="inline-flex size-3.5 items-center justify-center rounded-full hover:bg-[color-mix(in_srgb,var(--dp-accent)_18%,transparent)] focus-ring"
                  :aria-label="t('docs.clearFilters')"
                  @click="extFilter = null"
                >
                  <el-icon :size="9"><Close /></el-icon>
                </button>
              </span>
              <button
                type="button"
                class="rounded-full px-1 text-[10px] text-dp-accent transition-dp hover:underline focus-ring"
                @click="clearFilters"
              >
                {{ t("docs.clearFilters") }}
              </button>
            </div>
          </div>
          <el-button
            v-if="activeDir"
            size="small"
            text
            :icon="Refresh"
            :loading="Boolean(scanState[activeDir.id])"
            @click="rescanActiveDir"
          >
            {{ t("docs.rescan") }}
          </el-button>
          <el-tooltip
            :content="t('docs.refresh')"
            placement="bottom"
            effect="light"
            popper-class="dp-tip"
            :show-after="300"
          >
            <el-button
              size="small"
              text
              :icon="Refresh"
              :loading="loading && items.length === 0"
              :aria-label="t('docs.refresh')"
              @click="refreshAll"
            />
          </el-tooltip>
        </div>

        <!-- 内容滚动区 -->
        <div class="min-h-0 flex-1 overflow-y-auto view-scroll" @scroll="onMainScroll">
          <div class="flex flex-col gap-3 p-4">
            <!-- 概览统计卡 -->
            <div v-if="dirs.length" class="grid grid-cols-3 gap-2.5">
              <div
                v-for="card in statCards"
                :key="card.key"
                class="flex items-center gap-2.5 rounded-dp-lg border border-dp-card-border bg-dp-card-bg px-3 py-2.5 shadow-dp-card"
              >
                <span class="flex size-8 shrink-0 items-center justify-center rounded-dp-md bg-dp-tag-soft text-[var(--dp-accent-text)]">
                  <el-icon :size="15"><component :is="card.icon" /></el-icon>
                </span>
                <div class="min-w-0">
                  <div class="text-[16px] font-semibold leading-none tabular-nums text-dp-primary">{{ card.value }}</div>
                  <div class="mt-1 text-[10px] text-dp-tertiary">{{ card.label }}</div>
                </div>
              </div>
            </div>

            <!-- 首次使用引导 -->
            <div
              v-if="!dirs.length && !loading"
              class="rounded-dp-xl border border-dp-card-border bg-dp-card-bg px-6 py-7 shadow-dp-card"
            >
              <div class="mx-auto flex max-w-[560px] flex-col items-center text-center">
                <div class="flex size-12 items-center justify-center rounded-2xl bg-dp-tag-soft text-[var(--dp-accent-text)]">
                  <el-icon :size="24"><FolderOpened /></el-icon>
                </div>
                <h3 class="mt-3 text-[15px] font-semibold text-dp-primary">{{ t("docs.onboardingTitle") }}</h3>
                <p class="mt-1 text-[11px] leading-[1.6] text-dp-tertiary">{{ t("docs.onboardingDesc") }}</p>
                <div class="mt-5 grid w-full grid-cols-3 gap-2.5 text-left">
                  <div
                    v-for="(step, idx) in onboardingSteps"
                    :key="idx"
                    class="rounded-dp-lg border border-dp-divider bg-dp-panel-bg px-3 py-2.5"
                  >
                    <div class="flex items-center gap-1.5">
                      <span class="inline-flex size-4 shrink-0 items-center justify-center rounded-full bg-dp-tag-soft text-[10px] font-semibold text-[var(--dp-accent-text)]">
                        {{ idx + 1 }}
                      </span>
                      <span class="truncate text-[11px] font-medium text-dp-primary">{{ step.title }}</span>
                    </div>
                    <p class="mt-1 text-[10px] leading-[1.55] text-dp-tertiary">{{ step.desc }}</p>
                  </div>
                </div>
                <el-button type="primary" :icon="FolderAdd" class="mt-5" @click="pickDir">
                  {{ t("docs.addDir") }}
                </el-button>
              </div>
            </div>

            <div
              v-else-if="!dirs.length && loading"
              class="flex justify-center rounded-dp-xl border border-dp-card-border bg-dp-card-bg py-12 text-dp-tertiary shadow-dp-card"
            >
              <el-icon class="is-loading" :size="18"><Loading /></el-icon>
            </div>

            <!-- 文档表格（始终挂载，避免刷新数据时卸载导致排序箭头丢失） -->
            <div
              v-if="dirs.length || items.length"
              class="overflow-hidden rounded-dp-xl border border-dp-card-border bg-dp-card-bg shadow-dp-card"
            >
              <el-table
                ref="tableRef"
                :data="items"
                size="small"
                class="w-full [&_.el-table\_\_inner-wrapper::before]:hidden [&_th.el-table\_\_cell]:!py-2.5 [&_th.el-table\_\_cell]:!text-[11px] [&_th.el-table\_\_cell]:!font-medium [&_td.el-table\_\_cell]:!py-2 [&_.el-table\_\_row]:cursor-pointer"
                :style="tableVars"
                :default-sort="{ prop: 'mtime', order: 'descending' }"
                @sort-change="onSortChange"
                @row-dblclick="onRowDblClick"
              >
                <el-table-column prop="name" :label="t('docs.docName')" min-width="240" sortable="custom">
                  <template #default="{ row }">
                    <div class="flex min-w-0 items-center gap-2.5">
                      <span class="flex size-[30px] shrink-0 items-center justify-center rounded-dp-md bg-dp-tag-soft text-[var(--dp-accent-text)]">
                        <el-icon :size="15"><component :is="fileIcon(row.ext)" /></el-icon>
                      </span>
                      <div class="min-w-0 flex-1">
                        <div class="truncate text-[12.5px] font-medium text-dp-primary" :title="row.name">
                          {{ row.name }}
                        </div>
                        <div class="mt-0.5 truncate text-[10px] leading-[1.5] text-dp-tertiary" :title="row.path">
                          {{ rowLocation(row) }}
                        </div>
                      </div>
                    </div>
                  </template>
                </el-table-column>
                <el-table-column prop="ext" :label="t('docs.docType')" width="84" sortable="custom">
                  <template #default="{ row }">
                    <span class="inline-flex rounded-full border border-dp-card-border bg-dp-btn-bg px-1.5 py-px text-[10px] font-medium uppercase tracking-wide text-dp-muted">
                      {{ row.ext }}
                    </span>
                  </template>
                </el-table-column>
                <el-table-column prop="size" :label="t('docs.docSize')" width="96" align="right" sortable="custom">
                  <template #default="{ row }">
                    <span class="tabular-nums text-[11px] text-dp-muted">{{ fmtBytes(row.size) }}</span>
                  </template>
                </el-table-column>
                <el-table-column prop="mtime" :label="t('docs.docDate')" width="140" sortable="custom">
                  <template #default="{ row }">
                    <span class="tabular-nums text-[11px] text-dp-muted">{{ fmtDate(row.mtime) }}</span>
                  </template>
                </el-table-column>
                <el-table-column :label="t('docs.docActions')" width="168" fixed="right">
                  <template #default="{ row }">
                    <!-- 去掉 EP 相邻按钮默认边距并压缩内边距,避免固定列溢出裁切 -->
                    <div class="flex items-center gap-0.5 [&_.el-button+.el-button]:ml-0 [&_.el-button]:!px-1.5">
                      <el-button
                        v-if="row.ext !== 'md'"
                        size="small"
                        text
                        type="primary"
                        :loading="convertingKey === row.path"
                        @click="convertRow(row)"
                      >
                        {{ t("docs.convertMd") }}
                      </el-button>
                      <el-tooltip :content="t('docs.open')" placement="top" effect="light" popper-class="dp-tip" :show-after="300">
                        <el-button
                          size="small"
                          text
                          :icon="FolderOpened"
                          :aria-label="t('docs.open')"
                          @click="imagesOpenPath(row.path)"
                        />
                      </el-tooltip>
                      <el-tooltip :content="t('docs.locate')" placement="top" effect="light" popper-class="dp-tip" :show-after="300">
                        <el-button
                          size="small"
                          text
                          :icon="Aim"
                          :aria-label="t('docs.locate')"
                          @click="imagesRevealPath(row.path)"
                        />
                      </el-tooltip>
                      <el-tooltip :content="t('docs.del')" placement="top" effect="light" popper-class="dp-tip" :show-after="300">
                        <el-button
                          size="small"
                          text
                          type="danger"
                          :icon="Delete"
                          :aria-label="t('docs.del')"
                          @click="deleteRow(row)"
                        />
                      </el-tooltip>
                    </div>
                  </template>
                </el-table-column>
                <template #empty>
                  <!-- 首次加载骨架屏 -->
                  <div v-if="loading" class="flex flex-col gap-3 px-3 py-3">
                    <div v-for="i in 5" :key="i" class="flex items-center gap-3">
                      <div class="size-[30px] shrink-0 animate-pulse rounded-dp-md bg-dp-btn-bg" />
                      <div class="min-w-0 flex-1">
                        <div class="h-[10px] w-[42%] animate-pulse rounded-full bg-dp-btn-bg" />
                        <div class="mt-1.5 h-[8px] w-[64%] animate-pulse rounded-full bg-[color-mix(in_srgb,var(--dp-btn-bg)_70%,transparent)]" />
                      </div>
                      <div class="h-[8px] w-12 animate-pulse rounded-full bg-dp-btn-bg" />
                    </div>
                  </div>
                  <!-- 筛选无结果 -->
                  <div v-else-if="hasQueryFilter" class="flex flex-col items-center gap-1.5 py-8">
                    <div class="flex size-10 items-center justify-center rounded-full bg-dp-btn-bg text-dp-tertiary">
                      <el-icon :size="18"><Search /></el-icon>
                    </div>
                    <div class="text-[12px] font-medium text-dp-secondary">{{ t("docs.emptyNoMatch") }}</div>
                    <div class="text-[10px] text-dp-tertiary">{{ t("docs.emptyNoMatchHint") }}</div>
                    <el-button size="small" class="mt-1.5" @click="clearFilters">{{ t("docs.clearFilters") }}</el-button>
                  </div>
                  <!-- 目录为空 -->
                  <div v-else-if="activeDir" class="flex flex-col items-center gap-1.5 py-8">
                    <div class="flex size-10 items-center justify-center rounded-full bg-dp-btn-bg text-dp-tertiary">
                      <el-icon :size="18"><FolderOpened /></el-icon>
                    </div>
                    <div class="text-[12px] font-medium text-dp-secondary">{{ t("docs.dirEmpty") }}</div>
                    <div class="text-[10px] text-dp-tertiary">{{ t("docs.dirEmptyHint") }}</div>
                    <el-button
                      size="small"
                      class="mt-1.5"
                      :icon="Refresh"
                      :loading="Boolean(scanState[activeDir.id])"
                      @click="rescanActiveDir"
                    >
                      {{ t("docs.rescanDir") }}
                    </el-button>
                  </div>
                  <!-- 全部目录为空 -->
                  <div v-else class="flex flex-col items-center gap-1.5 py-8">
                    <div class="flex size-10 items-center justify-center rounded-full bg-dp-btn-bg text-dp-tertiary">
                      <el-icon :size="18"><FolderOpened /></el-icon>
                    </div>
                    <div class="text-[12px] font-medium text-dp-secondary">{{ t("docs.emptyHint") }}</div>
                    <el-button size="small" type="primary" :icon="FolderAdd" class="mt-1.5" @click="pickDir">
                      {{ t("docs.addDir") }}
                    </el-button>
                  </div>
                </template>
              </el-table>
              <!-- 列表底部状态 -->
              <div
                v-if="items.length"
                class="flex items-center justify-center border-t border-dp-divider px-3 py-2 text-[10px] text-dp-tertiary"
              >
                <span v-if="loading" class="inline-flex items-center gap-1.5">
                  <el-icon class="is-loading" :size="11"><Loading /></el-icon>
                  {{ t("docs.loadingMore") }}
                </span>
                <span v-else-if="hasMore" class="inline-flex items-center gap-1.5">
                  <el-icon :size="11"><ArrowDown /></el-icon>
                  {{ t("docs.scrollMore") }}
                </span>
                <span v-else class="tabular-nums">{{ t("docs.loadedAll", { n: items.length }) }}</span>
              </div>
            </div>
          </div>
        </div>
      </main>
    </div>

    <!-- 转换结果 -->
    <el-dialog
      v-model="convertResult.visible"
      width="720px"
      :close-on-click-modal="true"
    >
      <template #header>
        <div class="flex min-w-0 items-center gap-2">
          <el-icon :size="15" class="shrink-0 text-dp-accent"><Document /></el-icon>
          <span class="min-w-0 flex-1 truncate text-[13px] font-semibold text-dp-primary" :title="convertResult.name">
            {{ convertResult.name }}
          </span>
          <span class="shrink-0 text-[10px] tabular-nums text-dp-tertiary">
            {{ t("docs.convertStats", { chars: convertResult.chars, lines: convertResult.lines }) }}
          </span>
        </div>
      </template>
      <div class="flex items-center gap-2">
        <div class="flex items-center gap-0.5 rounded-dp-md bg-dp-btn-bg p-0.5">
          <button
            v-for="v in convertViews"
            :key="v.id"
            type="button"
            class="rounded-dp-sm px-2.5 py-1 text-[11px] transition-dp focus-ring"
            :class="convertView === v.id
              ? 'bg-dp-card-bg font-medium text-dp-primary shadow-dp-card'
              : 'text-dp-tertiary hover:text-dp-secondary'"
            @click="convertView = v.id"
          >
            {{ v.label }}
          </button>
        </div>
      </div>
      <el-scrollbar max-height="440px" class="dp-scroll mt-2">
        <div
          v-if="convertView === 'preview'"
          class="min-h-[120px] rounded-dp-lg border border-dp-divider bg-dp-panel-bg px-4 py-3"
        >
          <div
            v-if="convertResult.markdown.trim()"
            class="chat-md-body text-[12.5px] leading-[1.7] text-dp-primary"
            v-html="convertHtml"
          />
          <div v-else class="py-8 text-center text-[11px] text-dp-tertiary">{{ t("docs.convertEmpty") }}</div>
        </div>
        <pre
          v-else
          class="m-0 min-h-[120px] whitespace-pre-wrap break-words rounded-dp-lg border border-dp-divider bg-dp-panel-bg p-3 text-[12px] leading-[1.65] text-dp-primary"
        >{{ convertResult.markdown }}</pre>
      </el-scrollbar>
      <template #footer>
        <el-button size="small" :icon="CopyDocument" @click="copyMarkdown">
          {{ t("docs.copy") }}
        </el-button>
        <el-button size="small" type="primary" :icon="Download" @click="downloadMarkdown">
          {{ t("docs.download") }}
        </el-button>
      </template>
    </el-dialog>

    <!-- 无边框窗口的边缘/四角缩放手柄 -->
    <div class="pointer-events-none fixed inset-0 z-50" aria-hidden="true">
      <div class="rs-hint left-0 right-0 top-0 h-[5px] cursor-ns-resize" @pointerdown.prevent="startResize('North', $event)" />
      <div class="rs-hint left-0 right-0 bottom-0 h-[5px] cursor-ns-resize" @pointerdown.prevent="startResize('South', $event)" />
      <div class="rs-hint bottom-0 left-0 top-0 w-[5px] cursor-ew-resize" @pointerdown.prevent="startResize('West', $event)" />
      <div class="rs-hint bottom-0 right-0 top-0 w-[5px] cursor-ew-resize" @pointerdown.prevent="startResize('East', $event)" />
      <div class="rs-hint left-0 top-0 h-[18px] w-[18px] cursor-nwse-resize" @pointerdown.prevent="startResize('NorthWest', $event)" />
      <div class="rs-hint right-0 top-0 h-[18px] w-[18px] cursor-nesw-resize" @pointerdown.prevent="startResize('NorthEast', $event)" />
      <div class="rs-hint bottom-0 left-0 h-[18px] w-[18px] cursor-nesw-resize" @pointerdown.prevent="startResize('SouthWest', $event)" />
      <div class="rs-hint bottom-0 right-0 h-[18px] w-[18px] cursor-nwse-resize" @pointerdown.prevent="startResize('SouthEast', $event)" />
    </div>
  </div>
</template>
