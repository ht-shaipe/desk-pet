import type { Component } from "vue";
import { defineAsyncComponent } from "vue";
import { Crop, Connection, Cpu, Delete, Document, Files, Key, Link, MagicStick, Postcard, Stamp, Switch, FolderOpened, Timer, VideoCamera } from "@element-plus/icons-vue";

/** 工具箱内一个工具的注册信息。 */
export interface ToolboxTool {
  /** 唯一 ID，同时用作组件渲染 key */
  id: string;
  /** i18n 键：工具名称（首页卡片与详情页标题共用） */
  titleKey: string;
  /** i18n 键：工具简介（首页卡片副文案） */
  descKey: string;
  /** 首页卡片图标 */
  icon: Component;
  /** 工具详情组件（懒加载，进入详情时才载入） */
  component: Component;
}

/**
 * 工具注册表。新增工具：
 * 1. 在 tools/ 下新建组件（根节点撑满高度，滚动区自行管理）；
 * 2. 在下方数组追加一项；
 * 3. i18n 文案放到 `toolbox.tools.<id>` 命名空间（zh-CN / en 同步）。
 */
export const TOOLBOX_TOOLS: ToolboxTool[] = [
  {
    id: "qr",
    titleKey: "toolbox.tools.qr.title",
    descKey: "toolbox.tools.qr.desc",
    icon: Postcard,
    component: defineAsyncComponent(() => import("./tools/QrTool.vue")),
  },
  {
    id: "codec",
    titleKey: "toolbox.tools.codec.title",
    descKey: "toolbox.tools.codec.desc",
    icon: Key,
    component: defineAsyncComponent(() => import("./tools/CodecTool.vue")),
  },
  {
    id: "imgcompress",
    titleKey: "toolbox.tools.imgcompress.title",
    descKey: "toolbox.tools.imgcompress.desc",
    icon: Crop,
    component: defineAsyncComponent(() => import("./tools/ImageCompressTool.vue")),
  },
  {
    id: "http",
    titleKey: "toolbox.tools.http.title",
    descKey: "toolbox.tools.http.desc",
    icon: Connection,
    component: defineAsyncComponent(() => import("./tools/HttpTool.vue")),
  },
  {
    id: "media",
    titleKey: "toolbox.tools.media.title",
    descKey: "toolbox.tools.media.desc",
    icon: VideoCamera,
    component: defineAsyncComponent(() => import("./tools/MediaTool.vue")),
  },
  {
    id: "cleanup",
    titleKey: "toolbox.tools.cleanup.title",
    descKey: "toolbox.tools.cleanup.desc",
    icon: Delete,
    component: defineAsyncComponent(() => import("./tools/CleanupTool.vue")),
  },
  {
    id: "docconv",
    titleKey: "toolbox.tools.docconv.title",
    descKey: "toolbox.tools.docconv.desc",
    icon: Document,
    component: defineAsyncComponent(() => import("./tools/DocumentConverterTool.vue")),
  },
  {
    id: "monitor",
    titleKey: "toolbox.tools.monitor.title",
    descKey: "toolbox.tools.monitor.desc",
    icon: Cpu,
    component: defineAsyncComponent(() => import("./tools/MonitorTool.vue")),
  },
  {
    id: "filelock",
    titleKey: "toolbox.tools.filelock.title",
    descKey: "toolbox.tools.filelock.desc",
    icon: FolderOpened,
    component: defineAsyncComponent(() => import("./tools/FileLockTool.vue")),
  },
  {
    id: "port",
    titleKey: "toolbox.tools.port.title",
    descKey: "toolbox.tools.port.desc",
    icon: Link,
    component: defineAsyncComponent(() => import("./tools/PortTool.vue")),
  },
  {
    id: "textdiff",
    titleKey: "toolbox.tools.textdiff.title",
    descKey: "toolbox.tools.textdiff.desc",
    icon: Switch,
    component: defineAsyncComponent(() => import("./tools/TextDiffTool.vue")),
  },
  {
    id: "formatter",
    titleKey: "toolbox.tools.formatter.title",
    descKey: "toolbox.tools.formatter.desc",
    icon: MagicStick,
    component: defineAsyncComponent(() => import("./tools/FormatterTool.vue")),
  },
  {
    id: "devkit",
    titleKey: "toolbox.tools.devkit.title",
    descKey: "toolbox.tools.devkit.desc",
    icon: Stamp,
    component: defineAsyncComponent(() => import("./tools/DevkitTool.vue")),
  },
  {
    id: "shelf",
    titleKey: "toolbox.tools.shelf.title",
    descKey: "toolbox.tools.shelf.desc",
    icon: Files,
    component: defineAsyncComponent(() => import("./tools/ShelfTool.vue")),
  },
  {
    id: "screentime",
    titleKey: "toolbox.tools.screentime.title",
    descKey: "toolbox.tools.screentime.desc",
    icon: Timer,
    component: defineAsyncComponent(() => import("./tools/ScreenTimeTool.vue")),
  },
];
