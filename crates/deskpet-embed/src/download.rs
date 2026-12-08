//! 本地模型按需下载：bge-small-zh-v1.5 的 config.json / vocab.txt / 权重文件。
//!
//! 来源为 HuggingFace 模型仓库的 resolve 链接，支持镜像前缀（`EmbedConfig.download_base`，
//! 国内网络可配镜像域名）。流式下载带进度与取消，`.part` 临时文件写满后原子 rename，
//! 失败不留脏文件；已完整的文件跳过（近似断点续传，按文件粒度）。
//!
//! 下载防御（防异常/恶意镜像）：单文件大小上限双重检查（HEAD 预检 + 流式累计兜底）、
//! 写入字节数与探测大小一致性比对，崩溃残留的陈旧 `.part` 在下次下载前 GC。

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::{EmbedError, Result};

/// HuggingFace 模型仓库（org/repo）。
pub const MODEL_REPO: &str = "BAAI/bge-small-zh-v1.5";
/// 官方下载域名（镜像前缀缺省时的 base）。
pub const HF_HOST: &str = "https://huggingface.co";
/// 需要下载的文件（仓库内相对路径；权重优先 safetensors，404 时回退 pth）。
pub const MODEL_FILES: &[&str] = &["config.json", "vocab.txt", "model.safetensors"];
/// 权重回退文件名（老仓库无 safetensors 时）。
pub const WEIGHT_FALLBACK: &str = "pytorch_model.bin";
/// 单文件下载上限（防异常镜像/网络层无限写盘）：bge-small-zh-v1.5 权重约
/// 100MB，取 ~2.5 倍余量；超过视为镜像异常，中止并清理 `.part`。
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 崩溃残留 `.part` 的过期阈值：超过该时长未被续写的残留视为孤儿，下次
/// 下载前清理（进程内正常失败路径由 `PartGuard` 即时清理，这里只兜底
/// panic/被杀等硬退出场景）。
pub const STALE_PART_AGE: Duration = Duration::from_secs(60 * 60);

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

/// `.part` 临时文件的 RAII 清理守卫：任何异常出口（错误传播、取消、panic
/// abort）都保证残留文件被删除；正常走完时先 `disarm` 再由调用方 rename。
/// （借鉴 WallpaperRust 的 HandleGuard 模式：清理不依赖每个错误分支手工调用。）
struct PartGuard<'a> {
    path: &'a Path,
    armed: bool,
}

impl<'a> PartGuard<'a> {
    fn new(path: &'a Path) -> Self {
        Self { path, armed: true }
    }

    /// 成功路径：解除删除义务后调用方 rename 转正。
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for PartGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

/// 清理崩溃残留的陈旧 `.part`（mtime 距 `now` 超过 `STALE_PART_AGE`）。
/// 只认 `.part` 后缀，不碰正式文件；时钟回拨（now 变小 → age 为负 →
/// `duration_since` 返回 Err）时天然跳过，不会误删。
fn cleanup_stale_parts(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("part") {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age > STALE_PART_AGE);
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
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
    // 兜底清理上次硬退出（panic/被杀）残留的陈旧 .part；刚失败待重试的
    // （未超 STALE_PART_AGE）不动
    cleanup_stale_parts(dir, SystemTime::now());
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
                    )));
                }
            }
        }
    };
    let files: Vec<String> = vec![
        "config.json".to_string(),
        "vocab.txt".to_string(),
        weight_file,
    ];

    // 先取全部远端大小，给前端一个稳定的 total；顺带做上限预检
    // （防谎报 Content-Length 的异常镜像，流式累计是第二重兜底）
    let mut total: u64 = 0;
    let mut sizes: Vec<u64> = Vec::with_capacity(files.len());
    for f in &files {
        let size = probe(&client, &file_url(mirror, f))?.unwrap_or(0);
        if size > MAX_FILE_BYTES {
            return Err(EmbedError::Api(format!(
                "远端 {f} 声称 {size} 字节，超过单文件上限 {MAX_FILE_BYTES}（镜像异常？）"
            )));
        }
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
        // RAII：循环内任何错误/取消出口都清理 .part（原实现仅取消分支清理，
        // 磁盘满等写失败会留脏文件）
        let guard = PartGuard::new(&part);
        let mut buf = vec![0u8; 64 * 1024];
        let mut written: u64 = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(EmbedError::Cancelled);
            }
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            written += n as u64;
            // 上限第二重：服务器谎报 Content-Length 时的流式兜底
            if written > MAX_FILE_BYTES {
                return Err(EmbedError::Api(format!(
                    "下载 {file} 已写入 {written} 字节，超过单文件上限 {MAX_FILE_BYTES}，中止"
                )));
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
        // 完整性比对：与 HEAD 探测大小一致才允许转正（截断的权重文件会在
        // 加载时才炸，且 model_files_ready 只查存在性，查不出截断）
        if sizes[i] > 0 && written != sizes[i] {
            return Err(EmbedError::Api(format!(
                "下载 {file} 不完整：期望 {} 字节，实际写入 {written} 字节",
                sizes[i]
            )));
        }
        guard.disarm();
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
        assert_eq!(
            url,
            "https://mirror.example.com/BAAI/bge-small-zh-v1.5/resolve/main/config.json"
        );
        let url = file_url(None, "vocab.txt");
        assert_eq!(
            url,
            "https://huggingface.co/BAAI/bge-small-zh-v1.5/resolve/main/vocab.txt"
        );
    }

    #[test]
    fn ready_requires_all_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!model_files_ready(dir.path()));
        std::fs::write(dir.path().join("config.json"), "{}").unwrap();
        std::fs::write(dir.path().join("vocab.txt"), "[PAD]\n").unwrap();
        assert!(!model_files_ready(dir.path()), "缺权重未就绪");
        std::fs::write(dir.path().join("model.safetensors"), "x").unwrap();
        assert!(model_files_ready(dir.path()), "权重就位后应就绪");
    }

    #[test]
    fn cleanup_stale_parts_removes_only_old_parts() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("model.safetensors.part");
        let other = dir.path().join("vocab.txt");
        std::fs::write(&part, b"partial").unwrap();
        std::fs::write(&other, b"[PAD]\n").unwrap();

        // 刚写入（now = 当前）：未过期不删，失败重试场景不受影响
        cleanup_stale_parts(dir.path(), SystemTime::now());
        assert!(part.is_file(), "未过期的 .part 不应被清理");

        // 2 小时后：.part 过期删除，其他文件不受影响
        let future = SystemTime::now() + Duration::from_secs(2 * 60 * 60);
        cleanup_stale_parts(dir.path(), future);
        assert!(!part.is_file(), "过期的 .part 应被清理");
        assert!(other.is_file(), "非 .part 文件不应被误删");
    }

    #[test]
    fn cleanup_stale_parts_tolerates_missing_dir() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("no-such-dir");
        // 目录不存在不应 panic
        cleanup_stale_parts(&gone, SystemTime::now());
    }

    #[test]
    fn part_guard_removes_file_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("x.part");
        std::fs::write(&part, b"partial").unwrap();
        {
            let _guard = PartGuard::new(&part);
        } // drop：任何异常出口的兜底删除
        assert!(!part.is_file(), "守卫 drop 后 .part 应被删除");
    }

    #[test]
    fn part_guard_disarm_keeps_file() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("x.part");
        std::fs::write(&part, b"complete").unwrap();
        let guard = PartGuard::new(&part);
        guard.disarm(); // 成功路径：解除删除义务，保留待 rename
        assert!(part.is_file(), "disarm 后 .part 应保留");
    }
}
