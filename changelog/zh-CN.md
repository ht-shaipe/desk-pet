# 更新日志（zh-CN）

本文件记录 Desk Pet 的版本变更，采用 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 风格。

历史版本记录从 0.2.0 起维护；0.1.x 及更早版本仅保留主线概要。

## [未发布]

### Added

- 新增「日程」面板（本地 SQLite `schedule_entry`）：按天查看、新建/编辑/删除、全天与开始结束时间、提前提醒（准点/5/10/30/60 分钟/1 天）、完成状态切换；应用运行中 30 秒轮询到期提醒并通过系统通知 + notify 浮层提示，启动时补扫未提醒项（`schedule_*` 命令）。
- 磁盘分析窗口新增「系统空间」只读区：展示本地 Time Machine 快照数量（`tmutil`），并引导到系统设置管理。
- 应用缓存清理：声明式清单扫描 AI 工具与编辑器（Claude Code、Codex、Cursor、VS Code、Windsurf、Zed）的缓存目录，只清白名单缓存名、黑名单目录（登录态 / 会话 / 备份）绝不触碰，清理前再次校验路径归属；清理页新增「应用缓存」卡片。
- 磁盘清理增强：新增 iOS 备份、Xcode Archives、模拟器运行时、邮件附件下载等 macOS 大块垃圾规则（含剪枝目录内的独立扫描根）；支持深度 / 快速两档扫描与阶段耗时展示、分类汇总；扫描会话按 60 分钟 TTL、最多 4 份保留，并提供分页读取候选的命令。
- 磁盘分析窗口新增空间变化分析：保存目录快照（最近 3 份）并与当前扫描对比，按显著 / 快速 / 轻微 / 减少 / 新增分级，支持目录下钻分页；另加大文件侧栏（≥10 MB，最多 200 个）、面包屑「上一级」按钮。
- 废纸篓不可读（缺少完全磁盘访问权限）时给出一次可见提示，而不是静默不工作。
- 卸载残留提示更可靠：同时监控 `~/.Trash` 与各卷 `.Trashes/<uid>`；已提示记录持久化到 `uninstall_handled.json`，Desk Pet 未运行期间删除的应用下次启动会补提示，应用离开废纸篓后再次删除会重新提示。
- 磁盘清理新增「快速清理」：以当前用户目录为根一键扫描并自动勾选 Rust `target` 构建目录、缓存与全部日志（`.log` 文件 + `Logs` 目录，日志时间自动设为「全部」），扫描完成自动打开复核清单；仍复用删除护栏与回收站默认模式，三类内容可分别勾选（`CleanupTool.vue`）。清理页同时简化为「快速清理」+「深度分析清理」入口：移除扫描目录 / 卷选择 / 日志时间 / 结果过滤列表等手动扫描 UI，底部按钮直达独立磁盘分析窗口。
- 多媒体处理工具与独立窗口（`media`，900×640）：ffmpeg 一键检测 / Homebrew 安装与实时日志、视频音轨提取（无损抽取 / MP3 / WAV，可取消与定位文件）；whisper.cpp 本地语音转文字（`base`/`small`/`turbo`/`medium` 模型按需下载、HF 镜像、删除模型、ffmpeg 预处理 16kHz WAV、实时增量文本与复制结果）；文字转语音（macOS 系统 `say` 声音筛选 / 语速 / 试听保存，微软 Edge TTS 11 个神经声音、语速 0.5–2.0、试听保存）；工具箱「多媒体处理」与命令面板直达。
- 通用磁盘分析后端能力（`disk_analysis_cmds`）：任意目录单遍遍历统计总大小 / 大文件 / 过期文件，结果快照保留 10 分钟并支持取消；独立 SSE 端点 `/analysis/events/<job>`；`disk_analysis_plan` / `disk_analysis_delete` 仅接受该快照内条目并复用清理模块的删除护栏与删除事件（当前尚未接入面板界面）。
- 命令面板（展开态 `Cmd/Ctrl+Shift+P`）：覆盖面板的命令浮层，按前缀 / 包含 / 关键词过滤，支持切换视图、收起面板、切换主题、番茄钟控制、清空剪贴板、快捷搜索、工具箱工具、检查更新与退出；方向键选择、Enter 执行、Esc 关闭（`src/components/layout/CommandPalette.vue`）。
- 导航布局编辑器：头部右上角进入编辑态，拖拽排序、点击隐藏、恢复隐藏项与一键重置，至少保留一个可见标签，顺序与隐藏项存 `localStorage` 的 `panel.navLayout`。
- 界面缩放：设置 → 外观新增 80%–150% 滑块（`settings.ui_scale`，默认 100%），面板内容层整体 CSS `zoom` 并补偿宽高，外壳圆角 / 阴影 / 定位不缩放；独立窗口不跟随；`ConfigStore` 同步 `--dp-ui-zoom`。
- 听写输入兜底（`src/lib/dictation.ts`）：macOS 听写/AI 合成输入在 WKWebView 中以「整句 keydown」注入时手动接管插入，保证文本落入输入框；正常键盘输入与 IME 不受影响。另查明：系统听写（双击 Fn）要求应用以 .app 包运行，`tauri dev` 裸二进制（bundleID=NULL）下无法激活，属 dev 模式限制（见 `docs/development.md`）。
- 系统监控历史回溯：后台每 30s 采样写入 SQLite，数据保留 30 天；工具箱「系统监控 → 历史」页支持 1h / 6h / 24h / 7d / 30d 范围查询与某时刻 Top 应用内存快照。
- 文件占用工具：查询占用某文件 / 目录的进程，支持结束进程。
- 端口工具：本机网络连接查询（TCP + UDP，可按端口过滤、结束占用进程）+ TCP connect 端口扫描（IP 范围 / 端口列表、实时进度、可中途停止、只看开放端口）。
- CPU 占用 Top 应用：按应用聚合的 CPU 占用排行（工具箱监控页）。
- 内置 MCP 服务端：独立二进制 `desk-pet-mcp`，本机 AI 客户端经 stdio JSON-RPC 只读查询系统状态（实时采样 / 内存 Top / CPU Top / 磁盘空间），默认关闭，不暴露剪贴板 / 收藏 / 聊天等隐私数据。
- `PRIVACY.md` 隐私政策（中英双语）。
- 路线图（`docs/roadmap.md`）与 changelog 文档体系（`changelog/zh-CN.md`、`changelog/en-US.md`）。
- 发布体积门禁：CI 构建后校验各平台安装包体积（基线取 v0.1.39 实测 ×1.15，见 `scripts/artifact-size-budget.json`），超限即 fail 防依赖膨胀悄悄推大体积；体积表写入 job summary 并追加到 Release notes（借鉴 WallpaperRust 的 CI size gate）。
- 发布机密扫描（借鉴 Pane 的 forbidden-scan）：发版 CI 上传前解包安装包/更新包，按 latin-1 + UTF-16LE 双编码扫描防绕过（`scripts/scan-release.py`），规则 `scripts/secret-scan-rules.txt`（GitHub/AI 服务商/云厂商令牌、私钥等），命中即 fail；已知误报加 `scripts/secret-scan-allow.txt`（命中点 ±64 字符窗口匹配）。
- 自身常驻性能度量（借鉴 Pane 的 measure-* 脚本体系）：`scripts/measure-app.py` 采样冷启动（LaunchServices 启动 → 进程可见 → CPU 回落）与空闲 RSS/CPU，macOS 发版 CI 自动记录到 job summary；只看跨版本趋势，不做门禁。
- VirusTotal 扫描（借鉴 rustyfiles）：`scripts/virustotal_scan.py` + reusable workflow `.github/workflows/virustotal.yml`，发版自动上传 .dmg/.exe/.msi 扫描，报告以 `virustotal` 分区追加进 Release notes；SHA-256 命中已有报告直接复用、免费档限流 16s/次、>32MB 走大文件上传接口；扫描失败不阻断发布（杀软误报常见，透明化而非门禁），未配置 `VT_API_KEY` 静默跳过。
- Release notes 分区维护机制：`scripts/relnotes.py` 提供 marker 段（size-report / virustotal）读写共享模块，各脚本只替换自己负责的分区，互不覆盖；`scripts/append_release_sizes.py` 重构接入（原 `split(marker)[0]` 写回会截断后续分区）。
- 发布构建缓存预热（借鉴 rustyfiles）：`.github/workflows/cache.yml` 在 main 分支产出依赖缓存（macOS arm64/x64 + Windows x64 三矩阵，占位 `dist/` 兜底 tauri codegen），`lookup-only` 命中秒退；release.yml 改为只读复用（`rust-cache` `save-if: false`），tag 发版不再每平台全量重编 10+ 分钟。
- 发版 workflow 的 GitHub Actions 全部 pin 到 commit SHA（浮动 tag 可被外部覆盖，供应链加固）；`Cargo.toml` 新增 `[profile.fast]`（继承 release、LTO off、codegen-units=16）供本地快速联调。
- 工程约定新增「改动与验证的诚实性」条款（`AGENTS.md`）：先复现或测量说出原因再修、明确说出没验证什么、测试失败先在干净基线定性。
- 快捷搜索内联答案（借鉴 Pane inline answers）：输入算式 / 单位换算（长度、重量、数据量、时间、温度）/ 时间戳与日期 / 十六进制颜色时，结果列表顶部直接给出即时答案卡，回车复制（`src/lib/inlineAnswer.ts`，递归下降安全求值不走 eval，全离线）。
- 工具箱新增「生成与转换」合集与「编解码」扩展：「生成与转换」（`devkit`）以页签整合哈希校验（Rust 流式一次遍历同时算 MD5/SHA-1/SHA-256/BLAKE3，支持期望值自动比对）、密码生成（crypto 随机、字符集与长度可配、熵值强度提示）、UUID 生成（v4 / v7 时间戳有序批量生成）、时间戳转换（实时时钟、秒/毫秒自动识别、本地/UTC/ISO/相对时间）；URL 编解码（含查询参数解析）并入「编解码」工具作为第三个页签（Base64 / URL / DES）。
- 密码保险箱（MVP）：面板新增「密码」标签页，本地账号密码管理（条目 CRUD / 分类 / 搜索 / 收藏 / 密码生成器）；复制密码不进剪贴板历史且默认 20 秒自动清剪贴板；导出/导入为口令加密备份（PBKDF2-HMAC-SHA256 210k 迭代 + AES-256-GCM，口令丢失无法恢复）；支持 Chrome/Edge 密码 CSV 导入。安全边界如实声明：本地仅密码字段 AES-256-GCM 加密且密钥同机存放（轻量混淆，防随手翻看不防整机数据被拷），详见 `docs/feature-passwords.md`。
- 密码保险箱多类型条目：六种类型（网站 / 服务器 / 数据库 / 支付 / 私密笔记 / WiFi），类型专属明文字段（主机 / 端口 / 库名 / SSID 等）存 `extra` JSON 列、卡号与 CVV 等敏感字段与密码同级 AES-256-GCM 加密（`secret_fields_enc` 列），列表掩码显示（卡号仅末 4 位）、复制走自动清通道；工具栏增加类型筛选，搜索覆盖类型字段与备注；编辑对话框按类型动态渲染字段（下拉选项 allow-create）；旧数据与旧备份自动归为「网站」类型，导出格式向后兼容。

### Changed

- 快速启动：点击启动项或快捷操作成功后自动收起主面板；启动失败时保留面板显示错误。
- 剪贴板：点击条目复制（文本 / 图片）成功后，等「已复制」提示关闭再自动收起主面板（期间切走标签则不收起）。

### Fixed

- 修复更换精灵头像后再次更换不生效：头像改用唯一文件名（`avatar-<时间戳>.<ext>`），避免同名覆盖被 WebView / `asset` 协议缓存；旧头像文件自动清理（含历史 `avatar.<ext>`）。
- 发版 CI 体积门禁 step 在 Windows runner 上改用 `python` 调用（`python3` 别名在 Windows 镜像不保证存在）。
- hub 发版 workflow `launch_group` 重复调用修复：原实现每组文件上传两遍（成功响应被覆盖），去重后每组只调一次。
- 模型下载防御强化（`crates/deskpet-embed/src/download.rs`）：单文件 256MB 上限双重检查（HEAD 预检 + 流式累计兜底）、写入字节数与探测大小一致性比对防截断权重入库、RAII 守卫保证任何失败路径清理 `.part`（原实现仅取消分支清理，磁盘满等写失败会留脏文件）、启动时 GC 崩溃残留的陈旧 `.part`（>1h）。

## [0.1.x] 主线概要（0.1.1 – 0.1.39，2026-10 至 2026-12）

0.1.x 系列共发布 39 个版本，以下按主线归纳，不再逐版本罗列：

### Added

- 桌面精灵与主面板：无边框透明置顶精灵、位置记忆、单击展开面板、系统托盘、全局快捷键、单实例与开机自启。
- 主面板八标签页：AI 接入、剪贴板、收藏（含便签）、工具箱、快速启动、番茄钟、账户、设置。
- 工具箱与工具注册表架构：二维码、Base64、DES 加解密、图片压缩、磁盘清理、文档转换、系统监控、文本对比、代码格式化等工具。
- 独立窗口：磁盘分析（treemap）、图库（EXIF / 去重 / 标签）、文档管理、接口请求、文本对比、悬浮监控条、状态浮层、卸载残留提示。
- 快速启动：应用 / 网址 / 命令三类入口，拼音搜索与启动历史加权排序。
- 账户与云同步：手机号注册 / 登录，收藏与剪贴板云同步（增量拉取 + 墓碑 + LWW 合并）。
- 基于 gRPC 双向流的实时通道：设备注册、心跳、任务下发、推送消息、登录态绑定。
- 快捷搜索：Spotlight 式全局搜索窗，聚合启动项 / 应用 / 工具 / 收藏 / 剪贴板历史 / 文档 / 图片，拼音模糊匹配 + 可选标题语义搜索。
- AI 接入：OpenAI 兼容流式对话、函数调用 agent、内置工具、MCP 外部工具（stdio / HTTP）。
- 发布与自动更新：GitHub Actions 多平台构建、Tauri 更新器签名更新、hub 发版接口。

### Fixed

- 发布链路多次修复：hub 上传超时与假成功防线、清单 URL 规范化、NSIS 安装器图标等。
- macOS 磁盘扫描「完全磁盘访问」引导、未登录 gRPC 连接等问题修复。
