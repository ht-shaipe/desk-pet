<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { Timer } from "@element-plus/icons-vue";
import { screenTimeClear, screenTimeSamples } from "@/api/screentime";
import type { ScreenSample } from "@/types";

const { t } = useI18n();
const SAMPLE_SECS = 30;

const samples = ref<ScreenSample[]>([]);
let timer: ReturnType<typeof setInterval> | undefined;

function dayKey(d: Date): string {
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

async function load() {
  try {
    samples.value = await screenTimeSamples(Date.now() - 7 * 24 * 3600 * 1000);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

const byDay = computed(() => {
  const map = new Map<string, Map<string, number>>();
  for (const s of samples.value) {
    const key = dayKey(new Date(s.at * 1000));
    const bucket = map.get(key) ?? new Map<string, number>();
    bucket.set(s.app, (bucket.get(s.app) ?? 0) + SAMPLE_SECS);
    map.set(key, bucket);
  }
  return map;
});

function sorted(bucket?: Map<string, number>): { app: string; secs: number }[] {
  if (!bucket) {
    return [];
  }
  return [...bucket.entries()]
    .map(([app, secs]) => ({ app, secs }))
    .sort((a, b) => b.secs - a.secs);
}

const todayList = computed(() => sorted(byDay.value.get(dayKey(new Date()))));
const weekList = computed(() => {
  const total = new Map<string, number>();
  for (const bucket of byDay.value.values()) {
    for (const [app, secs] of bucket) {
      total.set(app, (total.get(app) ?? 0) + secs);
    }
  }
  return sorted(total);
});

const weekTotal = computed(() => weekList.value.reduce((n, x) => n + x.secs, 0));

function minutes(secs: number): string {
  const m = Math.round(secs / 60);
  return m <= 0 ? "<1" : String(m);
}

function percent(secs: number): number {
  return weekTotal.value > 0 ? Math.round((secs / weekTotal.value) * 100) : 0;
}

async function clearAll() {
  try {
    await ElMessageBox.confirm(
      t("toolbox.tools.screentime.clearConfirm"),
      t("toolbox.tools.screentime.clear"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  await screenTimeClear();
  await load();
}

onMounted(async () => {
  await load();
  timer = setInterval(() => void load(), 30_000);
});

onBeforeUnmount(() => {
  if (timer) {
    clearInterval(timer);
  }
});
</script>

<template>
  <div class="view-root">
    <el-scrollbar class="view-scroll">
      <div class="p-2.5 bg-dp-card-bg border border-dp-card-border rounded-[10px]">
        <div class="flex items-center gap-1.5">
          <el-icon :size="14" class="text-dp-muted"><Timer /></el-icon>
          <span class="text-xs font-medium text-dp-primary flex-1">
            {{ t("toolbox.tools.screentime.title") }}
          </span>
          <el-button size="small" text type="danger" :disabled="!samples.length" @click="clearAll">
            {{ t("toolbox.tools.screentime.clear") }}
          </el-button>
        </div>
        <div class="mt-1 text-[11px] text-dp-tertiary leading-[1.6]">
          {{ t("toolbox.tools.screentime.desc") }}
        </div>

        <div class="mt-2.5 text-[11px] font-medium text-dp-muted">
          {{ t("toolbox.tools.screentime.today") }}
        </div>
        <div v-if="todayList.length" class="mt-1 flex flex-col gap-1">
          <div
            v-for="row in todayList"
            :key="row.app"
            class="flex items-center gap-2 px-2 py-1.5 rounded-md bg-dp-btn-bg border border-dp-card-border"
          >
            <span class="truncate text-[12px] text-dp-primary flex-1" :title="row.app">{{ row.app }}</span>
            <span class="shrink-0 text-[11px] tabular-nums text-dp-muted">
              {{ t("toolbox.tools.screentime.minutes", { n: minutes(row.secs) }) }}
            </span>
          </div>
        </div>
        <div v-else class="mt-1 text-[11px] text-dp-tertiary">
          {{ t("toolbox.tools.screentime.empty") }}
        </div>

        <div class="mt-3 text-[11px] font-medium text-dp-muted">
          {{ t("toolbox.tools.screentime.week") }}
        </div>
        <div v-if="weekList.length" class="mt-1 flex flex-col gap-1">
          <div
            v-for="row in weekList.slice(0, 12)"
            :key="row.app"
            class="flex items-center gap-2 px-2 py-1.5 rounded-md bg-dp-btn-bg border border-dp-card-border"
          >
            <span class="truncate text-[12px] text-dp-primary flex-1" :title="row.app">{{ row.app }}</span>
            <span class="shrink-0 text-[10px] text-dp-tertiary tabular-nums">{{ percent(row.secs) }}%</span>
            <span class="shrink-0 text-[11px] tabular-nums text-dp-muted">
              {{ t("toolbox.tools.screentime.minutes", { n: minutes(row.secs) }) }}
            </span>
          </div>
        </div>
        <div v-else class="mt-1 text-[11px] text-dp-tertiary">
          {{ t("toolbox.tools.screentime.empty") }}
        </div>
      </div>
    </el-scrollbar>
  </div>
</template>
