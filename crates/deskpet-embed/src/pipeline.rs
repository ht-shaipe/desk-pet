//! 嵌入管线：内存向量缓存、标题对账（reconcile）、余弦检索。
//!
//! 缓存按 `(kind, item_id)` 键常驻内存，reconcile 与检索共用；持久层为
//! `title_vector` 表（按 embed_model 标签隔离）。对账流程：
//! 清旧模型/孤儿向量 → 找缺失或改名条目 → 分批嵌入写库并同步缓存。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use deskpet_store::{EmbedConfig, Store, TitleSummary, TitleVectorInput};

use crate::model::LocalModel;
use crate::{EmbedError, Result, SemanticHit};
use crate::{api, bytes_to_vec, dot, model_label, title_hash, vec_to_bytes};

/// 测试桩的固定映射函数类型（文本批 → 向量批）。
#[cfg(test)]
type MockEmbedFn = dyn Fn(&[String]) -> Result<Vec<Vec<f32>>> + Send + Sync;

/// 嵌入来源（由 EmbedConfig 构建，供 reconcile / search 共用）。
pub enum EmbedSource {
    /// 方案 A：OpenAI 兼容 /embeddings
    Api {
        base_url: String,
        api_key: String,
        model: String,
    },
    /// 方案 B：本地 bge-small-zh（已加载的模型句柄）
    Local(Arc<LocalModel>),
    /// 测试桩：固定映射函数
    #[cfg(test)]
    Mock(Arc<MockEmbedFn>),
}

impl EmbedSource {
    /// 单批嵌入条数上限。
    pub fn batch_size(&self) -> usize {
        match self {
            EmbedSource::Api { .. } => 64,
            EmbedSource::Local(_) => 32,
            #[cfg(test)]
            EmbedSource::Mock(_) => 4,
        }
    }

    /// 批间停顿（API 限速；本地无需）。
    pub fn batch_pause(&self) -> Option<Duration> {
        match self {
            EmbedSource::Api { .. } => Some(Duration::from_millis(200)),
            EmbedSource::Local(_) => None,
            #[cfg(test)]
            EmbedSource::Mock(_) => None,
        }
    }

    /// 批量嵌入 + L2 归一化（各来源内部保证归一化）。
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        match self {
            EmbedSource::Api {
                base_url,
                api_key,
                model,
            } => api::embed_via_api(base_url, api_key, model, texts),
            EmbedSource::Local(m) => m.embed_batch(texts),
            #[cfg(test)]
            EmbedSource::Mock(f) => f(texts),
        }
    }
}

/// 对账统计。
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct ReconcileStats {
    /// 本次嵌入（新增 + 改名重嵌）条数
    pub embedded: usize,
    /// 清理孤儿向量行数（条目已从索引删除）
    pub removed_orphans: u64,
    /// 清理旧模型标签向量行数
    pub removed_stale_model: u64,
    /// 当前文档 + 图片条目总数
    pub total_items: usize,
}

/// 缓存向量条目。
#[derive(Clone, Debug)]
struct CachedVec {
    kind: String,
    item_id: i64,
    name: String,
    path: String,
    vec: Vec<f32>,
}

struct PipelineInner {
    cache: HashMap<(String, i64), CachedVec>,
    model_label: String,
    dims: u32,
    local_model: Option<Arc<LocalModel>>,
}

/// 嵌入管线（跨线程共享：AppState 持有一个实例）。
pub struct EmbedPipeline {
    inner: Mutex<PipelineInner>,
}

fn lock_store(store: &Mutex<Store>) -> Result<MutexGuard<'_, Store>> {
    store
        .lock()
        .map_err(|_| EmbedError::Internal("存储锁中毒".into()))
}

impl Default for EmbedPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl EmbedPipeline {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(PipelineInner {
                cache: HashMap::new(),
                model_label: String::new(),
                dims: 0,
                local_model: None,
            }),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, PipelineInner>> {
        self.inner
            .lock()
            .map_err(|_| EmbedError::Internal("管线锁中毒".into()))
    }

    /// 设置当前模型标签；标签变化即清空缓存（换模型后旧向量不可比）。
    pub fn set_model_label(&self, label: &str) {
        if let Ok(mut inner) = self.lock()
            && inner.model_label != label
        {
            inner.cache.clear();
            inner.model_label = label.to_string();
            inner.dims = 0;
        }
    }

    /// 当前模型标签。
    pub fn model_label(&self) -> String {
        self.lock()
            .map(|i| i.model_label.clone())
            .unwrap_or_default()
    }

    /// 缓存条数与维度（状态展示用）。
    pub fn cache_stats(&self) -> (usize, u32) {
        match self.lock() {
            Ok(inner) => (inner.cache.len(), inner.dims),
            Err(_) => (0, 0),
        }
    }

    /// 从库重建缓存（启动 / 切换来源后调用），返回缓存条数。
    /// 只读当前标签的向量行；条目已删除的孤儿行跳过（reconcile 负责清理）。
    pub fn reload(&self, store: &Mutex<Store>) -> Result<usize> {
        let label = self.model_label();
        if label.is_empty() {
            return Ok(0);
        }
        let (rows, docs, images) = {
            let s = lock_store(store)?;
            (
                s.load_title_vectors(&label)?,
                s.list_doc_titles()?,
                s.list_image_titles()?,
            )
        };
        let mut titles: HashMap<(String, i64), TitleSummary> = HashMap::new();
        for t in docs {
            titles.insert(("doc".to_string(), t.id), t);
        }
        for t in images {
            titles.insert(("image".to_string(), t.id), t);
        }
        let mut cache: HashMap<(String, i64), CachedVec> = HashMap::new();
        let mut dims = 0u32;
        for r in rows {
            let Some(t) = titles.get(&(r.kind.clone(), r.item_id)) else {
                continue;
            };
            if dims == 0 {
                dims = r.dims;
            }
            cache.insert(
                (r.kind.clone(), r.item_id),
                CachedVec {
                    kind: r.kind,
                    item_id: r.item_id,
                    name: t.name.clone(),
                    path: t.path.clone(),
                    vec: bytes_to_vec(&r.vec),
                },
            );
        }
        let n = cache.len();
        if let Ok(mut inner) = self.lock() {
            inner.cache = cache;
            inner.dims = dims;
        }
        Ok(n)
    }

    /// 标题对账：清旧模型/孤儿 → 找缺失或改名条目 → 分批嵌入写库并同步缓存。
    /// `progress(done, total)` 每批完成回调；cancel 置位中止（已完成批次保留）。
    pub fn reconcile(
        &self,
        store: &Mutex<Store>,
        config: &EmbedConfig,
        source: &EmbedSource,
        progress: &dyn Fn(usize, usize),
        cancel: &AtomicBool,
    ) -> Result<ReconcileStats> {
        let label = model_label(config);
        if label.is_empty() {
            return Err(EmbedError::Internal("嵌入来源未启用".into()));
        }
        let mut stats = ReconcileStats::default();
        // 1. 清旧模型标签向量与孤儿行
        {
            let s = lock_store(store)?;
            stats.removed_stale_model = s.delete_title_vectors_where_model_not(&label)?;
            stats.removed_orphans = s.delete_orphan_title_vectors(&label)?;
        }
        self.set_model_label(&label);
        // 2. 拉标题与现有向量哈希
        let (docs, images, existing) = {
            let s = lock_store(store)?;
            (
                s.list_doc_titles()?,
                s.list_image_titles()?,
                s.load_title_vectors(&label)?,
            )
        };
        stats.total_items = docs.len() + images.len();
        let hashes: HashMap<(String, i64), String> = existing
            .into_iter()
            .map(|r| ((r.kind, r.item_id), r.title_hash))
            .collect();
        // 3. 修剪缓存孤儿 + 组装待嵌清单（缺失或 title_hash 变化）
        let mut live: HashSet<(String, i64)> = HashSet::new();
        struct Pending {
            kind: &'static str,
            item_id: i64,
            name: String,
            path: String,
            hash: String,
        }
        let mut pending: Vec<Pending> = Vec::new();
        for (kind, list) in [("doc", docs), ("image", images)] {
            for t in list {
                live.insert((kind.to_string(), t.id));
                let hash = title_hash(&t.name);
                let fresh = hashes
                    .get(&(kind.to_string(), t.id))
                    .is_some_and(|h| h == &hash);
                if !fresh {
                    pending.push(Pending {
                        kind,
                        item_id: t.id,
                        name: t.name,
                        path: t.path,
                        hash,
                    });
                }
            }
        }
        if let Ok(mut inner) = self.lock() {
            inner.cache.retain(|k, _| live.contains(k));
        }
        // 4. 分批嵌入 → 写库 → 同步缓存 → 进度
        let batch = source.batch_size();
        let total = pending.len();
        let mut done = 0usize;
        for chunk in pending.chunks(batch) {
            if cancel.load(Ordering::Relaxed) {
                return Err(EmbedError::Cancelled);
            }
            let texts: Vec<String> = chunk.iter().map(|p| p.name.clone()).collect();
            let vecs = source.embed(&texts)?;
            if vecs.len() != chunk.len() {
                return Err(EmbedError::Internal("嵌入返回数量与输入不一致".into()));
            }
            let mut rows: Vec<TitleVectorInput> = Vec::with_capacity(chunk.len());
            let mut cached: Vec<(&Pending, Vec<f32>)> = Vec::with_capacity(chunk.len());
            let mut dims = 0u32;
            for (p, v) in chunk.iter().zip(vecs) {
                dims = v.len() as u32;
                rows.push(TitleVectorInput {
                    kind: p.kind.to_string(),
                    item_id: p.item_id,
                    dims,
                    vec: vec_to_bytes(&v),
                    embed_model: label.clone(),
                    title_hash: p.hash.clone(),
                });
                cached.push((p, v));
            }
            {
                let s = lock_store(store)?;
                s.upsert_title_vectors(&rows)?;
            }
            {
                let mut inner = self.lock()?;
                inner.dims = dims;
                for (p, v) in cached {
                    inner.cache.insert(
                        (p.kind.to_string(), p.item_id),
                        CachedVec {
                            kind: p.kind.to_string(),
                            item_id: p.item_id,
                            name: p.name.clone(),
                            path: p.path.clone(),
                            vec: v,
                        },
                    );
                }
            }
            done += chunk.len();
            stats.embedded = done;
            progress(done, total);
            if let Some(pause) = source.batch_pause() {
                std::thread::sleep(pause);
            }
        }
        Ok(stats)
    }

    /// 语义检索：嵌入 query → 缓存余弦 top-k（低于阈值过滤）。
    pub fn search(
        &self,
        source: &EmbedSource,
        query: &str,
        top_k: usize,
        threshold: f32,
    ) -> Result<Vec<SemanticHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let vecs = source.embed(&[q.to_string()])?;
        let qv = vecs
            .into_iter()
            .next()
            .ok_or_else(|| EmbedError::Internal("嵌入返回为空".into()))?;
        let inner = self.lock()?;
        if inner.model_label.is_empty() || inner.cache.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits: Vec<SemanticHit> = inner
            .cache
            .values()
            .map(|c| SemanticHit {
                kind: c.kind.clone(),
                item_id: c.item_id,
                name: c.name.clone(),
                path: c.path.clone(),
                score: dot(&qv, &c.vec),
            })
            .filter(|h| h.score >= threshold)
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(top_k);
        Ok(hits)
    }

    /// 取已加载的本地模型；未加载时从 `dir` 加载并缓存（一次）。
    pub fn local_model(&self, dir: &Path) -> Result<Arc<LocalModel>> {
        let mut inner = self.lock()?;
        if let Some(m) = &inner.local_model {
            return Ok(m.clone());
        }
        let m = Arc::new(LocalModel::load(dir)?);
        inner.local_model = Some(m.clone());
        Ok(m)
    }

    /// 丢弃已加载的本地模型（重新下载后调用）。
    pub fn reset_local_model(&self) {
        if let Ok(mut inner) = self.lock() {
            inner.local_model = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskpet_store::DocItemMeta;

    fn store() -> Mutex<Store> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        Mutex::new(Store::open(&path).unwrap())
    }

    fn add_doc(s: &Mutex<Store>, dir_id: i64, path: &str, name: &str) -> i64 {
        let st = lock_store(s).unwrap();
        let (id, _) = st
            .add_doc_item(&DocItemMeta {
                dir_id,
                path: path.into(),
                name: name.into(),
                ext: "pdf".into(),
                size: 1,
                mtime: 1,
            })
            .unwrap();
        id
    }

    fn add_doc_dir(s: &Mutex<Store>) -> i64 {
        let st = lock_store(s).unwrap();
        st.add_doc_dir("/t").unwrap().id
    }

    /// 测试嵌入：名称含 "invoice" → [1,0]，含 "发票" → [0.9,0.1] 归一化后，其余 [0,1]。
    fn mock_source() -> EmbedSource {
        EmbedSource::Mock(Arc::new(|texts: &[String]| {
            Ok(texts
                .iter()
                .map(|t| {
                    let mut v = if t.contains("invoice") {
                        vec![1.0, 0.0]
                    } else if t.contains("发票") {
                        vec![0.9, 0.1]
                    } else {
                        vec![0.0, 1.0]
                    };
                    crate::l2_normalize(&mut v);
                    v
                })
                .collect())
        }))
    }

    fn config(source: &str) -> EmbedConfig {
        EmbedConfig {
            source: source.into(),
            ..Default::default()
        }
    }

    #[test]
    fn reconcile_embeds_missing_and_reloads() {
        let s = store();
        let d = add_doc_dir(&s);
        add_doc(&s, d, "/t/invoice_2024.pdf", "invoice_2024.pdf");
        add_doc(&s, d, "/t/notes.pdf", "notes.pdf");
        let p = EmbedPipeline::new();
        p.set_model_label("local:bge-small-zh-v1.5");
        let cancel = AtomicBool::new(false);
        let cfg = config("local");
        let last = std::cell::Cell::new((0usize, 0usize));
        let stats = p
            .reconcile(
                &s,
                &cfg,
                &mock_source(),
                &|done, total| last.set((done, total)),
                &cancel,
            )
            .unwrap();
        assert_eq!(stats.embedded, 2);
        assert_eq!(last.get(), (2, 2));
        // 持久化生效：新管线 reload 能重建缓存
        let p2 = EmbedPipeline::new();
        p2.set_model_label("local:bge-small-zh-v1.5");
        assert_eq!(p2.reload(&s).unwrap(), 2);
        // 幂等：再次对账无新嵌入
        let stats = p
            .reconcile(&s, &cfg, &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        assert_eq!(stats.embedded, 0, "全部已向量化");
    }

    #[test]
    fn rename_triggers_reembed() {
        let s = store();
        let d = add_doc_dir(&s);
        let id = add_doc(&s, d, "/t/a.pdf", "invoice_old.pdf");
        let p = EmbedPipeline::new();
        p.set_model_label("local:bge-small-zh-v1.5");
        let cancel = AtomicBool::new(false);
        p.reconcile(&s, &config("local"), &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        // 改名（doc 索引只增不改 → 模拟：删旧行建新行）
        {
            let st = lock_store(&s).unwrap();
            st.delete_doc_item(id).unwrap();
        }
        add_doc(&s, d, "/t/a.pdf", "invoice_new.pdf");
        let stats = p
            .reconcile(&s, &config("local"), &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        assert_eq!(stats.embedded, 1, "改名条目重新嵌入");
        assert_eq!(stats.removed_orphans, 1, "旧条目向量被清理");
    }

    #[test]
    fn search_ranks_and_filters() {
        let s = store();
        let d = add_doc_dir(&s);
        add_doc(&s, d, "/t/invoice_2024.pdf", "invoice_2024.pdf");
        add_doc(&s, d, "/t/notes.pdf", "notes.pdf");
        add_doc(&s, d, "/t/发票模板.pdf", "发票模板.pdf");
        let p = EmbedPipeline::new();
        p.set_model_label("local:bge-small-zh-v1.5");
        let cancel = AtomicBool::new(false);
        p.reconcile(&s, &config("local"), &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        // 查询 "发票"（mock 与发票类同向）→ 命中发票模板与 invoice
        let hits = p.search(&mock_source(), "我的发票", 6, 0.4).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].name, "发票模板.pdf", "余弦最高者第一");
        assert!(hits.iter().any(|h| h.name == "invoice_2024.pdf"));
        assert!(hits.iter().all(|h| h.score >= 0.4), "阈值过滤");
        // 阈值调高到不可能 → 空
        assert!(p.search(&mock_source(), "x", 6, 2.0).unwrap().is_empty());
        // 空查询直接空
        assert!(p.search(&mock_source(), "  ", 6, 0.0).unwrap().is_empty());
    }

    #[test]
    fn model_switch_clears_cache_and_old_rows() {
        let s = store();
        let d = add_doc_dir(&s);
        add_doc(&s, d, "/t/a.pdf", "invoice_a.pdf");
        let p = EmbedPipeline::new();
        let cancel = AtomicBool::new(false);
        // 先 local
        p.reconcile(&s, &config("local"), &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        assert_eq!(p.cache_stats().0, 1);
        // 切 api（同 mock）：标签变化 → 旧标签行被清，条目重嵌
        let mut api_cfg = config("api");
        api_cfg.api_model = "emb".into();
        api_cfg.api_base_url = "https://x/v1".into();
        let stats = p
            .reconcile(&s, &api_cfg, &mock_source(), &|_, _| {}, &cancel)
            .unwrap();
        assert_eq!(stats.removed_stale_model, 1, "旧标签向量清除");
        assert_eq!(stats.embedded, 1, "新标签重新嵌入");
        {
            let st = lock_store(&s).unwrap();
            assert_eq!(st.count_title_vectors("api:emb@https://x/v1").unwrap(), 1);
        }
    }

    #[test]
    fn reconcile_cancelled_midway() {
        let s = store();
        let d = add_doc_dir(&s);
        for i in 0..6 {
            add_doc(&s, d, &format!("/t/n{i}.pdf"), &format!("notes{i}.pdf"));
        }
        let p = EmbedPipeline::new();
        p.set_model_label("local:bge-small-zh-v1.5");
        let cancel = AtomicBool::new(false);
        // 第一批（4 条）后取消：mock batch_size = 4
        let cfg = config("local");
        let result = p.reconcile(
            &s,
            &cfg,
            &mock_source(),
            &|_, _| {
                cancel.store(true, Ordering::Relaxed);
            },
            &cancel,
        );
        assert!(matches!(result, Err(EmbedError::Cancelled)));
        let (cached, _) = p.cache_stats();
        assert_eq!(cached, 4, "已完成批次保留");
    }

    #[test]
    fn disabled_source_rejects_reconcile() {
        let s = store();
        let p = EmbedPipeline::new();
        let cancel = AtomicBool::new(false);
        assert!(
            p.reconcile(&s, &config("off"), &mock_source(), &|_, _| {}, &cancel)
                .is_err()
        );
    }
}
