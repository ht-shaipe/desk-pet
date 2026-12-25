<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { Calendar, Check, Clock, Delete, Edit, Plus } from "@element-plus/icons-vue";
import { deleteSchedule, listSchedules, markScheduleStatus, upsertSchedule } from "@/api/schedule";
import type { ScheduleEntry } from "@/types";

const { t } = useI18n();

const selectedDate = ref(new Date());
const loading = ref(false);
const items = ref<ScheduleEntry[]>([]);
const dialogVisible = ref(false);
const saving = ref(false);
const editing = ref<ScheduleEntry | null>(null);

interface FormState {
  id: string;
  title: string;
  note: string;
  date: string;
  startTime: string;
  endTime: string;
  allDay: boolean;
  remindBeforeMin: number | null;
  status: ScheduleEntry["status"];
}

const form = ref<FormState>(emptyForm());

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

function toDateStr(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function toTimeStr(d: Date): string {
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function startOfDayMs(dateStr: string): number {
  const [y, m, d] = dateStr.split("-").map(Number);
  return new Date(y, (m ?? 1) - 1, d ?? 1, 0, 0, 0, 0).getTime();
}

function endOfDayMs(dateStr: string): number {
  return startOfDayMs(dateStr) + 24 * 60 * 60 * 1000;
}

function parseLocal(dateStr: string, timeStr: string): number {
  const [y, m, d] = dateStr.split("-").map(Number);
  const [hh, mm] = timeStr.split(":").map(Number);
  return new Date(y, (m ?? 1) - 1, d ?? 1, hh ?? 0, mm ?? 0, 0, 0).getTime();
}

function emptyForm(): FormState {
  const d = new Date();
  d.setMinutes(0, 0, 0);
  d.setHours(d.getHours() + 1);
  const end = new Date(d.getTime() + 60 * 60 * 1000);
  return {
    id: "",
    title: "",
    note: "",
    date: toDateStr(selectedDate.value),
    startTime: toTimeStr(d),
    endTime: toTimeStr(end),
    allDay: false,
    remindBeforeMin: 10,
    status: "todo",
  };
}

const selectedDateStr = computed(() => toDateStr(selectedDate.value));

const dayLabel = computed(() => {
  const today = toDateStr(new Date());
  const key = selectedDateStr.value === today ? "schedule.today" : "schedule.selectedDay";
  return t(key, { date: selectedDateStr.value });
});

const sortedItems = computed(() => {
  return [...items.value].sort((a, b) => {
    if (a.status === "done" && b.status !== "done") return 1;
    if (a.status !== "done" && b.status === "done") return -1;
    return a.start_at - b.start_at;
  });
});

function formatTime(ts: number): string {
  const d = new Date(ts);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function timeLabel(item: ScheduleEntry): string {
  if (item.all_day) return t("schedule.allDay");
  const start = formatTime(item.start_at);
  if (item.end_at) return `${start} - ${formatTime(item.end_at)}`;
  return start;
}

function remindLabel(min: number | null): string {
  if (min === null) return t("schedule.remind.none");
  if (min === 0) return t("schedule.remind.atTime");
  return t("schedule.remind.minutesBefore", { n: min });
}

async function load() {
  loading.value = true;
  try {
    const start = startOfDayMs(selectedDateStr.value);
    const end = endOfDayMs(selectedDateStr.value);
    items.value = await listSchedules(start, end);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

function goToday() {
  selectedDate.value = new Date();
}

function openCreate() {
  editing.value = null;
  const f = emptyForm();
  f.date = selectedDateStr.value;
  form.value = f;
  dialogVisible.value = true;
}

function openEdit(item: ScheduleEntry) {
  editing.value = item;
  const start = new Date(item.start_at);
  const end = new Date(item.end_at ?? item.start_at + 60 * 60 * 1000);
  form.value = {
    id: item.id,
    title: item.title,
    note: item.note,
    date: toDateStr(start),
    startTime: toTimeStr(start),
    endTime: toTimeStr(end),
    allDay: item.all_day,
    remindBeforeMin: item.remind_before_min,
    status: item.status,
  };
  dialogVisible.value = true;
}

async function save() {
  const f = form.value;
  const title = f.title.trim();
  if (!title) {
    ElMessage.warning(t("schedule.titleRequired"));
    return;
  }
  const startAt = f.allDay ? startOfDayMs(f.date) : parseLocal(f.date, f.startTime);
  const endAt = f.allDay ? startOfDayMs(f.date) + 24 * 60 * 60 * 1000 - 1 : parseLocal(f.date, f.endTime);
  if (!f.allDay && endAt < startAt) {
    ElMessage.warning(t("schedule.endBeforeStart"));
    return;
  }
  const prev = editing.value;
  const now = Date.now();
  const remindChanged = prev ? prev.remind_before_min !== f.remindBeforeMin || prev.start_at !== startAt : true;
  const item: ScheduleEntry = {
    id: f.id,
    title,
    note: f.note.trim(),
    start_at: startAt,
    end_at: endAt,
    all_day: f.allDay,
    remind_before_min: f.remindBeforeMin,
    reminded_at: remindChanged ? null : (prev?.reminded_at ?? null),
    status: f.status,
    created_at: prev?.created_at ?? now,
    updated_at: now,
  };
  saving.value = true;
  try {
    await upsertSchedule(item);
    dialogVisible.value = false;
    const [y, m, d] = f.date.split("-").map(Number);
    const next = new Date(y, (m ?? 1) - 1, d ?? 1);
    const same = toDateStr(next) === selectedDateStr.value;
    selectedDate.value = next;
    if (same) {
      await load();
    }
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

async function remove(item: ScheduleEntry) {
  try {
    await ElMessageBox.confirm(t("schedule.deleteConfirm", { title: item.title }), t("common.confirm"), {
      type: "warning",
      confirmButtonText: t("common.delete"),
      cancelButtonText: t("common.cancel"),
    });
  } catch {
    return;
  }
  try {
    await deleteSchedule(item.id);
    await load();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function toggleDone(item: ScheduleEntry) {
  const next = item.status === "done" ? "todo" : "done";
  try {
    await markScheduleStatus(item.id, next);
    item.status = next;
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(selectedDateStr, () => {
  void load();
});

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="view-root">
    <div class="view-toolbar gap-2">
      <span class="toolbar-title shrink-0">{{ t("schedule.title") }}</span>
      <div class="ml-auto flex min-w-0 items-center gap-1.5">
        <el-button size="small" text @click="goToday">{{ t("schedule.todayBtn") }}</el-button>
        <el-date-picker
          v-model="selectedDate"
          type="date"
          size="small"
          :clearable="false"
          class="!w-[132px]"
        />
        <el-button size="small" type="primary" :icon="Plus" @click="openCreate">
          {{ t("schedule.new") }}
        </el-button>
      </div>
    </div>

    <el-scrollbar class="view-scroll">
      <div class="mb-2 flex items-center gap-1.5 px-0.5 text-[11px] text-dp-tertiary">
        <el-icon :size="12"><Calendar /></el-icon>
        <span>{{ dayLabel }}</span>
        <span class="ml-auto tabular-nums">{{ t("schedule.count", { n: sortedItems.length }) }}</span>
      </div>

      <div v-if="loading" class="py-8 text-center text-[11px] text-dp-tertiary">
        {{ t("common.loading") }}
      </div>
      <el-empty
        v-else-if="sortedItems.length === 0"
        :description="t('schedule.empty')"
        :image-size="64"
      />
      <div v-else class="flex flex-col gap-1.5 pb-1">
        <div
          v-for="item in sortedItems"
          :key="item.id"
          class="group flex items-start gap-2 rounded-xl border border-dp-card-border bg-dp-card-bg px-2.5 py-2 transition-colors duration-150 hover:border-dp-card-hover-border"
          :class="item.status === 'done' ? 'opacity-60' : ''"
        >
          <button
            type="button"
            class="mt-0.5 inline-flex size-[18px] shrink-0 items-center justify-center rounded-[5px] border transition-colors duration-150"
            :class="item.status === 'done'
              ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
              : 'border-dp-card-border bg-dp-btn-bg text-transparent hover:border-dp-accent'"
            :title="item.status === 'done' ? t('schedule.markTodo') : t('schedule.markDone')"
            @click="toggleDone(item)"
          >
            <el-icon :size="11"><Check /></el-icon>
          </button>

          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-1.5">
              <span
                class="truncate text-[12px] font-medium text-dp-primary"
                :class="item.status === 'done' ? 'line-through text-dp-muted' : ''"
              >
                {{ item.title }}
              </span>
              <span
                v-if="item.remind_before_min !== null && item.status === 'todo'"
                class="inline-flex shrink-0 items-center gap-0.5 rounded-full bg-dp-tag-soft px-1.5 py-0.5 text-[9px] text-[var(--dp-accent-text)]"
                :title="remindLabel(item.remind_before_min)"
              >
                <el-icon :size="9"><Clock /></el-icon>
                {{ remindLabel(item.remind_before_min) }}
              </span>
            </div>
            <div class="mt-0.5 flex items-center gap-2 text-[10px] text-dp-tertiary">
              <span class="tabular-nums">{{ timeLabel(item) }}</span>
              <span v-if="item.note" class="min-w-0 truncate">{{ item.note }}</span>
            </div>
          </div>

          <div class="flex shrink-0 items-center gap-0.5">
            <el-button size="small" text :icon="Edit" @click="openEdit(item)" />
            <el-button size="small" text :icon="Delete" @click="remove(item)" />
          </div>
        </div>
      </div>
    </el-scrollbar>

    <el-dialog
      v-model="dialogVisible"
      :title="editing ? t('schedule.editTitle') : t('schedule.newTitle')"
      width="420px"
      :close-on-click-modal="false"
    >
      <div class="flex flex-col gap-3">
        <el-input v-model="form.title" :placeholder="t('schedule.field.title')" maxlength="80" show-word-limit />
        <div class="flex items-center gap-2">
          <el-date-picker
            v-model="form.date"
            type="date"
            value-format="YYYY-MM-DD"
            :clearable="false"
            class="!w-[160px]"
          />
          <el-switch v-model="form.allDay" :active-text="t('schedule.allDay')" />
        </div>
        <div v-if="!form.allDay" class="flex items-center gap-2">
          <el-time-picker
            v-model="form.startTime"
            format="HH:mm"
            value-format="HH:mm"
            :clearable="false"
            class="!w-[120px]"
            :placeholder="t('schedule.field.start')"
          />
          <span class="text-dp-tertiary">-</span>
          <el-time-picker
            v-model="form.endTime"
            format="HH:mm"
            value-format="HH:mm"
            :clearable="false"
            class="!w-[120px]"
            :placeholder="t('schedule.field.end')"
          />
        </div>
        <div class="flex items-center gap-2">
          <span class="w-14 shrink-0 text-[11px] text-dp-muted">{{ t("schedule.field.remind") }}</span>
          <el-select v-model="form.remindBeforeMin" class="flex-1">
            <el-option :value="null" :label="t('schedule.remind.none')" />
            <el-option :value="0" :label="t('schedule.remind.atTime')" />
            <el-option :value="5" :label="t('schedule.remind.minutesBefore', { n: 5 })" />
            <el-option :value="10" :label="t('schedule.remind.minutesBefore', { n: 10 })" />
            <el-option :value="30" :label="t('schedule.remind.minutesBefore', { n: 30 })" />
            <el-option :value="60" :label="t('schedule.remind.minutesBefore', { n: 60 })" />
            <el-option :value="1440" :label="t('schedule.remind.dayBefore')" />
          </el-select>
        </div>
        <el-input
          v-model="form.note"
          type="textarea"
          :rows="3"
          resize="none"
          :placeholder="t('schedule.field.note')"
          maxlength="500"
          show-word-limit
        />
      </div>
      <template #footer>
        <el-button @click="dialogVisible = false">{{ t("common.cancel") }}</el-button>
        <el-button type="primary" :loading="saving" @click="save">{{ t("common.save") }}</el-button>
      </template>
    </el-dialog>
  </div>
</template>
