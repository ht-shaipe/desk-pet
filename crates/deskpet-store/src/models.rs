/// 便签
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: String,
    pub content: String,
    pub color: String,
    pub updated_at: u64,
}

/// 剪贴板历史条目
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ClipEntry {
    pub id: String,
    /// 文本内容（kind="image" 时存 PNG 文件名）
    pub text: String,
    /// "text" | "image"
    #[serde(default = "default_kind")]
    pub kind: String,
    pub updated_at: u64,
    /// 相同内容累计捕获次数（同内容再次出现在系统剪贴板时 +1）
    #[serde(default = "one")]
    pub copy_count: u32,
    /// 内容签名（kind="image" 时为 RGBA 字节的 FNV-1a 64 哈希，用于跨重启去重；文本条目为空串）
    #[serde(default)]
    pub sig: String,
    /// 置顶：置顶条目不参与条数/体积淘汰
    #[serde(default)]
    pub pinned: bool,
}

fn default_kind() -> String {
    "text".to_string()
}

fn one() -> u32 {
    1
}

/// 收藏条目：字段名与 TS 类型 / stash 导入导出映射（lib/stash.ts）一致。
/// 注意：Tauri 传输键保持 snake_case（fav_type 等），camelCase 转换只发生在
/// 前端与 stash 导出格式 / 云端契约交互时，故这里不能加 rename_all = "camelCase"。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Favorite {
    /// 收藏主键：仓库/网页地址，笔记为 stash://note/<uuid> 伪地址
    pub url: String,
    pub name: String,
    pub description: String,
    /// repo | article | video | product | social | image | bookmark | note
    pub fav_type: String,
    /// 附加载荷 JSON（note 正文 content、image 缩略 src 等），由前端序列化
    pub payload: String,
    pub languages: Vec<String>,
    pub stars: i64,
    pub forks: i64,
    pub tags: Vec<String>,
    pub category: i64,
    pub category_name: String,
    /// ISO 时间字符串
    pub create_time: String,
    pub update_time: String,
}

/// 启动器条目
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct LauncherItem {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// app | url | command
    pub item_type: String,
    pub value: String,
    pub color: String,
    /// 置顶：分组内排在最前（uTools pinned 思路）
    #[serde(default)]
    pub pinned: bool,
    /// 累计启动次数（使用频率排序）
    #[serde(default)]
    pub launch_count: u32,
    /// 最近一次启动时间（Unix 毫秒，0 = 从未启动）
    #[serde(default)]
    pub last_launched_at: u64,
}

/// 启动器配置（前端契约保持 { items: [...] } 形状）
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct LauncherConfig {
    pub items: Vec<LauncherItem>,
}

/// 聊天消息（SQLite 持久化）
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChatEntry {
    pub id: i64,
    /// user | assistant | tool
    pub role: String,
    pub content: String,
    /// assistant 消息携带的工具调用列表（JSON 字符串），非工具轮为 None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<String>,
    /// tool 消息对应的调用 id（assistant.tool_calls[].id），其他角色为 None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub created_at: u64,
}

/// 文件暂存架条目：只记录路径（文件原地不动），用于"先放这、稍后拖到别处"。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ShelfItem {
    pub id: i64,
    pub path: String,
    pub name: String,
    /// 加入时间（Unix 毫秒）
    pub added_at: u64,
}

/// 图库目录（监控的图库根目录；全盘扫描为特殊条目）
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ImageDir {
    pub id: i64,
    pub path: String,
    /// 全盘扫描目录（跳过系统路径）
    pub full_disk: bool,
    pub added_at: u64,
    pub last_scan_at: u64,
    /// 已索引条目数（JOIN 计数，非表字段）
    pub item_count: u64,
}

/// 图库条目：照片或文档（doc=1）。字段名保持 snake_case 与前端 TS 契约一致。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct ImageItem {
    pub id: i64,
    pub dir_id: i64,
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub mtime: u64,
    pub width: u32,
    pub height: u32,
    /// EXIF 拍摄时间（Unix 秒），无 EXIF 时为文件 mtime
    pub taken_at: u64,
    pub camera: String,
    /// 镜头型号（EXIF LensModel）
    pub lens: String,
    /// GPS 纬度（十进制度），无则为 None
    pub gps_lat: Option<f64>,
    /// GPS 经度（十进制度），无则为 None
    pub gps_lon: Option<f64>,
    /// EXIF Orientation 原始值（1-8），0 = 未知
    pub orientation: u16,
    pub is_fav: bool,
    /// true = 文档（pdf/docx 等），列表视图展示
    pub doc: bool,
    /// 缩略图文件名（data_dir/image_thumbs/ 下两级分桶），空 = 未生成
    pub thumb: String,
    /// blake3 内容哈希（仅同尺寸文件参与计算，用于精确去重）
    pub hash: String,
    /// 感知哈希 phash（64bit 十六进制，用于近似相似去重）
    pub phash: String,
}

/// 图片标签（支持父子层级，parent_id = 0 为根标签）
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ImageTag {
    pub id: i64,
    pub name: String,
    pub color: String,
    /// 父标签 id，0 = 根
    pub parent_id: i64,
    /// 使用该标签（含子标签）的条目数（列表查询填充，非表字段）
    pub item_count: u64,
}

/// 保存的过滤视图（Smart Album）：把一组筛选条件存下来，点一下即可复现。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageSavedView {
    pub id: i64,
    pub name: String,
    /// 过滤条件的 JSON 串（dirId/favOnly/tagId/search 等，由前端序列化）
    pub query: String,
    pub sort_order: i64,
    pub created_at: u64,
}

/// 接口请求收藏条目（独立窗口的集合管理）。字段名保持 snake_case 与前端 TS 契约一致。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HttpSaved {
    pub id: String,
    /// 所属集合名，空串归入默认分组
    pub group_name: String,
    pub name: String,
    /// HttpRequestSpec 的 JSON 串（含 params/headers/body/auth 等），由前端序列化
    pub spec: String,
    /// 组内排序
    pub sort: i64,
    /// 置顶：侧栏顶部单独分组展示
    pub pinned: bool,
    /// ISO 时间字符串
    pub create_time: String,
    pub update_time: String,
}

/// 接口请求历史条目（发送即记录，上限裁剪由 store 维护）。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HttpHistory {
    pub id: String,
    pub method: String,
    pub url: String,
    /// HttpRequestSpec 的 JSON 串，用于一键回填
    pub spec: String,
    /// HTTP 状态码；请求失败（网络错误等）为 0
    pub status: i64,
    pub duration_ms: i64,
    /// ISO 时间字符串
    pub create_time: String,
}

/// 接口请求环境变量集（多环境切换；同一时刻至多一个 is_active）。
/// 字段名保持 snake_case 与前端 TS 契约一致。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HttpEnv {
    pub id: String,
    pub name: String,
    /// 变量数组的 JSON 串（[{name, value}]），由前端序列化
    pub vars: String,
    /// 是否为当前启用环境
    pub is_active: bool,
    pub sort: i64,
}

/// 接口响应历史条目（同 spec_key 保留上限由 store 维护）。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HttpRespRecord {
    pub id: String,
    /// 请求去重键（method + 原始 URL，模板未求值）
    pub spec_key: String,
    pub method: String,
    pub url: String,
    /// HTTP 状态码；请求失败为 0
    pub status: i64,
    pub duration_ms: i64,
    pub content_type: String,
    /// 响应体文本（存储上限截断，二进制为空）
    pub body: String,
    /// ISO 时间字符串
    pub create_time: String,
}

/// 密码保险箱条目：password_enc / secret_fields_enc 存 base64(nonce || AES-256-GCM 密文)。
/// 加解密只发生在 src-tauri 命令层，store 层只读写密文不感知密钥。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PasswordEntry {
    pub id: String,
    /// 条目类型：website | server | database | payment | note | wifi
    #[serde(default = "default_password_kind")]
    pub kind: String,
    /// 分类名，空串归入默认分类（沿用 http_saved 的 group_name 模式，不建独立分类表）
    pub category: String,
    pub title: String,
    pub username: String,
    /// base64(nonce(12B) || AES-256-GCM 密文+tag)，store 层透传
    pub password_enc: String,
    pub url: String,
    pub notes: String,
    /// 类型专属明文字段 JSON（{"host":"…","port":"5432"}），由前端序列化，store 透传
    pub extra: String,
    /// 额外敏感字段密文（如卡号/CVV）：base64(nonce(12B) || AES-256-GCM(JSON(secrets)))，store 透传
    pub secret_fields_enc: String,
    pub favorite: bool,
    /// ISO 时间字符串
    pub create_time: String,
    /// ISO 时间字符串
    pub update_time: String,
    /// 解密后的明文密码（非表字段：列表/保存命令返回值携带，store 层忽略不落库）
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    /// 解密后的额外敏感字段（非表字段：命令层填充/消费，store 层忽略不落库）
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub secrets: std::collections::BTreeMap<String, String>,
}

/// kind 默认值：旧备份 JSON / 旧表行无 kind 时按网站登录条目处理。
fn default_password_kind() -> String {
    "website".to_string()
}

/// Default 的 kind 取 "website"（与 serde 默认一致），其余字段零值。
impl Default for PasswordEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: default_password_kind(),
            category: String::new(),
            title: String::new(),
            username: String::new(),
            password_enc: String::new(),
            url: String::new(),
            notes: String::new(),
            extra: String::new(),
            secret_fields_enc: String::new(),
            favorite: false,
            create_time: String::new(),
            update_time: String::new(),
            password: String::new(),
            secrets: std::collections::BTreeMap::new(),
        }
    }
}

/// 日程条目（本地存储，时间为 Unix 毫秒）。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ScheduleEntry {
    pub id: String,
    pub title: String,
    /// 备注/描述
    pub note: String,
    /// 开始时间（Unix 毫秒，本地时间对应的绝对时间戳）
    pub start_at: i64,
    /// 结束时间（Unix 毫秒，可选）
    pub end_at: Option<i64>,
    /// 全天事件：前端按本地日显示，提醒基于 start_at
    pub all_day: bool,
    /// 提前提醒分钟数；None/缺省 = 不提醒
    pub remind_before_min: Option<i64>,
    /// 已触发开始提醒的时间（Unix 毫秒）；非空表示已提醒，避免重复
    pub reminded_at: Option<i64>,
    /// 已触发结束前提醒的时间（Unix 毫秒）；非空表示已提醒，避免重复
    pub end_reminded_at: Option<i64>,
    /// 子任务总数（列表查询聚合，非表字段）
    pub subtask_count: i64,
    /// 已完成子任务数（列表查询聚合，非表字段）
    pub subtask_done_count: i64,
    /// todo | done | cancelled
    pub status: String,
    /// 标签（kanri 式 Card.tags）：名称数组，UI 展示为 chip。
    pub tags: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 待发送的日程提醒；同一日程可分别产生开始提醒与结束提醒。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DueScheduleReminder {
    #[serde(flatten)]
    pub schedule: ScheduleEntry,
    /// start | end
    pub reminder_kind: String,
}

impl Default for ScheduleEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            note: String::new(),
            start_at: 0,
            end_at: None,
            all_day: false,
            remind_before_min: None,
            reminded_at: None,
            end_reminded_at: None,
            subtask_count: 0,
            subtask_done_count: 0,
            status: "todo".into(),
            tags: Vec::new(),
            created_at: 0,
            updated_at: 0,
        }
    }
}

/// 日程子任务（kanri 式 Card.tasks：name + done）。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ScheduleSubtask {
    pub id: String,
    pub schedule_id: String,
    pub name: String,
    pub done: bool,
    pub sort_order: i64,
    pub created_at: i64,
}
