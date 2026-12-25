import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { emit } from "@tauri-apps/api/event";
import { listDueSchedules, markScheduleReminded } from "@/api/schedule";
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

async function checkDue() {
  if (checking) return;
  checking = true;
  try {
    const due = await listDueSchedules();
    for (const item of due) {
      const t = i18n.global.t;
      const time = item.all_day ? "" : t("schedule.notifTime", { time: formatTime(item.start_at) });
      const body = t("schedule.notifBody", { title: item.title, time });
      await notify(t("schedule.notifTitle"), body);
      // 复用 notify 浮层（通道推送同款 payload）
      void emit("channel://push-notice", {
        title: t("schedule.notifTitle"),
        message: body,
        time: Math.floor(Date.now() / 1000),
      });
      await markScheduleReminded(item.id).catch(() => undefined);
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
