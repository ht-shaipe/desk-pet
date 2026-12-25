import { invoke } from "@tauri-apps/api/core";
import type { ScheduleEntry, ScheduleSubtask } from "@/types";

export const listSchedules = (rangeStart?: number | null, rangeEnd?: number | null) =>
  invoke<ScheduleEntry[]>("schedule_list", {
    rangeStart: rangeStart ?? null,
    rangeEnd: rangeEnd ?? null,
  });

export const upsertSchedule = (item: ScheduleEntry) =>
  invoke<ScheduleEntry>("schedule_upsert", { item });

export const deleteSchedule = (id: string) => invoke<void>("schedule_delete", { id });

export const markScheduleStatus = (id: string, status: ScheduleEntry["status"]) =>
  invoke<void>("schedule_mark_status", { id, status });

export const listDueSchedules = () => invoke<ScheduleEntry[]>("schedule_due");

export const markScheduleReminded = (id: string) =>
  invoke<void>("schedule_mark_reminded", { id });

export const scheduleOpen = () => invoke<boolean>("schedule_open");

export const listScheduleSubtasks = (scheduleId: string) =>
  invoke<ScheduleSubtask[]>("schedule_list_subtasks", { scheduleId });

export const addScheduleSubtask = (scheduleId: string, name: string) =>
  invoke<ScheduleSubtask>("schedule_add_subtask", { scheduleId, name });

export const updateScheduleSubtask = (id: string, changes: { name?: string; done?: boolean }) =>
  invoke<void>("schedule_update_subtask", { id, ...changes });

export const deleteScheduleSubtask = (id: string) =>
  invoke<void>("schedule_delete_subtask", { id });
