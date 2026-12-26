<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { ArrowLeft, ArrowRight } from "@element-plus/icons-vue";
import { listSchedules } from "@/api/schedule";
import {
  activeDayCount,
  addDays,
  dateKey,
  groupByDay,
  heatColor,
  heatLevel,
  summarize,
  weekdayLabels,
} from "@/lib/schedule";
import type { ScheduleEntry } from "@/types";

const props = defineProps<{
  reloadToken: number;
}>();

const emit = defineEmits<{
  (e: "select-date", key: string): void;
}>();

const { t, locale } = useI18n();
const isEn = computed(() => locale.value === "en");

const now = new Date();
const cursor = ref(new Date(now.getFullYear(), now.getMonth(), 1));
const todayKey = ref(dateKey(now));
const items = ref<ScheduleEntry[]>([]);
const loading = ref(false);

const monthLabel = computed(() =>
  t("schedule.monthLabel", { year: cursor.value.getFullYear(), month: cursor.value.getMonth() + 1 }),
);
const weekdays = computed(() => weekdayLabels(isEn.value));

const firstDay = computed(() => new Date(cursor.value.getFullYear(), cursor.value.getMonth(), 1));
const gridStart = computed(() => addDays(firstDay.value, -((firstDay.value.getDay() + 6) % 7)));
const weekCount = computed(() => {
  const lead = (firstDay.value.getDay() + 6) % 7;
  const days = new Date(cursor.value.getFullYear(), cursor.value.getMonth() + 1, 0).getDate();
  return Math.ceil((lead + days) / 7);
});

const byDay = computed(() => groupByDay(items.value));
const maxPerDay = computed(() => {
  let max = 0;
  for (const list of byDay.value.values()) {
    max = Math.max(max, list.length);
  }
  return max;
});

interface CalendarCell {
  key: string;
  day: number;
  inMonth: boolean;
  isToday: boolean;
  total: number;
  done: number;
  level: number;
}

const cells = computed<CalendarCell[]>(() => {
  const y = cursor.value.getFullYear();
  const m = cursor.value.getMonth();
  const out: CalendarCell[] = [];
  for (let i = 0; i < weekCount.value * 7; i += 1) {
    const d = addDays(gridStart.value, i);
    const key = dateKey(d);
    const list = byDay.value.get(key) ?? [];
    out.push({
      key,
      day: d.getDate(),
      inMonth: d.getFullYear() === y && d.getMonth() === m,
      isToday: key === todayKey.value,
      total: list.length,
      done: list.filter((x) => x.status === "done").length,
      level: heatLevel(list.length, maxPerDay.value),
    });
  }
  return out;
});

const monthItems = computed(() => {
  const y = cursor.value.getFullYear();
  const m = cursor.value.getMonth();
  return items.value.filter((it) => {
    const d = new Date(it.start_at);
    return d.getFullYear() === y && d.getMonth() === m;
  });
});

const stats = computed(() => summarize(monthItems.value));
const activeDays = computed(() => activeDayCount(monthItems.value));

const statCards = computed(() => [
  { key: "total", label: t("schedule.calendar.total"), value: String(stats.value.total) },
  { key: "done", label: t("schedule.calendar.done"), value: String(stats.value.done) },
  { key: "rate", label: t("schedule.calendar.rate"), value: `${stats.value.rate}%` },
  { key: "active", label: t("schedule.calendar.activeDays"), value: String(activeDays.value) },
]);

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const start = gridStart.value.getTime();
    const end = addDays(gridStart.value, weekCount.value * 7).getTime();
    const list = await listSchedules(start, end);
    if (seq === loadSeq) {
      items.value = list;
      todayKey.value = dateKey(new Date());
    }
  } catch (e) {
    if (seq === loadSeq) {
      ElMessage.error(String(e));
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
    }
  }
}

function shiftMonth(delta: number) {
  cursor.value = new Date(cursor.value.getFullYear(), cursor.value.getMonth() + delta, 1);
}

function goToday() {
  const d = new Date();
  todayKey.value = dateKey(d);
  cursor.value = new Date(d.getFullYear(), d.getMonth(), 1);
}

watch(
  () => [cursor.value.getFullYear(), cursor.value.getMonth(), props.reloadToken] as const,
  () => {
    void load();
  },
);

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="flex flex-col gap-2 pb-2">
    <!-- 月份导航 + 图例 -->
    <div class="flex items-center gap-1">
      <el-button
        size="small"
        text
        :icon="ArrowLeft"
        :title="t('schedule.prevMonth')"
        :aria-label="t('schedule.prevMonth')"
        @click="shiftMonth(-1)"
      />
      <span class="text-[14px] font-semibold tabular-nums text-dp-primary">{{ monthLabel }}</span>
      <el-button
        size="small"
        text
        :icon="ArrowRight"
        :title="t('schedule.nextMonth')"
        :aria-label="t('schedule.nextMonth')"
        @click="shiftMonth(1)"
      />
      <el-button size="small" text @click="goToday">{{ t("schedule.todayBtn") }}</el-button>
      <div class="ml-auto flex items-center gap-1 text-[11px] text-dp-tertiary">
        {{ t("schedule.calendar.legendLess") }}
        <span
          v-for="l in [0, 1, 2, 3, 4]"
          :key="l"
          class="size-[9px] rounded-[2px]"
          :style="{ backgroundColor: heatColor(l) }"
        />
        {{ t("schedule.calendar.legendMore") }}
      </div>
    </div>

    <!-- 月热力日历 -->
    <div class="rounded-dp-xl border border-dp-card-border bg-dp-card-bg p-2.5 shadow-dp-card">
      <div class="grid grid-cols-7 gap-1.5">
        <div v-for="w in weekdays" :key="w" class="pb-0.5 text-center text-[11px] text-dp-tertiary">
          {{ w }}
        </div>
        <button
          v-for="cell in cells"
          :key="cell.key"
          type="button"
          class="relative flex aspect-square flex-col items-center justify-center rounded-dp-md border transition-dp focus-ring"
          :class="[
            cell.inMonth ? '' : 'opacity-45',
            cell.isToday ? 'border-dp-accent' : 'border-transparent',
          ]"
          :style="{ backgroundColor: heatColor(cell.level) }"
          :title="t('schedule.calendar.cellTip', { date: cell.key, n: cell.total })"
          @click="emit('select-date', cell.key)"
        >
          <span
            class="text-[12px] leading-none tabular-nums"
            :class="cell.isToday
              ? 'font-semibold text-[var(--dp-accent-text)]'
              : cell.inMonth ? 'text-dp-secondary' : 'text-dp-tertiary'"
          >
            {{ cell.day }}
          </span>
          <span v-if="cell.total > 0" class="mt-1 flex items-center gap-[2px]">
            <i
              v-for="n in Math.min(cell.total, 3)"
              :key="n"
              class="size-[4px] rounded-full"
              :class="n <= cell.done ? 'bg-[var(--dp-accent)]' : 'bg-[color-mix(in_srgb,var(--dp-accent)_40%,transparent)]'"
            />
          </span>
        </button>
      </div>
    </div>

    <!-- 月汇总 -->
    <div class="flex items-center justify-between gap-2 px-0.5">
      <span class="text-[12px] text-dp-secondary">
        {{ t("schedule.calendar.summary", { total: stats.total, done: stats.done }) }}
      </span>
      <span class="shrink-0 text-[11px] text-dp-tertiary">{{ t("schedule.calendar.clickHint") }}</span>
    </div>

    <!-- 月统计卡片 -->
    <div class="grid grid-cols-4 gap-2">
      <div
        v-for="card in statCards"
        :key="card.key"
        class="rounded-dp-lg border border-dp-card-border bg-dp-card-bg px-2.5 py-2 shadow-dp-card"
      >
        <div class="text-[17px] font-semibold leading-tight tabular-nums text-dp-primary">{{ card.value }}</div>
        <div class="mt-0.5 text-[11px] text-dp-tertiary">{{ card.label }}</div>
      </div>
    </div>

    <div v-if="loading" class="py-1 text-center text-[11px] text-dp-tertiary">
      {{ t("common.loading") }}
    </div>
  </div>
</template>
