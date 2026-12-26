# 后端参考

本文是 Rust 侧与持久化层的清单式参考：workspace 结构、`AppState`、全部 Tauri 命令、事件、SQLite 表、
`settings.json` 字段、后台任务与外部协议。设计动机与数据流见 [architecture.md](architecture.md)。

## 1. Workspace 结构

```text
Cargo.toml                 # workspace 根：统一依赖版本 + release profile
crates/
  deskpet-store/           # SQLite、设置、迁移、头像、图库 / 文档数据层、密码保险箱加密（不依赖 Tauri）
  deskpet-os/              # 应用启动、快捷操作、剪贴板、文件、图片、监控、菜单栏、窗口圆角、计量网络、QoS
  deskpet-disk/            # 磁盘扫描、大小计量、分类、删除护栏、treemap、insights、通用分析
  deskpet-embed/           # 语义搜索：分词、本地模型推理、下载与向量化管线
  deskpet-integrations/    # 外部服务 API 适配器（当前飞书任务 v2），不依赖 Tauri / SQLite
  channel-client/          # gRPC 双向流客户端（proto 副本 + 已提交生成代码）
src-tauri/
  src/lib.rs               # Builder、插件、命令注册、启动时序
  src/tauri_cmds/          # 按域拆分的命令薄壳
  src/state.rs             # AppState
  src/paths.rs             # 应用数据目录
  src/channel.rs           # gRPC 通道运行时
  src/mcp.rs               # MCP 客户端
  src/tray.rs              # 托盘菜单
```

### 1.1 crate 职责

| crate | 关键模块 | 职责 |
| --- | --- | --- |
| `deskpet-store` | `store.rs`、`settings.rs`、`models.rs`、`migrate.rs`、`avatar.rs`、`gallery.rs`、`docs.rs`、`opencode.rs`、`metrics.rs`、`title_vector.rs`、`vault.rs` | 打开 SQLite（WAL）、建表 / 补列 / 迁移、设置读写、头像落盘、图库 / 文档 / 历史性能 / 向量数据、密码保险箱加密与导出格式 |
| `deskpet-os` | `apps.rs`、`launch.rs`、`actions.rs`、`clipboard.rs`、`files.rs`、`icons.rs`、`imaging.rs`、`watermark.rs`、`hash.rs`、`monitor.rs`、`menubar.rs`、`window.rs`、`pointer.rs`、`device.rs`、`http.rs`、`template.rs`、`proc.rs`、`lsof.rs`、`portscan.rs`、`smc.rs`、`disk.rs`、`animation.rs`、`network.rs`、`power.rs`、`thread_qos.rs` | 系统集成与可独立测试的文件 / 图片 / 哈希 / 采样 / HTTP（共享 Cookie jar、SSE）逻辑 |
| `deskpet-disk` | `scan.rs`、`size.rs`、`classify.rs`、`tree.rs`、`removal.rs`、`treemap.rs`、`insights.rs`、`space.rs`、`pool.rs`、`uninstall.rs`、`analysis.rs` | 扫描、硬链接去重、分类、风险与删除护栏、treemap 布局、应用卸载残留扫描 / 清理、通用目录分析（单遍遍历 / 结果上限 / 取消回调） |
| `deskpet-embed` | `tokenizer.rs`、`model.rs`、`api.rs`、`download.rs`、`pipeline.rs` | 语义搜索：WordPiece 分词、candle CPU 推理（bge-small-zh-v1.5）、OpenAI 兼容 `/embeddings`、模型按需下载、向量缓存与对账 / 余弦检索 |
| `deskpet-integrations` | `feishu/auth.rs`、`feishu/client.rs`、`feishu/models.rs` | 外部服务协议边界；当前为中国大陆飞书开放平台任务 v2 客户端，凭据仅在进程内使用，不含同步存储与 UI |
| `channel-client` | `client.rs`、`channel.v1.rs`、`proto/channel.proto` | tonic 客户端：Hello、心跳、重连、任务确认 / 进度、用户资料上报 |

`deskpet-*` 不依赖 Tauri，是补充单元测试的首选位置。协议契约以 `crates/channel-client/proto/channel.proto`
为准；`src/channel.v1.rs` 是已提交的生成代码，构建不依赖 `protoc`。

外部服务继续按**服务端归属拆分**：`deskpet-integrations` 只放飞书等第三方 API 客户端与协议模型；用户自有服务端的认证、请求/响应契约后续按独立 provider 模块扩展，不能把其业务 API 混入飞书 adapter。Tauri 命令层作为编排边界，负责从本地 `ScheduleEntry` 映射远端任务、处理冲突与调用 `deskpet-store` 保存远端 ID / 同步游标。当前只建立飞书网络客户端，还未添加 UI、OAuth 流程、设置持久化、同步映射表或后台自动同步；这些依赖产品授权方式和自有服务端 API 契约，不能预设。

### 1.2 release profile

workspace 根 `Cargo.toml` 对 release 开启 `lto = true`、`codegen-units = 1`、`opt-level = 3`、
`panic = "abort"`、`strip = true`，用于压缩安装包体积。另有 `[profile.fast]`（继承 release、
去 LTO、增量编译）供本地排查 release-only 问题：`cargo build --profile fast -p desk-pet`，
产物在 `target/fast/`，性能与体积数据不以此为据。

## 2. AppState

`src-tauri/src/state.rs`，单例，通过 `app.state::<AppState>()` 获取：

| 字段 | 类型 | 用途 |
| --- | --- | --- |
| `clipboard` | `Mutex<Vec<ClipEntry>>` | 剪贴板内存历史；SQLite 为持久化来源 |
| `clipboard_secrets` | `Mutex<HashMap<String, u64>>` | 复制密码等敏感文本的轮询跳过集合；value 为到期毫秒时间戳（清理由 TTL 线程负责） |
| `store` | `Mutex<Store>` | 唯一 SQLite 连接；所有 DB 操作串行 |
| `channel` | `Mutex<Option<ChannelHandle>>` | gRPC 通道发送端与取消信号 |
| `mcp` | `Mutex<HashMap<String, McpServerHandle>>` | 已连接 MCP 服务器，key 为配置 id |
| `image_tasks` | `Mutex<HashMap<i64, Arc<AtomicBool>>>` | 图库扫描 key 为 `dir_id`，去重为 `-1` |
| `doc_tasks` | `Mutex<HashMap<i64, Arc<AtomicBool>>>` | 文档扫描取消标志，key 为 `doc_dir.id` |
| `monitor` | `Mutex<Monitor>` | 跨调用保存 CPU / 网络采样计数，用于算速率 |
| `keep_awake` | `Mutex<Option<KeepAwakeGuard>>` | `caffeinate -i` 子进程句柄；`Drop` 时自动 kill，`app_exit` 显式清理 |
| `embed` | `EmbedPipeline` | 语义搜索：模型标签 + 内存向量缓存 + 余弦检索（内部 `Mutex`） |
| `embed_backfill` | `Mutex<Option<Arc<AtomicBool>>>` | 后台标题向量化取消标志；`None` 空闲 |
| `embed_backfill_retry` | `AtomicBool` | 向量化进行中又有新触发（扫描完成）时置位，本轮结束补跑一轮 |
| `embed_download` | `Mutex<Option<Arc<AtomicBool>>>` | 本地模型下载取消标志；`None` 空闲 |

并发规则：

- 不要在持有 `store` 锁时做文件 IO / 图片解码 / 网络请求。
- 窗口、Dock、菜单栏操作走 `app.run_on_main_thread`。
- 扫描、压缩、转换、日志解析走 `spawn_blocking` 或专用 `std::thread`。
- 长任务必须注册取消标志，并在结束时移除，否则下一次任务会被误判为「进行中」。

## 3. Tauri 命令目录

共 **200** 个命令，全部在 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册。前端封装在 `src/api/*.ts`。
参数列按 Rust 侧 `snake_case` 展示；前端 `invoke` 的 key 用 camelCase（`data_url` → `dataUrl`）。

### 3.1 设置与头像（`settings_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_settings` | — | `AppSettings` | 读取 `settings.json`，不存在或损坏返回默认值 |
| `save_settings` | `settings` | `()` | 整体写回；前端快照缺 `device_id` 时保留磁盘值 |
| `set_pet_avatar` | `src` | `String` | 拷贝用户选择图片到 app data，返回新路径 |
| `reset_pet_avatar` | — | `()` | 删除自定义头像 |

### 3.2 启动器（`launcher_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_launcher` | — | `LauncherConfig` | 读取启动项列表 |
| `save_launcher` | `config` | `()` | 全量保存 |
| `launch_item` | `item` | `()` | 按 `app` / `url` / `cmd` 执行 |
| `get_app_icon` | `item` | `Option<String>` | 提取应用图标 PNG，缓存到 `icons/` |
| `get_app_icon_by_value` | `value` | `Option<String>` | 按路径 / 名称提取图标，供选择列表预览 |
| `list_apps` | — | `Vec<AppEntry>` | 枚举已安装应用 |

### 3.3 剪贴板（`clipboard_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_clipboard_history` | — | `Vec<ClipEntry>` | 返回内存快照，倒序 |
| `clear_clipboard_history` | — | `()` | 清空并删除图片文件 |
| `delete_clipboard_entry` | `id` | `()` | 删除单条，图片条目同步删文件 |
| `delete_clipboard_entries` | `ids` | `()` | 批量删除（按类型 / 日期清理） |
| `merge_clipboard_entries` | `entries`、`deleted` | `usize` | 云端拉取合并；图片条目跳过 |
| `copy_to_clipboard` | `text` | `()` | 写系统剪贴板 |
| `copy_image_to_clipboard` | `filename` | `()` | 按 PNG 文件名写图片到剪贴板 |
| `get_clip_image_dir` | — | `String` | 剪贴板图片目录绝对路径 |

剪贴板常量（`clipboard_cmds.rs`）：最多 500 条、文本最多 4000 字符、轮询 1 秒、图片上限 12 MB。
图片用 RGBA 字节 FNV-1a 64 签名去重。

### 3.4 收藏（`favorite_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_favorites` | — | `Vec<Favorite>` | 全量读取 |
| `upsert_favorites` | `items` | `usize` | 导入 / 云拉取 / 新增共用 |
| `delete_favorites` | `urls` | `usize` | 批量删除 |
| `clear_favorites` | — | `()` | 清空 |
| `read_favorite_import_file` | `path` | `String` | 读取用户选择的 JSON，上限 8 MB |
| `write_favorite_export_file` | `path`、`content` | `()` | 导出 JSON |

### 3.4a 日程（`schedule_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `schedule_list` | `range_start?`、`range_end?` | `Vec<ScheduleEntry>` | 按 `start_at` 范围查询（毫秒；半开区间 `[start, end)`），无范围返回全量 |
| `schedule_upsert` | `item` | `ScheduleEntry` | 新增/更新；空 id 生成 `sch-<uuid>`，补齐时间与状态；`tags` 为名称数组（JSON） |
| `schedule_delete` | `id` | `()` | 删除（级联删除其子任务） |
| `schedule_mark_status` | `id`、`status` | `()` | 状态切换：`todo` / `done` / `cancelled` |
| `schedule_due` | — | `Vec<ScheduleEntry>` | 到期且未提醒的待办（`remind_before_min` 已到、`reminded_at` 为空） |
| `schedule_mark_reminded` | `id` | `()` | 标记已提醒（写入 `reminded_at`，避免重复） |
| `schedule_list_subtasks` | `schedule_id` | `Vec<ScheduleSubtask>` | 某日程的子任务（按 sort_order） |
| `schedule_add_subtask` | `schedule_id`、`name` | `ScheduleSubtask` | 新增子任务（sort_order 自动递增） |
| `schedule_update_subtask` | `id`、`name?`、`done?` | `()` | 更新子任务名称/完成态 |
| `schedule_delete_subtask` | `id` | `()` | 删除子任务 |

### 3.5 密码保险箱（`password_cmds.rs`）

加密与导出格式见 [feature-passwords.md](feature-passwords.md)。vault 密钥为
`app_data_dir/vault.key`（32B 随机，首用生成，`OnceLock` 进程内缓存）。
条目分六类（`kind`：website/server/database/payment/note/wifi），类型专属明文字段在
`extra` JSON 列、敏感字段（卡号/CVV）在 `secret_fields_enc` 加密列，均由命令层处理。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `list_passwords` | — | `Vec<PasswordEntry>` | 全量；排序 favorite DESC、update_time DESC；password/secrets 填充解密明文 |
| `upsert_password` | `entry` | `PasswordEntry` | 新增 / 编辑；`password` 为空保留原密文，`secrets` 为全量期望状态（非空重加密、为空清空 `secret_fields_enc`），`id` 为空生成 `p-<uuid>` |
| `delete_password` | `id` | `usize` | 删除单条 |
| `rename_password_category` | `old`、`new` | `usize` | 批量改分类 |
| `delete_password_category` | `name` | `usize` | 条目分类迁回空串，不删条目 |
| `copy_password_secret` | `text`、`ttl_ms` | `()` | 复制并跳过剪贴板历史；TTL 线程到期清剪贴板（内容未变时） |
| `export_passwords` | `passphrase` | `String` | 导出 JSON（PBKDF2 + AES-256-GCM，见 feature-passwords.md） |
| `import_passwords` | `content`、`passphrase` | `usize` | 导入加密备份；保留原 id / 时间，重复即覆盖 |
| `import_passwords_csv` | `content` | `usize` | 导入 Chrome/Edge CSV；分类记 `Imported`、kind 为 `website` |
| `read_password_import_file` | `path` | `String` | 读取导入文件，上限 16 MB |
| `write_password_export_file` | `path`、`content` | `()` | 写出备份文件 |

### 3.6 聊天记录（`chat_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_chat_messages` | — | `Vec<ChatEntry>` | 按时间正序 |
| `add_chat_message` | `role`、`content`、`tool_calls?`、`tool_call_id?` | `ChatEntry` | 支持工具调用消息 |
| `delete_chat_message` | `id` | `()` | 删除单条 |
| `delete_chat_messages_from` | `id` | `usize` | 删除该条及之后，用于重新执行 |
| `clear_chat_messages` | — | `()` | 清空 |

### 3.7 系统与指针（`system_cmds.rs`、`pointer_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_platform` | — | `String` | `std::env::consts::OS`（`macos` / `windows`） |
| `is_low_power_mode` | — | `bool` | 系统是否处于低电量模式（macOS Low Power Mode）；桌宠据此暂停装饰性动画 |
| `network_is_expensive` | — | `Option<bool>` | 当前网络是否计量（热点 / 网络共享），更新下载前流量守卫用；`null` 表示未知（非 macOS 或尚未探测），前端按不计量处理 |
| `ci_shots_dir` | — | `Option<String>` | 读取 `DESKPET_CI_SHOTS` 环境变量，CI 截图模式返回输出目录，否则 `null` |
| `quick_action` | `action` | `()` | 深浅模式、静音、锁屏、睡眠、打开系统设置页 |
| `system_state_get` | `name` | `Result<bool>` | 查询开关状态：`dark` / `mute` / `monitorbar` / `keep-awake`（`dark`、`mute`、`keep-awake` 仅 macOS） |
| `system_state_set` | `name`、`on` | `Result<bool>` | set 语义设置上述开关；`keep-awake` 起停 `caffeinate -i` 子进程 |
| `main_open` | `view?`、`tool?`、`tab?` | `()` | 唤起主窗口并深链视图 / 工具箱工具 / 设置 tab，发 `app://open-view` 到 `main` |
| `app_exit` | — | `()` | 清理 keep-awake 子进程后退出整个应用 |
| `set_show_dock` | `visible` | `()` | 仅 macOS；切换后重新拉起主窗口 |
| `debug_log` | `scope`、`message` | `String` | 追加到 `debug.log`，返回文件路径 |
| `pointer_state` | — | `PointerState` | 全局光标坐标 + 左键状态，macOS 手动 resize 用 |

### 3.8 工具箱（`toolbox_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_clipboard_image` | — | `Option<ImagePayload>` | 读取系统剪贴板图片 |
| `set_clipboard_image` | `payload` | `()` | RGBA 图片写入剪贴板 |
| `save_qr_png` | `data_url` | `String` | 保存二维码 PNG 到 `qrcodes/` 并定位文件 |
| `save_image` | `data_url` | `String` | 保存任意图片到 `images/` 并定位 |
| `list_image_files` | `dir` | `Vec<ImageFileInfo>` | 仅当前目录、跳过隐藏文件、按名排序 |
| `compress_image_data` | `data_url`、`params` | `CompressImageResult` | 单图预览压缩 |
| `compress_image_file` | `path`、`params`、`out_dir?`、`include_data` | `CompressImageResult` | `out_dir` 为空只估算；否则写 `{out_dir}/compressed/{stem}.min.{ext}` |
| `reveal_path` | `path` | `()` | 文件管理器中定位 |
| `http_request` | `spec` | `HttpResponseData` | Rust 代理发送，绕开 WebView 跨域，回传头 / 耗时 / 体积 |
| `document_convert` | `path` | `DocumentConvertResult` | 任意格式转 Markdown；扫描版 PDF 返回 `needs_ocr` |
| `save_document_markdown` | `path`、`content` | `()` | 保存转换结果 |
| `hash_file` | `path` | `Result<FileHashes>` | 流式读取一次计算 MD5 / SHA-1 / SHA-256 / BLAKE3（小写 hex）与字节数；阻塞线程池执行 |

`CompressParamsDto`：`quality`、`max_dim`、`format`、`target_kb`、`watermark`（文字 / 图片 / 盲水印）。
`FileHashes`：`size`、`md5`、`sha1`、`sha256`、`blake3`。
`document_convert` 支持 doc/docx、ppt 系、xls 系、odt/ods/odp、rtf、epub、csv、pdf 等 12 种格式，
按内容签名探测，扩展名只作兜底。

### 3.9 磁盘清理（`cleanup_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `disk_list_volumes` | — | `Vec<VolumeDto>` | 过滤伪文件系统与系统私有挂载 |
| `disk_open_full_disk_access` | — | `()` | macOS 打开「完全磁盘访问」设置页 |
| `disk_cleanup_usage` | `root` | `DiskUsageInfo` | 所在卷总容量 / 可用空间 |
| `disk_cleanup_scan` | `root`、`log_days`、`deep?` | `CleanupStream` | 规则化候选扫描，返回 SSE 地址；`deep=false` 用快速档预算（深度 8 / 5 万目录访问），默认深度档（12 / 20 万） |
| `disk_cleanup_plan` | `scan_job_id`、`paths` | `PlanResponse` | 复核清单：targets / covered / blocked / reclaim |
| `disk_cleanup_delete` | `scan_job_id`、`paths`、`mode` | `CleanupStream` | `trash` / `permanent`，返回新 SSE 地址 |
| `disk_cleanup_cancel` | `job_id` | `()` | 幂等取消扫描或删除 |
| `disk_cleanup_candidates` | `scan_job_id`、`offset`、`limit` | `Vec<CandidateDto>` | 分页读取缓存的扫描候选（按大小降序，limit 钳制 1–1000） |
| `app_cache_scan` | — | `AppCacheScanResult` | 扫描声明的应用缓存目录（只含白名单缓存名，黑名单剪枝，见 `deskpet-disk` 的 `app_cache`） |
| `app_cache_clean` | `paths` | `u64` | 移入回收站；只接受最近一次扫描结果并再次校验路径归属 |

扫描会话按 `scan_id` 缓存在内存中，TTL 60 分钟、最多 4 份（超出丢弃最旧的）；`ScanDone` 事件带
`durationMs`、`walkMs`（并行遍历）与 `resolveMs`（硬链接归属重算）。

### 3.10 磁盘分析（`analyze_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `disk_analyzer_open` | — | `bool` | 打开 / 聚焦 `analyzer` 窗口，返回是否新建 |
| `disk_analyze_scan` | `root` | `CleanupStream` | 全树扫描，`scan_id` 即 `job_id` |
| `disk_analyze_layout` | `scan_id`、`path`、`width`、`height`、`max_depth`、`metric`、`filter?` | `LayoutResult` | treemap tile；`metric` 为 `bytes` / `files` |
| `disk_analyze_insights` | `scan_id` | `Vec<Insight>` | 「值得看看」大目录 |
| `disk_analyze_marks` | `scan_id`、`paths` | `Vec<MarkInfo>` | 标记项当前大小 / 是否存在 |
| `disk_analyze_plan` | `scan_id`、`paths` | `PlanResponse` | 标记项复核清单 + 风险 |
| `disk_analyze_delete` | `scan_id`、`paths`、`mode` | `CleanupStream` | 删除标记项并推送进度 |
| `disk_analyze_top_files` | `scan_id` | `Vec<TopFile>` | 扫描中收集的最大单文件（≥10 MB，按大小降序，最多 `TreeLimits::top_files`=200） |
| `disk_snapshot_list` | — | `Vec<SnapshotMeta>` | 列出已保存快照（新→旧） |
| `disk_snapshot_save` | `scan_id` | `SnapshotMeta` | 当前扫描树落盘为目录级快照（仓库保留最近 3 份） |
| `disk_snapshot_delete` | `file` | `()` | 删除一份快照（拒绝路径穿越文件名） |
| `disk_growth_compare` | `scan_id`、`baseline` | `GrowthReport` | 当前树与基线快照对比（根目录必须一致），最多 300 条 |
| `disk_growth_details` | `scan_id`、`baseline`、`path`、`offset`、`limit` | `Vec<GrowthEntry>` | 指定目录直接子项变化（分页，limit 钳制 1–1000） |
| `disk_growth_file_details` | `scan_id`、`baseline`、`path`、`offset`、`limit` | `Vec<GrowthEntry>` | 指定目录直接子文件变化（只比较快照里 ≥1 MB 的文件） |
| `disk_growth_export_html` | `content`、`default_file_name` | `Option<String>` | 系统保存对话框选择路径后写入 HTML 报告，返回保存路径（取消为 `null`） |

树缓存按 `scanId` LRU 保留 2 份、10 分钟 TTL。快照存于应用数据目录 `disk_snapshots/disk_growth_<timestamp>.json`，
磁盘级逻辑在 `deskpet-disk` 的 `growth` 模块（目录级聚合、`serde_json` 读写、对比分级）。

### 3.11 通用磁盘分析（`disk_analysis_cmds.rs`）

只读分析：目录总大小、大文件排行、过期文件排行。扫描逻辑在 `deskpet-disk` 的
`analysis` 模块（单遍遍历、分配大小口径、硬链接去重、支持取消/进度回调），命令层只做任务编排与 SSE。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `disk_analysis_start` | `root`、`min_large_mb?`（默认 100）、`old_days?`（默认 90，0=不收集）、`max_depth?`（默认 30） | `DiskAnalysisStream` | 启动分析，返回 `{ jobId, url }`（`url` 为 `/analysis/events/<job>`） |
| `disk_analysis_cancel` | `job_id` | `()` | 取消任务；任务已结束时返回错误 |
| `disk_analysis_plan` | `job_id`、`paths` | `PlanResponse` | 复核清单（targets / covered / blocked / reclaim）；只接受该分析结果中的条目 |
| `disk_analysis_delete` | `job_id`、`paths`、`mode` | `CleanupStream` | `trash` / `permanent`；返回 `/cleanup/events/<job>`，复用删除阶段事件 |

分析结果快照保留 **10 分钟 / 最近 4 份**；过期后 `plan` / `delete` 返回“分析结果已失效，请重新分析”。删除前会重新执行 `removal::plan` 守卫复查（系统目录、家目录、跨挂载、符号链接、类型变化等），未通过项进入 `blocked`，全部被拒时命令直接报错。

SSE 事件（`type` 区分）：

| `type` | 关键字段 |
| --- | --- |
| `started` | `root` |
| `progress` | `dirs`、`files`、`bytes`、`current`、`elapsedMs`（默认 150ms 节流） |
| `done` | `root`、`totalBytes`、`totalFiles`、`totalDirs`、`errors`、`truncated`、`durationMs`、`largeFiles[]`、`oldFiles[]` |
| `cancelled` / `failed` | — / `error` |

删除阶段（`disk_analysis_delete` 返回的 `CleanupStream`）订阅 `/cleanup/events/<job>`，事件为清理模块的删除类型：`started(mode=delete)`、`deleting`、`deleted`、`deleteDone`、`cancelled`、`failed`。

条目字段：`path`、`name`、`isDir`、`bytes`（目录为子树聚合）、`modified`（Unix 秒）。
`truncated=true` 表示达到深度/条目/结果数量上限，结果不完整。路径沿用清理扫描的展示前缀
（如 `/tmp` → `/private/tmp` 时仍显示 `/tmp/...`）。

> 分析阶段只读；删除由 `disk_analysis_plan` + `disk_analysis_delete` 对分析结果中的条目执行，复用清理模块的删除护栏与 SSE 事件。

### 3.12 文档管理（`docs_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `docs_open` | — | `bool` | 打开 / 聚焦 `docs` 窗口 |
| `docs_add_dir` | `path` | `DocDir` | 添加文档目录 |
| `docs_list_dirs` | — | `Vec<DocDir>` | 列出目录 |
| `docs_remove_dir` | `id` | `u64` | 删除目录索引，返回清理条目数 |
| `docs_scan_start` | `dir_id` | `()` | 后台增量扫描，进度走 `docs://scan-progress` |
| `docs_task_cancel` | `dir_id` | `()` | 取消扫描 |
| `docs_query` | `query` | `DocPage` | 分页 / 搜索 / 扩展名 / 排序 |
| `docs_list_exts` | — | `Vec<DocExtStat>` | 侧栏类型统计 |
| `docs_delete_item` | `id` | `()` | 移废纸篓 + 清索引；文件已不存在视为成功 |

`DocQueryDto`：`dir_id?`、`search`、`ext?`、`sort_by?`、`sort_order?`、`limit`、`offset`。

### 3.13 图库（`images_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `images_open` | `view?` | `bool` | 打开 / 聚焦 `images`；已开时用 `images://set-view` 切视图 |
| `images_open_path` | `path` | `()` | 系统默认程序打开文件 |
| `images_add_dir` | `path` | `ImageDir` | 根路径自动标记为全盘扫描 |
| `images_list_dirs` | — | `Vec<ImageDir>` | 列出图库目录 |
| `images_remove_dir` | `id` | `()` | 删除目录索引 |
| `images_scan_start` | `dir_id` | `()` | 后台增量扫描，进度走 `images://scan-progress` |
| `images_task_cancel` | `task_key` | `()` | 取消扫描 / 去重 |
| `images_query` | `query` | `ImagePage` | 分页 / 目录 / 收藏 / 文档图 / 标签 / 搜索 |
| `images_detail` | `id` | `Option<ImageDetail>` | 条目 + 标签 |
| `images_set_fav` | `id`、`fav` | `()` | 收藏开关 |
| `images_delete_item` | `id` | `()` | 单条移废纸篓 + 清缩略图 |
| `images_list_tags` | — | `Vec<ImageTag>` | 全部标签 |
| `images_item_tag_pairs` | — | `Vec<ItemTagPair>` | 条目-标签关系，缩略图色点用 |
| `images_add_tag` | `name`、`color` | `ImageTag` | 新建标签 |
| `images_rename_tag` | `id`、`name`、`color` | `()` | 重命名 / 改色 |
| `images_delete_tag` | `id` | `()` | 删除标签 |
| `images_set_item_tag` | `item_id`、`tag_id`、`on` | `()` | 绑定 / 解绑 |
| `images_dedup_start` | — | `()` | 对同尺寸且未哈希文件算 blake3 |
| `images_dup_groups` | — | `Vec<ImageDupGroup>` | 重复组 |
| `images_delete_paths` | `paths`、`ids` | `()` | 批量移废纸篓，一次 Finder 调用只响一次 |

`ImageQueryDto`：`dir_id?`、`fav_only`、`doc_only`、`tag_id?`、`search`、`limit`、`offset`。
`img://` 不是命令，而是自定义 URI 协议：`img://localhost/{thumb|full}/{id}?v=<mtime>`，路径按 id 从 DB
反查，杜绝目录遍历；Windows 下走 `http://img.localhost/...`。

### 3.14 系统监控（`monitor_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `monitor_sample` | — | `SystemSample` | CPU / 内存 / 网络上下行 / 磁盘卷 |
| `monitorbar_toggle` | — | `bool` | 打开 / 关闭悬浮条，广播 `monitorbar://state` |
| `monitor_menubar_set` | `sample?`、`show_icon`、`sections?` | `()` | macOS 菜单栏芯片图；`sample = null` 清除 |
| `app_memory_top` | `limit?` | `Vec<AppMemory>` | 按应用聚合的内存占用排行（默认 12，夹取 1–50），状态浮层「清理释放」用 |
| `memory_release` | — | `bool` | macOS `purge` 释放非活跃内存（需管理员授权）；用户取消授权返回 `false` |
| `app_terminate` | `bundle` | `bool` | 结束 `.app` 包全部进程；拒绝非法路径与 Desk Pet 自身 |
| `status_popover_toggle` | — | `()` | 切换菜单栏芯片下方的状态浮层（`statuspop` 窗口，336 × 480） |
| `status_popover_close` | — | `()` | 前端失焦 / Esc 关闭浮层；记录时间戳防芯片点击误重开 |

`sections` 为 `{ cpu, mem, net }`，与悬浮条共用同一组开关。

### 3.15 实时通道（`channel_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `channel_start` | `token`、`user?` | `String` | 建立连接，返回稳定 `device_id`；空 token 为匿名 |
| `channel_stop` | — | `()` | 关闭连接 |
| `channel_report_user` | `user?` | `()` | 登录态补报；空 `user_id` 为显式解绑 |
| `channel_task_ack` | `task_id`、`attempt`、`success`、`message` | `()` | 任务接收确认 / 拒绝 |
| `channel_task_progress` | `task_id`、`status`、`result` | `()` | `3` 执行中 / `4` 成功 / `5` 失败 |

`channel_start` 首次生成并持久化 `device_id`；`save_settings` 不会覆盖它。

### 3.16 MCP（`mcp_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `mcp_connect` | `server_id` | `Vec<McpToolDto>` | 按 `settings.json` 配置连接并缓存工具 |
| `mcp_disconnect` | `server_id` | `()` | 取消令牌并关闭 |
| `mcp_server_tools` | `server_id` | `Vec<McpToolDto>` | 已连接直接返回；启用但未连接时懒连接 |
| `mcp_call_tool` | `server_id`、`tool`、`arguments` | `Value` | `arguments` 为 JSON 对象字符串 |
| `mcp_server_status` | — | `Vec<String>` | 已连接服务器 id |

### 3.17 文本对比与窗口（`diff_cmds.rs`、`textdiff_cmds.rs`、`http_cmds.rs`、`updater_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `text_diff` | `left`、`right`、`language?` | `TextDiffResultDto` | 行级 + 词级 diff + tree-sitter 高亮；单侧上限 2 MB |
| `textdiff_open` | — | `bool` | 打开 / 聚焦 `textdiff` |
| `http_open` | — | `bool` | 打开 / 聚焦 `http` |
| `updater_open` | — | `bool` | 打开 / 聚焦 `updater` 更新小窗 |

`language` 为 `null`、`"plain"` 或未知值时按纯文本处理。

### 3.18 快捷搜索与全局快捷键（`quicksearch_cmds.rs`、`shortcut_cmds.rs`）

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `quicksearch_toggle` | — | `()` | 呼出 / 隐藏 `quicksearch` 窗口（设置页测试按钮入口；全局快捷键走 `toggle_quicksearch` 内部函数，不经命令） |
| `set_shortcuts` | `panel?`、`search?` | `Result<(), String>` | 热更新全局快捷键；`None` 用默认值，空串表示禁用；任一注册失败自动回滚已注册项 |

快捷键常量（`shortcut_cmds.rs`）：面板默认 `CmdOrCtrl+Shift+P`；快捷搜索默认 macOS `Alt+Space`
（Windows 的 Alt+Space 撞系统窗口菜单，用 `Alt+Z`）。当前生效组合保存在进程内静态槽，
持久化由前端 `settings.json`（`shortcut_panel` / `shortcut_search`）负责，启动时
`apply_shortcuts` 按设置注册（失败只记日志，不阻断启动）。

`quicksearch` 窗口 640 × 460、无边框透明、置顶、不进任务栏；首次创建后**常驻隐藏复用**，
呼出时定位到光标所在显示器顶部约 18% 处居中，macOS 先 `activate_app` 再 `show` + `set_focus`
（否则后台应用抢不到键盘焦点），随后定向发 `quicksearch://shown`。

### 3.19 接口请求存储（`http_store_cmds.rs`）

`http` 窗口的收藏 / 历史 / 环境 / Cookie / SSE 持久化与流式命令（请求发送本体在 §3.8 的 `http_request`）。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `list_http_saved` | — | `Vec<HttpSaved>` | 全部接口收藏，默认分组在前、组内按 `sort` 升序 |
| `upsert_http_saved` | `item` | `()` | 新增 / 更新收藏；`id` 为空时生成 `s-<uuid>` |
| `delete_http_saved` | `id` | `usize` | 删除单条收藏 |
| `rename_http_group` | `old`、`new` | `usize` | 分组重命名 |
| `delete_http_group` | `group` | `usize` | 删除整组收藏 |
| `list_http_history` | — | `Vec<HttpHistory>` | 最近请求历史 |
| `clear_http_history` | — | `()` | 清空历史 |
| `list_http_envs` | — | `Vec<HttpEnv>` | 环境变量集列表 |
| `upsert_http_env` | `item` | `()` | 新增 / 更新环境 |
| `delete_http_env` | `id` | `usize` | 删除环境 |
| `set_active_http_env` | `id?` | `()` | 启用指定环境；`null` 取消启用 |
| `list_http_responses` | `spec_key` | `Vec<HttpRespRecord>` | 按请求签名查历史响应体 |
| `clear_http_responses` | `spec_key?` | `usize` | 清响应缓存；`null` 清全部 |
| `http_cookie_list` | — | `Vec<CookieEntry>` | 共享 Cookie jar 全部 Cookie |
| `http_cookie_clear` | — | `()` | 清空共享 Cookie jar |
| `http_sse_start` | `spec` | `String` | 启动 SSE 流式请求，返回 `streamId`；事件走 `http-sse` / `http-sse-done` |
| `http_sse_stop` | `id` | `()` | 中止 SSE 任务 |

启用环境的变量在发送时注入请求（`active_env_vars`），等价于环境变量模板展开。

### 3.20 卸载提示（`uninstall_cmds.rs`）

后台线程每 3 秒轮询 `~/.Trash`（启动时已存在的 `.app` 为基线，不提示）；发现新移入的 `.app`
弹出 `uninstall` 提示窗（348 × 430，右上角、不抢焦点）列出关联残留，确认后逐项移入废纸篓。
应用被移出废纸篓（恢复 / 清倒）时自动关闭提示。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `uninstall_rescan` | `bundle_path` | `AppTraces` | 重新扫描一个 `.app` 包的关联残留 |
| `uninstall_current` | — | `Option<UninstallPayload>` | 当前提示内容；前端挂载后补偿拉取（提示窗创建早于监听注册，事件可能丢） |
| `uninstall_clean` | `bundle_path`、`paths` | `UninstallCleanOutcome` | 清除选中的残留路径（护栏在 `deskpet-disk`：只接受最新扫描结果内的路径）；完成发 `uninstall://cleaned` 到 `main` |
| `uninstall_close` | — | `()` | 关闭提示窗并清空进行中状态 |

`UninstallCleanOutcome` 为 `{ removed, freed }`。

### 3.21 语义搜索（`embed_cmds.rs`）

快捷搜索的标题向量检索。嵌入来源由 `settings.json` 的 `embed.source` 决定（`off` / `api` / `local`），
向量持久化在 `title_vector` 表（按模型标签隔离），检索走内存缓存余弦。核心逻辑在
`crates/deskpet-embed`（分词 / candle 推理 / API 调用 / 下载 / 对账管线）。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `embed_get_config` | — | `EmbedConfig` | 读取嵌入配置（未配置返回全默认） |
| `embed_set_config` | `config` | `Result<(), String>` | 校验（`api` 必填地址与模型名）→ 持久化 → 切换缓存标签并从库重建 → 自动增量向量化 |
| `embed_status` | — | `EmbedStatusDto` | 来源、模型标签、缓存条数 / 维度、本地模型是否就绪及目录、下载 / 向量化进行中 |
| `embed_local_download_start` | — | `Result<{ started: bool }, String>` | 后台下载 bge-small-zh-v1.5；已在下载中返回 `started=false`，线程启动即广播首帧 0 进度事件；完成重置模型句柄并自动向量化 |
| `embed_local_download_cancel` | — | `()` | 取消下载（已完整文件保留，下次续传） |
| `embed_backfill_start` | — | `Result<(), String>` | 手动触发一轮全量对账（设置页「立即向量化」） |
| `embed_backfill_cancel` | — | `()` | 取消向量化（已完成批次保留） |
| `embed_search` | `query`、`top_k?` | `Result<Vec<SemanticHit>, String>` | 嵌入查询词 → 缓存余弦 top-k（阈值 0.40，默认 top-6）；阻塞嵌入走 `spawn_blocking` |

对账（reconcile）流程：清旧标签 / 孤儿向量 → 找缺失或改名（blake3 标题哈希）条目 →
分批嵌入写库并同步缓存。触发点：`embed_set_config`、下载完成、文档 / 图库目录扫描完成
（`auto_reconcile_if_enabled`，未启用时空操作；进行中记 retry 标志结束后补跑）。
启动时 `startup_prewarm` 只加载本地模型句柄与既有缓存，**不发起嵌入请求**。

### 3.22 历史性能（`history_cmds.rs`）

工具箱「系统监控 → 历史」页的回溯查询。采样由后台线程写入 SQLite（见 [7. 后台任务](#7-后台任务)），
存储层在 `crates/deskpet-store/src/metrics.rs`（桶降采样、±60s 快照对齐）。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `history_query` | `range`（`1h` / `6h` / `24h` / `7d` / `30d`） | `HistoryQueryResult` | 窗口 `[now-range, now]` 内采样点；超 300 点自动桶聚合降采样（avg/max），含覆盖时长与点数 |
| `history_apps_at` | `ts_ms` | `Vec<AppMemory>` | `ts_ms ±60s` 内最近一条采样的 Top 应用内存快照（点击图表时刻查「当时谁在忙」） |

### 3.23 系统能力工具（`net_tools_cmds.rs`）

文件占用与端口工具的后端，核心封装在 `crates/deskpet-os/src/lsof.rs`（lsof 解析 + 进程结束护栏）
与 `crates/deskpet-os/src/portscan.rs`（IP 范围 / 端口列表解析 + TCP connect 扫描 + 解析上限护栏）。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `file_lock_holders` | `path` | `Vec<FileHolder>` | `lsof -n -F pcn` 查占用进程（pid / 进程名 / 命令）；无占用返回空数组 |
| `port_connections` | `port` | `Vec<PortConnection>` | `lsof -nP -iTCP:<port> -F pcnPTn` 查监听与连接（本/远程地址、连接状态、进程）；无则空 |
| `process_terminate` | `pid` | `()` | SIGTERM 温和结束进程；拒绝 `pid ≤ 1` 与 Desk Pet 自身，非法 pid 报错 |
| `app_cpu_top` | `limit?` | `Vec<AppCpu>` | 按应用聚合的 CPU 占用 Top（默认 10，双 refresh 保证非零），监控页「实时」用 |
| `port_scan_parse` | `ipRange`、`portsStr` | `Vec<PortScanTarget>` | 校验并展开扫描目标（IP × 端口）；上限 IP 4096 / 端口 1024 / 目标总数 8192 |
| `port_scan_single` | `ip`、`port`、`timeoutMs` | `PortScanItem` | 单目标 TCP connect 扫描（超时下限 50ms）；前端并发 32 调度以支持进度与停止 |
| `port_scan_local_ip` | — | `String` | 本机出口 IPv4（UDP connect 默认路由探测），扫描页默认网段预填 |

### 3.24 内置 MCP 服务端（`mcp_server_cmds.rs`）

设置页「AI 接入」区块：把 Desk Pet 的只读系统能力以 stdio MCP 服务端暴露给 AI 客户端
（Claude Desktop / Cursor 等）。协议实现在 `src-tauri/src/mcp_server.rs`（手写 JSON-RPC 2.0 over
stdio，未引入 MCP SDK），独立二进制 `desk-pet-mcp`（`src-tauri/src/bin/mcp_server.rs`，
`Cargo.toml [[bin]]`）。与 [3.16](#316-mcpmcp_cmdsrs) 的 MCP **客户端**（`mcp_cmds.rs`）互为两端。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `mcp_builtin_status` | — | `McpBuiltinStatus` | 是否启用 + 二进制绝对路径；找不到二进制时 `binary_found = false` |
| `mcp_builtin_set_enabled` | `enabled` | `()` | 校验后写 `settings.json` 的 `mcp_server_enabled` |

`desk-pet-mcp` 暴露 4 个只读工具：`monitor_sample`（系统快照）、`app_memory_top`（内存 Top）、
`app_cpu_top`（CPU Top）、`disk_usage`（磁盘卷空间）。行为约定：

- 关闭态：启动即输出中文提示并以 `exit 0` 退出（AI 客户端侧表现为空应答而非崩溃）；
- `initialize` 握手返回 `serverInfo` 与 `capabilities.tools`；`tools/list` 返回清单；`tools/call`
  返回 `text` content；
- 错误码：未知方法 `-32601`、JSON 解析失败 `-32700`、工具执行失败 `-32603`；
- 协议核心 `handle_line` 为纯函数，单测覆盖握手 / 清单 / 调用 / 错误路径。

### 3.25 多媒体处理（`media_cmds.rs`、`media_stt_cmds.rs`、`media_tts_cmds.rs`、`media_tts_edge_cmds.rs`）

独立窗口 `media`（`index.html?view=media`，900 × 640、最小 760 × 540，无边框透明圆角；工具箱 `ui.openToolboxTool` 与命令面板均经 `media_open` 唤起）。两条能力线：视频音轨提取（ffmpeg），以及语音处理（whisper.cpp 本地转写 + 系统 `say` / 微软 Edge TTS 合成）。

**窗口与 ffmpeg（`media_cmds.rs`）**

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `media_open` | — | `Result<bool, String>` | 打开 / 聚焦 `media` 窗口，返回是否新建 |
| `ffmpeg_detect` | — | `Result<FfmpegStatus, String>` | 检测 `ffmpeg` / `ffprobe`（显式 `/opt/homebrew/bin`、`/usr/local/bin` 候选优先于 PATH）；返回 `installed`、`path?`、`version?`（首行版本） |
| `ffmpeg_install` | — | `Result<(), String>` | macOS 经 Homebrew 后台安装 `ffmpeg`（`HOMEBREW_NO_AUTO_UPDATE=1`），与 whisper 共用安装槽；日志与结果走 `media://install-log` / `media://install-done` |
| `media_probe_audio` | `input` | `Result<AudioProbe, String>` | `ffprobe` 读第一条音轨：`codec`、`durationUs`（微秒，未知 0）、`bitrate`（bps） |
| `media_extract_audio` | `input`、`mode`、`output`、`total_us` | `Result<(), String>` | 后台 ffmpeg 提取音轨；`mode`：`copy` 直接抽取（仅 AAC → `.m4a` / MP3 → `.mp3`）/ `mp3` VBR ~190k / `wav` 无损 PCM；进度走 `media://extract-progress`，结束走 `media://extract-done` |
| `media_extract_cancel` | — | `()` | 置取消标志并 kill 当前 ffmpeg，清理半成品 |
| `media_reveal` | `path` | `Result<(), String>` | 在 Finder / 资源管理器中定位文件 |

提取相关常量与行为：进度节流、`total_us = 0` 时仅报已处理时长；同一时间仅允许一个提取任务；取消后结束事件带失败原因。

**语音转文字（`media_stt_cmds.rs`）**

依赖 `whisper-cli`（brew 包 `whisper-cpp`）和 ggml 模型；模型目录 `<app_data_dir>/models/whisper/`。
模型档位 `STT_MODELS`：`base`（147 MB）、`small`（488 MB）、`turbo`（574 MB，large-v3-turbo Q5，推荐）、`medium`（1.5 GB）。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `whisper_detect` | — | `Result<Option<String>, String>` | 检测 `whisper-cli`，返回绝对路径或 `null`（async 避开主线程） |
| `whisper_install` | — | `Result<(), String>` | 经 Homebrew 后台安装 `whisper-cpp`，事件同 `ffmpeg_install` |
| `media_stt_model_specs` | — | `Vec<SttModelSpec>` | 内置档位 `name` / `file` / `sizeHint` |
| `media_stt_models` | — | `Result<Vec<SttLocalModel>, String>` | 列出已下载 `ggml-*.bin`：`name`（档位名，非内置回退文件名）、`size`、`path` |
| `media_stt_model_download` | `model`、`mirror` | `Result<(), String>` | 后台下载 ggml 模型到 `.part` 后原子 rename；`mirror=true` 走 `hf-mirror.com`；进度 / 结束走 `media://stt-model-download`；降 utility QoS |
| `media_stt_model_delete` | `model` | `Result<(), String>` | 删除对应模型及残留 `.part` |
| `media_stt_model_cancel` | — | `()` | 置模型下载取消标志（删除 `.part`） |
| `media_transcribe` | `input`、`lang`、`model`、`prompt?` | `Result<(), String>` | ffmpeg 先转 16 kHz 单声道 WAV → whisper-cli 推理（固定 beam search `-bs 5`）；`lang` 为 `auto` / `zh` / `en`；`zh` 未给 prompt 时注入简体引导；进度走 `media://transcribe-progress` / `media://transcribe-partial`，结果走 `media://transcribe-done` |
| `media_transcribe_cancel` | — | `()` | 置取消标志并 kill 当前转写子进程 |

**文字转语音（`media_tts_cmds.rs`、`media_tts_edge_cmds.rs`）**

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `media_tts_voices` | — | `Result<Vec<TtsVoice>, String>` | 解析 `say -v '?'` 枚举系统声音（`name`、`locale`）；仅 macOS，async 避免主线程卡顿 |
| `media_tts_speak` | `text`、`voice` | `Result<(), String>` | 试听：`say` 合成临时 AIFF → `afplay` 播放；结束走 `media://tts-speak-done`（用户停止不算错误）；仅 macOS |
| `media_tts_speak_stop` | — | `()` | 停止试听并 kill 当前播放进程 |
| `media_tts_save` | `text`、`voice`、`output` | `Result<(), String>` | 后台合成保存到指定路径（`.m4a` 经 ffmpeg 转 AAC 64k，`.aiff` 直出）；结束走 `media://tts-done`；仅 macOS |
| `media_tts_edge_voices` | — | `Vec<EdgeVoice>` | 预置微软 Edge 神经声音（含中文普通话 / 粤语 / 台湾、英文共 11 个）：`name`、`label`、`locale`、`gender` |
| `media_tts_edge_speak` | `text`、`voice`、`speed?` | `Result<(), String>` | 联网 Edge TTS 试听；`speed` 默认 1.0，夹取 0.5–2.0；合成 / 播放均可停；结束走 `media://tts-edge-speak-done` |
| `media_tts_edge_speak_stop` | — | `()` | 停止 Edge 试听并 kill 播放进程 |
| `media_tts_edge_save` | `text`、`voice`、`speed?`、`output` | `Result<(), String>` | 后台合成保存（mp3 直出，`.m4a` / `.wav` 经 ffmpeg 转码）；结束走 `media://tts-done`；需联网 |

系统 TTS 命令在非 macOS 返回「当前平台不支持系统语音合成」错误；Edge TTS 依赖网络访问微软语音服务。

## 4. 事件

Tauri 事件清单。定向事件用 `emit_to("<label>")`，其余为广播；个别事件由前端发出（见「触发」列）。

| 事件 | 目标 | 载荷 | 触发 |
| --- | --- | --- | --- |
| `clipboard://changed` | 全部 | `()` | 剪贴板新增 / 删除 / 合并后 |
| `docs://scan-progress` | `docs` | `{ dirId, scanned, added, updated, removed, done }` | 文档扫描每 20 条 + 结束 |
| `images://scan-progress` | `images` | `{ dirId, scanned, added, updated, removed, thumbsDone, thumbsTotal, done }` | 索引每 20 条、缩略图每 4 张 |
| `images://thumb-ready` | `images` | `{ id }` | 单张缩略图生成完成 |
| `images://dedup-progress` | `images` | `{ total, done, doneFlag }` | 去重每 10 个 + 结束 |
| `images://set-view` | `images` | `string`（如 `compress`） | 窗口已开时切换内部视图 |
| `media://install-log` | 全部 | `{ line }` | ffmpeg / whisper.cpp 经 Homebrew 安装的逐行输出 |
| `media://install-done` | 全部 | `{ package, installed, failed }` | 安装结束；成功时 `installed` 为版本描述或可执行路径 |
| `media://extract-progress` | 全部 | `{ progress, outUs, totalUs }` | 视频音轨提取进度（`progress` 0–1） |
| `media://extract-done` | 全部 | `{ ok, path?, error? }` | 音轨提取结束 / 取消 / 失败 |
| `media://stt-model-download` | 全部 | `{ model, downloaded, total, finished, error? }` | ggml 模型下载进度（每 512 KB / 首帧）与结束帧 |
| `media://transcribe-progress` | 全部 | `{ phase, progress }` | 转写进度；`phase` 为 `prepare`（ffmpeg 转 WAV）/ `transcribe`（whisper 推理） |
| `media://transcribe-partial` | 全部 | `{ line }` | whisper 实时增量文本行 |
| `media://transcribe-done` | 全部 | `{ ok, text, error }` | 转写结束（成功带回全文） |
| `media://tts-done` | 全部 | `{ ok, path?, error? }` | 系统 / Edge TTS 保存文件结束 |
| `media://tts-speak-done` | 全部 | `{ error? }` | 系统 TTS 试听结束；用户主动停止时 `error` 为 `null` |
| `media://tts-edge-speak-done` | 全部 | `{ error? }` | Edge TTS 试听结束 |
| `monitorbar://state` | 全部 | `boolean` | 悬浮条开关（托盘 / 工具页 / 悬浮条关闭共用） |
| `monitorbar://click-through` | `monitorbar` | `boolean` | 主窗口同步鼠标穿透 |
| `monitorbar://sections` | `monitorbar` | `{ cpu, mem, net }` | 分区开关变更 |
| `monitorbar://refresh` | `monitorbar` | `number`（毫秒） | 刷新间隔变更 |
| `channel://hello-ack` | 全部 | `{ success, message, server_time, pending_tasks }` | 通道握手 |
| `channel://task-assign` | 全部 | `{ task_id, task_type, attempt, payload }` | 服务端下发任务 |
| `channel://task-cancel` | 全部 | `{ task_id }` | 任务取消 |
| `channel://push` | 全部 | `{ message_id, message_type, payload, server_time }` | `notify` 窗口创建失败时的回退提示 |
| `channel://push-notice` | `notify` | `{ title, message, time }` | 服务端推送通知 |
| `pomodoro://session-done` | `notify` | `{ title, message, time? }` | 番茄钟阶段完成 |
| `quicksearch://shown` | `quicksearch` | `()` | 搜索窗每次呼出，前端清空输入并聚焦 |
| `statuspop://shown` | `statuspop` | `()` | 状态浮层每次重新显示，前端刷新数据与外观（隐藏期间可能已变化） |
| `app://open-view` | `main` | `{ view?, tool?, tab? }` | `main_open` 唤起主窗口后的深链跳转 |
| `http-sse` | 全部 | `{ streamId, event }` | SSE 流式请求的每个事件 |
| `http-sse-done` | 全部 | `{ streamId, stats }` | SSE 流式请求结束 / 出错 |
| `uninstall://app` | `uninstall` | `UninstallPayload` | 废纸篓发现新移入的 `.app` |
| `uninstall://dismissed` | `uninstall` | `()` | 应用被移出废纸篓（恢复 / 清倒） |
| `uninstall://cleaned` | `main` | `{ removed, freed }` | 卸载残留清理完成 |
| `embed://download-progress` | 全部 | `{ downloaded, total, file, finished, error? }` | 模型下载按块 + 结束帧（`finished` 且 `error` 为空即成功） |
| `embed://backfill-progress` | 全部 | `{ done, total, finished, error? }` | 标题向量化每批 + 结束帧 |
| `embed://config-changed` | 全部 | `()` | 嵌入配置保存生效 |
| `theme://changed` | 全部 | `{ theme, accent_color }` | **前端发出**：主窗口改主题 / 主题色后广播，常驻窗口（快捷搜索等）实时跟随 |
| `i18n://locale-changed` | Rust | `string` | 语言切换，重建托盘 |
| `app://name-changed` | Rust | `string` | 应用名变更，重建托盘提示 |

### 4.1 磁盘扫描 SSE

磁盘清理 / 分析**不走 Tauri 事件**。`disk_cleanup_scan` / `disk_cleanup_delete` /
`disk_analyze_scan` / `disk_analyze_delete` 返回：

```json
{ "jobId": "...", "url": "http://127.0.0.1:<随机端口>/cleanup/events/<job>" }
```

通用磁盘分析使用独立端点 `/analysis/events/<job>`（事件契约见 3.11）。

前端用 `EventSource` 订阅，每帧 `data` 是 JSON，按 `type` 区分：

| `type` | 关键字段 |
| --- | --- |
| `started` | `mode`、`root` |
| `progress` | `dirs`、`files`、`bytes`、`errors`、`current` |
| `found` | `items[]`（候选：`path`、`kind`、`bytes`、`files`、`modified`、`category`、`reclaim`、`risk`、`defaultSelected`） |
| `preview` | `entries[]`、`elapsedMs` |
| `scanDone` | `count`、`bytes`、`files`、`errors`、`truncated`、`complete`、`durationMs` |
| `deleting` | `path`、`bytes`、`mode` |
| `deleted` | `path`、`ok`、`bytes`、`error` |
| `deleteDone` | `removed`、`failed`、`bytes`、`freedBytes`、`freeBefore`、`freeAfter`、`failures[]` |
| `cancelled` | `mode` |
| `failed` | `mode`、`error` |

本地服务只监听 `127.0.0.1`，随机端口；`Origin` 必须是 Tauri / localhost，否则返回 403。SSE 每 10 秒
发 keep-alive；同一个 job 支持断线重连。

## 5. SQLite

数据库文件：`<app_data_dir>/deskpet.db`，WAL 模式，`rusqlite` bundled。DDL 与补列逻辑集中在
`crates/deskpet-store/src/store.rs`。

| 表 | 用途 | 关键列 / 约束 |
| --- | --- | --- |
| `notes` | 旧版独立便签（兼容保留） | `id`、`content`、`color`、`updated_at` |
| `clipboard` | 剪贴板历史 | `id` PK、`text`、`kind`（`text` / `image`）、`copy_count`、`sig`、`updated_at` |
| `launcher` | 启动项 | `id` PK、`name`、`icon`、`item_type`、`value`、`color`、`sort_order`、`pinned`、`launch_count`、`last_launched_at` |
| `chat_message` | AI 对话 | 自增 `id`、`role`、`content`、`tool_calls`、`tool_call_id`、`created_at` |
| `favorite` | 收藏 / 便签 | `url` PK、`name`、`description`、`fav_type`、`payload`、`languages`、`stars`、`forks`、`tags`、`category`、`category_name`、`create_time`、`update_time` |
| `password_entry` | 密码保险箱条目 | `id` PK（`p-<uuid>`）、`kind`（website/server/database/payment/note/wifi，存量行默认 website）、`title`、`category`、`username`、`password_enc`（AES-256-GCM）、`url`、`notes`、`extra`（类型专属明文字段 JSON）、`secret_fields_enc`（卡号/CVV 等额外敏感字段 AES-256-GCM 密文）、`favorite`、`create_time`、`update_time`；索引 `idx_password_entry_cat(category)` |
| `schedule_entry` | 日程 | `id` PK（`sch-<uuid>`）、`title`、`note`、`tags`（名称数组 JSON）、`start_at`/`end_at`（Unix 毫秒）、`all_day`、`remind_before_min`、`reminded_at`、`status`（`todo/done/cancelled`）、`created_at`、`updated_at`；索引 `idx_schedule_entry_start`、`idx_schedule_entry_status` |
| `schedule_subtask` | 日程子任务 | `id` PK（`sst-<uuid>`）、`schedule_id`、`name`、`done`、`sort_order`、`created_at`；索引 `idx_schedule_subtask_schedule` |
| `image_dir` | 图库目录 | 自增 `id`、`path` UNIQUE、`full_disk`、`added_at`、`last_scan_at` |
| `image_item` | 图库条目 | 自增 `id`、`dir_id`、`path` UNIQUE、`name`、`ext`、`size`、`mtime`、`width`、`height`、`taken_at`、`camera`、`is_fav`、`doc`、`thumb`、`hash` |
| `image_tag` | 图库标签 | 自增 `id`、`name` UNIQUE、`color` |
| `image_item_tag` | 条目-标签关系 | 复合主键 `(item_id, tag_id)` |
| `doc_dir` | 文档目录 | 自增 `id`、`path` UNIQUE、`added_at`、`last_scan_at` |
| `doc_item` | 文档条目 | 自增 `id`、`dir_id`、`path` UNIQUE、`name`、`ext`、`size`、`mtime`、`added_at` |
| `title_vector` | 语义搜索标题向量 | 复合主键 `(kind, item_id)`、`dims`、`vec`（小端 f32 BLOB）、`embed_model`（来源标签隔离）、`title_hash`（blake3 改名检测） |
| `http_saved` | 接口请求收藏 | `id` PK、`group_name`、`name`、`spec`、`sort`、`pinned`、`create_time`、`update_time`；索引 `(group_name, sort)` |
| `http_history` | 请求历史 | `id` PK、`method`、`url`、`spec`、`status`、`duration_ms`、`create_time`；索引 `create_time` |
| `http_env` | 接口环境变量集 | `id` PK、`name`、`vars`（JSON 数组）、`is_active`、`sort` |
| `http_response` | 历史响应体 | `id` PK、`spec_key`、`method`、`url`、`status`、`duration_ms`、`content_type`、`body`、`create_time`；索引 `(spec_key, create_time)` |
| `metric_sample` | 历史性能采样 | `ts_ms` PK（毫秒时间戳）、`cpu`、`mem_used` / `mem_total`、`net_up` / `net_down`、`cpu_temp`、`fan_rpm`、`top_apps`（Top 应用内存 JSON 快照，解析失败按空处理） |

索引：`image_item(taken_at DESC, id DESC)`、`image_item(dir_id)`、`image_item(hash)`、
`doc_item(dir_id)`、`doc_item(name)`、
`idx_title_vector_model(embed_model)`。

### 5.1 迁移

启动时 `Store::open` 依次：

1. 建表（`CREATE TABLE IF NOT EXISTS`）。
2. 幂等补列（`ALTER TABLE ... ADD COLUMN`，忽略「已存在」错误）：
   `clipboard.kind/copy_count/sig`、`chat_message.tool_calls/tool_call_id`、
   `launcher.pinned/launch_count/last_launched_at`、`http_saved.pinned`。
3. 旧 JSON 迁移：`notes.json`（并入收藏）、`clipboard.json`、`launcher.json`，原文件重命名为 `.json.bak`。
4. 清理历史文档索引与孤儿图库条目。
5. 旧版聊天历史从 `settings.json` 迁入 `chat_message`。

所有迁移必须幂等，重复启动不能丢数据或报错。

## 6. settings.json

位置：`<app_data_dir>/settings.json`。读取失败返回默认值；保存为 pretty JSON。字段全部可选，
前端 `config` store 负责归一化与夹取范围。

| 字段 | 类型 | 默认 / 取值 | 说明 |
| --- | --- | --- | --- |
| `pet_x` / `pet_y` | `number?` | `null` | 精灵位置（物理像素） |
| `always_on_top` | `bool` | `true` | 窗口置顶 |
| `locale` | `string?` | 系统语言 | `zh-CN` / `en` |
| `theme` | `string?` | `auto` | `light` / `dark` / `auto` |
| `sprite_size` | `number?` | `48` | 32–96，前端夹取 |
| `ui_scale` | `number?` | `100` | 面板界面缩放百分比，80–150，前端夹取；主窗口内容层 CSS zoom，独立窗口不跟随 |
| `accent_color` | `string?` | 内置蓝 | `#rrggbb` |
| `auth_token` | `string?` | `null` | 云同步 token，裸 `Authorization` 头 |
| `auth_user` | `string?` | `null` | 登录手机号 |
| `device_id` | `string?` | 首次连接生成 | gRPC 通道稳定设备指纹 |
| `pet_avatar` | `string?` | `null` | 自定义头像绝对路径 |
| `app_name` | `string?` | `Desk Pet` | 面板与托盘显示名 |
| `show_dock` | `bool?` | `true` | 仅 macOS |
| `ai_models` | `AiModel[]` | `[]` | `id`、`name`、`base_url`、`api_key`、`model` |
| `ai_active` | `string?` | `null` | 当前模型 id |
| `ai_messages` | `ChatMessage[]` | `[]` | 旧版聊天历史，启动迁移后清空 |
| `favorite_sync` | `bool?` | `false` | 收藏云同步开关 |
| `favorite_last_sync` | `string?` | `null` | 服务端 `serverNow` 游标 |
| `clipboard_sync` | `bool?` | `false` | 剪贴板云同步开关 |
| `clipboard_last_sync` | `string?` | `null` | 服务端 `serverNow` 游标 |
| `pomo_focus_min` | `number?` | `25` | 1–120 |
| `pomo_short_min` | `number?` | `5` | 1–120 |
| `pomo_long_min` | `number?` | `15` | 1–120 |
| `pet_clock` | `bool?` | `true` | 收起时显示时钟 |
| `shortcut_panel` | `string?` | `CmdOrCtrl+Shift+P` | 面板显隐全局快捷键；空串为禁用，空值用默认 |
| `shortcut_search` | `string?` | macOS `Alt+Space` / Windows `Alt+Z` | 快捷搜索呼出键；空串为禁用，空值用默认 |
| `mcp_servers` | `McpServerConfig[]` | `[]` | `id`、`name`、`transport`、`command`、`args`、`env`、`url`、`enabled` |
| `monitor_bar_open` | `bool?` | `false` | 悬浮条是否显示 |
| `monitor_bar_click_through` | `bool?` | `false` | 鼠标穿透 |
| `monitor_bar_cpu` / `monitor_bar_mem` / `monitor_bar_net` | `bool?` | `true` | 分区开关 |
| `monitor_menubar_open` | `bool?` | `false` | macOS 菜单栏监控芯片开关（芯片点击切换状态浮层） |
| `monitor_menubar_show_icon` | `bool?` | `true` | 菜单栏监控期间保留托盘图标 |
| `monitor_refresh_ms` | `number?` | 前端归一 | 1000 / 2000 / 5000 |
| `embed` | `EmbedConfig?` | `off` | 语义搜索：`source`（`off` / `api` / `local`）、`api_base_url`、`api_key`、`api_model`、`download_base`（下载镜像前缀） |
| `mcp_server_enabled` | `bool?` | `false` | 内置 MCP 服务端开关（设置页「AI 接入」，`desk-pet-mcp` 二进制） |

`McpServerConfig.transport` 为 `stdio` 或 `http`；stdio 使用 `command` + `args` + `env`，http 使用 `url`。

## 7. 后台任务

| 任务 | 启动位置 | 周期 / 触发 | 产物 |
| --- | --- | --- | --- |
| 剪贴板轮询 | `lib.rs` setup → `clipboard_cmds::start_poll` | 每 1 秒 | 更新内存 + SQLite，`clipboard://changed` |
| 废纸篓轮询 | `lib.rs` setup → `uninstall_cmds::start_trash_watcher` | 每 3 秒 | 新移入 `.app` 弹卸载提示窗 |
| MCP 自动连接 | `lib.rs` setup → `mcp::connect_enabled_at_startup` | 启动一次 | 连接 `enabled` 的服务器，失败只记日志 |
| 语义搜索预热 | `lib.rs` setup → `embed_cmds::startup_prewarm` | 启动一次 | 加载本地模型句柄 + 重建向量缓存（不联网嵌入） |
| 历史性能采样 | `lib.rs` setup → `history::start_sampler` | 每 30 秒 | 写 `metric_sample`（系统快照 + Top 5 应用内存）；顺带删除 30 天前超期数据，失败只记日志循环不退出 |
| 标题向量化 | `embed_set_config` / 下载完成 / 文档 / 图库扫描完成 | 触发式 | 分批嵌入写 `title_vector`，`embed://backfill-progress` 进度 |
| gRPC 通道 | 前端 `channel_start` | 长连接 + 心跳 / 重连 | Hello、任务、推送 |
| 图库扫描 / 去重 | `images_scan_start` / `images_dedup_start` | 手动 / 打开窗口 | 索引入库、缩略图、事件进度 |
| 文档扫描 | `docs_scan_start` | 手动 | 索引入库、事件进度 |
| 磁盘扫描 / 删除 | `disk_*_scan` / `disk_*_delete` | 手动 | 本地 SSE 进度 |
| 通用磁盘分析 | `disk_analysis_start` | 手动 | 本地 SSE `/analysis/events/<job>` |
| 多媒体环境安装 / 模型下载 / 音轨提取 / 转写 / 合成 | `media_*`、`ffmpeg_install`、`whisper_*` | 手动 | 后台线程（重 IO 降 utility QoS），事件走 `media://*` |
| 托盘重建 | `i18n://locale-changed` / `app://name-changed` | 事件 | 更新菜单文案与工具提示 |

## 8. 外部协议与端点

| 协议 / 服务 | 代码位置 | 说明 |
| --- | --- | --- |
| 账户 API | `src/api/auth.ts` | `https://hub.htui.cc/api/pas/user`，图形码 / 滑块 / 登录注册 |
| 收藏同步 | `src/composables/useStashCloud.ts` | `/api/cms/favorite/{batch,pull,batch_delete}`，裸 token；LWW |
| 剪贴板同步 | `src/composables/useClipboardCloud.ts` | `/api/cms/clipboard/{batch,pull}`，裸 token；仅文本 |
| 实时通道 | `src-tauri/src/channel.rs` | gRPC `/channel.v1.ChannelService/Open`，双向流 |
| MCP | `src-tauri/src/mcp.rs` | `rmcp` 0.8：stdio 子进程 / Streamable HTTP |
| 自动更新 | `tauri.conf.json` + `src/composables/useUpdater.ts` | `tauri-plugin-updater`，minisign 签名校验 |
| 发布上传 | `.github/workflows/hub-upload.yml` | `POST /api/core/release/upload`，multipart |
| 飞书任务 v2 | `crates/deskpet-integrations/src/feishu/` | 中国大陆飞书开放平台 `https://open.feishu.cn/open-apis/task/v2`；支持 tenant token / 外部注入 user token、任务 CRUD 与「我负责的」分页列表（列表必须使用用户身份） |
| 仓库数据刷新 | `useStashCloud.ts` | GitHub / Gitee 公开 API 更新 stars、forks、languages |
| 本地 SSE | `src-tauri/src/tauri_cmds/cleanup_cmds.rs`、`disk_analysis_cmds.rs` | `127.0.0.1:<random>/cleanup/events/<job>` 与 `/analysis/events/<job>` |
| whisper 模型下载 | `src-tauri/src/tauri_cmds/media_stt_cmds.rs` | `huggingface.co` 直链，`mirror=true` 改走 `hf-mirror.com` |
| 微软 Edge TTS | `src-tauri/src/tauri_cmds/media_tts_edge_cmds.rs` | 仅用户点击试听 / 保存时连接 `speech.platform.bing.com` 的 WSS 语音合成端点（免费、无 API key） |

飞书 adapter 的当前 API 面：`FeishuClient::{create_task,get_task,list_tasks,update_task,delete_task}`。自建应用凭据获取的 `tenant_access_token` 只缓存在客户端内存；`user_access_token` 由调用方注入。任务列表接口只支持以用户身份列取「我负责的」任务，因此应用身份会在本地直接拒绝该操作。任务时间使用毫秒时间戳字符串传输；更新请求显式生成 `update_fields`，双层 Option 区分不修改与清空。飞书应用仍需在开放平台启用对应任务权限并发布；该 crate 当前不负责 OAuth、凭据落盘或同步。

**凭据安全：** App Secret 不应写入或随最终用户桌面安装包分发。个人任务访问应优先接用户 OAuth；确需以应用身份调用的操作，建议由自有服务端保管 App Secret 并代理请求。当前 `FeishuAuth::app` 仅是客户端构造能力，不代表桌面端可以安全保密 App Secret。

自有后端尚无确定的 API 契约，未来应按其认证、路径、分页与错误格式独立实现 adapter；不要把 `hub.htui.cc` 现有接口默认为未来服务端协议，也不要在此 crate 内预先硬编码臆测的端点。

安全约定：

- 云同步使用 `Authorization: <token>`（不带 `Bearer`），token 只存本地 `settings.json`。
- `http_request` 绕过 WebView CORS 但保留用户显式发起的语义；不要把它当作后台静默上报通道。
- `img://` 只接受 id，不直接拼路径；缩略图与原图都必须先查 DB。
- 更新器只信任配置中的公钥；私钥只存在于 CI secret 与本地发布环境。

剪贴板云同步的服务端字段、分页与墓碑语义见 [clipboard-sync-api.md](clipboard-sync-api.md)。
