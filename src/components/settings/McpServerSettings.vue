<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { CopyDocument } from "@element-plus/icons-vue";
import { mcpBuiltinStatus, mcpBuiltinSetEnabled, type McpBuiltinStatus } from "@/api/mcpServer";

/**
 * 设置页「AI 接入（MCP 服务端）」区块：只读 MCP 服务端开关 + 复制客户端配置。
 * 开关写 settings.mcp_server_enabled（desk-pet-mcp 启动时读取）；
 * 复制的 JSON 形如 { "mcpServers": { "desk-pet": { "command": <path>, "args": [] } } }。
 */
const { t } = useI18n();

const status = ref<McpBuiltinStatus | null>(null);

/** 开关已开但二进制缺失（安装损坏/未随包分发）：复制按钮禁用并提示重装 */
const binaryMissing = computed(
  () => Boolean(status.value?.enabled) && !status.value?.binaryPath,
);

async function onToggle(value: string | number | boolean) {
  if (!status.value) return;
  const prev = status.value.enabled;
  try {
    const next = await mcpBuiltinSetEnabled(Boolean(value));
    if (status.value) status.value.enabled = next;
  } catch (e) {
    // 写入失败回滚开关显示
    if (status.value) status.value.enabled = prev;
    ElMessage.error(String(e));
  }
}

async function copyConfig() {
  if (!status.value?.binaryPath) return;
  try {
    await navigator.clipboard.writeText(
      JSON.stringify(
        { mcpServers: { "desk-pet": { command: status.value.binaryPath, args: [] } } },
        null,
        2,
      ),
    );
    ElMessage.success(t("settings.mcpServerCopied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

onMounted(async () => {
  status.value = await mcpBuiltinStatus();
});
</script>

<template>
  <div class="flex items-center gap-3 py-3 px-2.5 rounded-[10px] transition-[background] duration-150 ease-[ease] hover:bg-dp-hover-bg">
    <div class="mr-auto">
      <div class="text-[13px] font-medium text-dp-primary">{{ t("settings.mcpServerTitle") }}</div>
      <div class="text-xs text-dp-tertiary mt-0.5">{{ t("settings.mcpServerDesc") }}</div>
    </div>
    <div class="flex items-center gap-1.5">
      <div class="flex flex-col items-end">
        <el-button
          size="small"
          text
          :icon="CopyDocument"
          :disabled="!status?.enabled || !status?.binaryPath"
          @click="() => void copyConfig()"
        >
          {{ t("settings.mcpServerCopyConfig") }}
        </el-button>
        <div v-if="binaryMissing" class="text-[10px] text-dp-tertiary mt-0.5">
          {{ t("settings.mcpServerBinaryMissing") }}
        </div>
      </div>
      <el-switch
        size="small"
        :model-value="status?.enabled ?? false"
        @change="(v: string | number | boolean) => void onToggle(v)"
      />
    </div>
  </div>
</template>
