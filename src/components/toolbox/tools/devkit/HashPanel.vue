<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { CircleCheck, DocumentCopy, FolderOpened } from "@element-plus/icons-vue";
import { open } from "@tauri-apps/plugin-dialog";
import { copyToClipboard } from "@/api/clipboard";
import { hashFile } from "@/api/toolbox";
import type { FileHashes } from "@/types";

/**
 * 生成与转换「哈希校验」面板：选择文件流式计算 MD5/SHA-1/SHA-256/BLAKE3
 * （Rust 一次遍历算全），支持粘贴期望值自动比对（下载完整性校验场景）。
 */
const { t } = useI18n();

const hashing = ref(false);
const fileName = ref("");
const hashes = ref<FileHashes | null>(null);

const hashRows = computed(() => {
  const h = hashes.value;
  if (!h) {
    return [];
  }
  return [
    { algo: "MD5", value: h.md5 },
    { algo: "SHA-1", value: h.sha1 },
    { algo: "SHA-256", value: h.sha256 },
    { algo: "BLAKE3", value: h.blake3 },
  ];
});

/** 期望值（自动比对，忽略大小写与空白） */
const expected = ref("");
const expectedNorm = computed(() => expected.value.trim().toLowerCase().replace(/\s+/g, ""));

const matchAlgo = computed(() => {
  const want = expectedNorm.value;
  if (!want) {
    return null;
  }
  const row = hashRows.value.find((r) => r.value === want);
  return row ? row.algo : null;
});

/** 人类可读文件大小 */
function humanSize(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes;
  let i = -1;
  do {
    v /= 1024;
    i += 1;
  } while (v >= 1024 && i < units.length - 1);
  return `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
}

async function chooseFile() {
  const picked = await open({ multiple: false, directory: false });
  if (typeof picked !== "string") {
    return;
  }
  hashing.value = true;
  hashes.value = null;
  fileName.value = picked.split(/[\\/]/).pop() || picked;
  try {
    hashes.value = await hashFile(picked);
  } catch (err) {
    ElMessage.error(t("toolbox.tools.hash.fail", { err: String(err) }));
    fileName.value = "";
  } finally {
    hashing.value = false;
  }
}

async function copyHash(value: string) {
  await copyToClipboard(value);
  ElMessage.success(t("toolbox.tools.hash.copied"));
}
</script>

<template>
  <div class="px-2.5 pb-2">
    <div
      class="flex flex-col items-center justify-center gap-2 py-6 mb-2.5 border border-dashed rounded-xl cursor-pointer transition-colors"
      :class="hashing ? 'border-dp-accent opacity-70' : 'border-dp-card-border hover:border-dp-accent'"
      @click="chooseFile()"
    >
      <el-icon :size="24" class="text-dp-tertiary"><FolderOpened /></el-icon>
      <span class="text-[11.5px] text-dp-muted">{{ t("toolbox.tools.hash.choose") }}</span>
    </div>

    <template v-if="hashing">
      <div class="py-6 text-center text-[11.5px] text-dp-tertiary">
        {{ t("toolbox.tools.hash.calculating") }}
      </div>
    </template>

    <template v-else-if="hashes">
      <div class="flex items-baseline gap-2 mb-2.5">
        <span class="text-[12px] text-dp-primary font-medium truncate">{{ fileName }}</span>
        <span class="text-[10.5px] text-dp-tertiary shrink-0">{{ humanSize(hashes.size) }}</span>
      </div>

      <div
        v-for="row in hashRows"
        :key="row.algo"
        class="flex items-center gap-2 px-2.5 py-2 mb-1.5 rounded-lg bg-dp-card-bg border border-dp-card-border"
      >
        <span class="w-[52px] shrink-0 text-[10px] font-semibold text-dp-muted uppercase">{{ row.algo }}</span>
        <span class="flex-1 min-w-0 font-mono text-[11px] text-dp-primary truncate">{{ row.value }}</span>
        <el-icon v-if="matchAlgo === row.algo" :size="14" class="text-[#67c23a] shrink-0"><CircleCheck /></el-icon>
        <button
          type="button"
          class="shrink-0 text-dp-tertiary cursor-pointer hover:text-dp-accent transition-colors"
          :title="t('toolbox.tools.hash.copy')"
          @click="copyHash(row.value)"
        >
          <el-icon :size="14"><DocumentCopy /></el-icon>
        </button>
      </div>

      <el-input
        v-model="expected"
        :placeholder="t('toolbox.tools.hash.expectedPh')"
        clearable
        class="mt-1"
      >
        <template #prefix>
          <el-icon><CircleCheck /></el-icon>
        </template>
      </el-input>
      <div v-if="expectedNorm" class="mt-1.5 text-[11px]" :class="matchAlgo ? 'text-[#67c23a]' : 'text-[#f56c6c]'">
        {{ matchAlgo ? t("toolbox.tools.hash.match", { algo: matchAlgo }) : t("toolbox.tools.hash.mismatch") }}
      </div>
    </template>
  </div>
</template>
