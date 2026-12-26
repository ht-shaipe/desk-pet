<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { ArrowDown, ArrowRight, Calendar, Check, Clock, Close, Delete, Edit, List, MagicStick, Plus, WarnTriangleFilled } from "@element-plus/icons-vue";
import {
  addScheduleSubtask,
  deleteSchedule,
  deleteScheduleSubtask,
  listScheduleSubtasks,
  listSchedules,
  markScheduleStatus,
  updateScheduleSubtask,
  upsertSchedule,
} from "@/api/schedule";
import { parseReminder } from "@/lib/reminderParse";
import { useNotificationStore } from "@/stores/notifications";
import type { ScheduleEntry, ScheduleSubtask } from "@/types";

const { t, locale } = useI18n();
const notif = useNotificationStore();

const selectedDate = ref(new Date());
const statusFilter = ref<"all" | "todo" | "done" | "cancelled">("all");
const loading = ref(false);
const items = ref<ScheduleEntry[]>([]);
const dialogVisible = ref(false);
const saving = ref(false);
const editing = ref<ScheduleEntry | null>(null);

/* ---------- 自然语言快速添加 ---------- */
const quickText = ref("");
const quickParsed = computed(() => {
  const text = quickText.value.trim();
  return text ? parseReminder(text, new Date()) : null;
});
const quickUnderstood = computed(() => {
  const p = quickParsed.value;
  if (!p) {
    return "";
  }
  const fmt = new Intl.DateTimeFormat(locale.value === "en" ? "en-US" : "zh-CN", p.allDay
    ? { month: "numeric", day: "numeric" }
    : { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
  return `${fmt.format(p.start)} · ${p.title}`;
});

async function quickAdd() {
  const p = parseReminder(quickText.value, new Date());
  if (!p) {
    ElMessage.warning(t("schedule.quickFail"));
    return;
  }
  const now = Date.now();
  const startAt = p.start.getTime();
  const item: ScheduleEntry = {
    id: "",
    title: p.title,
    note: "",
    tags: [],
    start_at: startAt,
    end_at: p.allDay ? startAt + 24 * 60 * 60 * 1000 - 1 : startAt + 60 * 60 * 1000,
    all_day: p.allDay,
    remind_before_min: 10,
    reminded_at: null,
    status: "todo",
    created_at: now,
    updated_at: now,
  };
  try {
    await upsertSchedule(item);
    quickText.value = "";
    selectedDate.value = p.start;
    await load();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 子任务（kanri 式 Card.tasks：name + done） ---------- */
const subtasksBySchedule = ref<Record<string, ScheduleSubtask[]>>({});
const expandedSubtask = ref<Record<string, boolean>>({});
const newSubtaskName = ref<Record<string, string>>({});
const tagInput = ref("");

function addTag() {
  const tag = tagInput.value.trim();
  if (!tag) return;
  if (!form.value.tags.includes(tag)) {
    form.value.tags = [...form.value.tags, tag];
  }
  tagInput.value = "";
}

function removeTag(tag: string) {
  form.value.tags = form.value.tags.filter((x) => x !== tag);
}

function subtasksOf(item: ScheduleEntry): ScheduleSubtask[] {
  return subtasksBySchedule.value[item.id] ?? [];
}

async function loadSubtasks(item: ScheduleEntry) {
  try {
    subtasksBySchedule.value[item.id] = await listScheduleSubtasks(item.id);
  } catch {
    // 静默
  }
}

function isExpanded(item: ScheduleEntry): boolean {
  return expandedSubtask.value[item.id] ?? false;
}

function toggleExpand(item: ScheduleEntry) {
  expandedSubtask.value[item.id] = !isExpanded(item);
  if (isExpanded(item)) {
    void loadSubtasks(item);
  }
}

async function addSubtask(item: ScheduleEntry) {
  const name = (newSubtaskName.value[item.id] ?? "").trim();
  if (!name) return;
  try {
    const st = await addScheduleSubtask(item.id, name);
    subtasksBySchedule.value[item.id] = [...subtasksOf(item), st];
    newSubtaskName.value[item.id] = "";
    if (!isExpanded(item)) {
      expandedSubtask.value[item.id] = true;
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function toggleSubtaskDone(item: ScheduleEntry, st: ScheduleSubtask) {
  const next = !st.done;
  // 乐观更新
  subtasksBySchedule.value[item.id] = subtasksOf(item).map((x) => (x.id === st.id ? { ...x, done: next } : x));
  try {
    await updateScheduleSubtask(st.id, { done: next });
  } catch (e) {
    subtasksBySchedule.value[item.id] = subtasksOf(item).map((x) => (x.id === st.id ? { ...x, done: st.done } : x));
    ElMessage.error(String(e));
  }
}

async function removeSubtask(item: ScheduleEntry, st: ScheduleSubtask) {
  subtasksBySchedule.value[item.id] = subtasksOf(item).filter((x) => x.id !== st.id);
  try {
    await deleteScheduleSubtask(st.id);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

interface FormState {
  id: string;
  title: string;
  note: string;
  tags: string[];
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
    tags: [],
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

const filteredItems = computed(() => {
  if (statusFilter.value === "all") return sortedItems.value;
  return sortedItems.value.filter((i) => i.status === statusFilter.value);
});

const statusOptions = computed(() => [
  { value: "all", label: t("schedule.statusAll") },
  { value: "todo", label: t("schedule.statusTodo") },
  { value: "done", label: t("schedule.statusDone") },
  { value: "cancelled", label: t("schedule.statusCancelled") },
]);

const sortedItems = computed(() => {
  return [...items.value].sort((a, b) => {
    if (a.status === "done" && b.status !== "done") return 1;
    if (a.status !== "done" && b.status === "done") return -1;
    return a.start_at - b.start_at;
  });
});

/** 子任务进度（kanri 式 2/3 徽标）。 */
function subtaskStatsOf(item: ScheduleEntry): { done: number; total: number } {
  const list = subtasksOf(item);
  return {
    done: list.filter((st) => st.done).length,
    total: list.length,
  };
}

/** 到期未完成（已过 start_at 且仍 todo）。 */
function isDueOverdue(item: ScheduleEntry): boolean {
  return item.status === "todo" && !item.all_day && item.start_at <= Date.now();
}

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
    tags: item.tags ?? [],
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
    tags: f.tags,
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
  notif.clear();
  void load();
});
</script>

<template>
  <div class="view-root">
    <!-- 工具栏：sticky 毛玻璃，内容滚动时透出（apple-design 材质语言） -->
    <div class="sticky top-0 z-10 flex items-center gap-2 px-3 pt-2.5 pb-2 bg-[color-mix(in_srgb,var(--dp-panel-bg)_72%,transparent)] backdrop-blur-md border-b border-dp-divider/60">
      <span class="toolbar-title shrink-0">{{ t("schedule.title") }}</span>
      <div class="ml-auto flex min-w-0 items-center gap-1.5">
        <el-radio-group v-model="statusFilter" size="small">
          <el-radio-button
            v-for="opt in statusOptions"
            :key="opt.value"
            :value="opt.value"
          >
            {{ opt.label }}
          </el-radio-button>
        </el-radio-group>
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

    <div class="px-3 pt-2">
      <el-input
        v-model="quickText"
        size="small"
        clearable
        :placeholder="t('schedule.quickPh')"
        class="[&_.el-input\_\_inner]:text-[12px]"
        @keyup.enter="quickAdd"
      >
        <template #prefix>
          <el-icon><MagicStick /></el-icon>
        </template>
      </el-input>
      <div v-if="quickUnderstood" class="mt-1 text-[11px] text-dp-tertiary">
        {{ t("schedule.quickUnderstood", { when: quickUnderstood }) }}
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
        v-else-if="filteredItems.length === 0"
        :description="t('schedule.empty')"
        :image-size="64"
      />
      <div v-else class="flex flex-col gap-1.5 pb-1">
        <div
          v-for="item in filteredItems"
          :key="item.id"
          class="group flex items-start gap-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2 shadow-dp-card transition-[color,background-color,border-color,box-shadow] duration-150 hover:border-dp-card-hover-border hover:shadow-dp-card-hover before:content-[''] before:absolute before:inset-0 before:rounded-[10px] before:shadow-[inset_0_1px_0_rgba(255,255,255,0.5)] before:pointer-events-none"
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
              <!-- 子任务进度徽标（kanri 式 2/3） -->
              <span
                v-if="subtaskStatsOf(item).total > 0"
                class="inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-px text-[9px] tabular-nums"
                :class="subtaskStatsOf(item).done === subtaskStatsOf(item).total
                  ? 'bg-dp-tag-soft text-[var(--dp-accent-text)]'
                  : 'bg-dp-btn-bg text-dp-tertiary'"
              >
                <el-icon :size="9"><List /></el-icon>
                {{ subtaskStatsOf(item).done }}/{{ subtaskStatsOf(item).total }}
              </span>
              <!-- 到期徽标（kanri 式：过期红 / 完成绿） -->
              <span
                v-if="item.status === 'todo' && isDueOverdue(item)"
                class="inline-flex shrink-0 items-center gap-0.5 rounded-full px-1.5 py-px text-[9px] text-[var(--el-color-danger)]"
                :title="t('schedule.overdue')"
              >
                <el-icon :size="9"><WarnTriangleFilled /></el-icon>
                {{ t("schedule.overdue") }}
              </span>
              <span
                v-if="item.tags && item.tags.length"
                class="ml-1 flex shrink-0 items-center gap-1"
              >
                <span
                  v-for="tag in item.tags"
                  :key="tag"
                  class="rounded-full bg-dp-tag-soft px-1.5 py-px text-[9px] text-[var(--dp-accent-text)]"
                >
                  {{ tag }}
                </span>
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
            <!-- 子任务（kanri 式 Card.tasks） -->
            <div v-if="isExpanded(item)" class="mt-1.5 flex flex-col gap-1 border-t border-dp-divider pt-1.5">
              <div v-if="subtaskStatsOf(item).total > 0" class="flex items-center gap-1 text-[10px] text-dp-tertiary">
                <el-icon :size="10"><List /></el-icon>
                {{ subtaskStatsOf(item).done }}/{{ subtaskStatsOf(item).total }}
                {{ t("schedule.subtaskProgress") }}
              </div>
              <div
                v-for="st in subtasksOf(item)"
                :key="st.id"
                class="group flex items-center gap-1.5 text-[11px]"
              >
                <button
                  type="button"
                  class="inline-flex size-[14px] shrink-0 items-center justify-center rounded-[4px] border transition-colors duration-150"
                  :class="st.done
                    ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
                    : 'border-dp-card-border bg-dp-btn-bg text-transparent hover:border-dp-accent'"
                  @click="toggleSubtaskDone(item, st)"
                >
                  <el-icon :size="9"><Check /></el-icon>
                </button>
                <span class="flex-1 truncate" :class="st.done ? 'line-through text-dp-muted' : 'text-dp-secondary'">{{ st.name }}</span>
                <el-button size="small" text :icon="Delete" @click="removeSubtask(item, st)" />
              </div>
              <div class="flex items-center gap-1.5 pt-0.5">
                <el-input
                  v-model="newSubtaskName[item.id]"
                  size="small"
                  :placeholder="t('schedule.subtaskPlaceholder')"
                  class="!h-[24px]"
                  @keyup.enter="addSubtask(item)"
                />
                <el-button size="small" text :icon="Plus" @click="addSubtask(item)" />
              </div>
            </div>
          </div>

          <div class="flex shrink-0 items-center gap-0.5">
            <el-button
              size="small"
              text
              :icon="isExpanded(item) ? ArrowDown : ArrowRight"
              @click="toggleExpand(item)"
            />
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
        <!-- 标签（kanri 式 Card.tags） -->
        <div class="flex flex-col gap-1.5">
          <span class="text-[11px] text-dp-muted">{{ t("schedule.field.tags") }}</span>
          <div class="flex flex-wrap items-center gap-1.5 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2 py-1.5">
            <span
              v-for="tag in form.tags"
              :key="tag"
              class="inline-flex items-center gap-1 rounded-full bg-dp-tag-soft px-1.5 py-px text-[10px] text-[var(--dp-accent-text)]"
            >
              {{ tag }}
              <button type="button" class="cursor-pointer" @click="removeTag(tag)">
                <el-icon :size="9"><Close /></el-icon>
              </button>
            </span>
            <el-input
              v-model="tagInput"
              size="small"
              :placeholder="t('schedule.field.tagHint')"
              class="!h-[24px] !w-[110px]"
              @keyup.enter="addTag"
            />
          </div>
        </div>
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
