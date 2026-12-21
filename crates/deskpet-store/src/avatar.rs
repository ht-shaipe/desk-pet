use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Result, StoreError};

/// 支持的图片后缀（含点号）
const AVATAR_EXTS: [&str; 6] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"];

/// 是否为本模块管理的头像文件（历史固定名 `avatar.<ext>` 与新唯一名 `avatar-<stamp><ext>`）。
fn is_avatar(name: &str) -> bool {
    name.starts_with("avatar.") || name.starts_with("avatar-")
}

/// 更换精灵头像：把用户选择的图片拷贝到 `dir`，返回新文件路径。
/// 旧头像文件会被清理，避免残留。
///
/// 每次写入都用唯一文件名而不是覆盖固定名：`asset` 协议 / WebView 按 URL 缓存图片，
/// 同名覆盖会让第二次更换头像看起来"没生效"。
pub fn set(dir: &Path, src: &Path) -> Result<PathBuf> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default();
    if !AVATAR_EXTS.contains(&ext.as_str()) {
        return Err(StoreError::Other(format!("不支持的图片格式: {ext}")));
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dst = dir.join(format!("avatar-{stamp}{ext}"));
    fs::copy(src, &dst)?;

    // 清理旧头像（保留刚写入的文件）
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_avatar(&name) && entry.path() != dst {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(dst)
}

/// 恢复默认头像：删除 `dir` 中的自定义头像文件。
pub fn reset(dir: &Path) -> Result<()> {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if is_avatar(&name.to_string_lossy()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_copies_and_cleans_old_avatar() {
        let dir = tempfile::tempdir().unwrap();
        // 预置旧头像
        let old = dir.path().join("avatar.png");
        fs::write(&old, b"old").unwrap();

        // 新头像源文件
        let src = dir.path().join("src.jpg");
        fs::write(&src, b"new").unwrap();
        let dst = set(dir.path(), &src).unwrap();
        assert_eq!(dst.parent(), Some(dir.path()));
        assert!(
            dst.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("avatar-")
        );
        assert!(dst.to_string_lossy().ends_with(".jpg"));
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert!(!old.exists());
    }

    #[test]
    fn repeated_set_uses_distinct_paths() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        fs::write(&a, b"first").unwrap();
        fs::write(&b, b"second").unwrap();
        let first = set(dir.path(), &a).unwrap();
        let second = set(dir.path(), &b).unwrap();
        // 路径必须变化，否则 WebView 会缓存旧图
        assert_ne!(first, second);
        assert!(!first.exists());
        assert_eq!(fs::read(&second).unwrap(), b"second");
        let remaining: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| is_avatar(&e.file_name().to_string_lossy()))
            .collect();
        assert_eq!(remaining.len(), 1);
    }

    #[test]
    fn set_rejects_unsupported_ext() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("pic.txt");
        fs::write(&src, b"x").unwrap();
        assert!(set(dir.path(), &src).is_err());
    }

    #[test]
    fn reset_removes_all_avatars() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("avatar.png"), b"a").unwrap();
        fs::write(dir.path().join("avatar-123.jpg"), b"b").unwrap();
        fs::write(dir.path().join("keep.txt"), b"c").unwrap();
        reset(dir.path()).unwrap();
        assert!(!dir.path().join("avatar.png").exists());
        assert!(!dir.path().join("avatar-123.jpg").exists());
        assert!(dir.path().join("keep.txt").exists());
    }
}
