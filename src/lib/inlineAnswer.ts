/**
 * 快捷搜索内联答案（借鉴 Pane inline answers）：
 * 把输入解析为算式 / 单位换算 / 时间戳·日期 / 颜色值四类即时答案。
 * 解析完全离线、同步、无副作用；匹配不到返回 null（回退普通搜索结果）。
 */

export type InlineAnswerKind = "calc" | "convert" | "timestamp" | "color";

export interface InlineAnswer {
  kind: InlineAnswerKind;
  /** 主结果（回车复制到剪贴板） */
  value: string;
  /** 详情行（原始表达式 / 反向值 / HSL 表示等） */
  detail: string;
  /** 仅颜色答案：色块背景 */
  swatch?: string;
}

/** 入口：依次尝试 时间戳/日期 → 算式 → 单位换算 → 颜色。 */
export function parseInlineAnswer(input: string): InlineAnswer | null {
  const s = input.trim();
  if (!s || s.length > 60) {
    return null;
  }
  return tryDateOrTimestamp(s) ?? tryCalc(s) ?? tryConvert(s) ?? tryColor(s);
}

/* ---------- 数值格式化 ---------- */

/** 去浮点噪声：0.1+0.2 → 0.3；超大/超小用指数。 */
export function formatNumber(n: number): string {
  if (!Number.isFinite(n)) {
    return "";
  }
  if (n !== 0 && (Math.abs(n) >= 1e15 || Math.abs(n) < 1e-9)) {
    return n.toExponential(6).replace(/\.?0+e/, "e");
  }
  return String(parseFloat(n.toPrecision(12)));
}

/** `2026-12-08 14:30:00` 式本地时间（补零，避免 toLocaleString 随系统变化）。 */
export function formatDateTime(d: Date): string {
  const p = (v: number) => String(v).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/* ---------- 时间戳 / 日期 ---------- */

/** 合理秒时间戳范围：2001-09-09 ~ 2033-05-18（Spotlight 同款判定区间）。 */
const TS_SEC_MIN = 1e9;
const TS_SEC_MAX = 2e9;

/** 纯数字时间戳 或 `2026-12-08 [12:30[:15]]` 日期串解析；无效返回 null。 */
export function parseDateOrTimestamp(s: string): { date: Date; ms: number; fromTs: boolean } | null {
  if (/^\d+$/.test(s)) {
    let ms: number;
    if (s.length === 10) {
      const v = Number(s);
      if (v < TS_SEC_MIN || v >= TS_SEC_MAX) {
        return null;
      }
      ms = v * 1000;
    } else if (s.length === 13) {
      const v = Number(s);
      if (v < TS_SEC_MIN * 1000 || v >= TS_SEC_MAX * 1000) {
        return null;
      }
      ms = v;
    } else {
      return null;
    }
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? null : { date, ms, fromTs: true };
  }
  const m = /^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:[ T](\d{1,2}):(\d{1,2})(?::(\d{1,2}))?)?$/.exec(s);
  if (!m) {
    return null;
  }
  const [, y, mo, d, h = "0", mi = "0", sec = "0"] = m;
  const year = Number(y);
  const month = Number(mo);
  const day = Number(d);
  const hour = Number(h);
  const minute = Number(mi);
  const second = Number(sec);
  if (month < 1 || month > 12 || day < 1 || day > 31 || hour > 23 || minute > 59 || second > 59) {
    return null;
  }
  const date = new Date(year, month - 1, day, hour, minute, second);
  // 组件回读校验：2026-02-30 会被 Date 滚动成 3 月，判为无效
  if (
    date.getFullYear() !== year ||
    date.getMonth() !== month - 1 ||
    date.getDate() !== day
  ) {
    return null;
  }
  return { date, ms: date.getTime(), fromTs: false };
}

function tryDateOrTimestamp(s: string): InlineAnswer | null {
  const parsed = parseDateOrTimestamp(s);
  if (!parsed) {
    return null;
  }
  const { date, ms, fromTs } = parsed;
  if (fromTs) {
    return {
      kind: "timestamp",
      value: formatDateTime(date),
      detail: `${MsOrSec(ms)} · ISO ${date.toISOString()}`,
    };
  }
  return {
    kind: "timestamp",
    value: String(Math.floor(ms / 1000)),
    detail: `${formatDateTime(date)} · ${ms}`,
  };
}

function MsOrSec(ms: number): string {
  return `Unix ${ms % 1000 === 0 ? Math.floor(ms / 1000) : ms}`;
}

/* ---------- 算式（安全递归下降求值，无 eval） ---------- */

/** 算式守卫：必须含至少一个运算符/括号（纯数字留给时间戳解析）；eE 为科学计数。 */
function tryCalc(s: string): InlineAnswer | null {
  if (!/[+\-*/%^()]/.test(s) || !/^[\d+\-*/%^().,\seE]+$/.test(s)) {
    return null;
  }
  // 形似日期的输入不按算式处理：2026-02-30 这类无效日期若落入减法会给出 1994 的误导答案；
  // 用户明确使用乘除等运算符（如 2026-12-08*2）时仍按算式计算
  if (/^\d{4}[-/.]\d{1,2}[-/.]\d{1,2}\b/.test(s) && !/[*%^(),]/.test(s)) {
    return null;
  }
  // 千分位逗号仅作数字分组（不支持函数调用语法）
  const src = s.replace(/(\d),(?=\d{3}(\D|$))/g, "$1");
  const tokens = tokenizeCalc(src);
  if (!tokens) {
    return null;
  }
  const result = evalTokens(tokens);
  if (result === null) {
    return null;
  }
  const value = formatNumber(result);
  if (!value) {
    return null;
  }
  return { kind: "calc", value, detail: `${s.replace(/\s+/g, " ")} = ${value}` };
}

type CalcToken = { type: "num"; value: number } | { type: "op"; op: string };

function tokenizeCalc(src: string): CalcToken[] | null {
  const tokens: CalcToken[] = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (c === " " || c === "\t") {
      i += 1;
      continue;
    }
    if (/[0-9.]/.test(c)) {
      const m = /^\d*\.?\d+(?:[eE][+-]?\d+)?/.exec(src.slice(i));
      if (!m || m[0] === ".") {
        return null;
      }
      const v = Number(m[0]);
      if (Number.isNaN(v)) {
        return null;
      }
      tokens.push({ type: "num", value: v });
      i += m[0].length;
      continue;
    }
    if ("+-*/%^()".includes(c)) {
      tokens.push({ type: "op", op: c });
      i += 1;
      continue;
    }
    return null;
  }
  return tokens.length > 0 ? tokens : null;
}

/** 递归下降：expr → term (± term)*；term → pow (×÷% pow)*；pow → unary (^ pow)?；unary → -unary | primary */
function evalTokens(tokens: CalcToken[]): number | null {
  let pos = 0;
  const peek = (): CalcToken | undefined => tokens[pos];

  function parsePrimary(): number | null {
    const tok = peek();
    if (!tok) {
      return null;
    }
    if (tok.type === "num") {
      pos += 1;
      return tok.value;
    }
    if (tok.type === "op" && tok.op === "(") {
      pos += 1;
      const v = parseExpr();
      const close = peek();
      if (v === null || !close || close.type !== "op" || close.op !== ")") {
        return null;
      }
      pos += 1;
      return v;
    }
    return null;
  }

  function parseUnary(): number | null {
    const tok = peek();
    if (tok && tok.type === "op" && (tok.op === "-" || tok.op === "+")) {
      pos += 1;
      const v = parseUnary();
      if (v === null) {
        return null;
      }
      return tok.op === "-" ? -v : v;
    }
    return parsePrimary();
  }

  function parsePow(): number | null {
    const base = parseUnary();
    if (base === null) {
      return null;
    }
    const tok = peek();
    if (tok && tok.type === "op" && tok.op === "^") {
      pos += 1;
      const exp = parsePow(); // 右结合：2^3^2 = 2^9
      if (exp === null) {
        return null;
      }
      return Math.pow(base, exp);
    }
    return base;
  }

  function parseTerm(): number | null {
    let left = parsePow();
    while (left !== null) {
      const tok = peek();
      if (!tok || tok.type !== "op" || !"*/%".includes(tok.op)) {
        break;
      }
      pos += 1;
      const right = parsePow();
      if (right === null) {
        return null;
      }
      if (tok.op === "*") {
        left *= right;
      } else if (tok.op === "/") {
        left /= right;
      } else {
        left %= right;
      }
    }
    return left;
  }

  function parseExpr(): number | null {
    let left = parseTerm();
    while (left !== null) {
      const tok = peek();
      if (!tok || tok.type !== "op" || (tok.op !== "+" && tok.op !== "-")) {
        break;
      }
      pos += 1;
      const right = parseTerm();
      if (right === null) {
        return null;
      }
      left = tok.op === "+" ? left + right : left - right;
    }
    return left;
  }

  const value = parseExpr();
  // 必须消费完全部 token（残留说明语法不完整，如 `1+`）
  if (value === null || pos !== tokens.length || !Number.isFinite(value)) {
    return null;
  }
  return value;
}

/* ---------- 单位换算 ---------- */

type UnitCategory = "length" | "mass" | "data" | "time" | "temp";

interface UnitDef {
  category: UnitCategory;
  /** 换算到基准单位的系数（温度不用，走非线性公式） */
  factor: number;
  /** 规范名（首个）+ 别名，查找时统一小写 */
  aliases: string[];
}

/** 单位表：长度(m) 质量(g) 数据(B，1024 进制) 时间(s)；温度非线性单独处理。 */
const UNITS: UnitDef[] = [
  { category: "length", factor: 0.001, aliases: ["mm", "millimeter"] },
  { category: "length", factor: 0.01, aliases: ["cm", "centimeter"] },
  { category: "length", factor: 1, aliases: ["m", "meter", "metre"] },
  { category: "length", factor: 1000, aliases: ["km", "kilometer", "kilometre"] },
  { category: "length", factor: 0.0254, aliases: ["in", "inch"] },
  { category: "length", factor: 0.3048, aliases: ["ft", "foot", "feet"] },
  { category: "length", factor: 0.9144, aliases: ["yd", "yard"] },
  { category: "length", factor: 1609.344, aliases: ["mi", "mile"] },
  { category: "mass", factor: 0.001, aliases: ["mg"] },
  { category: "mass", factor: 1, aliases: ["g", "gram"] },
  { category: "mass", factor: 1000, aliases: ["kg", "kilogram"] },
  { category: "mass", factor: 1e6, aliases: ["t", "tonne", "ton"] },
  { category: "mass", factor: 28.349523125, aliases: ["oz", "ounce"] },
  { category: "mass", factor: 453.59237, aliases: ["lb", "lbs", "pound"] },
  { category: "data", factor: 1, aliases: ["b", "byte"] },
  { category: "data", factor: 1024, aliases: ["kb"] },
  { category: "data", factor: 1024 ** 2, aliases: ["mb"] },
  { category: "data", factor: 1024 ** 3, aliases: ["gb"] },
  { category: "data", factor: 1024 ** 4, aliases: ["tb"] },
  { category: "data", factor: 1024 ** 5, aliases: ["pb"] },
  { category: "time", factor: 0.001, aliases: ["ms", "millisecond"] },
  { category: "time", factor: 1, aliases: ["s", "sec", "second"] },
  { category: "time", factor: 60, aliases: ["min", "minute"] },
  { category: "time", factor: 3600, aliases: ["h", "hr", "hour"] },
  { category: "time", factor: 86400, aliases: ["d", "day"] },
  { category: "time", factor: 604800, aliases: ["wk", "week"] },
  { category: "temp", factor: 0, aliases: ["c", "celsius"] },
  { category: "temp", factor: 0, aliases: ["f", "fahrenheit"] },
  { category: "temp", factor: 0, aliases: ["k", "kelvin"] },
];

const UNIT_LOOKUP: Map<string, UnitDef> = new Map();
for (const u of UNITS) {
  for (const a of u.aliases) {
    UNIT_LOOKUP.set(a, u);
  }
}

function convertTemp(v: number, from: string, to: string): number {
  const c = from === "f" ? ((v - 32) * 5) / 9 : from === "k" ? v - 273.15 : v;
  return to === "f" ? (c * 9) / 5 + 32 : to === "k" ? c + 273.15 : c;
}

/** `10km to mi` / `1.5GB in MB` / `100f -> c` 形式的显式换算。 */
function tryConvert(s: string): InlineAnswer | null {
  const m = /^(-?\d+(?:\.\d+)?)\s*([a-zA-Z]+)\s*(?:->|=>|→|to|in|=)\s*([a-zA-Z]+)$/i.exec(s);
  if (!m) {
    return null;
  }
  const value = Number(m[1]);
  const from = UNIT_LOOKUP.get(m[2].toLowerCase());
  const to = UNIT_LOOKUP.get(m[3].toLowerCase());
  if (!from || !to || from.category !== to.category) {
    return null;
  }
  let result: number;
  if (from.category === "temp") {
    result = convertTemp(value, m[2].toLowerCase(), m[3].toLowerCase());
  } else {
    result = (value * from.factor) / to.factor;
  }
  const formatted = formatNumber(result);
  if (!formatted) {
    return null;
  }
  return {
    kind: "convert",
    value: `${formatted} ${m[3].toLowerCase()}`,
    detail: `${formatNumber(value)} ${m[2].toLowerCase()} = ${formatted} ${m[3].toLowerCase()}`,
  };
}

/* ---------- 颜色 ---------- */

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  let h = 0;
  let s = 0;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    if (max === rn) {
      h = (gn - bn) / d + (gn < bn ? 6 : 0);
    } else if (max === gn) {
      h = (bn - rn) / d + 2;
    } else {
      h = (rn - gn) / d + 4;
    }
    h *= 60;
  }
  return [Math.round(h), Math.round(s * 100), Math.round(l * 100)];
}

/** `#f60` / `#ff6a1a` 十六进制颜色。 */
function tryColor(s: string): InlineAnswer | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(s);
  if (!m) {
    return null;
  }
  const hex = m[1];
  const rgb =
    hex.length === 3
      ? [parseInt(hex[0] + hex[0], 16), parseInt(hex[1] + hex[1], 16), parseInt(hex[2] + hex[2], 16)]
      : [parseInt(hex.slice(0, 2), 16), parseInt(hex.slice(2, 4), 16), parseInt(hex.slice(4, 6), 16)];
  const value = `#${rgb.map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase()}`;
  const [h, sat, l] = rgbToHsl(rgb[0], rgb[1], rgb[2]);
  return {
    kind: "color",
    value,
    detail: `RGB ${rgb.join(", ")} · HSL ${h}°, ${sat}%, ${l}%`,
    swatch: value,
  };
}
