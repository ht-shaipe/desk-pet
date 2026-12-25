<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { Calendar, Check, Plus } from "@element-plus/icons-vue";
import { listSchedules, markScheduleStatus, scheduleOpen } from "@/api/schedule";
import type { ScheduleEntry } from "@/types";

const { t } = useI18n();

const items = ref<ScheduleEntry[]>([]);
const loading = ref(false);

function pad(n: number): string {
  return String(n).padStart(2, "0");
}
function fmtClock(ts: number): string {
  const d = new Date(ts);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
function timeLabel(item: ScheduleEntry): string {
  return item.all_day ? t("schedule.allDay") : fmtClock(item.start_at);
}

async function load() {
  const now = new Date();
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0).getTime();
  const end = start + 24 * 60 * 60 * 1000;
  loading.value = true;
  try {
    items.value = (await listSchedules(start, end)).filter((i) => i.status === "todo");
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

async function toggleDone(item: ScheduleEntry) {
  try {
    await markScheduleStatus(item.id, "done");
    items.value = items.value.filter((i) => i.id !== item.id);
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
        <el-button size="small" text :icon="Calendar" :title="t('dashboard.openSchedule')" @click="openFull">
          {{ t("dashboard.openSchedule") }}
        </el-button>
        <el-button size="small" type="primary" :icon="Plus" @click="openFull">
          {{ t("schedule.new") }}
        </el-button>
      </div>
    </div>

    <el-scrollbar class="view-scroll">
      <div v-if="loading" class="py-8 text-center text-[11px] text-dp-tertiary">
        {{ t("common.loading") }}
      </div>
      <el-empty v-else-if="items.length === 0" :description="t('schedule.empty')" :image-size="64" />
      <div v-else class="flex flex-col gap-1.5 pb-1">
        <div
          v-for="item in items"
          :key="item.id"
          class="flex items-center gap-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2"
        >
          <span class="w-[38px] shrink-0 tabular-nums text-[11px] text-dp-muted">
            {{ timeLabel(item) }}
          </span>
          <span class="flex-1 truncate text-[12px] text-dp-secondary">{{ item.title }}</span>
          <el-button
            size="small"
            text
            :icon="Check"
            :title="t('schedule.markDone')"
            @click="toggleDone(item)"
          />
          <el-button size="small" text :icon="Calendar" @click="openFull" />
        </div>
      </div>
    </el-scrollbar>
  </div>
</template>
