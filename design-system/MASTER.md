# Desk Pet Design System

> **单一事实来源。** 所有页面 / 组件 / 独立窗口都遵循本文件；新增视觉决策先更新这里，再写代码。
> 页面级特例写在 `design-system/pages/<page>.md`，只允许覆盖本文件允许覆盖的部分。
> 生成依据：`ui-ux-pro-max` 设计系统检索（App Shell / Minimalism / Density 8 / Motion 3）+ 项目现有 token 实测。

---

## 1. 产品与技术栈

| 项 | 内容 |
| --- | --- |
| 产品 | Desk Pet：桌面精灵 + 面板式 AI 开发工作台（聊天、剪贴板、收藏、密码、工具箱、启动器、番茄钟、账户、设置） |
| 形态 | macOS 为主的桌面应用，面板默认 / 最小 460×600，可缩放；另有一批独立窗口 |
| 前端 | Vue 3 `<script setup>` + TypeScript、Pinia、vue-i18n、Element Plus 2.13、UnoCSS |
| 桌面壳 | Tauri 2（Rust） |
| 样式入口 | `uno.config.ts`（token / 快捷类）、`src/styles/main.css`（主题变量 + EP 覆盖） |
| 设计基调 | 现代、简约、专业；高信息密度；克制的色彩；长时间使用舒适 |

---

## 2. 设计原则

1. **克制**：颜色、渐变、阴影都为层级服务，不做装饰。一屏只有一个主行动。
2. **可读优先**：辅助信息不低于 10px；正文 12–13px；长列表用 11–13px 的明确层级。
3. **一致**：长得一样的东西行为一样、位置一样；同类操作在同类位置。
4. **直接**：点击即反馈（按下有回应），长任务有进度、可取消。
5. **密集但可扫读**：优先一屏展示更多信息，用分组、间距和字重区分层级，而不是靠留白。
6. **可理解**：按钮文案描述结果（"保存"而不是"提交"）；错误说明原因和下一步。

---

## 3. 设计基调（来自设计系统检索）

| 维度 | 取值 | 含义 |
| --- | --- | --- |
| 风格 | Minimalism / Swiss、Flat | 几何、网格、功能优先，无拟物 |
| 布局模式 | App Shell | 顶部导航 + 工具栏 + 主内容区 + 详情 / 弹窗 |
| Variance | 3/10 | 居中、规整，不做大胆非对称 |
| Motion | 3/10 | 只保留有意义的微动效 |
| Density | 8/10 | 桌面工具密度，间距从 4px 基数出发 |

---

## 4. 颜色

### 4.1 核心规则

- **只允许使用 `dp-*` 语义变量**（`uno.config.ts` 映射 `--dp-*`），禁止在组件里写新的十六进制色值。
- 强调色可被用户自定义（设置 → 外观），所有强调色使用必须走 `--dp-accent` / `--dp-accent-deep` / `--dp-tag-soft`，不得假设是蓝色。
- 语义色（成功 / 警告 / 危险）优先用 Element Plus 变量：`var(--el-color-success)`、`var(--el-color-warning)`、`var(--el-color-danger)`；现有硬编码 `#67c23a` / `#e6a23c` / `#f56c6c` 视为同一语义色的历史写法。

### 4.2 Light 主题（`main.css` `:root`）

| Token | 值 | 用途 |
| --- | --- | --- |
| `--dp-panel-bg` / `--dp-panel-bg-image` | `#f1f5fb` / `linear-gradient(180deg,#fff,#f1f5fb)` | 面板 / 窗口底（bg-color + bg-image） |
| `--dp-panel-border` | `rgba(15,23,42,.1)` | 面板描边 |
| `--dp-card-bg` / `--dp-card-alpha` | `#ffffff` / `rgba(255,255,255,.86)` | 卡片 / 弹窗底（列表卡片半透明） |
| `--dp-card-border` | `#dbe2ec` | 卡片描边 |
| `--dp-card-hover-border` | `#a9c9f7` | 卡片悬停描边 |
| `--dp-hover-bg` | `color-mix(accent 8%, #fff)` | 悬停底 |
| `--dp-btn-bg` | `#f5f7fb` | 次级按钮 / 输入底 |
| `--dp-btn-hover-bg` | `color-mix(accent 15%, #fff)` | 次级按钮悬停 |
| `--dp-divider` | `#e4e9f0` | 分割线 |
| `--dp-tabbar-bg` | `#fafbfd` | 导航栏底 |
| `--dp-text-primary` | `#0c1424` | 主文字 |
| `--dp-text-secondary` | `#1f2937` | 次文字 |
| `--dp-text-muted` | `#3f4a5c` | 说明文字 |
| `--dp-text-tertiary` | `#5b6779` | 辅助 / 元信息 |
| `--dp-accent` | `#4f46e5`（默认，可自定义） | 强调 / 主按钮 |
| `--dp-accent-deep` | `#4338ca` | 强调渐变深端 |
| `--dp-tag-soft` | `color-mix(accent 12%, #fff)` | 标签 / 选中底 |
| `--dp-danger-soft` | `#fef0f0` | 危险操作底 |

### 4.3 Dark 主题（`html.dark`）

| Token | 值 | 用途 |
| --- | --- | --- |
| `--dp-panel-bg` / `--dp-panel-bg-image` | `#131722` / `linear-gradient(180deg,#1b2030,#131722,#0f1219)` | 面板底（bg-color + bg-image） |
| `--dp-card-bg` / `--dp-card-alpha` | `#23262f`（保持中性，强调色留给边框/悬停/标签） / 卡片色 82% | 卡片 / 弹窗底（列表卡片半透明） |
| `--dp-card-border` | `#3a4150` | 卡片描边 |
| `--dp-card-hover-border` | `color-mix(accent 55%, #23262f)` | 卡片悬停描边（跟随强调色） |
| `--dp-hover-bg` | `color-mix(accent 12%, #1a1d24)` | 悬停底 |
| `--dp-btn-bg` | `#2b2f38` | 次级按钮 / 输入底 |
| `--dp-divider` | `#383d47` | 分割线 |
| `--dp-text-primary` | `#f4f7fc` | 主文字 |
| `--dp-text-secondary` | `#dbe2ee` | 次文字 |
| `--dp-text-muted` | `#aab3c6` | 说明文字 |
| `--dp-text-tertiary` | `#8f9ab0` | 辅助 / 元信息 |
| `--dp-accent` | `#6366f1`（默认，可自定义） | 强调色 |
| `--dp-accent-deep` | `#4f46e5` | 强调深端 |
| `--dp-danger-soft` | `rgba(245,108,108,.18)` | 危险操作底 |

### 4.4 配色禁令

- 不新增调色板、不引入第二强调色、不用高饱和大面积色块。
- 渐变仅限：面板底（`--dp-panel-bg` 的靛蓝纵深渐变）、强调色进度条 / 激活 pill（`linear-gradient(180deg, rgba(255,255,255,.18), transparent)` 之类的一层高光），其余一律纯色。
- 信息不能只靠颜色表达（错误要有图标或文字）。

---

## 5. 字体与排版

### 5.1 字族

```css
"PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", -apple-system,
BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif
```

- 使用系统字体：中文覆盖好、无网络字体加载、与 macOS / Windows 原生观感一致。
- 代码 / 哈希 / 路径：`font-mono`（或 `[font-family:ui-monospace,SFMono-Regular,Menlo,monospace]`）。

### 5.2 字号刻度（`text-dp-*`）

| Token | 值 | 用途 |
| --- | --- | --- |
| `text-dp-2xs` | 11px / 1.4 | 极小元信息、徽章、提示（下限） |
| `text-dp-xs` | 12px / 1.45 | 辅助说明、时间、路径 |
| `text-dp-sm` | 13px / 1.5 | 次要正文、表单、列表副行 |
| `text-dp-base` | 14px / 1.55 | 正文（body 默认） |
| `text-dp-md` | 15px / 1.5 | 区块标题、聊天气泡 |
| `text-dp-lg` | 17px / 1.4 | 独立窗口标题 |

规则：
- 不使用小于 10px 的文字；12px 以下仅用于元信息，不承载关键操作。
- 展示级字号（16 / 18 / 20 / 24 / 56）只用于大数字、计时器与窗口标题，不用于正文。
- 标题层级用 **字重 + 字号** 一起表达（如 13px/600 vs 13px/400）。
- 数字（大小、计数、时间、进度）加 `tabular-nums`。
- 不在正文用全大写英文标签（品牌名 `DESK PET` 这类标识除外）。
- 截断规则：标题 / 路径可 `truncate` 且必须带 `title`；正文说明允许换行；数字、金额、日期不截断。

---

## 6. 间距与布局

### 6.1 间距刻度

UnoCSS 默认 4px 基数：`0.5`=2 · `1`=4 · `1.5`=6 · `2`=8 · `2.5`=10 · `3`=12 · `3.5`=14 · `4`=16 · `5`=20 · `6`=24。

| 场景 | 建议 |
| --- | --- |
| 图标与文字 | 4–6px |
| 卡片内边距 | 8–12px |
| 卡片间距 | 6px |
| 区块之间 | 8–12px |
| 工具栏高度 | `min-h-9`（36px） |
| 弹窗内边距（紧凑） | 左右 10px，上下 2–6px |

### 6.2 窗口与容器

| 容器 | 尺寸 |
| --- | --- |
| 主面板（展开） | 默认 460×600，最小 460×600，可拖拽缩放 |
| 精灵（折叠） | 72×72 基准，随 `sprite_size`（32–96）变化 |
| 独立窗口 | 各自最小尺寸（如 `media` 900×640 / 最小 760×540，`quicksearch` 640×460，`statuspop` 336×480） |
| 界面缩放 | 80%–150%（`ui_scale`），外壳不缩放 |

- 页面结构统一：`view-root` → `view-toolbar` → `view-scroll`。
- 一屏内优先纵向滚动，不横向滚动。

---

## 7. 圆角

| Token / 场景 | 值 |
| --- | --- |
| `rounded-dp-sm` | 6px（小徽章、小控件） |
| `rounded-dp-md` | 8px（输入框、按钮、下拉） |
| `rounded-dp-lg` | 10px（卡片、提示条） |
| `rounded-dp-xl` | 14px（弹窗、独立窗口卡片） |
| 面板外壳 | `rounded-2xl`（16px） |
| 标签导航 / 胶囊 | `rounded-full` 或 13px |

- 元素越大圆角越大；同级元素的圆角必须一致。

---

## 8. 阴影与材质

### 8.1 阴影

| Token | 用途 |
| --- | --- |
| `shadow-dp-card` | 卡片默认（几乎不可见，只做轻微分层） |
| `shadow-dp-card-hover` | 卡片悬停 |
| `shadow-dp-panel` | 面板、弹窗、浮层 |

- 阴影只在需要表达“浮起”的层使用；平面元素不加阴影。
- 暗色下阴影更重、更黑；亮色下更浅、更散。

### 8.2 磨砂玻璃材质（`glass-material`）

| 变量 | Light | Dark |
| --- | --- | --- |
| `--dp-glass-bg` | 卡片色 86% | 卡片色 86%（跟随强调色卡片底） |
| `--dp-glass-stroke` | 卡片边框 75% | 卡片边框 75% |
| `--dp-glass-highlight` | 顶部 1px 白色内高光 | 顶部 1px 白色内高光（弱） |
| `--dp-glass-blur` | 24px | 24px |

使用范围：弹窗（`dp-dialog`）、工具提示（`dp-tip`）、命令面板、toast、下拉 / 选择器浮层。
`prefers-reduced-transparency: reduce` 时退化为实底、去掉模糊。
**不要**把玻璃层叠在玻璃层上；不要给大段正文加模糊背景。

---

## 9. 动效

| Token | 值 | 用途 |
| --- | --- | --- |
| `--dp-duration-fast` | 120ms | 按下 / 微反馈 |
| `--dp-duration-base` | 160ms | 颜色、悬停、展开 |
| `--dp-ease-out` | `cubic-bezier(0.23, 1, 0.32, 1)` | 进入 / 反馈（默认） |
| `--dp-ease-in-out` | `cubic-bezier(0.77, 0, 0.175, 1)` | 屏内移动 |

- 统一用 `transition-dp` 快捷类：只过渡颜色 / 透明度 / 变换 / 阴影，150ms 强 ease-out。
- 只动画 `transform` 与 `opacity`；不要动画 `width` / `height` / `margin` / `padding`。
- 按钮按下 `scale(0.98)`；弹窗 / 提示不使用 `scale(0)` 入场。
- 键盘高频操作（命令面板、标签切换）不加动画。
- 必须尊重 `prefers-reduced-motion`：`motion-reduce:` 变体或 `@media` 直接落到终态。

---

## 10. 图标

- 全部使用 SVG 图标组件（`@element-plus/icons-vue` 或项目内 SVG），**禁止 emoji 充当图标**。
- 尺寸：9 / 10 / 11 / 12 / 13 / 16 / 18px，按文字层级取；同一层级保持一致。
- 纯图标按钮必须有 `aria-label` 或 `title`。
- 图标颜色跟随文字色，不单独设色（状态图标除外）。

---

## 11. 组件规范

### 11.1 按钮

| 场景 | 规范 |
| --- | --- |
| 主行动 | `el-button type="primary"`，每屏最多一个 |
| 次行动 | 默认按钮 / `text` 按钮 |
| 工具栏图标 | `size="small" text !p-0` + tooltip |
| 危险操作 | `type="danger"`，仅在确认后 |
| 尺寸 | 面板内默认 `small`；独立窗口可用默认尺寸 |

- 圆角 8px（EP `--el-border-radius-base`），过渡 160ms，按下 `scale(0.98)`。
- 文案描述结果，同一动作在流程中保持同名。

### 11.2 表单（`dp-form`）

- `label-position`：面板内紧凑表单用 `left` + `label-width="auto"`；复杂弹窗可用 `top`。
- 标签 10.5–11px，次级文字色；输入 12px。
- 必填项用 EP `required` 星号；错误显示在字段旁，不只弹 toast。
- 长字段（URL、主机、备注）独占整行；短字段（端口、有效期、CVV）可两列。
- 占位符只做示例，不替代标签。

### 11.3 卡片与列表

- 卡片：`bg-dp-card-bg border border-dp-card-border rounded-[10px] px-2.5 py-2`，悬停加 `hover:border-dp-card-hover-border hover:shadow-dp-card-hover`。
- 行内元信息用 10–11px；主标题 12.5–13px 中等字重，`truncate` + `title`。
- 徽章 / 分类标签：`shrink-0`、限宽 + 截断、带 `title`；不能把标题挤成 0 宽。
- 长列表：超过 60 条直接渲染要分页 / 懒加载 / 虚拟化。

### 11.4 弹窗

- 面板内一律 `class="dp-dialog"`（玻璃材质、14px 圆角），内容包 `<el-scrollbar class="dp-scroll pr-1">`。
- 表单类弹窗用 `dp-dialog-compact`（紧凑内边距）。
- 宽度：面板内 340–400px；`min(宽度, calc(100vw - 24px))` 自适应。
- 头部：13.5px 标题；页脚：取消在左、确认在右，危险确认用 danger。
- 遮罩裁剪与限高由 `main.css` 统一处理，不要再写局部定位。

### 11.5 提示与反馈

- Tooltip：`effect="light"` + `popper-class="dp-tip"`，面板内加 `:teleported="false"`。
- Toast：`ElMessage`；成功简短，失败必须带原因。
- 确认：破坏性操作才用 `ElMessageBox.confirm`，其余即时执行 + 撤销提示。
- 长任务：必须有进度、当前项、取消入口。

### 11.6 导航

- 面板标签：9 个默认视图，图标 + 提示；可编辑顺序 / 隐藏；命令面板 `Cmd/Ctrl+Shift+P` 提供全部视图与动作。
- 标签切换保留滚动位置；命令面板、标签切换不加动画。
- 每一层都要能返回（弹窗 Esc、窗口关闭）。

---

## 12. 可访问性

- 正文对比度 ≥ 4.5:1；大字 ≥ 3:1。玻璃材质上使用更实的文字色，不用纯灰叠透明。
- 所有可操作元素有可见 `focus-visible` 焦点环（`focus-ring`），不得 `outline: none` 无替代。
- 图标按钮有可读名称；输入框有标签。
- 不用颜色单独传达状态。
- `prefers-reduced-motion`、`prefers-reduced-transparency` 都要有降级。
- 指针目标：桌面端图标按钮至少 24×24 命中区（带 padding），主要按钮至少 32px 高。

---

## 13. 反模式（不要做）

- ❌ 新建一套调色板 / 第二种强调色 / 大面积高饱和色块。
- ❌ `transition: all` 或过长动效（> 300ms 的 UI 过渡）。
- ❌ 9px 以下文字、灰底灰字、纯靠 hover 才能触发的关键操作。
- ❌ 用 emoji 当图标。
- ❌ 在玻璃层上再叠玻璃层，或给正文加模糊背景。
- ❌ 卡片里堆满同权重信息，没有主次。
- ❌ 固定宽度按钮装长文案（会被翻译撑爆）。
- ❌ 不加 `title` 的省略号截断。

---

## 14. 新页面检查清单

- [ ] 使用 `dp-*` 颜色、`text-dp-*` 字号、`rounded-dp-*` 圆角、`shadow-dp-*` 阴影。
- [ ] 结构为 `view-root` / `view-toolbar` / `view-scroll`。
- [ ] 460×600 下不溢出；320px 宽（界面缩放 150%）下不横向溢出。
- [ ] Light / Dark 都检查过。
- [ ] 长文本、空列表、1 条、1000 条、缺失字段都有兜底。
- [ ] 键盘可聚焦、焦点可见、图标按钮有名称。
- [ ] 动效 ≤ 200ms 且尊重 reduced motion。
- [ ] 文案：按钮描述结果、错误带原因、无占位空字符串。
- [ ] `npm run check:i18n` 与 `npm run build` 通过。

---

## 15. 变更流程

1. 需要新颜色 / 新圆角 / 新字号 → 先改本文件并在 `main.css` / `uno.config.ts` 定义 token。
2. 不允许在组件里直接写新的 hex、`text-[9px]` 这类低于刻度的值。
3. 页面级特例写入 `design-system/pages/<page>.md`，注明覆盖范围与原因。
4. 依赖（Element Plus / UnoCSS）升级后，复核本文件中的数值是否仍然成立。
