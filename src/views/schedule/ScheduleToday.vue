<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  Check,
  Clock,
  Delete,
  Edit,
  List,
  MagicStick,
  Medal,
  Plus,
  WarnTriangleFilled,
} from "@element-plus/icons-vue";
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
import {
  DAY_MS,
  addDays,
  calcStreak,
  dateKey,
  endOfDay,
  fmtClock,
  formatDayTitle,
  startOfDay,
  summarize,
} from "@/lib/schedule";
import type { ScheduleEntry, ScheduleSubtask } from "@/types";

const props = defineProps<{
  date: Date;
  reloadToken: number;
}>();

const emit = defineEmits<{
  (e: "update:date", d: Date): void;
  (e: "create", dateKey: string): void;
  (e: "edit", item: ScheduleEntry): void;
}>();

const { t, locale } = useI18n();
const isEn = computed(() => locale.value === "en");

type StatusFilter = "all" | "todo" | "done" | "cancelled";

const loading = ref(false);
const items = ref<ScheduleEntry[]>([]);
const now = ref(Date.now());
const statusFilter = ref<StatusFilter>("all");
const streak = ref(0);

/* ---------- 加载 ---------- */
let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const list = await listSchedules(startOfDay(props.date), endOfDay(props.date));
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

async function loadStreak() {
  try {
    const todayStart = startOfDay(new Date());
    const list = await listSchedules(todayStart - 59 * DAY_MS, todayStart + DAY_MS);
    streak.value = calcStreak(list);
  } catch {
    streak.value = 0;
  }
}

/* ---------- 今日概览 ---------- */
const summary = computed(() => summarize(items.value, now.value));
const RING_CIRC = 2 * Math.PI * 18;
const progressPct = computed(() => (summary.value.total > 0 ? summary.value.done / summary.value.total : 0));
const ringOffset = computed(() => RING_CIRC * (1 - Math.min(1, progressPct.value)));

const dayTitle = computed(() => formatDayTitle(props.date, isEn.value));

const greeting = computed(() => {
  const h = new Date().getHours();
  if (h < 5 || h >= 18) {
    return t("schedule.hero.evening");
  }
  return h < 12 ? t("schedule.hero.morning") : t("schedule.hero.afternoon");
});

const heroHint = computed(() => {
  const s = summary.value;
  if (s.total === 0) {
    return t("schedule.hero.hintEmpty");
  }
  if (s.todo === 0 && s.done > 0) {
    return t("schedule.hero.hintAllDone");
  }
  return t("schedule.hero.hintTodo", { n: s.todo });
});

const heroStats = computed(() => {
  const s = summary.value;
  const list = [
    { key: "todo", label: t("schedule.hero.todo"), n: s.todo, dot: "bg-dp-accent" },
    { key: "done", label: t("schedule.hero.done"), n: s.done, dot: "bg-[var(--el-color-success)]" },
    { key: "overdue", label: t("schedule.hero.overdue"), n: s.overdue, dot: "bg-[var(--el-color-danger)]" },
  ];
  if (s.cancelled > 0) {
    list.push({ key: "cancelled", label: t("schedule.hero.cancelled"), n: s.cancelled, dot: "bg-[var(--dp-text-tertiary)]" });
  }
  return list;
});

/* ---------- 日期切换 ---------- */
const dateProxy = computed({
  get: () => props.date,
  set: (d: Date | null) => {
    if (d) {
      emit("update:date", d);
    }
  },
});

function shiftDay(delta: number) {
  emit("update:date", addDays(props.date, delta));
}

function goToday() {
  emit("update:date", new Date());
}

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
    end_at: p.allDay ? startAt + DAY_MS - 1 : startAt + 60 * 60 * 1000,
    all_day: p.allDay,
    remind_before_min: 10,
    reminded_at: null,
    end_reminded_at: null,
    subtask_count: 0,
    subtask_done_count: 0,
    status: "todo",
    created_at: now,
    updated_at: now,
  };
  try {
    await upsertSchedule(item);
    quickText.value = "";
    if (dateKey(p.start) === dateKey(props.date)) {
      await load();
      void loadStreak();
    } else {
      emit("update:date", p.start);
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

/* ---------- 状态筛选 ---------- */
const statusOptions = computed(() => {
  const s = summary.value;
  return [
    { value: "all" as const, label: t("schedule.statusAll"), count: s.total },
    { value: "todo" as const, label: t("schedule.statusTodo"), count: s.todo },
    { value: "done" as const, label: t("schedule.statusDone"), count: s.done },
    { value: "cancelled" as const, label: t("schedule.statusCancelled"), count: s.cancelled },
  ];
});

const sortedItems = computed(() => {
  return [...items.value].sort((a, b) => {
    if (a.status === "done" && b.status !== "done") return 1;
    if (a.status !== "done" && b.status === "done") return -1;
    return a.start_at - b.start_at;
  });
});

const filteredItems = computed(() => {
  if (statusFilter.value === "all") return sortedItems.value;
  return sortedItems.value.filter((i) => i.status === statusFilter.value);
});

/* ---------- 子任务（kanri 式 Card.tasks：name + done） ---------- */
const subtasksBySchedule = ref<Record<string, ScheduleSubtask[]>>({});
const expandedSubtask = ref<Record<string, boolean>>({});
const newSubtaskName = ref<Record<string, string>>({});

function subtasksOf(item: ScheduleEntry): ScheduleSubtask[] {
  return subtasksBySchedule.value[item.id] ?? [];
}

function syncSubtaskStats(item: ScheduleEntry, list = subtasksOf(item)) {
  item.subtask_count = list.length;
  item.subtask_done_count = list.filter((st) => st.done).length;
}

async function loadSubtasks(item: ScheduleEntry) {
  try {
    const list = await listScheduleSubtasks(item.id);
    subtasksBySchedule.value[item.id] = list;
    syncSubtaskStats(item, list);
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
    syncSubtaskStats(item);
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
  subtasksBySchedule.value[item.id] = subtasksOf(item).map((x) => (x.id === st.id ? { ...x, done: next } : x));
  syncSubtaskStats(item);
  try {
    await updateScheduleSubtask(st.id, { done: next });
  } catch (e) {
    subtasksBySchedule.value[item.id] = subtasksOf(item).map((x) => (x.id === st.id ? { ...x, done: st.done } : x));
    syncSubtaskStats(item);
    ElMessage.error(String(e));
  }
}

async function removeSubtask(item: ScheduleEntry, st: ScheduleSubtask) {
  const previous = subtasksOf(item);
  subtasksBySchedule.value[item.id] = previous.filter((x) => x.id !== st.id);
  syncSubtaskStats(item);
  try {
    await deleteScheduleSubtask(st.id);
  } catch (e) {
    subtasksBySchedule.value[item.id] = previous;
    syncSubtaskStats(item);
    ElMessage.error(String(e));
  }
}

function subtaskStatsOf(item: ScheduleEntry): { done: number; total: number } {
  const loaded = subtasksBySchedule.value[item.id];
  return loaded
    ? { done: loaded.filter((st) => st.done).length, total: loaded.length }
    : { done: item.subtask_done_count, total: item.subtask_count };
}

/* ---------- 条目展示与操作 ---------- */
function isDueOverdue(item: ScheduleEntry): boolean {
  return item.status === "todo" && !item.all_day && (item.end_at ?? item.start_at) <= now.value;
}

function timeLabel(item: ScheduleEntry): string {
  if (item.all_day) return t("schedule.allDay");
  const start = fmtClock(item.start_at);
  if (item.end_at) return `${start} - ${fmtClock(item.end_at)}`;
  return start;
}

function remindLabel(min: number | null): string {
  if (min === null) return t("schedule.remind.none");
  if (min === 0) return t("schedule.remind.atTime");
  if (min === 1440) return t("schedule.remind.dayBefore");
  return t("schedule.remind.minutesBefore", { n: min });
}

function endRemindLabel(min: number | null): string {
  if (min === null) return "";
  if (min === 0) return t("schedule.endReminderAtTime");
  return t("schedule.endReminderLabel", { n: min });
}

async function toggleDone(item: ScheduleEntry) {
  const next = item.status === "done" ? "todo" : "done";
  try {
    await markScheduleStatus(item.id, next);
    item.status = next;
    void loadStreak();
  } catch (e) {
    ElMessage.error(String(e));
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
    void loadStreak();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(
  () => [props.date.getTime(), props.reloadToken] as const,
  () => {
    void load();
    void loadStreak();
  },
);

let clockTimer: ReturnType<typeof setInterval> | undefined;

onMounted(() => {
  void load();
  void loadStreak();
  clockTimer = setInterval(() => {
    now.value = Date.now();
  }, 30_000);
});

onBeforeUnmount(() => {
  if (clockTimer !== undefined) {
    clearInterval(clockTimer);
  }
});
</script>

<template>
  <div class="flex flex-col gap-2 pb-2">
    <!-- 日期切换 -->
    <div class="flex items-center gap-1">
      <el-button
        size="small"
        text
        :icon="ArrowLeft"
        :title="t('schedule.prevDay')"
        :aria-label="t('schedule.prevDay')"
        @click="shiftDay(-1)"
      />
      <span class="text-[13px] font-semibold text-dp-primary">{{ dayTitle }}</span>
      <el-button
        size="small"
        text
        :icon="ArrowRight"
        :title="t('schedule.nextDay')"
        :aria-label="t('schedule.nextDay')"
        @click="shiftDay(1)"
      />
      <el-button size="small" text @click="goToday">{{ t("schedule.todayBtn") }}</el-button>
      <el-date-picker
        v-model="dateProxy"
        type="date"
        size="small"
        :clearable="false"
        class="ml-auto !w-[132px]"
      />
    </div>

    <!-- 今日概览 -->
    <div class="relative overflow-hidden rounded-dp-xl border border-dp-card-border bg-dp-card-bg px-3.5 py-3 shadow-dp-card">
      <div class="flex items-center gap-3.5">
        <div class="relative size-[58px] shrink-0">
          <svg viewBox="0 0 44 44" class="size-full -rotate-90" aria-hidden="true">
            <circle cx="22" cy="22" r="18" fill="none" stroke-width="4.5" class="[stroke:var(--dp-divider)]" />
            <circle
              cx="22"
              cy="22"
              r="18"
              fill="none"
              stroke-width="4.5"
              stroke-linecap="round"
              class="[stroke:var(--dp-accent)] transition-[stroke-dashoffset] duration-200 ease-out motion-reduce:transition-none"
              :stroke-dasharray="RING_CIRC"
              :stroke-dashoffset="ringOffset"
            />
          </svg>
          <div class="absolute inset-0 flex flex-col items-center justify-center">
            <span class="text-[14px] font-semibold leading-none tabular-nums text-dp-primary">
              {{ summary.done }}/{{ summary.total }}
            </span>
            <span class="mt-0.5 text-[11px] leading-none tabular-nums text-dp-tertiary">{{ summary.rate }}%</span>
          </div>
        </div>
        <div class="min-w-0 flex-1">
          <div class="flex items-baseline gap-1.5">
            <span class="text-[14px] font-semibold text-dp-primary">{{ greeting }}</span>
            <span class="truncate text-[11px] text-dp-tertiary">{{ dayTitle }}</span>
          </div>
          <div class="mt-1 truncate text-[12px] text-dp-secondary">{{ heroHint }}</div>
          <div class="mt-1.5 flex flex-wrap items-center gap-1.5">
            <span
              v-for="stat in heroStats"
              :key="stat.key"
              class="inline-flex items-center gap-1 rounded-full bg-dp-btn-bg px-2 py-0.5 text-[11px] text-dp-secondary"
            >
              <i class="size-[6px] shrink-0 rounded-full" :class="stat.dot" />
              {{ stat.label }}
              <b class="font-semibold tabular-nums text-dp-primary">{{ stat.n }}</b>
            </span>
          </div>
        </div>
      </div>
      <div v-if="streak > 0" class="mt-2 flex items-center gap-1 border-t border-dp-divider pt-1.5 text-[11px] text-dp-tertiary">
        <el-icon :size="11" class="text-dp-accent"><Medal /></el-icon>
        {{ t("schedule.hero.streak", { n: streak }) }}
      </div>
    </div>

    <!-- 自然语言快速添加 -->
    <div>
      <el-input
        v-model="quickText"
        size="small"
        clearable
        :placeholder="t('schedule.quickPh')"
        class="[&_.el-input\_\_inner]:text-[13px]"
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

    <!-- 状态筛选 -->
    <div class="flex flex-wrap items-center gap-1.5">
      <button
        v-for="opt in statusOptions"
        :key="opt.value"
        type="button"
        class="inline-flex items-center gap-1 rounded-full border px-2 py-[3px] text-[11px] transition-dp focus-ring"
        :class="statusFilter === opt.value
          ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
          : 'border-dp-card-border bg-dp-card-bg text-dp-tertiary hover:text-dp-secondary'"
        @click="statusFilter = opt.value"
      >
        {{ opt.label }}
        <span class="tabular-nums opacity-70">{{ opt.count }}</span>
      </button>
      <span class="ml-auto text-[11px] tabular-nums text-dp-tertiary">
        {{ t("schedule.count", { n: filteredItems.length }) }}
      </span>
    </div>

    <!-- 当日列表 -->
    <div v-if="loading" class="py-8 text-center text-[12px] text-dp-tertiary">
      {{ t("common.loading") }}
    </div>
    <div v-else-if="filteredItems.length === 0" class="flex flex-col items-center gap-2 py-8">
      <el-empty :description="t('schedule.empty')" :image-size="56" />
      <el-button size="small" :icon="Plus" @click="emit('create', dateKey(props.date))">
        {{ t("schedule.new") }}
      </el-button>
    </div>
    <div v-else class="flex flex-col gap-1.5">
      <div
        v-for="item in filteredItems"
        :key="item.id"
        class="group relative flex flex-col rounded-dp-lg border border-dp-card-border bg-dp-card-bg px-2.5 py-2 shadow-dp-card transition-[color,background-color,border-color,box-shadow] duration-150 hover:border-dp-card-hover-border hover:shadow-dp-card-hover before:pointer-events-none before:absolute before:inset-0 before:rounded-dp-lg before:shadow-[inset_0_1px_0_rgba(255,255,255,0.5)] before:content-['']"
        :class="item.status === 'done' ? 'opacity-60' : ''"
      >
        <div class="flex min-w-0 items-start gap-2">
        <button
          type="button"
          class="mt-0.5 inline-flex size-[18px] shrink-0 items-center justify-center rounded-[5px] border transition-colors duration-150 focus-ring"
          :class="item.status === 'done'
            ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
            : 'border-dp-card-border bg-dp-btn-bg text-transparent hover:border-dp-accent'"
          :title="item.status === 'done' ? t('schedule.markTodo') : t('schedule.markDone')"
          :aria-label="item.status === 'done' ? t('schedule.markTodo') : t('schedule.markDone')"
          @click="toggleDone(item)"
        >
          <el-icon :size="11"><Check /></el-icon>
        </button>

        <div class="min-w-0 flex-1">
          <button
            type="button"
            class="block w-full min-w-0 cursor-pointer appearance-none border-0 bg-transparent p-0 text-left focus-ring"
            :aria-expanded="isExpanded(item)"
            @click.stop="toggleExpand(item)"
          >
            <div class="flex items-center gap-1.5">
            <span
              class="truncate text-[13px] font-medium text-dp-primary"
              :class="item.status === 'done' ? 'line-through text-dp-muted' : ''"
              :title="item.title"
            >
              {{ item.title }}
            </span>
            <!-- 子任务进度徽标 -->
            <span
              v-if="subtaskStatsOf(item).total > 0"
              class="inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-px text-[11px] tabular-nums"
              :class="subtaskStatsOf(item).done === subtaskStatsOf(item).total
                ? 'bg-dp-tag-soft text-[var(--dp-accent-text)]'
                : 'bg-dp-btn-bg text-dp-tertiary'"
            >
              <el-icon :size="10"><List /></el-icon>
              {{ subtaskStatsOf(item).done }}/{{ subtaskStatsOf(item).total }}
            </span>
            <!-- 到期徽标 -->
            <span
              v-if="item.status === 'todo' && isDueOverdue(item)"
              class="inline-flex shrink-0 items-center gap-0.5 rounded-full px-1.5 py-px text-[11px] text-[var(--el-color-danger)]"
              :title="t('schedule.overdue')"
            >
              <el-icon :size="10"><WarnTriangleFilled /></el-icon>
              {{ t("schedule.overdue") }}
            </span>
            <span v-if="item.tags && item.tags.length" class="ml-1 flex shrink-0 items-center gap-1">
              <span
                v-for="tag in item.tags"
                :key="tag"
                class="rounded-full bg-dp-tag-soft px-1.5 py-px text-[11px] text-[var(--dp-accent-text)]"
              >
                {{ tag }}
              </span>
            </span>
            <span
              v-if="item.remind_before_min !== null && item.status === 'todo'"
              class="inline-flex shrink-0 items-center gap-0.5 rounded-full bg-dp-tag-soft px-1.5 py-0.5 text-[11px] text-[var(--dp-accent-text)]"
              :title="remindLabel(item.remind_before_min)"
            >
              <el-icon :size="10"><Clock /></el-icon>
              {{ remindLabel(item.remind_before_min) }}
            </span>
            <span
              v-if="item.status === 'todo' && !item.all_day && item.end_at !== null && item.remind_before_min !== null"
              class="inline-flex shrink-0 items-center gap-0.5 rounded-full bg-dp-btn-bg px-1.5 py-0.5 text-[11px] text-dp-tertiary"
              :title="endRemindLabel(item.remind_before_min)"
            >
              <el-icon :size="10"><Clock /></el-icon>
              {{ endRemindLabel(item.remind_before_min) }}
            </span>
          </div>
            <div class="mt-0.5 flex items-center gap-2 text-[11px] text-dp-tertiary">
              <span class="tabular-nums">{{ timeLabel(item) }}</span>
              <span v-if="item.note" class="min-w-0 truncate">{{ item.note }}</span>
            </div>
          </button>
        </div>

        <div class="flex shrink-0 items-center gap-0.5">
          <el-button
            size="small"
            text
            :icon="isExpanded(item) ? ArrowDown : ArrowRight"
            :title="t('schedule.subtaskProgress')"
            :aria-label="t('schedule.subtaskProgress')"
            @click="toggleExpand(item)"
          />
          <el-button size="small" text :icon="Edit" :title="t('schedule.editTitle')" :aria-label="t('schedule.editTitle')" @click="emit('edit', item)" />
          <el-button size="small" text :icon="Delete" :title="t('common.delete')" :aria-label="t('common.delete')" @click="remove(item)" />
        </div>
        </div>

        <!-- 子任务：位于任务行下方，横跨整张卡片宽度 -->
        <div v-if="isExpanded(item)" class="mt-1.5 ml-[38px] flex min-w-0 flex-col gap-1 border-t border-dp-divider pt-1.5">
          <div v-if="subtaskStatsOf(item).total > 0" class="flex items-center gap-1 text-[11px] text-dp-tertiary">
            <el-icon :size="10"><List /></el-icon>
            {{ subtaskStatsOf(item).done }}/{{ subtaskStatsOf(item).total }}
            {{ t("schedule.subtaskProgress") }}
          </div>
          <div v-for="st in subtasksOf(item)" :key="st.id" class="group flex w-full min-w-0 items-center gap-1.5 text-[12px]">
            <button
              type="button"
              class="inline-flex size-[14px] shrink-0 items-center justify-center rounded-[4px] border transition-colors duration-150 focus-ring"
              :class="st.done
                ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft text-[var(--dp-accent-text)]'
                : 'border-dp-card-border bg-dp-btn-bg text-transparent hover:border-dp-accent'"
              :aria-label="st.done ? t('schedule.markTodo') : t('schedule.markDone')"
              @click="toggleSubtaskDone(item, st)"
            >
              <el-icon :size="9"><Check /></el-icon>
            </button>
            <span class="min-w-0 flex-1 truncate" :class="st.done ? 'line-through text-dp-muted' : 'text-dp-secondary'">{{ st.name }}</span>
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
    </div>
  </div>
</template>
