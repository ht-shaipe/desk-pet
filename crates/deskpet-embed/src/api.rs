//! OpenAI 兼容 `/embeddings` 接口调用（方案 A：用户自配接口）。

use std::time::Duration;

use crate::{EmbedError, Result, l2_normalize};

/// `/embeddings` 响应（OpenAI 兼容格式，仅取需要的字段）。
#[derive(serde::Deserialize)]
struct EmbeddingsResponse {
    data: Vec<EmbeddingItem>,
}

#[derive(serde::Deserialize)]
struct EmbeddingItem {
    index: usize,
    embedding: Vec<f64>,
}

/// 连接复用：进程内共享一个 blocking client（rustls，无系统 OpenSSL 依赖）。
/// 返回克隆（内部 Arc，开销可忽略）；构建失败信息缓存后原样复用。
fn client() -> Result<reqwest::blocking::Client> {
    static CLIENT: std::sync::OnceLock<std::result::Result<reqwest::blocking::Client, String>> =
        std::sync::OnceLock::new();
    let cached: &std::result::Result<reqwest::blocking::Client, String> =
        CLIENT.get_or_init(|| {
            reqwest::blocking::Client::builder()
                .user_agent("DeskPet")
                .timeout(Duration::from_secs(60))
                .connect_timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| e.to_string())
        });
    match cached {
        Ok(c) => Ok(c.clone()),
        Err(msg) => Err(EmbedError::Api(format!("HTTP 客户端初始化失败：{msg}"))),
    }
}

/// 批量嵌入并 L2 归一化。返回顺序与输入一致；空输入直接返回空。
pub fn embed_via_api(
    base_url: &str,
    api_key: &str,
    model: &str,
    texts: &[String],
) -> Result<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let base = base_url.trim().trim_end_matches('/');
    let url = format!("{base}/embeddings");
    let resp = client()?
        .post(&url)
        .bearer_auth(api_key)
        .json(&serde_json::json!({ "model": model, "input": texts }))
        .send()?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().unwrap_or_default();
        return Err(EmbedError::Api(format!(
            "HTTP {status}: {}",
            truncate(&body, 300)
        )));
    }
    let parsed: EmbeddingsResponse = resp.json()?;
    if parsed.data.len() != texts.len() {
        return Err(EmbedError::Api(format!(
            "embeddings 返回 {} 条，期望 {} 条",
            parsed.data.len(),
            texts.len()
        )));
    }
    let mut items = parsed.data;
    items.sort_by_key(|i| i.index);
    Ok(items
        .into_iter()
        .map(|i| {
            let mut v: Vec<f32> = i.embedding.iter().map(|&x| x as f32).collect();
            l2_normalize(&mut v);
            v
        })
        .collect())
}

fn truncate(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_by_chars() {
        assert_eq!(truncate("abcdef", 3), "abc");
        assert_eq!(truncate("中文测试", 2), "中文");
        assert_eq!(truncate("短", 5), "短");
    }
}
