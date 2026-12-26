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
  maxDoneStreak,
  monthShortLabel,
  summarize,
} from "@/lib/schedule";
import type { ScheduleEntry } from "@/types";

const props = defineProps<{
  reloadToken: number;
}>();

const { t, locale } = useI18n();
const isEn = computed(() => locale.value === "en");

const year = ref(new Date().getFullYear());
const items = ref<ScheduleEntry[]>([]);
const loading = ref(false);

const summary = computed(() => summarize(items.value));
const activeDays = computed(() => activeDayCount(items.value));
const longestStreak = computed(() => maxDoneStreak(items.value, year.value));

const statCards = computed(() => [
  { key: "total", label: t("schedule.review.total"), value: String(summary.value.total) },
  { key: "done", label: t("schedule.review.done"), value: String(summary.value.done) },
  { key: "rate", label: t("schedule.review.rate"), value: `${summary.value.rate}%` },
  { key: "active", label: t("schedule.review.activeDays"), value: t("schedule.review.days", { n: activeDays.value }) },
  { key: "streak", label: t("schedule.review.maxStreak"), value: t("schedule.review.days", { n: longestStreak.value }) },
  { key: "pending", label: t("schedule.review.pending"), value: String(summary.value.todo) },
]);

const monthly = computed(() => {
  const arr = Array.from({ length: 12 }, (_, m) => ({
    month: m + 1,
    label: monthShortLabel(m + 1, isEn.value),
    total: 0,
    done: 0,
  }));
  for (const it of items.value) {
    const m = new Date(it.start_at).getMonth();
    const row = arr[m];
    if (!row) continue;
    row.total += 1;
    if (it.status === "done") {
      row.done += 1;
    }
  }
  return arr;
});
const maxMonthTotal = computed(() => Math.max(1, ...monthly.value.map((x) => x.total)));

const byDay = computed(() => groupByDay(items.value));
const maxPerDay = computed(() => {
  let max = 0;
  for (const list of byDay.value.values()) {
    max = Math.max(max, list.length);
  }
  return max;
});

interface HeatCell {
  key: string;
  inYear: boolean;
  total: number;
  level: number;
}

const heatCells = computed<HeatCell[]>(() => {
  const y = year.value;
  const first = new Date(y, 0, 1);
  const last = new Date(y, 11, 31);
  const start = addDays(first, -((first.getDay() + 6) % 7));
  const end = addDays(last, 6 - ((last.getDay() + 6) % 7));
  const out: HeatCell[] = [];
  for (let d = new Date(start); d <= end; d = addDays(d, 1)) {
    const key = dateKey(d);
    const inYear = d.getFullYear() === y;
    const list = byDay.value.get(key) ?? [];
    out.push({
      key,
      inYear,
      total: list.length,
      level: inYear ? heatLevel(list.length, maxPerDay.value) : 0,
    });
  }
  return out;
});

const tagStats = computed(() => {
  const map = new Map<string, number>();
  for (const it of items.value) {
    for (const tag of it.tags ?? []) {
      map.set(tag, (map.get(tag) ?? 0) + 1);
    }
  }
  return [...map.entries()]
    .map(([tag, count]) => ({ tag, count }))
    .sort((a, b) => b.count - a.count)
    .slice(0, 8);
});
const maxTagCount = computed(() => Math.max(1, tagStats.value[0]?.count ?? 1));

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const start = new Date(year.value, 0, 1).getTime();
    const end = new Date(year.value + 1, 0, 1).getTime();
    const list = await listSchedules(start, end);
    if (seq === loadSeq) {
      items.value = list;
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

watch(
  () => [year.value, props.reloadToken] as const,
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
    <!-- 年份导航 -->
    <div class="flex items-center gap-1">
      <el-button
        size="small"
        text
        :icon="ArrowLeft"
        :title="t('schedule.prevYear')"
        :aria-label="t('schedule.prevYear')"
        @click="year -= 1"
      />
      <span class="text-[14px] font-semibold tabular-nums text-dp-primary">
        {{ t("schedule.review.yearLabel", { year }) }}
      </span>
      <el-button
        size="small"
        text
        :icon="ArrowRight"
        :title="t('schedule.nextYear')"
        :aria-label="t('schedule.nextYear')"
        @click="year += 1"
      />
      <el-button size="small" text @click="year = new Date().getFullYear()">
        {{ t("schedule.review.thisYear") }}
      </el-button>
    </div>

    <!-- 年度统计卡片 -->
    <div class="grid grid-cols-3 gap-2">
      <div
        v-for="card in statCards"
        :key="card.key"
        class="rounded-dp-lg border border-dp-card-border bg-dp-card-bg px-2.5 py-2 shadow-dp-card"
      >
        <div class="text-[17px] font-semibold leading-tight tabular-nums text-dp-primary">{{ card.value }}</div>
        <div class="mt-0.5 text-[11px] text-dp-tertiary">{{ card.label }}</div>
      </div>
    </div>

    <!-- 全年热力 -->
    <div class="rounded-dp-xl border border-dp-card-border bg-dp-card-bg p-2.5 shadow-dp-card">
      <div class="mb-2 flex items-center gap-2">
        <span class="text-[13px] font-semibold text-dp-primary">{{ t("schedule.review.heatmapTitle") }}</span>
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
      <div class="grid grid-flow-col grid-rows-7 gap-[2px] [grid-auto-columns:minmax(0,1fr)]">
        <i
          v-for="cell in heatCells"
          :key="cell.key"
          class="aspect-square w-full rounded-[2px]"
          :style="{ backgroundColor: cell.inYear ? heatColor(cell.level) : 'transparent' }"
          :title="cell.inYear ? t('schedule.calendar.cellTip', { date: cell.key, n: cell.total }) : ''"
        />
      </div>
    </div>

    <!-- 月度分布 -->
    <div class="rounded-dp-xl border border-dp-card-border bg-dp-card-bg p-2.5 shadow-dp-card">
      <div class="mb-2 text-[13px] font-semibold text-dp-primary">{{ t("schedule.review.monthlyTitle") }}</div>
      <div class="flex items-end gap-1">
        <div
          v-for="m in monthly"
          :key="m.month"
          class="flex min-w-0 flex-1 flex-col items-center gap-1"
          :title="t('schedule.calendar.cellTip', { date: m.label, n: m.total })"
        >
          <div class="flex h-[72px] w-full max-w-[20px] items-end overflow-hidden rounded-[3px] bg-dp-btn-bg">
            <div class="relative flex w-full items-end" :style="{ height: `${(m.total / maxMonthTotal) * 100}%` }">
              <div class="h-full w-full bg-[color-mix(in_srgb,var(--dp-accent)_22%,transparent)]" />
              <div
                class="absolute inset-x-0 bottom-0 bg-[var(--dp-accent)]"
                :style="{ height: `${m.total > 0 ? (m.done / m.total) * 100 : 0}%` }"
              />
            </div>
          </div>
          <span class="text-[11px] text-dp-tertiary">{{ m.label }}</span>
        </div>
      </div>
    </div>

    <!-- 标签分布 -->
    <div class="rounded-dp-xl border border-dp-card-border bg-dp-card-bg p-2.5 shadow-dp-card">
      <div class="mb-2 text-[13px] font-semibold text-dp-primary">{{ t("schedule.review.tagsTitle") }}</div>
      <div v-if="tagStats.length === 0" class="py-1 text-[12px] text-dp-tertiary">
        {{ t("schedule.review.noTags") }}
      </div>
      <div v-else class="flex flex-col gap-1.5">
        <div v-for="tag in tagStats" :key="tag.tag" class="flex items-center gap-2 text-[12px]">
          <span class="w-[72px] shrink-0 truncate text-dp-secondary" :title="tag.tag">{{ tag.tag }}</span>
          <div class="h-[6px] min-w-0 flex-1 overflow-hidden rounded-full bg-dp-btn-bg">
            <div class="h-full rounded-full bg-[var(--dp-accent)]" :style="{ width: `${(tag.count / maxTagCount) * 100}%` }" />
          </div>
          <span class="w-[22px] shrink-0 text-right tabular-nums text-dp-tertiary">{{ tag.count }}</span>
        </div>
      </div>
    </div>

    <div v-if="summary.total === 0 && !loading" class="text-center text-[12px] text-dp-tertiary">
      {{ t("schedule.review.empty") }}
    </div>
    <div v-if="loading" class="text-center text-[11px] text-dp-tertiary">
      {{ t("common.loading") }}
    </div>
  </div>
</template>
