//! 图片管理器数据访问层:图库目录、条目索引(照片/文档)、标签、去重哈希。
//! DDL 见 store.rs,增量扫描约定:path 唯一,size+mtime 未变则跳过。
//! 目录成员按路径前缀判定(嵌套目录共享索引),dir_id 仅是首次索引记录。

use rusqlite::params;

use crate::Result;
use crate::models::{ImageDir, ImageItem, ImageSavedView, ImageTag};
use crate::store::{Store, dir_bounds, path_under};

/// 条目查询过滤条件(与前端视图一一对应)。
#[derive(Debug, Default, Clone)]
pub struct ImageQuery {
    pub dir_id: Option<i64>,
    pub fav_only: bool,
    pub doc_only: bool,
    /// 仅照片(doc=0);与 doc_only 互斥时以 doc_only 为准
    pub photo_only: bool,
    pub tag_id: Option<i64>,
    /// 文件名子串搜索
    pub search: String,
    /// 隐藏"太碎的小图":长边小于该值的条目被过滤;0 = 不过滤。
    /// 宽高未知(0)的条目无法判断,保留不隐藏。
    pub min_edge: u32,
    pub limit: u32,
    pub offset: u64,
}

/// 扫描时单文件的最新元数据。
#[derive(Debug, Clone)]
pub struct ImageItemMeta {
    pub dir_id: i64,
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub mtime: u64,
    pub width: u32,
    pub height: u32,
    pub taken_at: u64,
    pub camera: String,
    pub lens: String,
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
    pub orientation: u16,
    pub doc: bool,
}

/// 精确重复分组(同 hash)。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ImageDupGroup {
    pub hash: String,
    pub items: Vec<ImageItem>,
}

const ITEM_COLS: &str = "id, dir_id, path, name, ext, size, mtime, width, height, taken_at, camera, lens, gps_lat, gps_lon, orientation, is_fav, doc, thumb, hash, phash";

fn row_item(row: &rusqlite::Row) -> rusqlite::Result<ImageItem> {
    Ok(ImageItem {
        id: row.get(0)?,
        dir_id: row.get(1)?,
        path: row.get(2)?,
        name: row.get(3)?,
        ext: row.get(4)?,
        size: row.get::<_, i64>(5)?.max(0) as u64,
        mtime: row.get::<_, i64>(6)?.max(0) as u64,
        width: row.get::<_, i64>(7)?.max(0) as u32,
        height: row.get::<_, i64>(8)?.max(0) as u32,
        taken_at: row.get::<_, i64>(9)?.max(0) as u64,
        camera: row.get(10)?,
        lens: row.get(11)?,
        gps_lat: row.get(12)?,
        gps_lon: row.get(13)?,
        orientation: row.get::<_, i64>(14)?.max(0) as u16,
        is_fav: row.get::<_, i64>(15)? != 0,
        doc: row.get::<_, i64>(16)? != 0,
        thumb: row.get(17)?,
        hash: row.get(18)?,
        phash: row.get(19)?,
    })
}

impl Store {
    /* ---------------- 图库目录 ---------------- */

    /// 添加图库目录(已存在则原样返回),返回目录行。
    pub fn add_image_dir(&self, path: &str, full_disk: bool) -> Result<ImageDir> {
        let now = now_secs();
        self.conn.execute(
            "INSERT OR IGNORE INTO image_dir (path, full_disk, added_at) VALUES (?1, ?2, ?3)",
            params![path, full_disk as i64, now as i64],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM image_dir WHERE path = ?1",
            params![path],
            |r| r.get(0),
        )?;
        Ok(ImageDir {
            id,
            path: path.to_string(),
            full_disk,
            added_at: now,
            last_scan_at: 0,
            item_count: 0,
        })
    }

    /// 列出全部图库目录(带条目计数)。计数按路径前缀:嵌套目录共享同一份索引,
    /// 父目录与子目录都会统计到各自路径下的条目。
    pub fn list_image_dirs(&self) -> Result<Vec<ImageDir>> {
        let mut dirs: Vec<ImageDir> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, path, full_disk, added_at, last_scan_at FROM image_dir ORDER BY added_at, id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ImageDir {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    full_disk: row.get::<_, i64>(2)? != 0,
                    added_at: row.get::<_, i64>(3)?.max(0) as u64,
                    last_scan_at: row.get::<_, i64>(4)?.max(0) as u64,
                    item_count: 0,
                })
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for d in &mut dirs {
            let (lo, hi) = dir_bounds(&d.path);
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM image_item WHERE path >= ?1 AND path < ?2",
                params![lo, hi],
                |r| r.get(0),
            )?;
            d.item_count = n.max(0) as u64;
        }
        Ok(dirs)
    }

    /// 移除图库目录;仅删除不再被其他目录覆盖的索引(不动用户文件)。
    /// 嵌套场景:移除子目录保留父目录覆盖的文件,移除父目录保留子目录覆盖的文件。
    /// 返回被清理条目的缩略图文件名供上层删缓存。
    pub fn remove_image_dir(&self, id: i64) -> Result<Vec<String>> {
        let Some(path) = self.image_dir_path(id) else {
            return Ok(Vec::new());
        };
        let others: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT path FROM image_dir WHERE id != ?1")?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let (lo, hi) = dir_bounds(&path);
        // (id, path, thumb):只保留不被其他目录覆盖的条目
        let victims: Vec<(i64, String, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, path, thumb FROM image_item WHERE path >= ?1 AND path < ?2")?;
            let rows = stmt.query_map(params![lo, hi], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            rows.filter_map(|r| r.ok())
                .filter(|(_, p, _)| !others.iter().any(|o| path_under(p, o)))
                .collect()
        };
        let thumbs: Vec<String> = victims
            .iter()
            .filter(|(_, _, t)| !t.is_empty())
            .map(|(_, _, t)| t.clone())
            .collect();
        for (vid, _, _) in &victims {
            self.conn.execute(
                "DELETE FROM image_item_tag WHERE item_id = ?1",
                params![vid],
            )?;
            self.conn
                .execute("DELETE FROM image_item WHERE id = ?1", params![vid])?;
        }
        self.conn
            .execute("DELETE FROM image_dir WHERE id = ?1", params![id])?;
        Ok(thumbs)
    }

    /// 记录目录扫描完成时间。
    pub fn touch_image_dir_scan(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE image_dir SET last_scan_at = ?1 WHERE id = ?2",
            params![now_secs() as i64, id],
        )?;
        Ok(())
    }

    /* ---------------- 条目 ---------------- */

    /// 扫描比对用:按路径取 (id, size, mtime)。
    pub fn get_image_item_stamp(&self, path: &str) -> Result<Option<(i64, u64, u64)>> {
        let r = self.conn.query_row(
            "SELECT id, size, mtime FROM image_item WHERE path = ?1",
            params![path],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?.max(0) as u64,
                    row.get::<_, i64>(2)?.max(0) as u64,
                ))
            },
        );
        match r {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// 新增或更新条目,返回 (id, 是否新建)。调用方以返回 id 命名缩略图文件。
    pub fn upsert_image_item(&self, m: &ImageItemMeta) -> Result<(i64, bool)> {
        let existed = self.conn.query_row(
            "SELECT id FROM image_item WHERE path = ?1",
            params![m.path],
            |r| r.get::<_, i64>(0),
        );
        match existed {
            Ok(id) => {
                self.conn.execute(
                    "UPDATE image_item SET dir_id=?1, name=?2, ext=?3, size=?4, mtime=?5,
                     width=?6, height=?7, taken_at=?8, camera=?9, lens=?10, gps_lat=?11,
                     gps_lon=?12, orientation=?13, doc=?14, thumb='', hash='', phash=''
                     WHERE id=?15",
                    params![
                        m.dir_id,
                        m.name,
                        m.ext,
                        m.size as i64,
                        m.mtime as i64,
                        m.width as i64,
                        m.height as i64,
                        m.taken_at as i64,
                        m.camera,
                        m.lens,
                        m.gps_lat,
                        m.gps_lon,
                        m.orientation as i64,
                        m.doc as i64,
                        id
                    ],
                )?;
                Ok((id, false))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                self.conn.execute(
                    "INSERT INTO image_item (dir_id, path, name, ext, size, mtime, width, height,
                     taken_at, camera, lens, gps_lat, gps_lon, orientation, doc)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![
                        m.dir_id,
                        m.path,
                        m.name,
                        m.ext,
                        m.size as i64,
                        m.mtime as i64,
                        m.width as i64,
                        m.height as i64,
                        m.taken_at as i64,
                        m.camera,
                        m.lens,
                        m.gps_lat,
                        m.gps_lon,
                        m.orientation as i64,
                        m.doc as i64
                    ],
                )?;
                Ok((self.conn.last_insert_rowid(), true))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// 回写缩略图文件名。
    pub fn set_image_thumb(&self, id: i64, thumb: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE image_item SET thumb = ?1 WHERE id = ?2",
            params![thumb, id],
        )?;
        Ok(())
    }

    /// 查询/计数的公共 WHERE 组装:目录按路径前缀匹配(嵌套目录共享索引),
    /// dir_id 不再作为成员归属,仅是首次索引记录。
    fn image_filter_sql(
        &self,
        q: &ImageQuery,
        sql: &mut String,
        args: &mut Vec<Box<dyn rusqlite::types::ToSql>>,
    ) {
        if let Some(dir_id) = q.dir_id {
            match self.image_dir_path(dir_id) {
                Some(path) => {
                    let (lo, hi) = dir_bounds(&path);
                    sql.push_str(" AND path >= ? AND path < ?");
                    args.push(Box::new(lo));
                    args.push(Box::new(hi));
                }
                None => sql.push_str(" AND 1=0"),
            }
        }
        if q.fav_only {
            sql.push_str(" AND is_fav = 1");
        }
        if q.doc_only {
            sql.push_str(" AND doc = 1");
        } else if q.photo_only {
            sql.push_str(" AND doc = 0");
        }
        if let Some(tag_id) = q.tag_id {
            // 层级标签:选中父标签时把子标签下的条目一并纳入
            let ids = self.tag_descendants(tag_id);
            if ids.is_empty() {
                sql.push_str(" AND 1=0");
            } else {
                let placeholders = vec!["?"; ids.len()].join(",");
                sql.push_str(&format!(
                    " AND id IN (SELECT item_id FROM image_item_tag WHERE tag_id IN ({placeholders}))"
                ));
                for id in ids {
                    args.push(Box::new(id));
                }
            }
        }
        if !q.search.is_empty() {
            sql.push_str(" AND name LIKE ? ESCAPE '\\'");
            args.push(Box::new(format!(
                "%{}%",
                q.search
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )));
        }
        if q.min_edge > 0 {
            // 长边 < min_edge 视为小图;宽高未知(0)的保留,避免误伤元数据缺失的图
            sql.push_str(" AND (width = 0 OR height = 0 OR max(width, height) >= ?)");
            args.push(Box::new(q.min_edge as i64));
        }
    }

    /// 目录 id → 路径;目录不存在返回 None。
    fn image_dir_path(&self, id: i64) -> Option<String> {
        self.conn
            .query_row(
                "SELECT path FROM image_dir WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .ok()
    }

    /// 返回标签自身及其全部后代 id(含自身)。用于筛选时把子标签的条目一并纳入。
    fn tag_descendants(&self, tag_id: i64) -> Vec<i64> {
        let mut children: std::collections::HashMap<i64, Vec<i64>> =
            std::collections::HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT id, parent_id FROM image_tag")
            && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
        {
            for (id, parent) in rows.flatten() {
                children.entry(parent).or_default().push(id);
            }
        }
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![tag_id];
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            out.push(cur);
            if let Some(kids) = children.get(&cur) {
                stack.extend(kids.iter().copied());
            }
        }
        out
    }

    /// 按过滤条件查询条目,返回 (条目, 是否还有更多)。
    /// 目录过滤按路径前缀:条目在任一覆盖它的目录下都可见,不依赖首次索引归属。
    pub fn query_image_items(&self, q: &ImageQuery) -> Result<(Vec<ImageItem>, bool)> {
        let mut sql = format!("SELECT {ITEM_COLS} FROM image_item WHERE 1=1");
        let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        self.image_filter_sql(q, &mut sql, &mut args);
        sql.push_str(" ORDER BY taken_at DESC, id DESC LIMIT ? OFFSET ?");
        let limit = q.limit.max(1);
        args.push(Box::new(limit as i64 + 1));
        args.push(Box::new(q.offset as i64));

        let mut stmt = self.conn.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::types::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let rows = stmt.query_map(refs.as_slice(), row_item)?;
        let mut items: Vec<ImageItem> = rows.filter_map(|r| r.ok()).collect();
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        Ok((items, has_more))
    }

    /// 按过滤条件计数(侧边栏徽标/汇总用)。
    pub fn count_image_items(&self, q: &ImageQuery) -> Result<u64> {
        let mut sql = String::from("SELECT COUNT(*) FROM image_item WHERE 1=1");
        let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        self.image_filter_sql(q, &mut sql, &mut args);
        let mut stmt = self.conn.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::types::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let n: i64 = stmt.query_row(refs.as_slice(), |r| r.get(0))?;
        Ok(n.max(0) as u64)
    }

    /// 取单个条目。
    pub fn get_image_item(&self, id: i64) -> Result<Option<ImageItem>> {
        let r = self.conn.query_row(
            &format!("SELECT {ITEM_COLS} FROM image_item WHERE id = ?1"),
            params![id],
            row_item,
        );
        match r {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// 收藏/取消收藏。
    pub fn set_image_fav(&self, id: i64, fav: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE image_item SET is_fav = ?1 WHERE id = ?2",
            params![fav as i64, id],
        )?;
        Ok(())
    }

    /// 删除索引行(不动用户文件),返回其缩略图文件名供上层清缓存。
    pub fn delete_image_item(&self, id: i64) -> Result<Option<String>> {
        let thumb: Option<String> = self
            .conn
            .query_row(
                "SELECT thumb FROM image_item WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .ok();
        self.conn
            .execute("DELETE FROM image_item_tag WHERE item_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM image_item WHERE id = ?1", params![id])?;
        Ok(thumb.filter(|t| !t.is_empty()))
    }

    /// 回写内容哈希。
    pub fn set_image_hash(&self, id: i64, hash: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE image_item SET hash = ?1 WHERE id = ?2",
            params![hash, id],
        )?;
        Ok(())
    }

    /* ---------------- 感知哈希（近似相似） ---------------- */

    /// 回写感知哈希。
    pub fn set_image_phash(&self, id: i64, phash: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE image_item SET phash = ?1 WHERE id = ?2",
            params![phash, id],
        )?;
        Ok(())
    }

    /// 尚未计算感知哈希的条目(id, path)（尺寸>0 且 phash 为空）。
    pub fn image_phash_candidates(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path FROM image_item WHERE size > 0 AND phash = '' ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /* ---------------- 标签 ---------------- */

    /// 列出标签(带子树使用计数:父标签统计自身 + 全部后代的条目数)。
    pub fn list_image_tags(&self) -> Result<Vec<ImageTag>> {
        let mut tags: Vec<ImageTag> = {
            let mut stmt = self.conn.prepare(
                "SELECT t.id, t.name, t.color, t.parent_id, COUNT(it.item_id)
                 FROM image_tag t LEFT JOIN image_item_tag it ON it.tag_id = t.id
                 GROUP BY t.id ORDER BY t.name",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ImageTag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                    parent_id: row.get(3)?,
                    item_count: row.get::<_, i64>(4)?.max(0) as u64,
                })
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        // 直接计数 → 子树计数:子标签的条目数累加到所有祖先
        let direct: std::collections::HashMap<i64, u64> =
            tags.iter().map(|t| (t.id, t.item_count)).collect();
        let mut children: std::collections::HashMap<i64, Vec<i64>> =
            std::collections::HashMap::new();
        for t in &tags {
            children.entry(t.parent_id).or_default().push(t.id);
        }
        for t in &mut tags {
            let mut visited = std::collections::HashSet::new();
            t.item_count = subtree_count(t.id, &direct, &children, &mut visited);
        }
        Ok(tags)
    }

    /// 新建标签(同名返回既有行)。`parent_id = 0` 为根标签。
    pub fn add_image_tag(&self, name: &str, color: &str, parent_id: i64) -> Result<ImageTag> {
        self.conn.execute(
            "INSERT OR IGNORE INTO image_tag (name, color, parent_id) VALUES (?1, ?2, ?3)",
            params![name, color, parent_id],
        )?;
        let (id, color, parent_id): (i64, String, i64) = self.conn.query_row(
            "SELECT id, color, parent_id FROM image_tag WHERE name = ?1",
            params![name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(ImageTag {
            id,
            name: name.to_string(),
            color,
            parent_id,
            item_count: 0,
        })
    }

    /// 改名/改色/改父级。parent_id 指向自身或空名视为根(0)。
    pub fn rename_image_tag(&self, id: i64, name: &str, color: &str, parent_id: i64) -> Result<()> {
        let parent = if parent_id == id { 0 } else { parent_id };
        self.conn.execute(
            "UPDATE image_tag SET name = ?1, color = ?2, parent_id = ?3 WHERE id = ?4",
            params![name, color, parent, id],
        )?;
        Ok(())
    }

    /// 删除标签及其关联。子标签上移到被删标签的父级,保留子树结构。
    pub fn delete_image_tag(&self, id: i64) -> Result<()> {
        let parent: i64 = self
            .conn
            .query_row(
                "SELECT parent_id FROM image_tag WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        self.conn.execute(
            "UPDATE image_tag SET parent_id = ?1 WHERE parent_id = ?2",
            params![parent, id],
        )?;
        self.conn
            .execute("DELETE FROM image_item_tag WHERE tag_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM image_tag WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 全部 item↔tag 关系对(前端据此在缩略图上渲染标签色点)。
    pub fn list_item_tag_pairs(&self) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT item_id, tag_id FROM image_item_tag ORDER BY item_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 条目的标签列表。
    pub fn get_item_tags(&self, item_id: i64) -> Result<Vec<ImageTag>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.name, t.color, t.parent_id, 0
             FROM image_tag t JOIN image_item_tag it ON it.tag_id = t.id
             WHERE it.item_id = ?1 ORDER BY t.name",
        )?;
        let rows = stmt.query_map(params![item_id], |row| {
            Ok(ImageTag {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                parent_id: row.get(3)?,
                item_count: 0,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /* ---------------- 保存视图(Smart Album) ---------------- */

    /// 列出保存的过滤视图。
    pub fn list_image_saved_views(&self) -> Result<Vec<ImageSavedView>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, query, sort_order, created_at FROM image_saved_view
             ORDER BY sort_order, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ImageSavedView {
                id: row.get(0)?,
                name: row.get(1)?,
                query: row.get(2)?,
                sort_order: row.get(3)?,
                created_at: row.get::<_, i64>(4)?.max(0) as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 新增保存视图,追加到末尾。
    pub fn add_image_saved_view(&self, name: &str, query: &str) -> Result<ImageSavedView> {
        let sort: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM image_saved_view",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1);
        let created = now_secs();
        self.conn.execute(
            "INSERT INTO image_saved_view (name, query, sort_order, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![name, query, sort, created as i64],
        )?;
        Ok(ImageSavedView {
            id: self.conn.last_insert_rowid(),
            name: name.to_string(),
            query: query.to_string(),
            sort_order: sort,
            created_at: created,
        })
    }

    /// 删除保存视图。
    pub fn delete_image_saved_view(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM image_saved_view WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 打上/摘除标签。
    pub fn set_item_tag(&self, item_id: i64, tag_id: i64, on: bool) -> Result<()> {
        if on {
            self.conn.execute(
                "INSERT OR IGNORE INTO image_item_tag (item_id, tag_id) VALUES (?1, ?2)",
                params![item_id, tag_id],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM image_item_tag WHERE item_id = ?1 AND tag_id = ?2",
                params![item_id, tag_id],
            )?;
        }
        Ok(())
    }

    /* ---------------- 精确去重 ---------------- */

    /// 同尺寸且尚未计算哈希的条目(id, path)。重复哈希只在这些文件上计算。
    pub fn image_hash_candidates(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path FROM image_item
             WHERE size > 0 AND hash = ''
               AND size IN (SELECT size FROM image_item WHERE size > 0 GROUP BY size HAVING COUNT(*) > 1)
             ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 重复分组(同 hash 且组内 >1)。
    pub fn image_dup_groups(&self) -> Result<Vec<ImageDupGroup>> {
        let hashes: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT hash FROM image_item WHERE hash != ''
                 GROUP BY hash HAVING COUNT(*) > 1 ORDER BY COUNT(*) DESC",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut groups = Vec::with_capacity(hashes.len());
        {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT {ITEM_COLS} FROM image_item WHERE hash = ?1 ORDER BY id"
            ))?;
            for hash in hashes {
                let rows = stmt.query_map(params![hash], row_item)?;
                let items: Vec<ImageItem> = rows.filter_map(|r| r.ok()).collect();
                groups.push(ImageDupGroup { hash, items });
            }
        }
        Ok(groups)
    }

    /* ---------------- 近似相似分组（感知哈希） ---------------- */

    /// 近似相似分组:phash 汉明距离 <= threshold bits 的条目聚成组。
    ///
    /// 相比逐对比较的 O(n²) 贪心,这里用并查集得到传递闭包(更符合"相似"的直觉),
    /// 并用 BK-tree 按汉明距离剪枝查询,避免图库上万后整体平方级比较。
    /// 返回每组 { hash(取组内最小 id 的 phash), items }。
    pub fn image_similar_groups(&self, threshold: u32) -> Result<Vec<ImageDupGroup>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, phash FROM image_item WHERE phash != '' AND size > 0 ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let entries: Vec<(i64, u64, String)> = rows
            .filter_map(|r| r.ok())
            .filter_map(|(id, hex)| u64::from_str_radix(&hex, 16).ok().map(|h| (id, h, hex)))
            .collect();
        if entries.is_empty() {
            return Ok(Vec::new());
        }

        let mut uf = UnionFind::new(entries.len());
        let mut tree = BkTree::default();
        for (idx, (_id, hash, _hex)) in entries.iter().enumerate() {
            for other in tree.query(*hash, threshold) {
                uf.union(idx, other);
            }
            tree.insert(*hash, idx);
        }

        // 按并查集根聚合索引
        let mut grouped: std::collections::BTreeMap<usize, Vec<usize>> =
            std::collections::BTreeMap::new();
        for idx in 0..entries.len() {
            let root = uf.find(idx);
            grouped.entry(root).or_default().push(idx);
        }

        let mut groups: Vec<ImageDupGroup> = Vec::new();
        for members in grouped.values() {
            if members.len() < 2 {
                continue;
            }
            // 组内成员 id(升序)与代表 phash
            let mut ids: Vec<i64> = members.iter().map(|&i| entries[i].0).collect();
            ids.sort_unstable();
            let repr_idx = members
                .iter()
                .copied()
                .min_by_key(|&i| entries[i].0)
                .unwrap_or(members[0]);
            let hash = entries[repr_idx].2.clone();

            let mut stmt2 = self.conn.prepare(&format!(
                "SELECT {ITEM_COLS} FROM image_item WHERE id IN ({}) ORDER BY id",
                vec!["?"; ids.len()].join(",")
            ))?;
            let params: Vec<&dyn rusqlite::types::ToSql> = ids
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            let items: Vec<ImageItem> = stmt2
                .query_map(params.as_slice(), row_item)?
                .filter_map(|r| r.ok())
                .collect();
            groups.push(ImageDupGroup { hash, items });
        }
        // 组间按最小 id 排序,保证前端展示稳定
        groups.sort_by_key(|g| g.items.first().map(|i| i.id).unwrap_or(i64::MAX));
        Ok(groups)
    }
}

/// 标签子树条目计数:自身直接计数 + 全部后代计数(带 visited 防环)。
fn subtree_count(
    id: i64,
    direct: &std::collections::HashMap<i64, u64>,
    children: &std::collections::HashMap<i64, Vec<i64>>,
    visited: &mut std::collections::HashSet<i64>,
) -> u64 {
    if !visited.insert(id) {
        return 0;
    }
    let mut sum = direct.get(&id).copied().unwrap_or(0);
    if let Some(kids) = children.get(&id) {
        for &kid in kids {
            sum += subtree_count(kid, direct, children, visited);
        }
    }
    sum
}

/// 并查集(路径减半 + 按秩合并)。
struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            rank: vec![0; n],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return;
        }
        match self.rank[ra].cmp(&self.rank[rb]) {
            std::cmp::Ordering::Less => self.parent[ra] = rb,
            std::cmp::Ordering::Greater => self.parent[rb] = ra,
            std::cmp::Ordering::Equal => {
                self.parent[rb] = ra;
                self.rank[ra] += 1;
            }
        }
    }
}

/// BK-tree:按汉明距离建树,radius 查询只访问距离区间内的子树。
struct BkNode {
    hash: u64,
    idx: usize,
    children: std::collections::HashMap<u32, usize>,
}

#[derive(Default)]
struct BkTree {
    nodes: Vec<BkNode>,
}

impl BkTree {
    fn insert(&mut self, hash: u64, idx: usize) {
        if self.nodes.is_empty() {
            self.nodes.push(BkNode {
                hash,
                idx,
                children: std::collections::HashMap::new(),
            });
            return;
        }
        let mut cur = 0usize;
        loop {
            let d = hamming_u64(self.nodes[cur].hash, hash);
            if let Some(&next) = self.nodes[cur].children.get(&d) {
                cur = next;
                continue;
            }
            let ni = self.nodes.len();
            self.nodes.push(BkNode {
                hash,
                idx,
                children: std::collections::HashMap::new(),
            });
            self.nodes[cur].children.insert(d, ni);
            break;
        }
    }

    /// 返回与 hash 汉明距离 <= radius 的已插入节点索引。
    fn query(&self, hash: u64, radius: u32) -> Vec<usize> {
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return out;
        }
        // 距离上限 64 位,更大阈值等价于全匹配,钳制避免 d + radius 溢出
        let radius = radius.min(64);
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let d = hamming_u64(self.nodes[ni].hash, hash);
            if d <= radius {
                out.push(self.nodes[ni].idx);
            }
            let lo = d.saturating_sub(radius);
            let hi = d + radius;
            for (&edge, &child) in &self.nodes[ni].children {
                if edge >= lo && edge <= hi {
                    stack.push(child);
                }
            }
        }
        out
    }
}

/// 两个 64bit phash 的汉明距离（bit 不同数）。
fn hamming_u64(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Store {
        let dir = tempfile::tempdir().unwrap();
        // tempdir 在测试内保持存活:泄漏目录即可(进程结束回收)
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        Store::open(&path).unwrap()
    }

    fn meta(dir_id: i64, path: &str, name: &str, size: u64, doc: bool) -> ImageItemMeta {
        ImageItemMeta {
            dir_id,
            path: path.into(),
            name: name.into(),
            ext: if doc { "pdf" } else { "jpg" }.into(),
            size,
            mtime: 1_700_000_000,
            width: if doc { 0 } else { 800 },
            height: if doc { 0 } else { 600 },
            taken_at: 1_700_000_100,
            camera: String::new(),
            lens: String::new(),
            gps_lat: None,
            gps_lon: None,
            orientation: 1,
            doc,
        }
    }

    #[test]
    fn image_dir_crud_and_counts() {
        let s = open();
        let d1 = s.add_image_dir("/tmp/pics", false).unwrap();
        let d2 = s.add_image_dir("/tmp/pics", false).unwrap();
        assert_eq!(d1.id, d2.id, "重复添加应返回既有目录");

        s.upsert_image_item(&meta(d1.id, "/tmp/pics/a.jpg", "a.jpg", 10, false))
            .unwrap();
        s.upsert_image_item(&meta(d1.id, "/tmp/pics/b.jpg", "b.jpg", 20, false))
            .unwrap();
        let dirs = s.list_image_dirs().unwrap();
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].item_count, 2);

        let thumbs = s.remove_image_dir(d1.id).unwrap();
        assert!(thumbs.is_empty());
        assert!(s.list_image_dirs().unwrap().is_empty());
        assert_eq!(s.count_image_items(&ImageQuery::default()).unwrap(), 0);
    }

    #[test]
    fn image_nested_dirs_share_index_by_prefix() {
        let s = open();
        let parent = s.add_image_dir("/home/u", false).unwrap();
        let child = s.add_image_dir("/home/u/pics", false).unwrap();
        // 父目录先扫描:子目录文件也入索引(归属 parent)
        s.upsert_image_item(&meta(parent.id, "/home/u/a.jpg", "a.jpg", 10, false))
            .unwrap();
        s.upsert_image_item(&meta(parent.id, "/home/u/pics/b.jpg", "b.jpg", 20, false))
            .unwrap();
        s.upsert_image_item(&meta(parent.id, "/home/u/pics/c.jpg", "c.jpg", 30, false))
            .unwrap();
        // 兄弟目录路径(前缀相近)不算成员
        s.upsert_image_item(&meta(parent.id, "/home/u-x/d.jpg", "d.jpg", 40, false))
            .unwrap();

        // 计数按前缀:子目录继承已索引文件,兄弟路径不计入
        let dirs = s.list_image_dirs().unwrap();
        assert_eq!(dirs[0].item_count, 3, "父目录:3 个成员");
        assert_eq!(dirs[1].item_count, 2, "子目录:共享索引 2 个成员");

        // 子目录查询可见父目录扫描过的文件(taken_at 相同 → id 倒序)
        let (items, _) = s
            .query_image_items(&ImageQuery {
                dir_id: Some(child.id),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["c.jpg", "b.jpg"]);
        assert_eq!(
            s.count_image_items(&ImageQuery {
                dir_id: Some(child.id),
                limit: 10,
                ..Default::default()
            })
            .unwrap(),
            2
        );

        // 移除子目录:全部被父目录覆盖,不删任何索引
        let thumbs = s.remove_image_dir(child.id).unwrap();
        assert!(thumbs.is_empty());
        assert_eq!(s.count_image_items(&ImageQuery::default()).unwrap(), 4);

        // 移除父目录:仅删未被覆盖的成员(a.jpg);b/c 被子目录保留
        let child2 = s.add_image_dir("/home/u/pics", false).unwrap();
        let thumbs = s.remove_image_dir(parent.id).unwrap();
        assert!(thumbs.is_empty());
        let (items, _) = s
            .query_image_items(&ImageQuery {
                dir_id: Some(child2.id),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn image_root_dir_matches_all_paths() {
        let s = open();
        let root = s.add_image_dir("/", true).unwrap();
        s.upsert_image_item(&meta(root.id, "/Users/u/a.jpg", "a.jpg", 10, false))
            .unwrap();
        let dirs = s.list_image_dirs().unwrap();
        assert_eq!(dirs[0].item_count, 1, "根目录按前缀匹配全部路径");
    }

    #[test]
    fn upsert_updates_on_change_and_keeps_id() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let (id1, created) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 10, false))
            .unwrap();
        assert!(created);
        // 同路径更新(size 变化):id 不变,thumb/hash 重置
        s.set_image_thumb(id1, "ab/cd.jpg").unwrap();
        s.set_image_hash(id1, "deadbeef").unwrap();
        let (id2, created2) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 99, false))
            .unwrap();
        assert!(!created2);
        assert_eq!(id1, id2);
        let item = s.get_image_item(id2).unwrap().unwrap();
        assert_eq!(item.size, 99);
        assert_eq!(item.thumb, "", "变更后缩略图应重置待重生成");
        assert_eq!(item.hash, "", "变更后哈希应重置待重算");
    }

    #[test]
    fn stamp_lookup() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        s.upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 10, false))
            .unwrap();
        let stamp = s.get_image_item_stamp("/x/a.jpg").unwrap().unwrap();
        assert_eq!(stamp, (1, 10, 1_700_000_000));
        assert!(s.get_image_item_stamp("/x/none.jpg").unwrap().is_none());
    }

    #[test]
    fn query_filters_and_paging() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        for (i, name) in ["a.jpg", "b.jpg", "c.png"].iter().enumerate() {
            let mut m = meta(d.id, &format!("/x/{name}"), name, 10, false);
            m.taken_at = 1_700_000_000 + i as u64;
            s.upsert_image_item(&m).unwrap();
        }
        let mut m = meta(d.id, "/x/r.pdf", "r.pdf", 10, true);
        m.taken_at = 1_700_000_500;
        s.upsert_image_item(&m).unwrap();

        // 全部,按 taken_at 倒序
        let (items, more) = s
            .query_image_items(&ImageQuery {
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 4);
        assert!(!more);
        assert_eq!(items[0].name, "r.pdf");

        // 仅照片
        let (items, _) = s
            .query_image_items(&ImageQuery {
                photo_only: true,
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 3);

        // 分页 has_more
        let (items, more) = s
            .query_image_items(&ImageQuery {
                limit: 3,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 3);
        assert!(more);

        // 收藏过滤
        let first = items.last().unwrap().id;
        s.set_image_fav(first, true).unwrap();
        let (items, _) = s
            .query_image_items(&ImageQuery {
                fav_only: true,
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, first);

        // 文件名搜索
        let (items, _) = s
            .query_image_items(&ImageQuery {
                search: ".png".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "c.png");
    }

    #[test]
    fn min_edge_filters_small_images() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let mut big = meta(d.id, "/x/big.jpg", "big.jpg", 10, false);
        big.width = 800;
        big.height = 600;
        let mut small = meta(d.id, "/x/small.jpg", "small.jpg", 10, false);
        small.width = 120;
        small.height = 90;
        let mut unknown = meta(d.id, "/x/u.jpg", "u.jpg", 10, false);
        unknown.width = 0;
        unknown.height = 0;
        for m in [&big, &small, &unknown] {
            s.upsert_image_item(m).unwrap();
        }

        let query = |min_edge: u32| {
            let (mut items, _) = s
                .query_image_items(&ImageQuery {
                    min_edge,
                    limit: 10,
                    ..Default::default()
                })
                .unwrap();
            items.sort_by(|a, b| a.name.cmp(&b.name));
            items.into_iter().map(|i| i.name).collect::<Vec<_>>()
        };

        // 不过滤:3 张全在
        assert_eq!(query(0).len(), 3);
        // min_edge=200:小图被过滤,尺寸未知的保留
        assert_eq!(query(200), vec!["big.jpg".to_string(), "u.jpg".to_string()]);
        // 计数与查询同步
        assert_eq!(
            s.count_image_items(&ImageQuery {
                min_edge: 200,
                limit: 10,
                ..Default::default()
            })
            .unwrap(),
            2
        );
    }

    #[test]
    fn tags_crud_and_filter() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let (i1, _) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 10, false))
            .unwrap();
        let (i2, _) = s
            .upsert_image_item(&meta(d.id, "/x/b.jpg", "b.jpg", 10, false))
            .unwrap();

        let t1 = s.add_image_tag("风景", "#67c23a", 0).unwrap();
        let t1b = s.add_image_tag("风景", "#ff0000", 0).unwrap();
        assert_eq!(t1.id, t1b.id, "同名标签复用");

        s.set_item_tag(i1, t1.id, true).unwrap();
        s.set_item_tag(i2, t1.id, true).unwrap();
        s.set_item_tag(i2, t1.id, false).unwrap();

        let tags = s.list_image_tags().unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].item_count, 1);

        let item_tags = s.get_item_tags(i1).unwrap();
        assert_eq!(item_tags.len(), 1);
        assert_eq!(item_tags[0].name, "风景");

        let (items, _) = s
            .query_image_items(&ImageQuery {
                tag_id: Some(t1.id),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, i1);

        s.rename_image_tag(t1.id, "山景", "#409eff", 0).unwrap();
        s.delete_image_tag(t1.id).unwrap();
        assert!(s.list_image_tags().unwrap().is_empty());
        assert!(s.get_item_tags(i1).unwrap().is_empty());
    }

    #[test]
    fn hierarchical_tags_subtree_counts_and_filter() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let (i1, _) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 10, false))
            .unwrap();
        let (i2, _) = s
            .upsert_image_item(&meta(d.id, "/x/b.jpg", "b.jpg", 10, false))
            .unwrap();

        let parent = s.add_image_tag("旅行", "", 0).unwrap();
        let child = s.add_image_tag("海边", "", parent.id).unwrap();
        s.set_item_tag(i1, parent.id, true).unwrap();
        s.set_item_tag(i2, child.id, true).unwrap();

        // 父标签计数包含子标签的条目
        let tags = s.list_image_tags().unwrap();
        let p = tags.iter().find(|t| t.id == parent.id).unwrap();
        let c = tags.iter().find(|t| t.id == child.id).unwrap();
        assert_eq!(p.item_count, 2, "父标签统计自身 + 子标签");
        assert_eq!(c.item_count, 1);
        assert_eq!(c.parent_id, parent.id);

        // 选中父标签的筛选包含子标签条目
        let (items, _) = s
            .query_image_items(&ImageQuery {
                tag_id: Some(parent.id),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(items.len(), 2);

        // 删除父标签:子标签上移为根,不丢子树
        s.delete_image_tag(parent.id).unwrap();
        let tags = s.list_image_tags().unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].id, child.id);
        assert_eq!(tags[0].parent_id, 0);
    }

    #[test]
    fn saved_views_crud() {
        let s = open();
        let v1 = s
            .add_image_saved_view("收藏风景", r#"{"favOnly":true}"#)
            .unwrap();
        let v2 = s
            .add_image_saved_view("近一月", r#"{"search":".jpg"}"#)
            .unwrap();
        assert_eq!(v1.sort_order, 1);
        assert_eq!(v2.sort_order, 2);

        let views = s.list_image_saved_views().unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].name, "收藏风景");

        s.delete_image_saved_view(v1.id).unwrap();
        let views = s.list_image_saved_views().unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].id, v2.id);
    }

    #[test]
    fn dedup_candidates_and_groups() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        // 两个同尺寸(重复)+ 一个独立尺寸
        let (a, _) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 100, false))
            .unwrap();
        let (b, _) = s
            .upsert_image_item(&meta(d.id, "/x/b.jpg", "b.jpg", 100, false))
            .unwrap();
        s.upsert_image_item(&meta(d.id, "/x/c.jpg", "c.jpg", 200, false))
            .unwrap();

        let cands = s.image_hash_candidates().unwrap();
        assert_eq!(cands.len(), 2, "仅同尺寸文件参与哈希");

        s.set_image_hash(a, "h1").unwrap();
        s.set_image_hash(b, "h1").unwrap();

        let groups = s.image_dup_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].hash, "h1");
        assert_eq!(groups[0].items.len(), 2);
    }

    #[test]
    fn delete_item_removes_tag_links() {
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let (id, _) = s
            .upsert_image_item(&meta(d.id, "/x/a.jpg", "a.jpg", 10, false))
            .unwrap();
        s.set_image_thumb(id, "00/1.jpg").unwrap();
        let t = s.add_image_tag("t", "", 0).unwrap();
        s.set_item_tag(id, t.id, true).unwrap();

        let thumb = s.delete_image_item(id).unwrap();
        assert_eq!(thumb.as_deref(), Some("00/1.jpg"));
        assert!(s.get_image_item(id).unwrap().is_none());
        assert_eq!(s.list_image_tags().unwrap()[0].item_count, 0);
    }

    #[test]
    fn similar_groups_phash() {
        // 两个近似 phash（汉明距离 1 bit）+ 一个不同
        let s = open();
        let meta = ImageItemMeta {
            dir_id: 1,
            path: "/x/a.jpg".into(),
            name: "a".into(),
            ext: "jpg".into(),
            size: 10,
            mtime: 1,
            width: 100,
            height: 100,
            taken_at: 1,
            camera: String::new(),
            lens: String::new(),
            gps_lat: None,
            gps_lon: None,
            orientation: 1,
            doc: false,
        };
        let id1 = s.upsert_image_item(&meta).unwrap().0;
        let mut meta2 = meta.clone();
        meta2.path = "/x/b.jpg".into();
        meta2.name = "b".into();
        let id2 = s.upsert_image_item(&meta2).unwrap().0;
        s.set_image_phash(id1, "ffffffffffffffff").unwrap();
        s.set_image_phash(id2, "fffffffffffffffe").unwrap(); // 与 id1 距离 1
        let groups = s.image_similar_groups(2).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 2);
    }

    #[test]
    fn similar_groups_transitive_closure() {
        // a-b 距离 1,b-c 距离 1,a-c 距离 2 → 并查集应合并为一个三张组
        let s = open();
        let d = s.add_image_dir("/x", false).unwrap();
        let mut ids = Vec::new();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            ids.push(
                s.upsert_image_item(&meta(d.id, &format!("/x/{name}"), name, 10, false))
                    .unwrap()
                    .0,
            );
        }
        s.set_image_phash(ids[0], "0000000000000000").unwrap();
        s.set_image_phash(ids[1], "0000000000000001").unwrap();
        s.set_image_phash(ids[2], "0000000000000003").unwrap();
        let groups = s.image_similar_groups(1).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 3);
    }
}
