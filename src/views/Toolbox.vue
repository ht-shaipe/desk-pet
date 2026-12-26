<script setup lang="ts">
import { ElMessage } from "element-plus";
import { docsOpen } from "@/api/docs";
import { httpOpen, mediaOpen, textDiffOpen } from "@/api/toolbox";
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ArrowLeft } from "@element-plus/icons-vue";
import { TOOLBOX_TOOLS } from "@/components/toolbox/registry";
import { useUiStore } from "@/stores/ui";

const { t } = useI18n();
const ui = useUiStore();

/** 当前打开的工具 ID；null 表示工具箱首页 */
const activeId = ref<string | null>(null);

/** 直开独立窗口的工具 id（点击卡片不进面板详情页） */
const STANDALONE_WINDOW_IDS = new Set(["docconv", "http", "media", "textdiff"]);

/** 文档管理/接口请求/多媒体处理/文本对比直开独立窗口,不进面板详情页 */
async function openStandaloneWindow(id: string) {
  try {
    if (id === "docconv") {
      await docsOpen();
    } else if (id === "http") {
      await httpOpen();
    } else if (id === "textdiff") {
      await textDiffOpen();
    } else if (id === "media") {
      await mediaOpen();
    }
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

const activeTool = computed(() => TOOLBOX_TOOLS.find((tool) => tool.id === activeId.value) ?? null);
const activeComponent = computed(() => activeTool.value?.component);

// AI open_tool 等外部深链：消费 ui.toolboxTool 后立即清空，避免下次进入工具箱重复打开
watch(
  () => ui.toolboxTool,
  (id) => {
    if (!id) {
      return;
    }
    if (TOOLBOX_TOOLS.some((tool) => tool.id === id)) {
      activeId.value = id;
    }
    ui.toolboxTool = null;
  },
  { immediate: true }
);
</script>

<template>
  <div class="view-root">
    <div class="view-toolbar">
      <!-- 左：返回 + 标题（右段需放页签等传送控件，左:右 = 2:3） -->
      <div class="flex min-w-0 flex-[2] items-center gap-2">
        <el-button
          v-if="activeTool"
          size="small"
          text
          :icon="ArrowLeft"
          @click="activeId = null"
        >
          {{ t("toolbox.back") }}
        </el-button>
        <span class="toolbar-title pl-2">
          {{ activeTool ? t(activeTool.titleKey) : t("toolbox.title") }}
        </span>
      </div>
      <!-- 中：工具详情可通过 Teleport 挂载切换控件（如系统监控 实时/历史）；按内容收缩，把宽度让给左段标题 -->
      <span id="toolbox-toolbar-center" class="flex min-w-0 shrink-0 items-center" />
      <!-- 右：工具详情可通过 Teleport 补充的紧凑信息/操作（如磁盘占用、暂停按钮） -->
      <span
        v-if="activeTool"
        id="toolbox-toolbar-extra"
        class="flex min-w-0 flex-[3] items-center justify-end gap-1.5 pr-2.5"
      />
    </div>

    <!-- 首页：工具卡片列表 -->
    <el-scrollbar v-if="!activeTool" class="view-scroll">
      <div class="grid grid-cols-2 gap-2 py-1">
        <button
          v-for="tool in TOOLBOX_TOOLS"
          :key="tool.id"
          class="flex items-center gap-2 p-2.5 bg-dp-card-bg border border-dp-card-border rounded-xl cursor-pointer text-left transition-all duration-150 ease-[ease] hover:border-dp-card-hover-border hover:shadow-dp-card-hover active:scale-[0.98]"
          @click="
            STANDALONE_WINDOW_IDS.has(tool.id)
              ? openStandaloneWindow(tool.id)
              : (activeId = tool.id)
          "
        >
          <span
            class="inline-flex items-center justify-center w-8 h-8 rounded-lg bg-dp-tag-soft text-dp-accent shrink-0"
          >
            <el-icon :size="18"><component :is="tool.icon" /></el-icon>
          </span>
          <span class="flex flex-col gap-0.5 min-w-0">
            <span class="text-xs font-medium text-dp-primary">{{ t(tool.titleKey) }}</span>
            <span class="text-[10px] text-dp-tertiary truncate">{{ t(tool.descKey) }}</span>
          </span>
        </button>
      </div>
      <el-empty v-if="TOOLBOX_TOOLS.length === 0" :description="t('toolbox.emptyHint')" :image-size="60" />
    </el-scrollbar>

    <!-- 详情：注册表中的工具组件 -->
    <component :is="activeComponent" v-else :key="activeId ?? 'tool'" />
  </div>
</template>
