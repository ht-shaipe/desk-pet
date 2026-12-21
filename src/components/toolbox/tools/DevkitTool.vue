<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import HashPanel from "./devkit/HashPanel.vue";
import PasswordPanel from "./devkit/PasswordPanel.vue";
import UuidPanel from "./devkit/UuidPanel.vue";
import TimestampPanel from "./devkit/TimestampPanel.vue";

/**
 * 工具箱「生成与转换」：哈希校验 / 密码生成 / UUID 生成 / 时间戳转换合并面板。
 * 顶部 pill 页签切换子面板；KeepAlive + v-if 保留各自状态，
 * 同时保证子面板只在可见时挂载（el-slider 等尺寸敏感组件在隐藏容器初始化会错乱）。
 */
const { t } = useI18n();

type DevkitTab = "hash" | "password" | "uuid" | "timestamp";

const TABS: Array<{ id: DevkitTab; key: string }> = [
  { id: "hash", key: "toolbox.tools.devkit.tabHash" },
  { id: "password", key: "toolbox.tools.devkit.tabPassword" },
  { id: "uuid", key: "toolbox.tools.devkit.tabUuid" },
  { id: "timestamp", key: "toolbox.tools.devkit.tabTimestamp" },
];

const tab = ref<DevkitTab>("hash");
</script>

<template>
  <div class="view-root">
    <!-- 子工具页签：固定在滚动区上方，不随内容滚动 -->
    <div class="flex gap-1 px-2.5 py-2 shrink-0 border-b border-dp-divider">
      <button
        v-for="item in TABS"
        :key="item.id"
        class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
        :class="
          tab === item.id
            ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
            : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
        "
        @click="tab = item.id"
      >
        {{ t(item.key) }}
      </button>
    </div>

    <el-scrollbar class="view-scroll">
      <!-- 与顶部页签行留出间隔；KeepAlive 须以组件为直接子节点，padding 包在外层 -->
      <div class="pt-2.5">
        <KeepAlive>
          <HashPanel v-if="tab === 'hash'" />
          <PasswordPanel v-else-if="tab === 'password'" />
          <UuidPanel v-else-if="tab === 'uuid'" />
          <TimestampPanel v-else />
        </KeepAlive>
      </div>
    </el-scrollbar>
  </div>
</template>
