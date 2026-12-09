/**
 * Arke 风格查询语法：过滤词（type: / ext: / size: / dm:）直接键入搜索框，
 * 与自由词组合使用。借鉴 Arke docs/search.md 的设计：
 *   - 过滤词可分号多值：type:sql;json
 *   - 日期支持关键词（today/今天）、相对时长（7d / 24h / 2w / 1m）、
 *     比较（>2026-01-01）、闭区间（2026-11-01..2026-11-30）、整月（2026-11）
 *   - 尺寸支持比较与区间（>10mb / 1kb..10mb）及 Everything 档位词
 *     （empty/tiny/small/medium/large/huge/gigantic）
 * 自由词的模糊匹配不在本模块（拼音/子序列见 lib/search.ts），这里只负责
 * 把输入切成「自由词 + 结构化过滤」，由调用方按各自数据执行。
 */

/** 日期范围（毫秒时间戳，from/to 均可缺省表示开区间）。 */
export interface DateRange {
  from?: number;
  to?: number;
}

/** 字节范围（闭区间，min/max 可缺省表示开区间）。 */
export interface SizeRange {
  min?: number;
  max?: number;
}

/** 解析结果：terms 为自由词（原文，未 lower），其余为结构化过滤。 */
export interface ParsedQuery {
  terms: string[];
  types: string[];
  exts: string[];
  size?: SizeRange;
  date?: DateRange;
  /** 任一结构化过滤词生效（可用于 UI 提示「语法筛选生效中」）。 */
  hasFilters: boolean;
}

const EMPTY_QUERY: ParsedQuery = { terms: [], types: [], exts: [], hasFilters: false };

const FILTER_RE = /^(type|ext|size|dm):(.*)$/i;

/** 按空白切 token，双引号内的空格不切分（"due date" 视作一个自由词）。 */
function tokenize(input: string): string[] {
  const tokens: string[] = [];
  let cur = "";
  let inQuote = false;
  for (const ch of input.trim()) {
    if (ch === '"') {
      inQuote = !inQuote;
      continue;
    }
    if (!inQuote && /\s/.test(ch)) {
      if (cur) {
        tokens.push(cur);
        cur = "";
      }
      continue;
    }
    cur += ch;
  }
  if (cur) {
    tokens.push(cur);
  }
  return tokens;
}

const UNIT_BYTES: Record<string, number> = {
  b: 1,
  kb: 1024,
  mb: 1024 * 1024,
  gb: 1024 * 1024 * 1024,
  tb: 1024 * 1024 * 1024 * 1024,
};

/** Everything 档位词 → 字节范围（与 Arke docs/search.md 保持一致）。 */
const SIZE_BUCKETS: Record<string, SizeRange> = {
  empty: { max: 0 },
  tiny: { min: 0, max: 10 * 1024 },
  small: { min: 10 * 1024, max: 100 * 1024 },
  medium: { min: 100 * 1024, max: 1024 * 1024 },
  large: { min: 1024 * 1024, max: 16 * 1024 * 1024 },
  huge: { min: 16 * 1024 * 1024, max: 128 * 1024 * 1024 },
  gigantic: { min: 128 * 1024 * 1024 },
};

/** 解析 "10mb" / "1.5gb" / "512" 形式的尺寸值；非法返回 NaN。 */
function parseSizeValue(raw: string): number {
  const m = /^([\d.]+)\s*(b|kb|mb|gb|tb)?$/i.exec(raw.trim());
  if (!m) {
    return Number.NaN;
  }
  const n = Number.parseFloat(m[1]);
  const unit = (m[2] ?? "b").toLowerCase();
  return n * (UNIT_BYTES[unit] ?? 1);
}

/** 解析 size: 过滤值：>10mb / <1kb / 1kb..10mb / 档位词；非法返回 undefined。 */
function parseSize(raw: string): SizeRange | undefined {
  const value = raw.trim().toLowerCase();
  const bucket = SIZE_BUCKETS[value];
  if (bucket) {
    return bucket;
  }
  const range = /^(.+?)\.\.(.+)$/.exec(value);
  if (range) {
    const min = parseSizeValue(range[1]);
    const max = parseSizeValue(range[2]);
    if (Number.isFinite(min) && Number.isFinite(max)) {
      return { min, max };
    }
    return undefined;
  }
  const cmp = /^([<>])\s*(.+)$/.exec(value);
  if (cmp) {
    const n = parseSizeValue(cmp[2]);
    if (!Number.isFinite(n)) {
      return undefined;
    }
    return cmp[1] === ">" ? { min: n } : { max: n };
  }
  const exact = parseSizeValue(value);
  return Number.isFinite(exact) ? { min: exact, max: exact } : undefined;
}

/** 本地时区的某时刻（y/m/d 及可选时分）。 */
function localTime(y: number, m: number, d: number, hh = 0, mm = 0): number {
  return new Date(y, m - 1, d, hh, mm, 0, 0).getTime();
}

/** 解析 YYYY-MM-DD / YYYY-MM-DD HH:mm / YYYY-MM；非法返回 undefined。 */
function parseDateParts(raw: string): { ms: number; precision: "day" | "month" } | undefined {
  const full = /^(\d{4})-(\d{1,2})-(\d{1,2})(?:\s+(\d{1,2}):(\d{2}))?$/.exec(raw.trim());
  if (full) {
    return {
      ms: localTime(Number(full[1]), Number(full[2]), Number(full[3]), Number(full[4] ?? 0), Number(full[5] ?? 0)),
      precision: "day",
    };
  }
  const month = /^(\d{4})-(\d{1,2})$/.exec(raw.trim());
  if (month) {
    return { ms: localTime(Number(month[1]), Number(month[2]), 1), precision: "month" };
  }
  return undefined;
}

/** 下月/下一天零点（区间的 to 端，排他语义由调用方用 < 判断）。 */
function nextDayStart(ms: number): number {
  const d = new Date(ms);
  return localTime(d.getFullYear(), d.getMonth() + 1, d.getDate() + 1);
}

function nextMonthStart(ms: number): number {
  const d = new Date(ms);
  return localTime(d.getFullYear(), d.getMonth() + 2, 1);
}

/** 解析 dm: 过滤值（中英关键词 / 相对时长 / 比较 / 区间 / 整日整月）。 */
function parseDate(raw: string, now: Date): DateRange | undefined {
  const value = raw.trim().toLowerCase();
  const midnight = localTime(now.getFullYear(), now.getMonth() + 1, now.getDate());
  if (value === "today" || value === "今天") {
    return { from: midnight };
  }
  if (value === "yesterday" || value === "昨天") {
    return { from: midnight - 24 * 3600 * 1000, to: midnight };
  }
  if (value === "week" || value === "本周") {
    return { from: midnight - 6 * 24 * 3600 * 1000 };
  }
  const rel = /^(\d+(?:\.\d+)?)\s*(h|d|w|m)$/.exec(value);
  if (rel) {
    const n = Number.parseFloat(rel[1]);
    const unitMs: Record<string, number> = {
      h: 3600 * 1000,
      d: 24 * 3600 * 1000,
      w: 7 * 24 * 3600 * 1000,
      m: 30 * 24 * 3600 * 1000,
    };
    return { from: now.getTime() - n * unitMs[rel[2]] };
  }
  const range = /^(.+?)\.\.(.+)$/.exec(value);
  if (range) {
    const a = parseDateParts(range[1]);
    const b = parseDateParts(range[2]);
    if (a && b) {
      return { from: a.ms, to: b.precision === "month" ? nextMonthStart(b.ms) : nextDayStart(b.ms) };
    }
    return undefined;
  }
  const cmp = /^([<>])\s*(.+)$/.exec(value);
  if (cmp) {
    const d = parseDateParts(cmp[2]);
    if (!d) {
      return undefined;
    }
    return cmp[1] === ">"
      ? { from: d.precision === "month" ? nextMonthStart(d.ms) : nextDayStart(d.ms) }
      : { to: d.ms };
  }
  const single = parseDateParts(value);
  if (single) {
    return single.precision === "month"
      ? { from: single.ms, to: nextMonthStart(single.ms) }
      : { from: single.ms, to: nextDayStart(single.ms) };
  }
  return undefined;
}

/**
 * 解析查询输入。未含任何过滤词时 terms 即原样分词（保持旧搜索行为零变化）；
 * 含过滤词时仅未知 token 进 terms。
 */
export function parseQuery(input: string): ParsedQuery {
  const tokens = tokenize(input);
  if (tokens.length === 0) {
    return EMPTY_QUERY;
  }
  const result: ParsedQuery = { terms: [], types: [], exts: [], hasFilters: false };
  for (const token of tokens) {
    const m = FILTER_RE.exec(token);
    if (!m) {
      result.terms.push(token);
      continue;
    }
    const key = m[1].toLowerCase();
    const value = m[2];
    const values = value.split(";").map((v) => v.trim()).filter(Boolean);
    if (values.length === 0) {
      continue;
    }
    if (key === "type") {
      result.types.push(...values.map((v) => v.toLowerCase()));
      result.hasFilters = true;
    } else if (key === "ext") {
      result.exts.push(...values.map((v) => v.toLowerCase().replace(/^\*/, "").replace(/^\./, "")));
      result.hasFilters = true;
    } else if (key === "size") {
      const size = parseSize(value);
      if (size) {
        result.size = size;
        result.hasFilters = true;
      }
    } else if (key === "dm") {
      const date = parseDate(value, new Date());
      if (date) {
        result.date = date;
        result.hasFilters = true;
      }
    }
  }
  return result;
}

/** 毫秒时间戳是否落在日期范围内（range 缺省恒真，to 为排他上界）。 */
export function inDateRange(tsMs: number, range?: DateRange): boolean {
  if (!range) {
    return true;
  }
  if (range.from !== undefined && tsMs < range.from) {
    return false;
  }
  if (range.to !== undefined && tsMs >= range.to) {
    return false;
  }
  return true;
}

/** 字节数是否落在尺寸范围内（range 缺省恒真）。 */
export function inSizeRange(bytes: number, range?: SizeRange): boolean {
  if (!range) {
    return true;
  }
  if (range.min !== undefined && bytes < range.min) {
    return false;
  }
  if (range.max !== undefined && bytes > range.max) {
    return false;
  }
  return true;
}
