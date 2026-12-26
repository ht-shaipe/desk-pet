import { defineStore } from "pinia";
import { ref, watch } from "vue";

const KEY = "deskpet.notif.unread";

/**
 * 未读提醒计数（桌宠自身触发的提醒通知）。
 * 不涉及系统通知捕获；由 useScheduleReminder 每推送一条提醒 +1，
 * 点击桌宠徽标或打开日程界面清零。持久化到 localStorage。
 */
export const useNotificationStore = defineStore("notifications", () => {
  const unread = ref<number>(Number(localStorage.getItem(KEY) ?? 0) || 0);
  watch(unread, (v) => localStorage.setItem(KEY, String(v)));

  function bump(n = 1) {
    unread.value += n;
  }

  function clear() {
    unread.value = 0;
  }

  return { unread, bump, clear };
});
