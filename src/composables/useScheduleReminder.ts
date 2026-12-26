import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { emit } from "@tauri-apps/api/event";
import { listDueSchedules, markScheduleReminded } from "@/api/schedule";
import { useNotificationStore } from "@/stores/notifications";
import { i18n } from "@/i18n";

let timer: ReturnType<typeof setInterval> | undefined;
let checking = false;

async function notify(title: string, body: string) {
  try {
    let granted = await isPermissionGranted();
    if (!granted) {
      granted = (await requestPermission()) === "granted";
    }
    if (granted) {
      sendNotification({ title, body });
    }
  } catch {
    // 通知不可用时静默忽略
  }
}

function formatTime(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function reminderOffset(min: number | null): string {
  if (min === 0) return i18n.global.t("schedule.remind.atTime");
  if (min === 1440) return i18n.global.t("schedule.remind.dayBefore");
  return i18n.global.t("schedule.remind.minutesBefore", { n: min ?? 0 });
}

async function checkDue() {
  if (checking) return;
  checking = true;
  try {
    const due = await listDueSchedules();
    const notif = useNotificationStore();
    for (const item of due) {
      const t = i18n.global.t;
      const isEndReminder = item.reminder_kind === "end";
      const offset = reminderOffset(item.remind_before_min);
      const startTime = formatTime(item.start_at);
      const endTime = formatTime(item.end_at ?? item.start_at);
      const scheduledTime = item.all_day
        ? t("schedule.allDay")
        : item.end_at !== null
          ? `${startTime}–${endTime}`
          : startTime;
      const badge = `${isEndReminder ? t("schedule.notifEnding") : t("schedule.notifStarting")} · ${offset}`;
      const detail = isEndReminder
        ? t("schedule.notifEndDetail", { time: endTime })
        : t("schedule.notifStartDetail", { time: scheduledTime });
      const body = isEndReminder
        ? t("schedule.notifEndBody", { title: item.title, time: endTime, offset })
        : t("schedule.notifStartBody", { title: item.title, time: scheduledTime, offset });
      await notify(t("schedule.notifTitle"), body);
      // 复用 notify 浮层；用独立字段呈现日程阶段、提醒间隔与事项时间。
      void emit("channel://push-notice", {
        kind: "schedule",
        title: t("schedule.notifTitle"),
        message: item.title,
        badge,
        detail,
        time: Math.floor(Date.now() / 1000),
      });
      // 未读徽标 +1（点击桌宠徽标或打开日程清零）
      notif.bump();
      await markScheduleReminded(item.id, item.reminder_kind).catch(() => undefined);
    }
  } catch {
    // 静默：后端未就绪/DB 锁等不阻断主流程
  } finally {
    checking = false;
  }
}

export function startScheduleReminder() {
  void checkDue();
  if (timer === undefined) {
    timer = setInterval(() => {
      void checkDue();
    }, 30_000);
  }
}

export function stopScheduleReminder() {
  if (timer !== undefined) {
    clearInterval(timer);
    timer = undefined;
  }
}
