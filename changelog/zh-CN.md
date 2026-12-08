# 更新日志（zh-CN）

本文件记录 Desk Pet 的版本变更，采用 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 风格。

历史版本记录从 0.2.0 起维护；0.1.x 及更早版本仅保留主线概要。

## [未发布]

### Added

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

### Fixed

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
