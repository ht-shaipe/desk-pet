import { pinyin } from "pinyin-pro";

/**
 * 模糊搜索工具：支持原文包含、拼音全拼、拼音首字母、跨字符子序列四种匹配。
 * 输入 "py" 能搜到 "朋友"（首字母），"pengyou" 或 "py" 也能搜到；
 * 非中文按原文/子序列处理。匹配优先级：原文 > 全拼 > 首字母 > 子序列。
 */

/** 文本的拼音索引缓存（text -> [全拼, 首字母]）。 */
const pinyinCache = new Map<string, [string, string]>();
const PINYIN_CACHE_MAX = 3000;

/** 计算文本拼音（无声调、连续小写）与首字母串，带缓存与容量上限。 */
function pinyinOf(text: string): [string, string] {
  const cached = pinyinCache.get(text);
  if (cached) {
    return cached;
  }
  let full = "";
  let initials = "";
  try {
    full = pinyin(text, { toneType: "none", type: "array", nonZh: "consecutive" }).join("");
    initials = pinyin(text, { pattern: "first", toneType: "none", type: "array", nonZh: "consecutive" }).join("");
  } catch {
    full = text;
    initials = text;
  }
  const value: [string, string] = [full.toLowerCase(), initials.toLowerCase()];
  if (pinyinCache.size >= PINYIN_CACHE_MAX) {
    // 简单容量控制：超限时清空重建（搜索词变化时缓存会自然重新填充）
    pinyinCache.clear();
  }
  pinyinCache.set(text, value);
  return value;
}

/** 子序列匹配：query 的字符按顺序出现在 text 中即命中（如 "wl" → "微信登录"）。 */
function isSubsequence(text: string, query: string): boolean {
  let i = 0;
  for (const ch of text) {
    if (ch === query[i]) {
      i++;
      if (i === query.length) {
        return true;
      }
    }
  }
  return false;
}

/** 匹配得分：越高越靠前；-1 表示不匹配。query 为空返回 0（不过滤）。 */
export function matchScore(text: string, query: string): number {
  const q = query.trim().toLowerCase();
  if (!q) {
    return 0;
  }
  const lower = text.toLowerCase();
  const idx = lower.indexOf(q);
  if (idx >= 0) {
    // 原文包含：前缀命中略优于中部命中
    return 100 - Math.min(idx, 50);
  }
  const [full, initials] = pinyinOf(text);
  if (full.includes(q)) {
    return 80;
  }
  if (q.length >= 2 && initials.includes(q)) {
    return 70;
  }
  if (isSubsequence(lower, q) || isSubsequence(full, q)) {
    return 40;
  }
  return -1;
}

/** 单字段是否匹配（布尔便捷版）。 */
export function fuzzyMatch(text: string, query: string): boolean {
  return matchScore(text, query) >= 0;
}

/** 多字段任一匹配即命中（收藏这类多字段条目用）。 */
export function fuzzyMatchAny(texts: string[], query: string): boolean {
  return texts.some((text) => fuzzyMatch(text, query));
}

export interface ScoredItem<T> {
  item: T;
  score: number;
}

/** 搜索并按得分降序排序（得分相同保持原顺序；query 为空原样返回）。 */
export function searchItems<T>(items: T[], query: string, getText: (item: T) => string): T[] {
  const q = query.trim();
  if (!q) {
    return items;
  }
  const scored: ScoredItem<T>[] = [];
  for (const item of items) {
    const score = matchScore(getText(item), q);
    if (score >= 0) {
      scored.push({ item, score });
    }
  }
  scored.sort((a, b) => b.score - a.score);
  return scored.map((s) => s.item);
}
