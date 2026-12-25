<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { ArrowLeft, ArrowRight, Check, Plus } from "@element-plus/icons-vue";
import { listSchedules, markScheduleStatus, scheduleOpen } from "@/api/schedule";
import type { ScheduleEntry } from "@/types";

const { t } = useI18n();

/** 本月所有待办（按日聚合） */
const monthItems = ref<ScheduleEntry[]>([]);
const loading = ref(false);
const cursor = ref(new Date());

const byDay = computed(() => {
  const map = new Map<string, ScheduleEntry[]>();
  for (const it of monthItems.value) {
    if (it.status !== "todo") continue;
    const d = new Date(it.start_at);
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const list = map.get(key);
    if (list) list.push(it);
    else map.set(key, [it]);
  }
  return map;
});

const cells = computed(() => {
  const year = cursor.value.getFullYear();
  const month = cursor.value.getMonth();
  const first = new Date(year, month, 1);
  const startWeek = first.getDay();
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const todayKey = (() => {
    const n = new Date();
    return `${n.getFullYear()}-${String(n.getMonth() + 1).padStart(2, "0")}-${String(n.getDate()).padStart(2, "0")}`;
  })();
  const out: Array<{ key: string; day: number | null; isToday: boolean; items: ScheduleEntry[] }> = [];
  for (let i = 0; i < startWeek; i++) out.push({ key: "", day: null, isToday: false, items: [] });
  for (let d = 1; d <= daysInMonth; d++) {
    const key = `${year}-${String(month + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
    out.push({ key, day: d, isToday: key === todayKey, items: byDay.value.get(key) ?? [] });
  }
  return out;
});

const monthLabel = computed(() => {
  const y = cursor.value.getFullYear();
  const m = cursor.value.getMonth() + 1;
  return t("schedule.monthLabel", { year: y, month: m });
});

function pad(n: number): string {
  return String(n).padStart(2, "0");
}
function fmtClock(ts: number): string {
  const d = new Date(ts);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

async function load() {
  const now = new Date();
  const start = new Date(now.getFullYear(), now.getMonth(), 1, 0, 0, 0, 0).getTime();
  const end = new Date(now.getFullYear(), now.getMonth() + 1, 1, 0, 0, 0, 0).getTime();
  loading.value = true;
  try {
    monthItems.value = (await listSchedules(start, end)).filter((i) => i.status === "todo");
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

async function toggleDone(item: ScheduleEntry) {
  try {
    await markScheduleStatus(item.id, "done");
    monthItems.value = monthItems.value.filter((i) => i.id !== item.id);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function openFull() {
  try {
    await scheduleOpen();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

onMounted(() => {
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
      <div v-if="loading" class="py-8 text-center text-[11px] text-dp-tertiary">
        {{ t("common.loading") }}
      </div>
      <template v-else>
        <div class="mb-2 flex items-center gap-2 px-0.5">
          <el-button size="small" text :icon="ArrowLeft" @click="cursor = new Date(cursor.getFullYear(), cursor.getMonth() - 1, 1)" />
          <span class="text-[12px] font-semibold text-dp-primary">{{ monthLabel }}</span>
          <el-button size="small" text :icon="ArrowRight" @click="cursor = new Date(cursor.getFullYear(), cursor.getMonth() + 1, 1)" />
          <el-button size="small" text :title="t('schedule.today')" @click="cursor = new Date()">
            {{ t("schedule.today") }}
          </el-button>
        </div>
        <div class="grid grid-cols-7 gap-1 px-0.5">
          <div
            v-for="w in ['日','一','二','三','四','五','六']"
            :key="w"
            class="text-center text-[10px] text-dp-tertiary py-1"
          >
            {{ w }}
          </div>
          <div
            v-for="cell in cells"
            :key="cell.key || 'empty'"
            class="min-h-[52px] rounded-[8px] border p-1 flex flex-col gap-0.5"
            :class="[
              cell.day === null ? 'border-transparent' : '',
              cell.isToday ? 'border-dp-accent bg-dp-tag-soft' : 'border-dp-card-border',
            ]"
          >
            <span class="text-[11px]" :class="cell.day === null ? 'text-dp-tertiary/40' : cell.isToday ? 'font-semibold text-dp-accent' : 'text-dp-muted'">
            {{ cell.day }}
            </span>
            <div v-if="cell.items.length" class="flex flex-col gap-0.5 mt-0.5">
              <div
                v-for="item in cell.items"
                :key="item.id"
                class="flex items-center gap-1 text-[10px] leading-tight"
              >
                <span class="tabular-nums text-dp-muted">{{ item.all_day ? t("schedule.allDay") : fmtClock(item.start_at) }}</span>
                <span class="truncate text-dp-secondary">{{ item.title }}</span>
                <el-button size="small" text :icon="Check" class="!p-0 !m-0" @click="toggleDone(item)" />
              </div>
            </div>
          </div>
        </div>
        <div class="mt-2 px-0.5 text-[10px] text-dp-tertiary">
          {{ t("schedule.calendarHint") }}
        </div>
      </template>
    </el-scrollbar>
  </div>
</template>
