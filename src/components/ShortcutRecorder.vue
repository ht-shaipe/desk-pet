<script setup lang="ts">
/**
 * 全局快捷键录制组件：点击进入录入态，按下「修饰键 + 主键」组合即产出 Tauri accelerator；
 * Backspace/Delete 清空（禁用），Esc 取消录入。macOS 显示 ⌘⌥⇧⌃ 符号。
 */
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";

const props = defineProps<{
  /** Tauri accelerator，空串 = 禁用 */
  modelValue: string;
  /** 当前平台（决定按键显示风格） */
  platform: string;
}>();

const emit = defineEmits<{ (e: "update:modelValue", value: string): void }>();

const { t } = useI18n();
const recording = ref(false);
const isMac = computed(() => props.platform === "macos");

/** accelerator → 界面展示（⌘⇧⌥⌃ / Ctrl+Shift+X）。 */
const display = computed(() => {
  const v = props.modelValue.trim();
  if (!v) {
    return t("settings.shortcutDisabled");
  }
  const parts = v.split("+").filter(Boolean);
  const pretty = parts.map((p) => {
    if (!isMac.value) {
      return p === "CmdOrCtrl" ? "Ctrl" : p;
    }
    switch (p) {
      case "CmdOrCtrl":
      case "Command":
        return "⌘";
      case "Alt":
      case "Option":
        return "⌥";
      case "Shift":
        return "⇧";
      case "Ctrl":
      case "Control":
        return "⌃";
      default:
        return p;
    }
  });
  return pretty.join(isMac.value ? "" : "+");
});

/** KeyboardEvent.code → Tauri 主键名（KeyA→A、Digit1→1，其余原样）。 */
function mainKeyName(code: string): string {
  if (code.startsWith("Key") && code.length === 4) {
    return code.slice(3);
  }
  if (code.startsWith("Digit") && code.length === 6) {
    return code.slice(5);
  }
  return code;
}

function onKeydown(event: KeyboardEvent) {
  if (!recording.value) {
    return;
  }
  event.preventDefault();
  event.stopPropagation();
  // Esc 取消录入；Backspace/Delete 清空（禁用）
  if (event.code === "Escape") {
    recording.value = false;
    return;
  }
  if (event.code === "Backspace" || event.code === "Delete") {
    recording.value = false;
    emit("update:modelValue", "");
    return;
  }
  // 必须含 ⌘/Ctrl/Alt 之一（纯 Shift 组合会干扰正常输入，不允许）
  const hasModifier = event.metaKey || event.ctrlKey || event.altKey;
  const MAIN_KEY_RE = /^(Key[A-Z]|Digit\d|F\d{1,2}|Space|Comma|Period|Slash|Backquote|Minus|Equal|Semicolon|Quote|BracketLeft|BracketRight|Backslash|ArrowUp|ArrowDown|ArrowLeft|ArrowRight|Tab)$/;
  if (!hasModifier || !MAIN_KEY_RE.test(event.code)) {
    return;
  }
  const parts: string[] = [];
  // meta/ctrl 统一归 CmdOrCtrl（跟随平台语义）；macOS 上单独的 Ctrl 保留原义
  if (event.metaKey) {
    parts.push("CmdOrCtrl");
  } else if (event.ctrlKey) {
    parts.push(isMac.value ? "Ctrl" : "CmdOrCtrl");
  }
  if (event.altKey) {
    parts.push("Alt");
  }
  if (event.shiftKey) {
    parts.push("Shift");
  }
  parts.push(mainKeyName(event.code));
  recording.value = false;
  emit("update:modelValue", parts.join("+"));
}

onMounted(() => window.addEventListener("keydown", onKeydown, true));
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown, true));
</script>

<template>
  <button
    type="button"
    class="inline-flex items-center justify-center gap-1 min-w-[92px] h-[26px] px-2.5 rounded-md border text-[11.5px] leading-none cursor-pointer transition-colors duration-150 ease-[ease]"
    :class="recording
      ? 'border-dp-accent bg-dp-tag-soft text-dp-accent animate-pulse'
      : modelValue
        ? 'border-dp-card-border bg-dp-btn-bg text-dp-primary hover:border-dp-accent'
        : 'border-dp-card-border bg-dp-btn-bg text-dp-tertiary hover:border-dp-accent'"
    @click="recording = !recording"
    @blur="recording = false"
  >
    <span v-if="recording">{{ t("settings.shortcutRecording") }}</span>
    <span v-else>{{ display }}</span>
  </button>
</template>
