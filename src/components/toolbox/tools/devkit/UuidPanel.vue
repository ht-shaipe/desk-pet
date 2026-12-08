<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { DocumentCopy, RefreshRight } from "@element-plus/icons-vue";
import { copyToClipboard } from "@/api/clipboard";

/**
 * 生成与转换「UUID 生成」面板：v4 随机 / v7 时间戳有序（毫秒精度前缀）批量生成，
 * 大小写/连字符/花括号格式化。
 */
const { t } = useI18n();

type UuidVersion = "v4" | "v7";

const version = ref<UuidVersion>("v4");
const count = ref(5);
const uppercase = ref(false);
const hyphens = ref(true);
const braces = ref(false);
const uuids = ref<string[]>([]);

/** 字节 → 8-4-4-4-12 连字符串 */
function formatBytes(bytes: Uint8Array): string {
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** v4：全随机（getRandomValues，不依赖仅 secure context 可用的 crypto.randomUUID） */
function uuidV4(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
  bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 变体
  return formatBytes(bytes);
}

/** v7：48bit 毫秒时间戳前缀 + 随机位（RFC 9562）；跨毫秒天然有序（同毫秒内无顺序保证），适合做索引友好的主键 */
function uuidV7(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  const ts = Date.now();
  bytes[0] = Math.floor(ts / 2 ** 40) & 0xff;
  bytes[1] = Math.floor(ts / 2 ** 32) & 0xff;
  bytes[2] = Math.floor(ts / 2 ** 24) & 0xff;
  bytes[3] = Math.floor(ts / 2 ** 16) & 0xff;
  bytes[4] = Math.floor(ts / 2 ** 8) & 0xff;
  bytes[5] = ts & 0xff;
  bytes[6] = (bytes[6] & 0x0f) | 0x70; // version 7
  bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 变体
  return formatBytes(bytes);
}

function formatUuid(raw: string): string {
  let out = hyphens.value ? raw : raw.replace(/-/g, "");
  if (uppercase.value) {
    out = out.toUpperCase();
  }
  if (braces.value) {
    out = `{${out}}`;
  }
  return out;
}

const formatted = computed(() => uuids.value.map(formatUuid));

function generate() {
  const gen = version.value === "v4" ? uuidV4 : uuidV7;
  uuids.value = Array.from({ length: count.value }, () => gen());
}

async function copyOne(value: string) {
  await copyToClipboard(value);
  ElMessage.success(t("toolbox.tools.uuid.copied"));
}

async function copyAll() {
  await copyToClipboard(formatted.value.join("\n"));
  ElMessage.success(t("toolbox.tools.uuid.copied"));
}
</script>

<template>
  <div class="px-2.5 pb-2">
    <!-- 版本 + 数量 -->
    <div class="flex items-center gap-3 mb-2.5">
      <el-radio-group v-model="version" size="small">
        <el-radio-button value="v4">UUID v4</el-radio-button>
        <el-radio-button value="v7">UUID v7</el-radio-button>
      </el-radio-group>
      <span class="text-[11.5px] text-dp-muted shrink-0">{{ t("toolbox.tools.uuid.count") }}</span>
      <el-input-number v-model="count" :min="1" :max="20" size="small" />
    </div>

    <!-- 格式选项 -->
    <div class="flex flex-wrap items-center gap-4 mb-2.5 px-2.5 py-2 rounded-lg bg-dp-card-bg border border-dp-card-border">
      <el-checkbox v-model="hyphens" size="small">{{ t("toolbox.tools.uuid.hyphens") }}</el-checkbox>
      <el-checkbox v-model="uppercase" size="small">{{ t("toolbox.tools.uuid.uppercase") }}</el-checkbox>
      <el-checkbox v-model="braces" size="small">{{ t("toolbox.tools.uuid.braces") }}</el-checkbox>
    </div>

    <div class="flex gap-2 mb-2.5">
      <el-button type="primary" size="small" :icon="RefreshRight" @click="generate">
        {{ t("toolbox.tools.uuid.generate") }}
      </el-button>
      <el-button v-if="formatted.length > 1" size="small" :icon="DocumentCopy" @click="copyAll">
        {{ t("toolbox.tools.uuid.copyAll") }}
      </el-button>
    </div>

    <div
      v-for="(value, i) in formatted"
      :key="i"
      class="flex items-center gap-2 px-2.5 py-2 mb-1.5 rounded-lg bg-dp-card-bg border border-dp-card-border group"
    >
      <span class="w-[30px] shrink-0 text-[10px] font-semibold text-dp-muted uppercase">{{ version }}</span>
      <span class="flex-1 min-w-0 font-mono text-[11.5px] text-dp-primary break-all">{{ value }}</span>
      <button
        type="button"
        class="shrink-0 text-dp-tertiary cursor-pointer opacity-0 group-hover:opacity-100 transition-all hover:text-dp-accent"
        :title="t('toolbox.tools.uuid.copy')"
        @click="copyOne(value)"
      >
        <el-icon :size="14"><DocumentCopy /></el-icon>
      </button>
    </div>
  </div>
</template>
