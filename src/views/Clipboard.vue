<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { ArrowRight, Calendar, Delete, Link, MagicStick, Memo, Picture, Postcard, Search, Setting, Star, StarFilled, TopRight } from "@element-plus/icons-vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useClipboardStore } from "@/stores/clipboard";
import { useConfigStore } from "@/stores/config";
import { useFavoritesStore } from "@/stores/favorites";
import { useUiStore } from "@/stores/ui";
import { fuzzyMatch } from "@/lib/search";
import { inDateRange, parseQuery } from "@/lib/queryFilter";
import { FAV_CATEGORIES, buildFavoriteFromUrl } from "@/lib/stash";
import { autoPullClipboard, pullClipboard, pushClipboard } from "@/composables/useClipboardCloud";
import { copyImageToClipboard, getClipImageDir } from "@/api/clipboard";
import { scheduleOpen } from "@/api/schedule";
import { launchItem } from "@/api/launcher";
import type { ClipEntry } from "@/types";

const { t } = useI18n();
const store = useClipboardStore();
const config = useConfigStore();
const favorites = useFavoritesStore();
const ui = useUiStore();
const keyword = ref("");

const clipImageDir = ref("");
onMounted(async () => {
  try {
    clipImageDir.value = await getClipImageDir();
  } catch {
    // 获取图片目录失败时静默忽略
  }
  // 先等本地库加载完再静默自动拉取（云同步开启且已登录时才生效，5 分钟节流）
  void store
    .init()
    .then(() => autoPullClipboard())
    .catch(() => undefined);
});

function isImage(entry: ClipEntry): boolean {
  return entry.kind === "image";
}

function imageUrl(filename: string): string {
  if (!clipImageDir.value) return "";
  return convertFileSrc(`${clipImageDir.value}/${filename}`);
}

/** 置顶/取消置顶：置顶条目不参与条数与图片体积淘汰 */
async function togglePin(entry: ClipEntry) {
  try {
    await store.pin(entry.id, !entry.pinned);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/** 内容类型：普通文本 / 网址 / JSON / SQL / 图片 */
type ClipKind = "text" | "url" | "json" | "sql" | "image";
type TypeFilter = ClipKind | "all";
const type = ref<TypeFilter>("all");

/** 识别 URL 类内容。 */
function isUrl(text: string): boolean {
  return /^https?:\/\//i.test(text.trim());
}

/**
 * 识别对象/数组形式的 JSON 文本。
 * 限定 {、[ 开头且能完整解析：JSON.parse 对纯数字、布尔、引号字符串也会成功，
 * 不加限定会把普通文本误标成 JSON。
 */
function isJson(text: string): boolean {
  const s = text.trim();
  if (!s.startsWith("{") && !s.startsWith("[")) {
    return false;
  }
  try {
    void JSON.parse(s);
    return true;
  } catch {
    return false;
  }
}

const SQL_RE = /^(SELECT|INSERT|UPDATE|DELETE|CREATE|ALTER|DROP|TRUNCATE|WITH|GRANT|REVOKE|MERGE|BEGIN|COMMIT|ROLLBACK|EXPLAIN|PRAGMA|SET)\b/i;

/** 识别 SQL 脚本：跳过行注释后检查首个非空行是否以 SQL 关键字开头。 */
function isSql(text: string): boolean {
  for (const line of text.split("\n")) {
    const s = line.trim();
    if (!s || s.startsWith("--")) {
      continue;
    }
    return SQL_RE.test(s);
  }
  return false;
}

/** 类型分类（过滤与标签共用同一判定）。 */
function classify(text: string): ClipKind {
  if (isUrl(text)) {
    return "url";
  }
  if (isJson(text)) {
    return "json";
  }
  if (isSql(text)) {
    return "sql";
  }
  return "text";
}

/** 条目级分类：图片条目直接返回 image，文本条目按内容判定。 */
function classifyEntry(entry: ClipEntry): ClipKind {
  if (entry.kind === "image") {
    return "image";
  }
  return classify(entry.text);
}

const typeOptions = computed(() => [
  { value: "all" as TypeFilter, label: t("clipboard.typeAll") },
  { value: "text" as TypeFilter, label: t("clipboard.typeText") },
  { value: "url" as TypeFilter, label: t("clipboard.typeUrl") },
  { value: "json" as TypeFilter, label: t("clipboard.typeJson") },
  { value: "sql" as TypeFilter, label: t("clipboard.typeSql") },
  { value: "image" as TypeFilter, label: t("clipboard.typeImage") },
]);

/** 关键字解析（Arke 风格语法：type:/ext:/dm: 过滤词 + 自由词混合）。 */
const parsedQuery = computed(() => parseQuery(keyword.value));

/** 图片条目的扩展名（text 存文件名）；文本条目无扩展名语义返回空串。 */
function extOfEntry(entry: ClipEntry): string {
  if (!isImage(entry)) {
    return "";
  }
  const dot = entry.text.lastIndexOf(".");
  return dot >= 0 ? entry.text.slice(dot + 1).toLowerCase() : "";
}

/** 下拉类型 + 语法 type:/ext:/dm: 过滤 + 自由词模糊匹配（逐词 AND）。 */
const filtered = computed(() => {
  const q = parsedQuery.value;
  const tp = type.value;
  return store.entries.filter((e) => {
    const kind = classifyEntry(e);
    if (tp !== "all" && kind !== tp) {
      return false;
    }
    if (q.types.length && !q.types.includes(kind)) {
      return false;
    }
    if (q.exts.length && !q.exts.includes(extOfEntry(e))) {
      return false;
    }
    if (!inDateRange(e.updated_at, q.date)) {
      return false;
    }
    for (const term of q.terms) {
      if (!fuzzyMatch(e.text, term)) {
        return false;
      }
    }
    return true;
  });
});

/* ---------- 剪贴板感知推荐：按最新条目内容类型推荐工具 ---------- */

interface Suggestion {
  tool: string;
  kind: "text" | "image";
  data: string;
  label: string;
  icon: typeof MagicStick;
}

/** 最新一条剪贴板内容能干什么的推荐（图片→识码/压缩、网址→生成二维码、JSON→格式化）。 */
const suggestions = computed<Suggestion[]>(() => {
  const latest = store.entries[0];
  if (!latest) {
    return [];
  }
  if (isImage(latest)) {
    return [
      { tool: "qr", kind: "image", data: latest.text, label: t("clipboard.suggestQrParse"), icon: Postcard },
      { tool: "imgcompress", kind: "image", data: latest.text, label: t("clipboard.suggestCompress"), icon: Picture },
    ];
  }
  const text = latest.text.trim();
  if (isUrl(text)) {
    return [{ tool: "qr", kind: "text", data: text, label: t("clipboard.suggestQrGen"), icon: Postcard }];
  }
  if (isJson(text) || isSql(text)) {
    return [{ tool: "formatter", kind: "text", data: latest.text, label: t("clipboard.suggestFormat"), icon: MagicStick }];
  }
  return [];
});

/** 点击推荐：带种子打开工具箱对应工具（工具组件消费 seed 预填内容）。 */
function onSuggest(s: Suggestion) {
  ui.openToolWithSeed({ tool: s.tool, kind: s.kind, data: s.data });
}

interface DayGroup {
  /** 本地时区的 y-m-d 分组键 */
  key: string;
  label: string;
  entries: ClipEntry[];
}

function dayKey(d: Date): string {
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

/** 按天分组（entries 已按时间倒序，桶自然按天从新到旧排列）。 */
const groups = computed<DayGroup[]>(() => {
  const result: DayGroup[] = [];
  // 置顶条目单独成组，置于最上方，不参与按天分组
  const pinned = filtered.value.filter((e) => e.pinned);
  if (pinned.length) {
    result.push({ key: "__pinned__", label: t("clipboard.pinnedGroup"), entries: pinned });
  }
  const buckets = new Map<string, { date: Date; entries: ClipEntry[] }>();
  for (const e of filtered.value) {
    if (e.pinned) {
      continue;
    }
    const date = new Date(e.updated_at);
    const key = dayKey(date);
    const bucket = buckets.get(key);
    if (bucket) {
      bucket.entries.push(e);
    } else {
      buckets.set(key, { date, entries: [e] });
    }
  }
  const today = new Date();
  const todayKey = dayKey(today);
  const yestKey = dayKey(new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1));
  for (const [key, bucket] of buckets) {
    let label: string;
    if (key === todayKey) {
      label = t("clipboard.today");
    } else if (key === yestKey) {
      label = t("clipboard.yesterday");
    } else if (bucket.date.getFullYear() === today.getFullYear()) {
      label = t("clipboard.dateFormat", { m: bucket.date.getMonth() + 1, d: bucket.date.getDate() });
    } else {
      label = t("clipboard.dateFormatYear", {
        y: bucket.date.getFullYear(),
        m: bucket.date.getMonth() + 1,
        d: bucket.date.getDate(),
      });
    }
    result.push({ key, label, entries: bucket.entries });
  }
  return result;
});

/** 手动展开过的天 / 手动折叠过的天（互相排斥，同时在场以先命中者为准）。 */
const openDays = ref<Set<string>>(new Set());
const closedDays = ref<Set<string>>(new Set());

/** 默认：最新的一天展开，其余折叠；用户手动操作过的天以手动状态为准。 */
function isDayCollapsed(key: string, index: number): boolean {
  if (openDays.value.has(key)) {
    return false;
  }
  if (closedDays.value.has(key)) {
    return true;
  }
  return index !== 0;
}

function toggleDay(key: string, index: number) {
  const open = new Set(openDays.value);
  const closed = new Set(closedDays.value);
  if (isDayCollapsed(key, index)) {
    open.add(key);
    closed.delete(key);
  } else {
    closed.add(key);
    open.delete(key);
  }
  openDays.value = open;
  closedDays.value = closed;
}

function timeText(ts: number): string {
  const diff = Date.now() - ts;
  const min = Math.floor(diff / 60000);
  if (min < 1) {
    return t("clipboard.justNow");
  }
  if (min < 60) {
    return t("clipboard.minutesAgo", { n: min });
  }
  const hour = Math.floor(min / 60);
  if (hour < 24) {
    return t("clipboard.hoursAgo", { n: hour });
  }
  return t("clipboard.daysAgo", { n: Math.floor(hour / 24) });
}

async function onCopy(text: string) {
  try {
    await store.copy(text);
    notifyCopied();
  } catch (e) {
    ElMessage.error(t("clipboard.copyFail", { err: String(e) }));
  }
}

/** 复制成功的提示关闭后再收起面板；只认最近一次复制，且期间切走标签则不收起。 */
let copySeq = 0;
function notifyCopied() {
  const seq = ++copySeq;
  ElMessage.success({
    message: t("clipboard.copied"),
    onClose: () => {
      if (seq === copySeq && ui.activeView === "clipboard") {
        ui.collapse();
      }
    },
  });
}

async function onCopyEntry(entry: ClipEntry) {
  if (entry.kind === "image") {
    try {
      await copyImageToClipboard(entry.text);
      notifyCopied();
    } catch (e) {
      ElMessage.error(t("clipboard.copyFail", { err: String(e) }));
    }
  } else {
    await onCopy(entry.text);
  }
}

/** 一键收藏剪贴板里的网址（托管平台自动识别为仓库类型）。 */
async function onCollect(text: string) {
  try {
    const added = await favorites.addFromUrl(buildFavoriteFromUrl(text.trim()));
    if (added) {
      ElMessage.success(t("clipboard.collected"));
    } else {
      ElMessage.info(t("clipboard.alreadyCollected"));
    }
  } catch (e) {
    ElMessage.error(t("clipboard.collectFail", { err: String(e) }));
  }
}

/** 系统浏览器打开剪贴板里的网址。 */
async function onOpenUrl(text: string) {
  try {
    await launchItem({
      id: "clip-link",
      name: text,
      icon: "",
      item_type: "url",
      value: text,
      color: "",
    });
  } catch (e) {
    ElMessage.error(t("clipboard.openFail", { err: String(e) }));
  }
}

/** 将剪贴板文本转为便签收藏。 */
async function onAddNote(text: string) {
  try {
    const now = new Date().toISOString();
    await favorites.upsert({
      url: `stash://note/n-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
      name: text.slice(0, 24) || t("stash.typeNote"),
      description: "",
      fav_type: "note",
      payload: JSON.stringify({ content: text, color: "#fef3c7" }),
      languages: [],
      stars: 0,
      forks: 0,
      tags: [],
      category: FAV_CATEGORIES.indexOf("其他"),
      category_name: "其他",
      create_time: now,
      update_time: now,
    });
    ElMessage.success(t("common.saved"));
  } catch (e) {
    ElMessage.error(t("stash.saveFail", { err: String(e) }));
  }
}

/** 条件清空的范围（菜单 command）。 */
type ClearScope = TypeFilter | "filtered" | "older";

/** 清空范围 → 菜单文案 / 标题的 i18n 键。 */
const clearLabelKeys = {
  filtered: "clipboard.clearFiltered",
  url: "clipboard.clearUrl",
  json: "clipboard.clearJson",
  sql: "clipboard.clearSql",
  image: "clipboard.clearImage",
  text: "clipboard.clearText",
  older: "clipboard.clearOlder",
  all: "clipboard.clearAll",
} as const;

async function onClear(scope: ClearScope) {
  const cutoff = Date.now() - 7 * 24 * 60 * 60 * 1000;
  const list = scope === "filtered" ? filtered.value : store.entries;
  const ids: string[] = [];
  for (const e of list) {
    if (scope === "older") {
      if (e.updated_at < cutoff) {
        ids.push(e.id);
      }
    } else if (scope === "all" || scope === "filtered") {
      ids.push(e.id);
    } else if (classifyEntry(e) === scope) {
      ids.push(e.id);
    }
  }
  if (ids.length === 0) {
    ElMessage.info(t("clipboard.nothingToClear"));
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("clipboard.clearConfirmText", { n: ids.length }),
      t(clearLabelKeys[scope]),
      { confirmButtonText: t("clipboard.clear"), cancelButtonText: t("common.cancel"), type: "warning" }
    );
  } catch {
    return;
  }
  await store.removeMany(ids);
  ElMessage.success(t("clipboard.cleared"));
}

// ---------- 云同步 ----------

type SyncCommand = "push" | "pull" | "syncSettings";

const syncVisible = ref(false);
const pushing = ref(false);
const pulling = ref(false);

const syncModel = computed({
  get: () => config.settings.clipboard_sync === true,
  set: (enabled: boolean) => void onToggleSync(enabled),
});

function onSyncCommand(cmd: SyncCommand) {
  if (cmd === "push") {
    void onPush();
  } else if (cmd === "pull") {
    void onPull();
  } else {
    syncVisible.value = true;
  }
}

function checkToken(): boolean {
  if (!config.settings.auth_token) {
    ElMessage.warning(t("clipboard.loginFirst"));
    return false;
  }
  return true;
}

async function onToggleSync(enabled: boolean) {
  if (enabled && !checkToken()) {
    return;
  }
  await config.setClipboardSync(enabled);
  ElMessage.success(enabled ? t("clipboard.syncOn") : t("clipboard.syncOff"));
}

async function onPush() {
  if (!checkToken()) {
    return;
  }
  if (store.entries.filter((e) => e.kind !== "image").length === 0) {
    ElMessage.info(t("clipboard.pushNoData"));
    return;
  }
  pushing.value = true;
  try {
    const n = await pushClipboard();
    ElMessage.success(t("clipboard.pushOk", { n }));
  } catch (e) {
    ElMessage.error(t("clipboard.syncFail", { err: String(e) }));
  } finally {
    pushing.value = false;
  }
}

async function onPull() {
  if (!checkToken()) {
    return;
  }
  pulling.value = true;
  try {
    const { merged, deleted } = await pullClipboard();
    if (merged + deleted === 0) {
      ElMessage.info(t("clipboard.pullNothing"));
    } else {
      ElMessage.success(t("clipboard.pullOk", { merged, deleted }));
    }
  } catch (e) {
    ElMessage.error(t("clipboard.syncFail", { err: String(e) }));
  } finally {
    pulling.value = false;
  }
}

const lastSyncText = computed(() => {
  const raw = config.settings.clipboard_last_sync;
  if (!raw) {
    return t("clipboard.neverSync");
  }
  const d = new Date(raw.replace(" ", "T"));
  if (Number.isNaN(d.getTime())) {
    return t("clipboard.neverSync");
  }
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return d.getFullYear() === now.getFullYear() ? hm : `${d.getFullYear()}-${hm}`;
});

async function openSchedule() {
  try {
    await scheduleOpen();
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  }
}
</script>

<template>
  <div class="view-root [&_.view-toolbar]:gap-1.5">
    <div class="view-toolbar">
      <el-input v-model="keyword" size="small" clearable :placeholder="t('clipboard.searchPh')" :prefix-icon="Search" />
      <el-dropdown trigger="click" @command="(c: SyncCommand) => onSyncCommand(c)">
        <el-button size="small" text class="!p-0 shrink-0" :icon="Setting" />
        <template #dropdown>
          <el-dropdown-menu class="!text-[12px]">
            <el-dropdown-item command="push">{{ t("clipboard.push") }}</el-dropdown-item>
            <el-dropdown-item command="pull">{{ t("clipboard.pull") }}</el-dropdown-item>
            <el-dropdown-item command="syncSettings" divided>{{ t("clipboard.syncSettings") }}</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
      <el-dropdown trigger="click" @command="(s: ClearScope) => onClear(s)">
        <el-button size="small" text type="danger">{{ t("clipboard.clear") }}</el-button>
        <template #dropdown>
          <el-dropdown-menu class="!text-[12px]">
            <el-dropdown-item command="filtered">{{ t("clipboard.clearFiltered") }}</el-dropdown-item>
            <el-dropdown-item command="url" divided>{{ t("clipboard.clearUrl") }}</el-dropdown-item>
            <el-dropdown-item command="json">{{ t("clipboard.clearJson") }}</el-dropdown-item>
            <el-dropdown-item command="sql">{{ t("clipboard.clearSql") }}</el-dropdown-item>
            <el-dropdown-item command="image">{{ t("clipboard.clearImage") }}</el-dropdown-item>
            <el-dropdown-item command="text">{{ t("clipboard.clearText") }}</el-dropdown-item>
            <el-dropdown-item command="older" divided>{{ t("clipboard.clearOlder") }}</el-dropdown-item>
            <el-dropdown-item command="all" divided class="!text-[#f56c6c]">{{ t("clipboard.clearAll") }}</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
      <el-button size="small" text :icon="Calendar" :title="t('dashboard.openSchedule')" @click="openSchedule" />
    </div>
    <!-- 类型过滤：全部 / 文本 / 网址 / JSON -->
    <div class="flex items-center gap-1 px-0.5 mb-1 shrink-0">
      <button
        v-for="opt in typeOptions"
        :key="opt.value"
        class="focus-ring cursor-pointer rounded-full border px-2 py-[3px] text-[11px] leading-none transition-dp active:scale-[0.96]"
        :class="type === opt.value
          ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
          : 'border-dp-divider bg-transparent text-dp-secondary hover:border-dp-card-hover-border hover:bg-dp-hover-bg hover:text-dp-primary'"
        :aria-pressed="type === opt.value"
        @click="type = opt.value"
      >
        {{ opt.label }}
      </button>
      <span class="ml-auto text-[11px] text-dp-tertiary">{{ t("clipboard.count", { n: filtered.length }) }}</span>
    </div>
    <!-- 剪贴板感知推荐：按最新条目内容推荐可执行工具（ZTools 式上下文推荐） -->
    <div
      v-if="suggestions.length > 0"
      class="flex items-center gap-1.5 mb-1.5 px-2 py-1.5 rounded-[10px] clip-item-bg border border-dp-card-border shrink-0"
    >
      <span class="text-[11px] text-dp-tertiary shrink-0">{{ t("clipboard.suggestTitle") }}</span>
      <button
        v-for="s in suggestions"
        :key="s.tool + s.kind"
        class="inline-flex cursor-pointer items-center gap-1 rounded-full bg-dp-tag-soft px-2 py-[3px] text-[11px] leading-none text-[var(--dp-accent-text)] transition-dp hover:bg-dp-hover-bg active:scale-[0.96]"
        @click="onSuggest(s)"
      >
        <el-icon :size="11"><component :is="s.icon" /></el-icon>
        {{ s.label }}
      </button>
    </div>
    <el-scrollbar class="view-scroll">
      <el-empty
        v-if="filtered.length === 0"
        :description="store.entries.length > 0 ? t('clipboard.noMatch') : t('clipboard.empty')"
        :image-size="60"
      />
      <div v-for="(g, gi) in groups" :key="g.key">
        <!-- 日期分组头：点击折叠/展开 -->
        <div
          class="flex items-center gap-1 px-1 py-1 mb-1 text-[11px] text-dp-tertiary cursor-pointer select-none rounded-md transition-colors duration-150 ease-[ease] hover:text-dp-secondary hover:bg-dp-hover-bg"
          @click="toggleDay(g.key, gi)"
        >
          <el-icon
            :size="10"
            class="transition-transform duration-150 ease-[ease]"
            :class="isDayCollapsed(g.key, gi) ? '' : 'rotate-90'"
          >
            <ArrowRight />
          </el-icon>
          <span class="font-medium">{{ g.label }}</span>
          <span class="px-1.5 py-[1px] rounded-full text-[10px] leading-none bg-dp-tag-soft text-dp-tertiary">
            {{ g.entries.length }}
          </span>
        </div>
        <div v-show="!isDayCollapsed(g.key, gi)">
          <div
            v-for="entry in g.entries"
            :key="entry.id"
            class="clip-item relative clip-item-bg border border-dp-card-border rounded-[10px] pt-2 pr-2.5 pb-1.5 pl-3 mb-1.5 cursor-pointer overflow-hidden transition-[border-color,box-shadow] duration-150 ease-[ease] hover:border-dp-card-hover-border hover:shadow-dp-card-hover before:content-[''] before:absolute before:left-0 before:top-0 before:bottom-0 before:w-[3px] before:bg-dp-accent before:opacity-0 before:transition-opacity before:duration-150 before:ease-[ease] hover:before:opacity-100"
            :title="t('clipboard.copyTip')"
            @click="onCopyEntry(entry)"
          >
            <div v-if="isImage(entry)" class="flex items-center gap-[5px]">
              <img
                :src="imageUrl(entry.text)"
                class="w-full max-h-[120px] object-contain rounded-md select-none [-webkit-user-drag:none]"
                loading="lazy"
                draggable="false"
                alt=""
              />
            </div>
            <div v-else class="flex items-start gap-[5px] text-[13px] text-dp-secondary leading-[1.5]">
              <el-icon v-if="isUrl(entry.text)" class="shrink-0 mt-0.5 text-dp-accent"><Link /></el-icon>
              <span
                class="whitespace-pre-wrap break-all line-clamp-2"
                :class="isUrl(entry.text) ? 'text-dp-accent' : ''"
              >{{ entry.text }}</span>
            </div>
            <div class="flex items-center justify-between mt-[5px] text-[12px] text-dp-tertiary">
              <span class="inline-flex items-center gap-[5px] min-w-0">
                <span v-if="isImage(entry)" class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] text-dp-accent bg-dp-tag-soft">IMG</span>
                <span v-else-if="isUrl(entry.text)" class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] text-dp-accent bg-dp-tag-soft">URL</span>
                <span v-else-if="isJson(entry.text)" class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] text-dp-accent bg-dp-tag-soft" :title="t('clipboard.jsonTag')">JSON</span>
                <span v-else-if="isSql(entry.text)" class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] text-dp-accent bg-dp-tag-soft" :title="t('clipboard.sqlTag')">SQL</span>
                <span v-else-if="entry.text.length > 80" class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] text-dp-accent bg-dp-tag-soft">TEXT</span>
                {{ timeText(entry.updated_at) }}
                <span
                  v-if="entry.copy_count > 1"
                  class="shrink-0 text-[10px] leading-none py-0.5 px-[5px] rounded-[4px] bg-dp-btn-bg text-dp-tertiary"
                  :title="t('clipboard.copyCountTip', { n: entry.copy_count })"
                >×{{ entry.copy_count }}</span>
              </span>
              <span class="inline-flex items-center gap-[2px] shrink-0">
                <span
                  v-if="!isImage(entry) && isUrl(entry.text)"
                  class="inline-flex items-center p-[3px] rounded-[5px] opacity-0 transition-opacity duration-150 ease-[ease] [.clip-item:hover_&]:opacity-100 hover:text-dp-accent hover:bg-dp-tag-soft"
                  :title="t('clipboard.openLink')"
                  @click.stop="onOpenUrl(entry.text)"
                >
                  <el-icon :size="12"><TopRight /></el-icon>
                </span>
                <span
                  v-if="!isImage(entry) && !isUrl(entry.text)"
                  class="inline-flex items-center p-[3px] rounded-[5px] opacity-0 transition-opacity duration-150 ease-[ease] [.clip-item:hover_&]:opacity-100 hover:text-dp-accent hover:bg-dp-tag-soft"
                  :title="t('clipboard.toNote')"
                  @click.stop="onAddNote(entry.text)"
                >
                  <el-icon :size="12"><Memo /></el-icon>
                </span>
                <span
                  v-if="!isImage(entry) && isUrl(entry.text)"
                  class="inline-flex items-center p-[3px] rounded-[5px] opacity-0 transition-opacity duration-150 ease-[ease] [.clip-item:hover_&]:opacity-100 hover:text-dp-accent hover:bg-dp-tag-soft"
                  :title="t('clipboard.collect')"
                  @click.stop="onCollect(entry.text)"
                >
                  <el-icon :size="12"><Star /></el-icon>
                </span>
                <span
                  class="inline-flex items-center p-[3px] rounded-[5px] transition-opacity duration-150 ease-[ease] hover:text-[#f7ba2a] hover:bg-dp-tag-soft"
                  :class="entry.pinned ? 'opacity-100 text-[#f7ba2a]' : 'opacity-0 [.clip-item:hover_&]:opacity-100'"
                  :title="entry.pinned ? t('clipboard.unpin') : t('clipboard.pin')"
                  @click.stop="togglePin(entry)"
                >
                  <el-icon :size="12">
                    <StarFilled v-if="entry.pinned" />
                    <Star v-else />
                  </el-icon>
                </span>
                <span
                  class="inline-flex items-center p-[3px] rounded-[5px] opacity-0 transition-opacity duration-150 ease-[ease] [.clip-item:hover_&]:opacity-100 hover:text-[#f56c6c] hover:bg-dp-danger-soft"
                  :title="t('common.delete')"
                  @click.stop="store.remove(entry.id)"
                >
                  <el-icon :size="12"><Delete /></el-icon>
                </span>
              </span>
            </div>
          </div>
        </div>
      </div>
    </el-scrollbar>

    <!-- 剪贴板同步设置（云同步开关 / 推送 / 拉取） -->
    <el-dialog v-model="syncVisible" :title="t('clipboard.syncSettings')" width="352" :teleported="false" class="dp-dialog">
      <el-scrollbar class="dp-scroll pr-1">
        <div class="dp-dlg-text flex flex-col gap-3">
          <div class="flex items-center justify-between">
            <span>{{ t("clipboard.cloudSync") }}</span>
            <el-switch v-model="syncModel" size="small" />
          </div>
          <div class="text-[11px] leading-[1.6]">
            <template v-if="config.settings.auth_token">
              <span class="text-dp-tertiary">{{ t("clipboard.account", { user: config.settings.auth_user || "?" }) }}</span>
            </template>
            <template v-else>
              <span class="text-dp-tertiary">{{ t("clipboard.notLogged") }}</span>
            </template>
          </div>
          <div class="grid grid-cols-1 gap-2">
            <el-button size="small" :loading="pushing" @click="onPush">{{ t("clipboard.push") }}</el-button>
            <el-button size="small" :loading="pulling" @click="onPull">{{ t("clipboard.pull") }}</el-button>
          </div>
          <div class="text-[11px] text-dp-tertiary leading-[1.6]">
            <div>{{ t("clipboard.localStats", { n: store.entries.length }) }}</div>
            <div>{{ t("clipboard.lastSync", { time: lastSyncText }) }}</div>
          </div>
        </div>
      </el-scrollbar>
    </el-dialog>
  </div>
</template>
