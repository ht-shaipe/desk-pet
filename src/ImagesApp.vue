<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  Check,
  Close,
  CopyDocument,
  Delete,
  FolderAdd,
  FolderOpened,
  InfoFilled,
  Loading,
  Picture,
  Plus,
  PriceTag,
  Refresh,
  Search,
  Star,
  StarFilled,
  TopRight,
  Warning,
} from "@element-plus/icons-vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { setAppLocale } from "@/i18n";
import { getSettings } from "@/api/settings";
import { previewPath } from "@/api/shelf";
import { dragOut } from "@/lib/dragOut";
import { copyToClipboard } from "@/api/clipboard";
import { applyAccentColor, applyTheme } from "@/lib/theme";
import WindowHeader from "@/components/window/WindowHeader.vue";
import { startWindowResize, type ResizeDirection } from "@/lib/windowCtl";
import {
  compressImageData,
  compressImageFile,
  getClipboardImage,
  listImageFiles,
  saveImage,
  saveCompressedImage,
  setClipboardImage,
} from "@/api/toolbox";
import {
  imagesAddDir,
  imagesAddTag,
  imagesAddSavedView,
  imagesDeleteItem,
  imagesDeletePaths,
  imagesDeleteSavedView,
  imagesDeleteTag,
  imagesDetail,
  imagesDedupStart,
  imagesDupGroups,
  imagesPhashStart,
  imagesSimilarGroups,
  imagesListDirs,
  imagesItemTagPairs,
  imagesListSavedViews,
  imagesListTags,
  imagesOpenPath,
  imagesQuery,
  imagesRenameTag,
  imagesRemoveDir,
  imagesRevealPath,
  imagesScanStart,
  imagesTaskCancel,
  imagesSetFav,
  imagesSetItemTag,
  imgSrc,
} from "@/api/images";
import type {
  CompressImageParams,
  ImageDirInfo,
  ImageDupGroup,
  ImageItemInfo,
  ImageSavedView,
  ImageScanProgress,
  ImageTagInfo,
} from "@/types";

const { t, locale } = useI18n();

const IMAGES_MIN = { width: 860, height: 600 };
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
  startWindowResize(direction, event, IMAGES_MIN);
}

/* ---------- 数据状态 ---------- */
const dirs = ref<ImageDirInfo[]>([]);
const tags = ref<ImageTagInfo[]>([]);
const view = ref<"photos" | "compress" | "similar" | "dups">("photos");

/** 照片布局：grid（裁切方格）/ masonry（原比例瀑布流，借鉴 Arke Photos 视图不裁切）。 */
type PhotoLayout = "grid" | "masonry";
const photoLayout = ref<PhotoLayout>(
  localStorage.getItem("images.photoLayout") === "masonry" ? "masonry" : "grid",
);
watch(photoLayout, (v) => localStorage.setItem("images.photoLayout", v));

/** 是否按拍摄月份分组展示(关闭则平铺一个网格)。 */
const groupByDate = ref(localStorage.getItem("images.groupByDate") !== "0");
watch(groupByDate, (v) => localStorage.setItem("images.groupByDate", v ? "1" : "0"));

/** 小图过滤阈值:长边小于该值的图隐藏;0 = 全部显示。 */
const minEdge = ref<number>(Number(localStorage.getItem("images.minEdge") ?? 0) || 0);
watch(minEdge, (v) => localStorage.setItem("images.minEdge", String(v)));
// 门户按钮定位:URL &tab=compress 直落压缩视图
if (new URLSearchParams(location.search).get("tab") === "compress") {
  view.value = "compress";
}
/** null = 全部目录 */
const dirFilter = ref<number | null>(null);
const favOnly = ref(false);
const tagFilter = ref<number | null>(null);
const searchInput = ref("");
const search = ref("");

const items = ref<ImageItemInfo[]>([]);
const hasMore = ref(false);
const total = ref(0);
const loading = ref(false);

/** 各目录扫描进行态(事件驱动,聚合展示) */
const scanState = reactive<
  Record<number, { scanned: number; added: number; updated: number; thumbsDone: number; thumbsTotal: number }>
>({});
/** 手动触发的扫描：完成后即使无变化也给出提示 */
const manualScanIds = new Set<number>();
/** 缩略图生成完成计数:对应网格图刷新缓存版本 */
const thumbTick = reactive<Record<number, number>>({});
const scanning = computed<Record<number, boolean>>(() => {
  const map: Record<number, boolean> = {};
  for (const k of Object.keys(scanState)) {
    map[Number(k)] = true;
  }
  return map;
});
const scanChip = computed(() => {
  let scanned = 0;
  let thumbsDone = 0;
  let thumbsTotal = 0;
  for (const s of Object.values(scanState)) {
    scanned += s.scanned;
    thumbsDone += s.thumbsDone;
    thumbsTotal += s.thumbsTotal;
  }
  return { scanned, thumbsDone, thumbsTotal, active: thumbsDone < thumbsTotal || Object.keys(scanState).length > 0 };
});

async function cancelAllScans() {
  for (const k of Object.keys(scanState)) {
    try {
      await imagesTaskCancel(Number(k));
    } catch {
      // 忽略
    }
  }
}

/** 缩略图缓存版本:生成完成事件后 +1 触发对应 <img> 重新加载 */
function imgV(item: ImageItemInfo): string {
  return `${item.mtime}-${thumbTick[item.id] ?? 0}`;
}
const dedupRunning = ref(false);
const dedupProgress = reactive({ done: 0, total: 0 });

let searchTimer: ReturnType<typeof setTimeout> | undefined;
watch(searchInput, (v) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    search.value = v.trim();
  }, 300);
});

function currentQuery() {
  return {
    dirId: dirFilter.value ?? undefined,
    favOnly: favOnly.value,
    docOnly: false, // 文档视图已移除,仅图片
    tagId: tagFilter.value ?? undefined,
    search: search.value,
    minEdge: minEdge.value,
    limit: PAGE_SIZE,
    offset: items.value.length,
  };
}

async function loadDirs() {
  try {
    dirs.value = await imagesListDirs();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/** item id → 标签 id 列表(缩略图色点用) */
const itemTagsMap = ref<Map<number, number[]>>(new Map());

async function loadItemTagPairs() {
  try {
    const map = new Map<number, number[]>();
    for (const p of await imagesItemTagPairs()) {
      const list = map.get(p.itemId) ?? [];
      list.push(p.tagId);
      map.set(p.itemId, list);
    }
    itemTagsMap.value = map;
  } catch {
    // 忽略:色点属增强展示
  }
}

async function loadTags() {
  try {
    tags.value = await imagesListTags();
    await loadItemTagPairs();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 保存视图（Smart Album） ---------- */
const savedViews = ref<ImageSavedView[]>([]);

async function loadSavedViews() {
  try {
    savedViews.value = await imagesListSavedViews();
  } catch {
    // 增强能力，失败不影响主流程
  }
}

function currentFilterJson(): string {
  return JSON.stringify({
    dirId: dirFilter.value ?? null,
    favOnly: favOnly.value,
    tagId: tagFilter.value ?? null,
    search: searchInput.value.trim(),
    minEdge: minEdge.value,
  });
}

async function saveCurrentView() {
  let name = "";
  try {
    const r = await ElMessageBox.prompt(t("images.saveViewPrompt"), t("images.saveView"), {
      confirmButtonText: t("images.saveView"),
      inputPattern: /\S+/,
      inputErrorMessage: t("images.viewNameRequired"),
    });
    name = r.value.trim();
  } catch {
    return;
  }
  if (!name) {
    return;
  }
  try {
    await imagesAddSavedView(name, currentFilterJson());
    await loadSavedViews();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function applySavedView(v: ImageSavedView) {
  try {
    const q = JSON.parse(v.query) as {
      dirId?: number | null;
      favOnly?: boolean;
      tagId?: number | null;
      search?: string;
      minEdge?: number;
    };
    dirFilter.value = q.dirId ?? null;
    favOnly.value = !!q.favOnly;
    tagFilter.value = q.tagId ?? null;
    searchInput.value = q.search ?? "";
    search.value = q.search ?? "";
    minEdge.value = q.minEdge ?? 0;
    view.value = "photos";
  } catch {
    ElMessage.error(t("images.savedViewInvalid"));
  }
}

async function removeSavedView(v: ImageSavedView) {
  try {
    await imagesDeleteSavedView(v.id);
    await loadSavedViews();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 标签层级 ---------- */
/** 新建标签的父级（0 = 根）；点标签行上的“+”切换。 */
const newTagParent = ref(0);
const newTagParentName = computed(
  () => tags.value.find((t) => t.id === newTagParent.value)?.name ?? "",
);

/** 扁平标签 → 树序（带缩进深度），父级缺失的孤儿兜底按根展示。 */
const tagTree = computed<{ tag: ImageTagInfo; depth: number }[]>(() => {
  const byParent = new Map<number, ImageTagInfo[]>();
  for (const t of tags.value) {
    const arr = byParent.get(t.parent_id) ?? [];
    arr.push(t);
    byParent.set(t.parent_id, arr);
  }
  const out: { tag: ImageTagInfo; depth: number }[] = [];
  const seen = new Set<number>();
  const walk = (pid: number, depth: number) => {
    for (const t of byParent.get(pid) ?? []) {
      if (seen.has(t.id)) {
        continue;
      }
      seen.add(t.id);
      out.push({ tag: t, depth });
      walk(t.id, depth + 1);
    }
  };
  walk(0, 0);
  for (const t of tags.value) {
    if (!seen.has(t.id)) {
      out.push({ tag: t, depth: 0 });
    }
  }
  return out;
});

function toggleNewTagParent(tg: ImageTagInfo) {
  newTagParent.value = newTagParent.value === tg.id ? 0 : tg.id;
}

/** 某标签的全部后代 id（防止把父级改成自己的后代形成环）。 */
function collectDescendants(rootId: number): Set<number> {
  const kids = new Map<number, number[]>();
  for (const t of tags.value) {
    const arr = kids.get(t.parent_id) ?? [];
    arr.push(t.id);
    kids.set(t.parent_id, arr);
  }
  const out = new Set<number>();
  const stack = [rootId];
  while (stack.length) {
    const cur = stack.pop() as number;
    for (const k of kids.get(cur) ?? []) {
      if (!out.has(k)) {
        out.add(k);
        stack.push(k);
      }
    }
  }
  return out;
}

/** 照片卡上的标签颜色(最多 3 个) */
function itemTagColors(it: ImageItemInfo): string[] {
  const ids = itemTagsMap.value.get(it.id) ?? [];
  const colors: string[] = [];
  for (const id of ids) {
    const tg = tags.value.find((t) => t.id === id);
    if (tg) {
      colors.push(tg.color || "#409eff");
    }
  }
  return colors;
}

async function refresh() {
  items.value = [];
  hasMore.value = false;
  // 列表重载后旧选区失效(选中项可能已不在当前列表),退出多选避免对不存在的目标操作
  selectMode.value = false;
  selectedIds.value = new Set();
  // 过滤条件切换后回到顶部,避免停留在旧滚动位置看不到新列表头部
  if (mainRef.value) {
    mainRef.value.scrollTop = 0;
  }
  await loadMore();
}

/** 主区滚动容器:切换筛选后复位滚动位置 */
const mainRef = ref<HTMLElement | null>(null);

async function loadMore() {
  if (loading.value || (view.value === "dups")) {
    return;
  }
  loading.value = true;
  try {
    const page = await imagesQuery(currentQuery());
    items.value.push(...page.items);
    hasMore.value = page.hasMore;
    total.value = page.total;
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

function onMainScroll(e: Event) {
  const el = e.target as HTMLElement;
  if (hasMore.value && !loading.value && el.scrollTop + el.clientHeight >= el.scrollHeight - 500) {
    void loadMore();
  }
}

watch([view, dirFilter, favOnly, tagFilter, search, minEdge], () => {
  if (view.value !== "dups") {
    void refresh();
  }
});

/** 回到「全部照片」:清空左侧的目录/收藏/标签筛选(保留搜索与小图过滤)。 */
function showAllPhotos() {
  dirFilter.value = null;
  favOnly.value = false;
  tagFilter.value = null;
}

/** 选中目录;再次点击当前已生效的目录则取消,回到全部。 */
function selectDir(id: number) {
  const already = dirFilter.value === id && !favOnly.value && tagFilter.value === null;
  dirFilter.value = already ? null : id;
  favOnly.value = false;
  tagFilter.value = null;
}

/** 选中标签;再次点击当前已生效的标签则取消,回到全部。 */
function selectTag(id: number) {
  const already = tagFilter.value === id && !favOnly.value && dirFilter.value === null;
  tagFilter.value = already ? null : id;
  favOnly.value = false;
  dirFilter.value = null;
}

/* ---------- 图库目录管理 ---------- */
async function pickDir() {
  try {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string" || !picked) {
      return;
    }
    const dir = await imagesAddDir(picked);
    await loadDirs();
    dirFilter.value = dir.id;
    void imagesScanStart(dir.id).catch((e) => ElMessage.error(String(e)));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function removeDir(dir: ImageDirInfo) {
  try {
    await ElMessageBox.confirm(
      t("images.removeDirConfirm", { n: dir.item_count }),
      t("images.removeDir"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  try {
    await imagesRemoveDir(dir.id);
    if (dirFilter.value === dir.id) {
      dirFilter.value = null;
    }
    await loadDirs();
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function rescan(dirId: number) {
  if (scanning.value[dirId]) {
    return;
  }
  manualScanIds.add(dirId);
  scanState[dirId] = { scanned: 0, added: 0, updated: 0, thumbsDone: 0, thumbsTotal: 0 };
  try {
    await imagesScanStart(dirId);
  } catch (e) {
    manualScanIds.delete(dirId);
    delete scanState[dirId];
    ElMessage.error(String(e));
  }
}

function dirDisplay(path: string): string {
  return path === "/" ? t("images.fullDiskLabel") : path;
}

/* ---------- 事件监听 ---------- */
let unlisteners: UnlistenFn[] = [];

onMounted(async () => {
  await syncAppearance();
  await Promise.all([loadDirs(), loadTags(), loadSavedViews(), refresh()]);

  unlisteners.push(
    await listen<ImageScanProgress>("images://scan-progress", (e) => {
      const p = e.payload;
      if (p.done) {
        delete scanState[p.dirId];
        const manual = manualScanIds.delete(p.dirId);
        // 新增/清理都刷新网格:否则扫描出的新照片不出现(计数更新但列表不变)
        if (p.removed > 0 || p.added > 0) {
          void refresh();
        }
        void loadDirs();
        // 无新增且无清理时不提示,避免进入页面自动重扫每次都弹结果；手动刷新始终给反馈
        if (p.added > 0 || p.removed > 0 || p.updated > 0) {
          ElMessage.success(
            t("images.scanDone", { n: p.scanned, a: p.added, u: p.updated, r: p.removed }),
          );
        } else if (manual) {
          ElMessage.success(t("images.scanNoChange", { n: p.scanned }));
        }
      } else {
        scanState[p.dirId] = {
          scanned: p.scanned,
          added: p.added,
          updated: p.updated,
          thumbsDone: p.thumbsDone,
          thumbsTotal: p.thumbsTotal,
        };
      }
    }),
    await listen<{ id: number }>("images://thumb-ready", (e) => {
      thumbTick[e.payload.id] = (thumbTick[e.payload.id] ?? 0) + 1;
    }),
  );
  unlisteners.push(
    await listen<{ total: number; done: number; doneFlag: boolean }>("images://dedup-progress", (e) => {
      dedupProgress.total = e.payload.total;
      dedupProgress.done = e.payload.done;
      if (e.payload.doneFlag) {
        dedupRunning.value = false;
        void loadDupGroups();
      }
    }),
  );
  unlisteners.push(
    await listen<{ total: number; done: number; doneFlag: boolean }>("images://phash-progress", (e) => {
      phashProgress.total = e.payload.total;
      phashProgress.done = e.payload.done;
      if (e.payload.doneFlag) {
        phashRunning.value = false;
        void loadSimilarGroups();
      }
    }),
  );
  window.addEventListener("keydown", onKeydown);
  window.addEventListener("focus", syncAppearance);

  // 进入时对所有已配置目录自动触发一轮增量扫描(静默,已在扫描中的会被忽略)
  for (const d of dirs.value) {
    void imagesScanStart(d.id).catch(() => {});
  }
});

onBeforeUnmount(() => {
  unlisteners.forEach((u) => u());
  window.removeEventListener("keydown", onKeydown);
  window.removeEventListener("focus", syncAppearance);
});

/* ---------- 照片网格(按月分组) ---------- */
const monthFormatter = computed(
  () =>
    new Intl.DateTimeFormat(locale.value === "en" ? "en-US" : "zh-CN", {
      year: "numeric",
      month: "long",
    }),
);

const grouped = computed(() => {
  // 关闭日期分组:所有照片平铺进一个无标题分组
  if (!groupByDate.value) {
    return items.value.length
      ? [{ key: "all", label: "", items: items.value }]
      : [];
  }
  const groups: { key: string; label: string; items: ImageItemInfo[] }[] = [];
  let current: { key: string; label: string; items: ImageItemInfo[] } | null = null;
  for (const it of items.value) {
    const d = new Date(it.taken_at * 1000);
    const key = `${d.getFullYear()}-${d.getMonth() + 1}`;
    if (!current || current.key !== key) {
      current = { key, label: monthFormatter.value.format(d), items: [] };
      groups.push(current);
    }
    current.items.push(it);
  }
  return groups;
});

const photoItems = computed(() => items.value.filter((i) => !i.doc));

/* ---------- 查看器 ---------- */
const viewer = reactive({
  open: false,
  item: null as ImageItemInfo | null,
  tags: [] as ImageTagInfo[],
  scale: 1,
  tx: 0,
  ty: 0,
  infoOpen: false,
});

function openViewer(item: ImageItemInfo) {
  viewer.open = true;
  viewer.item = item;
  viewer.scale = 1;
  viewer.tx = 0;
  viewer.ty = 0;
  void loadDetail(item.id);
}

async function loadDetail(id: number) {
  try {
    const detail = await imagesDetail(id);
    if (detail && viewer.item?.id === id) {
      viewer.item = detail.item;
      viewer.tags = detail.tags;
      const idx = items.value.findIndex((i) => i.id === id);
      if (idx >= 0) {
        items.value[idx] = detail.item;
      }
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function closeViewer() {
  viewer.open = false;
  viewer.item = null;
}

/** 从查看器跳转到照片所在目录:侧栏选中该目录并关闭查看器 */
function goToItemDir() {
  if (!viewer.item) {
    return;
  }
  const dirId = viewer.item.dir_id;
  closeViewer();
  dirFilter.value = dirId;
  favOnly.value = false;
  tagFilter.value = null;
}

const viewerNav = computed(() => {
  const idx = viewer.item ? items.value.findIndex((i) => i.id === viewer.item?.id) : -1;
  return {
    idx,
    hasPrev: idx > 0,
    hasNext: idx >= 0 && idx < items.value.length - 1,
  };
});

async function viewerStep(delta: number) {
  if (!viewer.item) {
    return;
  }
  const idx = items.value.findIndex((i) => i.id === viewer.item?.id);
  const next = items.value[idx + delta];
  if (next) {
    openViewer(next);
    return;
  }
  // 已到已加载列表末尾且还有下一页:加载后继续翻
  if (delta > 0 && idx === items.value.length - 1 && hasMore.value && !loading.value) {
    await loadMore();
    const after = items.value.findIndex((i) => i.id === viewer.item?.id);
    const upcoming = items.value[after + 1];
    if (upcoming) {
      openViewer(upcoming);
    }
  }
}

function onKeydown(e: KeyboardEvent) {
  if (!viewer.open && view.value === "compress" && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "v") {
    e.preventDefault();
    void compPaste();
    return;
  }
  // 空格快速预览（Arke Quick Look 式）：照片网格中悬停的条目上按空格直接进查看器。
  // 输入框内空格照常输入；仅普通空格（无修饰键）触发。
  if (!viewer.open && e.key === " " && !e.metaKey && !e.ctrlKey && !e.altKey) {
    const target = e.target as HTMLElement | null;
    if (target?.closest("input, textarea, [contenteditable]")) {
      return;
    }
    const hovered = hoveredPhoto ? items.value.find((i) => i.id === hoveredPhoto?.id) : undefined;
    if (hovered) {
      e.preventDefault();
      openViewer(hovered);
    }
    return;
  }
  if (!viewer.open) {
    return;
  }
  if (e.key === "Escape") {
    closeViewer();
  } else if (e.key === "ArrowLeft") {
    void viewerStep(-1);
  } else if (e.key === "ArrowRight") {
    void viewerStep(1);
  } else if (e.key.toLowerCase() === "i") {
    viewer.infoOpen = !viewer.infoOpen;
  }
}

function onWheel(e: WheelEvent) {
  e.preventDefault();
  const factor = e.deltaY < 0 ? 1.15 : 1 / 1.15;
  const next = Math.min(8, Math.max(1, viewer.scale * factor));
  if (next === 1) {
    viewer.tx = 0;
    viewer.ty = 0;
  }
  viewer.scale = next;
}

let panning = false;
let panStart = { x: 0, y: 0, tx: 0, ty: 0 };
/** 当前悬停的照片（空格快速预览用；只在事件处理器里读，无需响应式）。 */
let hoveredPhoto: ImageItemInfo | null = null;

function onPhotoHover(item: ImageItemInfo) {
  hoveredPhoto = item;
}

/** 把照片拖出到 Finder（复制）。多选模式下禁用，避免与选择冲突。 */
function onDragCard(it: ImageItemInfo, e: DragEvent) {
  if (selectMode.value) {
    e.preventDefault();
    return;
  }
  void dragOut([it.path], "copy");
}

function onPanStart(e: PointerEvent) {
  if (viewer.scale <= 1) {
    return;
  }
  panning = true;
  panStart = { x: e.clientX, y: e.clientY, tx: viewer.tx, ty: viewer.ty };
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
}

function onPanMove(e: PointerEvent) {
  if (!panning) {
    return;
  }
  viewer.tx = panStart.tx + (e.clientX - panStart.x);
  viewer.ty = panStart.ty + (e.clientY - panStart.y);
}

function onPanEnd() {
  panning = false;
}

const viewerStyle = computed(() => ({
  transform: `translate(${viewer.tx}px, ${viewer.ty}px) scale(${viewer.scale})`,
  cursor: viewer.scale > 1 ? (panning ? "grabbing" : "grab") : "zoom-in",
}));

function fmtBytes(n: number): string {
  if (n < 1024) {
    return `${n} B`;
  }
  if (n < 1024 * 1024) {
    return `${(n / 1024).toFixed(1)} KB`;
  }
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

const kb = fmtBytes;

function decodeImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error("decode fail"));
    image.src = src;
  });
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

async function toggleFavItem(it: ImageItemInfo) {
  const next = !it.is_fav;
  try {
    await imagesSetFav(it.id, next);
    it.is_fav = next;
    const idx = items.value.findIndex((i) => i.id === it.id);
    if (idx >= 0) {
      items.value[idx].is_fav = next;
    }
    if (viewer.item?.id === it.id) {
      viewer.item.is_fav = next;
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function copyImagePath(it: ImageItemInfo) {
  try {
    await copyToClipboard(it.path);
    ElMessage.success(t("images.pathCopied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function deletePhotoItem(it: ImageItemInfo) {
  try {
    await ElMessageBox.confirm(
      t("images.deleteOneConfirm", { name: it.name }),
      t("common.confirm"),
      { type: "warning", confirmButtonText: t("common.delete"), cancelButtonText: t("common.cancel") },
    );
  } catch {
    return;
  }
  try {
    await imagesDeleteItem(it.id);
    items.value = items.value.filter((x) => x.id !== it.id);
    selectedIds.value.delete(it.id);
    total.value = Math.max(0, total.value - 1);
    if (viewer.item?.id === it.id) {
      closeViewer();
    }
    ElMessage.success(t("images.deleted"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 查看器操作 ---------- */
async function toggleFav() {
  if (!viewer.item) {
    return;
  }
  const next = !viewer.item.is_fav;
  try {
    await imagesSetFav(viewer.item.id, next);
    viewer.item.is_fav = next;
    const idx = items.value.findIndex((i) => i.id === viewer.item?.id);
    if (idx >= 0) {
      items.value[idx].is_fav = next;
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function copyImage() {
  if (!viewer.item) {
    return;
  }
  try {
    const url = imgSrc("full", viewer.item.id, viewer.item.mtime);
    const img = new Image();
    await new Promise<void>((resolve, reject) => {
      img.onload = () => resolve();
      img.onerror = () => reject(new Error("decode fail"));
      img.src = url;
    });
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      return;
    }
    ctx.drawImage(img, 0, 0);
    const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
    await setClipboardImage({
      width: canvas.width,
      height: canvas.height,
      rgba: Array.from(data.data),
    });
    ElMessage.success(t("images.copied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/** 查看器内压缩也先转入结果预览；用户确认后再写入文件。 */
function compressItem() {
  const item = viewer.item;
  if (!item) {
    return;
  }
  compJobs.value = [{
    key: `f:${item.path}`,
    kind: "file",
    path: item.path,
    name: item.name,
    size: item.size,
  }];
  compRows.value = [];
  view.value = "compress";
  closeViewer();
  void compRun();
}

async function removeCurrent() {
  if (!viewer.item) {
    return;
  }
  try {
    await ElMessageBox.confirm(viewer.item.name, t("images.deleteConfirm"), {
      type: "warning",
    });
  } catch {
    return;
  }
  try {
    const id = viewer.item.id;
    await imagesDeleteItem(id);
    items.value = items.value.filter((i) => i.id !== id);
    const next = items.value[Math.max(0, items.value.findIndex((i) => i.id === id) - 1)];
    if (next) {
      openViewer(next);
    } else {
      closeViewer();
    }
    await Promise.all([loadDirs(), loadTags()]);
    ElMessage.success(t("images.deleteDone"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 标签 ---------- */
const newTagName = ref("");
const tagColor = ref("#409eff");

async function addTag() {
  const name = newTagName.value.trim();
  if (!name) {
    return;
  }
  try {
    await imagesAddTag(name, tagColor.value, newTagParent.value);
    newTagName.value = "";
    await loadTags();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function removeTag(tag: ImageTagInfo) {
  try {
    await imagesDeleteTag(tag.id);
    if (tagFilter.value === tag.id) {
      tagFilter.value = null;
    }
    if (newTagParent.value === tag.id) {
      newTagParent.value = 0;
    }
    await loadTags();
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function toggleItemTag(tag: ImageTagInfo) {
  if (!viewer.item) {
    return;
  }
  const on = !viewer.tags.some((tg) => tg.id === tag.id);
  try {
    await imagesSetItemTag(viewer.item.id, tag.id, on);
    const d = await imagesDetail(viewer.item.id);
    viewer.tags = d?.tags ?? [];
    await loadTags();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 标签编辑(改名/换色/改父级) ---------- */
const tagEdit = reactive({ visible: false, id: 0, name: "", color: "#409eff", parentId: 0 });

/** 父级候选：排除自身与全部后代，避免形成环。 */
const tagEditParentOptions = computed(() => {
  const blocked = collectDescendants(tagEdit.id);
  blocked.add(tagEdit.id);
  return tags.value.filter((t) => !blocked.has(t.id));
});

function openTagEdit(tg: ImageTagInfo) {
  tagEdit.id = tg.id;
  tagEdit.name = tg.name;
  tagEdit.color = tg.color || "#409eff";
  tagEdit.parentId = tg.parent_id;
  tagEdit.visible = true;
}

async function saveTagEdit() {
  const name = tagEdit.name.trim();
  if (!name) {
    ElMessage.warning(t("images.addTag"));
    return;
  }
  try {
    await imagesRenameTag(tagEdit.id, name, tagEdit.color, tagEdit.parentId);
    tagEdit.visible = false;
    await loadTags();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 批量打标签(选择模式) ---------- */
const tagDialog = reactive({ visible: false });
const tagDialogName = ref("");

function openTagDialog() {
  if (!selectedIds.value.size) {
    return;
  }
  tagDialogName.value = "";
  tagDialog.visible = true;
}

/** 把标签加到所有选中照片(只增不减) */
async function applyTagToSelected(tag: ImageTagInfo) {
  try {
    for (const id of selectedIds.value) {
      await imagesSetItemTag(id, tag.id, true);
    }
    await loadTags();
    tagDialog.visible = false;
    ElMessage.success(t("images.tagApplied", { n: selectedIds.value.size, name: tag.name }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function createAndApplyTag() {
  const name = tagDialogName.value.trim();
  if (!name) {
    return;
  }
  try {
    const tag = await imagesAddTag(name, tagColor.value);
    tagDialogName.value = "";
    await loadTags();
    await applyTagToSelected(tag);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 单图标签快捷设置（hover 弹出直接点选） ---------- */
const pickerTags = reactive<Record<number, number[]>>({});
const pickerLoading = reactive<Record<number, boolean>>({});

async function loadPickerTags(it: ImageItemInfo) {
  pickerLoading[it.id] = true;
  try {
    const detail = await imagesDetail(it.id);
    pickerTags[it.id] = (detail?.tags ?? []).map((t) => t.id);
  } catch {
    pickerTags[it.id] = pickerTags[it.id] ?? [];
  } finally {
    pickerLoading[it.id] = false;
  }
}

function pickerHasTag(itemId: number, tagId: number): boolean {
  return (pickerTags[itemId] ?? []).includes(tagId);
}

async function togglePickerTag(it: ImageItemInfo, tag: ImageTagInfo) {
  const on = !pickerHasTag(it.id, tag.id);
  try {
    await imagesSetItemTag(it.id, tag.id, on);
    const ids = new Set(pickerTags[it.id] ?? []);
    if (on) ids.add(tag.id);
    else ids.delete(tag.id);
    pickerTags[it.id] = [...ids];
    // 同步卡片色点
    const map = new Map(itemTagsMap.value);
    map.set(it.id, [...ids]);
    itemTagsMap.value = map;
    await loadTags();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 重复检测 ---------- */
const dupGroups = ref<ImageDupGroup[]>([]);
const dupLoaded = ref(false);
/** 每组勾选待删除的条目(默认保留每组第一张) */
const dupSelection = reactive<Record<string, number[]>>({});

async function startDedup() {
  try {
    dedupRunning.value = true;
    dedupProgress.done = 0;
    dedupProgress.total = 0;
    await imagesDedupStart();
  } catch (e) {
    dedupRunning.value = false;
    ElMessage.error(String(e));
  }
}

async function loadDupGroups() {
  try {
    dupGroups.value = await imagesDupGroups();
    for (const k of Object.keys(dupSelection)) {
      delete dupSelection[k];
    }
    for (const g of dupGroups.value) {
      dupSelection[g.hash] = g.items.slice(1).map((it) => it.id);
    }
    dupLoaded.value = true;
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(view, (v) => {
  if (v === "dups" && !dupLoaded.value && !dedupRunning.value) {
    void loadDupGroups();
  }
});

function toggleDupPick(hash: string, id: number) {
  const list = dupSelection[hash];
  if (!list) {
    return;
  }
  const idx = list.indexOf(id);
  if (idx >= 0) {
    list.splice(idx, 1);
  } else {
    list.push(id);
  }
}

/* ---------- 近似相似（phash） ---------- */
const similarGroups = ref<ImageDupGroup[]>([]);
const similarLoaded = ref(false);
const phashRunning = ref(false);
const phashProgress = reactive({ done: 0, total: 0 });
const similarThreshold = ref<number>(8);
/** 每组勾选待删除的条目(默认保留每组第一张) */
const similarSelection = reactive<Record<string, number[]>>({});

async function startPhash() {
  try {
    phashRunning.value = true;
    phashProgress.done = 0;
    phashProgress.total = 0;
    await imagesPhashStart();
  } catch (e) {
    phashRunning.value = false;
    ElMessage.error(String(e));
  }
}

async function loadSimilarGroups() {
  try {
    similarGroups.value = await imagesSimilarGroups(similarThreshold.value);
    for (const k of Object.keys(similarSelection)) {
      delete similarSelection[k];
    }
    for (const g of similarGroups.value) {
      similarSelection[g.hash] = g.items.slice(1).map((it) => it.id);
    }
    similarLoaded.value = true;
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(view, (v) => {
  if (v === "similar" && !similarLoaded.value && !phashRunning.value) {
    void loadSimilarGroups();
  }
});

function toggleSimilarPick(hash: string, id: number) {
  const list = similarSelection[hash];
  if (!list) {
    return;
  }
  const idx = list.indexOf(id);
  if (idx >= 0) {
    list.splice(idx, 1);
  } else {
    list.push(id);
  }
}

async function deleteSelectedSimilar() {
  const paths: string[] = [];
  const ids: number[] = [];
  for (const g of similarGroups.value) {
    for (const it of g.items) {
      if (similarSelection[g.hash]?.includes(it.id)) {
        paths.push(it.path);
        ids.push(it.id);
      }
    }
  }
  if (!ids.length) {
    ElMessage.warning(t("images.dupNoneSelected"));
    return;
  }
  const invalid = similarGroups.value.some(
    (g) => g.items.every((it) => similarSelection[g.hash]?.includes(it.id)),
  );
  if (invalid) {
    ElMessage.warning(t("images.mustKeep"));
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("images.deleteSelectedConfirm", { n: ids.length }),
      t("images.deleteSelected"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  try {
    await imagesDeletePaths(paths, ids);
    await loadSimilarGroups();
    await Promise.all([loadDirs(), refresh()]);
    ElMessage.success(t("images.deleteDone"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function deleteSelectedDups() {
  const paths: string[] = [];
  const ids: number[] = [];
  for (const g of dupGroups.value) {
    for (const it of g.items) {
      if (dupSelection[g.hash]?.includes(it.id)) {
        paths.push(it.path);
        ids.push(it.id);
      }
    }
  }
  if (!ids.length) {
    ElMessage.warning(t("images.dupNoneSelected"));
    return;
  }
  // 每组必须保留至少一张
  const invalid = dupGroups.value.some((g) => g.items.every((it) => dupSelection[g.hash]?.includes(it.id)));
  if (invalid) {
    ElMessage.warning(t("images.mustKeep"));
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("images.deleteSelectedConfirm", { n: ids.length }),
      t("images.deleteSelected"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  try {
    await imagesDeletePaths(paths, ids);
    await loadDupGroups();
    await Promise.all([loadDirs(), refresh()]);
    ElMessage.success(t("images.deleteDone"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 高级压缩视图 ---------- */
const COMP_EXTS = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];
const PRESET_QUALITY: Record<string, number> = {
  balanced: 82,
  high: 92,
  small: 45,
};

function fmtToApi(v: string): CompressImageParams["format"] {
  if (v === "auto" || v === "keep") {
    return v;
  }
  return v.replace("image/", "") as CompressImageParams["format"];
}

interface CompJob {
  key: string;
  kind: "file" | "clipboard";
  path?: string;
  dataUrl?: string;
  name: string;
  size: number;
}
interface CompRow {
  key: string;
  name: string;
  kind: "file" | "clipboard";
  path?: string;
  srcBytes: number;
  outBytes: number;
  width: number;
  height: number;
  format: string;
  percent: number;
  kept: boolean;
  processing: boolean;
  saving: boolean;
  saved: boolean;
  failed: boolean;
  saveError: string;
  error: string;
  outPath: string;
  dataUrl: string;
}

const compJobs = ref<CompJob[]>([]);
const compRunning = ref(false);
const compSaving = ref(false);
const compPreview = ref<{ visible: boolean; row: CompRow | null }>({ visible: false, row: null });
const compRows = ref<CompRow[]>([]);
const compOutDirs = ref<string[]>([]);
const compWmFileInputRef = ref<HTMLInputElement | null>(null);

const compPreset = ref<keyof typeof PRESET_QUALITY | "custom">("balanced");
const compQuality = ref(82);
const compMaxDim = ref(0);
const compFormat = ref("keep");
const compTargetKb = ref(0);
const compWmKind = ref<"none" | "text" | "image" | "blind">("none");
const compWmText = ref("");
const compWmFontSize = ref(24);
const compWmColor = ref("#ffffff");
const compWmOpacity = ref(30);
const compWmRotation = ref(-30);
const compWmTiled = ref(true);
const compWmDensity = ref(55);
const compWmPosition = ref("bottom-right");
const compWmImageDataUrl = ref("");
const compWmImageName = ref("");
const compWmImageScale = ref(25);
const compWmStrength = ref(50);
const compAdvancedOpen = ref(false);

const compParams = computed<CompressImageParams>(() => {
  const quality =
    compPreset.value === "custom" ? compQuality.value : PRESET_QUALITY[compPreset.value];
  const p: CompressImageParams = {
    quality,
    maxDim: compMaxDim.value,
    format: fmtToApi(compFormat.value),
    // el-input-number 清空时为 null,归零避免后端反序列化失败
    targetKb: compTargetKb.value || 0,
  };
  if (compWmKind.value !== "none") {
    p.watermark = {
      kind: compWmKind.value,
      text: compWmText.value,
      fontSize: compWmFontSize.value || 24,
      color: compWmColor.value,
      opacity: compWmOpacity.value,
      rotation: compWmRotation.value,
      tiled: compWmTiled.value,
      density: compWmDensity.value,
      position: compWmPosition.value,
      imageDataUrl: compWmImageDataUrl.value,
      imageScale: compWmImageScale.value,
      strength: compWmStrength.value,
    };
  }
  return p;
});

function parentDirOf(p: string): string {
  const normalized = p.replace(/\\/g, "/");
  return normalized.slice(0, normalized.lastIndexOf("/")) || "/";
}

function pushFileJob(path: string, size = 0) {
  if (compJobs.value.some((j) => j.path === path)) {
    return;
  }
  compRows.value = [];
  const name = path.slice(path.lastIndexOf("/") + 1);
  compJobs.value.push({
    key: `f:${path}`,
    kind: "file",
    path,
    name,
    size,
  });
}

async function compAddFiles() {
  try {
    const picked = await open({
      multiple: true,
      filters: [{ name: "Images", extensions: COMP_EXTS }],
    });
    if (!picked) {
      return;
    }
    for (const p of Array.isArray(picked) ? picked : [picked]) {
      pushFileJob(p);
    }
    compAutoRun();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function compAddDir() {
  try {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string" || !picked) {
      return;
    }
    const files = await listImageFiles(picked);
    let n = 0;
    for (const f of files) {
      const ext = f.name.slice(f.name.lastIndexOf(".") + 1).toLowerCase();
      if (COMP_EXTS.includes(ext)) {
        pushFileJob(`${picked}/${f.name}`, f.size);
        n += 1;
      }
    }
    if (!n) {
      ElMessage.warning(t("images.compDirEmpty"));
      return;
    }
    compAutoRun();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function compPaste() {
  try {
    const img = await getClipboardImage();
    if (!img) {
      ElMessage.warning(t("toolbox.tools.imgcompress.noImage"));
      return;
    }
    const canvas = document.createElement("canvas");
    canvas.width = img.width;
    canvas.height = img.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      return;
    }
    ctx.putImageData(new ImageData(new Uint8ClampedArray(img.rgba), img.width, img.height), 0, 0);
    const dataUrl = canvas.toDataURL("image/png");
    const key = `c:${Date.now()}`;
    compRows.value = [];
      compJobs.value.push({
      key,
      kind: "clipboard",
      dataUrl,
      name: t("images.compClipboardName"),
      size: 0,
    });
    compAutoRun();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function compRemoveJob(key: string) {
  compJobs.value = compJobs.value.filter((j) => j.key !== key);
  compRows.value = compRows.value.filter((row) => row.key !== key);
  if (compPreview.value.row?.key === key) {
    compPreview.value.visible = false;
    compPreview.value.row = null;
  }
}

function compClear() {
  compJobs.value = [];
  compRows.value = [];
  compOutDirs.value = [];
  compPreview.value.visible = false;
  compPreview.value.row = null;
}

function compAutoRun() {
  if (compJobs.value.length === 1) {
    void compRun();
  }
}

function compJobSource(job: CompJob): string {
  return job.dataUrl || (job.path ? convertFileSrc(job.path) : "");
}

const compRowMap = computed(() => new Map(compRows.value.map((row) => [row.key, row])));

function compRowFor(key: string): CompRow | undefined {
  return compRowMap.value.get(key);
}

async function compRun() {
  if (!compJobs.value.length || compRunning.value) {
    return;
  }
  clearTimeout(compTimer);
  const jobs = [...compJobs.value];
  const params = compParams.value;
  compRunning.value = true;
  compRows.value = jobs.map((job) => ({
    key: job.key,
    name: job.name,
    kind: job.kind,
    path: job.path,
    srcBytes: job.size,
    outBytes: 0,
    width: 0,
    height: 0,
    format: "",
    percent: 0,
    kept: false,
    processing: false,
    saving: false,
    saved: false,
    failed: false,
    saveError: "",
    error: "",
    outPath: "",
    dataUrl: "",
  }));
  try {
    for (const row of compRows.value) {
      const job = jobs.find((item) => item.key === row.key);
      if (!job) {
        continue;
      }
      row.processing = true;
      try {
        const result =
          job.kind === "file"
            ? await compressImageFile(job.path!, params, null, true)
            : await compressImageData(job.dataUrl!, params);
        row.srcBytes = result.originalSize;
        const queued = compJobs.value.find((item) => item.key === job.key);
        if (queued) queued.size = result.originalSize;
        row.outBytes = result.size;
        row.width = result.width;
        row.height = result.height;
        row.format = result.format;
        row.kept = result.kept;
        row.dataUrl = result.dataUrl ?? "";
        row.percent =
          !row.kept && row.srcBytes > 0 && row.outBytes > 0
            ? Math.round((1 - row.outBytes / row.srcBytes) * 100)
            : 0;
      } catch (e) {
        row.failed = true;
        row.error = String(e);
      } finally {
        row.processing = false;
      }
    }
  } finally {
    compRunning.value = false;
    if (compParamsChangedWhileRunning) {
      compParamsChangedWhileRunning = false;
      if (compJobs.value.length === 1) {
        clearTimeout(compTimer);
        compTimer = setTimeout(() => void compRun(), 300);
      } else {
        compRows.value = [];
        compPreview.value.visible = false;
        compPreview.value.row = null;
      }
    }
  }
}

async function compCopyRow(row: CompRow) {
  if (!row.dataUrl) {
    return;
  }
  try {
    const img = await decodeImage(row.dataUrl);
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      return;
    }
    ctx.drawImage(img, 0, 0);
    const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
    await setClipboardImage({
      width: canvas.width,
      height: canvas.height,
      rgba: Array.from(data.data),
    });
    ElMessage.success(t("toolbox.tools.imgcompress.copied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function openCompPreview(row: CompRow) {
  if (row.dataUrl) {
    compPreview.value.row = row;
    compPreview.value.visible = true;
  }
}

async function compSaveRow(row: CompRow) {
  if (!row.dataUrl || row.saved || row.saving) {
    return;
  }
  row.saving = true;
  row.saveError = "";
  try {
    if (row.kind === "file" && row.path) {
      row.outPath = await saveCompressedImage(row.path, row.dataUrl);
      const dir = parentDirOf(row.path);
      if (!compOutDirs.value.includes(dir)) compOutDirs.value.push(dir);
    } else {
      row.outPath = await saveImage(row.dataUrl);
    }
    row.saved = true;
    ElMessage.success(t("images.compSavedOne"));
  } catch (e) {
    row.saveError = String(e);
    ElMessage.error(String(e));
  } finally {
    row.saving = false;
  }
}

async function compSaveReviewed() {
  const pending = compRows.value.filter(
    (row) => row.kind === "file" && row.dataUrl && !row.failed && !row.saved,
  );
  if (!pending.length || compSaving.value) {
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("images.compSaveConfirm", { n: pending.length }),
      t("images.compSaveTitle"),
      { type: "info" },
    );
  } catch {
    return;
  }
  compSaving.value = true;
  let saved = 0;
  for (const row of pending) {
    row.saving = true;
    row.saveError = "";
    try {
      row.outPath = await saveCompressedImage(row.path!, row.dataUrl);
      row.saved = true;
      saved += 1;
      const dir = parentDirOf(row.path!);
      if (!compOutDirs.value.includes(dir)) compOutDirs.value.push(dir);
    } catch (e) {
      row.saveError = String(e);
    } finally {
      row.saving = false;
    }
  }
  compSaving.value = false;
  const failed = pending.length - saved;
  if (failed) {
    ElMessage.warning(t("images.compSavePartial", { ok: saved, failed }));
  } else {
    ElMessage.success(t("images.compSavedCount", { n: saved }));
  }
}

const compSummary = computed(() => {
  const ready = compRows.value.filter((r) => !r.failed);
  if (!ready.length) {
    return null;
  }
  const srcBytes = ready.reduce((s, r) => s + r.srcBytes, 0);
  const outBytes = ready.reduce((s, r) => s + r.outBytes, 0);
  return { n: ready.length, src: srcBytes, out: outBytes };
});

const compSaveCount = computed(
  () => compRows.value.filter((row) => row.kind === "file" && row.dataUrl && !row.failed && !row.saved).length,
);

function compOpenOut() {
  if (compOutDirs.value.length) {
    void imagesRevealPath(`${compOutDirs.value[0]}/compressed`);
  }
}

function onWmFileChangeComp(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file || !file.type.startsWith("image/")) {
    input.value = "";
    return;
  }
  const reader = new FileReader();
  reader.onload = () => {
    compWmImageDataUrl.value = String(reader.result ?? "");
    compWmImageName.value = file.name;
  };
  reader.readAsDataURL(file);
  input.value = "";
}

// 单任务时参数变化自动重跑(防抖)
let compTimer: ReturnType<typeof setTimeout> | undefined;
let compParamsChangedWhileRunning = false;
watch(compParams, () => {
  if (view.value !== "compress") {
    return;
  }
  if (compRunning.value) {
    compParamsChangedWhileRunning = true;
    return;
  }
  if (compJobs.value.length === 1) {
    // 参数一变就使旧预览失效，避免用户在防抖等待期间保存旧结果。
    compRows.value = [];
    compPreview.value.visible = false;
    compPreview.value.row = null;
    clearTimeout(compTimer);
    compTimer = setTimeout(() => void compRun(), 300);
  } else if (compJobs.value.length > 1 && compRows.value.length) {
    // 多图预览必须与当前参数一致，避免把旧预览当成新参数的结果写出。
    compRows.value = [];
    compPreview.value.visible = false;
    compPreview.value.row = null;
  }
});

/* ---------- 照片多选 → 压缩所选 ---------- */
const selectMode = ref(false);
const selectedIds = ref<Set<number>>(new Set());

function toggleSelectMode() {
  selectMode.value = !selectMode.value;
  if (!selectMode.value) {
    selectedIds.value = new Set();
  }
}

function toggleSelect(it: ImageItemInfo) {
  const s = new Set(selectedIds.value);
  if (s.has(it.id)) {
    s.delete(it.id);
  } else {
    s.add(it.id);
  }
  selectedIds.value = s;
}

function compressSelected() {
  const jobs = photoItems.value
    .filter((i) => selectedIds.value.has(i.id))
    .map<CompJob>((i) => ({
      key: `f:${i.path}`,
      kind: "file",
      path: i.path,
      name: i.name,
      size: i.size,
    }));
  if (!jobs.length) {
    return;
  }
  compJobs.value = jobs;
  selectMode.value = false;
  selectedIds.value = new Set();
  view.value = "compress";
  void compRun();
}

async function favSelected() {
  try {
    for (const id of selectedIds.value) {
      await imagesSetFav(id, true);
    }
    const ids = selectedIds.value;
    items.value.forEach((i) => {
      if (ids.has(i.id)) {
        i.is_fav = true;
      }
    });
    ElMessage.success(t("images.favDone"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/** 删除所选照片:一次性批量移废纸篓(系统音效只播一次)。
 *  批量为原子操作:失败则全部未动,保留选区便于重试 */
async function deleteSelectedPhotos() {
  if (!selectedIds.value.size) {
    return;
  }
  const targets = items.value.filter((i) => selectedIds.value.has(i.id));
  if (!targets.length) {
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("images.deleteSelectedConfirm", { n: targets.length }),
      t("images.deleteSelected"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  try {
    await imagesDeletePaths(
      targets.map((i) => i.path),
      targets.map((i) => i.id),
    );
  } catch (e) {
    ElMessage.error(String(e));
    return;
  }
  const deleted = new Set(targets.map((i) => i.id));
  items.value = items.value.filter((i) => !deleted.has(i.id));
  if (viewer.item && deleted.has(viewer.item.id)) {
    closeViewer();
  }
  selectMode.value = false;
  selectedIds.value = new Set();
  await Promise.all([loadDirs(), loadTags()]);
  ElMessage.success(t("images.deleteDone"));
}

</script>

<template>
  <div class="w-screen h-screen panel-bg text-dp-primary overflow-hidden select-none">
    <!-- 顶栏(拖拽区) -->
    <WindowHeader :title="t('images.title')" :icon="Picture" @close="closeWindow">
      <el-radio-group v-model="view" size="small">
        <el-radio-button value="photos">{{ t("images.viewPhotos") }}</el-radio-button>
        <el-radio-button value="compress">{{ t("images.viewCompress") }}</el-radio-button>
        <el-radio-button value="similar">{{ t("images.viewSimilar") }}</el-radio-button>
        <el-radio-button value="dups">{{ t("images.viewDups") }}</el-radio-button>
      </el-radio-group>
      <el-radio-group v-if="view === 'photos'" v-model="photoLayout" size="small">
        <el-radio-button value="grid">{{ t("images.layoutGrid") }}</el-radio-button>
        <el-radio-button value="masonry">{{ t("images.layoutMasonry") }}</el-radio-button>
      </el-radio-group>
      <el-checkbox v-if="view === 'photos'" v-model="groupByDate" size="small">
        {{ t("images.groupByDate") }}
      </el-checkbox>
      <span v-if="view === 'photos'" class="text-[11px] text-dp-tertiary">
        {{ t("images.filterSmall") }}
      </span>
      <el-select v-if="view === 'photos'" v-model="minEdge" size="small" class="w-[96px]">
        <el-option :label="t('images.minEdgeAll')" :value="0" />
        <el-option :label="t('images.minEdgeOption', { n: 160 })" :value="160" />
        <el-option :label="t('images.minEdgeOption', { n: 320 })" :value="320" />
        <el-option :label="t('images.minEdgeOption', { n: 640 })" :value="640" />
      </el-select>
      <template #actions>
        <el-input
          v-model="searchInput"
          size="small"
          clearable
          :prefix-icon="Search"
          :placeholder="t('images.searchPh')"
          class="w-56"
        />
        <span
          v-if="view === 'photos' && total > 0"
          class="whitespace-nowrap text-[11px] text-dp-tertiary"
        >
          {{ t("images.totalCount", { n: total }) }}
        </span>
        <el-button
          v-if="view === 'photos'"
          size="small"
          text
          :type="selectMode ? 'primary' : ''"
          @click="toggleSelectMode"
        >
          {{ selectMode ? t("images.compExitSelect") : t("images.compSelect") }}
        </el-button>
        <span
          v-if="scanChip.active"
          class="flex items-center gap-1.5 whitespace-nowrap text-[11px] text-dp-tertiary"
        >
          <el-icon class="is-loading" :size="12"><Loading /></el-icon>
          <span>
            {{
              scanChip.thumbsTotal > 0
                ? t("images.scanChipFull", {
                    s: scanChip.scanned,
                    d: scanChip.thumbsDone,
                    t: scanChip.thumbsTotal,
                  })
                : t("images.scanChipIndex", { s: scanChip.scanned })
            }}
          </span>
          <el-icon
            class="cursor-pointer hover:text-dp-muted"
            :size="12"
            :title="t('images.scanCancel')"
            @click="cancelAllScans"
          >
            <Close />
          </el-icon>
        </span>
      </template>
    </WindowHeader>

    <div class="flex h-[calc(100%-3rem)]">
      <!-- 侧边栏 -->
      <aside class="w-52 shrink-0 border-r border-dp-divider bg-dp-card-bg flex flex-col overflow-y-auto">
        <div class="p-2.5">
          <div class="flex items-center gap-1.5">
            <span class="text-[11px] font-medium text-dp-muted flex-1">
              {{ t("images.libraries") }}
            </span>
            <el-tooltip :content="t('images.addDir')">
              <el-button size="small" :icon="FolderAdd" circle text @click="pickDir" />
            </el-tooltip>
          </div>
          <div
            class="flex items-center gap-1 px-1.5 py-1 rounded-md cursor-pointer text-[11px] leading-[1.6]"
            :class="dirFilter === null && !favOnly && !tagFilter ? 'bg-[var(--el-color-primary-light-9,#ecf5ff)] text-dp-accent' : 'text-dp-muted hover:bg-dp-btn-bg'"
            @click="showAllPhotos"
          >
            <el-icon class="shrink-0" :size="11"><Picture /></el-icon>
            <span class="truncate flex-1 min-w-0">{{ t("images.allPhotos") }}</span>
          </div>
          <div
            v-for="d in dirs"
            :key="d.id"
            class="group flex items-center gap-1 px-1.5 py-1 rounded-md cursor-pointer text-[11px] leading-[1.6]"
            :class="dirFilter === d.id && !favOnly && !tagFilter ? 'bg-[var(--el-color-primary-light-9,#ecf5ff)] text-dp-accent' : 'text-dp-muted hover:bg-dp-btn-bg'"
            @click="selectDir(d.id)"
          >
            <el-icon
              v-if="scanning[d.id]"
              class="is-loading shrink-0"
              :size="11"
              :title="t('images.scanning')"
              @click.stop="imagesTaskCancel(d.id)"
            >
              <Loading />
            </el-icon>
            <el-icon v-else class="shrink-0" :size="11"><Picture /></el-icon>
            <span class="truncate flex-1 min-w-0" :title="d.path">{{ dirDisplay(d.path) }}</span>
            <span class="shrink-0 text-[10px] text-dp-tertiary">{{ d.item_count }}</span>
            <span class="hidden group-hover:flex items-center shrink-0">
              <el-icon :size="11" class="hover:text-dp-accent" :title="t('images.rescan')" @click.stop="rescan(d.id)">
                <Refresh />
              </el-icon>
              <el-icon :size="11" class="hover:text-[var(--el-color-danger,#f56c6c)]" :title="t('images.removeDir')" @click.stop="removeDir(d)">
                <Close />
              </el-icon>
            </span>
          </div>
        </div>

        <div class="p-2.5 border-t border-dp-divider">
          <button
            class="w-full flex items-center gap-1.5 px-1.5 py-1 rounded-md text-[11px] leading-[1.6]"
            :class="favOnly ? 'bg-[var(--el-color-primary-light-9,#ecf5ff)] text-dp-accent' : 'text-dp-muted hover:bg-dp-btn-bg'"
            @click="favOnly = !favOnly; dirFilter = null; tagFilter = null"
          >
            <el-icon :size="11">
              <StarFilled v-if="favOnly" />
              <Star v-else />
            </el-icon>
            {{ t("images.favorites") }}
          </button>
        </div>

        <div class="p-2.5 border-t border-dp-divider">
          <div class="flex items-center gap-1.5 mb-1">
            <span class="text-[11px] font-medium text-dp-muted flex-1">{{ t("images.savedViews") }}</span>
            <el-tooltip :content="t('images.saveView')">
              <el-button size="small" :icon="Plus" circle text @click="saveCurrentView" />
            </el-tooltip>
          </div>
          <div
            v-for="sv in savedViews"
            :key="sv.id"
            class="group flex items-center gap-1 px-1.5 py-1 rounded-md cursor-pointer text-[11px] text-dp-muted hover:bg-dp-btn-bg"
            @click="applySavedView(sv)"
          >
            <el-icon :size="11"><Star /></el-icon>
            <span class="truncate flex-1 min-w-0">{{ sv.name }}</span>
            <el-icon
              class="hidden group-hover:block shrink-0 hover:text-[var(--el-color-danger,#f56c6c)]"
              :size="11"
              @click.stop="removeSavedView(sv)"
            >
              <Close />
            </el-icon>
          </div>
          <div v-if="!savedViews.length" class="text-[11px] text-dp-tertiary px-1.5">
            {{ t("images.noSavedViews") }}
          </div>
        </div>

        <div class="p-2.5 border-t border-dp-divider flex-1">
          <div class="flex items-center gap-1.5 mb-1">
            <span class="text-[11px] font-medium text-dp-muted flex-1">{{ t("images.tags") }}</span>
          </div>
          <div class="text-[10px] text-dp-tertiary leading-[1.5] mb-1.5">
            {{ t("images.tagHint") }}
          </div>
          <div class="flex items-center gap-1 mb-1.5">
            <el-input
              v-model="newTagName"
              size="small"
              :placeholder="t('images.addTag')"
              class="flex-1 min-w-0 [&_.el-input\_\_inner]:text-[11px] [&_.el-input\_\_inner]:h-[22px]"
              @keyup.enter="addTag"
            />
            <el-color-picker v-model="tagColor" size="small" />
            <el-button size="small" :icon="Plus" circle text @click="addTag" />
          </div>
          <div
            v-if="newTagParent"
            class="flex items-center gap-1 mb-1.5 px-1.5 text-[10px] text-dp-accent"
          >
            <span class="truncate flex-1 min-w-0">
              {{ t("images.newTagUnder", { name: newTagParentName }) }}
            </span>
            <el-icon class="shrink-0 cursor-pointer" :size="10" @click="newTagParent = 0">
              <Close />
            </el-icon>
          </div>
          <div
            v-for="row in tagTree"
            :key="row.tag.id"
            class="group flex items-center gap-1 py-1 pr-1.5 rounded-md cursor-pointer text-[11px]"
            :style="{ paddingLeft: `${6 + row.depth * 12}px` }"
            :class="tagFilter === row.tag.id ? 'bg-[var(--el-color-primary-light-9,#ecf5ff)] text-dp-accent' : 'text-dp-muted hover:bg-dp-btn-bg'"
            @click="selectTag(row.tag.id)"
          >
            <span
              class="w-2.5 h-2.5 rounded-full shrink-0 cursor-pointer border border-white/40 hover:scale-125 transition-transform"
              :style="{ background: row.tag.color || '#409eff' }"
              :title="t('images.tagDotTip')"
              @click.stop="openTagEdit(row.tag)"
            />
            <span class="truncate flex-1 min-w-0">{{ row.tag.name }}</span>
            <span class="shrink-0 text-[10px] text-dp-tertiary">{{ row.tag.item_count }}</span>
            <el-icon
              class="hidden group-hover:block shrink-0 hover:text-dp-accent"
              :size="11"
              :title="t('images.childTag')"
              @click.stop="toggleNewTagParent(row.tag)"
            >
              <Plus />
            </el-icon>
            <el-icon
              class="hidden group-hover:block shrink-0 hover:text-[var(--el-color-danger,#f56c6c)]"
              :size="11"
              @click.stop="removeTag(row.tag)"
            >
              <Close />
            </el-icon>
          </div>
          <div v-if="!tags.length" class="text-[11px] text-dp-tertiary px-1.5">
            {{ t("images.noTags") }}
          </div>
        </div>
      </aside>

      <!-- 主区 -->
      <main ref="mainRef" class="flex-1 min-w-0 overflow-y-auto view-scroll" @scroll="onMainScroll">
        <!-- 照片:按月分组网格 -->
        <template v-if="view === 'photos'">
          <template v-if="photoItems.length">
            <section v-for="g in grouped" :key="g.key">
              <div
                v-if="g.label"
                class="sticky top-0 z-10 px-4 py-1.5 bg-dp-panel-bg/90 backdrop-blur text-xs font-medium text-dp-muted border-b border-dp-divider/60"
              >
                {{ g.label }}
                <span class="text-dp-tertiary text-[11px] ml-1">{{ g.items.length }}</span>
              </div>
              <div
                :class="photoLayout === 'grid'
                  ? 'p-3 grid gap-1.5 grid-cols-[repeat(auto-fill,minmax(118px,1fr))]'
                  : 'p-3 columns-2 sm:columns-3 lg:columns-4 xl:columns-5 gap-1.5'"
              >
                <div
                  v-for="it in g.items"
                  :key="it.id"
                  role="button"
                  tabindex="0"
                  class="relative rounded-lg overflow-hidden bg-dp-btn-bg group border cursor-pointer"
                  :class="[
                    selectMode && selectedIds.has(it.id) ? 'border-dp-accent' : 'border-dp-card-border',
                    photoLayout === 'grid' ? 'aspect-square' : 'mb-1.5 w-full break-inside-avoid',
                  ]"
                  draggable="true"
                  @dragstart="onDragCard(it, $event)"
                  @mouseenter="onPhotoHover(it)"
                  @click="selectMode ? toggleSelect(it) : openViewer(it)"
                  @keydown.enter.prevent="selectMode ? toggleSelect(it) : openViewer(it)"
                >
                  <img
                    :src="imgSrc('thumb', it.id, imgV(it))"
                    loading="lazy"
                    draggable="false"
                    class="w-full object-cover transition-transform group-hover:scale-[1.03]"
                    :class="[
                      photoLayout === 'grid' ? 'h-full' : '',
                      selectMode && selectedIds.has(it.id) ? 'opacity-75' : '',
                    ]"
                    :style="photoLayout === 'masonry' && it.width > 0 && it.height > 0
                      ? { aspectRatio: `${it.width} / ${it.height}` }
                      : undefined"
                    alt=""
                  />
                  <span
                    v-if="selectMode && selectedIds.has(it.id)"
                    class="absolute top-1 left-1 z-[2] flex size-5 items-center justify-center rounded-full bg-dp-accent text-white"
                  >
                    <el-icon :size="10"><Check /></el-icon>
                  </span>
                  <span
                    v-else-if="selectMode"
                    class="absolute top-1 left-1 z-[2] flex size-5 items-center justify-center rounded-full border border-white/80 bg-black/20 text-white/0 transition-colors duration-150 group-hover:text-white/90"
                  >
                    <el-icon :size="10"><Check /></el-icon>
                  </span>
                  <div
                    v-else
                    class="absolute inset-x-0 top-0 hidden items-center justify-end gap-1 p-1 group-hover:flex"
                  >
                    <span class="pointer-events-none absolute inset-x-0 top-0 h-8 bg-[linear-gradient(to_bottom,rgba(0,0,0,0.42),transparent)]"></span>
                    <button
                      type="button"
                      class="relative z-[1] inline-flex size-6 items-center justify-center rounded-full bg-black/35 text-white/90 transition-colors duration-150 hover:bg-black/55"
                      :title="it.is_fav ? t('images.unfavorite') : t('images.favorite')"
                      @click.stop="toggleFavItem(it)"
                    >
                      <el-icon :size="12"><component :is="it.is_fav ? StarFilled : Star" /></el-icon>
                    </button>
                    <el-popover
                      trigger="hover"
                      placement="bottom-end"
                      :width="220"
                      :show-after="80"
                      :hide-after="120"
                      popper-class="!p-2"
                      @before-enter="loadPickerTags(it)"
                    >
                      <template #reference>
                        <button
                          type="button"
                          class="relative z-[1] inline-flex size-6 items-center justify-center rounded-full bg-black/35 text-white/90 transition-colors duration-150 hover:bg-black/55"
                          :title="t('images.setTags')"
                          @click.stop
                        >
                          <el-icon :size="12"><PriceTag /></el-icon>
                        </button>
                      </template>
                      <div class="flex max-h-[220px] flex-col gap-0.5 overflow-y-auto">
                        <div class="mb-1 px-1 text-[10px] text-dp-tertiary">{{ t("images.pickTagHint") }}</div>
                        <button
                          v-for="tg in tags"
                          :key="tg.id"
                          type="button"
                          class="flex w-full items-center gap-1.5 rounded-[6px] px-1.5 py-1 text-left text-[11px] transition-colors hover:bg-dp-hover-bg"
                          :class="pickerHasTag(it.id, tg.id) ? 'text-dp-primary' : 'text-dp-muted'"
                          @click="togglePickerTag(it, tg)"
                        >
                          <span class="inline-block h-2 w-2 shrink-0 rounded-full" :style="{ background: tg.color || '#409eff' }" />
                          <span class="min-w-0 flex-1 truncate">{{ tg.name }}</span>
                          <el-icon v-if="pickerHasTag(it.id, tg.id)" :size="12" class="shrink-0 text-dp-accent"><Check /></el-icon>
                        </button>
                        <div v-if="!tags.length" class="px-1 py-2 text-center text-[11px] text-dp-tertiary">
                          {{ t("images.noTags") }}
                        </div>
                      </div>
                    </el-popover>
                    <button
                      type="button"
                      class="relative z-[1] inline-flex size-6 items-center justify-center rounded-full bg-black/35 text-white/90 transition-colors duration-150 hover:bg-black/55"
                      :title="t('images.copyPath')"
                      @click.stop="copyImagePath(it)"
                    >
                      <el-icon :size="12"><CopyDocument /></el-icon>
                    </button>
                    <button
                      type="button"
                      class="relative z-[1] inline-flex size-6 items-center justify-center rounded-full bg-black/35 text-white/90 transition-colors duration-150 hover:bg-black/55"
                      :title="`${t('images.locate')} · ${parentDirOf(it.path)}`"
                      @click.stop="imagesRevealPath(it.path)"
                    >
                      <el-icon :size="12"><FolderOpened /></el-icon>
                    </button>
                    <button
                      type="button"
                      class="relative z-[1] inline-flex size-6 items-center justify-center rounded-full bg-black/35 text-white/90 transition-colors duration-150 hover:bg-red-500/80"
                      :title="t('common.delete')"
                      @click.stop="deletePhotoItem(it)"
                    >
                      <el-icon :size="12"><Delete /></el-icon>
                    </button>
                  </div>
                  <span
                    v-if="itemTagColors(it).length"
                    class="absolute bottom-1 left-1 flex gap-0.5"
                  >
                    <span
                      v-for="(c, ci) in itemTagColors(it).slice(0, 3)"
                      :key="ci"
                      class="w-1.5 h-1.5 rounded-full border border-white/80"
                      :style="{ background: c }"
                    />
                  </span>
                  <el-icon
                    v-if="it.is_fav"
                    class="absolute right-1 top-1 text-[#f7ba2a] drop-shadow"
                    :class="selectMode ? '' : 'group-hover:hidden'"
                    :size="13"
                  >
                    <StarFilled />
                  </el-icon>
                </div>
              </div>
            </section>
            <div v-if="loading" class="py-6 flex justify-center text-dp-tertiary">
              <el-icon class="is-loading" :size="18"><Loading /></el-icon>
            </div>
            <div
              v-if="selectMode"
              class="sticky bottom-2 z-20 mx-3 flex items-center gap-2 px-3 py-2 rounded-xl bg-dp-card-bg border border-dp-card-border shadow-[0_4px_16px_rgba(31,41,55,0.2)]"
            >
              <span class="text-xs text-dp-muted flex-1">
                {{ t("images.compSelected", { n: selectedIds.size }) }}
              </span>
              <el-button size="small" type="primary" :disabled="!selectedIds.size" @click="compressSelected">
                {{ t("images.compCompressSelected") }}
              </el-button>
              <el-button size="small" :disabled="!selectedIds.size" @click="openTagDialog">
                {{ t("images.tagForSelected") }}
              </el-button>
              <el-button size="small" :disabled="!selectedIds.size" @click="favSelected">
                {{ t("images.compFavSelected") }}
              </el-button>
              <el-button size="small" type="danger" :disabled="!selectedIds.size" @click="deleteSelectedPhotos">
                {{ t("images.deleteSelected") }}
              </el-button>
            </div>
          </template>
          <el-empty v-else-if="!loading" :description="t('images.emptyHint')" :image-size="72">
            <el-button type="primary" size="small" :icon="FolderAdd" @click="pickDir">
              {{ t("images.addDir") }}
            </el-button>
          </el-empty>
        </template>

        <!-- 高级压缩:顶部选项 + 全宽结果 -->
        <template v-else-if="view === 'compress'">
          <div class="flex h-full min-h-0 flex-col gap-2.5 p-3">
            <div class="shrink-0 rounded-[10px] border border-dp-card-border bg-dp-card-bg p-2.5 flex flex-col gap-2.5">
              <!-- 导入 + 开始压缩 -->
              <div class="flex items-center gap-2">
                <el-button size="small" type="primary" :disabled="compRunning || compSaving" @click="compAddFiles">
                  {{ t("images.compImportFiles") }}
                </el-button>
                <el-button size="small" :disabled="compRunning || compSaving" @click="compAddDir">
                  {{ t("images.compImportDir") }}
                </el-button>
                <el-button size="small" :icon="Picture" :disabled="compRunning || compSaving" @click="compPaste">
                  {{ t("images.compPaste") }}
                </el-button>
                <el-button size="small" :disabled="!compJobs.length || compRunning || compSaving" @click="compClear">
                  {{ t("images.compClear") }}
                </el-button>
                <span
                  class="text-[10px] leading-[1.5] text-dp-tertiary truncate min-w-0"
                  :title="t('images.compPasteHint')"
                >
                  {{ t("images.compPasteHint") }}
                </span>
                <el-button
                  size="small"
                  type="primary"
                  :loading="compRunning"
                  :disabled="!compJobs.length || compSaving"
                  class="ml-auto shrink-0"
                  @click="compRun"
                >
                  {{ compRunning
                    ? t("toolbox.tools.imgcompress.batchRunning")
                    : t("images.compStart", { n: compJobs.length }) }}
                </el-button>
              </div>

              <!-- 参数(横排) -->
              <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.preset") }}</span>
                  <el-select v-model="compPreset" size="small" class="w-[104px]">
                    <el-option :label="t('toolbox.tools.imgcompress.presetBalanced')" value="balanced" />
                    <el-option :label="t('toolbox.tools.imgcompress.presetHigh')" value="high" />
                    <el-option :label="t('toolbox.tools.imgcompress.presetSmall')" value="small" />
                    <el-option :label="t('toolbox.tools.imgcompress.presetCustom')" value="custom" />
                  </el-select>
                </div>
                <div v-if="compPreset === 'custom'" class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.quality") }}</span>
                  <el-slider v-model="compQuality" :min="1" :max="100" class="w-[140px]" />
                  <span class="text-xs text-dp-accent shrink-0 min-w-[36px] text-right">{{ compQuality }}%</span>
                </div>
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.maxDim") }}</span>
                  <el-radio-group v-model="compMaxDim" size="small">
                    <el-radio-button :value="0">{{ t("toolbox.tools.imgcompress.noLimit") }}</el-radio-button>
                    <el-radio-button :value="1920">1920</el-radio-button>
                    <el-radio-button :value="1280">1280</el-radio-button>
                    <el-radio-button :value="720">720</el-radio-button>
                  </el-radio-group>
                </div>
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.format") }}</span>
                  <el-select v-model="compFormat" size="small" class="w-[104px]">
                    <el-option :label="t('toolbox.tools.imgcompress.fmtOriginal')" value="keep" />
                    <el-option :label="t('toolbox.tools.imgcompress.fmtAuto')" value="auto" />
                    <el-option label="JPEG" value="image/jpeg" />
                    <el-option label="PNG" value="image/png" />
                    <el-option label="WebP" value="image/webp" />
                  </el-select>
                </div>
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.targetSize") }}</span>
                  <el-input-number
                    v-model="compTargetKb"
                    size="small"
                    :min="0"
                    :max="102400"
                    :step="50"
                    :controls="false"
                    class="w-[72px] [&_.el-input\_\_inner]:text-[12px]"
                  />
                  <span class="text-[10px] text-dp-tertiary shrink-0">KB</span>
                  <span
                    class="text-[10px] text-dp-tertiary truncate max-w-[180px]"
                    :title="t('images.compTargetHint')"
                  >
                    {{ t("images.compTargetHint") }}
                  </span>
                </div>
                <div
                  class="flex items-center gap-1 cursor-pointer select-none ml-auto"
                  @click="compAdvancedOpen = !compAdvancedOpen"
                >
                  <span class="text-xs text-dp-muted">{{ t("toolbox.tools.imgcompress.advanced") }}</span>
                  <el-icon
                    :size="12"
                    class="text-dp-muted transition-transform duration-200"
                    :class="compAdvancedOpen ? 'rotate-180' : ''"
                  >
                    <ArrowDown />
                  </el-icon>
                </div>
              </div>

              <!-- 高级:水印 -->
              <div v-show="compAdvancedOpen" class="flex flex-col gap-2">
                <div class="text-[11px] font-medium text-dp-muted flex items-center gap-1.5">
                  <span class="w-1 h-3 rounded-full bg-dp-accent/70"></span>
                  {{ t("images.compSecWatermark") }}
                </div>
                <div class="flex items-center gap-2">
                  <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.watermark") }}</span>
                  <el-select v-model="compWmKind" size="small" class="w-[104px]">
                    <el-option :label="t('toolbox.tools.imgcompress.wmOff')" value="none" />
                    <el-option :label="t('toolbox.tools.imgcompress.wmText')" value="text" />
                    <el-option :label="t('toolbox.tools.imgcompress.wmImage')" value="image" />
                    <el-option :label="t('toolbox.tools.imgcompress.wmBlind')" value="blind" />
                  </el-select>
                </div>
                <div
                  v-if="compWmKind !== 'none'"
                  class="p-2 bg-dp-panel-bg border border-dp-divider rounded-lg flex flex-wrap items-center gap-x-4 gap-y-2"
                >
                  <div class="flex items-center gap-2">
                    <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmContent") }}</span>
                    <el-input
                      v-model="compWmText"
                      size="small"
                      class="w-[200px] [&_.el-input\_\_inner]:text-[12px]"
                    />
                    <el-color-picker v-model="compWmColor" size="small" />
                  </div>
                  <div class="flex items-center gap-2">
                    <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmOpacity") }}</span>
                    <el-slider v-model="compWmOpacity" :min="0" :max="100" class="w-[150px]" />
                    <span class="text-[11px] text-dp-accent w-[30px] text-right shrink-0">{{ compWmOpacity }}%</span>
                  </div>
                  <div class="flex items-center gap-2">
                    <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmRotation") }}</span>
                    <el-slider v-model="compWmRotation" :min="-90" :max="90" class="w-[150px]" />
                    <span class="text-[11px] text-dp-accent w-[30px] text-right shrink-0">{{ compWmRotation }}°</span>
                  </div>
                  <template v-if="compWmKind !== 'blind'">
                    <div class="flex items-center gap-2">
                      <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmLayout") }}</span>
                      <el-radio-group v-model="compWmTiled" size="small">
                        <el-radio-button :value="true">{{ t("toolbox.tools.imgcompress.wmTile") }}</el-radio-button>
                        <el-radio-button :value="false">{{ t("toolbox.tools.imgcompress.wmSingle") }}</el-radio-button>
                      </el-radio-group>
                      <template v-if="compWmKind === 'text'">
                        <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmFontSize") }}</span>
                        <el-input-number
                          v-model="compWmFontSize"
                          size="small"
                          :min="8"
                          :max="200"
                          :controls="false"
                          class="w-[52px] [&_.el-input\_\_inner]:text-[12px]"
                        />
                      </template>
                    </div>
                    <div v-if="compWmTiled" class="flex items-center gap-2">
                      <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmDensity") }}</span>
                      <el-slider v-model="compWmDensity" :min="5" :max="95" class="w-[150px]" />
                    </div>
                    <div v-else class="flex items-center gap-2">
                      <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmPosition") }}</span>
                      <el-select v-model="compWmPosition" size="small" class="w-[92px]">
                        <el-option :label="t('toolbox.tools.imgcompress.posCenter')" value="center" />
                        <el-option :label="t('toolbox.tools.imgcompress.posTopLeft')" value="top-left" />
                        <el-option :label="t('toolbox.tools.imgcompress.posTopRight')" value="top-right" />
                        <el-option :label="t('toolbox.tools.imgcompress.posBottomLeft')" value="bottom-left" />
                        <el-option :label="t('toolbox.tools.imgcompress.posBottomRight')" value="bottom-right" />
                      </el-select>
                      <template v-if="compWmKind === 'image'">
                        <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmScale") }}</span>
                        <el-slider v-model="compWmImageScale" :min="5" :max="100" class="w-[150px]" />
                      </template>
                    </div>
                  </template>
                  <template v-else>
                    <div class="flex items-center gap-2">
                      <span class="text-[11px] text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmStrength") }}</span>
                      <el-slider v-model="compWmStrength" :min="1" :max="100" class="w-[150px]" />
                    </div>
                    <div class="text-[10px] leading-[1.5] text-dp-tertiary">
                      {{ t("toolbox.tools.imgcompress.wmBlindHint") }}
                    </div>
                  </template>
                  <div v-if="compWmKind === 'image'" class="flex items-center gap-2">
                    <el-button size="small" :icon="Picture" @click="compWmFileInputRef?.click()">
                      {{ t("toolbox.tools.imgcompress.wmPickImage") }}
                    </el-button>
                    <el-icon v-if="compWmImageDataUrl" class="text-[var(--el-color-success,#67c23a)]" :size="12">
                      <Check />
                    </el-icon>
                    <span v-if="compWmImageName" class="text-[11px] text-dp-tertiary truncate max-w-[180px]">
                      {{ compWmImageName }}
                    </span>
                    <input
                      ref="compWmFileInputRef"
                      type="file"
                      accept="image/*"
                      class="hidden"
                      @change="onWmFileChangeComp"
                    />
                  </div>
                </div>
              </div>

              <div class="text-[10px] leading-[1.5] text-dp-tertiary">
                {{ t("images.compBatchOut") }}
              </div>
            </div>

            <!-- 队列与压缩结果合并：每张图在同一行内预览并操作。 -->
            <div
              v-if="compJobs.length"
              class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-[10px] border border-dp-card-border bg-dp-card-bg"
            >
              <div class="flex shrink-0 items-center gap-2 border-b border-dp-divider px-3 py-2 text-xs">
                <span class="font-medium text-dp-muted">{{ t("images.compQueue", { n: compJobs.length }) }}</span>
                <span v-if="!compRunning && compSummary" class="min-w-0 flex-1 truncate text-dp-tertiary">
                  {{ t("images.compBatchSummary", {
                    n: compSummary.n,
                    s: kb(compSummary.src),
                    d: kb(compSummary.out),
                  }) }}
                </span>
                <span
                  v-if="!compRunning && compSummary && compSummary.out > compSummary.src"
                  class="shrink-0 text-[10px] text-[var(--el-color-warning,#e6a23c)]"
                >
                  {{ t("toolbox.tools.imgcompress.outputLarger") }}
                </span>
                <el-button
                  v-if="compSaveCount"
                  size="small"
                  text
                  type="primary"
                  :loading="compSaving"
                  @click="compSaveReviewed"
                >
                  {{ t("images.compSaveReviewed", { n: compSaveCount }) }}
                </el-button>
                <el-button v-if="compOutDirs.length" size="small" text type="primary" @click="compOpenOut">
                  {{ t("images.compOpenOut") }}
                </el-button>
              </div>
              <div class="min-h-0 flex-1 overflow-y-auto divide-y divide-dp-divider">
                <div
                  v-for="job in compJobs"
                  :key="job.key"
                  class="flex min-w-0 items-center gap-2 px-3 py-2"
                  :title="job.path || job.name"
                >
                  <button
                    type="button"
                    class="group relative flex h-[52px] w-[64px] shrink-0 items-center justify-center overflow-hidden rounded border border-dp-card-border bg-dp-panel-bg"
                    :class="compRowFor(job.key)?.dataUrl ? 'cursor-pointer' : 'cursor-default'"
                    :title="compRowFor(job.key)?.dataUrl ? t('images.compPreview') : job.name"
                    :disabled="!compRowFor(job.key)?.dataUrl"
                    @click="compRowFor(job.key)?.dataUrl && openCompPreview(compRowFor(job.key)!)"
                  >
                    <img
                      v-if="compRowFor(job.key)?.dataUrl || compJobSource(job)"
                      :src="compRowFor(job.key)?.dataUrl || compJobSource(job)"
                      loading="lazy"
                      class="h-full w-full object-contain"
                      alt=""
                    />
                    <el-icon v-else-if="compRowFor(job.key)?.processing" class="is-loading text-dp-tertiary" :size="18"><Loading /></el-icon>
                    <el-icon v-else class="text-dp-tertiary" :size="18"><Picture /></el-icon>
                    <span
                      v-if="compRowFor(job.key)?.dataUrl"
                      class="absolute inset-0 flex items-center justify-center bg-black/35 text-[10px] text-white opacity-0 transition-opacity group-hover:opacity-100"
                    >
                      {{ t("images.compPreview") }}
                    </span>
                  </button>
                  <div class="min-w-0 flex-1">
                    <div class="truncate text-xs font-medium text-dp-primary">{{ job.name }}</div>
                    <div v-if="compRowFor(job.key)?.dataUrl" class="mt-1 flex flex-wrap items-center gap-x-1 text-[10px] text-dp-tertiary">
                      <span>{{ kb(compRowFor(job.key)!.srcBytes) }}</span>
                      <span>→</span>
                      <span class="font-medium text-dp-accent">{{ kb(compRowFor(job.key)!.outBytes) }}</span>
                      <span>· {{ compRowFor(job.key)!.width }}×{{ compRowFor(job.key)!.height }} · {{ compRowFor(job.key)!.format }}</span>
                      <span v-if="compRowFor(job.key)!.kept">· {{ t("toolbox.tools.imgcompress.batchKept") }}</span>
                      <span v-else-if="compRowFor(job.key)!.outBytes > compRowFor(job.key)!.srcBytes" class="text-[var(--el-color-warning,#e6a23c)]">
                        · {{ t("toolbox.tools.imgcompress.outputLarger") }}
                      </span>
                      <span v-else-if="compRowFor(job.key)!.percent > 0" class="text-[var(--el-color-success,#67c23a)]">
                        · -{{ compRowFor(job.key)!.percent }}%
                      </span>
                    </div>
                    <div v-else-if="compRowFor(job.key)?.failed" class="mt-1 truncate text-[10px] text-[var(--el-color-danger,#f56c6c)]" :title="compRowFor(job.key)?.error">
                      {{ t("toolbox.tools.imgcompress.batchFail") }} · {{ compRowFor(job.key)?.error }}
                    </div>
                    <div v-else-if="compRowFor(job.key)?.processing" class="mt-1 text-[10px] text-dp-accent">
                      {{ t("toolbox.tools.imgcompress.batchRunning") }}
                    </div>
                    <div v-else-if="job.size > 0" class="mt-1 text-[10px] text-dp-tertiary">{{ kb(job.size) }}</div>
                  </div>
                  <div class="flex shrink-0 items-center gap-1">
                    <el-button
                      size="small"
                      text
                      type="primary"
                      :disabled="!compRowFor(job.key)?.dataUrl"
                      @click="compRowFor(job.key) && openCompPreview(compRowFor(job.key)!)"
                    >
                      {{ t("images.compPreview") }}
                    </el-button>
                    <el-button
                      v-if="compRowFor(job.key)?.dataUrl && !compRowFor(job.key)?.saved"
                      size="small"
                      text
                      type="primary"
                      :loading="compRowFor(job.key)?.saving"
                      @click="compRowFor(job.key) && compSaveRow(compRowFor(job.key)!)"
                    >
                      {{ t("images.compSaveOne") }}
                    </el-button>
                    <span v-else-if="compRowFor(job.key)?.saved" class="text-[10px] text-dp-tertiary" :title="compRowFor(job.key)?.outPath">
                      {{ t("images.compSavedLabel") }}
                    </span>
                    <el-button
                      v-if="compRowFor(job.key)?.dataUrl && job.kind === 'clipboard'"
                      size="small"
                      text
                      :icon="CopyDocument"
                      :title="t('toolbox.tools.imgcompress.copyImage')"
                      @click="compCopyRow(compRowFor(job.key)!)"
                    />
                    <el-button
                      v-if="job.path && compRowFor(job.key)?.saved"
                      size="small"
                      text
                      type="primary"
                      @click="imagesRevealPath(parentDirOf(compRowFor(job.key)!.outPath))"
                    >
                      {{ t("images.compOpenOut") }}
                    </el-button>
                    <el-button
                      size="small"
                      text
                      :icon="Close"
                      :disabled="compRunning || compSaving"
                      :title="t('common.delete')"
                      @click="compRemoveJob(job.key)"
                    />
                  </div>
                </div>
              </div>
            </div>
            <el-empty v-else :description="t('images.compEmpty')" :image-size="72" />
          </div>
        </template>

        <!-- 近似相似(phash) -->
        <template v-else-if="view === 'similar'">
          <div class="p-4">
            <div class="flex items-center gap-3 mb-3">
              <el-button
                type="primary"
                size="small"
                :loading="phashRunning"
                :icon="Refresh"
                @click="startPhash"
              >
                {{ phashRunning
                  ? t("images.phashRunning", { done: phashProgress.done, total: phashProgress.total })
                  : t("images.phashStart") }}
              </el-button>
              <el-input-number
                v-model="similarThreshold"
                :min="2"
                :max="24"
                size="small"
                class="!w-[90px]"
                :title="t('images.similarThreshold')"
              />
              <el-button
                v-if="similarGroups.length"
                type="danger"
                size="small"
                :icon="Warning"
                @click="deleteSelectedSimilar"
              >
                {{ t("images.deleteSelected") }}
              </el-button>
              <span class="text-[11px] text-dp-tertiary">{{ t("images.phashHint") }}</span>
            </div>

            <template v-if="similarGroups.length">
              <div
                v-for="g in similarGroups"
                :key="g.hash"
                class="mb-4 p-2.5 bg-dp-card-bg border border-dp-card-border rounded-[10px]"
              >
                <div class="text-[11px] text-dp-muted mb-2 flex items-center gap-2">
                  <span>{{ t("images.similarGroup", { n: g.items.length }) }}</span>
                  <span class="text-dp-tertiary text-[10px] font-mono truncate">{{ g.hash.slice(0, 16) }}…</span>
                </div>
                <div class="flex gap-2 flex-wrap">
                  <button
                    v-for="it in g.items"
                    :key="it.id"
                    class="relative w-[104px] rounded-lg overflow-hidden border-2 bg-dp-btn-bg group"
                    :class="similarSelection[g.hash]?.includes(it.id) ? 'border-[var(--el-color-danger,#f56c6c)]' : 'border-transparent'"
                    :title="similarSelection[g.hash]?.includes(it.id) ? t('images.markDelete') : t('images.keep')"
                    @click="toggleSimilarPick(g.hash, it.id)"
                  >
                    <img
                      :src="imgSrc('thumb', it.id, imgV(it))"
                      loading="lazy"
                      class="w-full aspect-square object-cover"
                      alt=""
                    />
                    <span
                      class="absolute top-1 left-1 hidden group-hover:flex w-5 h-5 rounded-full bg-black/45 items-center justify-center text-white/90 cursor-pointer"
                      :title="`${t('images.locate')} · ${it.path}`"
                      @click.stop="imagesRevealPath(it.path)"
                    >
                      <el-icon :size="11"><FolderOpened /></el-icon>
                    </span>
                    <div class="px-1 py-0.5 text-[10px] text-dp-tertiary truncate">{{ it.name }}</div>
                    <div class="px-1 pb-0.5 text-[10px] text-dp-tertiary truncate" :title="it.path">{{ parentDirOf(it.path) }}</div>
                    <el-icon
                      v-if="similarSelection[g.hash]?.includes(it.id)"
                      class="absolute top-1 right-1 text-[var(--el-color-danger,#f56c6c)]"
                      :size="14"
                    >
                      <Warning />
                    </el-icon>
                  </button>
                </div>
              </div>
            </template>
            <el-empty
              v-else-if="similarLoaded && !phashRunning"
              :description="t('images.similarEmpty')"
              :image-size="72"
            />
          </div>
        </template>

        <!-- 重复检测 -->
        <template v-else>
          <div class="p-4">
            <div class="flex items-center gap-3 mb-3">
              <el-button
                type="primary"
                size="small"
                :loading="dedupRunning"
                :icon="Refresh"
                @click="startDedup"
              >
                {{ dedupRunning
                  ? t("images.dedupRunning", { done: dedupProgress.done, total: dedupProgress.total })
                  : t("images.dedupStart") }}
              </el-button>
              <el-button
                v-if="dupGroups.length"
                type="danger"
                size="small"
                :icon="Warning"
                @click="deleteSelectedDups"
              >
                {{ t("images.deleteSelected") }}
              </el-button>
              <span class="text-[11px] text-dp-tertiary">{{ t("images.dedupHint") }}</span>
            </div>

            <template v-if="dupGroups.length">
              <div
                v-for="g in dupGroups"
                :key="g.hash"
                class="mb-4 p-2.5 bg-dp-card-bg border border-dp-card-border rounded-[10px]"
              >
                <div class="text-[11px] text-dp-muted mb-2 flex items-center gap-2">
                  <span>{{ t("images.dupGroup", { n: g.items.length }) }}</span>
                  <span class="text-dp-tertiary text-[10px] font-mono truncate">{{ g.hash.slice(0, 16) }}…</span>
                </div>
                <div class="flex gap-2 flex-wrap">
                  <button
                    v-for="it in g.items"
                    :key="it.id"
                    class="relative w-[104px] rounded-lg overflow-hidden border-2 bg-dp-btn-bg group"
                    :class="dupSelection[g.hash]?.includes(it.id) ? 'border-[var(--el-color-danger,#f56c6c)]' : 'border-transparent'"
                    :title="dupSelection[g.hash]?.includes(it.id) ? t('images.markDelete') : t('images.keep')"
                    @click="toggleDupPick(g.hash, it.id)"
                  >
                    <img
                      :src="imgSrc('thumb', it.id, imgV(it))"
                      loading="lazy"
                      class="w-full aspect-square object-cover"
                      alt=""
                    />
                    <span
                      class="absolute top-1 left-1 hidden group-hover:flex w-5 h-5 rounded-full bg-black/45 items-center justify-center text-white/90 cursor-pointer"
                      :title="`${t('images.locate')} · ${it.path}`"
                      @click.stop="imagesRevealPath(it.path)"
                    >
                      <el-icon :size="11"><FolderOpened /></el-icon>
                    </span>
                    <div class="px-1 py-0.5 text-[10px] text-dp-tertiary truncate">{{ it.name }}</div>
                    <div class="px-1 pb-0.5 text-[10px] text-dp-tertiary truncate" :title="it.path">{{ parentDirOf(it.path) }}</div>
                    <el-icon
                      v-if="dupSelection[g.hash]?.includes(it.id)"
                      class="absolute top-1 right-1 text-[var(--el-color-danger,#f56c6c)]"
                      :size="14"
                    >
                      <Warning />
                    </el-icon>
                  </button>
                </div>
              </div>
            </template>
            <el-empty
              v-else-if="dupLoaded && !dedupRunning"
              :description="t('images.dedupEmpty')"
              :image-size="72"
            />
          </div>
        </template>
      </main>
    </div>

    <!-- 查看器 -->
    <div
      v-if="viewer.open && viewer.item"
      class="fixed inset-0 z-40 bg-black/85 flex"
      @wheel="onWheel"
    >
      <div
        class="flex-1 min-w-0 relative flex items-center justify-center overflow-hidden"
        @click.self="closeViewer"
      >
        <!-- 关闭 / 左右切换 -->
        <button
          class="absolute top-3 right-3 z-10 w-9 h-9 rounded-full bg-black/50 text-white/90 hover:bg-black/70 flex items-center justify-center transition-colors"
          :title="t('images.viewerClose')"
          @click="closeViewer"
        >
          <el-icon :size="18"><Close /></el-icon>
        </button>
        <button
          v-if="viewerNav.hasPrev"
          class="absolute left-3 top-1/2 -translate-y-1/2 z-10 w-10 h-10 rounded-full bg-black/50 text-white/90 hover:bg-black/70 flex items-center justify-center transition-colors"
          :title="t('images.viewerPrev')"
          @click="viewerStep(-1)"
        >
          <el-icon :size="20"><ArrowLeft /></el-icon>
        </button>
        <button
          v-if="viewerNav.hasNext"
          class="absolute right-3 top-1/2 -translate-y-1/2 z-10 w-10 h-10 rounded-full bg-black/50 text-white/90 hover:bg-black/70 flex items-center justify-center transition-colors"
          :title="t('images.viewerNext')"
          @click="viewerStep(1)"
        >
          <el-icon :size="20"><ArrowRight /></el-icon>
        </button>
        <img
          :src="imgSrc('preview', viewer.item.id, viewer.item.mtime)"
          class="max-w-full max-h-full object-contain transition-transform"
          :style="viewerStyle"
          draggable="false"
          @pointerdown.prevent="onPanStart"
          @pointermove="onPanMove"
          @pointerup="onPanEnd"
          @pointercancel="onPanEnd"
          alt=""
        />
        <!-- 底部操作栏 -->
        <div class="absolute bottom-4 left-1/2 -translate-x-1/2 flex items-center gap-1 px-2 py-1.5 rounded-xl bg-black/55 backdrop-blur text-white">
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" :title="t('images.fav')" @click="toggleFav">
            <el-icon :size="15" :class="viewer.item.is_fav ? 'text-[#f7ba2a]' : ''">
              <StarFilled v-if="viewer.item.is_fav" />
              <Star v-else />
            </el-icon>
          </button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" :title="t('images.tagEdit')" @click="viewer.infoOpen = !viewer.infoOpen">
            <el-icon :size="15"><InfoFilled /></el-icon>
          </button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-white/90 hover:bg-white/15" :title="t('images.copyImage')" @click="copyImage">
            <el-icon :size="15"><CopyDocument /></el-icon>
          </button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" :title="t('images.compress')" @click="compressItem">⤓</button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" :title="t('images.spacePreview')" @click="previewPath(viewer.item.path)">␣</button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-white/90 hover:bg-white/15" :title="t('images.locate')" @click="imagesRevealPath(viewer.item.path)">
            <el-icon :size="15"><FolderOpened /></el-icon>
          </button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-white/90 hover:bg-white/15" :title="t('images.open')" @click="imagesOpenPath(viewer.item.path)">
            <el-icon :size="15"><TopRight /></el-icon>
          </button>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[var(--el-color-danger,#f56c6c)] hover:bg-white/15" :title="t('images.delete')" @click="removeCurrent">
            <el-icon :size="15"><Close /></el-icon>
          </button>
          <span class="mx-1 w-px h-4 bg-white/25" />
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" @click="viewer.scale = Math.min(8, viewer.scale * 1.25)">+</button>
          <span class="text-[11px] w-10 text-center tabular-nums">{{ Math.round(viewer.scale * 100) }}%</span>
          <button class="w-7 h-7 inline-flex items-center justify-center rounded-lg text-[14px] leading-none text-white/90 hover:bg-white/15" @click="viewer.scale = Math.max(1, viewer.scale / 1.25); viewer.tx = 0; viewer.ty = 0">−</button>
        </div>
      </div>

      <!-- 信息 / 标签面板 -->
      <aside
        v-if="viewer.infoOpen"
        class="w-64 shrink-0 bg-dp-card-bg border-l border-dp-divider p-3 overflow-y-auto"
      >
        <div class="flex items-center gap-1.5 mb-2">
          <span class="text-xs font-medium text-dp-primary flex-1">{{ t("images.info") }}</span>
          <el-button size="small" :icon="Close" circle text @click="viewer.infoOpen = false" />
        </div>
        <div class="space-y-1.5 text-[11px] leading-[1.7]">
          <div class="text-dp-primary font-medium break-all">{{ viewer.item.name }}</div>
          <div class="flex justify-between gap-2">
            <span class="text-dp-tertiary">{{ t("images.dimensions") }}</span>
            <span class="text-dp-muted">{{ viewer.item.width }}×{{ viewer.item.height }}</span>
          </div>
          <div class="flex justify-between gap-2">
            <span class="text-dp-tertiary">{{ t("images.docSize") }}</span>
            <span class="text-dp-muted">{{ fmtBytes(viewer.item.size) }}</span>
          </div>
          <div class="flex justify-between gap-2">
            <span class="text-dp-tertiary">{{ t("images.takenAt") }}</span>
            <span class="text-dp-muted">{{ fmtDate(viewer.item.taken_at) }}</span>
          </div>
          <div v-if="viewer.item.camera" class="flex justify-between gap-2">
            <span class="text-dp-tertiary">{{ t("images.camera") }}</span>
            <span class="text-dp-muted truncate">{{ viewer.item.camera }}</span>
          </div>
          <div v-if="viewer.item.lens" class="flex justify-between gap-2">
            <span class="text-dp-tertiary">{{ t("images.lens") }}</span>
            <span class="text-dp-muted truncate">{{ viewer.item.lens }}</span>
          </div>
          <div
            v-if="viewer.item.gps_lat != null && viewer.item.gps_lon != null"
            class="flex justify-between gap-2"
          >
            <span class="text-dp-tertiary">{{ t("images.location") }}</span>
            <span class="text-dp-muted tabular-nums">
              {{ viewer.item.gps_lat.toFixed(5) }}, {{ viewer.item.gps_lon.toFixed(5) }}
            </span>
          </div>
          <div class="flex justify-between gap-2">
            <span class="text-dp-tertiary shrink-0">{{ t("images.dirOf") }}</span>
            <span
              class="text-dp-muted truncate cursor-pointer hover:text-dp-accent"
              :title="`${t('images.locate')} · ${parentDirOf(viewer.item.path)}`"
              @click="imagesRevealPath(parentDirOf(viewer.item.path))"
            >
              {{ parentDirOf(viewer.item.path) }}
            </span>
          </div>
          <div
            class="text-dp-tertiary break-all cursor-pointer hover:text-dp-muted"
            :title="t('images.locate')"
            @click="imagesRevealPath(viewer.item.path)"
          >
            {{ viewer.item.path }}
          </div>
          <div class="pt-1">
            <el-button size="small" class="w-full" :icon="Search" @click="goToItemDir">
              {{ t("images.viewDirOnly") }}
            </el-button>
          </div>
        </div>
        <div class="mt-3 pt-2 border-t border-dp-divider">
          <div class="text-[11px] font-medium text-dp-muted mb-1.5">{{ t("images.tagEdit") }}</div>
          <div class="flex flex-wrap gap-1">
            <button
              v-for="tg in tags"
              :key="tg.id"
              class="px-1.5 py-0.5 rounded-full text-[11px] border transition-colors"
              :class="viewer.tags.some((x) => x.id === tg.id)
                ? 'bg-[var(--el-color-primary-light-9,#ecf5ff)] border-dp-accent text-dp-accent'
                : 'border-dp-divider text-dp-tertiary hover:text-dp-muted'"
              @click="toggleItemTag(tg)"
            >
              <span
                class="inline-block w-2 h-2 rounded-full mr-1 align-middle"
                :style="{ background: tg.color || '#409eff' }"
              />
              <el-icon v-if="viewer.tags.some((x) => x.id === tg.id)" :size="9" class="inline align-middle">
                <Check />
              </el-icon>
              {{ tg.name }}
            </button>
            <span v-if="!tags.length" class="text-[11px] text-dp-tertiary">{{ t("images.noTags") }}</span>
          </div>
        </div>
      </aside>
    </div>

    <!-- 批量压缩结果预览：确认后才写入 compressed/ -->
    <el-dialog
      v-model="compPreview.visible"
      :title="compPreview.row?.name ?? t('images.compPreview')"
      width="min(90vw, 960px)"
    >
      <template v-if="compPreview.row" >
        <div class="min-h-[220px] max-h-[70vh] rounded-lg border border-dp-card-border bg-dp-panel-bg flex items-center justify-center p-3 overflow-auto">
          <img :src="compPreview.row.dataUrl" class="max-w-full max-h-[66vh] object-contain" alt="" />
        </div>
        <div class="mt-2 text-xs text-dp-muted">
          {{ kb(compPreview.row.srcBytes) }} → {{ kb(compPreview.row.outBytes) }} ·
          {{ compPreview.row.width }}×{{ compPreview.row.height }} · {{ compPreview.row.format }}
        </div>
        <div
          v-if="compPreview.row.outBytes > compPreview.row.srcBytes"
          class="mt-1 text-xs text-[var(--el-color-warning,#e6a23c)]"
        >
          {{ t('toolbox.tools.imgcompress.outputLarger') }}
        </div>
      </template>
      <template #footer>
        <el-button size="small" @click="compPreview.visible = false">
          {{ t('common.close') }}
        </el-button>
        <el-button
          v-if="compPreview.row?.dataUrl && !compPreview.row.saved"
          size="small"
          type="primary"
          :loading="compPreview.row.saving"
          @click="compSaveRow(compPreview.row)"
        >
          {{ t('images.compSaveOne') }}
        </el-button>
      </template>
    </el-dialog>

    <!-- 编辑标签:改名/换色 -->
    <el-dialog v-model="tagEdit.visible" :title="t('images.tagEditTitle')" width="320px">
      <div class="flex items-center gap-2">
        <span class="text-xs text-dp-muted shrink-0">{{ t("toolbox.tools.imgcompress.wmContent") }}</span>
        <el-input v-model="tagEdit.name" size="small" class="flex-1 min-w-0" @keyup.enter="saveTagEdit" />
        <el-color-picker v-model="tagEdit.color" size="small" />
      </div>
      <div class="flex items-center gap-2 mt-2">
        <span class="text-xs text-dp-muted shrink-0">{{ t("images.parentTag") }}</span>
        <el-select v-model="tagEdit.parentId" size="small" class="flex-1 min-w-0">
          <el-option :label="t('images.tagParentRoot')" :value="0" />
          <el-option
            v-for="pt in tagEditParentOptions"
            :key="pt.id"
            :label="pt.name"
            :value="pt.id"
          />
        </el-select>
      </div>
      <template #footer>
        <el-button size="small" @click="tagEdit.visible = false">
          {{ t("images.compExitSelect") }}
        </el-button>
        <el-button size="small" type="primary" @click="saveTagEdit">
          {{ t("toolbox.tools.imgcompress.compressBtn") }}
        </el-button>
      </template>
    </el-dialog>

    <!-- 批量打标签 -->
    <el-dialog
      v-model="tagDialog.visible"
      :title="t('images.tagForSelected')"
      width="360px"
      :close-on-click-modal="true"
    >
      <div class="text-[11px] text-dp-tertiary mb-2.5">
        {{ t("images.tagDialogHint", { n: selectedIds.size }) }}
      </div>
      <div class="flex flex-wrap gap-1.5 mb-3">
        <button
          v-for="tg in tags"
          :key="tg.id"
          class="px-2 py-1 rounded-full text-[11px] border border-dp-card-border hover:border-dp-accent hover:text-dp-accent transition-colors"
          @click="applyTagToSelected(tg)"
        >
          <span class="inline-block w-2 h-2 rounded-full mr-1 align-middle" :style="{ background: tg.color || '#409eff' }" />
          {{ tg.name }}
        </button>
        <span v-if="!tags.length" class="text-[11px] text-dp-tertiary">{{ t("images.noTags") }}</span>
      </div>
      <div class="flex items-center gap-2">
        <el-input
          v-model="tagDialogName"
          size="small"
          :placeholder="t('images.addTag')"
          class="flex-1 min-w-0"
          @keyup.enter="createAndApplyTag"
        />
        <el-button size="small" type="primary" @click="createAndApplyTag">
          {{ t("images.tagCreateApply") }}
        </el-button>
      </div>
    </el-dialog>

    <!-- 无边框窗口的边缘/四角缩放手柄(复用面板同款) -->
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
