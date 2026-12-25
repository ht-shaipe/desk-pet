import { defineStore } from "pinia";
import { ref } from "vue";

export type PanelView =
  | "launcher"
  | "pomodoro"
  | "clipboard"
  | "stash"
  | "passwords"
  | "toolbox"
  | "chat"
  | "account"
  | "schedule"
  | "settings";

/** 剪贴板感知推荐：传递给工具组件的种子数据。 */
export interface ToolSeed {
  /** 目标工具 id（registry 内的 id） */
  tool: string;
  /** text = 文本内容；image = 剪贴板图片目录内的文件名 */
  kind: "text" | "image";
  data: string;
}

export const useUiStore = defineStore("ui", () => {
  const expanded = ref(false);
  const activeView = ref<PanelView>("chat");
  /** Settings 页初始/跳转的 tab（如启动检查到更新后跳到 about） */
  const settingsTab = ref("general");
  /** 待打开的工具箱工具 id（AI open_tool 深链用，Toolbox 消费后清空） */
  const toolboxTool = ref<string | null>(null);
  /** 待注入工具组件的种子（工具 onMounted 消费后清空；剪贴板推荐与快捷搜索共用）。 */
  const toolSeed = ref<ToolSeed | null>(null);
  /** 命令面板（Cmd/Ctrl+Shift+P）开关 */
  const commandPaletteOpen = ref(false);
  /** 日程提醒开关（主界面顶部日程栏可切换；App.vue watch 启停轮询） */
  const scheduleReminderEnabled = ref(true);
  /** 主界面日程栏隐藏开关（用户可隐藏顶部日程栏） */
  const scheduleBarHidden = ref(false);

  function toggleExpanded() {
    expanded.value = !expanded.value;
  }

  function toggleCommandPalette() {
    commandPaletteOpen.value = !commandPaletteOpen.value;
  }

  function closeCommandPalette() {
    commandPaletteOpen.value = false;
  }

  function toggleScheduleReminder() {
    scheduleReminderEnabled.value = !scheduleReminderEnabled.value;
  }

  function toggleScheduleBar() {
    scheduleBarHidden.value = !scheduleBarHidden.value;
  }

  function expand() {
    expanded.value = true;
  }

  function collapse() {
    expanded.value = false;
  }

  function setActiveView(view: PanelView) {
    activeView.value = view;
  }

  /** 深链到任意界面：展开面板 -> 切换视图（AI open_view 用）。 */
  function openView(view: PanelView) {
    activeView.value = view;
    expanded.value = true;
  }

  /** 深链到工具箱某个工具（展开面板 -> 切到工具箱 -> 打开指定工具详情）。 */
  function openToolboxTool(id: string) {
    // 文档管理/接口请求/文本对比是独立窗口,AI/编程式打开直接唤起窗口
    if (id === "docconv") {
      void import("@/api/docs").then((m) => m.docsOpen()).then(() => collapse()).catch(() => undefined);
      return;
    }
    if (id === "http") {
      void import("@/api/toolbox").then((m) => m.httpOpen()).then(() => collapse()).catch(() => undefined);
      return;
    }
    if (id === "textdiff") {
      void import("@/api/toolbox").then((m) => m.textDiffOpen()).then(() => collapse()).catch(() => undefined);
      return;
    }
    if (id === "media") {
      void import("@/api/toolbox").then((m) => m.mediaOpen()).then(() => collapse()).catch(() => undefined);
      return;
    }
    toolboxTool.value = id;
    activeView.value = "toolbox";
    expanded.value = true;
  }

  /** 带种子打开工具箱工具（剪贴板感知推荐：工具组件 onMounted 消费 seed 预填内容）。 */
  function openToolWithSeed(seed: ToolSeed) {
    toolSeed.value = seed;
    openToolboxTool(seed.tool);
  }

  return {
    expanded,
    activeView,
    settingsTab,
    toolboxTool,
    toolSeed,
    commandPaletteOpen,
    toggleExpanded,
    expand,
    collapse,
    toggleCommandPalette,
    closeCommandPalette,
    scheduleReminderEnabled,
    toggleScheduleReminder,
    scheduleBarHidden,
    toggleScheduleBar,
    setActiveView,
    openView,
    openToolboxTool,
    openToolWithSeed,
  };
});
