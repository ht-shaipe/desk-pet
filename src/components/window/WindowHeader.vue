<script setup lang="ts">
import type { Component } from "vue";
import { Close } from "@element-plus/icons-vue";

/**
 * 独立窗口的统一顶栏（以多媒体处理窗口为标准）。
 *
 * - 48px 高、拖拽区、卡片底色 + 分割线；
 * - 左侧强调色图标 + 标题，中间放窗口自己的控件（默认插槽），右侧操作区（actions 插槽）；
 * - 关闭按钮由组件统一提供，行为交给父组件（有的窗口关闭前要取消任务）。
 */
defineProps<{ title: string; icon: Component }>();
defineEmits<{ close: [] }>();
</script>

<template>
  <div
    class="flex h-12 shrink-0 items-center gap-2 border-b border-dp-divider bg-[color-mix(in_srgb,var(--dp-panel-bg)_72%,transparent)] backdrop-blur-md px-3"
    data-tauri-drag-region
  >
    <el-icon :size="16" class="shrink-0 text-dp-accent">
      <component :is="icon" />
    </el-icon>
    <span class="shrink-0 text-sm font-semibold text-dp-primary" data-tauri-drag-region>
      {{ title }}
    </span>
    <slot />
    <div class="ml-auto flex min-w-0 shrink-0 items-center gap-2">
      <slot name="actions" />
    </div>
    <el-button size="small" :icon="Close" circle text @click="$emit('close')" />
  </div>
</template>
