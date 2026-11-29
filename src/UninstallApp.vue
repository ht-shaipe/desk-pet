<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getAppIconPath } from "@/api/launcher";
import { uninstallClean, uninstallClose, uninstallCurrent, uninstallRescan, type UninstallPayload } from "@/api/uninstall";
import { getSettings } from "@/api/settings";
import { setAppLocale } from "@/i18n";
import { applyAccentColor, applyTheme } from "@/lib/theme";
import { fmtBytes } from "@/lib/monitorFormat";

const { t } = useI18n();
const win = getCurrentWindow();

const payload = ref<UninstallPayload | null>(null);
const selected = ref<Set<string>>(new Set());
const cleaning = ref(false);
const icon = ref<string | null>(null);

/* ---------- 外观同步（与 HttpApp/StatusPopoverApp 同一模式） ---------- */
async function syncAppearance() {
  try {
    const settings = await getSettings();
    applyTheme(settings.theme);
    applyAccentColor(settings.accent_color);
    if (settings.locale === "zh-CN" || settings.locale === "en") {
      setAppLocale(settings.locale);
    }
  } catch {
    // 读取失败时保持默认外观
  }
}

/** 残留类别名：i18n 有映射用映射，未知类别回退原始串。 */
function kindLabel(kind: string): string {
  const key = `uninstall.kind.${kind}`;
  const label = t(key);
  return label === key ? kind : label;
}

const selectedCount = computed(() => selected.value.size);
const selectedSize = computed(() =>
  (payload.value?.traces ?? [])
    .filter((trace) => selected.value.has(trace.path))
    .reduce((sum, trace) => sum + trace.size, 0),
);
const allSelected = computed(
  () => (payload.value?.traces.length ?? 0) > 0 && selectedCount.value === payload.value?.traces.length,
);

function toggleTrace(path: string) {
  const next = new Set(selected.value);
  if (next.has(path)) {
    next.delete(path);
  } else {
    next.add(path);
  }
  selected.value = next;
}

function selectAll() {
  selected.value = new Set((payload.value?.traces ?? []).map((trace) => trace.path));
}

/** 接收监控事件：填充数据并加载图标。 */
async function applyPayload(data: UninstallPayload) {
  payload.value = data;
  selected.value = new Set(data.traces.map((trace) => trace.path));
  icon.value = null;
  if (data.bundlePath) {
    try {
      const iconPath = await getAppIconPath(data.bundlePath);
      icon.value = iconPath ? convertFileSrc(iconPath) : null;
    } catch {
      icon.value = null;
    }
  }
}

/** 彻底清除：把选中的残留移入废纸篓，成功后关闭窗口。 */
async function onClean() {
  if (!payload.value || cleaning.value || selectedCount.value === 0) {
    return;
  }
  cleaning.value = true;
  try {
    // 清理前复查最新扫描结果（应用可能刚被恢复，残留位置可能变化）
    const fresh = await uninstallRescan(payload.value.bundlePath);
    const paths = (payload.value.traces ?? [])
      .map((trace) => trace.path)
      .filter((path) => selected.value.has(path) && fresh.traces.some((t) => t.path === path));
    if (paths.length === 0) {
      ElMessage.info(t("uninstall.nothingToClean"));
      await closeWindow();
      return;
    }
    const outcome = await uninstallClean(payload.value.bundlePath, paths);
    ElMessage.success(
      t("uninstall.cleaned", {
        removed: outcome.removed,
        size: fmtBytes(outcome.freed),
      }),
    );
    await closeWindow();
  } catch (err) {
    ElMessage.error(t("uninstall.cleanFail", { err: String(err) }));
  } finally {
    cleaning.value = false;
  }
}

async function closeWindow() {
  try {
    await uninstallClose();
  } catch {
    try {
      await win.close();
    } catch {
      // 窗口可能已被销毁
    }
  }
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    void closeWindow();
  }
}

let unlistenApp: (() => void) | undefined;
let unlistenDismissed: (() => void) | undefined;

onMounted(async () => {
  document.addEventListener("contextmenu", (event) => event.preventDefault(), { capture: true });
  void syncAppearance();
  window.addEventListener("keydown", onKeydown);
  try {
    unlistenApp = await listen<UninstallPayload>("uninstall://app", (event) => {
      void applyPayload(event.payload);
    });
    unlistenDismissed = await listen("uninstall://dismissed", () => {
      // 应用被移出废纸篓（恢复/清倒）：提示已过时，自动关闭
      void closeWindow();
    });
  } catch {
    unlistenApp = undefined;
    unlistenDismissed = undefined;
  }
  try {
    const settings = await getSettings();
    if (settings.locale === "zh-CN" || settings.locale === "en") {
      setAppLocale(settings.locale);
    }
  } catch {
    // 忽略
  }
  // 首窗竞态兜底：窗口创建早于监听注册时 `uninstall://app` 会丢，挂载后补拉一次
  try {
    const current = await uninstallCurrent();
    if (current) {
      void applyPayload(current);
    }
  } catch {
    // 无进行中的提示
  }
});

onBeforeUnmount(() => {
  unlistenApp?.();
  unlistenDismissed?.();
  window.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div class="h-screen w-screen select-none overflow-hidden px-[6px] py-[6px]">
    <div
      class="relative flex h-full flex-col overflow-hidden rounded-[12px] border border-dp-card-border bg-dp-card-bg text-dp-primary shadow-[0_14px_34px_rgba(0,0,0,0.4)]"
    >
      <!-- 头部：图标 + 名称 + 提示 -->
      <header class="flex shrink-0 items-center gap-3 px-4 pt-3.5 pb-3" data-tauri-drag-region>
        <img
          v-if="icon"
          :src="icon"
          alt=""
          class="h-10 w-10 shrink-0 rounded-[10px] object-contain"
        />
        <span
          v-else
          class="flex h-10 w-10 shrink-0 items-center justify-center rounded-[10px] bg-dp-hover-bg text-[16px] font-bold text-dp-secondary"
        >
          {{ (payload?.name ?? "?").slice(0, 1).toUpperCase() }}
        </span>
        <div class="min-w-0">
          <div class="truncate text-[15px] font-bold">{{ payload?.name ?? "—" }}</div>
          <div class="mt-0.5 text-[11.5px] text-dp-muted">{{ t("uninstall.subtitle") }}</div>
        </div>
      </header>

      <div class="h-px shrink-0 bg-dp-divider" />

      <!-- 残留统计行 -->
      <div class="flex shrink-0 items-center px-4 pt-2.5 pb-1">
        <span class="text-[12.5px] text-dp-secondary">
          {{
            t("uninstall.summary", {
              count: payload?.traces.length ?? 0,
              size: fmtBytes(payload?.totalSize ?? 0),
            })
          }}
        </span>
        <button
          v-if="!allSelected && selectedCount > 0"
          class="ml-auto cursor-pointer border-0 bg-transparent p-0 text-[12px] text-dp-accent transition-colors duration-150 hover:text-dp-accent-deep motion-reduce:transition-none"
          @click="selectAll"
        >
          {{ t("uninstall.selectAll") }}
        </button>
      </div>

      <!-- 残留列表 -->
      <div
        class="min-h-0 flex-1 overflow-y-auto px-3 py-1.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
      >
        <template v-if="(payload?.traces.length ?? 0) > 0">
          <label
            v-for="trace in payload?.traces"
            :key="trace.path"
            class="flex cursor-pointer items-center gap-2 rounded-[8px] px-2 py-2 transition-colors duration-150 hover:bg-dp-hover-bg motion-reduce:transition-none"
          >
            <input
              type="checkbox"
              class="h-[14px] w-[14px] shrink-0 accent-[#f5a623]"
              :checked="selected.has(trace.path)"
              @change="toggleTrace(trace.path)"
            />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-[12.5px] leading-[1.3] text-dp-primary">
                {{ kindLabel(trace.kind) }}
              </span>
              <span class="block truncate text-[10.5px] leading-[1.4] text-dp-tertiary">
                {{ trace.path.replace(/^\/Users\/[^/]+/, "~") }}
              </span>
            </span>
            <span class="shrink-0 text-[11.5px] tabular-nums text-dp-secondary">
              {{ fmtBytes(trace.size) }}
            </span>
          </label>
        </template>
        <div v-else class="flex h-full items-center justify-center text-[12.5px] text-dp-tertiary">
          {{ t("uninstall.noTraces") }}
        </div>
      </div>

      <!-- 底部操作 -->
      <footer class="flex shrink-0 gap-2 px-4 py-3 pb-3.5">
        <button
          class="flex-1 cursor-pointer rounded-[8px] border-0 bg-dp-btn-bg py-2 text-[13px] text-dp-primary transition-colors duration-150 hover:bg-dp-btn-hover-bg motion-reduce:transition-none"
          @click="closeWindow"
        >
          {{ t("uninstall.cancel") }}
        </button>
        <button
          class="flex-[1.4] cursor-pointer rounded-[8px] border-0 bg-[#f5a623] py-2 text-[13px] font-medium text-white transition-colors duration-150 hover:bg-[#ff9502] disabled:cursor-default disabled:opacity-50 motion-reduce:transition-none"
          :disabled="cleaning || selectedCount === 0"
          @click="onClean"
        >
          {{
            cleaning
              ? t("uninstall.cleaning")
              : allSelected
                ? t("uninstall.clearAll")
                : t("uninstall.clearSelected", {
                    count: selectedCount,
                    size: fmtBytes(selectedSize),
                  })
          }}
        </button>
      </footer>
    </div>
  </div>
</template>
