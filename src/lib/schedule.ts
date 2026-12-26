/**
 * 日程日期 / 统计工具（纯函数，供独立窗口三视图与主面板热力日历共用）。
 *
 * 约定：
 * - 日期键统一用本地时区的 `YYYY-MM-DD`；
 * - 日程时间戳为 Unix 毫秒；
 * - 完成率 = 已完成 / (已完成 + 待办)，已取消不计入分母。
 */
import type { ScheduleEntry } from "@/types";

export const DAY_MS = 24 * 60 * 60 * 1000;

export function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

/** 本地日期 → `YYYY-MM-DD`。 */
export function dateKey(d: Date): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

/** 时间戳 → 本地日期键。 */
export function dayKeyOfTs(ts: number): string {
  return dateKey(new Date(ts));
}

/** `YYYY-MM-DD` → 本地零点 Date。 */
export function parseDateKey(key: string): Date {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, (m ?? 1) - 1, d ?? 1);
}

export function isValidDateKey(key: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(key);
}

export function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0).getTime();
}

export function endOfDay(d: Date): number {
  return startOfDay(d) + DAY_MS;
}

export function addDays(d: Date, n: number): Date {
  const next = new Date(d);
  next.setDate(next.getDate() + n);
  return next;
}

/** `HH:mm`（本地时区）。 */
export function fmtClock(ts: number): string {
  const d = new Date(ts);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/** 日期标题：中文 `12月26日 · 周六`，英文 `Sat, Dec 26`。 */
export function formatDayTitle(d: Date, isEn: boolean): string {
  if (isEn) {
    return new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", weekday: "short" }).format(d);
  }
  const wd = ["日", "一", "二", "三", "四", "五", "六"][d.getDay()];
  return `${d.getMonth() + 1}月${d.getDate()}日 · 周${wd}`;
}

/** 星期表头（周一起始）。 */
export function weekdayLabels(isEn: boolean): string[] {
  return isEn
    ? ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    : ["一", "二", "三", "四", "五", "六", "日"];
}

/** 月份短标签（用于月度分布横轴）。 */
export function monthShortLabel(month: number, isEn: boolean): string {
  if (isEn) {
    return new Intl.DateTimeFormat("en-US", { month: "short" }).format(new Date(2026, month - 1, 1));
  }
  return `${month}月`;
}

export interface ScheduleSummary {
  total: number;
  todo: number;
  done: number;
  cancelled: number;
  /** 已过结束时间且仍待办（仅非全天项；无结束时间时按开始时间计算） */
  overdue: number;
  /** 完成率 0-100（已取消不计入分母） */
  rate: number;
}

export function summarize(items: ScheduleEntry[], now = Date.now()): ScheduleSummary {
  let todo = 0;
  let done = 0;
  let cancelled = 0;
  let overdue = 0;
  for (const it of items) {
    if (it.status === "done") {
      done += 1;
    } else if (it.status === "cancelled") {
      cancelled += 1;
    } else {
      todo += 1;
      if (!it.all_day && (it.end_at ?? it.start_at) <= now) {
        overdue += 1;
      }
    }
  }
  const effective = done + todo;
  return {
    total: items.length,
    todo,
    done,
    cancelled,
    overdue,
    rate: effective > 0 ? Math.round((done / effective) * 100) : 0,
  };
}

/** 按本地日期键聚合日程。 */
export function groupByDay(items: ScheduleEntry[]): Map<string, ScheduleEntry[]> {
  const map = new Map<string, ScheduleEntry[]>();
  for (const it of items) {
    const key = dayKeyOfTs(it.start_at);
    const list = map.get(key);
    if (list) {
      list.push(it);
    } else {
      map.set(key, [it]);
    }
  }
  return map;
}

/** 热力等级 0-4：按当前数据集的最大日条目数归一化，max <= 1 时单条给中等强度。 */
export function heatLevel(count: number, max: number): 0 | 1 | 2 | 3 | 4 {
  if (count <= 0) {
    return 0;
  }
  if (max <= 1) {
    return 2;
  }
  const level = Math.ceil((count / max) * 4);
  return Math.min(4, Math.max(1, level)) as 1 | 2 | 3 | 4;
}

/**
 * 热力等级 → 背景色（CSS `color-mix` 字符串，配合 `:style` 使用）。
 * 注意：不要改回 UnoCSS 类名常量放在 .ts 里——UnoCSS 默认不扫描纯 .ts 文件，动态类名会漏生成。
 */
export function heatColor(level: number): string {
  if (level <= 0) {
    return "var(--dp-btn-bg)";
  }
  const pct = [0, 12, 22, 34, 48][Math.min(4, level)] ?? 12;
  return `color-mix(in srgb, var(--dp-accent) ${pct}%, transparent)`;
}

/**
 * 当前连续完成天数：从今天（今天还没完成则从昨天）向前数，每天至少完成 1 项。
 */
export function calcStreak(items: ScheduleEntry[], now = new Date()): number {
  const doneDays = new Set<string>();
  for (const it of items) {
    if (it.status === "done") {
      doneDays.add(dayKeyOfTs(it.start_at));
    }
  }
  let cursor = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  if (!doneDays.has(dateKey(cursor))) {
    cursor = addDays(cursor, -1);
    if (!doneDays.has(dateKey(cursor))) {
      return 0;
    }
  }
  let streak = 0;
  while (doneDays.has(dateKey(cursor))) {
    streak += 1;
    cursor = addDays(cursor, -1);
  }
  return streak;
}

/** 指定年份内最长连续完成天数。 */
export function maxDoneStreak(items: ScheduleEntry[], year: number): number {
  const doneDays = new Set<string>();
  for (const it of items) {
    if (it.status === "done") {
      doneDays.add(dayKeyOfTs(it.start_at));
    }
  }
  let best = 0;
  let cur = 0;
  const end = new Date(year + 1, 0, 1);
  for (let d = new Date(year, 0, 1); d < end; d = addDays(d, 1)) {
    if (doneDays.has(dateKey(d))) {
      cur += 1;
      if (cur > best) {
        best = cur;
      }
    } else {
      cur = 0;
    }
  }
  return best;
}

/** 区间内活跃天数（至少有一条日程的日期数）。 */
export function activeDayCount(items: ScheduleEntry[]): number {
  const days = new Set<string>();
  for (const it of items) {
    days.add(dayKeyOfTs(it.start_at));
  }
  return days.size;
}
