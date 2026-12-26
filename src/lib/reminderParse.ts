/**
 * 自然语言提醒解析（中英混排，本地时区）。
 * 示例：
 *   "call mum 6pm"        → 今天 18:00  call mum（已过则明天）
 *   "dentist tomorrow 9:30" → 明天 09:30 dentist
 *   "report friday 10am"  → 下/本周五 10:00 report
 *   "tea in 5 min"        → 5 分钟后 tea
 *   "明天上午9点 开会"      → 明天 09:00 开会
 *   "周五下午3:30 汇报"     → 周五 15:30 汇报
 *   "pay rent friday"     → 周五 全天 pay rent
 *
 * 只做启发式识别；识别不出时间返回 null，交给用户手动填表。
 */

export interface ParsedReminder {
  title: string;
  start: Date;
  allDay: boolean;
}

const WEEKDAYS_EN: Record<string, number> = {
  sunday: 0, sun: 0,
  monday: 1, mon: 1,
  tuesday: 2, tue: 2, tues: 2,
  wednesday: 3, wed: 3,
  thursday: 4, thu: 4, thur: 4, thurs: 4,
  friday: 5, fri: 5,
  saturday: 6, sat: 6,
};

const WEEKDAYS_ZH: Record<string, number> = {
  日: 0, 天: 0, 一: 1, 二: 2, 三: 3, 四: 4, 五: 5, 六: 6,
};

/** 去掉标题里残留的英文介词/标点。 */
function cleanTitle(raw: string): string {
  const title = raw
    .replace(/\b(at|on|the|for|by)\b/gi, " ")
    .replace(/[，,。.；;：:、]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  return title || "提醒";
}

export function parseReminder(input: string, now: Date = new Date()): ParsedReminder | null {
  const text = input.trim();
  if (!text) {
    return null;
  }
  const lower = text.toLowerCase();
  let work = text;
  const strip = (s: string) => {
    if (s) {
      work = work.replace(s, " ");
    }
  };

  // 1) 相对时间：in N min/hour；N分钟后 / 半小时后 / N小时后
  const relEn = lower.match(/\bin\s+(\d+)\s*(minutes?|mins?|m|hours?|hrs?|h)\b/);
  if (relEn && relEn.index !== undefined) {
    const n = Number(relEn[1]);
    const ms = /h/.test(relEn[2]) ? n * 3_600_000 : n * 60_000;
    strip(text.slice(relEn.index, relEn.index + relEn[0].length));
    return { title: cleanTitle(work), start: new Date(now.getTime() + ms), allDay: false };
  }
  const relZh = text.match(/(\d+)\s*个?\s*(分钟|分|小时|钟头)\s*(?:后|以后|之后)/);
  if (relZh) {
    const n = Number(relZh[1]);
    const ms = /小时|钟头/.test(relZh[2]) ? n * 3_600_000 : n * 60_000;
    strip(relZh[0]);
    return { title: cleanTitle(work), start: new Date(now.getTime() + ms), allDay: false };
  }
  const halfZh = text.match(/半\s*个?\s*小时\s*(?:后|以后|之后)/);
  if (halfZh) {
    strip(halfZh[0]);
    return { title: cleanTitle(work), start: new Date(now.getTime() + 30 * 60_000), allDay: false };
  }

  // 2) 日期词：今天/明天/后天；星期
  let dayOffset: number | null = null;
  let weekday: number | null = null;
  let explicitDay = false;
  const dayWords: [RegExp, number][] = [
    [/\b今日\b|今天/, 0],
    [/\btoday\b|今天|今日/, 0],
    [/\btomorrow\b|明天|明日/, 1],
    [/后天/, 2],
  ];
  for (const [re, off] of dayWords) {
    const m = text.match(re) ?? lower.match(re);
    if (m) {
      dayOffset = off;
      explicitDay = true;
      strip(m[0]);
      break;
    }
  }
  const enWd = lower.match(
    /\b(sunday|monday|tuesday|wednesday|thursday|friday|saturday|sun|mon|tue|tues|wed|thu|thur|thurs|fri|sat)\b/,
  );
  if (enWd && enWd.index !== undefined) {
    weekday = WEEKDAYS_EN[enWd[1]];
    explicitDay = true;
    strip(text.slice(enWd.index, enWd.index + enWd[0].length));
  } else {
    const zhWd = text.match(/(?:下?周|下?星期|下?礼拜)\s*([一二三四五六日天])/);
    if (zhWd) {
      weekday = WEEKDAYS_ZH[zhWd[1]];
      explicitDay = true;
      strip(zhWd[0]);
    }
  }

  // 3) 时间
  let hour: number | null = null;
  let minute = 0;
  const ampm = lower.match(/\b(\d{1,2})(?::(\d{2}))?\s*(am|pm)\b/);
  if (ampm && ampm.index !== undefined) {
    hour = (Number(ampm[1]) % 12) + (ampm[3] === "pm" ? 12 : 0);
    minute = ampm[2] ? Number(ampm[2]) : 0;
    strip(text.slice(ampm.index, ampm.index + ampm[0].length));
  } else {
    const zh = text.match(/(上午|早上|下午|晚上|中午)?\s*(\d{1,2})\s*[:：点]\s*(\d{1,2})?\s*分?/);
    if (zh) {
      hour = Number(zh[2]);
      minute = zh[3] ? Number(zh[3]) : 0;
      const prefix = zh[1] ?? "";
      if (/(下午|晚上)/.test(prefix) && hour < 12) {
        hour += 12;
      } else if (/中午/.test(prefix) && hour < 11) {
        hour += 12;
      }
      strip(zh[0]);
    } else {
      const hm = text.match(/\b(\d{1,2}):(\d{2})\b/);
      if (hm) {
        hour = Number(hm[1]);
        minute = Number(hm[2]);
        strip(hm[0]);
      }
    }
  }

  // 既没有时间也没有日期 → 无法识别
  if (hour === null && !explicitDay) {
    return null;
  }
  const allDay = hour === null;
  if (hour === null) {
    hour = 9;
  }
  if (hour < 0 || hour > 23 || minute < 0 || minute > 59) {
    return null;
  }

  // 4) 计算具体日期
  const start = new Date(now);
  start.setSeconds(0, 0);
  let addDays = dayOffset ?? 0;
  if (weekday !== null) {
    let diff = (weekday - now.getDay() + 7) % 7;
    if (diff === 0) {
      const cand = new Date(now);
      cand.setHours(hour, minute, 0, 0);
      if (!allDay && cand.getTime() <= now.getTime()) {
        diff = 7;
      }
    }
    addDays = diff;
  }
  start.setDate(start.getDate() + addDays);
  if (allDay) {
    start.setHours(0, 0, 0, 0);
  } else {
    start.setHours(hour, minute, 0, 0);
    // 无显式日期且时间已过：顺延到明天
    if (!explicitDay && start.getTime() <= now.getTime()) {
      start.setDate(start.getDate() + 1);
    }
  }

  return { title: cleanTitle(work), start, allDay };
}
