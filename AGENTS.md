# Desk Pet 开发约定

桌面宠物应用：Tauri 2 + Vue 3 (`<script setup>` + TS) + Element Plus 2.13 + UnoCSS；Rust workspace。

## 常用命令

```bash
npm run dev                 # Vite dev（端口 1820，HMR 1821）
npm run build               # 前端构建（含 vue-tsc 类型检查）
npm run check:i18n          # i18n 键位对齐检查（zh-CN vs en flat 后集合相等）
cargo check                 # Rust 静态检查
cargo clippy --workspace --all-targets -- -D warnings   # CI 同款质量门禁
cargo fmt --all             # 提交前格式化（CI 会跑 --check）
cargo test --workspace      # Rust 全部测试
npm run licenses:generate   # 依赖变更后重新生成 THIRD-PARTY-NOTICES.md
```

- 前端改动以 `npm run build` 通过为准；Rust 改动须过 `cargo check` 与相关 `cargo test`。
- i18n：`src/i18n/zh-CN.ts` 与 `en.ts` 键位必须完全对齐（flat 后集合相等），改动后跑 `npm run check:i18n`。
- 依赖（Cargo.toml / package.json）变更后须重新运行 `npm run licenses:generate` 更新第三方许可清单。

## CI 与 lint 纪律（借鉴 Arke）

- 每次 push/PR 跑 `.github/workflows/ci.yml`：前端 job（i18n 对齐 + 类型检查 + 构建）与 Rust job（fmt --check + clippy `-D warnings` + test），任一失败即红；发版前问题不再等到 release 才暴露。
- workspace lints 定义在根 `Cargo.toml` 的 `[workspace.lints]`，各 crate 以 `[lints] workspace = true` 引用；新增 crate 必须带上这一段。
- 当前 deny：`clippy::dbg_macro` / `todo` / `unimplemented`。待加严项（print_stdout、unwrap_used、mod_module_files）在根 Cargo.toml 注释里写明了未开的原因，修完存量再逐项开闸。
- clippy 告警保持清零：新告警要么修掉，要么用 `#[expect(clippy::xxx, reason = "...")]` 写明理由——不写理由的 `#[allow]` 不要出现。
- Rust 代码提交前过 `cargo fmt --all`；CI 的 `--check` 会让未格式化的提交直接红。

## 样式：统一 UnoCSS，不写 scoped CSS

- **设计规范以 [`design-system/MASTER.md`](design-system/MASTER.md) 为准**：颜色只用 `dp-*` 语义 token，字号 / 圆角 / 阴影 / 动效使用其中定义的刻度，不新增配色体系。

新样式一律用 UnoCSS 工具类；除第三方库深度覆盖等极端情况外不再新增 `<style scoped>`。

### 主题 token（uno.config.ts）

- 颜色：`text-dp-primary/secondary/muted/tertiary`、`text-dp-accent`、`bg-dp-card-bg/panel-bg/btn-bg`、`border-dp-card-border/divider` 等，均映射 `--dp-*` 变量。
- 阴影：`shadow-dp-card`、`shadow-dp-panel`、`shadow-dp-card-hover`。
- 动画：在 `theme.animation`（durations/timingFns/counts/keyframes）中注册后使用 `animate-xxx`，如 `animate-blink`、`animate-cleanup-slide`。
- 快捷类：`view-root`、`view-toolbar`、`toolbar-title`、`view-scroll`（含 el-scrollbar thumb 样式）。

### 已验证的关键写法

- EP 内部元素：任意变体 `[&_.el-input\_\_inner]:text-[11.5px]`（模板里 `__` 写成 `\_\_`）；EP 根元素自身的 class 直接写在组件上，后代用 `[&_.el-xxx\_\_yyy]:`。
- 状态标记类 + 同元素变体：元素带 `is-loading` 等标记时用 `[&.is-loading]:before:hidden`；祖先标记用 `[.msg-row:hover_&]:opacity-55`。
- 兄弟覆盖：`[&_.el-button+_.el-button]:ml-0.5`。
- 减动效：`motion-reduce:animate-none motion-reduce:opacity-50` 等变体。
- 渐变一律任意值：`bg-[linear-gradient(135deg,...)]`；**不要用 `bg-gradient-to-*`**（oklch 插值会与设计稿有偏差）。
- 可能冲突的属性（bg/border/color/font-weight）不要叠加 class，用互斥三元绑定 `:class="cond ? '...' : '...'"`——uno 输出顺序不保证后者胜出。
- 隐藏元素用 `hidden`，不用自定义类。
- 语义类名仅保留给 JS 钩子或任意变体标记（`active`、`removed`、`failed`、`dragging` 等）。

### CSS 加载顺序（关键）

`src/main.ts` 中的导入顺序必须是 Element Plus css → `virtual:uno.css` → `main.css`：
uno 与 EP 的规则常为同优先级，uno 必须后加载才能在冲突时胜出。
**`src/notify-main.ts` 禁止导入 `virtual:uno.css`**——它会把 uno 拆成共享 chunk 并在 index.html 中先于 EP 的 main-*.css 加载，导致主窗口工具类被 EP 反超。

### 产物验证注意事项

构建产物被 minifier 改写：选择器中 `\_` 归一化为 `_`、`rgba→hex`、keyframes 内 `translateX(340%)` 变 `translate(340%)`。grep 产物时用去转义/宽松模式。

## 结构

- `src/views/`：页面（Clipboard/Pomodoro/Stash（收藏，含便签）/Chat/Account/Settings/Toolbox…）。
- `src/components/toolbox/`：工具注册表 `registry.ts` + `tools/` 各工具组件。
- `src/api/`：Tauri invoke 封装；`src/types`：前后端共享类型。
- `docs/`：工程文档（架构、功能、开发、后端、发布、剪贴板同步契约），索引见 `docs/README.md`。
- Rust：`src-tauri/`（主程序 + `tauri_cmds/` 命令）、`crates/deskpet-os`（系统能力）、`crates/deskpet-store`（SQLite 存储）、`crates/deskpet-disk`（磁盘扫描 / 分类 / 删除护栏）、`crates/deskpet-integrations`（外部服务 API 适配器；当前飞书任务 v2，禁止依赖 Tauri / SQLite）、`crates/channel-client`（gRPC 实时通道客户端，自 `kit/channel/client` 搬入随仓库分发；协议契约以 kit 为准，`src/channel.v1.rs` 为已提交的生成代码，协议变更时从 kit 重新生成替换，构建不依赖 protoc）。
- `src/i18n/{zh-CN,en}.ts`：UI 文案中英双语。

## 改动与验证的诚实性

- **先复现或测量，说出原因再修**：提交说明里要能讲清问题成因；让症状消失但说不出成因的改动不要提交。
- **说出没验证什么**：「编译通过 + 测试过」不等于「能用」。没在真机/真窗口上试过的改动要明说；诚实的「未在 Windows 上验证」比自信的总结更有价值。
- **测试失败先定性**：先在未改动的干净基线复跑确认是否既有失败；不是自己引入的就报告，不要顺手跳过、放宽或删除。

## 其他约定

- 面板窗口（460×600，展开态最小 460×600，自绘 resize 手柄），macOS 为主平台；字号/间距多用任意值（`text-[10.5px]` 等）。
- 对话框/提示用 Element Plus（ElMessage/ElMessageBox/ElDialog）。
- Tauri 命令需在 `src-tauri/src/lib.rs` 注册；新权限在 `src-tauri/capabilities/` 声明。
