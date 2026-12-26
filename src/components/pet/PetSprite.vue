<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useUiStore } from "@/stores/ui";
import { useConfigStore } from "@/stores/config";
import { usePomodoroStore } from "@/stores/pomodoro";
import { useNotificationStore } from "@/stores/notifications";
import { usePetDrag } from "@/composables/usePetDrag";
import {
  petCollapsedWrapSize,
  petWrapSize,
  spriteSize as normalizeSpriteSize,
} from "@/lib/windowCtl";
import { isLowPowerMode } from "@/api/system";

const { t } = useI18n();
const ui = useUiStore();
const config = useConfigStore();
const pomo = usePomodoroStore();
const notif = useNotificationStore();

const dragHandlers = usePetDrag({
  onClick: () => ui.toggleExpanded(),
});

const rootClass = computed(() => [
  config.windowMoving ? "dragging cursor-grabbing" : "",
  ui.expanded ? "translate-y-4 scale-105 origin-top-left" : "",
  lowPower.value ? "low-power" : "",
]);

/** 系统低电量模式（macOS）：暂停呼吸动画，省电优先（借鉴 Arke 静默空闲纪律）。 */
const lowPower = ref(false);

async function refreshLowPower() {
  try {
    lowPower.value = await isLowPowerMode();
  } catch {
    lowPower.value = false;
  }
}

const spriteSize = computed(() => normalizeSpriteSize(config.settings.sprite_size));

/** 收起时为状态胶囊预留空间；展开时保留原来的精灵几何，面板避让计算不变。 */
const showCountdown = computed(() => pomo.running && !ui.expanded);
const showClock = computed(() => config.settings.pet_clock === true && !ui.expanded && !showCountdown.value);
const showStatus = computed(() => showClock.value || showCountdown.value);
const wrapSize = computed(() =>
  ui.expanded
    ? petWrapSize(spriteSize.value)
    : petCollapsedWrapSize(spriteSize.value, showStatus.value)
);

const avatarSrc = computed(() => {
  const p = config.settings.pet_avatar;
  return p ? convertFileSrc(p) : "/images/avatar.png";
});

/** 收起面板时显示时钟；番茄钟运行中则在同一状态槽显示倒计时。 */
const clockText = ref("");

function tickClock() {
  const d = new Date();
  const text = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  if (text !== clockText.value) {
    clockText.value = text;
  }
}

let clockTimer: ReturnType<typeof setInterval> | undefined;
let lowPowerTimer: ReturnType<typeof setInterval> | undefined;

onMounted(() => {
  tickClock();
  clockTimer = setInterval(tickClock, 1000);
  void refreshLowPower();
  lowPowerTimer = setInterval(() => void refreshLowPower(), 60_000);
});

onUnmounted(() => {
  if (clockTimer !== undefined) {
    clearInterval(clockTimer);
  }
  if (lowPowerTimer !== undefined) {
    clearInterval(lowPowerTimer);
  }
});
</script>

<template>
  <div
    class="pet-wrap absolute top-0 left-0 flex flex-col items-center justify-center gap-[2px] cursor-grab z-20 touch-none transition-transform duration-200 ease-[ease]"
    :class="rootClass"
    :style="{ width: `${wrapSize}px`, height: `${wrapSize}px` }"
    v-bind="dragHandlers"
  >
    <img
      class="w-12 h-12 shrink-0 object-cover rounded-full shadow-[0_2px_6px_rgba(31,41,55,0.06)] transition-[transform,box-shadow] duration-250 ease-[ease] animate-pet-breathe select-none pointer-events-none [-webkit-user-drag:none] [.pet-wrap:hover_&]:shadow-[0_4px_10px_rgba(31,41,55,0.08)] [.pet-wrap.dragging_&]:animate-none [.pet-wrap.dragging_&]:scale-[0.94] [.pet-wrap.low-power_&]:animate-none"
      :style="{ width: `${spriteSize}px`, height: `${spriteSize}px` }"
      :src="avatarSrc"
      alt="pet"
      draggable="false"
    />
    <div
      v-if="showCountdown"
      class="relative -translate-y-3 shrink-0 py-px px-1.5 bg-[rgba(31,41,55,0.8)] text-white text-[10px] font-semibold font-mono leading-[1.5] tracking-[0.5px] rounded-full shadow-[0_1px_4px_rgba(0,0,0,0.28)] pointer-events-none z-[21] select-none whitespace-nowrap"
    >
      {{ pomo.display }}
    </div>
    <div
      v-else-if="showClock"
      class="relative -translate-y-3 shrink-0 py-0 px-1.5 bg-[rgba(31,41,55,0.65)] text-white text-[10px] font-semibold font-mono leading-[1.5] tracking-[0.4px] rounded-full shadow-[0_1px_3px_rgba(0,0,0,0.16)] pointer-events-none z-[21] select-none whitespace-nowrap"
    >
      {{ clockText }}
    </div>
    <span
      v-if="notif.unread > 0"
      class="absolute top-0.5 right-2.5 z-[22] inline-flex min-w-[16px] h-[16px] items-center justify-center rounded-full bg-[#f56c6c] px-1 text-[9px] font-semibold leading-none text-center shadow-[0_1px_4px_rgba(0,0,0,0.3)] cursor-pointer select-none"
      :title="t('notif.badgeTip', { n: notif.unread })"
      @click.stop="notif.clear()"
    >
      {{ notif.unread > 99 ? "99+" : notif.unread }}
    </span>
  </div>
</template>

