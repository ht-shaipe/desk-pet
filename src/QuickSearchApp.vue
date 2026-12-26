<script setup lang="ts">
/**
 * 全局快捷搜索窗（Spotlight / uTools 式）：
 * 聚合启动项、系统应用、收藏、剪贴板历史、工具箱工具，拼音/首字母/子序列模糊匹配；
 * 另接入文档管理与图库的 SQLite 索引（防抖异步查询，图片行直接展示缩略图），
 * 以及全部日程（标题 / 备注 / 标签模糊匹配，回车打开日程窗口并定位到该日）。
 * ↑↓ 选择、Enter 执行、Esc / 失焦隐藏。窗口由 Rust 侧 quicksearch_toggle 创建定位。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { emitTo, listen } from "@tauri-apps/api/event";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { Search } from "@element-plus/icons-vue";
import { useLauncherStore } from "@/stores/launcher";
import { useFavoritesStore } from "@/stores/favorites";
import { useClipboardStore } from "@/stores/clipboard";
import { getSettings } from "@/api/settings";
import { launchItem, listApps } from "@/api/launcher";
import { copyImageToClipboard, copyToClipboard } from "@/api/clipboard";
import { docsQuery } from "@/api/docs";
import { embedSearch } from "@/api/embed";
import { imagesOpenPath, imagesQuery, imgSrc } from "@/api/images";
import { listAllScheduleSubtasks, listSchedules, scheduleOpen } from "@/api/schedule";
import { TOOLBOX_TOOLS } from "@/components/toolbox/registry";
import { setAppLocale } from "@/i18n";
import { applyAccentColor, applyTheme, normalizeTheme } from "@/lib/theme";
import { matchScore } from "@/lib/search";
import { dayKeyOfTs, fmtClock } from "@/lib/schedule";
import { parseInlineAnswer } from "@/lib/inlineAnswer";
import type { InlineAnswer, InlineAnswerKind } from "@/lib/inlineAnswer";
import type {
  AppEntry,
  ClipEntry,
  DocItemInfo,
  Favorite,
  ImageItemInfo,
  LauncherItem,
  ScheduleEntry,
  ScheduleSubtask,
  SemanticHit,
} from "@/types";

const { t } = useI18n();
const win = getCurrentWindow();
const launcher = useLauncherStore();
const favorites = useFavoritesStore();
const clipboard = useClipboardStore();

const query = ref("");
const inputRef = ref<HTMLInputElement | null>(null);
const listRef = ref<HTMLDivElement | null>(null);
const selectedIndex = ref(0);

/* ---------- 系统应用缓存（首次呼出后台加载） ---------- */

const apps = ref<AppEntry[]>([]);
let appsLoading = false;

async function ensureApps() {
  if (appsLoading || apps.value.length > 0) {
    return;
  }
  appsLoading = true;
  try {
    apps.value = await listApps();
  } catch {
    // 应用枚举失败仅影响该来源
  } finally {
    appsLoading = false;
  }
}

/* ---------- 已索引文档 / 图库图片 / 日程（防抖异步查询） ---------- */

const docResults = ref<DocItemInfo[]>([]);
const imageResults = ref<ImageItemInfo[]>([]);
const scheduleResults = ref<ScheduleEntry[]>([]);
const subtaskResults = ref<ScheduleSubtask[]>([]);
const semanticResults = ref<SemanticHit[]>([]);
let indexSearchToken = 0;
let indexSearchTimer: number | undefined;

/** 语义检索独立异步并入（本地模型/在线 API 耗时不定，不阻塞 LIKE 查询）；
 *  未启用语义搜索时后端直接报错，静默清空即可。 */
async function runSemanticSearch(token: number, q: string) {
  try {
    const hits = await embedSearch(q);
    if (token === indexSearchToken) {
      semanticResults.value = hits;
    }
  } catch {
    if (token === indexSearchToken) {
      semanticResults.value = [];
    }
  }
}

/** 输入变化后防抖查询文档管理、图库索引（后端 name LIKE 模糊）与全部日程，
 *  结果并入 rows。token 递增丢弃过期响应；单个来源失败只清空自身。 */
function scheduleIndexSearch(q: string) {
  window.clearTimeout(indexSearchTimer);
  const token = ++indexSearchToken;
  if (!q) {
    docResults.value = [];
    imageResults.value = [];
    scheduleResults.value = [];
    subtaskResults.value = [];
    semanticResults.value = [];
    return;
  }
  indexSearchTimer = window.setTimeout(async () => {
    void runSemanticSearch(token, q);
    const [docRes, imageRes, scheduleRes, subtaskRes] = await Promise.allSettled([
      docsQuery({ search: q, limit: 6 }),
      imagesQuery({ search: q, limit: 6 }),
      listSchedules(),
      listAllScheduleSubtasks(),
    ]);
    if (token !== indexSearchToken) {
      return;
    }
    docResults.value = docRes.status === "fulfilled" ? docRes.value.items : [];
    imageResults.value = imageRes.status === "fulfilled" ? imageRes.value.items : [];
    scheduleResults.value = scheduleRes.status === "fulfilled" ? scheduleRes.value : [];
    subtaskResults.value = subtaskRes.status === "fulfilled" ? subtaskRes.value : [];
  }, 180);
}

watch(query, () => {
  scheduleIndexSearch(query.value.trim());
});

/* ---------- 结果行模型 ---------- */

type ResultKind =
  | "answer"
  | "launcher"
  | "app"
  | "tool"
  | "favorite"
  | "clipboard"
  | "doc"
  | "image"
  | "schedule";

interface ResultRow {
  key: string;
  kind: ResultKind;
  title: string;
  subtitle: string;
  /** 文字图标（应用/启动项取首字符） */
  badge: string;
  color: string;
  /** 综合得分（score 主导，boost 按来源/频率微调） */
  rank: number;
  /** 图片缩略图地址（img:// 协议，存在时替代文字图标） */
  thumb?: string;
  /* 执行载荷 */
  launcherItem?: LauncherItem;
  appValue?: string;
  toolId?: string;
  /** 语义命中分 */
  favorite?: Favorite;
  clip?: ClipEntry;
  /** 文档/图片条目的磁盘路径（回车用系统默认应用打开） */
  filePath?: string;
  /** 日程条目（回车打开日程窗口并定位到开始日期） */
  schedule?: ScheduleEntry;
  /** 内联答案（回车复制 value） */
  answer?: InlineAnswer;
}

/** 答案徽标与配色（颜色答案 badge 留空、color 用解析出的色值渲染色块） */
const ANSWER_STYLE: Record<InlineAnswerKind, { badge: string; color: string }> = {
  calc: { badge: "=", color: "#7265e6" },
  convert: { badge: "≈", color: "#13c2c2" },
  timestamp: { badge: "T", color: "#597ef7" },
  color: { badge: "", color: "#595959" },
};

/** 内联答案行：rank 置顶，回车复制 value（Spotlight 式即时答案）。 */
function answerRow(a: InlineAnswer): ResultRow {
  const style = ANSWER_STYLE[a.kind];
  return {
    key: "answer",
    kind: "answer",
    title: a.value,
    subtitle: a.detail,
    badge: style.badge,
    color: a.kind === "color" && a.swatch ? a.swatch : style.color,
    rank: 1e9,
    answer: a,
  };
}

const KIND_LABELS: Record<ResultKind, (row: ResultRow) => string> = {
  answer: (row) => {
    const keys: Record<InlineAnswerKind, string> = {
      calc: "quicksearch.answerCalc",
      convert: "quicksearch.answerConvert",
      timestamp: "quicksearch.answerTimestamp",
      color: "quicksearch.answerColor",
    };
    return row.answer ? t(keys[row.answer.kind]) : t("quicksearch.kindAnswer");
  },
  launcher: (_row) => t("quicksearch.kindLauncher"),
  app: (_row) => t("quicksearch.kindApp"),
  tool: (_row) => t("quicksearch.kindTool"),
  favorite: (_row) => t("quicksearch.kindFavorite"),
  clipboard: (_row) => t("quicksearch.kindClipboard"),
  doc: (_row) => t("quicksearch.kindDoc"),
  image: (_row) => t("quicksearch.kindImage"),
  schedule: (_row) => t("quicksearch.kindSchedule"),
};

/** 空查询默认列表：置顶/最近启动项 + 剪贴板最新 + 常用工具。 */
/* ---------- 最近打开（空查询时展示，最多 10 条） ---------- */
const RECENT_KEY = "quicksearch.recent";

interface RecentItem {
  kind: "file" | "url" | "app" | "tool" | "clip";
  title: string;
  subtitle: string;
  value: string;
  image?: boolean;
}

function loadRecent(): RecentItem[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const arr = raw ? (JSON.parse(raw) as unknown) : [];
    if (!Array.isArray(arr)) {
      return [];
    }
    return arr
      .filter((x): x is RecentItem => {
        const r = x as Partial<RecentItem>;
        return (
          !!r &&
          typeof r.kind === "string" &&
          typeof r.title === "string" &&
          typeof r.value === "string"
        );
      })
      .slice(0, 10);
  } catch {
    return [];
  }
}

/** 记录一次打开（按 kind+value 去重，最近在前）。 */
function remember(row: ResultRow) {
  let r: RecentItem | null = null;
  if ((row.kind === "doc" || row.kind === "image") && row.filePath) {
    r = { kind: "file", title: row.title, subtitle: row.subtitle, value: row.filePath };
  } else if (row.kind === "launcher" && row.launcherItem) {
    const it = row.launcherItem;
    if (it.item_type === "url") {
      r = { kind: "url", title: row.title, subtitle: row.subtitle, value: it.value };
    } else if (it.item_type === "app") {
      r = { kind: "app", title: row.title, subtitle: row.subtitle, value: it.value };
    }
  } else if (row.kind === "app" && row.appValue) {
    r = { kind: "app", title: row.title, subtitle: row.subtitle, value: row.appValue };
  } else if (row.kind === "favorite" && row.favorite && /^https?:\/\//i.test(row.favorite.url)) {
    r = { kind: "url", title: row.title, subtitle: row.subtitle, value: row.favorite.url };
  } else if (row.kind === "tool" && row.toolId) {
    r = { kind: "tool", title: row.title, subtitle: row.subtitle, value: row.toolId };
  } else if (row.kind === "clipboard" && row.clip) {
    r = {
      kind: "clip",
      title: row.title,
      subtitle: row.subtitle,
      value: row.clip.text,
      image: row.clip.kind === "image",
    };
  }
  if (!r) {
    return;
  }
  const item = r;
  const next = [
    item,
    ...loadRecent().filter((x) => !(x.kind === item.kind && x.value === item.value)),
  ].slice(0, 10);
  localStorage.setItem(RECENT_KEY, JSON.stringify(next));
}

function recentRow(r: RecentItem, i: number): ResultRow {
  const base: ResultRow = {
    key: `recent:${r.kind}:${r.value}`,
    kind: "doc",
    title: r.title,
    subtitle: r.subtitle,
    badge: r.title.slice(0, 1).toUpperCase() || "•",
    color: "#409eff",
    rank: 100_000 - i,
  };
  if (r.kind === "url") {
    return {
      ...base,
      kind: "launcher",
      launcherItem: {
        id: "recent-url",
        name: r.title,
        icon: "",
        item_type: "url",
        value: r.value,
        color: "",
      },
    };
  }
  if (r.kind === "app") {
    return { ...base, kind: "app", appValue: r.value };
  }
  if (r.kind === "tool") {
    return { ...base, kind: "tool", toolId: r.value };
  }
  if (r.kind === "clip") {
    return {
      ...base,
      kind: "clipboard",
      clip: {
        id: `recent-${i}`,
        text: r.value,
        kind: r.image ? "image" : "text",
        updated_at: 0,
        copy_count: 1,
        pinned: false,
      },
    };
  }
  return { ...base, kind: "doc", filePath: r.value };
}

function defaultRows(): ResultRow[] {
  const rows: ResultRow[] = loadRecent().map((r, i) => recentRow(r, i));
  for (const item of launcher.orderedItems.slice(0, 6)) {
    rows.push(launcherRow(item));
  }
  for (const entry of clipboard.entries.slice(0, 3)) {
    rows.push(clipboardRow(entry));
  }
  for (const tool of TOOLBOX_TOOLS.slice(0, 4)) {
    rows.push(toolRow(tool.id, tool.titleKey));
  }
  return rows;
}

function launcherRow(item: LauncherItem): ResultRow {
  return {
    key: `l:${item.id}`,
    kind: "launcher",
    title: item.name,
    subtitle: item.value,
    badge: item.icon || item.name.slice(0, 1),
    color: item.color || "#909399",
    // 置顶与使用频率提升空列表排位
    rank: (item.pinned ? 900 : 500) + Math.min((item.launch_count ?? 0) * 5, 200) + (item.last_launched_at ?? 0) % 97,
    launcherItem: item,
  };
}

function toolRow(id: string, titleKey: string): ResultRow {
  return {
    key: `t:${id}`,
    kind: "tool",
    title: t(titleKey),
    subtitle: t("toolbox.title"),
    badge: "T",
    color: "#7265e6",
    rank: 400,
    toolId: id,
  };
}

/** 剪贴板条目行（回车复制；图片条目支持复制回系统剪贴板）。 */
function clipboardRow(entry: ClipEntry): ResultRow {
  return {
    key: `c:${entry.id}`,
    kind: "clipboard",
    title: entry.text.replace(/\s+/g, " ").slice(0, 80) || t("quicksearch.kindClipboard"),
    subtitle: t("quicksearch.clipHint"),
    badge: "C",
    color: "#00a2ae",
    rank: 0,
    clip: entry,
  };
}

/** 文档索引条目行（回车用系统默认应用打开）。 */
function docRow(item: DocItemInfo): ResultRow {
  return {
    key: `d:${item.id}`,
    kind: "doc",
    title: item.name,
    subtitle: item.path,
    badge: (item.ext || "doc").replace(/^\./, "").slice(0, 4).toUpperCase(),
    color: "#b37feb",
    rank: 0,
    filePath: item.path,
  };
}

/** 图库条目行（有缩略图直接展示，回车用系统默认应用打开）。 */
function imageRow(item: ImageItemInfo): ResultRow {
  return {
    key: `i:${item.id}`,
    kind: "image",
    title: item.name,
    subtitle: item.path,
    badge: (item.ext || "img").replace(/^\./, "").slice(0, 4).toUpperCase(),
    color: "#f759ab",
    rank: 0,
    thumb: item.thumb ? imgSrc("thumb", item.id, item.mtime) : undefined,
    filePath: item.path,
  };
}

/** 日程行（标题 / 备注 / 标签 / 子任务模糊匹配，回车打开日程窗口并定位到该日）。 */
function scheduleRow(item: ScheduleEntry, matchedSubtasks: string[] = []): ResultRow {
  const day = dayKeyOfTs(item.start_at);
  const time = item.all_day
    ? t("schedule.allDay")
    : item.end_at != null
      ? `${fmtClock(item.start_at)}–${fmtClock(item.end_at)}`
      : fmtClock(item.start_at);
  const extra = matchedSubtasks.length
    ? t("quicksearch.subtaskHit", { name: matchedSubtasks.join(" / ") })
    : [...(item.tags ?? []), item.note].filter((x) => !!x).join(" · ");
  return {
    key: `sch:${item.id}`,
    kind: "schedule",
    title: item.title,
    subtitle: extra ? `${day} ${time} · ${extra}` : `${day} ${time}`,
    badge: item.title.slice(0, 1).toUpperCase() || "S",
    color: "#13c2c2",
    rank: 0,
    schedule: item,
  };
}

/** 语义命中行（标题向量余弦检索，回车用系统默认应用打开）。 */
function semanticRow(hit: SemanticHit): ResultRow {
  const isImage = hit.kind === "image";
  const ext = hit.name.includes(".") ? hit.name.split(".").pop() : undefined;
  return {
    key: `s:${hit.kind}:${hit.item_id}`,
    kind: isImage ? "image" : "doc",
    title: hit.name,
    subtitle: t("quicksearch.semanticHint", { pct: Math.round(hit.score * 100) }),
    badge: (ext || (isImage ? "img" : "doc")).slice(0, 4).toUpperCase(),
    color: isImage ? "#f759ab" : "#b37feb",
    rank: hit.score * 80,
    filePath: hit.path,
  };
}

/** 搜索：拼音/首字母/子序列模糊匹配全部来源，按 rank 降序。 */
const rows = computed<ResultRow[]>(() => {
  const q = query.value.trim();
  if (!q) {
    return defaultRows();
  }
  const out: ResultRow[] = [];
  // 内联答案置顶（算式/换算/时间戳/颜色），回车复制
  const ans = parseInlineAnswer(q);
  if (ans) {
    out.push(answerRow(ans));
  }
  for (const item of launcher.items) {
    // 启动项：name + value 双字段
    const score = Math.max(matchScore(item.name, q), matchScore(item.value, q));
    if (score >= 0) {
      const row = launcherRow(item);
      row.rank = score * 100 + (item.pinned ? 60 : 0) + Math.min((item.launch_count ?? 0) * 5, 30);
      out.push(row);
    }
  }
  // 系统应用
  for (const app of apps.value) {
    const score = matchScore(app.name, q);
    if (score >= 0) {
      out.push({
        key: `a:${app.value}`,
        kind: "app",
        title: app.name,
        subtitle: t("quicksearch.kindApp"),
        badge: app.name.slice(0, 1),
        color: "#409eff",
        rank: score * 100 + 20,
        appValue: app.value,
      });
    }
  }
  // 工具箱工具
  for (const tool of TOOLBOX_TOOLS) {
    const title = t(tool.titleKey);
    const score = matchScore(`${title} ${tool.id}`, q);
    if (score >= 0) {
      const row = toolRow(tool.id, tool.titleKey);
      row.rank = score * 100 + 10;
      out.push(row);
    }
  }
  // 收藏（可启动的网页收藏；笔记支持复制正文）
  for (const fav of favorites.entries) {
    const score = Math.max(matchScore(fav.name, q), matchScore(fav.url, q));
    if (score >= 0) {
      out.push({
        key: `f:${fav.url}`,
        kind: "favorite",
        title: fav.name || fav.url,
        subtitle: fav.url.startsWith("stash://") ? t("stash.typeNote") : fav.url,
        badge: fav.name.slice(0, 1) || "F",
        color: "#e6a23c",
        rank: score * 100 + 5,
        favorite: fav,
      });
    }
  }
  // 剪贴板历史（图片/文本，回车复制）
  for (const entry of clipboard.entries) {
    if (entry.kind === "image") {
      continue;
    }
    const score = matchScore(entry.text, q);
    if (score >= 0) {
      const row = clipboardRow(entry);
      row.rank = score * 100 + 8;
      out.push(row);
    }
  }
  // 已索引文档（异步查询结果，回车用系统默认应用打开）
  for (const item of docResults.value) {
    const score = matchScore(item.name, q);
    if (score >= 0) {
      const row = docRow(item);
      row.rank = score * 100 + 12;
      out.push(row);
    }
  }
  // 图库图片（异步查询结果，有缩略图直接展示）
  for (const item of imageResults.value) {
    const score = matchScore(item.name, q);
    if (score >= 0) {
      const row = imageRow(item);
      row.rank = score * 100 + 12;
      out.push(row);
    }
  }
  // 日程（全部条目与子任务异步拉取后前端模糊匹配标题 / 备注 / 标签 / 子任务名称，最多并入 6 条）
  const subtasksBySchedule = new Map<string, ScheduleSubtask[]>();
  for (const st of subtaskResults.value) {
    const list = subtasksBySchedule.get(st.schedule_id);
    if (list) {
      list.push(st);
    } else {
      subtasksBySchedule.set(st.schedule_id, [st]);
    }
  }
  const scheduleMatches: {
    item: ScheduleEntry;
    score: number;
    titleHit: boolean;
    matchedSubtasks: string[];
  }[] = [];
  for (const item of scheduleResults.value) {
    const titleScore = matchScore(item.title, q);
    const metaScore = Math.max(
      matchScore(item.note ?? "", q),
      matchScore((item.tags ?? []).join(" "), q),
    );
    let subtaskScore = -1;
    const matchedSubtasks: string[] = [];
    for (const st of subtasksBySchedule.get(item.id) ?? []) {
      const s = matchScore(st.name, q);
      if (s >= 0) {
        matchedSubtasks.push(st.name);
        subtaskScore = Math.max(subtaskScore, s);
      }
    }
    const score = Math.max(titleScore, metaScore, subtaskScore);
    if (score >= 0) {
      scheduleMatches.push({ item, score, titleHit: titleScore >= 0, matchedSubtasks });
    }
  }
  scheduleMatches.sort((a, b) => b.score - a.score);
  for (const m of scheduleMatches.slice(0, 6)) {
    const row = scheduleRow(m.item, m.matchedSubtasks);
    row.rank = m.score * 100 + (m.titleHit ? 12 : 8);
    out.push(row);
  }
  // 语义命中（向量检索异步并入；与 LIKE 行按条目去重，保留分高者，缩略图沿用）
  for (const hit of semanticResults.value) {
    const row = semanticRow(hit);
    const likeKey = hit.kind === "image" ? `i:${hit.item_id}` : `d:${hit.item_id}`;
    const idx = out.findIndex((r) => r.key === likeKey);
    if (idx >= 0) {
      if (out[idx].rank >= row.rank) {
        continue;
      }
      row.thumb = out[idx].thumb;
      out.splice(idx, 1);
    }
    out.push(row);
  }
  out.sort((a, b) => b.rank - a.rank);
  return out.slice(0, 20);
});

watch(rows, () => {
  selectedIndex.value = 0;
});

watch(selectedIndex, async () => {
  await nextTick();
  listRef.value?.querySelector<HTMLElement>(".qs-row[data-selected='true']")?.scrollIntoView({ block: "nearest" });
});

/* ---------- 执行与隐藏 ---------- */

async function hide() {
  query.value = "";
  await win.hide();
}

async function execute(row: ResultRow) {
  remember(row);
  try {
    if (row.kind === "answer" && row.answer) {
      await copyToClipboard(row.answer.value);
    } else if (row.kind === "launcher" && row.launcherItem) {
      await launchItem(row.launcherItem);
      launcher.recordLaunch(row.launcherItem.id);
    } else if (row.kind === "app" && row.appValue) {
      await launchItem({
        id: "qs-app",
        name: row.title,
        icon: "",
        item_type: "app",
        value: row.appValue,
        color: "",
      });
    } else if (row.kind === "tool" && row.toolId) {
      // 主窗口深链打开工具（面板内工具切视图，独立窗口工具由主窗口侧唤起）
      await emitTo("main", "app://open-view", { tool: row.toolId });
    } else if (row.kind === "favorite" && row.favorite) {
      const fav = row.favorite;
      if (/^https?:\/\//i.test(fav.url)) {
        await launchItem({ id: "qs-fav", name: fav.name, icon: "", item_type: "url", value: fav.url, color: "" });
      } else {
        let content = fav.description;
        try {
          const parsed = JSON.parse(fav.payload) as { content?: unknown };
          if (typeof parsed.content === "string") {
            content = parsed.content;
          }
        } catch {
          // payload 非 JSON 时退回 description
        }
        await copyToClipboard(content);
      }
    } else if (row.kind === "clipboard" && row.clip) {
      if (row.clip.kind === "image") {
        await copyImageToClipboard(row.clip.text);
      } else {
        await copyToClipboard(row.clip.text);
      }
    } else if ((row.kind === "doc" || row.kind === "image") && row.filePath) {
      await imagesOpenPath(row.filePath);
    } else if (row.kind === "schedule" && row.schedule) {
      await scheduleOpen(dayKeyOfTs(row.schedule.start_at));
    }
  } finally {
    await hide();
  }
}

function onRowClick(row: ResultRow) {
  void execute(row);
}

/* ---------- 键盘导航 ---------- */

function onInputKeydown(event: KeyboardEvent) {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    if (rows.value.length === 0) {
      return;
    }
    const delta = event.key === "ArrowDown" ? 1 : -1;
    selectedIndex.value = (selectedIndex.value + delta + rows.value.length) % rows.value.length;
  } else if (event.key === "Enter") {
    event.preventDefault();
    const row = rows.value[selectedIndex.value];
    if (row) {
      void execute(row);
    }
  }
  // Escape 由 document 级监听兜底处理（输入框失焦时 input 上收不到 keydown）
}

/** document 级 Esc 兜底：Rust 端 shown 事件早于挂载到达时输入框可能未聚焦，
 *  input 的 keydown 不会触发；挂在 document 上保证 Esc 任何情况下都能关窗。 */
function onDocKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    void hide();
  }
}

/* ---------- 生命周期：呼出事件 / 失焦隐藏 / 轻量主题初始化 ---------- */

/** 呼出后的初始化：清空输入、确保数据加载、把键盘焦点拿回输入框。 */
function resetAfterShown() {
  query.value = "";
  selectedIndex.value = 0;
  void ensureApps();
  // 确保应用激活后 webview 拿到键盘焦点（macOS 全局快捷键呼出场景）
  void win.setFocus().finally(() => inputRef.value?.focus());
}

let unlistenShown: UnlistenFn | undefined;
let unlistenBlur: UnlistenFn | undefined;
let unlistenTheme: UnlistenFn | undefined;
let unlistenLocale: UnlistenFn | undefined;

onMounted(async () => {
  document.addEventListener("keydown", onDocKeydown);
  // 轻量初始化：语言/主题跟随已保存设置（不跑 config.init，避免其主窗口定位逻辑）
  try {
    const s = await getSettings();
    if (s.locale === "zh-CN" || s.locale === "en") {
      setAppLocale(s.locale);
    }
    applyTheme(normalizeTheme(s.theme));
    applyAccentColor(s.accent_color);
  } catch {
    // 设置读取失败按默认主题渲染
  }
  void launcher.init().catch(() => undefined);
  void favorites.init().catch(() => undefined);
  void clipboard.init().catch(() => undefined);
  // 主窗口改主题/主题色时实时跟随（本窗口常驻，挂载时读一次不会更新）
  unlistenTheme = await listen<{ theme: string | null; accent_color: string | null }>(
    "theme://changed",
    (event) => {
      applyTheme(normalizeTheme(event.payload.theme));
      applyAccentColor(event.payload.accent_color);
    },
  );
  // 主窗口切换语言时同步界面文案
  unlistenLocale = await listen<string>("i18n://locale-changed", (event) => {
    if (event.payload === "zh-CN" || event.payload === "en") {
      setAppLocale(event.payload);
    }
  });
  // 呼出事件（窗口常驻后的再次呼出走这里）
  unlistenShown = await listen("quicksearch://shown", () => {
    resetAfterShown();
  });
  unlistenBlur = await win.onFocusChanged(({ payload: focused }) => {
    if (!focused) {
      void hide();
    }
  });
  // 首次创建竞态：Rust 在 webview 加载完成前就 emit 了 shown，此时监听器尚未
  // 注册、输入框未聚焦（表现为打字/Esc 无响应）。挂载后若窗口已可见，补一次初始化
  try {
    if (await win.isVisible()) {
      resetAfterShown();
    }
  } catch {
    // 可见性查询失败不影响渲染
  }
});

onUnmounted(() => {
  document.removeEventListener("keydown", onDocKeydown);
  window.clearTimeout(indexSearchTimer);
  indexSearchToken += 1;
  unlistenShown?.();
  unlistenBlur?.();
  unlistenTheme?.();
  unlistenLocale?.();
});
</script>

<template>
  <div class="w-full h-full p-2 bg-transparent select-none">
    <div class="w-full h-full flex flex-col rounded-2xl overflow-hidden panel-bg border border-[color-mix(in_srgb,var(--dp-panel-border)_60%,transparent)] shadow-dp-panel">
      <!-- 搜索输入 -->
      <div class="flex items-center gap-2.5 px-4 h-[52px] shrink-0 border-b border-[color-mix(in_srgb,var(--dp-divider)_55%,transparent)]">
        <el-icon :size="18" class="text-dp-tertiary shrink-0"><Search /></el-icon>
        <input
          ref="inputRef"
          v-model="query"
          class="flex-1 min-w-0 bg-transparent border-none outline-none text-[16px] text-dp-primary placeholder:text-dp-tertiary"
          :placeholder="t('quicksearch.placeholder')"
          @keydown="onInputKeydown"
        />
        <button
          type="button"
          class="shrink-0 text-[11px] text-dp-tertiary border border-dp-divider rounded px-1.5 py-0.5 cursor-pointer hover:text-dp-secondary hover:border-dp-card-border hover:bg-dp-hover-bg transition-colors"
          :title="t('quicksearch.close')"
          @click="hide()"
        >Esc</button>
      </div>
      <!-- 结果列表：滚动条统一用 el-scrollbar（view-scroll 含 thumb 样式） -->
      <el-scrollbar class="view-scroll">
        <div ref="listRef" class="py-1.5">
          <div
            v-for="(row, i) in rows"
            :key="row.key"
            class="qs-row flex items-center gap-2.5 mx-2 px-2.5 rounded-[10px] cursor-pointer transition-colors duration-100 ease-[ease]"
            :class="[i === selectedIndex ? 'bg-dp-hover-bg' : '', row.kind === 'answer' ? 'py-3' : 'py-2']"
            :data-selected="i === selectedIndex"
            @mouseenter="selectedIndex = i"
            @click="onRowClick(row)"
          >
            <span
              class="inline-flex items-center justify-center w-[30px] h-[30px] rounded-lg text-white text-[13px] font-semibold shrink-0 overflow-hidden"
              :style="{ background: row.color }"
            >
              <img v-if="row.thumb" :src="row.thumb" class="w-full h-full object-cover" alt="" draggable="false" />
              <template v-else>{{ row.badge }}</template>
            </span>
            <span class="flex flex-col min-w-0 flex-1">
              <span
                class="leading-[1.4] text-dp-primary truncate"
                :class="row.kind === 'answer' ? 'text-[16px] font-semibold' : 'text-[13px]'"
              >{{ row.title }}</span>
              <span class="text-[11px] leading-[1.4] text-dp-tertiary truncate">{{ row.subtitle }}</span>
            </span>
            <span class="shrink-0 text-[10px] leading-none px-1.5 py-1 rounded-md bg-dp-tag-soft text-dp-tertiary">
              {{ KIND_LABELS[row.kind](row) }}
            </span>
          </div>
          <div
            v-if="rows.length === 0"
            class="flex flex-col items-center gap-2 py-10 text-dp-tertiary"
          >
            <el-icon :size="26"><Search /></el-icon>
            <span class="text-[12px]">{{ t("quicksearch.empty") }}</span>
          </div>
        </div>
      </el-scrollbar>
      <!-- 底部快捷键提示 -->
      <div class="flex items-center gap-3 px-4 h-[26px] shrink-0 border-t border-[color-mix(in_srgb,var(--dp-divider)_55%,transparent)] text-[10px] text-dp-tertiary">
        <span>↑↓ {{ t("quicksearch.navHint") }}</span>
        <span>Enter {{ t("quicksearch.runHint") }}</span>
        <span class="ml-auto">{{ t("quicksearch.sourceHint") }}</span>
      </div>
    </div>
  </div>
</template>
