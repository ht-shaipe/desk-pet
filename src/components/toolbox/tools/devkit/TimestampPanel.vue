<script setup lang="ts">
import { computed, onActivated, onDeactivated, onMounted, onUnmounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { DocumentCopy } from "@element-plus/icons-vue";
import { copyToClipboard } from "@/api/clipboard";
import { formatDateTime, parseDateOrTimestamp } from "@/lib/inlineAnswer";

/**
 * 生成与转换「时间戳转换」面板：Unix 时间戳 ↔ 日期时间双向互转（自动识别秒/毫秒），
 * 附实时时钟与相对时间（Intl.RelativeTimeFormat 本地化）。
 */
const { t, locale } = useI18n();

/* ---------- 实时时钟 ---------- */

const now = ref(new Date());
let clockTimer: number | undefined;

function startClock(): void {
  if (clockTimer === undefined) {
    clockTimer = window.setInterval(() => {
      now.value = new Date();
    }, 1000);
  }
}

function stopClock(): void {
  window.clearInterval(clockTimer);
  clockTimer = undefined;
}

/* KeepAlive 缓存下切走只触发 deactivated，须停表避免后台空转 */
onMounted(startClock);
onActivated(startClock);
onDeactivated(stopClock);
onUnmounted(stopClock);

const nowSec = computed(() => Math.floor(now.value.getTime() / 1000));

/* ---------- 时间戳 → 日期 ---------- */

const tsInput = ref("");

const tsParsed = computed(() => {
  const s = tsInput.value.trim();
  if (!s || !/^\d+$/.test(s)) {
    return null;
  }
  const ms =
    s.length === 13
      ? Number(s)
      : s.length === 10
        ? Number(s) * 1000
        : null;
  if (ms === null) {
    return null;
  }
  const date = new Date(ms);
  return Number.isNaN(date.getTime()) ? null : { date, ms };
});

/** 相对时间：分钟/小时/天三档（Intl 本地化，无需 i18n 键） */
function relative(targetMs: number): string {
  const diffSec = Math.round((targetMs - now.value.getTime()) / 1000);
  const rtf = new Intl.RelativeTimeFormat(String(locale.value), { numeric: "auto" });
  const abs = Math.abs(diffSec);
  if (abs < 3600) {
    return rtf.format(Math.round(diffSec / 60), "minute");
  }
  if (abs < 86400) {
    return rtf.format(Math.round(diffSec / 3600), "hour");
  }
  return rtf.format(Math.round(diffSec / 86400), "day");
}

/* ---------- 日期 → 时间戳 ---------- */

const dateInput = ref("");

const dateParsed = computed(() => {
  const s = dateInput.value.trim();
  if (!s) {
    return null;
  }
  return parseDateOrTimestamp(s);
});

/* ---------- 复制 ---------- */

async function copy(value: string) {
  await copyToClipboard(value);
  ElMessage.success(t("toolbox.tools.timestamp.copied"));
}
</script>

<template>
  <div class="px-2.5 pb-2">
    <!-- 实时时钟 -->
    <div class="flex items-center gap-3 px-2.5 py-2.5 mb-2.5 rounded-xl bg-dp-card-bg border border-dp-card-border">
      <span class="font-mono text-[15px] text-dp-primary font-semibold tabular-nums">{{ formatDateTime(now) }}</span>
      <button
        type="button"
        class="ml-auto shrink-0 text-dp-tertiary cursor-pointer hover:text-dp-accent transition-colors"
        :title="t('toolbox.tools.timestamp.copy')"
        @click="copy(String(nowSec))"
      >
        <el-icon :size="14"><DocumentCopy /></el-icon>
      </button>
    </div>

    <!-- 时间戳 → 日期 -->
    <div class="text-[11px] text-dp-muted mb-1.5">{{ t("toolbox.tools.timestamp.tsToDate") }}</div>
    <el-input
      v-model="tsInput"
      :placeholder="t('toolbox.tools.timestamp.tsInputPh')"
      clearable
      class="mb-2"
    />
    <template v-if="tsInput.trim() && tsParsed">
      <div class="px-2.5 py-2 mb-2.5 rounded-lg bg-dp-card-bg border border-dp-card-border">
        <div class="flex items-center gap-2 mb-1.5">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">{{ t("toolbox.tools.timestamp.local") }}</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary">{{ formatDateTime(tsParsed.date) }}</span>
        </div>
        <div class="flex items-center gap-2 mb-1.5">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">UTC</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary">{{ formatDateTime(new Date(tsParsed.ms + tsParsed.date.getTimezoneOffset() * 60000)) }}</span>
        </div>
        <div class="flex items-center gap-2 mb-1.5">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">ISO 8601</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary truncate">{{ tsParsed.date.toISOString() }}</span>
        </div>
        <div class="flex items-center gap-2">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">{{ t("toolbox.tools.timestamp.relative") }}</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary">{{ relative(tsParsed.ms) }}</span>
        </div>
      </div>
    </template>
    <div v-else-if="tsInput.trim()" class="text-[11px] text-[#f56c6c] mb-2.5">
      {{ t("toolbox.tools.timestamp.invalidTs") }}
    </div>

    <!-- 日期 → 时间戳 -->
    <div class="text-[11px] text-dp-muted mb-1.5">{{ t("toolbox.tools.timestamp.dateToTs") }}</div>
    <el-input
      v-model="dateInput"
      :placeholder="t('toolbox.tools.timestamp.dateInputPh')"
      clearable
      class="mb-2"
    />
    <template v-if="dateInput.trim() && dateParsed">
      <div class="px-2.5 py-2 mb-2.5 rounded-lg bg-dp-card-bg border border-dp-card-border">
        <div class="flex items-center gap-2 mb-1.5">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">{{ t("toolbox.tools.timestamp.sec") }}</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary">{{ Math.floor(dateParsed.ms / 1000) }}</span>
          <button
            type="button"
            class="shrink-0 text-dp-tertiary cursor-pointer hover:text-dp-accent transition-colors"
            :title="t('toolbox.tools.timestamp.copy')"
            @click="copy(String(Math.floor(dateParsed.ms / 1000)))"
          >
            <el-icon :size="13"><DocumentCopy /></el-icon>
          </button>
        </div>
        <div class="flex items-center gap-2">
          <span class="w-[72px] shrink-0 text-[10px] text-dp-tertiary uppercase">{{ t("toolbox.tools.timestamp.ms") }}</span>
          <span class="flex-1 font-mono text-[11.5px] text-dp-primary">{{ dateParsed.ms }}</span>
          <button
            type="button"
            class="shrink-0 text-dp-tertiary cursor-pointer hover:text-dp-accent transition-colors"
            :title="t('toolbox.tools.timestamp.copy')"
            @click="copy(String(dateParsed.ms))"
          >
            <el-icon :size="13"><DocumentCopy /></el-icon>
          </button>
        </div>
      </div>
    </template>
    <div v-else-if="dateInput.trim()" class="text-[11px] text-[#f56c6c] mb-2.5">
      {{ t("toolbox.tools.timestamp.invalidDate") }}
    </div>
  </div>
</template>
