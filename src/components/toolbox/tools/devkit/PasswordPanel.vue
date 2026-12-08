<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { DocumentCopy, RefreshRight } from "@element-plus/icons-vue";
import { copyToClipboard } from "@/api/clipboard";

/**
 * 生成与转换「密码生成」面板：长度/字符集可配（crypto.getRandomValues 随机），
 * 批量生成、熵值强度提示、排除易混淆字符。
 */
const { t } = useI18n();

const length = ref(16);
const useLower = ref(true);
const useUpper = ref(true);
const useDigits = ref(true);
const useSymbols = ref(false);
const excludeAmbiguous = ref(false);
const count = ref(5);
const passwords = ref<string[]>([]);

const LOWER = "abcdefghijklmnopqrstuvwxyz";
const UPPER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS = "0123456789";
const SYMBOLS = "!@#$%^&*()-_=+[]{};:,.<>?/~";
/** 易混淆字符：0O1lI|`' */
const AMBIGUOUS = new Set("0O1lI|`'".split(""));

const pool = computed(() => {
  let p = "";
  if (useLower.value) {
    p += LOWER;
  }
  if (useUpper.value) {
    p += UPPER;
  }
  if (useDigits.value) {
    p += DIGITS;
  }
  if (useSymbols.value) {
    p += SYMBOLS;
  }
  if (excludeAmbiguous.value) {
    p = p
      .split("")
      .filter((c) => !AMBIGUOUS.has(c))
      .join("");
  }
  return p;
});

/** 香农熵估计：length * log2(pool 大小) */
const entropyBits = computed(() =>
  pool.value.length > 1 ? Math.round(length.value * Math.log2(pool.value.length)) : 0,
);

const strength = computed(() => {
  const bits = entropyBits.value;
  if (bits >= 90) {
    return { level: 3, color: "#67c23a" };
  }
  if (bits >= 60) {
    return { level: 2, color: "#e6a23c" };
  }
  return { level: 1, color: "#f56c6c" };
});

function generateOne(): string {
  const rand = new Uint32Array(length.value);
  crypto.getRandomValues(rand);
  let out = "";
  for (let i = 0; i < length.value; i += 1) {
    out += pool.value[rand[i] % pool.value.length];
  }
  return out;
}

function generate() {
  if (!pool.value) {
    ElMessage.warning(t("toolbox.tools.password.emptyWarn"));
    passwords.value = [];
    return;
  }
  passwords.value = Array.from({ length: count.value }, () => generateOne());
}

async function copyOne(pwd: string) {
  await copyToClipboard(pwd);
  ElMessage.success(t("toolbox.tools.password.copied"));
}

async function copyAll() {
  await copyToClipboard(passwords.value.join("\n"));
  ElMessage.success(t("toolbox.tools.password.copied"));
}
</script>

<template>
  <div class="px-2.5 pb-2">
    <!-- 长度 + 数量 -->
    <div class="flex items-center gap-4 mb-1.5">
      <span class="text-[11.5px] text-dp-muted shrink-0">{{ t("toolbox.tools.password.length") }}</span>
      <el-slider v-model="length" :min="4" :max="64" :show-input="true" :show-input-controls="false" size="small" class="flex-1" />
    </div>
    <div class="flex items-center gap-3 mb-2.5">
      <span class="text-[11.5px] text-dp-muted shrink-0">{{ t("toolbox.tools.password.count") }}</span>
      <el-input-number v-model="count" :min="1" :max="10" size="small" />
      <span
        class="ml-auto text-[11px] px-1.5 py-0.5 rounded-md"
        :style="{ color: strength.color, background: 'color-mix(in srgb, currentColor 12%, transparent)' }"
      >
        {{ t("toolbox.tools.password.entropy", { bits: entropyBits }) }}
      </span>
    </div>

    <!-- 字符集 -->
    <div class="flex flex-col gap-1.5 mb-2.5 px-2.5 py-2 rounded-lg bg-dp-card-bg border border-dp-card-border">
      <el-checkbox v-model="useLower" size="small">{{ t("toolbox.tools.password.lower") }}</el-checkbox>
      <el-checkbox v-model="useUpper" size="small">{{ t("toolbox.tools.password.upper") }}</el-checkbox>
      <el-checkbox v-model="useDigits" size="small">{{ t("toolbox.tools.password.digits") }}</el-checkbox>
      <el-checkbox v-model="useSymbols" size="small">{{ t("toolbox.tools.password.symbols") }}</el-checkbox>
      <el-checkbox v-model="excludeAmbiguous" size="small">{{ t("toolbox.tools.password.excludeAmbiguous") }}</el-checkbox>
    </div>

    <!-- 强度条 -->
    <div class="flex gap-1 mb-2.5">
      <span
        v-for="i in 3"
        :key="i"
        class="h-[3px] flex-1 rounded-full transition-colors"
        :style="{ background: i <= strength.level && passwords.length > 0 ? strength.color : 'var(--dp-divider)' }"
      />
    </div>

    <div class="flex gap-2 mb-2.5">
      <el-button type="primary" size="small" :icon="RefreshRight" @click="generate">
        {{ t("toolbox.tools.password.generate") }}
      </el-button>
      <el-button v-if="passwords.length > 1" size="small" :icon="DocumentCopy" @click="copyAll">
        {{ t("toolbox.tools.password.copyAll") }}
      </el-button>
    </div>

    <div
      v-for="(pwd, i) in passwords"
      :key="i"
      class="flex items-center gap-2 px-2.5 py-2 mb-1.5 rounded-lg bg-dp-card-bg border border-dp-card-border group"
    >
      <span class="flex-1 min-w-0 font-mono text-[11.5px] text-dp-primary break-all">{{ pwd }}</span>
      <button
        type="button"
        class="shrink-0 text-dp-tertiary cursor-pointer opacity-0 group-hover:opacity-100 transition-all hover:text-dp-accent"
        :title="t('toolbox.tools.password.copy')"
        @click="copyOne(pwd)"
      >
        <el-icon :size="14"><DocumentCopy /></el-icon>
      </button>
    </div>
  </div>
</template>
