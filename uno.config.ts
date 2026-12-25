import {
  defineConfig,
  presetWind3,
  transformerDirectives,
  transformerVariantGroup,
} from "unocss";

// --dp-* 主题变量映射为命名 token：text-dp-primary / bg-dp-card-bg / border-dp-card-border / shadow-dp-card
const dpColors: Record<string, string> = {
  primary: "var(--dp-text-primary)",
  secondary: "var(--dp-text-secondary)",
  muted: "var(--dp-text-muted)",
  tertiary: "var(--dp-text-tertiary)",
  accent: "var(--dp-accent)",
  "accent-deep": "var(--dp-accent-deep)",
  "panel-bg": "var(--dp-panel-bg)",
  "panel-border": "var(--dp-panel-border)",
  "card-bg": "var(--dp-card-bg)",
  "card-border": "var(--dp-card-border)",
  "card-hover-border": "var(--dp-card-hover-border)",
  "hover-bg": "var(--dp-hover-bg)",
  "btn-bg": "var(--dp-btn-bg)",
  "btn-hover-bg": "var(--dp-btn-hover-bg)",
  divider: "var(--dp-divider)",
  "tabbar-bg": "var(--dp-tabbar-bg)",
  "tabbar-border": "var(--dp-tabbar-border)",
  "tab-hover-bg": "var(--dp-tab-hover-bg)",
  "tag-soft": "var(--dp-tag-soft)",
  "danger-soft": "var(--dp-danger-soft)",
  "note-input-bg": "var(--dp-note-input-bg)",
  "dot-border": "var(--dp-dot-border)",
};

export default defineConfig({
  presets: [presetWind3()],
  transformers: [transformerDirectives(), transformerVariantGroup()],
  theme: {
    colors: {
      dp: dpColors,
    },
    /* 紧凑桌面面板的字号刻度：正文 13，辅助信息不低于 10（10/11/12/13/14/16） */
    fontSize: {
      "dp-2xs": ["10px", "1.4"],
      "dp-xs": ["11px", "1.45"],
      "dp-sm": ["12px", "1.5"],
      "dp-base": ["13px", "1.55"],
      "dp-md": ["14px", "1.5"],
      "dp-lg": ["16px", "1.4"],
    },
    /* 圆角刻度：控件 6/8、卡片 10、弹窗 14 */
    borderRadius: {
      "dp-sm": "6px",
      "dp-md": "8px",
      "dp-lg": "10px",
      "dp-xl": "14px",
    },
    boxShadow: {
      "dp-panel": "var(--dp-panel-shadow)",
      "dp-card": "var(--dp-card-shadow)",
      "dp-card-hover": "var(--dp-card-hover-shadow)",
    },
    animation: {
      durations: {
        "panel-in": "0.18s",
        "pip-pulse": "1.8s",
        "pet-breathe": "3.2s",
        blink: "0.9s",
        "cleanup-slide": "1.1s",
      },
      timingFns: {
        "panel-in": "ease-out",
        "pip-pulse": "ease-in-out",
        "pet-breathe": "ease-in-out",
        blink: "step-end",
        "cleanup-slide": "ease-in-out",
      },
      counts: {
        "pip-pulse": "infinite",
        "pet-breathe": "infinite",
        blink: "infinite",
        "cleanup-slide": "infinite",
      },
      keyframes: {
        "panel-in": "{from{opacity:0;transform:translateY(10px)}to{opacity:1;transform:none}}",
        "pip-pulse": "{0%,100%{opacity:1}50%{opacity:0.4}}",
        "pet-breathe": "{0%,100%{transform:translateY(0) scale(1)}50%{transform:translateY(-3px) scale(1.03)}}",
        blink: "{50%{opacity:0}}",
        "cleanup-slide": "{from{transform:translateX(-110%)}to{transform:translateX(340%)}}",
      },
    },
  },
  shortcuts: {
    "view-root": "flex flex-col h-full min-h-0",
    "card-alpha": "bg-[var(--dp-card-alpha)]",
    "clip-item-bg": "backdrop-blur-xl saturate-150% bg-[var(--dp-clip-item-bg)] border-t border-white/10",
    /* 面板底：纯色 + 靛蓝纵深渐变（background-color + background-image 分开） */
    "panel-bg": "bg-[var(--dp-panel-bg)] bg-[image:var(--dp-panel-bg-image)]",
    "view-toolbar": "flex items-center gap-2 min-h-9 shrink-0",
    "toolbar-title": "text-[13px] font-semibold text-dp-secondary mr-auto",
    "view-scroll":
      "flex-1 min-h-0 [&_.el-scrollbar\\_\\_thumb]:bg-[color-mix(in_srgb,var(--dp-text-tertiary)_55%,transparent)] [&_.el-scrollbar\\_\\_thumb]:opacity-60 [&_.el-scrollbar\\_\\_thumb:hover]:bg-dp-accent [&_.el-scrollbar\\_\\_thumb:hover]:opacity-75",
    /* 通用限高滚动区（view-root 以外）：只带主题 thumb 样式，不带 flex 约束 */
    "dp-scroll":
      "w-full [&_.el-scrollbar\\_\\_thumb]:bg-[color-mix(in_srgb,var(--dp-text-tertiary)_55%,transparent)] [&_.el-scrollbar\\_\\_thumb]:opacity-60 [&_.el-scrollbar\\_\\_thumb:hover]:bg-dp-accent [&_.el-scrollbar\\_\\_thumb:hover]:opacity-75",
    /* 磨砂玻璃材质：半透明底 + 背景模糊 / 饱和度提升 + 顶部高光 + 细描边。
       用于浮层（弹窗 / 提示 / 命令面板）；变量随深浅主题与「减少透明度」偏好切换。 */
    "glass-material":
      "bg-[var(--dp-glass-bg)] [backdrop-filter:blur(var(--dp-glass-blur))_saturate(180%)] "
      + "border border-[var(--dp-glass-stroke)] shadow-[var(--dp-glass-highlight),var(--dp-panel-shadow)]",
    /* el-tooltip 轻量气泡：效果须配 effect="light" + popper-class="dp-tip" + :teleported="false"。
       !important 压过 EP 的 .el-popper.is-light（0-2-0），主题色全走 --dp-* 变量。 */
    "dp-tip":
      "!rounded-[8px] !border !border-[var(--dp-glass-stroke)] !bg-[var(--dp-glass-bg)] [backdrop-filter:blur(var(--dp-glass-blur))_saturate(180%)] "
      + "!px-2.5 !py-1.5 !text-[11px] !leading-[1.55] !text-dp-secondary shadow-[var(--dp-glass-highlight),var(--dp-panel-shadow)] [&_.el-popper\\_\\_arrow]:hidden",
    /* 窗口边缘缩放手柄：透明命中区，悬停仅变对应方向光标（不做颜色高亮，否则会误以为是一条 UI 边框） */
    "rs-hint": "fixed pointer-events-auto",
    /* 统一交互过渡：只动颜色 / 透明度 / 变换，150ms 强 ease-out；减动效时直接切换 */
    "transition-dp":
      "transition-[color,background-color,border-color,opacity,transform,box-shadow] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] motion-reduce:transition-none",
    /* 键盘焦点环：仅 focus-visible 出现，2px 强调色 */
    "focus-ring":
      "focus-visible:[outline:2px_solid_color-mix(in_srgb,var(--dp-accent)_70%,transparent)] focus-visible:outline-offset-1",
    /* AI 聊天 markdown 排版规范（v-html 生成，代码色用 color-mix(currentColor) 适配深浅主题）。
       注意：快捷类名不能以 sm-/md-/lg-/xl-/2xl- 等断点前缀开头，否则被 UnoCSS 当作变体吞掉不生成 */
    "chat-md-body": "min-w-0 [word-break:break-word] [&_p]:my-0 [&_p+p]:mt-[0.45em] "
      + "[&_h1]:text-[16px] [&_h1]:font-bold [&_h1]:mt-[0.7em] [&_h1]:mb-[0.3em] "
      + "[&_h2]:text-[14px] [&_h2]:font-bold [&_h2]:mt-[0.6em] [&_h2]:mb-[0.28em] "
      + "[&_h3]:text-[13px] [&_h3]:font-semibold [&_h3]:mt-[0.55em] [&_h3]:mb-[0.25em] "
      + "[&_h4]:text-[13px] [&_h4]:font-semibold [&_h4]:mt-[0.5em] [&_h4]:mb-[0.2em] "
      + "[&_h5]:text-[12px] [&_h5]:font-bold [&_h5]:italic [&_h5]:mt-[0.4em] [&_h5]:mb-[0.2em] "
      + "[&_h6]:text-[12px] [&_h6]:text-dp-secondary [&_h6]:mt-[0.4em] [&_h6]:mb-[0.2em] "
      + "[&_ul]:list-disc [&_ol]:list-decimal [&_ul]:pl-[1.3em] [&_ol]:pl-[1.3em] "
      + "[&_ul]:my-[0.35em] [&_ol]:my-[0.35em] [&_li+li]:mt-[2px] [&_li>ul]:mt-[2px] [&_li>ol]:mt-[2px] "
      + "[&_blockquote]:my-[0.45em] [&_blockquote]:pl-[9px] [&_blockquote]:border-l-[3px] [&_blockquote]:border-dp-divider "
      + "[&_blockquote]:text-dp-secondary [&_blockquote_p]:my-[0.2em] "
      + "[&_code]:rounded-[4px] [&_code]:px-[4px] [&_code]:py-[0.5px] [&_code]:font-mono [&_code]:text-[12px] "
      + "[&_code]:bg-[color-mix(in_srgb,currentColor_12%,transparent)] "
      + "[&_pre]:my-[0.5em] [&_pre]:p-[7px] [&_pre]:rounded-[8px] [&_pre]:overflow-x-auto "
      + "[&_pre]:border [&_pre]:border-dp-divider [&_pre]:bg-[color-mix(in_srgb,currentColor_8%,transparent)] "
      + "[&_pre_code]:px-0 [&_pre_code]:py-0 [&_pre_code]:bg-transparent [&_pre_code]:text-[11px] "
      + "[&_a]:text-dp-accent [&_a]:underline [&_a]:underline-offset-2 "
      + "[&_table]:my-[0.5em] [&_table]:w-full [&_table]:border-collapse [&_table]:text-[12px] "
      + "[&_th]:border [&_th]:border-dp-divider [&_th]:px-[6px] [&_th]:py-[3px] [&_th]:text-left "
      + "[&_td]:border [&_td]:border-dp-divider [&_td]:px-[6px] [&_td]:py-[3px] "
      + "[&_hr]:my-[0.7em] [&_hr]:border-dp-divider "
      + "[&_img]:max-w-full [&_img]:rounded-lg",
    /* 流式输出占位气泡：在最后一个块元素后追加闪烁光标 */
    "chat-md-cursor":
      '[&>_:last-child]:after:content-["▍"] [&>_:last-child]:after:ml-[2px] '
      + "[&>_:last-child]:after:animate-blink [&>_:last-child]:after:text-dp-accent",
    /* 面板内小弹窗基座：贴 dp 主题卡片 token、紧凑分区（class 落在 .el-dialog 根上，同 Chat.vue 基准） */
    "dp-dialog":
      "glass-material rounded-[14px] overflow-hidden "
      + "[&_.el-dialog\\_\\_header]:px-[16px] [&_.el-dialog\\_\\_header]:py-[12px] "
      + "[&_.el-dialog\\_\\_headerbtn]:top-[12px] [&_.el-dialog\\_\\_headerbtn]:right-[12px] "
      + "[&_.el-dialog\\_\\_title]:text-[14px] [&_.el-dialog\\_\\_title]:font-medium [&_.el-dialog\\_\\_title]:text-dp-primary "
      + "[&_.el-dialog\\_\\_body]:px-[16px] [&_.el-dialog\\_\\_body]:py-[10px] "
      + "[&_.el-dialog\\_\\_footer]:px-[16px] [&_.el-dialog\\_\\_footer]:pt-[8px] [&_.el-dialog\\_\\_footer]:pb-[14px]",
    /* 紧凑内边距版本：表单类弹窗想尽量把宽度让给内容时用（仍保留 dp-dialog 的外观） */
    "dp-dialog-compact":
      "dp-dialog !p-0 "
      + "[&_.el-dialog\\_\\_header]:!px-[10px] [&_.el-dialog\\_\\_header]:!py-[5px] "
      + "[&_.el-dialog\\_\\_headerbtn]:!top-[5px] [&_.el-dialog\\_\\_headerbtn]:!right-[5px] "
      + "[&_.el-dialog\\_\\_body]:!px-[10px] [&_.el-dialog\\_\\_body]:!py-[3px] "
      + "[&_.el-dialog\\_\\_footer]:!px-[10px] [&_.el-dialog\\_\\_footer]:!pt-[1px] [&_.el-dialog\\_\\_footer]:!pb-[6px]",
    /* 弹窗内紧凑表单：EP 默认 18px 行距在 352px 弹窗里过松，统一收紧 */
    "dp-form":
      "[&_.el-form-item]:mb-[10px] [&_.el-form-item\\_\\_label]:text-[11px] [&_.el-form-item\\_\\_label]:leading-[1.3] "
      + "[&_.el-form-item\\_\\_label]:pb-[2px] [&_.el-form-item\\_\\_label]:text-dp-tertiary "
      + "[&_.el-input\\_\\_inner]:text-[12px] [&_.el-textarea\\_\\_inner]:text-[12px] "
      + "[&_.el-textarea\\_\\_inner]:leading-[1.5] [&_.el-textarea\\_\\_inner]:resize-none",
    /* 弹窗紧排文本块（设置类内容用）：小号行高收紧 */
    "dp-dlg-text": "text-[12px] leading-[1.6] text-dp-secondary",
  },
});
