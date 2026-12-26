//! 缩略图磁盘缓存治理(借鉴 lap 的 cache storage 分层思路)。
//!
//! - 两级缓存:Grid(网格列表,长边 512)/ Preview(查看器预览,长边 1600),共用
//!   `image_thumbs` 根目录,按 id 两级十六进制分桶。
//! - LRU:命中缓存时把文件 mtime 更新为当前时间,淘汰时按 mtime 从旧到新删。
//! - 容量预算:目录总量超过预算时淘汰到 80% 水位,避免缩略图无限膨胀。
//!
//! 本模块只做纯文件操作,不感知 SQLite;调用方负责传入缓存根目录。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 缩略图级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbKind {
    /// 网格列表缩略图,长边 512。
    Grid,
    /// 查看器预览,长边 1600。
    Preview,
}

impl ThumbKind {
    /// 长边上限(像素)。
    pub fn edge(self) -> u32 {
        match self {
            Self::Grid => 512,
            Self::Preview => 1600,
        }
    }

    /// WebP 编码质量(预览略高,保证放大观感)。
    pub fn quality(self) -> u8 {
        match self {
            Self::Grid => 80,
            Self::Preview => 82,
        }
    }

    /// 稳定的去重键(与前端的 kind 字符串无关,仅用于内部 inflight 去重)。
    pub fn key(self) -> u8 {
        match self {
            Self::Grid => 0,
            Self::Preview => 1,
        }
    }

    /// 从协议路径段解析级别;未知返回 None。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "thumb" => Some(Self::Grid),
            "preview" => Some(Self::Preview),
            _ => None,
        }
    }
}

/// 缓存文件相对根目录(`image_thumbs`)的路径。Grid 保持旧布局以兼容存量 DB。
pub fn rel_path(kind: ThumbKind, id: i64) -> String {
    let bucket = (id / 256) % 256;
    match kind {
        ThumbKind::Grid => format!("{bucket:02x}/{id}.webp"),
        ThumbKind::Preview => format!("preview/{bucket:02x}/{id}.webp"),
    }
}

/// 把缓存文件 mtime 更新为当前时间,作为 LRU 访问标记(文件不存在时静默忽略)。
pub fn touch(root: &Path, rel: &str) {
    let path = root.join(rel);
    if let Ok(file) = std::fs::File::open(&path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// 默认缓存预算:2 GiB。
pub const DEFAULT_BUDGET_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// 淘汰水位:删除到预算的 80%。
const TRIM_NUM: u64 = 4;
const TRIM_DEN: u64 = 5;

fn collect(root: &Path, out: &mut Vec<(PathBuf, u64, u64)>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => collect(&path, out),
            Ok(ft) if ft.is_file() => {
                let Ok(md) = entry.metadata() else { continue };
                let size = md.len();
                if size == 0 {
                    continue;
                }
                let mtime = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                out.push((path, size, mtime));
            }
            _ => {}
        }
    }
}

/// 缓存目录当前总字节数。
pub fn total_bytes(root: &Path) -> u64 {
    let mut files = Vec::new();
    collect(root, &mut files);
    files.iter().map(|f| f.1).sum()
}

/// 目录总量超过 `budget` 时,按最久未访问(mtime 最旧)优先删除,直到降到 80% 水位。
/// 返回删除的文件数。`budget == 0` 视为不限,直接返回 0。
pub fn enforce_budget(root: &Path, budget: u64) -> std::io::Result<u64> {
    if budget == 0 {
        return Ok(0);
    }
    let mut files = Vec::new();
    collect(root, &mut files);
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total <= budget {
        return Ok(0);
    }
    let target = budget / TRIM_DEN * TRIM_NUM;
    files.sort_by_key(|f| f.2);
    let mut now = total;
    let mut removed = 0u64;
    for (path, size, _) in files {
        if now <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            now = now.saturating_sub(size);
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_file(root: &Path, rel: &str, size: usize) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(&vec![0u8; size]).unwrap();
    }

    #[test]
    fn rel_path_layout() {
        assert_eq!(rel_path(ThumbKind::Grid, 3), "00/3.webp");
        assert_eq!(rel_path(ThumbKind::Grid, 300), "01/300.webp");
        assert_eq!(rel_path(ThumbKind::Preview, 3), "preview/00/3.webp");
        assert_eq!(ThumbKind::parse("thumb"), Some(ThumbKind::Grid));
        assert_eq!(ThumbKind::parse("preview"), Some(ThumbKind::Preview));
        assert_eq!(ThumbKind::parse("full"), None);
    }

    #[test]
    fn enforce_budget_evicts_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_file(root, "00/1.webp", 100);
        write_file(root, "00/2.webp", 100);
        write_file(root, "preview/00/3.webp", 100);
        // 把 1 号改成最旧
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::open(root.join("00/1.webp"))
            .unwrap()
            .set_modified(old)
            .unwrap();

        assert_eq!(total_bytes(root), 300);
        // 预算 250:总量 300 超限,删到 200(80%)→ 至少删 1 个最旧
        let removed = enforce_budget(root, 250).unwrap();
        assert!(removed >= 1);
        assert!(!root.join("00/1.webp").exists(), "最旧文件应被先删");
        assert!(total_bytes(root) <= 200);
    }

    #[test]
    fn no_eviction_under_budget() {
        let dir = tempfile::tempdir().unwrap();
        write_file(dir.path(), "00/1.webp", 50);
        assert_eq!(enforce_budget(dir.path(), 1024).unwrap(), 0);
        assert!(dir.path().join("00/1.webp").exists());
    }
}
