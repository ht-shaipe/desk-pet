//! 语义搜索嵌入管线：文档/图片标题 → 向量（API 或本地 bge-small-zh）→ 余弦检索。
//!
//! 两种嵌入来源由 `EmbedConfig.source` 决定：
//! - `api`：OpenAI 兼容 `/embeddings`（用户自配 base_url/api_key/model）；
//! - `local`：bge-small-zh-v1.5（candle CPU 推理，模型文件按需下载）。
//!
//! 向量按 `embed_model` 标签隔离存储（`title_vector` 表），切换来源即换标签。

pub mod api;
pub mod download;
pub mod model;
pub mod pipeline;
pub mod tokenizer;

pub use api::embed_via_api;
pub use download::{MODEL_FILES, MODEL_REPO, download_model, model_files_ready};
pub use model::LocalModel;
pub use pipeline::{EmbedPipeline, EmbedSource, ReconcileStats};
pub use tokenizer::WordPieceTokenizer;

use deskpet_store::EmbedConfig;

/// 本地模型标签（title_vector.embed_model 取值）。
pub const LOCAL_MODEL_LABEL: &str = "local:bge-small-zh-v1.5";
/// 本地模型产物目录名（app data 下 models/ 内）。
pub const LOCAL_MODEL_DIR_NAME: &str = "bge-small-zh-v1.5";
/// 语义命中阈值（余弦相似度低于此值不展示）。
pub const SEMANTIC_THRESHOLD: f32 = 0.40;
/// 快捷搜索语义命中条数默认上限。
pub const SEMANTIC_TOP_K: usize = 6;

/// 嵌入管线错误。
#[derive(thiserror::Error, Debug)]
pub enum EmbedError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("存储: {0}")]
    Store(#[from] deskpet_store::StoreError),
    #[error("模型: {0}")]
    Model(String),
    #[error("接口: {0}")]
    Api(String),
    #[error("已取消")]
    Cancelled,
    #[error("{0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, EmbedError>;

/// 语义命中行（快捷搜索消费）。
#[derive(Clone, Debug, serde::Serialize)]
pub struct SemanticHit {
    /// "doc" | "image"
    pub kind: String,
    pub item_id: i64,
    pub name: String,
    pub path: String,
    /// 余弦相似度 0..1
    pub score: f32,
}

/// 嵌入来源标签（title_vector.embed_model 列取值）；source 为 off 返回空串。
pub fn model_label(config: &EmbedConfig) -> String {
    match config.source.as_str() {
        "api" if !config.api_model.is_empty() => {
            format!("api:{}@{}", config.api_model, config.api_base_url)
        }
        "local" => LOCAL_MODEL_LABEL.to_string(),
        _ => String::new(),
    }
}

/// 标题哈希（blake3 hex，重命名检测）。
pub fn title_hash(name: &str) -> String {
    blake3::hash(name.as_bytes()).to_hex().to_string()
}

/* ---------------- 向量工具 ---------------- */

/// f32 切片 → 小端字节（title_vector.vec BLOB 存储格式）。
pub fn vec_to_bytes(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// 小端字节 → f32 向量（尾部不足 4 字节截断）。
pub fn bytes_to_vec(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// 就地 L2 归一化（零向量原样保留）。
pub fn l2_normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > f32::EPSILON {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

/// 点积（归一化向量点积即余弦相似度）；长度不一致返回 0。
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec_bytes_roundtrip() {
        let v = vec![0.5, -1.25, 3.0];
        let b = vec_to_bytes(&v);
        assert_eq!(b.len(), 12);
        let back = bytes_to_vec(&b);
        assert_eq!(v, back);
        assert!(bytes_to_vec(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn normalize_and_dot() {
        let mut a = vec![3.0, 4.0];
        l2_normalize(&mut a);
        assert!((a[0] - 0.6).abs() < 1e-6 && (a[1] - 0.8).abs() < 1e-6);
        assert!((dot(&a, &a) - 1.0).abs() < 1e-6, "归一化后自点积为 1");
        assert_eq!(dot(&[1.0], &[1.0, 2.0]), 0.0, "长度不一致为 0");
        let mut zero = vec![0.0, 0.0];
        l2_normalize(&mut zero);
        assert_eq!(zero, vec![0.0, 0.0], "零向量原样保留");
    }

    #[test]
    fn model_label_by_source() {
        let mut cfg = EmbedConfig::default();
        assert_eq!(model_label(&cfg), "");
        cfg.source = "off".into();
        assert_eq!(model_label(&cfg), "");
        cfg.source = "local".into();
        assert_eq!(model_label(&cfg), LOCAL_MODEL_LABEL);
        cfg.source = "api".into();
        cfg.api_model = "text-embedding-3-small".into();
        cfg.api_base_url = "https://api.openai.com/v1".into();
        assert_eq!(
            model_label(&cfg),
            "api:text-embedding-3-small@https://api.openai.com/v1"
        );
        cfg.api_model.clear();
        assert_eq!(model_label(&cfg), "", "api 未配模型名视为未启用");
    }

    #[test]
    fn title_hash_is_stable_and_sensitive() {
        assert_eq!(title_hash("a.pdf"), title_hash("a.pdf"));
        assert_ne!(title_hash("a.pdf"), title_hash("b.pdf"));
        assert_eq!(title_hash("").len(), 64, "blake3 hex 长度");
    }
}
