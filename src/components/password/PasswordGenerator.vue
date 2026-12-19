<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { MagicStick, RefreshRight } from "@element-plus/icons-vue";

const emit = defineEmits<{ use: [password: string] }>();
const { t } = useI18n();

/** 密码生成器（纯前端，crypto.getRandomValues 拒绝采样保证均匀）。
 *  ElPopover 触发按钮放在编辑对话框密码字段旁，生成后「使用」回填并关闭。 */

const CHAR_LOWER = "abcdefghijklmnopqrstuvwxyz";
const CHAR_UPPER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const CHAR_DIGITS = "0123456789";
const CHAR_SYMBOLS = "!@#$%^&*()-_=+[]{};:,.?/~";
/** 易混淆字符（勾选排除时从各字符集中剔除） */
const AMBIGUOUS = new Set("0O1lI|");

const length = ref(16);
const useLower = ref(true);
const useUpper = ref(true);
const useDigits = ref(true);
const useSymbols = ref(true);
const excludeAmbiguous = ref(true);
const generated = ref("");

const pool = computed(() => {
  let chars = "";
  if (useLower.value) chars += CHAR_LOWER;
  if (useUpper.value) chars += CHAR_UPPER;
  if (useDigits.value) chars += CHAR_DIGITS;
  if (useSymbols.value) chars += CHAR_SYMBOLS;
  if (excludeAmbiguous.value) {
    chars = [...chars].filter((c) => !AMBIGUOUS.has(c)).join("");
  }
  return chars;
});

/** 均匀随机 [0, max)：拒绝采样丢弃会造成取模偏差的尾部字节 */
function randomIndex(max: number): number {
  const limit = Math.floor(256 / max) * max;
  const buf = new Uint8Array(1);
  let v = 0;
  do {
    crypto.getRandomValues(buf);
    v = buf[0];
  } while (v >= limit);
  return v % max;
}

function generate() {
  if (!pool.value) {
    generated.value = "";
    return;
  }
  const chars = [...pool.value];
  let out = "";
  for (let i = 0; i < length.value; i += 1) {
    out += chars[randomIndex(chars.length)];
  }
  generated.value = out;
}

watch(pool, generate, { immediate: true });
watch(length, generate);

function usePassword() {
  if (generated.value) {
    emit("use", generated.value);
  }
}
</script>

<template>
  <el-popover placement="bottom" :width="290" trigger="click" :teleported="false">
    <template #reference>
      <el-tooltip
        :content="t('passwords.genTitle')"
        placement="bottom"
        :show-after="300"
        :teleported="false"
        effect="light"
        popper-class="dp-tip"
      >
        <el-button size="small" text class="!p-0" :icon="MagicStick" />
      </el-tooltip>
    </template>
    <div class="flex flex-col gap-2">
      <div class="text-[11.5px] font-medium text-dp-primary">{{ t("passwords.genTitle") }}</div>
      <div class="flex items-center gap-2">
        <span class="w-[46px] shrink-0 text-[10.5px] text-dp-secondary">{{ t("passwords.genLength") }}</span>
        <el-slider v-model="length" :min="8" :max="64" :step="1" size="small" class="flex-1" :teleported="false" />
        <span class="w-[18px] shrink-0 text-right text-[10.5px] text-dp-primary tabular-nums">{{ length }}</span>
      </div>
      <div class="grid grid-cols-2 gap-x-2 gap-y-1">
        <el-checkbox v-model="useLower" size="small" class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0">
          {{ t("passwords.genLower") }}
        </el-checkbox>
        <el-checkbox v-model="useUpper" size="small" class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0">
          {{ t("passwords.genUpper") }}
        </el-checkbox>
        <el-checkbox v-model="useDigits" size="small" class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0">
          {{ t("passwords.genDigits") }}
        </el-checkbox>
        <el-checkbox v-model="useSymbols" size="small" class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0">
          {{ t("passwords.genSymbols") }}
        </el-checkbox>
      </div>
      <el-checkbox v-model="excludeAmbiguous" size="small" class="!h-[18px] [&_.el-checkbox\_\_label]:text-[10.5px] [&_.el-checkbox\_\_label]:!p-0">
        {{ t("passwords.genExclude") }}
      </el-checkbox>
      <div
        class="min-h-[30px] px-2 py-1 rounded-md bg-dp-btn-bg border border-dp-divider text-[11.5px] leading-[18px] text-dp-primary break-all select-text"
        :class="pool ? '' : '!text-[var(--el-color-danger,#f56c6c)]'"
      >
        {{ pool ? generated : t("passwords.genNeedOne") }}
      </div>
      <div class="flex items-center gap-1.5">
        <el-button size="small" class="flex-1" :icon="RefreshRight" @click="generate">
          {{ t("passwords.genRegenerate") }}
        </el-button>
        <el-button size="small" type="primary" class="flex-1" :disabled="!pool" @click="usePassword">
          {{ t("passwords.genUse") }}
        </el-button>
      </div>
    </div>
  </el-popover>
</template>
