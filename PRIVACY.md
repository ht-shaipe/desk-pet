# Desk Pet 隐私政策 / Privacy Policy

> 本文档描述 Desk Pet 如何处理你的数据。它面向用户而非律师，我们尽量用直白的语言把每一项行为讲清楚。
> This document describes how Desk Pet handles your data. It is written for users, not lawyers, and tries to state every behavior in plain language.

---

## 中文

### 总则

- **Desk Pet 不包含任何遥测、统计上报或第三方分析 SDK**。代码中没有埋点，也不会把你的使用行为发送给开发者。
- 你的数据默认**只存在本机**：业务数据存本地 SQLite（`deskpet.db`），应用设置存 `settings.json`，都在应用数据目录内：
  - macOS：`~/Library/Application Support/com.deskpet.desktop/`
  - Windows：`%APPDATA%\com.deskpet.desktop\`
- 只有你主动开启或配置的功能才会联网（见下文「第三方服务」）。未登录、未开启云同步时，除更新检查与实时通道匿名连接外，应用不访问任何服务器。

### 各功能的数据处理

#### 剪贴板历史

- 剪贴板后台轮询会捕获你复制的**文本和图片**，保存在本地 SQLite；图片以文件形式存于应用数据目录的 `clip_images/`。
- **云同步默认关闭**。开启（需先登录）后：
  - **只同步文本条目，图片仅保留本地**，不上传；
  - 文本内容会上传到 `hub.htui.cc` 并在你登录的账户下存储；
  - 同步在启动、打开剪贴板页、手动操作时触发，并有 5 分钟节流。
- 如果你在剪贴板里复制过密码等敏感内容，它只存在本机数据库里；但一旦开启云同步，之后复制的文本都会上传——请自行斟酌。

#### 收藏（Stash）与云同步

- 收藏（仓库 / 文章 / 视频 / 商品 / 社交 / 图片 / 书签 / 便签）默认只存本地 SQLite。
- **云同步默认关闭**。开启（需先登录）后，收藏条目会批量上传到 `hub.htui.cc`（upsert + 增量拉取，删除会同步墓碑，冲突按 last-write-wins 合并）。
- 「GitHub / Gitee 数据刷新」会以只读方式访问对应平台的公开 API 拉取仓库信息。

#### 密码保险箱（Passwords）

- 条目（类型：网站 / 服务器 / 数据库 / 支付 / 私密笔记 / WiFi；标题 / 分类 / 用户名 / 网址 / 备注 / 类型专属字段如主机、库名、SSID）与加密后的机密保存在**本地 SQLite**，不上传、不与任何云端同步。
- 本地存储为**轻量加密**：密码及卡号、CVV 等敏感字段经 AES-256-GCM 加密，密钥为本地随机生成并存放于同一机器的应用数据目录（`vault.key`）。这能防止随手翻看数据库，**不能**防止本机恶意程序或整机数据被拷贝。重要机密请使用「导出加密备份」功能（导出文件为口令派生密钥的真加密）。
- 复制密码、卡号等机密时不进入剪贴板历史；剪贴板内容默认 20 秒后自动清空。
- 导出 / 导入的备份文件由你设置的口令加密（PBKDF2-HMAC-SHA256 + AES-256-GCM）；口令不存储，丢失即无法解密。

#### 多媒体处理（Media）

- 你选择的视频 / 音频文件只在本机由 ffmpeg / whisper.cpp 读取与处理，生成的音轨、转写文本与 TTS 音频保存在你指定的本地位置，不上传。
- 首次使用若通过 Homebrew 一键安装 ffmpeg / whisper.cpp，会联网访问 Homebrew 源；语音转文字模型从 HuggingFace（可选 `hf-mirror.com` 镜像）下载到应用数据目录 `models/whisper/`。
- 系统 TTS（macOS `say`）完全离线；微软 Edge TTS 仅在你点击试听 / 保存时连接 `speech.platform.bing.com` 合成语音，输入文本会发送到该服务。

#### AI 对话（Chat）

- 模型配置（`base_url`、`api_key`、模型名）由你自行填写，**明文保存在本地 `settings.json`**，不上传给 Desk Pet 的任何服务器。
- 对话时，聊天内容会发送到**你自己配置的模型服务商**（任意 OpenAI 兼容接口），API key 也只发给该服务商。Desk Pet 不经手、不存储你的对话于远端。
- 聊天记录保存在本地（`settings.json` 中的当前会话 + SQLite 历史），**不与任何云端同步**。
- AI 的内置工具（打开应用 / 切换页面等）在本机执行；调用外部 MCP 工具前会弹确认框。

#### MCP 客户端

- 你在 AI 对话中配置的 MCP 服务器（stdio 子进程 / Streamable HTTP）由你自行添加；配置保存在本地 `settings.json`。
- 启用的 MCP 服务器会随应用启动自动连接，其地址、启动命令与传输内容由你的配置决定，Desk Pet 不预置任何 MCP 服务器。
- AI 调用 MCP 工具前会弹确认框，未经确认不会执行。

#### 内置 MCP 服务端（AI 访问）

- Desk Pet 提供一个独立二进制 `desk-pet-mcp`，允许你本机的 AI 客户端（如 Claude Code 等）通过 stdio JSON-RPC **只读查询**系统状态。**默认关闭**，需在设置中手动开启。
- 开启后暴露的数据（全部只读）：
  - `monitor_sample`：CPU / 内存 / 网络 / 磁盘卷 / 温度 / 风扇的实时采样
  - `app_memory_top`：内存占用 Top 应用
  - `app_cpu_top`：CPU 占用 Top 应用
  - `disk_usage`：磁盘卷空间
- **不暴露**：剪贴板内容、收藏、聊天记录、命令行参数、网络地址等敏感信息。
- 该服务只监听本机 stdio，不开放网络端口，也不连接任何服务器。

#### AI 编程用量统计

- 统计 Claude Code / Codex CLI / OpenCode 的 token 用量时，Desk Pet 只**读取这些工具在你本机的日志文件**并做增量解析聚合。
- 结果只写入本地 SQLite；除你主动开启的徽标显示外不做任何传输，**不联网**。

#### 语义搜索（快捷搜索标题向量）

- 嵌入来源默认 `off`（关闭）。
- 选 `api` 时：文档 / 图片标题会发送到**你配置的 OpenAI 兼容 embeddings 接口**。
- 选 `local` 时：使用本机模型生成向量，除首次可能从配置的镜像地址下载模型文件外不联网。

#### 更新检查

- 应用启动时静默检查更新，之后每 6 小时周期检查一次（见下文「第三方服务」的端点）。
- 检查只发送当前版本号对应的 HTTP GET 请求；下载的更新包经 Tauri 更新器公钥验签后才会安装。

### 第三方服务

Desk Pet 自身只访问以下端点：

| 用途 | 地址 | 何时连接 |
| --- | --- | --- |
| 账户注册 / 登录、收藏与剪贴板云同步 | `https://hub.htui.cc` | 你操作登录 / 同步时 |
| gRPC 实时通道（设备注册、心跳、任务下发、推送消息、登录态绑定） | `https://hub.htui.cc` | 应用启动即连接（未登录为匿名设备身份），登录后带 token 重连 |
| 更新清单 | `https://hub.htui.cc/apps/desk-pet/latest.json`、GitHub Releases | 启动与每 6 小时检查 |
| AI 模型 / embeddings | 你自定义的 OpenAI 兼容地址 | 你使用 AI 对话 / 语义搜索（API 模式）时 |
| 收藏仓库数据刷新 | GitHub / Gitee 公开 API | 你手动刷新时 |
| 语音转文字模型下载 | `huggingface.co` / `hf-mirror.com` | 你在多媒体处理中下载模型时 |
| 微软 Edge TTS | `speech.platform.bing.com` | 你在多媒体处理中点击 Edge 声音试听 / 保存时 |
| Homebrew 依赖安装 | Homebrew 源（`brew install ffmpeg` / `whisper-cpp`） | 你在多媒体处理中点击一键安装时 |

关于 gRPC 实时通道的细节：

- 首次启动会在本地生成一个随机 UUID 作为**设备指纹**（`device_id`），保存在 `settings.json`，用于通道握手；它不关联硬件序列号等系统信息。
- 已登录时，通道会携带登录 token 与账户手机号，用于把设备绑定到你的账户。
- 通道心跳间隔 25 秒，会上报应用版本；服务端可下发升级 / 检查更新任务与推送消息。
- 未登录时通道以**匿名设备身份**连接（无 token、无账户信息）。

### 数据删除

- 应用内可删除单条剪贴板 / 收藏 / 聊天记录，或按类型 / 时间批量清理剪贴板。
- 登录 `hub.htui.cc` 后关闭云同步开关可停止后续上传；已上传的云端数据需在对应服务端删除。
- **卸载应用不会删除应用数据目录**。要彻底清除所有本地数据，请手动删除：
  - macOS：`~/Library/Application Support/com.deskpet.desktop/`
  - Windows：`%APPDATA%\com.deskpet.desktop\`

### 联系方式

- 发现隐私问题或有疑问，请在仓库提交 Issue。

---

## English

### General

- **Desk Pet contains no telemetry, analytics, or third-party tracking SDKs.** There is no instrumentation in the code, and your usage behavior is never sent to the developers.
- Your data stays **on your machine by default**: business data lives in a local SQLite database (`deskpet.db`), and app settings in `settings.json`, both inside the app data directory:
  - macOS: `~/Library/Application Support/com.deskpet.desktop/`
  - Windows: `%APPDATA%\com.deskpet.desktop\`
- Only features you explicitly enable or configure touch the network (see "Third-party services" below). When you are not logged in and cloud sync is off, the app contacts no servers apart from update checks and the anonymous channel connection.

### How each feature handles data

#### Clipboard history

- The clipboard poller captures **text and images** you copy and stores them in local SQLite; images are kept as files under `clip_images/` in the app data directory.
- **Cloud sync is off by default.** When enabled (login required):
  - **only text entries are synced; images stay local** and are never uploaded;
  - text content is uploaded to `hub.htui.cc` and stored under your account;
  - sync is triggered on startup, when opening the clipboard page, and by manual actions, throttled to once per 5 minutes.
- If you copy passwords or other sensitive content, they stay in the local database only — but once cloud sync is on, every subsequent text copy is uploaded. Please judge for yourself.

#### Stash (favorites) and cloud sync

- Stash entries (repos / articles / videos / products / social / images / bookmarks / notes) stay in local SQLite by default.
- **Cloud sync is off by default.** When enabled (login required), entries are batch-uploaded to `hub.htui.cc` (upsert + incremental pull; deletions sync as tombstones; conflicts merge last-write-wins).
- "GitHub / Gitee data refresh" reads repository info from those platforms' public APIs.

#### Password vault (Passwords)

- Entries (kinds: website / server / database / payment / secure note / WiFi; title / category / username / URL / notes / kind-specific fields such as host, database name, SSID) and the encrypted secrets are stored in **local SQLite** — never uploaded, never synced to any cloud.
- Local storage is **lightly encrypted**: passwords and sensitive fields such as card numbers and CVV are AES-256-GCM encrypted, using a locally generated random key stored in the app data directory (`vault.key`) on the same machine. This deters casual snooping into the database but does **not** protect against local malware or full-disk data theft. For important secrets use "Export encrypted backup" (the export file is truly encrypted with a key derived from your passphrase).
- Copying a password, card number, or other secret bypasses clipboard history; the clipboard is auto-cleared after 20 seconds by default.
- Exported / imported backup files are encrypted with your passphrase (PBKDF2-HMAC-SHA256 + AES-256-GCM); the passphrase is not stored, and losing it makes the backup unrecoverable.

#### Media processing (Media)

- Video / audio files you pick are read and processed only on your machine by ffmpeg / whisper.cpp; extracted audio, transcripts, and TTS output are saved to the local path you choose and never uploaded.
- If you use one-click Homebrew installation for ffmpeg / whisper.cpp, it contacts Homebrew sources; speech-to-text models are downloaded from HuggingFace (or the optional `hf-mirror.com` mirror) into `models/whisper/` under the app data directory.
- System TTS (macOS `say`) is fully offline; Microsoft Edge TTS contacts `speech.platform.bing.com` only when you click preview / save, sending the input text to that service.

#### AI chat (Chat)

- Model configuration (`base_url`, `api_key`, model name) is entered by you and stored **in plain text in local `settings.json`** — never uploaded to any Desk Pet server.
- When chatting, conversation content is sent to **the model provider you configured** (any OpenAI-compatible API), along with your API key. Desk Pet does not relay or remotely store your conversations.
- Chat history stays local (current session in `settings.json` + history in SQLite) and is **never synced to any cloud**.
- Built-in AI tools (open apps, switch views, etc.) run locally; external MCP tool calls require a confirmation dialog first.

#### MCP client

- MCP servers (stdio subprocesses / Streamable HTTP) are configured by you; the configuration is stored locally in `settings.json`.
- Enabled servers connect automatically at app startup. Their addresses and launch commands come entirely from your configuration — Desk Pet bundles no preset servers.
- AI-triggered MCP tool calls show a confirmation dialog and never run without your approval.

#### Built-in MCP server (AI access)

- Desk Pet ships a standalone binary `desk-pet-mcp` that lets local AI clients query system state **read-only** over stdio JSON-RPC. It is **off by default** and must be enabled in settings.
- When enabled, it exposes (all read-only):
  - `monitor_sample`: live CPU / memory / network / disk volume / temperature / fan sampling
  - `app_memory_top`: top apps by memory
  - `app_cpu_top`: top apps by CPU
  - `disk_usage`: disk volume space
- It does **not** expose clipboard content, favorites, chat history, command-line arguments, network addresses, or other sensitive data.
- The server listens on local stdio only — no network port, no outbound connections.

#### AI coding usage statistics

- Usage statistics parse Claude Code / Codex CLI / OpenCode token usage from **those tools' local log files** on your machine, incrementally.
- Results stay in local SQLite and are **never sent anywhere**.

#### Semantic search (quick-search title embeddings)

- The embedding source defaults to `off`.
- With `api`: document / image titles are sent to **the OpenAI-compatible embeddings endpoint you configure**.
- With `local`: vectors are computed on your machine; apart from a possible one-time model download from your configured mirror, nothing touches the network.

#### Update checks

- The app silently checks for updates at startup and every 6 hours afterwards (see endpoints under "Third-party services").
- A check is just an HTTP GET for the update manifest; downloaded update packages are verified against the Tauri updater public key before installation.

### Third-party services

Desk Pet itself only contacts the following endpoints:

| Purpose | Address | When |
| --- | --- | --- |
| Account sign-up / login, favorites & clipboard cloud sync | `https://hub.htui.cc` | When you log in / sync |
| gRPC real-time channel (device registration, heartbeat, task dispatch, push messages, login binding) | `https://hub.htui.cc` | Connects at app startup (anonymous device identity when logged out); reconnects with token after login |
| Update manifest | `https://hub.htui.cc/apps/desk-pet/latest.json`, GitHub Releases | Startup check + every 6 hours |
| AI models / embeddings | Your custom OpenAI-compatible URL | When you use AI chat / semantic search (API mode) |
| Favorite repo data refresh | GitHub / Gitee public APIs | When you manually refresh |
| Speech-to-text model download | `huggingface.co` / `hf-mirror.com` | When you download a model in Media processing |
| Microsoft Edge TTS | `speech.platform.bing.com` | When you preview / save an Edge voice in Media processing |
| Homebrew dependency install | Homebrew sources (`brew install ffmpeg` / `whisper-cpp`) | When you click one-click install in Media processing |

Notes on the gRPC real-time channel:

- On first launch a random UUID **device fingerprint** (`device_id`) is generated locally, stored in `settings.json`, and used for channel handshakes. It is not derived from hardware serials or other system identifiers.
- When logged in, the channel carries your login token and account mobile number to bind the device to your account.
- The channel heartbeats every 25 seconds and reports the app version; the server may dispatch upgrade / update-check tasks and push messages.
- When logged out, the channel connects with an **anonymous device identity** (no token, no account info).

### Data deletion

- Inside the app you can delete individual clipboard / favorite / chat entries, or bulk-clear the clipboard by type / time.
- After logging in to `hub.htui.cc`, turning the cloud sync switches off stops future uploads; data already uploaded must be deleted on the server side.
- **Uninstalling the app does not remove the app data directory.** To erase all local data, delete it manually:
  - macOS: `~/Library/Application Support/com.deskpet.desktop/`
  - Windows: `%APPDATA%\com.deskpet.desktop\`

### Contact

- If you find a privacy issue or have questions, please open an Issue on the repository.
