export type ThemeMode = "light" | "dark" | "auto";

export interface AiModel {
  id: string;
  name: string;
  /** 接口基础地址，如 https://api.openai.com/v1 */
  base_url: string;
  api_key: string;
  /** 模型名，如 gpt-4o-mini */
  model: string;
}

/** OpenAI function-calling 的工具定义（发给模型的 tools 数组项）。 */
export interface ToolDefinition {
  type: "function";
  function: {
    name: string;
    description: string;
    /** JSON Schema */
    parameters: Record<string, unknown>;
  };
}

/** 模型返回的一次工具调用。 */
export interface ToolCall {
  id: string;
  type: "function";
  function: {
    name: string;
    /** JSON 字符串形式的入参 */
    arguments: string;
  };
}

export interface ChatMessage {
  /** user | assistant | tool | system */
  role: string;
  content: string;
  /** assistant 消息携带的工具调用列表 */
  tool_calls?: ToolCall[];
  /** tool 消息对应的调用 id */
  tool_call_id?: string;
}

/** 聊天消息（SQLite 持久化记录）。 */
export interface ChatEntry {
  id: number;
  /** user | assistant | tool */
  role: string;
  content: string;
  /** assistant 消息携带的工具调用列表（JSON 字符串） */
  tool_calls?: string | null;
  /** tool 消息对应的调用 id */
  tool_call_id?: string | null;
  created_at: number;
}

/** MCP 服务器配置（stdio 子进程或 Streamable HTTP）。 */
export interface McpServerConfig {
  id: string;
  name: string;
  /** stdio | http，缺省 stdio */
  transport?: "stdio" | "http" | null;
  /** stdio：启动命令，如 npx / node */
  command?: string | null;
  /** stdio：命令参数 */
  args?: string[];
  /** stdio：附加环境变量 */
  env?: Record<string, string>;
  /** http：端点 URL */
  url?: string | null;
  /** 启用后随应用启动自动连接，缺省 true */
  enabled?: boolean | null;
}

/** MCP 工具描述（Rust mcp_cmds 返回）。 */
export interface McpToolDto {
  name: string;
  title?: string | null;
  description?: string | null;
  /** 工具入参 JSON Schema */
  input_schema: unknown;
}

/** MCP 工具调用结果（Rust 聚合文本内容）。 */
export interface McpToolResult {
  ok: boolean;
  text: string;
  structured?: unknown | null;
}

/** 文档转换结果（document_convert 命令返回）。 */
export interface DocumentConvertResult {
  /** 转换出的 Markdown；needs_ocr 时为空串 */
  markdown: string;
  /** true：扫描版 PDF（无文本层），需要 OCR 才能提取内容 */
  needs_ocr: boolean;
  /** needs_ocr 时：无文本层的页码（1 起） */
  ocr_pages: number[];
  /** needs_ocr 时：PDF 总页数 */
  page_count: number;
}

/** 文本对比：行内片段（text_diff 命令返回）。 */
export interface DiffSegment {
  text: string;
  /** 语法 token 类型（keyword/string/comment/number/function/type/…），null = 默认色 */
  token: string | null;
  /** 词级差异标记（行内加深背景） */
  changed: boolean;
}

/** 文本对比：一行 diff。 */
export interface DiffRow {
  kind: "equal" | "delete" | "insert";
  oldLineno: number | null;
  newLineno: number | null;
  segments: DiffSegment[];
}

/** 文本对比结果（text_diff 命令返回）。 */
export interface TextDiffResult {
  /** 实际启用语法高亮的语言；纯文本/未知语言为 null */
  language: string | null;
  rows: DiffRow[];
  added: number;
  removed: number;
}

export interface AppSettings {
  pet_x: number | null;
  pet_y: number | null;
  always_on_top: boolean;
  locale: string | null;
  theme?: ThemeMode | null;
  sprite_size?: number | null;
  /** 面板界面缩放（百分比 80-150），缺省 100 */
  ui_scale?: number | null;
  accent_color?: string | null;
  auth_token?: string | null;
  auth_user?: string | null;
  /** 稳定设备指纹（gRPC 通道握手用，安装后生成，前端只读透传） */
  device_id?: string | null;
  pet_avatar?: string | null;
  app_name?: string | null;
  /** 是否在 Dock 中显示（仅 macOS），缺省 true */
  show_dock?: boolean | null;
  /** 是否有其他 App 全屏时自动隐藏桌宠，缺省关闭 */
  hide_on_fullscreen?: boolean | null;
  ai_models?: AiModel[];
  ai_active?: string | null;
  /** 收藏云同步开关（token 复用 auth_token） */
  favorite_sync?: boolean | null;
  /** 收藏增量拉取基线（服务端时间） */
  favorite_last_sync?: string | null;
  /** 剪贴板云同步开关（token 复用 auth_token） */
  clipboard_sync?: boolean | null;
  /** 剪贴板增量拉取基线（服务端时间） */
  clipboard_last_sync?: string | null;
  /** 番茄钟自定义时长（分钟），缺省用默认值 */
  pomo_focus_min?: number | null;
  pomo_short_min?: number | null;
  pomo_long_min?: number | null;
  /** 收起面板时在精灵下方显示时钟，缺省 true */
  pet_clock?: boolean | null;
  /** MCP 服务器配置列表 */
  mcp_servers?: McpServerConfig[] | null;
  /** 内置 MCP 服务端开关（AI 客户端经 desk-pet-mcp 只读查询系统状态，缺省关闭） */
  mcp_server_enabled?: boolean | null;
  /** 悬浮监控条是否显示（主窗口启动时据此自动恢复） */
  monitor_bar_open?: boolean | null;
  /** 悬浮监控条鼠标穿透 */
  monitor_bar_click_through?: boolean | null;
  /** 悬浮监控条分区开关：CPU / 内存 / 网速，缺省均显示 */
  monitor_bar_cpu?: boolean | null;
  monitor_bar_mem?: boolean | null;
  monitor_bar_net?: boolean | null;
  /** 菜单栏监控文字（macOS 托盘标题）是否显示 */
  monitor_menubar_open?: boolean | null;
  /** 菜单栏监控文字显示期间是否保留桌宠托盘图标，缺省保留 */
  monitor_menubar_show_icon?: boolean | null;
  /** 监控刷新间隔（毫秒，1000/2000/5000）：工具页、悬浮条、菜单栏共用 */
  monitor_refresh_ms?: number | null;
  /** 主面板显隐全局快捷键（Tauri accelerator，空串 = 禁用，null = 默认 Cmd/Ctrl+Shift+P） */
  shortcut_panel?: string | null;
  /** 快捷搜索呼出全局快捷键（空串 = 禁用，null = 平台默认） */
  shortcut_search?: string | null;
  /** 语义搜索嵌入配置（整存设置快照时透传，避免后端字段被清掉） */
  embed?: EmbedConfig | null;
}

export type FavType = "repo" | "article" | "video" | "product" | "social" | "image" | "bookmark" | "note";

/** 收藏条目：与 stash 扩展 / hub 云端字段一致。 */
export interface Favorite {
  url: string;
  name: string;
  description: string;
  fav_type: string;
  /** 附加载荷 JSON 字符串（note 正文、图片地址等） */
  payload: string;
  languages: string[];
  stars: number;
  forks: number;
  tags: string[];
  category: number;
  category_name: string;
  /** ISO 时间字符串 */
  create_time: string;
  update_time: string;
}

export type LaunchType = "app" | "url" | "command";

export interface LauncherItem {
  id: string;
  name: string;
  icon: string;
  item_type: LaunchType;
  value: string;
  color: string;
  /** 置顶：列表与快捷搜索中优先展示 */
  pinned?: boolean;
  /** 累计启动次数（快捷搜索排序权重之一） */
  launch_count?: number;
  /** 最近一次启动时间（Unix 毫秒，0 = 从未） */
  last_launched_at?: number;
}

export interface LauncherConfig {
  items: LauncherItem[];
}

/** 系统已安装应用（供启动项选择）。 */
export interface AppEntry {
  name: string;
  value: string;
}

export interface ClipEntry {
  id: string;
  text: string;
  kind: string;
  updated_at: number;
  /** 相同内容累计复制次数 */
  copy_count: number;
  /** 图片内容签名（文本条目为空串） */
  sig?: string;
  /** 置顶（不参与条数/体积淘汰） */
  pinned?: boolean;
}

/** 文件暂存架条目（只记录路径，原文件不动） */
export interface ShelfItem {
  id: number;
  path: string;
  name: string;
  added_at: number;
}

/** 屏幕使用时间采样（每条约 30 秒，前端按本地日期聚合） */
export interface ScreenSample {
  app: string;
  at: number;
}

export interface ImagePayload {
  width: number;
  height: number;
  rgba: number[];
}

/** 目录批量压缩：目录内图片文件信息 */
export interface ImageFileInfo {
  name: string;
  /** 文件大小（字节） */
  size: number;
}

/* ---------- 文件哈希（Rust 流式计算） ---------- */

/** 单文件全量哈希结果（hex 小写） */
export interface FileHashes {
  size: number;
  md5: string;
  sha1: string;
  sha256: string;
  blake3: string;
}

/* ---------- 图片压缩（Rust 原生引擎，参考 PicLite） ---------- */

/** 水印参数 */
export interface CompressWatermarkOptions {
  /** text = 文字水印，image = 图片水印，blind = 盲水印（简化实现） */
  kind: "text" | "image" | "blind";
  /** 水印文字 / 盲水印标识内容 */
  text: string;
  fontSize: number;
  /** #RRGGBB */
  color: string;
  /** 0-100 */
  opacity: number;
  /** 顺时针旋转角度（度） */
  rotation: number;
  /** true = 铺满，false = 单枚 */
  tiled: boolean;
  /** 铺满密度 5-95，越大越密 */
  density: number;
  /** 单枚位置：center / top-left / top-right / bottom-left / bottom-right */
  position: string;
  /** 图片水印的 dataURL */
  imageDataUrl: string;
  /** 图片水印宽度相对宿主图宽的百分比 */
  imageScale: number;
  /** 盲水印强度 1-100 */
  strength: number;
}

/** 图片压缩参数 */
export interface CompressImageParams {
  /** 编码质量 1-100（PNG ≥90 无损，<90 调色板有损） */
  quality: number;
  /** 长边上限，0 = 不限 */
  maxDim: number;
  /** auto = 智能择优（多格式竞速取最小），keep = 保持原格式 */
  format: "auto" | "keep" | "jpeg" | "png" | "webp";
  /** 目标体积（KB），0 = 关闭 */
  targetKb: number;
  watermark?: CompressWatermarkOptions;
}

/** 图片压缩结果 */
export interface CompressImageResult {
  /** 压缩结果 dataURL（单图预览时返回） */
  dataUrl: string | null;
  /** 批量写出时的落盘路径 */
  outPath: string | null;
  originalSize: number;
  size: number;
  width: number;
  height: number;
  /** 实际输出格式名：jpeg / png / webp / gif */
  format: string;
  ext: string;
  /** 未达节省阈值，原样保留 */
  kept: boolean;
  animated: boolean;
}

/* ---------- 资料库（独立窗口，索引存 SQLite） ---------- */

/** 图库目录（监控的扫描根目录；全盘扫描为特殊条目）。字段 snake_case 与 Rust 契约一致 */
export interface ImageDirInfo {
  id: number;
  path: string;
  full_disk: boolean;
  added_at: number;
  last_scan_at: number;
  item_count: number;
}

/** 图库条目：照片或文档（doc=1） */
export interface ImageItemInfo {
  id: number;
  dir_id: number;
  path: string;
  name: string;
  ext: string;
  size: number;
  mtime: number;
  width: number;
  height: number;
  /** EXIF 拍摄时间（Unix 秒），无 EXIF 时为 mtime */
  taken_at: number;
  camera: string;
  /** 镜头型号（EXIF LensModel） */
  lens: string;
  /** GPS 纬度（十进制度），无则为 null */
  gps_lat: number | null;
  /** GPS 经度（十进制度），无则为 null */
  gps_lon: number | null;
  /** EXIF Orientation 原始值（1-8），0 = 未知 */
  orientation: number;
  is_fav: boolean;
  doc: boolean;
  /** 缩略图相对路径（image_thumbs/ 下），空 = 未生成 */
  thumb: string;
  hash: string;
  /** 感知哈希 phash（64bit 十六进制，用于近似相似去重） */
  phash: string;
}

export interface ImageTagInfo {
  id: number;
  name: string;
  color: string;
  /** 父标签 id，0 = 根 */
  parent_id: number;
  item_count: number;
}

/** 保存的过滤视图（Smart Album） */
export interface ImageSavedView {
  id: number;
  name: string;
  /** 过滤条件 JSON 串（dirId/favOnly/tagId/search 等） */
  query: string;
  sort_order: number;
  created_at: number;
}

export interface ImageQueryDto {
  dirId?: number;
  favOnly?: boolean;
  docOnly?: boolean;
  tagId?: number;
  search?: string;
  /** 隐藏小图：长边小于该值即过滤；0/缺省 = 不过滤 */
  minEdge?: number;
  limit?: number;
  offset?: number;
}

export interface ImagePage {
  items: ImageItemInfo[];
  hasMore: boolean;
  total: number;
}

export interface ImageDetail {
  item: ImageItemInfo;
  tags: ImageTagInfo[];
}

export interface ImageDupGroup {
  hash: string;
  items: ImageItemInfo[];
}

/** 扫描进度事件载荷（images://scan-progress） */
export interface ImageScanProgress {
  dirId: number;
  scanned: number;
  added: number;
  updated: number;
  removed: number;
  /** 缩略图并行生成进度 */
  thumbsDone: number;
  thumbsTotal: number;
  done: boolean;
}

/** 批量删除结果 */
export interface DupDeleteResult {
  deleted: number;
  /** 失败的 "路径: 原因" 列表(失败项保留在图库中) */
  failed: string[];
}

/* ---------- 文档管理（独立窗口，索引存 SQLite） ---------- */

export interface DocDirInfo {
  id: number;
  path: string;
  added_at: number;
  last_scan_at: number;
  item_count: number;
}

export interface DocItemInfo {
  id: number;
  dir_id: number;
  path: string;
  name: string;
  ext: string;
  size: number;
  mtime: number;
  added_at: number;
}

export interface DocQueryDto {
  dirId?: number;
  search?: string;
  /** 扩展名精确过滤（小写，如 "pdf"） */
  ext?: string;
  /** mtime(默认)/ name / size / ext */
  sortBy?: string;
  sortOrder?: "asc" | "desc";
  limit?: number;
  offset?: number;
}

export interface DocExtStat {
  ext: string;
  count: number;
}

export interface DocPage {
  items: DocItemInfo[];
  hasMore: boolean;
  total: number;
}

/** 扫描进度事件载荷（docs://scan-progress） */
export interface DocsScanProgress {
  dirId: number;
  scanned: number;
  added: number;
  updated: number;
  removed: number;
  done: boolean;
}

/** 去重进度事件载荷（images://dedup-progress） */
export interface ImageDedupProgress {
  total: number;
  done: number;
  doneFlag: boolean;
}

/* ---------- 接口请求 ---------- */

/** 请求头 / 查询参数键值对 */
export interface HttpHeader {
  name: string;
  value: string;
}

/** 请求体类型 */
export type HttpBodyType = "json" | "text" | "form-urlencoded" | "form-data";

/** 认证配置：bearer 填 token，basic 填 username/password，apikey 填 key/value（in 指定落点） */
export interface HttpAuth {
  type: "none" | "bearer" | "basic" | "apikey";
  token?: string;
  username?: string;
  password?: string;
  /** API Key 参数名（默认 X-API-Key） */
  key?: string;
  /** API Key 值 */
  value?: string;
  /** API Key 落点：header（默认）或 query */
  in?: "header" | "query";
}

/** form-data 的文件字段：name 为字段名，path 为本地文件绝对路径 */
export interface HttpFormFile {
  name: string;
  path: string;
}

/** 交给 Rust 代理发送的请求描述 */
export interface HttpRequestSpec {
  url: string;
  method: string;
  params: HttpHeader[];
  headers: HttpHeader[];
  body?: string;
  bodyType?: HttpBodyType;
  /** form-urlencoded 与 form-data 的文本字段 */
  form?: HttpHeader[];
  /** form-data 的文件字段 */
  formFiles?: HttpFormFile[];
  auth?: HttpAuth;
  /** 超时毫秒数；缺省或 0 用默认 30s */
  timeoutMs?: number;
}

/** 接口收藏条目（store 模型 snake_case；spec 为 JSON 字符串，与 Favorite.payload 同模式） */
export interface HttpSavedItem {
  id: string;
  group_name: string;
  name: string;
  spec: string;
  sort: number;
  /** 置顶：侧栏顶部单独分组展示 */
  pinned: boolean;
  create_time: string;
  update_time: string;
}

/** 请求历史条目（发送即记录；status=0 表示请求失败） */
export interface HttpHistoryItem {
  id: string;
  method: string;
  url: string;
  spec: string;
  status: number;
  duration_ms: number;
  create_time: string;
}

/** 接口请求环境变量集（同一时刻至多一个启用） */
export interface HttpEnvItem {
  id: string;
  name: string;
  /** 变量数组 JSON 串（[{name, value}]） */
  vars: string;
  is_active: boolean;
  sort: number;
}

/** 接口响应历史条目（同 spec_key 保留 20 条） */
export interface HttpRespRecordItem {
  id: string;
  spec_key: string;
  method: string;
  url: string;
  status: number;
  duration_ms: number;
  content_type: string;
  body: string;
  create_time: string;
}

/** 密码保险箱条目（store 模型 snake_case；password_enc / secret_fields_enc 为本机 AES 密文，前端只透传） */
export interface ScheduleEntry {
  id: string;
  title: string;
  note: string;
  start_at: number;
  end_at: number | null;
  all_day: boolean;
  remind_before_min: number | null;
  /** 开始提醒已触发时间 */
  reminded_at: number | null;
  /** 按当前提前提醒间隔触发的结束提醒时间 */
  end_reminded_at: number | null;
  /** 列表查询聚合的子任务数量（非数据库列） */
  subtask_count: number;
  /** 列表查询聚合的已完成子任务数量（非数据库列） */
  subtask_done_count: number;
  status: "todo" | "done" | "cancelled";
  /** 标签（kanri 式 Card.tags）：名称数组 */
  tags: string[];
  created_at: number;
  updated_at: number;
}

export interface DueScheduleReminder extends ScheduleEntry {
  reminder_kind: "start" | "end";
}

export interface ScheduleSubtask {
  id: string;
  schedule_id: string;
  name: string;
  done: boolean;
  sort_order: number;
  created_at: number;
}

export interface PasswordEntry {
  id: string;
  /** 条目类型：website | server | database | payment | note | wifi */
  kind: string;
  category: string;
  title: string;
  username: string;
  password_enc: string;
  url: string;
  notes: string;
  /** 类型专属明文字段 JSON（{"host":"…","port":"5432"}），前端序列化/解析 */
  extra: string;
  secret_fields_enc: string;
  favorite: boolean;
  create_time: string;
  update_time: string;
  /** 解密后的明文密码：列表/保存返回值携带；保存时填写由后端加密入库 */
  password?: string;
  /** 解密后的额外敏感字段（卡号/CVV 等）：保存时发送全量期望状态由后端加密 */
  secrets?: Record<string, string>;
}

/** SSE 单个事件 */
export interface HttpSseEvent {
  event?: string | null;
  data: string;
  id?: string | null;
  retry?: number | null;
}

/** SSE 流结束统计 */
export interface HttpSseStats {
  events: number;
  bytes: number;
  status: number;
  durationMs: number;
  truncated: boolean;
}

/** 共享 Cookie jar 中的条目 */
export interface HttpCookieEntry {
  name: string;
  value: string;
  domain: string;
  path: string;
}

/** Rust 代理返回的请求结果（含实际请求头与完整响应头） */
export interface HttpResponseData {
  status: number;
  statusText: string;
  durationMs: number;
  /** 响应体字节数（截断前） */
  size: number;
  requestHeaders: HttpHeader[];
  responseHeaders: HttpHeader[];
  body: string;
  truncated: boolean;
  /** 非文本类型响应，前端不展示内容 */
  binary: boolean;
  /** 响应 Content-Type（未带则为空串） */
  contentType: string;
  /** 图片响应时的预览 dataURL（base64，前端 <img> 直接展示） */
  dataUrl?: string;
  /** 跟随重定向后的最终地址 */
  finalUrl: string;
}

/* ---------- 磁盘清理 ---------- */

/** 内容类别（与 deskpet-disk classify::Category 对齐）。 */
export type CleanupCategory =
  | "code"
  | "agentScratch"
  | "toolchain"
  | "synced"
  | "git"
  | "media"
  | "documents"
  | "cache"
  | "other";

/** 可回收原因：为什么可以删。 */
export type ReclaimReason =
  | "regenerable"
  | "syncHistory"
  | "packageStore"
  | "buildOutput"
  | "reinstallable"
  | "sandboxLayers"
  | "snapshots"
  | "trash"
  | "temporary";

/** 风险分级：safe 可默认勾选；caution 需手动选；risky 不进推荐。 */
export type CleanupRisk = "safe" | "caution" | "risky";

/** 清理候选：展示路径同时作为稳定 key（重扫后失效需重扫）。 */
export interface DiskCandidate {
  path: string;
  name: string;
  kind: "dir" | "file";
  /** 分配大小口径（删除后真正能释放的字节），硬链接只计一次 */
  bytes: number;
  files: number;
  /** 最近修改时间（Unix 秒，0 = 未知） */
  modified: number;
  ruleId: string;
  category: CleanupCategory;
  reclaim: ReclaimReason | null;
  risk: CleanupRisk;
  /** 目录体积是否完整（扫描预算内完成） */
  complete: boolean;
  /** 扫描完成后是否默认勾选 */
  defaultSelected: boolean;
}

/** 后端创建扫描/删除任务后返回的 SSE 连接信息。 */
export interface CleanupStream {
  jobId: string;
  url: string;
}

/** 通用磁盘分析条目（大文件 / 过期文件）。 */
export interface DiskAnalysisEntry {
  path: string;
  name: string;
  isDir: boolean;
  /** 分配大小口径；目录为子树聚合值 */
  bytes: number;
  /** 修改时间（Unix 秒，0 = 未知） */
  modified: number;
}

/** 通用磁盘分析任务返回的 SSE 连接信息。 */
export interface DiskAnalysisStream {
  jobId: string;
  url: string;
}

/** 通用磁盘分析 SSE 事件。 */
export type DiskAnalysisEvent =
  | { type: "started"; root: string }
  | {
      type: "progress";
      dirs: number;
      files: number;
      bytes: number;
      current: string;
      elapsedMs: number;
    }
  | {
      type: "done";
      root: string;
      totalBytes: number;
      totalFiles: number;
      totalDirs: number;
      errors: number;
      truncated: boolean;
      durationMs: number;
      largeFiles: DiskAnalysisEntry[];
      oldFiles: DiskAnalysisEntry[];
    }
  | { type: "cancelled" }
  | { type: "failed"; error: string };

/** 可扫描卷（根分区 + 外接/网络卷）。 */
export interface DiskVolume {
  path: string;
  total: number;
  available: number;
}

/** 扫描目录所在磁盘卷的空间情况（字节）。 */
export interface DiskUsage {
  total: number;
  available: number;
}

/** 删除计划中的目标/被吸收项。 */
export interface PlanTarget {
  path: string;
  bytes: number;
  isDir: boolean;
  /** 永久删除危险度（仅分析窗口计划携带） */
  gitRepos?: number | null;
  nonReclaimableBytes?: number | null;
}

/** 被安全规则拒绝的项及原因。 */
export interface PlanBlocked {
  path: string;
  error: string;
}

/** 删除计划：复核清单的数据来源。 */
export interface RemovalPlan {
  targets: PlanTarget[];
  covered: PlanTarget[];
  blocked: PlanBlocked[];
  reclaim: number;
}

export type CleanupRemovalMode = "trash" | "permanent";

export type CleanupEvent =
  | { type: "started"; mode: "scan" | "delete"; root: string }
  | {
      type: "progress";
      dirs: number;
      files: number;
      bytes: number;
      errors: number;
      current: string;
    }
  | { type: "found"; items: DiskCandidate[] }
  | {
      type: "preview";
      /** 顶层目录聚合（只读，扫描中不可操作）；name 为空表示溢出桶 */
      entries: { name: string; bytes: number; files: number }[];
      elapsedMs: number;
    }
  | {
      type: "scanDone";
      count: number;
      bytes: number;
      files: number;
      errors: number;
      truncated: boolean;
      complete: boolean;
      durationMs: number;
      /** 并行遍历 / 硬链接重算耗时（毫秒） */
      walkMs?: number;
      resolveMs?: number;
    }
  | { type: "deleting"; path: string; bytes: number; mode: CleanupRemovalMode }
  | { type: "deleted"; path: string; ok: boolean; bytes: number; error: string | null }
  | {
      type: "deleteDone";
      removed: number;
      failed: number;
      bytes: number;
      /** statvfs 前后实测差值，可能小于估算（APFS 克隆/快照/其他进程写入） */
      freedBytes: number;
      freeBefore: number;
      freeAfter: number;
      failures: { path: string; error: string }[];
    }
  | { type: "cancelled"; mode: "scan" | "delete" }
  | { type: "failed"; mode: "scan" | "delete"; error: string };

/* ---------- 磁盘分析（treemap） ---------- */

export type DiskMetric = "bytes" | "files";

export interface LayoutTile {
  path: string;
  name: string;
  kind: "dir" | "files" | "others";
  x: number;
  y: number;
  w: number;
  h: number;
  depth: number;
  /** 目录 tile 的标题条；小 tile 为 null */
  header: [number, number, number, number] | null;
  bytes: number;
  files: number;
  category: CleanupCategory;
  reclaim: ReclaimReason | null;
  risk: CleanupRisk;
  /** Others tile 合并的数量 */
  count: number | null;
  hasChildren: boolean;
}

export interface DiskLayout {
  root: string;
  tiles: LayoutTile[];
  totalBytes: number;
  totalFiles: number;
  truncated: boolean;
}

/** 分析侧栏"值得看看"条目。 */
export interface AnalyzerInsight {
  path: string;
  name: string;
  bytes: number;
  files: number;
  category: CleanupCategory;
  reclaim: ReclaimReason | null;
  risk: CleanupRisk;
}

/** 标记项在当前树中的状态（重扫后大小刷新、消失项检出）。 */
export interface DiskMarkInfo {
  path: string;
  bytes: number;
  files: number;
  exists: boolean;
}

/** 应用缓存条目（AI 工具 / 编辑器的缓存目录）。 */
export interface AppCacheEntry {
  toolId: string;
  tool: string;
  name: string;
  path: string;
  bytes: number;
  files: number;
}

/** 应用缓存扫描结果。 */
export interface AppCacheScanResult {
  entries: AppCacheEntry[];
  totalBytes: number;
}

/** 磁盘分析里最大的单个文件。 */
export interface DiskTopFile {
  path: string;
  bytes: number;
  modified: number;
}

/** 系统空间信息（只读）：本地 Time Machine 快照。 */
export interface DiskSystemInfo {
  tmSnapshots: string[];
  tmError: string | null;
}

/* ---------- 磁盘快照与空间变化 ---------- */

/** 一份已保存快照的元信息（列表用）。 */
export interface DiskSnapshotMeta {
  file: string;
  timestamp: number;
  date: string;
  root: string;
  totalSize: number;
  entryCount: number;
}

/** 空间变化分级：显著 / 快速 / 轻微 / 稳定 / 减少 / 新增。 */
export type DiskGrowthLevel = "significant" | "fast" | "minor" | "stable" | "decreased" | "new";

/** 单个目录的变化。 */
export interface DiskGrowthEntry {
  path: string;
  name: string;
  oldSize: number;
  newSize: number;
  diff: number;
  diffPercent: number;
  level: DiskGrowthLevel;
}

/** 当前扫描树与基线快照的对比结果。 */
export interface DiskGrowthReport {
  root: string;
  previous: DiskSnapshotMeta;
  current: DiskSnapshotMeta;
  totalOld: number;
  totalNew: number;
  entries: DiskGrowthEntry[];
}

/* ---------- 系统监控 ---------- */

/** CPU 采样：总体使用率与每核使用率（0-100）。 */
export interface CpuSample {
  usage: number;
  cores: number[];
}

/** 内存采样（字节）。 */
export interface MemorySample {
  used: number;
  total: number;
}

/** 网络采样：上下行速率（字节/秒）与开机以来累计流量（字节），已排除回环接口。 */
export interface NetworkSample {
  downRate: number;
  upRate: number;
  totalDown: number;
  totalUp: number;
}

/** 磁盘卷空间采样（字节）。 */
export interface VolumeSample {
  name: string;
  mount: string;
  total: number;
  available: number;
}

/** 一次系统采样快照。 */
export interface MonitorSample {
  cpu: CpuSample;
  memory: MemorySample;
  network: NetworkSample;
  volumes: VolumeSample[];
  /** CPU 温度（°C，SMC 读取；机型未暴露传感器或读取失败为 null）。 */
  cpuTempC: number | null;
  /** 风扇转速（RPM，F0Ac；无风扇机型为 null）。 */
  fanRpm: number | null;
}

/* ---------- 语义搜索 ---------- */

/** 语义搜索嵌入配置（与 Rust deskpet_store::settings::EmbedConfig 对齐，snake_case） */
export interface EmbedConfig {
  /** "off" | "api" | "local" */
  source: string;
  /** 方案 A：OpenAI 兼容 /embeddings 接口地址（如 https://api.openai.com/v1） */
  api_base_url: string;
  api_key: string;
  api_model: string;
  /** 方案 B：模型下载镜像前缀，null 用官方 HuggingFace 域 */
  download_base: string | null;
}

/** 语义搜索状态（embed_status） */
export interface EmbedStatus {
  source: string;
  modelLabel: string;
  /** 内存缓存向量条数 */
  cached: number;
  dims: number;
  localModelReady: boolean;
  /** 本地模型文件目录（app data/models/bge-small-zh-v1.5） */
  localModelDir: string | null;
  backfillRunning: boolean;
  downloadRunning: boolean;
}

/** 语义命中行（embed_search） */
export interface SemanticHit {
  /** "doc" | "image" */
  kind: string;
  item_id: number;
  name: string;
  path: string;
  /** 余弦相似度 0..1 */
  score: number;
}

/** 模型下载启动结果（embed_local_download_start） */
export interface EmbedDownloadStartResult {
  /** 本次是否真正发起新下载（false = 已有下载进行中） */
  started: boolean;
}

/** 模型下载进度事件（embed://download-progress） */
export interface EmbedDownloadProgress {
  downloaded: number;
  total: number;
  file: string;
  /** 结束帧：error 为 null 即成功 */
  finished: boolean;
  error: string | null;
}

/** 向量化进度事件（embed://backfill-progress） */
export interface EmbedBackfillProgress {
  done: number;
  total: number;
  finished: boolean;
  error: string | null;
}

/** ffmpeg 安装日志行事件（media://install-log） */
export interface MediaInstallLog {
  line: string;
}

/** ffmpeg 环境状态（ffmpeg_detect 返回值） */
export interface FfmpegStatus {
  installed: boolean;
  /** 可执行文件绝对路径（未安装为 null） */
  path: string | null;
  /** 首行版本描述（未安装为 null） */
  version: string | null;
}

/** brew 安装结束事件（media://install-done） */
export interface MediaInstallDone {
  /** 本次安装的 brew 包名（ffmpeg / whisper-cpp） */
  package: string;
  /** 安装成功后的版本/路径描述 */
  installed: string | null;
  failed: string | null;
}

/** whisper.cpp 可下载模型档位（media_stt_model_specs 返回值） */
export interface MediaSttModelSpec {
  /** 档位名：base / small */
  name: string;
  file: string;
  sizeHint: string;
}

/** 本地已下载的 whisper ggml 模型（media_stt_models 返回值） */
export interface MediaSttLocalModel {
  name: string;
  size: number;
  /** 模型文件完整路径 */
  path: string;
}

/** whisper ggml 模型下载进度事件（media://stt-model-download） */
export interface MediaSttModelDownload {
  model: string;
  downloaded: number;
  /** 总大小（字节），未知为 0 */
  total: number;
  finished: boolean;
  error: string | null;
}

/** 转写进度事件（media://transcribe-progress） */
export interface MediaTranscribeProgress {
  /** prepare = ffmpeg 转 16k WAV；transcribe = whisper 推理 */
  phase: "prepare" | "transcribe";
  progress: number;
}

/** 转写结束事件（media://transcribe-done） */
export interface MediaTranscribeDone {
  ok: boolean;
  text: string;
  error: string;
}

/** 系统 TTS 声音（media_tts_voices 返回值） */
export interface MediaTtsVoice {
  /** say -v 参数用的声音名 */
  name: string;
  /** BCP-47 语言标签（zh_CN 等），可能为空 */
  locale: string;
}

/** TTS 保存结束事件（media://tts-done） */
export interface MediaTtsDone {
  ok: boolean;
  path: string | null;
  error: string | null;
}

/** TTS 试听结束事件（media://tts-speak-done） */
export interface MediaTtsSpeakDone {
  error: string | null;
}

/** 微软在线神经声音（media_tts_edge_voices 返回值） */
export interface MediaTtsEdgeVoice {
  /** 微软声音 ID（SSML voice name） */
  name: string;
  /** 中文显示名 */
  label: string;
  /** BCP-47 语言标签 */
  locale: string;
  /** female / male */
  gender: string;
}

/** Edge 试听结束事件（media://tts-edge-speak-done） */
export interface MediaTtsEdgeSpeakDone {
  error: string | null;
}

/** 音轨探测结果（media_probe_audio 返回值） */
export interface MediaAudioProbe {
  /** 音频编码名（aac / mp3 / ...） */
  codec: string;
  /** 总时长（微秒），未知为 0 */
  durationUs: number;
  /** 容器总码率（bps），未知为 0 */
  bitrate: number;
}

/** 音轨提取进度事件（media://extract-progress） */
export interface MediaExtractProgress {
  /** 0.0 - 1.0，总时长未知时恒为 0 */
  progress: number;
  outUs: number;
  totalUs: number;
}

/** 音轨提取结束事件（media://extract-done） */
export interface MediaExtractDone {
  ok: boolean;
  path: string | null;
  error: string | null;
}
