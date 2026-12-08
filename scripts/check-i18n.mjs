#!/usr/bin/env node
// i18n 键位对齐检查（借鉴 Arke 的 source checks：把 AGENTS.md 里的约定变成机器可执行）。
//
// 规则：src/i18n/zh-CN.ts 与 src/i18n/en.ts flat 后键位集合必须完全相等。
// 两个文件都是 `export default { ... }` 嵌套对象字面量，本脚本用轻量词法器
// 提取键路径（跳过字符串内容与注释），不引入 TS 编译依赖。
//
// 用法：node scripts/check-i18n.mjs（或 npm run check:i18n）
// 退出码：0 = 对齐；1 = 有缺失键或文件解析失败。

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const FILES = [
  ["zh-CN", join(root, "src/i18n/zh-CN.ts")],
  ["en", join(root, "src/i18n/en.ts")],
];

/**
 * 从 `export default { ... }` 风格的 TS 对象字面量中提取 flat 键路径。
 * 词法层面跳过注释与字符串内容（值里的 `{err}` 占位符、引号等不会干扰括号配对）。
 * 'key:' 后跟字符串（或数字/布尔）即叶子；后跟 '{' 即嵌套对象，不入结果。
 */
function extractKeys(source) {
  const keys = [];
  const stack = []; // 各层对象的 key 前缀；stack[0] 是根对象占位
  let currentKey = "";
  let inKey = true; // 当前 token 处于 key 位置还是 value 位置
  let i = 0;

  while (i < source.length) {
    const c = source[i];
    if (c === "/" && source[i + 1] === "/") {
      while (i < source.length && source[i] !== "\n") i++;
      continue;
    }
    if (c === "/" && source[i + 1] === "*") {
      i += 2;
      while (i < source.length && !(source[i] === "*" && source[i + 1] === "/")) i++;
      i += 2;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") {
      const quote = c;
      i++;
      while (i < source.length && source[i] !== quote) {
        if (source[i] === "\\") i++;
        i++;
      }
      i++;
      continue;
    }
    if (c === "{") {
      stack.push(currentKey || "?"); // 根对象 currentKey 为空，用 '?' 占位
      currentKey = "";
      inKey = true;
      i++;
      continue;
    }
    if (c === "}") {
      stack.pop();
      currentKey = "";
      inKey = true;
      i++;
      continue;
    }
    if (c === ":") {
      // currentKey 是刚收集完的 key；向前看跳过空白，'{' 为嵌套对象，其余为叶子
      let j = i + 1;
      while (j < source.length && /\s/.test(source[j])) j++;
      if (source[j] !== "{") {
        const path = [...stack.slice(1), currentKey].filter(Boolean).join(".");
        keys.push(path);
      }
      inKey = false;
      i++;
      continue;
    }
    if (c === ",") {
      currentKey = "";
      inKey = true;
      i++;
      continue;
    }
    if (/\S/.test(c) && inKey) currentKey += c;
    i++;
  }
  return keys;
}

function fail(msg) {
  console.error(`[check-i18n] ${msg}`);
  process.exit(1);
}

const results = [];
for (const [locale, path] of FILES) {
  let source;
  try {
    source = readFileSync(path, "utf8");
  } catch {
    fail(`无法读取 ${path}`);
  }
  const keys = extractKeys(source);
  if (keys.length === 0) fail(`${path} 未解析出任何键，文件格式可能已变化`);
  results.push([locale, path, new Set(keys)]);
}

const [zhLocale, zhPath, zhKeys] = results[0];
const [enLocale, enPath, enKeys] = results[1];

const missingInEn = [...zhKeys].filter((k) => !enKeys.has(k));
const missingInZh = [...enKeys].filter((k) => !zhKeys.has(k));

if (missingInEn.length === 0 && missingInZh.length === 0) {
  console.log(`[check-i18n] OK：${zhLocale} 与 ${enLocale} 键位完全对齐（${zhKeys.size} 个键）`);
  process.exit(0);
}

console.error("[check-i18n] 键位不对齐：");
if (missingInEn.length > 0) {
  console.error(`  仅存在于 ${zhLocale}（${zhPath}），缺失于 ${enLocale}：`);
  for (const k of missingInEn.sort()) console.error(`    - ${k}`);
}
if (missingInZh.length > 0) {
  console.error(`  仅存在于 ${enLocale}（${enPath}），缺失于 ${zhLocale}：`);
  for (const k of missingInZh.sort()) console.error(`    - ${k}`);
}
process.exit(1);
