<script setup lang="ts">
import { useUiStore } from "@/stores/ui";

const ui = useUiStore();
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { ArrowLeft, ArrowRight, Plus } from "@element-plus/icons-vue";
import { listSchedules, scheduleOpen } from "@/api/schedule";
import { useNotificationStore } from "@/stores/notifications";
import type { ScheduleEntry } from "@/types";
import {
  addDays,
  dateKey,
  groupByDay,
  heatColor,
  heatLevel,
  summarize,
  weekdayLabels,
} from "@/lib/schedule";

const { t, locale } = useI18n();
const notif = useNotificationStore();

const now = new Date();
const cursor = ref(new Date(now.getFullYear(), now.getMonth(), 1));
const todayKey = ref(dateKey(now));
const monthItems = ref<ScheduleEntry[]>([]);
const loading = ref(false);

const weekdays = computed(() => weekdayLabels(locale.value === "en"));

const firstDay = computed(() => new Date(cursor.value.getFullYear(), cursor.value.getMonth(), 1));
const gridStart = computed(() => addDays(firstDay.value, -((firstDay.value.getDay() + 6) % 7)));
const weekCount = computed(() => {
  const lead = (firstDay.value.getDay() + 6) % 7;
  const days = new Date(cursor.value.getFullYear(), cursor.value.getMonth() + 1, 0).getDate();
  return Math.ceil((lead + days) / 7);
});

const byDay = computed(() => groupByDay(monthItems.value));
const maxPerDay = computed(() => {
  let max = 0;
  for (const list of byDay.value.values()) {
    max = Math.max(max, list.length);
  }
  return max;
});

interface PanelCell {
  key: string;
  day: number;
  inMonth: boolean;
  isToday: boolean;
  total: number;
  done: number;
  level: number;
}

const cells = computed<PanelCell[]>(() => {
  const y = cursor.value.getFullYear();
  const m = cursor.value.getMonth();
  const out: PanelCell[] = [];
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

const monthLabel = computed(() =>
  t("schedule.monthLabel", { year: cursor.value.getFullYear(), month: cursor.value.getMonth() + 1 }),
);

const monthStats = computed(() => {
  const y = cursor.value.getFullYear();
  const m = cursor.value.getMonth();
  const list = monthItems.value.filter((it) => {
    const d = new Date(it.start_at);
    return d.getFullYear() === y && d.getMonth() === m;
  });
  return summarize(list);
});

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const start = gridStart.value.getTime();
    const end = addDays(gridStart.value, weekCount.value * 7).getTime();
    const list = await listSchedules(start, end);
    if (seq === loadSeq) {
      monthItems.value = list;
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

async function openDay(key: string) {
  try {
    await scheduleOpen(key);
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function openFull() {
  try {
    await scheduleOpen();
    ui.collapse();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(
  () => [cursor.value.getFullYear(), cursor.value.getMonth()] as const,
  () => {
    void load();
  },
);

onMounted(() => {
  notif.clear();
  void load();
});
</script>

<template>
  <div class="view-root">
    <div class="view-toolbar">
      <span class="toolbar-title">{{ t("schedule.title") }}</span>
      <div class="ml-auto flex items-center gap-1.5">
        <el-button size="small" text :icon="Plus" :title="t('dashboard.openSchedule')" @click="openFull">
          {{ t("dashboard.openSchedule") }}
        </el-button>
      </div>
    </div>

    <el-scrollbar class="view-scroll">
      <div v-if="loading && monthItems.length === 0" class="py-8 text-center text-[12px] text-dp-tertiary">
        {{ t("common.loading") }}
      </div>
      <template v-else>
        <div class="mb-2 flex items-center gap-1 px-0.5">
          <el-button
            size="small"
            text
            :icon="ArrowLeft"
            :title="t('schedule.prevMonth')"
            :aria-label="t('schedule.prevMonth')"
            @click="shiftMonth(-1)"
          />
          <span class="text-[13px] font-semibold text-dp-primary">{{ monthLabel }}</span>
          <el-button
            size="small"
            text
            :icon="ArrowRight"
            :title="t('schedule.nextMonth')"
            :aria-label="t('schedule.nextMonth')"
            @click="shiftMonth(1)"
          />
          <el-button size="small" text class="!ml-auto" @click="goToday">{{ t("schedule.todayBtn") }}</el-button>
        </div>

        <!-- 月热力日历：点击日期打开独立窗口并定位到该日 -->
        <div class="grid grid-cols-7 gap-1 px-0.5">
          <div v-for="w in weekdays" :key="w" class="py-1 text-center text-[11px] text-dp-tertiary">
            {{ w }}
          </div>
          <button
            v-for="cell in cells"
            :key="cell.key"
            type="button"
            class="relative flex h-[46px] flex-col items-center justify-center rounded-dp-md border transition-dp focus-ring"
            :class="[
              cell.inMonth ? '' : 'opacity-45',
              cell.isToday ? 'border-dp-accent' : 'border-transparent',
            ]"
            :style="{ backgroundColor: heatColor(cell.level) }"
            :title="t('schedule.calendar.cellTip', { date: cell.key, n: cell.total })"
            @click="openDay(cell.key)"
          >
            <span
              class="text-[12px] tabular-nums"
              :class="cell.isToday
                ? 'font-semibold text-[var(--dp-accent-text)]'
                : cell.inMonth ? 'text-dp-secondary' : 'text-dp-tertiary'"
            >
              {{ cell.day }}
            </span>
            <span v-if="cell.total > 0" class="mt-0.5 flex items-center gap-[2px]">
              <i
                v-for="n in Math.min(cell.total, 3)"
                :key="n"
                class="size-[3px] rounded-full"
                :class="n <= cell.done ? 'bg-[var(--dp-accent)]' : 'bg-[color-mix(in_srgb,var(--dp-accent)_40%,transparent)]'"
              />
            </span>
          </button>
        </div>

        <div class="mt-2 flex items-center gap-2 px-0.5 text-[11px] text-dp-tertiary">
          <span class="tabular-nums">
            {{ t("schedule.panelSummary", { total: monthStats.total, done: monthStats.done }) }}
          </span>
          <span class="ml-auto inline-flex items-center gap-1">
            {{ t("schedule.calendar.legendLess") }}
            <span
              v-for="l in [0, 1, 2, 3, 4]"
              :key="l"
              class="size-[8px] rounded-[2px]"
              :style="{ backgroundColor: heatColor(l) }"
            />
            {{ t("schedule.calendar.legendMore") }}
          </span>
        </div>
        <div class="mt-1 px-0.5 text-[11px] text-dp-tertiary">
          {{ t("schedule.calendarHint") }}
        </div>
      </template>
    </el-scrollbar>
  </div>
</template>
