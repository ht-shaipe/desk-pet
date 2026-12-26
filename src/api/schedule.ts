import { invoke } from "@tauri-apps/api/core";
import type { DueScheduleReminder, ScheduleEntry, ScheduleSubtask } from "@/types";

export const listSchedules = (rangeStart?: number | null, rangeEnd?: number | null) =>
  invoke<ScheduleEntry[]>("schedule_list", {
    ...(rangeStart != null ? { rangeStart } : {}),
    ...(rangeEnd != null ? { rangeEnd } : {}),
  });

export const upsertSchedule = (item: ScheduleEntry) =>
  invoke<ScheduleEntry>("schedule_upsert", { item });

export const deleteSchedule = (id: string) => invoke<void>("schedule_delete", { id });

export const markScheduleStatus = (id: string, status: ScheduleEntry["status"]) =>
  invoke<void>("schedule_mark_status", { id, status });

export const listDueSchedules = () => invoke<DueScheduleReminder[]>("schedule_due");

export const markScheduleReminded = (id: string, reminderKind: DueScheduleReminder["reminder_kind"]) =>
  invoke<void>("schedule_mark_reminded", { id, reminderKind });

/** 打开（或聚焦）日程独立窗口；传 date（YYYY-MM-DD）时定位到该日 */
export const scheduleOpen = (date?: string) =>
  invoke<boolean>("schedule_open", { date: date ?? null });

export const listScheduleSubtasks = (scheduleId: string) =>
  invoke<ScheduleSubtask[]>("schedule_list_subtasks", { scheduleId });

/** 列出全部日程的子任务（快速搜索跨日程匹配子任务名称用） */
export const listAllScheduleSubtasks = () =>
  invoke<ScheduleSubtask[]>("schedule_list_all_subtasks");

export const addScheduleSubtask = (scheduleId: string, name: string) =>
  invoke<ScheduleSubtask>("schedule_add_subtask", { scheduleId, name });

export const updateScheduleSubtask = (id: string, changes: { name?: string; done?: boolean }) =>
  invoke<void>("schedule_update_subtask", { id, ...changes });

export const deleteScheduleSubtask = (id: string) =>
  invoke<void>("schedule_delete_subtask", { id });
