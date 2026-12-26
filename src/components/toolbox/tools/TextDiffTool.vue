<script setup lang="ts">
import { useUiStore } from "@/stores/ui";

const ui = useUiStore();
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { Switch } from "@element-plus/icons-vue";
import { textDiffOpen } from "@/api/toolbox";

const { t } = useI18n();

const opening = ref(false);

async function openWindow() {
  opening.value = true;
  try {
    await textDiffOpen();
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    opening.value = false;
  }
}
</script>

<template>
  <div class="view-root">
    <el-scrollbar class="view-scroll">
      <div class="p-2.5 bg-dp-card-bg border border-dp-card-border rounded-[10px]">
        <div class="text-xs text-dp-muted leading-[1.7]">
          {{ t("toolbox.tools.textdiff.intro") }}
        </div>
        <el-button
          type="primary"
          size="small"
          class="mt-2.5 w-full"
          :loading="opening"
          :icon="Switch"
          @click="openWindow"
        >
          {{ t("toolbox.tools.textdiff.open") }}
        </el-button>
      </div>
    </el-scrollbar>
  </div>
</template>
