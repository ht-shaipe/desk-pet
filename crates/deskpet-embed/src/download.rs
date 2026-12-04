//! 本地模型按需下载：bge-small-zh-v1.5 的 config.json / vocab.txt / 权重文件。
//!
//! 来源为 HuggingFace 模型仓库的 resolve 链接，支持镜像前缀（`EmbedConfig.download_base`，
//! 国内网络可配镜像域名）。流式下载带进度与取消，`.part` 临时文件写满后原子 rename，
//! 失败不留脏文件；已完整的文件跳过（近似断点续传，按文件粒度）。

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{EmbedError, Result};

/// HuggingFace 模型仓库（org/repo）。
pub const MODEL_REPO: &str = "BAAI/bge-small-zh-v1.5";
/// 官方下载域名（镜像前缀缺省时的 base）。
pub const HF_HOST: &str = "https://huggingface.co";
/// 需要下载的文件（仓库内相对路径；权重优先 safetensors，404 时回退 pth）。
pub const MODEL_FILES: &[&str] = &["config.json", "vocab.txt", "model.safetensors"];
/// 权重回退文件名（老仓库无 safetensors 时）。
pub const WEIGHT_FALLBACK: &str = "pytorch_model.bin";

/// 下载进度（跨文件累计）。
#[derive(Clone, Debug, serde::Serialize)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: u64,
    /// 当前正在下载的文件名
    pub file: String,
}

fn file_url(mirror: Option<&str>, file: &str) -> String {
    let base = mirror
        .map(str::to_string)
        .unwrap_or_else(|| HF_HOST.to_string());
    format!(
        "{}/{MODEL_REPO}/resolve/main/{file}",
        base.trim().trim_end_matches('/')
    )
}

/// 模型文件是否齐全（可加载推理）。
pub fn model_files_ready(dir: &Path) -> bool {
    dir.join("config.json").is_file()
        && dir.join("vocab.txt").is_file()
        && (dir.join("model.safetensors").is_file() || dir.join(WEIGHT_FALLBACK).is_file())
}

fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent("DeskPet")
        // 大文件整体不限时，仅限制建连
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(EmbedError::Http)
}

/// HEAD 探测远端文件是否存在及其大小；不存在返回 None，大小未知返回 0。
fn probe(client: &reqwest::blocking::Client, url: &str) -> Result<Option<u64>> {
    let resp = client.head(url).send()?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let size = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    Ok(Some(size))
}

/// 下载模型文件到 `dir`。已齐全直接返回；progress 按块回调（累计值）；
/// cancel 置位即中止（`.part` 清理，已完成的文件保留）。
pub fn download_model(
    dir: &Path,
    mirror: Option<&str>,
    progress: &dyn Fn(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<()> {
    if model_files_ready(dir) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let client = http_client()?;

    // 权重文件名：优先 safetensors，仓库无此文件时回退 pth
    let st_url = file_url(mirror, "model.safetensors");
    let weight_file: String = match probe(&client, &st_url)? {
        Some(_) => "model.safetensors".to_string(),
        None => {
            let pth_url = file_url(mirror, WEIGHT_FALLBACK);
            match probe(&client, &pth_url)? {
                Some(_) => WEIGHT_FALLBACK.to_string(),
                None => {
                    return Err(EmbedError::Api(format!(
                        "模型仓库无权重文件（{MODEL_REPO}）"
                    )))
                }
            }
        }
    };
    let files: Vec<String> = vec![
        "config.json".to_string(),
        "vocab.txt".to_string(),
        weight_file,
    ];

    // 先取全部远端大小，给前端一个稳定的 total
    let mut total: u64 = 0;
    let mut sizes: Vec<u64> = Vec::with_capacity(files.len());
    for f in &files {
        let size = probe(&client, &file_url(mirror, f))?
            .unwrap_or(0);
        sizes.push(size);
        total += size;
    }

    let mut done_all: u64 = 0;
    for (i, file) in files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(EmbedError::Cancelled);
        }
        let target = dir.join(file);
        // 已下载完整（大小一致）则跳过
        let local_size = target.metadata().map(|m| m.len()).unwrap_or(0);
        if target.is_file() && (sizes[i] == 0 || local_size == sizes[i]) {
            done_all += local_size;
            progress(DownloadProgress {
                downloaded: done_all,
                total,
                file: file.clone(),
            });
            continue;
        }
        let url = file_url(mirror, file);
        let mut resp = client.get(&url).send()?;
        let status = resp.status();
        if !status.is_success() {
            return Err(EmbedError::Api(format!("下载 {file} 失败：HTTP {status}")));
        }
        let part = dir.join(format!("{file}.part"));
        let mut out = std::fs::File::create(&part)?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&part);
                return Err(EmbedError::Cancelled);
            }
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            done_all += n as u64;
            progress(DownloadProgress {
                downloaded: done_all,
                total,
                file: file.clone(),
            });
        }
        out.flush()?;
        drop(out);
        std::fs::rename(&part, &target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_joins_mirror_and_repo() {
        let url = file_url(Some("https://mirror.example.com/"), "config.json");
        assert_eq!(url, "https://mirror.example.com/BAAI/bge-small-zh-v1.5/resolve/main/config.json");
        let url = file_url(None, "vocab.txt");
        assert_eq!(url, "https://huggingface.co/BAAI/bge-small-zh-v1.5/resolve/main/vocab.txt");
    }

    #[test]
    fn ready_requires_all_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!model_files_ready(dir.path()));
        std::fs::write(dir.path().join("config.json"), "{}").unwrap();
        std::fs::write(dir.path().join("vocab.txt"), "[PAD]\n").unwrap();
        assert!(!model_files_ready(dir.path()), "缺权重未就绪");
        std::fs::write(dir.path().join("model.safetensors"), "x").unwrap();
        assert!(model_files_ready(dir.path()));
    }
}
