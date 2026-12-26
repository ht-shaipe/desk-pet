use rusqlite::Connection;
use std::path::Path;

use crate::Result;
use crate::migrate::migrate_json;
use crate::models::{
    ChatEntry, ClipEntry, DueScheduleReminder, Favorite, HttpEnv, HttpHistory, HttpRespRecord,
    HttpSaved, LauncherConfig, LauncherItem, Note, PasswordEntry, ScheduleEntry, ScheduleSubtask,
    ShelfItem,
};

const DB_FILE: &str = "deskpet.db";

/// 目录的成员路径范围 [lo, hi):目录下文件 path 均以 "dir/" 开头。
/// 利用 BINARY 排序取 hi = lo 末字节 +1,可走 path 唯一索引的范围扫描;
/// 根目录("/")的 base 为空,匹配全部绝对路径。
/// 文档/图库共用:嵌套目录共享同一份索引,成员关系按路径前缀而非 dir_id。
pub(crate) fn dir_bounds(dir_path: &str) -> (String, String) {
    let sep = std::path::MAIN_SEPARATOR;
    let base = dir_path.trim_end_matches(sep);
    let lo = format!("{base}{sep}");
    // hi = lo 末字节(分隔符)+1:分隔符必为单字节 ASCII,+1 后仍是合法 UTF-8
    let mut hi_bytes = lo.as_bytes().to_vec();
    let last = hi_bytes.len() - 1;
    hi_bytes[last] += 1;
    let hi = String::from_utf8(hi_bytes).expect("分隔符 +1 仍是合法 UTF-8");
    (lo, hi)
}

/// path 是否位于 dir 目录之下(按路径前缀)。
pub(crate) fn path_under(path: &str, dir: &str) -> bool {
    let sep = std::path::MAIN_SEPARATOR;
    let base = dir.trim_end_matches(sep);
    if base.is_empty() {
        return path.starts_with(sep);
    }
    path.starts_with(&format!("{base}{sep}"))
}

/// 当前 Unix 时间戳（毫秒）。
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 与前端 FAV_CATEGORIES 对齐：“其他”的序号（19 项中的最后一项）。
const LEGACY_NOTE_CATEGORY_OTHER: i64 = 18;

/// 在给定事务内批量写收藏，返回真实写入条数。
/// 合并策略 last-write-wins：本地 update_time 比传入新时整条跳过，
/// 避免云端 pull / 旧导入文件静默覆盖用户已编辑、尚未推送的收藏。
fn upsert_in_tx(tx: &rusqlite::Transaction, items: &[Favorite], now: &str) -> Result<usize> {
    let mut count = 0usize;
    {
        let mut existing =
            tx.prepare("SELECT create_time, update_time FROM favorite WHERE url = ?1")?;
        let mut insert = tx.prepare(
            "INSERT OR REPLACE INTO favorite
             (url, name, description, fav_type, payload, languages, stars, forks,
              tags, category, category_name, create_time, update_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        for f in items {
            let url = f.url.trim();
            if url.is_empty() {
                continue;
            }
            // 只把 QueryReturnedNoRows 当作“不存在”，真实 DB 错误必须上抛
            let prev: Option<(String, String)> = existing
                .query_row([url], |r| Ok((r.get(0)?, r.get(1)?)))
                .map(Some)
                .or_else(|e| {
                    if e == rusqlite::Error::QueryReturnedNoRows {
                        Ok(None)
                    } else {
                        Err(e)
                    }
                })?;
            let (prev_create, prev_update) = match prev {
                Some((c, u)) => (Some(c), Some(u)),
                None => (None, None),
            };
            let create_time = if f.create_time.trim().is_empty() {
                prev_create.unwrap_or_else(|| now.to_string())
            } else {
                f.create_time.trim().to_string()
            };
            let update_time = if f.update_time.trim().is_empty() {
                now.to_string()
            } else {
                f.update_time.trim().to_string()
            };
            if let Some(local) = prev_update
                && !local.is_empty()
                && update_time < local
            {
                // 本地较新，保留本地记录
                continue;
            }
            insert.execute(rusqlite::params![
                url,
                f.name,
                f.description,
                f.fav_type,
                f.payload,
                serde_json::to_string(&f.languages).unwrap_or_else(|_| "[]".into()),
                f.stars,
                f.forks,
                serde_json::to_string(&f.tags).unwrap_or_else(|_| "[]".into()),
                f.category,
                f.category_name,
                create_time,
                update_time,
            ])?;
            count += 1;
        }
    }
    Ok(count)
}

/// UTC ISO8601（YYYY-MM-DDTHH:MM:SSZ），手写避免引入 chrono。
fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso_from_secs(secs)
}

/// Unix 秒 -> "YYYY-MM-DDTHH:MM:SSZ"（UTC）。
fn iso_from_secs(secs: u64) -> String {
    let (days, rem) = (secs / 86400, secs % 86400);
    // civil_from_days（Howard Hinnant 算法）：天数 -> 年月日
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z",
        h = rem / 3600,
        m = rem % 3600 / 60,
        s = rem % 60
    )
}

/// 文档管理已随「图库仅图片」定位移除：启动时清理历史 doc 索引行与缩略图（幂等）。
/// doc 行是早期版本扫描入库的，不清掉会持续污染去重/搜索结果。
fn purge_doc_items(conn: &Connection, dir: &Path) {
    let thumbs: Vec<String> = match conn
        .prepare("SELECT thumb FROM image_item WHERE doc = 1 AND thumb != ''")
        .and_then(|mut s| {
            s.query_map([], |r| r.get::<_, String>(0))
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
        }) {
        Ok(v) => v,
        Err(_) => return,
    };
    for t in &thumbs {
        let _ = std::fs::remove_file(dir.join("image_thumbs").join(t));
    }
    let _ = conn.execute(
        "DELETE FROM image_item_tag WHERE item_id IN (SELECT id FROM image_item WHERE doc = 1)",
        [],
    );
    let _ = conn.execute("DELETE FROM image_item WHERE doc = 1", []);
}

/// 清理孤儿图线条目:路径不被任何图库目录覆盖(目录已移除但索引残留,
/// 如旧版全盘扫描目录移除时未清干净的 /System 资源图)。
/// 与 remove_image_dir 的覆盖语义一致:无目录覆盖即不索引。缩略图与标签关联一并清理。
fn purge_orphan_image_items(conn: &Connection, dir: &Path) {
    let dirs: Vec<String> = match conn
        .prepare("SELECT path FROM image_dir")
        .and_then(|mut s| {
            s.query_map([], |r| r.get::<_, String>(0))
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
        }) {
        Ok(v) => v,
        Err(_) => return,
    };
    let items: Vec<(i64, String, String)> = match conn
        .prepare("SELECT id, path, thumb FROM image_item")
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
        }) {
        Ok(v) => v,
        Err(_) => return,
    };
    let victims: Vec<(i64, String)> = items
        .into_iter()
        .filter(|(_, p, _)| !dirs.iter().any(|d| path_under(p, d)))
        .map(|(id, _, thumb)| (id, thumb))
        .collect();
    if victims.is_empty() {
        return;
    }
    // 先删行再删文件:事务失败只是残留孤儿缩略图文件(无害),
    // 反过来会造成"行在文件丢"的破图且不会自愈(mtime 未变不重扫)
    if let Ok(tx) = conn.unchecked_transaction() {
        for (id, _) in &victims {
            let _ = tx.execute(
                "DELETE FROM image_item_tag WHERE item_id = ?1",
                rusqlite::params![id],
            );
            let _ = tx.execute(
                "DELETE FROM image_item WHERE id = ?1",
                rusqlite::params![id],
            );
        }
        let _ = tx.commit();
    }
    for (_, t) in &victims {
        if !t.is_empty() {
            let _ = std::fs::remove_file(dir.join("image_thumbs").join(t));
        }
    }
}

/// Unix 毫秒 -> ISO（旧便签 updated_at 用）。
fn iso_from_ms(ms: u64) -> String {
    iso_from_secs(ms / 1000)
}

/// 旧便签迁入收藏时的名称：取首行非空文本，最多 24 字，空则回落「便签」。
fn legacy_note_name(content: &str) -> String {
    content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(24).collect())
        .unwrap_or_else(|| "便签".into())
}

const DDL: &str = "CREATE TABLE IF NOT EXISTS notes (
    id TEXT PRIMARY KEY,
    content TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '#fef3c7',
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS clipboard (
    id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'text',
    copy_count INTEGER NOT NULL DEFAULT 1,
    sig TEXT NOT NULL DEFAULT '',
    pinned INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS shelf_item (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL DEFAULT '',
    added_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS screen_time_sample (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    app TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_screen_time_at ON screen_time_sample(at);
CREATE TABLE IF NOT EXISTS launcher (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '',
    item_type TEXT NOT NULL DEFAULT 'app',
    value TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT '#909399',
    sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS chat_message (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    tool_calls TEXT,
    tool_call_id TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS favorite (
    url TEXT PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    fav_type TEXT NOT NULL DEFAULT 'repo',
    payload TEXT NOT NULL DEFAULT '{}',
    languages TEXT NOT NULL DEFAULT '[]',
    stars INTEGER NOT NULL DEFAULT 0,
    forks INTEGER NOT NULL DEFAULT 0,
    tags TEXT NOT NULL DEFAULT '[]',
    category INTEGER NOT NULL DEFAULT 0,
    category_name TEXT NOT NULL DEFAULT '',
    create_time TEXT NOT NULL DEFAULT '',
    update_time TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS image_dir (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    full_disk INTEGER NOT NULL DEFAULT 0,
    added_at INTEGER NOT NULL DEFAULT 0,
    last_scan_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS image_item (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    dir_id INTEGER NOT NULL,
    path TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL DEFAULT '',
    ext TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    mtime INTEGER NOT NULL DEFAULT 0,
    width INTEGER NOT NULL DEFAULT 0,
    height INTEGER NOT NULL DEFAULT 0,
    taken_at INTEGER NOT NULL DEFAULT 0,
    camera TEXT NOT NULL DEFAULT '',
    lens TEXT NOT NULL DEFAULT '',
    gps_lat REAL,
    gps_lon REAL,
    orientation INTEGER NOT NULL DEFAULT 0,
    is_fav INTEGER NOT NULL DEFAULT 0,
    doc INTEGER NOT NULL DEFAULT 0,
    thumb TEXT NOT NULL DEFAULT '',
    hash TEXT NOT NULL DEFAULT '',
    phash TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_image_item_taken ON image_item(taken_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_image_item_dir ON image_item(dir_id);
CREATE INDEX IF NOT EXISTS idx_image_item_hash ON image_item(hash);
CREATE TABLE IF NOT EXISTS image_tag (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    color TEXT NOT NULL DEFAULT '',
    parent_id INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS image_item_tag (
    item_id INTEGER NOT NULL,
    tag_id INTEGER NOT NULL,
    PRIMARY KEY (item_id, tag_id)
);
CREATE TABLE IF NOT EXISTS image_saved_view (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    query TEXT NOT NULL DEFAULT '{}',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS doc_dir (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    added_at INTEGER NOT NULL DEFAULT 0,
    last_scan_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS doc_item (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    dir_id INTEGER NOT NULL,
    path TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL DEFAULT '',
    ext TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    mtime INTEGER NOT NULL DEFAULT 0,
    added_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_doc_item_dir ON doc_item(dir_id);
CREATE INDEX IF NOT EXISTS idx_doc_item_name ON doc_item(name);
CREATE TABLE IF NOT EXISTS http_saved (
    id TEXT PRIMARY KEY,
    group_name TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL DEFAULT '',
    spec TEXT NOT NULL DEFAULT '{}',
    sort INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    create_time TEXT NOT NULL DEFAULT '',
    update_time TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_http_saved_group ON http_saved(group_name, sort);
CREATE TABLE IF NOT EXISTS http_history (
    id TEXT PRIMARY KEY,
    method TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    spec TEXT NOT NULL DEFAULT '{}',
    status INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    create_time TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_http_history_time ON http_history(create_time);
CREATE TABLE IF NOT EXISTS http_env (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    vars TEXT NOT NULL DEFAULT '[]',
    is_active INTEGER NOT NULL DEFAULT 0,
    sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS http_response (
    id TEXT PRIMARY KEY,
    spec_key TEXT NOT NULL DEFAULT '',
    method TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    status INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    content_type TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    create_time TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_http_response_key ON http_response(spec_key, create_time);
CREATE TABLE IF NOT EXISTS title_vector (
    kind TEXT NOT NULL,
    item_id INTEGER NOT NULL,
    dims INTEGER NOT NULL,
    vec BLOB NOT NULL,
    embed_model TEXT NOT NULL,
    title_hash TEXT NOT NULL,
    PRIMARY KEY (kind, item_id)
);
CREATE INDEX IF NOT EXISTS idx_title_vector_model ON title_vector(embed_model);
CREATE TABLE IF NOT EXISTS metric_sample (
    ts_ms INTEGER PRIMARY KEY,
    cpu REAL NOT NULL,
    mem_used INTEGER NOT NULL,
    mem_total INTEGER NOT NULL,
    net_up INTEGER NOT NULL,
    net_down INTEGER NOT NULL,
    cpu_temp REAL,
    fan_rpm INTEGER,
    top_apps TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS password_entry (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'website',
    category TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    username TEXT NOT NULL DEFAULT '',
    password_enc TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    extra TEXT NOT NULL DEFAULT '',
    secret_fields_enc TEXT NOT NULL DEFAULT '',
    favorite INTEGER NOT NULL DEFAULT 0,
    create_time TEXT NOT NULL DEFAULT '',
    update_time TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_password_entry_cat ON password_entry(category);
CREATE TABLE IF NOT EXISTS schedule_entry (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]',
    start_at INTEGER NOT NULL DEFAULT 0,
    end_at INTEGER,
    all_day INTEGER NOT NULL DEFAULT 0,
    remind_before_min INTEGER,
    reminded_at INTEGER,
    end_reminded_at INTEGER,
    status TEXT NOT NULL DEFAULT 'todo',
    created_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_schedule_entry_start ON schedule_entry(start_at);
CREATE INDEX IF NOT EXISTS idx_schedule_entry_status ON schedule_entry(status);
CREATE TABLE IF NOT EXISTS schedule_subtask (
    id TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    done INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_schedule_subtask_schedule ON schedule_subtask(schedule_id);";

/// 本地存储：SQLite（WAL），打开时建表并按需迁移旧 JSON 数据。
pub struct Store {
    /// crate 内模块共享(gallery.rs 等同 crate impl 也需访问)
    pub(crate) conn: Connection,
}

impl Store {
    /// 打开（或创建）`dir/deskpet.db`。
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let conn = Connection::open(dir.join(DB_FILE))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(DDL)?;
        // 旧表无 kind 列时补加（ALTER TABLE ADD COLUMN 幂等性：列已存在则报错，忽略）
        let _ = conn.execute(
            "ALTER TABLE clipboard ADD COLUMN kind TEXT NOT NULL DEFAULT 'text'",
            [],
        );
        // 旧表无 copy_count 列时补加（同上，幂等）
        let _ = conn.execute(
            "ALTER TABLE clipboard ADD COLUMN copy_count INTEGER NOT NULL DEFAULT 1",
            [],
        );
        // 旧表无 sig 列时补加（同上，幂等；图片内容签名）
        let _ = conn.execute(
            "ALTER TABLE clipboard ADD COLUMN sig TEXT NOT NULL DEFAULT ''",
            [],
        );
        // 旧表无 pinned 列时补加（同上，幂等；剪贴板置顶）
        let _ = conn.execute(
            "ALTER TABLE clipboard ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // 旧 chat_message 表无工具调用列时补加（同上，幂等；AI 工具调用持久化）
        let _ = conn.execute("ALTER TABLE chat_message ADD COLUMN tool_calls TEXT", []);
        let _ = conn.execute("ALTER TABLE chat_message ADD COLUMN tool_call_id TEXT", []);
        // 旧 http_saved 表无 pinned 列时补加（同上，幂等；接口请求置顶）
        let _ = conn.execute(
            "ALTER TABLE http_saved ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // 旧 launcher 表无置顶/使用统计列时补加（同上，幂等；启动器置顶与频率排序）
        let _ = conn.execute(
            "ALTER TABLE launcher ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE launcher ADD COLUMN launch_count INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE launcher ADD COLUMN last_launched_at INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // 旧 password_entry 表无多类型列时补加（同上，幂等；存量行 kind 归 website）
        let _ = conn.execute(
            "ALTER TABLE password_entry ADD COLUMN kind TEXT NOT NULL DEFAULT 'website'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE password_entry ADD COLUMN extra TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE password_entry ADD COLUMN secret_fields_enc TEXT NOT NULL DEFAULT ''",
            [],
        );
        // 旧 schedule_entry 表无 tags 列时补加（存量行 tags 归空数组）
        let _ = conn.execute(
            "ALTER TABLE schedule_entry ADD COLUMN tags TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        // 旧日程表无结束提醒状态时补加；存量日程尚未发送结束提醒
        let _ = conn.execute(
            "ALTER TABLE schedule_entry ADD COLUMN end_reminded_at INTEGER",
            [],
        );
        // 旧 image_item 表无 phash 列时补加（存量行 phash 归空串）
        let _ = conn.execute(
            "ALTER TABLE image_item ADD COLUMN phash TEXT NOT NULL DEFAULT ''",
            [],
        );
        // 旧 image_item 表无镜头/GPS/方向列时补加（库存量归空/NULL/0）
        let _ = conn.execute(
            "ALTER TABLE image_item ADD COLUMN lens TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute("ALTER TABLE image_item ADD COLUMN gps_lat REAL", []);
        let _ = conn.execute("ALTER TABLE image_item ADD COLUMN gps_lon REAL", []);
        let _ = conn.execute(
            "ALTER TABLE image_item ADD COLUMN orientation INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // 旧 image_tag 表无 parent_id 列时补加（存量标签归根，parent_id = 0）
        let _ = conn.execute(
            "ALTER TABLE image_tag ADD COLUMN parent_id INTEGER NOT NULL DEFAULT 0",
            [],
        );
        migrate_json(&conn, dir)?;
        purge_doc_items(&conn, dir);
        purge_orphan_image_items(&conn, dir);
        // 便签功能并入收藏：启动即把 legacy notes 表迁入 favorite（幂等）
        let store = Self { conn };
        store.migrate_legacy_notes()?;
        Ok(store)
    }

    /// 旧便签数据（迁移数据源，便签功能已并入收藏）。
    pub fn get_notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, content, color, updated_at FROM notes ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| {
            Ok(Note {
                id: row.get(0)?,
                content: row.get(1)?,
                color: row.get(2)?,
                updated_at: row.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 旧便签模块退役（并入收藏便签）：一次性迁移 legacy notes 表 -> favorite。
    /// - url = stash://note/<id>（与 stash 扩展删除约定一致）
    /// - fav_type = note，正文/颜色载入 payload.content / payload.color
    /// - 迁移成功后清空 notes 表 -> 幂等，重复调用返回 0
    pub fn migrate_legacy_notes(&self) -> Result<u64> {
        let notes = self.get_notes()?;
        if notes.is_empty() {
            return Ok(0);
        }
        let items = notes
            .iter()
            .map(|n| Favorite {
                url: format!("stash://note/{}", n.id),
                name: legacy_note_name(&n.content),
                description: String::new(),
                fav_type: "note".into(),
                payload: serde_json::json!({ "content": n.content, "color": n.color }).to_string(),
                languages: vec![],
                stars: 0,
                forks: 0,
                tags: vec![],
                category: LEGACY_NOTE_CATEGORY_OTHER,
                category_name: "其他".into(),
                create_time: iso_from_ms(n.updated_at),
                update_time: iso_from_ms(n.updated_at),
            })
            .collect::<Vec<_>>();
        // 写入与清空旧表在同一个事务里提交，避免两提交点之间的“半迁移”窗口
        let tx = self.conn.unchecked_transaction()?;
        let migrated = upsert_in_tx(&tx, &items, &iso_now())? as u64;
        tx.execute("DELETE FROM notes", [])?;
        tx.commit()?;
        Ok(migrated)
    }

    /// 剪贴板历史（置顶在前，其余按更新时间倒序）。
    pub fn get_clipboard(&self) -> Result<Vec<ClipEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text, kind, copy_count, sig, pinned, updated_at FROM clipboard
             ORDER BY pinned DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ClipEntry {
                id: row.get(0)?,
                text: row.get(1)?,
                kind: row.get(2)?,
                copy_count: row.get::<_, i64>(3)? as u32,
                sig: row.get(4)?,
                pinned: row.get::<_, i64>(5)? != 0,
                updated_at: row.get::<_, i64>(6)? as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 全量替换剪贴板历史快照。
    pub fn save_clipboard(&self, entries: &[ClipEntry]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM clipboard", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO clipboard (id, text, kind, copy_count, sig, pinned, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for e in entries {
                stmt.execute(rusqlite::params![
                    e.id,
                    e.text,
                    e.kind,
                    e.copy_count,
                    e.sig,
                    e.pinned as i64,
                    e.updated_at as i64
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /* ---------------- 文件暂存架 ---------------- */

    /// 暂存架条目（新 → 旧）。
    pub fn list_shelf(&self) -> Result<Vec<ShelfItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, name, added_at FROM shelf_item ORDER BY added_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ShelfItem {
                id: row.get(0)?,
                path: row.get(1)?,
                name: row.get(2)?,
                added_at: row.get::<_, i64>(3)?.max(0) as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 加入暂存架（同路径幂等，不移动原文件）。
    pub fn add_shelf_item(&self, path: &str, name: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO shelf_item (path, name, added_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![path, name, now_ms() as i64],
        )?;
        Ok(())
    }

    pub fn remove_shelf_item(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM shelf_item WHERE id = ?1",
            rusqlite::params![id],
        )?;
        Ok(())
    }

    pub fn clear_shelf(&self) -> Result<()> {
        self.conn.execute("DELETE FROM shelf_item", [])?;
        Ok(())
    }

    /* ---------------- 屏幕使用时间（前台应用采样） ---------------- */

    /// 记录一次前台应用采样（at 为 Unix 秒，每条代表一个采样间隔）。
    pub fn add_screen_time_sample(&self, app: &str, at_secs: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO screen_time_sample (app, at) VALUES (?1, ?2)",
            rusqlite::params![app, at_secs],
        )?;
        Ok(())
    }

    /// 指定时间之后的采样（app, at 秒），按时间升序。
    pub fn list_screen_time_samples(&self, since_secs: i64) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT app, at FROM screen_time_sample WHERE at >= ?1 ORDER BY at")?;
        let rows = stmt.query_map([since_secs], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 清理早于 before_secs 的采样。
    pub fn prune_screen_time(&self, before_secs: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM screen_time_sample WHERE at < ?1",
            [before_secs],
        )?;
        Ok(())
    }

    pub fn clear_screen_time(&self) -> Result<()> {
        self.conn.execute("DELETE FROM screen_time_sample", [])?;
        Ok(())
    }

    /// 全部收藏（新 → 旧；create_time 为 ISO 字符串排序）。
    pub fn get_favorites(&self) -> Result<Vec<Favorite>> {
        let mut stmt = self.conn.prepare(
            "SELECT url, name, description, fav_type, payload, languages, stars, forks,
                    tags, category, category_name, create_time, update_time
             FROM favorite
             ORDER BY create_time DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let langs: String = row.get(5)?;
            let tags: String = row.get(8)?;
            Ok(Favorite {
                url: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                fav_type: row.get(3)?,
                payload: row.get(4)?,
                languages: serde_json::from_str(&langs).unwrap_or_default(),
                stars: row.get(6)?,
                forks: row.get(7)?,
                tags: serde_json::from_str(&tags).unwrap_or_default(),
                category: row.get(9)?,
                category_name: row.get(10)?,
                create_time: row.get(11)?,
                update_time: row.get(12)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 批量 upsert 收藏（url 主键查重），返回实际入库条数。
    /// 合并（导入 / 云拉取）时保留已有 create_time；update_time 为空补当前。
    pub fn upsert_favorites(&self, items: &[Favorite]) -> Result<usize> {
        let now = iso_now();
        let tx = self.conn.unchecked_transaction()?;
        let count = upsert_in_tx(&tx, items, &now)?;
        tx.commit()?;
        Ok(count)
    }

    /// 批量删除收藏（按 url）。
    pub fn delete_favorites(&self, urls: &[String]) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut count = 0usize;
        {
            let mut stmt = tx.prepare("DELETE FROM favorite WHERE url = ?1")?;
            for url in urls {
                count += stmt.execute([url])?;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// 清空全部收藏。
    pub fn clear_favorites(&self) -> Result<()> {
        self.conn.execute("DELETE FROM favorite", [])?;
        Ok(())
    }

    /// 全部启动器条目（按保存顺序）。
    pub fn get_launcher(&self) -> Result<LauncherConfig> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, icon, item_type, value, color, pinned, launch_count, last_launched_at
             FROM launcher ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LauncherItem {
                id: row.get(0)?,
                name: row.get(1)?,
                icon: row.get(2)?,
                item_type: row.get(3)?,
                value: row.get(4)?,
                color: row.get(5)?,
                pinned: row.get::<_, i64>(6)? != 0,
                launch_count: row.get::<_, i64>(7)? as u32,
                last_launched_at: row.get::<_, i64>(8)? as u64,
            })
        })?;
        Ok(LauncherConfig {
            items: rows.filter_map(|r| r.ok()).collect(),
        })
    }

    /// 全量替换启动器条目。
    pub fn save_launcher(&self, items: &[LauncherItem]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM launcher", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO launcher (id, name, icon, item_type, value, color, sort_order, pinned, launch_count, last_launched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for (i, item) in items.iter().enumerate() {
                stmt.execute(rusqlite::params![
                    item.id,
                    item.name,
                    item.icon,
                    item.item_type,
                    item.value,
                    item.color,
                    i as i64,
                    item.pinned as i64,
                    item.launch_count as i64,
                    item.last_launched_at as i64
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 全部聊天消息（按写入顺序）。
    pub fn list_chat_messages(&self) -> Result<Vec<ChatEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, role, content, tool_calls, tool_call_id, created_at FROM chat_message ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ChatEntry {
                id: row.get(0)?,
                role: row.get(1)?,
                content: row.get(2)?,
                tool_calls: row.get(3)?,
                tool_call_id: row.get(4)?,
                created_at: row.get::<_, i64>(5)? as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 追加一条聊天消息，返回带 id 的完整记录。
    /// assistant 工具轮携带 `tool_calls`（JSON），tool 结果消息携带 `tool_call_id`。
    pub fn add_chat_message(
        &self,
        role: &str,
        content: &str,
        tool_calls: Option<&str>,
        tool_call_id: Option<&str>,
    ) -> Result<ChatEntry> {
        let created_at = now_ms();
        self.conn.execute(
            "INSERT INTO chat_message (role, content, tool_calls, tool_call_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![role, content, tool_calls, tool_call_id, created_at as i64],
        )?;
        Ok(ChatEntry {
            id: self.conn.last_insert_rowid(),
            role: role.to_string(),
            content: content.to_string(),
            tool_calls: tool_calls.map(|s| s.to_string()),
            tool_call_id: tool_call_id.map(|s| s.to_string()),
            created_at,
        })
    }

    /// 删除一条聊天消息。
    pub fn delete_chat_message(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM chat_message WHERE id = ?1", [id])?;
        Ok(())
    }

    /// 删除指定 id 及其之后的所有聊天消息（含该条），返回删除条数。
    /// 用于「重新执行」：截断某条用户消息起的会话后重新发送。
    pub fn delete_chat_messages_from(&self, id: i64) -> Result<usize> {
        let n = self
            .conn
            .execute("DELETE FROM chat_message WHERE id >= ?1", [id])?;
        Ok(n)
    }

    /// 清空全部聊天消息。
    pub fn clear_chat_messages(&self) -> Result<()> {
        self.conn.execute("DELETE FROM chat_message", [])?;
        Ok(())
    }

    /// 迁移旧 settings.json 中的聊天历史（仅当表为空时导入），返回导入条数。
    pub fn migrate_chat_messages(
        &self,
        messages: &[crate::settings::ChatMessage],
    ) -> Result<usize> {
        if messages.is_empty() {
            return Ok(0);
        }
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM chat_message", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO chat_message (role, content, created_at) VALUES (?1, ?2, ?3)",
            )?;
            for m in messages {
                stmt.execute(rusqlite::params![m.role, m.content, now_ms() as i64])?;
            }
        }
        tx.commit()?;
        Ok(messages.len())
    }

    /* ---------- 接口请求：收藏与历史 ---------- */

    /// 全部接口收藏（置顶在前，其后默认分组在前、组内按 sort 升序、新更新在前）。
    pub fn list_http_saved(&self) -> Result<Vec<HttpSaved>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, group_name, name, spec, sort, pinned, create_time, update_time
             FROM http_saved
             ORDER BY pinned DESC, (group_name = '') DESC, group_name ASC, sort ASC, update_time DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(HttpSaved {
                id: row.get(0)?,
                group_name: row.get(1)?,
                name: row.get(2)?,
                spec: row.get(3)?,
                sort: row.get(4)?,
                pinned: row.get::<_, i64>(5)? != 0,
                create_time: row.get(6)?,
                update_time: row.get(7)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增或更新接口收藏（id 主键查重）；时间缺省时补当前，返回受影响条数。
    pub fn upsert_http_saved(&self, item: &HttpSaved) -> Result<usize> {
        let now = iso_now();
        let create_time = if item.create_time.trim().is_empty() {
            &now
        } else {
            &item.create_time
        };
        let update_time = if item.update_time.trim().is_empty() {
            &now
        } else {
            &item.update_time
        };
        let count = self.conn.execute(
            "INSERT INTO http_saved (id, group_name, name, spec, sort, pinned, create_time, update_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                group_name = excluded.group_name,
                name = excluded.name,
                spec = excluded.spec,
                sort = excluded.sort,
                pinned = excluded.pinned,
                update_time = excluded.update_time",
            rusqlite::params![
                item.id,
                item.group_name,
                item.name,
                item.spec,
                item.sort,
                item.pinned,
                create_time,
                update_time
            ],
        )?;
        Ok(count)
    }

    /// 删除接口收藏（按 id），返回受影响条数。
    pub fn delete_http_saved(&self, id: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM http_saved WHERE id = ?1", [id])?)
    }

    /// 重命名集合（整组迁移），返回受影响条数。
    pub fn rename_http_group(&self, old: &str, new: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE http_saved SET group_name = ?2, update_time = ?3 WHERE group_name = ?1",
            rusqlite::params![old, new, iso_now()],
        )?)
    }

    /// 删除集合（连同其中收藏），返回受影响条数。
    pub fn delete_http_group(&self, group: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM http_saved WHERE group_name = ?1", [group])?)
    }

    /// 最近请求历史（新 → 旧，上限 `limit` 条）。
    pub fn list_http_history(&self, limit: usize) -> Result<Vec<HttpHistory>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, method, url, spec, status, duration_ms, create_time
             FROM http_history
             ORDER BY create_time DESC, rowid DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            Ok(HttpHistory {
                id: row.get(0)?,
                method: row.get(1)?,
                url: row.get(2)?,
                spec: row.get(3)?,
                status: row.get(4)?,
                duration_ms: row.get(5)?,
                create_time: row.get(6)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 记录一次请求：同 method+url+spec 先删旧条目再插入（去重置顶），
    /// 并裁剪至 `HTTP_HISTORY_CAP` 条。失败请求（status=0）同样记录。
    pub fn record_http_history(&self, item: &HttpHistory) -> Result<()> {
        let now = iso_now();
        let create_time = if item.create_time.trim().is_empty() {
            &now
        } else {
            &item.create_time
        };
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM http_history WHERE method = ?1 AND url = ?2 AND spec = ?3",
            rusqlite::params![item.method, item.url, item.spec],
        )?;
        tx.execute(
            "INSERT INTO http_history (id, method, url, spec, status, duration_ms, create_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                item.id,
                item.method,
                item.url,
                item.spec,
                item.status,
                item.duration_ms,
                create_time
            ],
        )?;
        // 裁剪：按 create_time 保留最新 CAP 条
        tx.execute(
            "DELETE FROM http_history WHERE id NOT IN (
                SELECT id FROM http_history ORDER BY create_time DESC, rowid DESC LIMIT ?1
            )",
            [HTTP_HISTORY_CAP as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 清空请求历史。
    pub fn clear_http_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM http_history", [])?;
        Ok(())
    }

    /* ---------- 接口请求：环境变量 ---------- */

    /// 全部环境（启用环境在前，其余按 sort 升序）。
    pub fn list_http_envs(&self) -> Result<Vec<HttpEnv>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, vars, is_active, sort FROM http_env
             ORDER BY is_active DESC, sort ASC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(HttpEnv {
                id: row.get(0)?,
                name: row.get(1)?,
                vars: row.get(2)?,
                is_active: row.get::<_, i64>(3)? != 0,
                sort: row.get(4)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增或更新环境；置为 active 时清除其他环境的 active 标记。
    pub fn upsert_http_env(&self, item: &HttpEnv) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if item.is_active {
            tx.execute("UPDATE http_env SET is_active = 0 WHERE is_active = 1", [])?;
        }
        tx.execute(
            "INSERT INTO http_env (id, name, vars, is_active, sort)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                vars = excluded.vars,
                is_active = excluded.is_active,
                sort = excluded.sort",
            rusqlite::params![item.id, item.name, item.vars, item.is_active, item.sort],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 删除环境。
    pub fn delete_http_env(&self, id: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM http_env WHERE id = ?1", [id])?)
    }

    /// 切换启用环境（None 表示不启用任何环境）。
    pub fn set_active_http_env(&self, id: Option<&str>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE http_env SET is_active = 0 WHERE is_active = 1", [])?;
        if let Some(id) = id {
            tx.execute("UPDATE http_env SET is_active = 1 WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 当前启用环境（若无返回 None）。
    pub fn active_http_env(&self) -> Result<Option<HttpEnv>> {
        Ok(self.list_http_envs()?.into_iter().find(|e| e.is_active))
    }

    /* ---------- 接口请求：响应历史 ---------- */

    /// 某请求键下的响应历史（新 → 旧）。
    pub fn list_http_responses(&self, spec_key: &str, limit: usize) -> Result<Vec<HttpRespRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, spec_key, method, url, status, duration_ms, content_type, body, create_time
             FROM http_response
             WHERE spec_key = ?1
             ORDER BY create_time DESC, rowid DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![spec_key, limit as i64], |row| {
            Ok(HttpRespRecord {
                id: row.get(0)?,
                spec_key: row.get(1)?,
                method: row.get(2)?,
                url: row.get(3)?,
                status: row.get(4)?,
                duration_ms: row.get(5)?,
                content_type: row.get(6)?,
                body: row.get(7)?,
                create_time: row.get(8)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 记录一条响应历史；同 spec_key 超出上限时裁剪最旧记录。
    pub fn record_http_response(&self, item: &HttpRespRecord) -> Result<()> {
        let now = iso_now();
        let create_time = if item.create_time.trim().is_empty() {
            &now
        } else {
            &item.create_time
        };
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO http_response (id, spec_key, method, url, status, duration_ms, content_type, body, create_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                item.id,
                item.spec_key,
                item.method,
                item.url,
                item.status,
                item.duration_ms,
                item.content_type,
                item.body,
                create_time
            ],
        )?;
        tx.execute(
            "DELETE FROM http_response WHERE spec_key = ?1 AND id NOT IN (
                SELECT id FROM http_response WHERE spec_key = ?1
                ORDER BY create_time DESC, rowid DESC LIMIT ?2
            )",
            rusqlite::params![item.spec_key, HTTP_RESPONSE_CAP as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 清空响应历史（None = 全部；Some = 指定请求键）。
    pub fn clear_http_responses(&self, spec_key: Option<&str>) -> Result<usize> {
        let count = match spec_key {
            Some(key) => self
                .conn
                .execute("DELETE FROM http_response WHERE spec_key = ?1", [key])?,
            None => self.conn.execute("DELETE FROM http_response", [])?,
        };
        Ok(count)
    }

    /* ---------- 密码保险箱（store 层只读写密文，不感知密钥） ---------- */

    // 全部密码条目（收藏在前，其余按更新时间新 → 旧）。
    // ── 日程 ─────────────────────────────────────────────────────

    /// 列出日程（可按时间范围过滤；范围按 start_at 命中 [range_start, range_end)）。
    pub fn list_schedule_entries(
        &self,
        range_start: Option<i64>,
        range_end: Option<i64>,
    ) -> Result<Vec<ScheduleEntry>> {
        let (sql, params): (&str, Vec<rusqlite::types::Value>) = match (range_start, range_end) {
            (Some(s), Some(e)) => (
                "SELECT id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at,
                       (SELECT COUNT(*) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (SELECT COALESCE(SUM(done), 0) FROM schedule_subtask WHERE schedule_id = schedule_entry.id)
                 FROM schedule_entry WHERE start_at >= ?1 AND start_at < ?2 ORDER BY start_at ASC, created_at ASC",
                vec![s.into(), e.into()],
            ),
            (Some(s), None) => (
                "SELECT id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at,
                       (SELECT COUNT(*) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (SELECT COALESCE(SUM(done), 0) FROM schedule_subtask WHERE schedule_id = schedule_entry.id)
                 FROM schedule_entry WHERE start_at >= ?1 ORDER BY start_at ASC, created_at ASC",
                vec![s.into()],
            ),
            (None, Some(e)) => (
                "SELECT id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at,
                       (SELECT COUNT(*) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (SELECT COALESCE(SUM(done), 0) FROM schedule_subtask WHERE schedule_id = schedule_entry.id)
                 FROM schedule_entry WHERE start_at < ?1 ORDER BY start_at ASC, created_at ASC",
                vec![e.into()],
            ),
            (None, None) => (
                "SELECT id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at,
                       (SELECT COUNT(*) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (SELECT COALESCE(SUM(done), 0) FROM schedule_subtask WHERE schedule_id = schedule_entry.id)
                 FROM schedule_entry ORDER BY start_at ASC, created_at ASC",
                vec![],
            ),
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |row| {
            Ok(ScheduleEntry {
                id: row.get(0)?,
                title: row.get(1)?,
                note: row.get(2)?,
                tags: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
                start_at: row.get(4)?,
                end_at: row.get(5)?,
                all_day: row.get::<_, i64>(6)? != 0,
                remind_before_min: row.get(7)?,
                reminded_at: row.get(8)?,
                end_reminded_at: row.get(9)?,
                status: row.get(10)?,
                created_at: row.get(11)?,
                updated_at: row.get(12)?,
                subtask_count: row.get(13)?,
                subtask_done_count: row.get(14)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增或更新日程（id 主键）。
    pub fn upsert_schedule_entry(&self, item: &ScheduleEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO schedule_entry
             (id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
               title=excluded.title,
               note=excluded.note,
               tags=excluded.tags,
               start_at=excluded.start_at,
               end_at=excluded.end_at,
               all_day=excluded.all_day,
               remind_before_min=excluded.remind_before_min,
               reminded_at=excluded.reminded_at,
               end_reminded_at=excluded.end_reminded_at,
               status=excluded.status,
               updated_at=excluded.updated_at",
            rusqlite::params![
                item.id,
                item.title,
                item.note,
                serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".into()),
                item.start_at,
                item.end_at,
                if item.all_day { 1i64 } else { 0i64 },
                item.remind_before_min,
                item.reminded_at,
                item.end_reminded_at,
                item.status,
                item.created_at,
                item.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 删除日程（级联删除其子任务）。
    pub fn delete_schedule_entry(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM schedule_subtask WHERE schedule_id = ?1", [id])?;
        self.conn
            .execute("DELETE FROM schedule_entry WHERE id = ?1", [id])?;
        Ok(())
    }

    /// 更新日程状态（todo/done/cancelled）。
    pub fn mark_schedule_status(&self, id: &str, status: &str, updated_at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE schedule_entry SET status = ?1, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![status, updated_at, id],
        )?;
        Ok(())
    }

    /// 查询到期且未提醒的待办日程；开始与结束提醒使用同一个提前时间，状态彼此独立。
    pub fn list_due_schedule_reminders(&self, now_ms: i64) -> Result<Vec<DueScheduleReminder>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, note, tags, start_at, end_at, all_day, remind_before_min, reminded_at, end_reminded_at, status, created_at, updated_at,
                       (SELECT COUNT(*) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (SELECT COALESCE(SUM(done), 0) FROM schedule_subtask WHERE schedule_id = schedule_entry.id),
                       (remind_before_min IS NOT NULL AND reminded_at IS NULL AND (start_at - remind_before_min * 60000) <= ?1),
                       (all_day = 0 AND end_at IS NOT NULL AND remind_before_min IS NOT NULL AND end_reminded_at IS NULL AND end_at > ?1 AND (end_at - remind_before_min * 60000) <= ?1)
             FROM schedule_entry
             WHERE status = 'todo'
               AND ((remind_before_min IS NOT NULL AND reminded_at IS NULL AND (start_at - remind_before_min * 60000) <= ?1)
                    OR (all_day = 0 AND end_at IS NOT NULL AND remind_before_min IS NOT NULL AND end_reminded_at IS NULL AND end_at > ?1 AND (end_at - remind_before_min * 60000) <= ?1))
             ORDER BY start_at ASC",
        )?;
        let rows = stmt.query_map([now_ms], |row| {
            Ok((
                ScheduleEntry {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    note: row.get(2)?,
                    tags: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
                    start_at: row.get(4)?,
                    end_at: row.get(5)?,
                    all_day: row.get::<_, i64>(6)? != 0,
                    remind_before_min: row.get(7)?,
                    reminded_at: row.get(8)?,
                    end_reminded_at: row.get(9)?,
                    status: row.get(10)?,
                    created_at: row.get(11)?,
                    updated_at: row.get(12)?,
                    subtask_count: row.get(13)?,
                    subtask_done_count: row.get(14)?,
                },
                row.get::<_, bool>(15)?,
                row.get::<_, bool>(16)?,
            ))
        })?;
        let mut due = Vec::new();
        for row in rows {
            let (schedule, start_due, end_due) = row?;
            if start_due {
                due.push(DueScheduleReminder {
                    schedule: schedule.clone(),
                    reminder_kind: "start".into(),
                });
            }
            if end_due {
                due.push(DueScheduleReminder {
                    schedule,
                    reminder_kind: "end".into(),
                });
            }
        }
        Ok(due)
    }

    /// 按提醒类型独立标记，避免开始提醒抑制结束前提醒。
    pub fn mark_schedule_reminded(
        &self,
        id: &str,
        reminder_kind: &str,
        reminded_at: i64,
    ) -> Result<()> {
        let column = match reminder_kind {
            "start" => "reminded_at",
            "end" => "end_reminded_at",
            _ => return Err(crate::StoreError::Other("invalid reminder kind".into())),
        };
        let sql = format!("UPDATE schedule_entry SET {column} = ?1, updated_at = ?1 WHERE id = ?2");
        self.conn
            .execute(&sql, rusqlite::params![reminded_at, id])?;
        Ok(())
    }
    /* ---------- 日程子任务（kanri 式 Card.tasks） ---------- */

    /// 列出某日程的子任务（按 sort_order, created_at）。
    pub fn list_schedule_subtasks(&self, schedule_id: &str) -> Result<Vec<ScheduleSubtask>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, schedule_id, name, done, sort_order, created_at
             FROM schedule_subtask WHERE schedule_id = ?1 ORDER BY sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([schedule_id], |row| {
            Ok(ScheduleSubtask {
                id: row.get(0)?,
                schedule_id: row.get(1)?,
                name: row.get(2)?,
                done: row.get::<_, i64>(3)? != 0,
                sort_order: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 列出全部日程的子任务（跨日程场景，如快速搜索按子任务名称匹配）。
    pub fn list_all_schedule_subtasks(&self) -> Result<Vec<ScheduleSubtask>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, schedule_id, name, done, sort_order, created_at
             FROM schedule_subtask ORDER BY schedule_id ASC, sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ScheduleSubtask {
                id: row.get(0)?,
                schedule_id: row.get(1)?,
                name: row.get(2)?,
                done: row.get::<_, i64>(3)? != 0,
                sort_order: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增子任务（sort_order 取当前最大值 + 1）。
    pub fn add_schedule_subtask(
        &self,
        schedule_id: &str,
        name: &str,
        created_at: i64,
    ) -> Result<ScheduleSubtask> {
        let max_order: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) FROM schedule_subtask WHERE schedule_id = ?1",
                [schedule_id],
                |r| r.get(0),
            )
            .unwrap_or(-1);
        let id = format!("sst-{}", uuid::Uuid::new_v4());
        self.conn.execute(
            "INSERT INTO schedule_subtask (id, schedule_id, name, done, sort_order, created_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            rusqlite::params![id, schedule_id, name, max_order + 1, created_at],
        )?;
        Ok(ScheduleSubtask {
            id,
            schedule_id: schedule_id.to_string(),
            name: name.to_string(),
            done: false,
            sort_order: max_order + 1,
            created_at,
        })
    }

    /// 更新子任务（名称 / 完成态）。
    pub fn update_schedule_subtask(
        &self,
        id: &str,
        name: Option<&str>,
        done: Option<bool>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE schedule_subtask SET name = COALESCE(?1, name), done = COALESCE(?2, done) WHERE id = ?3",
            rusqlite::params![name, done.map(|d| if d { 1i64 } else { 0i64 }), id],
        )?;
        Ok(())
    }

    /// 备份恢复用：按原样写回子任务（含完成态与顺序）。
    pub fn upsert_schedule_subtask(&self, item: &ScheduleSubtask) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO schedule_subtask
             (id, schedule_id, name, done, sort_order, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                item.id,
                item.schedule_id,
                item.name,
                item.done as i64,
                item.sort_order,
                item.created_at
            ],
        )?;
        Ok(())
    }

    /// 删除子任务。
    pub fn delete_schedule_subtask(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM schedule_subtask WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn list_password_entries(&self) -> Result<Vec<PasswordEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, category, title, username, password_enc, url, notes, extra,
                    secret_fields_enc, favorite, create_time, update_time
             FROM password_entry
             ORDER BY favorite DESC, update_time DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PasswordEntry {
                id: row.get(0)?,
                kind: row.get(1)?,
                category: row.get(2)?,
                title: row.get(3)?,
                username: row.get(4)?,
                password_enc: row.get(5)?,
                url: row.get(6)?,
                notes: row.get(7)?,
                extra: row.get(8)?,
                secret_fields_enc: row.get(9)?,
                favorite: row.get::<_, i64>(10)? != 0,
                create_time: row.get(11)?,
                update_time: row.get(12)?,
                password: String::new(),
                secrets: std::collections::BTreeMap::new(),
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增或更新密码条目（id 空则生成；时间缺省补当前），返回落库条目。
    pub fn upsert_password_entry(&self, item: &PasswordEntry) -> Result<PasswordEntry> {
        let mut saved = item.clone();
        if saved.id.trim().is_empty() {
            saved.id = format!("p-{}", uuid::Uuid::new_v4());
        }
        let now = iso_now();
        let create_time = if saved.create_time.trim().is_empty() {
            now.clone()
        } else {
            saved.create_time.clone()
        };
        let update_time = if saved.update_time.trim().is_empty() {
            now.clone()
        } else {
            saved.update_time.clone()
        };
        self.conn.execute(
            "INSERT INTO password_entry (id, kind, category, title, username, password_enc,
                                         url, notes, extra, secret_fields_enc, favorite,
                                         create_time, update_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                kind = excluded.kind,
                category = excluded.category,
                title = excluded.title,
                username = excluded.username,
                password_enc = excluded.password_enc,
                url = excluded.url,
                notes = excluded.notes,
                extra = excluded.extra,
                secret_fields_enc = excluded.secret_fields_enc,
                favorite = excluded.favorite,
                update_time = excluded.update_time",
            rusqlite::params![
                saved.id,
                saved.kind,
                saved.category,
                saved.title,
                saved.username,
                saved.password_enc,
                saved.url,
                saved.notes,
                saved.extra,
                saved.secret_fields_enc,
                saved.favorite,
                create_time,
                update_time
            ],
        )?;
        saved.create_time = create_time;
        saved.update_time = update_time;
        Ok(saved)
    }

    /// 批量导入密码条目（INSERT OR REPLACE，id 空则生成），事务一次提交，返回条数。
    pub fn upsert_password_entries_batch(&self, items: &[PasswordEntry]) -> Result<usize> {
        if items.is_empty() {
            return Ok(0);
        }
        let now = iso_now();
        let tx = self.conn.unchecked_transaction()?;
        let mut count = 0usize;
        for item in items {
            let id = if item.id.trim().is_empty() {
                format!("p-{}", uuid::Uuid::new_v4())
            } else {
                item.id.clone()
            };
            let create_time = if item.create_time.trim().is_empty() {
                now.clone()
            } else {
                item.create_time.clone()
            };
            let update_time = if item.update_time.trim().is_empty() {
                now.clone()
            } else {
                item.update_time.clone()
            };
            tx.execute(
                "INSERT OR REPLACE INTO password_entry (id, kind, category, title, username,
                                                        password_enc, url, notes, extra,
                                                        secret_fields_enc, favorite,
                                                        create_time, update_time)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                rusqlite::params![
                    id,
                    item.kind,
                    item.category,
                    item.title,
                    item.username,
                    item.password_enc,
                    item.url,
                    item.notes,
                    item.extra,
                    item.secret_fields_enc,
                    item.favorite,
                    create_time,
                    update_time
                ],
            )?;
            count += 1;
        }
        tx.commit()?;
        Ok(count)
    }

    /// 删除密码条目（按 id），返回受影响条数。
    pub fn delete_password_entry(&self, id: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM password_entry WHERE id = ?1", [id])?)
    }

    /// 重命名分类（整组迁移），返回受影响条数。
    pub fn rename_password_category(&self, old: &str, new: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE password_entry SET category = ?2, update_time = ?3 WHERE category = ?1",
            rusqlite::params![old, new, iso_now()],
        )?)
    }

    /// 删除分类：条目迁回默认分类（category = ''），返回受影响条数。
    pub fn delete_password_category(&self, name: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE password_entry SET category = '', update_time = ?2 WHERE category = ?1",
            rusqlite::params![name, iso_now()],
        )?)
    }
}

/// 每个请求键保留的响应历史上限。
const HTTP_RESPONSE_CAP: usize = 20;

/// 历史保留上限。
const HTTP_HISTORY_CAP: usize = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_purges_orphan_image_items() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        {
            let s = Store::open(&path).unwrap();
            // 正常目录与其成员
            s.conn
                .execute(
                    "INSERT INTO image_dir (path, full_disk, added_at) VALUES ('/pics', 0, 0)",
                    [],
                )
                .unwrap();
            s.conn
                .execute(
                    "INSERT INTO image_item (dir_id, path, name, ext) VALUES (1, '/pics/a.jpg', 'a.jpg', 'jpg')",
                    [],
                )
                .unwrap();
            // 孤儿:目录行已删(旧版残留),路径不被任何目录覆盖
            s.conn
                .execute(
                    "INSERT INTO image_item (dir_id, path, name, ext, thumb) VALUES (99, '/System/x.jpg', 'x.jpg', 'jpg', 'aa/bb.jpg')",
                    [],
                )
                .unwrap();
            // 被现有目录覆盖的"脏"归属(dir_id 指向已删目录)不应被清
            s.conn
                .execute(
                    "INSERT INTO image_item (dir_id, path, name, ext) VALUES (99, '/pics/b.jpg', 'b.jpg', 'jpg')",
                    [],
                )
                .unwrap();
        }
        // 重开触发启动清理
        let s2 = Store::open(&path).unwrap();
        let orphan: i64 = s2
            .conn
            .query_row(
                "SELECT COUNT(*) FROM image_item WHERE path = '/System/x.jpg'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphan, 0, "孤儿条目被清理");
        let kept: i64 = s2
            .conn
            .query_row(
                "SELECT COUNT(*) FROM image_item WHERE path IN ('/pics/a.jpg', '/pics/b.jpg')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 2, "被目录覆盖的条目保留(不管 dir_id 归属)");
    }

    fn sample_notes() -> Vec<Note> {
        vec![
            Note {
                id: "n1".into(),
                content: "第一条".into(),
                color: "#fef3c7".into(),
                updated_at: 1000,
            },
            Note {
                id: "n2".into(),
                content: "第二条".into(),
                color: "#dbeafe".into(),
                updated_at: 2000,
            },
        ]
    }

    #[test]
    fn migrates_legacy_notes_into_favorites() {
        let dir = tempfile::tempdir().unwrap();
        // 直接把旧便签写进 notes 表（模拟旧版数据）
        {
            let store = Store::open(dir.path()).unwrap();
            store
                .conn
                .execute(
                    "INSERT INTO notes (id, content, color, updated_at) VALUES ('n1', '第一行\n正文内容', '#fce7f3', 1698200000000)",
                    [],
                )
                .unwrap();
        }

        // open() 自动完成迁移
        let store = Store::open(dir.path()).unwrap();
        assert!(
            store.get_notes().unwrap().is_empty(),
            "迁移后 notes 表应被清空"
        );

        let fav = store
            .get_favorites()
            .unwrap()
            .into_iter()
            .find(|f| f.url == "stash://note/n1")
            .expect("legacy note 应迁为收藏行");
        assert_eq!(fav.fav_type, "note");
        assert_eq!(fav.name, "第一行");
        assert_eq!(fav.category_name, "其他");
        let payload: serde_json::Value = serde_json::from_str(&fav.payload).unwrap();
        assert_eq!(payload["content"], "第一行\n正文内容");
        assert_eq!(payload["color"], "#fce7f3");
        assert_eq!(fav.create_time, "2023-10-25T02:13:20Z");
        assert_eq!(fav.update_time, "2023-10-25T02:13:20Z");

        // 幂等：再次打开（再迁移）返回 0 且无副作用
        assert_eq!(
            Store::open(dir.path())
                .unwrap()
                .migrate_legacy_notes()
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .get_favorites()
                .unwrap()
                .iter()
                .filter(|f| f.url == "stash://note/n1")
                .count(),
            1
        );
    }

    #[test]
    fn clipboard_roundtrip_ordered_by_updated_at_desc() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let entries = vec![
            ClipEntry {
                id: "c1".into(),
                text: "旧".into(),
                kind: "text".into(),
                updated_at: 1000,
                copy_count: 3,
                sig: String::new(),
                pinned: false,
            },
            ClipEntry {
                id: "c2".into(),
                text: "新".into(),
                kind: "text".into(),
                updated_at: 2000,
                copy_count: 1,
                sig: String::new(),
                pinned: false,
            },
        ];
        store.save_clipboard(&entries).unwrap();
        let loaded = store.get_clipboard().unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "c2");
        assert_eq!(loaded[1].id, "c1");
        assert_eq!(loaded[1].copy_count, 3);
    }

    #[test]
    fn clipboard_pinned_sorted_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let entries = vec![
            ClipEntry {
                id: "old".into(),
                text: "old".into(),
                kind: "text".into(),
                updated_at: 1000,
                copy_count: 1,
                sig: String::new(),
                pinned: true,
            },
            ClipEntry {
                id: "new".into(),
                text: "new".into(),
                kind: "text".into(),
                updated_at: 2000,
                copy_count: 1,
                sig: String::new(),
                pinned: false,
            },
        ];
        store.save_clipboard(&entries).unwrap();
        let loaded = store.get_clipboard().unwrap();
        assert_eq!(loaded[0].id, "old", "置顶条目排最前");
        assert_eq!(loaded[1].id, "new");
    }

    #[test]
    fn shelf_crud_dedups_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.add_shelf_item("/tmp/a.txt", "a.txt").unwrap();
        store.add_shelf_item("/tmp/b.txt", "b.txt").unwrap();
        store.add_shelf_item("/tmp/a.txt", "a.txt").unwrap(); // 同路径幂等
        let items = store.list_shelf().unwrap();
        assert_eq!(items.len(), 2);

        store.remove_shelf_item(items[0].id).unwrap();
        assert_eq!(store.list_shelf().unwrap().len(), 1);

        store.clear_shelf().unwrap();
        assert!(store.list_shelf().unwrap().is_empty());
    }

    #[test]
    fn favorite_serde_keys_are_snake_case() {
        // Tauri 传输契约：与 TS 类型（src/types Favorite）字段名一致，
        // 若加回 rename_all = "camelCase" 会导致前端读到 undefined。
        let item = Favorite {
            fav_type: "repo".into(),
            category_name: "AI/Agent".into(),
            create_time: "2026-10-25T00:00:00Z".into(),
            ..Default::default()
        };
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(json["fav_type"], "repo");
        assert_eq!(json["category_name"], "AI/Agent");
        assert_eq!(json["create_time"], "2026-10-25T00:00:00Z");
        let back: Favorite = serde_json::from_value(json).unwrap();
        assert_eq!(back, item);
    }

    #[test]
    fn upsert_skips_items_older_than_local() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let favorite = |name: &str, create: &str, update: &str| Favorite {
            url: "x://1".into(),
            name: name.into(),
            create_time: create.into(),
            update_time: update.into(),
            ..Default::default()
        };
        store
            .upsert_favorites(&[favorite(
                "local",
                "2026-01-01T00:00:00Z",
                "2026-10-01T00:00:00Z",
            )])
            .unwrap();
        // 云端旧数据（update_time 更早）不应覆盖本地较新的编辑
        store
            .upsert_favorites(&[favorite(
                "stale",
                "2026-05-01T00:00:00Z",
                "2026-09-01T00:00:00Z",
            )])
            .unwrap();
        let list = store.get_favorites().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "local");
        assert_eq!(list[0].update_time, "2026-10-01T00:00:00Z");
        // 本地更旧的记录可以被更新的数据覆盖
        store
            .upsert_favorites(&[favorite(
                "newer",
                "2026-05-01T00:00:00Z",
                "2026-10-20T00:00:00Z",
            )])
            .unwrap();
        let list = store.get_favorites().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "newer");
    }

    #[test]
    fn favorite_upsert_merges_delists_and_keeps_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let item = |url: &str, name: &str, create: &str, star: i64| Favorite {
            url: url.into(),
            name: name.into(),
            fav_type: "repo".into(),
            stars: star,
            create_time: create.into(),
            ..Default::default()
        };
        // 插入两条：a 新 b 旧
        store
            .upsert_favorites(&[
                item("b://x", "b", "2026-01-01T00:00:00Z", 1),
                item("a://x", "a", "2026-10-01T00:00:00Z", 5),
            ])
            .unwrap();
        let list = store.get_favorites().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].url, "a://x");
        assert_eq!(list[0].stars, 5);

        // 同 url 再入库（云端合并）：create_time 缺省时保留旧的
        store
            .upsert_favorites(&[Favorite {
                url: "a://x".into(),
                name: "a2".into(),
                stars: 9,
                ..Default::default()
            }])
            .unwrap();
        let list = store.get_favorites().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "a2");
        assert_eq!(list[0].create_time, "2026-10-01T00:00:00Z");
        assert_eq!(list[0].stars, 9);
        assert!(list[0].update_time.starts_with("20"));

        // 批量删除 + 空项跳过
        let removed = store
            .delete_favorites(&["b://x".into(), "missing://".into()])
            .unwrap();
        assert_eq!(removed, 1);
        assert_eq!(store.get_favorites().unwrap().len(), 1);

        store.clear_favorites().unwrap();
        assert!(store.get_favorites().unwrap().is_empty());
    }

    #[test]
    fn launcher_roundtrip_keeps_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let items = vec![
            LauncherItem {
                id: "l1".into(),
                name: "GitHub".into(),
                icon: "G".into(),
                item_type: "url".into(),
                value: "https://github.com".into(),
                color: "#409eff".into(),
                pinned: false,
                launch_count: 0,
                last_launched_at: 0,
            },
            LauncherItem {
                id: "l2".into(),
                name: "终端".into(),
                icon: ">".into(),
                item_type: "app".into(),
                value: "Terminal".into(),
                color: "#67c23a".into(),
                pinned: true,
                launch_count: 3,
                last_launched_at: 1_700_000_000_000,
            },
        ];
        store.save_launcher(&items).unwrap();
        assert_eq!(store.get_launcher().unwrap().items, items);
    }

    #[test]
    fn legacy_launcher_db_migrates_stats_columns() {
        let dir = tempfile::tempdir().unwrap();
        // 预置旧版库：launcher 表没有 pinned/launch_count/last_launched_at 三列
        let db_path = dir.path().join("deskpet.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE launcher (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    icon TEXT NOT NULL DEFAULT '',
                    item_type TEXT NOT NULL DEFAULT 'app',
                    value TEXT NOT NULL,
                    color TEXT NOT NULL DEFAULT '#909399',
                    sort_order INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO launcher (id, name, icon, item_type, value, color, sort_order)
                    VALUES ('l1', 'GitHub', 'G', 'url', 'https://github.com', '#409eff', 0);",
            )
            .unwrap();
        }
        // 打开即迁移：旧数据可读，统计列取默认值
        let store = Store::open(dir.path()).unwrap();
        let items = store.get_launcher().unwrap().items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "GitHub");
        assert!(!items[0].pinned);
        assert_eq!(items[0].launch_count, 0);
        assert_eq!(items[0].last_launched_at, 0);
        // 迁移后新列可写可读
        let mut updated = items;
        updated[0].pinned = true;
        updated[0].launch_count = 5;
        updated[0].last_launched_at = 1_700_000_000_000;
        store.save_launcher(&updated).unwrap();
        assert_eq!(store.get_launcher().unwrap().items, updated);
    }

    #[test]
    fn migrated_legacy_json_favorites_and_bak() {
        let dir = tempfile::tempdir().unwrap();
        // 预置旧版 JSON 数据
        std::fs::write(
            dir.path().join("notes.json"),
            serde_json::to_string(&sample_notes()).unwrap(),
        )
        .unwrap();

        let store = Store::open(dir.path()).unwrap();
        // JSON -> notes 临时表 -> 自动并入收藏
        let n1 = store
            .get_favorites()
            .unwrap()
            .into_iter()
            .find(|f| f.url == "stash://note/n1")
            .expect("旧 JSON 便签应迁入收藏");
        let payload: serde_json::Value = serde_json::from_str(&n1.payload).unwrap();
        assert_eq!(payload["content"], "第一条");
        assert_eq!(payload["color"], "#fef3c7");
        // 原始 JSON 备份为 .bak
        assert!(dir.path().join("notes.json.bak").exists());
        assert!(!dir.path().join("notes.json").exists());
    }

    #[test]
    fn chat_messages_roundtrip_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.list_chat_messages().unwrap().is_empty());

        let m1 = store.add_chat_message("user", "你好", None, None).unwrap();
        let calls =
            r#"[{"id":"c1","type":"function","function":{"name":"open_app","arguments":"{}"}}]"#;
        let m2 = store
            .add_chat_message("assistant", "", Some(calls), None)
            .unwrap();
        let m3 = store
            .add_chat_message("tool", r#"{"ok":true,"text":"已启动"}"#, None, Some("c1"))
            .unwrap();
        assert!(m1.id < m2.id && m2.id < m3.id);
        let list = store.list_chat_messages().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].content, "你好");
        assert_eq!(list[1].role, "assistant");
        assert_eq!(list[1].tool_calls.as_deref(), Some(calls));
        assert_eq!(list[2].tool_call_id.as_deref(), Some("c1"));

        store.delete_chat_message(m1.id).unwrap();
        let list = store.list_chat_messages().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, m2.id);
        assert_eq!(list[1].tool_call_id.as_deref(), Some("c1"));

        store.clear_chat_messages().unwrap();
        assert!(store.list_chat_messages().unwrap().is_empty());
    }

    #[test]
    fn chat_messages_delete_from_truncates_tail() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let m1 = store
            .add_chat_message("user", "第一问", None, None)
            .unwrap();
        let m2 = store
            .add_chat_message("assistant", "第一答", None, None)
            .unwrap();
        let m3 = store
            .add_chat_message("user", "第二问", None, None)
            .unwrap();
        store
            .add_chat_message("assistant", "第二答", None, None)
            .unwrap();

        let n = store.delete_chat_messages_from(m3.id).unwrap();
        assert_eq!(n, 2);
        let list = store.list_chat_messages().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, m1.id);
        assert_eq!(list[1].id, m2.id);

        // 首条也支持整段截断（清空效果）
        let n = store.delete_chat_messages_from(m1.id).unwrap();
        assert_eq!(n, 2);
        assert!(store.list_chat_messages().unwrap().is_empty());
    }

    #[test]
    fn migrates_settings_chat_history_only_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let msgs = vec![crate::settings::ChatMessage {
            role: "user".into(),
            content: "hi".into(),
        }];
        assert_eq!(store.migrate_chat_messages(&msgs).unwrap(), 1);
        // 表非空时跳过导入，避免覆盖已删除的内容
        assert_eq!(store.migrate_chat_messages(&msgs).unwrap(), 0);
        let list = store.list_chat_messages().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].content, "hi");
    }

    #[test]
    fn http_saved_roundtrip_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let saved = |id: &str, group: &str, name: &str, sort: i64| HttpSaved {
            id: id.into(),
            group_name: group.into(),
            name: name.into(),
            spec: "{\"url\":\"https://x\"}".into(),
            sort,
            ..Default::default()
        };
        store
            .upsert_http_saved(&saved("s1", "生产", "登录", 1))
            .unwrap();
        store
            .upsert_http_saved(&saved("s2", "", "默认组请求", 0))
            .unwrap();
        store
            .upsert_http_saved(&saved("s3", "生产", "列表", 0))
            .unwrap();

        // 默认分组在前，组内按 sort 升序
        let list = store.list_http_saved().unwrap();
        assert_eq!(
            list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["s2", "s3", "s1"]
        );
        // 时间缺省自动补
        assert!(list[0].create_time.starts_with("20"));

        // 更新：保留首次 create_time（与 favorites 合并语义一致），spec 更新
        let first_create = store
            .list_http_saved()
            .unwrap()
            .iter()
            .find(|i| i.id == "s1")
            .unwrap()
            .create_time
            .clone();
        let mut edited = saved("s1", "生产", "登录", 1);
        edited.spec = "{\"url\":\"https://y\"}".into();
        store.upsert_http_saved(&edited).unwrap();
        let list = store.list_http_saved().unwrap();
        let s1 = list.iter().find(|i| i.id == "s1").unwrap();
        assert_eq!(s1.create_time, first_create);
        assert_eq!(s1.spec, "{\"url\":\"https://y\"}");

        // 置顶：排到最前（跨分组），取消后恢复原序
        let mut pinned = saved("s3", "生产", "列表", 0);
        pinned.pinned = true;
        store.upsert_http_saved(&pinned).unwrap();
        let list = store.list_http_saved().unwrap();
        assert_eq!(list[0].id, "s3", "置顶条目排最前");
        assert!(list[0].pinned);
        let mut unpinned = pinned;
        unpinned.pinned = false;
        store.upsert_http_saved(&unpinned).unwrap();
        let list = store.list_http_saved().unwrap();
        assert_eq!(
            list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["s2", "s3", "s1"]
        );

        assert_eq!(store.delete_http_saved("s2").unwrap(), 1);
        assert_eq!(store.list_http_saved().unwrap().len(), 2);
    }

    #[test]
    fn http_history_dedupes_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mut seq = 0u32;
        let entry = |seq: &mut u32, url: &str, status: i64| {
            *seq += 1;
            HttpHistory {
                id: format!("h{}", seq),
                method: "GET".into(),
                url: url.into(),
                spec: format!("{{\"url\":\"{url}\"}}"),
                status,
                duration_ms: 42,
                create_time: format!("2026-01-01T00:{:02}:{:02}Z", *seq / 60, *seq % 60),
            }
        };

        store
            .record_http_history(&entry(&mut seq, "https://a", 200))
            .unwrap();
        store
            .record_http_history(&entry(&mut seq, "https://b", 404))
            .unwrap();
        // 失败请求（status=0）同样记录
        store
            .record_http_history(&entry(&mut seq, "https://c", 0))
            .unwrap();

        let list = store.list_http_history(100).unwrap();
        assert_eq!(list.len(), 3, "三条全部入库");
        assert_eq!(list[0].url, "https://c", "新 → 旧排序");

        // 同 method+url+spec 重发：去重置顶而非新增
        let mut resend = entry(&mut seq, "https://a", 500);
        resend.spec = "{\"url\":\"https://a\"}".to_string();
        store.record_http_history(&resend).unwrap();
        let list = store.list_http_history(100).unwrap();
        assert_eq!(list.len(), 3, "去重后仍为三条");
        assert_eq!(list[0].url, "https://a");
        assert_eq!(list[0].status, 500);

        // 超上限裁剪：再造 120 条不同的，只留最新 100 条
        for i in 0..120u32 {
            let mut item = entry(&mut seq, &format!("https://p/{i}"), 200);
            item.method = "POST".into(); // 避免与上面 spec 撞车（url 已不同，此处仅显式区分）
            item.spec = format!("{{\"i\":{i}}}");
            store.record_http_history(&item).unwrap();
        }
        assert_eq!(store.list_http_history(1000).unwrap().len(), 100);

        store.clear_http_history().unwrap();
        assert!(store.list_http_history(100).unwrap().is_empty());
    }

    #[test]
    fn password_entry_crud_and_category_ops() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        // 新增：id 空自动生成、时间缺省补当前
        let e1 = PasswordEntry {
            id: String::new(),
            kind: "server".into(),
            category: "工作".into(),
            title: "GitHub".into(),
            username: "u1".into(),
            password_enc: "enc-1".into(),
            url: "https://github.com".into(),
            extra: r#"{"host":"10.0.0.1","port":"22"}"#.into(),
            secret_fields_enc: "senc-1".into(),
            ..Default::default()
        };
        let saved1 = store.upsert_password_entry(&e1).unwrap();
        assert!(!saved1.id.is_empty(), "id 空时自动生成");
        assert!(!saved1.create_time.is_empty());
        assert!(!saved1.update_time.is_empty());

        // 收藏条目排最前（Default 的 kind 为 website）
        let e2 = PasswordEntry {
            id: "p-2".into(),
            category: "工作".into(),
            title: "置顶条目".into(),
            password_enc: "enc-2".into(),
            favorite: true,
            ..Default::default()
        };
        assert_eq!(e2.kind, "website");
        store.upsert_password_entry(&e2).unwrap();
        let list = store.list_password_entries().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "p-2", "收藏在前");
        // password / secrets 为解密后明文，store 层不落库不返回
        assert!(list.iter().all(|e| e.password.is_empty()));
        assert!(list.iter().all(|e| e.secrets.is_empty()));
        // 多类型列完整往返
        let reloaded = list.iter().find(|e| e.id == saved1.id).unwrap();
        assert_eq!(reloaded.kind, "server");
        assert_eq!(reloaded.extra, r#"{"host":"10.0.0.1","port":"22"}"#);
        assert_eq!(reloaded.secret_fields_enc, "senc-1");
        assert_eq!(reloaded.secrets.len(), 0);

        // 更新：同 id 覆盖，create_time 冲突时不被覆盖
        let mut edited = saved1.clone();
        edited.title = "GitHub 编辑".into();
        edited.update_time = String::new();
        let saved2 = store.upsert_password_entry(&edited).unwrap();
        assert_eq!(saved2.id, saved1.id);
        assert_eq!(saved2.title, "GitHub 编辑");
        assert_eq!(saved2.create_time, saved1.create_time, "create_time 保留");

        // 分类重命名 / 删除（条目迁回默认分类）
        assert_eq!(store.rename_password_category("工作", "Work").unwrap(), 2);
        assert_eq!(store.delete_password_category("Work").unwrap(), 2);
        let list = store.list_password_entries().unwrap();
        assert!(list.iter().all(|e| e.category.is_empty()));

        // 删除条目
        assert_eq!(store.delete_password_entry(&saved1.id).unwrap(), 1);
        assert_eq!(store.list_password_entries().unwrap().len(), 1);

        // 批量导入：id 空生成、同 id REPLACE
        let batch = vec![
            PasswordEntry {
                id: "p-3".into(),
                title: "批量1".into(),
                password_enc: "enc-3".into(),
                ..Default::default()
            },
            PasswordEntry {
                id: String::new(),
                title: "批量2".into(),
                password_enc: "enc-4".into(),
                ..Default::default()
            },
        ];
        assert_eq!(store.upsert_password_entries_batch(&batch).unwrap(), 2);
        let list = store.list_password_entries().unwrap();
        assert_eq!(list.len(), 3);
        assert!(list.iter().any(|e| e.title == "批量1"));
        // 空批次无害
        assert_eq!(store.upsert_password_entries_batch(&[]).unwrap(), 0);
    }

    #[test]
    fn password_entry_legacy_table_migrates_kind() {
        let dir = tempfile::tempdir().unwrap();
        {
            // 旧版表结构：无 kind / extra / secret_fields_enc
            let conn = rusqlite::Connection::open(dir.path().join(DB_FILE)).unwrap();
            conn.execute_batch(
                "CREATE TABLE password_entry (
                    id TEXT PRIMARY KEY,
                    category TEXT NOT NULL DEFAULT '',
                    title TEXT NOT NULL DEFAULT '',
                    username TEXT NOT NULL DEFAULT '',
                    password_enc TEXT NOT NULL DEFAULT '',
                    url TEXT NOT NULL DEFAULT '',
                    notes TEXT NOT NULL DEFAULT '',
                    favorite INTEGER NOT NULL DEFAULT 0,
                    create_time TEXT NOT NULL DEFAULT '',
                    update_time TEXT NOT NULL DEFAULT ''
                );
                INSERT INTO password_entry (id, title, password_enc)
                VALUES ('p-old', '旧条目', 'enc');",
            )
            .unwrap();
        }
        let store = Store::open(dir.path()).unwrap();
        let list = store.list_password_entries().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "p-old");
        assert_eq!(list[0].kind, "website", "存量行补列后归 website");
        assert_eq!(list[0].extra, "");
        assert_eq!(list[0].secret_fields_enc, "");
    }

    #[test]
    fn schedule_end_reminder_column_migrates_from_legacy_table() {
        let dir = tempfile::tempdir().unwrap();
        {
            let conn = Connection::open(dir.path().join(DB_FILE)).unwrap();
            conn.execute_batch(
                "CREATE TABLE schedule_entry (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL DEFAULT '',
                    note TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT '[]',
                    start_at INTEGER NOT NULL DEFAULT 0,
                    end_at INTEGER,
                    all_day INTEGER NOT NULL DEFAULT 0,
                    remind_before_min INTEGER,
                    reminded_at INTEGER,
                    status TEXT NOT NULL DEFAULT 'todo',
                    created_at INTEGER NOT NULL DEFAULT 0,
                    updated_at INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO schedule_entry (id, title, start_at, end_at)
                VALUES ('s-old', '旧日程', 100, 200);",
            )
            .unwrap();
        }

        let store = Store::open(dir.path()).unwrap();
        let list = store.list_schedule_entries(None, None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].end_reminded_at, None);
        assert_eq!(list[0].subtask_count, 0);
    }

    #[test]
    fn schedule_entry_crud_and_reminders() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let item = crate::models::ScheduleEntry {
            id: "s1".into(),
            title: "开会".into(),
            note: "带笔记本".into(),
            tags: vec!["重要".into()],
            start_at: 1_000_000,
            end_at: Some(1_060_000),
            all_day: false,
            remind_before_min: Some(10),
            reminded_at: None,
            end_reminded_at: None,
            subtask_count: 0,
            subtask_done_count: 0,
            status: "todo".into(),
            created_at: 100,
            updated_at: 100,
        };
        store.upsert_schedule_entry(&item).unwrap();
        let all = store.list_schedule_entries(None, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "开会");

        let due = store.list_due_schedule_reminders(300_000).unwrap();
        assert_eq!(due.len(), 0);
        let due = store.list_due_schedule_reminders(400_000).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].reminder_kind, "start");

        store
            .mark_schedule_reminded("s1", "start", 400_000)
            .unwrap();
        assert!(
            store
                .list_due_schedule_reminders(459_999)
                .unwrap()
                .is_empty()
        );
        let due = store.list_due_schedule_reminders(460_000).unwrap();
        assert_eq!(due.len(), 1, "开始提醒已标记后，结束提醒仍应单独触发");
        assert_eq!(due[0].reminder_kind, "end");

        store.mark_schedule_reminded("s1", "end", 460_000).unwrap();
        let due = store.list_due_schedule_reminders(500_000).unwrap();
        assert_eq!(due.len(), 0);

        store.mark_schedule_status("s1", "done", 500_000).unwrap();
        let all = store.list_schedule_entries(None, None).unwrap();
        assert_eq!(all[0].status, "done");

        store.delete_schedule_entry("s1").unwrap();
        assert!(store.list_schedule_entries(None, None).unwrap().is_empty());
    }

    #[test]
    fn end_reminder_uses_configured_lead_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .upsert_schedule_entry(&crate::models::ScheduleEntry {
                id: "s-offset".into(),
                title: "结束提醒间隔".into(),
                start_at: 1_000_000,
                end_at: Some(2_000_000),
                remind_before_min: Some(5),
                ..Default::default()
            })
            .unwrap();
        store
            .mark_schedule_reminded("s-offset", "start", 700_000)
            .unwrap();

        assert!(
            store
                .list_due_schedule_reminders(1_699_999)
                .unwrap()
                .is_empty()
        );
        let due = store.list_due_schedule_reminders(1_700_000).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].reminder_kind, "end");
    }

    #[test]
    fn schedule_subtasks_crud_and_cascade() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .upsert_schedule_entry(&crate::models::ScheduleEntry {
                id: "s1".into(),
                title: "任务".into(),
                ..Default::default()
            })
            .unwrap();

        let st = store.add_schedule_subtask("s1", "子任务A", 100).unwrap();
        store.add_schedule_subtask("s1", "子任务B", 200).unwrap();
        assert_eq!(store.list_schedule_subtasks("s1").unwrap().len(), 2);
        let all = store.list_all_schedule_subtasks().unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|x| x.schedule_id == "s1"));

        store
            .update_schedule_subtask(&st.id, Some("子任务A改"), Some(true))
            .unwrap();
        let list = store.list_schedule_subtasks("s1").unwrap();
        let updated = list.iter().find(|x| x.id == st.id).unwrap();
        assert_eq!(updated.name, "子任务A改");
        assert!(updated.done);
        let schedule = store.list_schedule_entries(None, None).unwrap().remove(0);
        assert_eq!(schedule.subtask_count, 2);
        assert_eq!(schedule.subtask_done_count, 1);

        // 级联删除：删日程连带子任务
        store.delete_schedule_entry("s1").unwrap();
        assert!(store.list_schedule_subtasks("s1").unwrap().is_empty());
    }
}
