//! 标题向量索引：文档/图片文件名嵌入向量的持久化（快捷搜索语义检索用）。
//!
//! 向量按 (kind, item_id) 唯一存储，`embed_model` 标签区分嵌入来源
//! （local:bge-small-zh-v1.5 / api:{model}@{base}），切换来源即换标签，
//! 旧标签向量由 pipeline 在对账时清除。`title_hash` 为文件名 blake3 摘要，
//! 重命名后对账检测到哈希变化即重新嵌入。

use rusqlite::params;

use crate::Result;
use crate::store::Store;

/// 向量写入行。
#[derive(Debug, Clone)]
pub struct TitleVectorInput {
    /// "doc" | "image"
    pub kind: String,
    pub item_id: i64,
    pub dims: u32,
    /// f32 小端字节（已 L2 归一化）
    pub vec: Vec<u8>,
    pub embed_model: String,
    pub title_hash: String,
}

/// 向量读取行。
#[derive(Debug, Clone)]
pub struct TitleVectorRow {
    pub kind: String,
    pub item_id: i64,
    pub dims: u32,
    pub vec: Vec<u8>,
    pub embed_model: String,
    pub title_hash: String,
}

/// 标题摘要（pipeline 对账/缓存构建用）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TitleSummary {
    pub id: i64,
    pub name: String,
    pub path: String,
}

impl Store {
    /// 文档标题列表（id, name, path），语义向量化对账用。
    pub fn list_doc_titles(&self) -> Result<Vec<TitleSummary>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, path FROM doc_item ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(TitleSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                path: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 图片标题列表（id, name, path），语义向量化对账用。
    pub fn list_image_titles(&self) -> Result<Vec<TitleSummary>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, path FROM image_item ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(TitleSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                path: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 批量 upsert 向量（单事务），返回写入行数。
    pub fn upsert_title_vectors(&self, rows: &[TitleVectorInput]) -> Result<u64> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO title_vector (kind, item_id, dims, vec, embed_model, title_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (kind, item_id) DO UPDATE SET
                   dims = excluded.dims, vec = excluded.vec,
                   embed_model = excluded.embed_model, title_hash = excluded.title_hash",
            )?;
            for r in rows {
                stmt.execute(params![
                    r.kind,
                    r.item_id,
                    r.dims as i64,
                    r.vec,
                    r.embed_model,
                    r.title_hash
                ])?;
            }
        }
        tx.commit()?;
        Ok(rows.len() as u64)
    }

    /// 读指定模型的全部向量行。
    pub fn load_title_vectors(&self, embed_model: &str) -> Result<Vec<TitleVectorRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT kind, item_id, dims, vec, embed_model, title_hash
             FROM title_vector WHERE embed_model = ?1 ORDER BY kind, item_id",
        )?;
        let rows = stmt.query_map(params![embed_model], |row| {
            Ok(TitleVectorRow {
                kind: row.get(0)?,
                item_id: row.get(1)?,
                dims: row.get::<_, i64>(2)?.max(0) as u32,
                vec: row.get(3)?,
                embed_model: row.get(4)?,
                title_hash: row.get(5)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// 清孤儿：删除当前模型下条目已不存在的向量（doc 条目删自 doc_item、image 同理），
    /// 返回删除行数。
    pub fn delete_orphan_title_vectors(&self, embed_model: &str) -> Result<u64> {
        let n = self.conn.execute(
            "DELETE FROM title_vector WHERE embed_model = ?1 AND (
               (kind = 'doc' AND item_id NOT IN (SELECT id FROM doc_item)) OR
               (kind = 'image' AND item_id NOT IN (SELECT id FROM image_item))
             )",
            params![embed_model],
        )?;
        Ok(n as u64)
    }

    /// 删除非当前模型的全部向量（切换嵌入来源后清旧标签），返回删除行数。
    pub fn delete_title_vectors_where_model_not(&self, embed_model: &str) -> Result<u64> {
        let n = self.conn.execute(
            "DELETE FROM title_vector WHERE embed_model != ?1",
            params![embed_model],
        )?;
        Ok(n as u64)
    }

    /// 计数指定模型的向量行。
    pub fn count_title_vectors(&self, embed_model: &str) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM title_vector WHERE embed_model = ?1",
            params![embed_model],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Store {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        Store::open(&path).unwrap()
    }

    fn vec_row(kind: &str, item_id: i64, model: &str, hash: &str) -> TitleVectorInput {
        TitleVectorInput {
            kind: kind.into(),
            item_id,
            dims: 2,
            vec: vec![1, 0, 0, 0, 0, 0, 0, 0],
            embed_model: model.into(),
            title_hash: hash.into(),
        }
    }

    #[test]
    fn upsert_is_idempotent_and_load_filters_by_model() {
        let s = open();
        s.upsert_title_vectors(&[vec_row("doc", 1, "local:bge", "h1")])
            .unwrap();
        // 同主键重复写入：覆盖而非报错
        s.upsert_title_vectors(&[vec_row("doc", 1, "local:bge", "h2")])
            .unwrap();
        s.upsert_title_vectors(&[vec_row("image", 5, "api:m@u", "h3")])
            .unwrap();

        let local = s.load_title_vectors("local:bge").unwrap();
        assert_eq!(local.len(), 1);
        assert_eq!(local[0].title_hash, "h2", "同主键后写覆盖");

        let api = s.load_title_vectors("api:m@u").unwrap();
        assert_eq!(api.len(), 1);
        assert_eq!(api[0].kind, "image");
        assert_eq!(s.count_title_vectors("local:bge").unwrap(), 1);
    }

    #[test]
    fn orphan_cleanup_by_item_tables() {
        let s = open();
        let d = s.add_doc_dir("/x").unwrap();
        let (live_id, _) = s
            .add_doc_item(&crate::docs::DocItemMeta {
                dir_id: d.id,
                path: "/x/a.pdf".into(),
                name: "a.pdf".into(),
                ext: "pdf".into(),
                size: 1,
                mtime: 1,
            })
            .unwrap();
        // live 与孤儿各一行
        s.upsert_title_vectors(&[
            vec_row("doc", live_id, "local:bge", "h1"),
            vec_row("doc", 999, "local:bge", "h2"),
        ])
        .unwrap();
        // image 孤儿（image_item 表为空）
        s.upsert_title_vectors(&[vec_row("image", 7, "local:bge", "h3")])
            .unwrap();

        let removed = s.delete_orphan_title_vectors("local:bge").unwrap();
        assert_eq!(removed, 2);
        let left = s.load_title_vectors("local:bge").unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].item_id, live_id);
    }

    #[test]
    fn model_switch_clears_old_rows() {
        let s = open();
        s.upsert_title_vectors(&[
            vec_row("doc", 1, "local:bge", "h1"),
            vec_row("doc", 2, "api:m@u", "h2"),
        ])
        .unwrap();
        let removed = s.delete_title_vectors_where_model_not("local:bge").unwrap();
        assert_eq!(removed, 1);
        assert_eq!(s.count_title_vectors("api:m@u").unwrap(), 0);
        assert_eq!(s.count_title_vectors("local:bge").unwrap(), 1);
    }

    #[test]
    fn list_titles_returns_name_and_path() {
        let s = open();
        let d = s.add_doc_dir("/x").unwrap();
        s.add_doc_item(&crate::docs::DocItemMeta {
            dir_id: d.id,
            path: "/x/a.pdf".into(),
            name: "a.pdf".into(),
            ext: "pdf".into(),
            size: 1,
            mtime: 1,
        })
        .unwrap();
        let titles = s.list_doc_titles().unwrap();
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].name, "a.pdf");
        assert_eq!(titles[0].path, "/x/a.pdf");
        assert!(s.list_image_titles().unwrap().is_empty());
    }
}
