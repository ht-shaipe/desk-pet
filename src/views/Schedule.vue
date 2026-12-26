<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { Close } from "@element-plus/icons-vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { upsertSchedule } from "@/api/schedule";
import { useNotificationStore } from "@/stores/notifications";
import { dateKey, isValidDateKey, parseDateKey } from "@/lib/schedule";
import type { ScheduleEntry } from "@/types";
import ScheduleToday from "@/views/schedule/ScheduleToday.vue";
import ScheduleCalendar from "@/views/schedule/ScheduleCalendar.vue";
import ScheduleReview from "@/views/schedule/ScheduleReview.vue";

type ScheduleTab = "today" | "calendar" | "review";

const props = defineProps<{
  initialDate?: string | null;
  /** 当前视图（由窗口顶栏的切换控件驱动） */
  tab: ScheduleTab;
  /** 顶栏「新建」按钮的触发序号 */
  newNonce: number;
}>();

const emit = defineEmits<{
  (e: "update:tab", tab: ScheduleTab): void;
}>();

const { t } = useI18n();
const notif = useNotificationStore();

const activeTab = computed<ScheduleTab>({
  get: () => props.tab,
  set: (v) => emit("update:tab", v),
});
const selectedDate = ref(new Date());
const reloadToken = ref(0);

watch(
  () => props.newNonce,
  () => {
    openCreate();
  },
);

/* ---------- 新建 / 编辑弹窗 ---------- */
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

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

function toTimeStr(d: Date): string {
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function startOfDayMs(dateStr: string): number {
  return parseDateKey(dateStr).getTime();
}

function parseLocal(dateStr: string, timeStr: string): number {
  const [y, m, d] = dateStr.split("-").map(Number);
  const [hh, mm] = timeStr.split(":").map(Number);
  return new Date(y, (m ?? 1) - 1, d ?? 1, hh ?? 0, mm ?? 0, 0, 0).getTime();
}

function emptyForm(dateStr?: string): FormState {
  const d = new Date();
  d.setMinutes(0, 0, 0);
  d.setHours(d.getHours() + 1);
  const end = new Date(d.getTime() + 60 * 60 * 1000);
  return {
    id: "",
    title: "",
    note: "",
    tags: [],
    date: dateStr ?? dateKey(selectedDate.value),
    startTime: toTimeStr(d),
    endTime: toTimeStr(end),
    allDay: false,
    remindBeforeMin: 10,
    status: "todo",
  };
}

const dialogVisible = ref(false);
const saving = ref(false);
const editing = ref<ScheduleEntry | null>(null);
const form = ref<FormState>(emptyForm());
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

function openCreate(dateStr?: string) {
  editing.value = null;
  form.value = emptyForm(dateStr ?? dateKey(selectedDate.value));
  tagInput.value = "";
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
    date: dateKey(start),
    startTime: toTimeStr(start),
    endTime: toTimeStr(end),
    allDay: item.all_day,
    remindBeforeMin: item.remind_before_min,
    status: item.status,
  };
  tagInput.value = "";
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
  const endReminderChanged = prev
    ? prev.end_at !== endAt || prev.all_day !== f.allDay || prev.remind_before_min !== f.remindBeforeMin
    : true;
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
    end_reminded_at: endReminderChanged ? null : (prev?.end_reminded_at ?? null),
    subtask_count: prev?.subtask_count ?? 0,
    subtask_done_count: prev?.subtask_done_count ?? 0,
    status: f.status,
    created_at: prev?.created_at ?? now,
    updated_at: now,
  };
  saving.value = true;
  try {
    await upsertSchedule(item);
    dialogVisible.value = false;
    selectedDate.value = parseDateKey(f.date);
    reloadToken.value += 1;
    activeTab.value = "today";
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

/* ---------- 外部日期跳转（主面板日历点击某天 / URL ?date=） ---------- */
function jumpTo(key: string) {
  if (!isValidDateKey(key)) return;
  selectedDate.value = parseDateKey(key);
  activeTab.value = "today";
}

let unlistenSelectDate: UnlistenFn | undefined;

onMounted(async () => {
  notif.clear();
  if (props.initialDate && isValidDateKey(props.initialDate)) {
    selectedDate.value = parseDateKey(props.initialDate);
  }
  try {
    unlistenSelectDate = await listen<string>("schedule://select-date", (event) => {
      if (typeof event.payload === "string") {
        jumpTo(event.payload);
      }
    });
  } catch {
    // 事件不可用时仅依赖 URL 参数定位
  }
});

onBeforeUnmount(() => {
  unlistenSelectDate?.();
});
</script>

<template>
  <div class="view-root">
    <el-scrollbar class="view-scroll">
      <div class="px-3 pt-3">
        <ScheduleToday
          v-show="activeTab === 'today'"
          :date="selectedDate"
          :reload-token="reloadToken"
          @update:date="selectedDate = $event"
          @create="openCreate"
          @edit="openEdit"
        />
        <ScheduleCalendar
          v-show="activeTab === 'calendar'"
          :reload-token="reloadToken"
          @select-date="jumpTo"
        />
        <ScheduleReview v-show="activeTab === 'review'" :reload-token="reloadToken" />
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
          <span class="text-[12px] text-dp-muted">{{ t("schedule.field.tags") }}</span>
          <div class="flex flex-wrap items-center gap-1.5 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2 py-1.5">
            <span
              v-for="tag in form.tags"
              :key="tag"
              class="inline-flex items-center gap-1 rounded-full bg-dp-tag-soft px-1.5 py-px text-[11px] text-[var(--dp-accent-text)]"
            >
              {{ tag }}
              <button type="button" class="cursor-pointer" :aria-label="t('common.delete')" @click="removeTag(tag)">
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
          <span class="w-14 shrink-0 text-[12px] text-dp-muted">{{ t("schedule.field.remind") }}</span>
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
