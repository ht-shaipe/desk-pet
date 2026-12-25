//! 应用缓存：按声明式清单扫描各 AI 工具的缓存目录，供「应用缓存」清理页使用。
//!
//! 设计借鉴 LightC 的 AI 工具清理器（声明式工具清单 + 目录名白名单 +
//! 显式黑名单，只借鉴思路、未复制代码）：
//! - 只清理「名字本身就说明是缓存」的目录（[`CLEANABLE_DIR_NAMES`]），
//!   不做启发式猜测；
//! - 登录态、站点数据、会话、扩展、备份等目录写死为
//!   [`FORBIDDEN_DIR_NAMES`]，即使位于缓存根之下也不进入；
//! - 扫描不跟随符号链接、不跨挂载点，命中缓存目录后整体测厚并停止下钻，
//!   避免同一份空间被重复计量；
//! - 清理前再用 [`validate_clean_path`] 校验一次，防止 UI 传来的路径在
//!   扫描之后被替换成别的东西。

use std::{
    ffi::OsStr,
    fs,
    path::{Component, Path},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::Serialize;

use crate::size::allocated_size;

/// 一个应用的缓存根声明。
#[derive(Debug, Clone, Copy)]
pub struct AppCacheSpec {
    /// 稳定标识（前端按它关联图标/文案）
    pub id: &'static str,
    /// 展示名（品牌名，国际化时保持英文）
    pub name: &'static str,
    /// 相对家目录的候选根（同一工具不同安装位置都列上）
    pub roots: &'static [&'static str],
    /// 只对该应用额外允许的目录名
    pub extra_names: &'static [&'static str],
}

/// 应用缓存清单（macOS 路径，相对家目录）。
///
/// 这是纯相对路径的声明式清单，不带平台分支：Windows 的等价路径
/// （`AppData/Local`、`AppData/Roaming` 等）后续按平台追加。不在清单里的
/// 路径永远不会被扫描，所以现阶段在 Windows 上只会命中确实存在的
/// 家目录相对路径（如 `.claude`），不会误扫系统目录。
pub const APP_CACHE_SPECS: &[AppCacheSpec] = &[
    // Claude Code：配置与会话在 ~/.claude，运行时缓存在 ~/.cache/claude。
    AppCacheSpec {
        id: "claude-code",
        name: "Claude Code",
        roots: &[".claude", ".cache/claude"],
        // shell-snapshots 是每条命令的 shell 快照（可重建）；
        // statsig 是功能开关/指标缓存（联网后重新拉取）。
        extra_names: &["shell-snapshots", "statsig"],
    },
    // Codex：主体在 ~/.codex，运行时下载的二进制在 ~/.cache/codex-runtimes。
    AppCacheSpec {
        id: "codex",
        name: "Codex",
        roots: &[".codex", ".cache/codex-runtimes"],
        // 临时目录（含隐藏的 .tmp）可随时重建。
        extra_names: &["tmp", ".tmp"],
    },
    // Electron 类编辑器：缓存都在各自的 Application Support 目录下。
    AppCacheSpec {
        id: "cursor",
        name: "Cursor",
        roots: &["Library/Application Support/Cursor"],
        extra_names: &[],
    },
    AppCacheSpec {
        id: "vscode",
        name: "VS Code",
        roots: &["Library/Application Support/Code"],
        extra_names: &[],
    },
    AppCacheSpec {
        id: "windsurf",
        name: "Windsurf",
        roots: &["Library/Application Support/WindSurf"],
        extra_names: &[],
    },
    AppCacheSpec {
        id: "zed",
        name: "Zed",
        roots: &["Library/Application Support/Zed"],
        extra_names: &[],
    },
];

/// 允许清理的目录名（名字本身就说明是缓存）。
///
/// 匹配是大小写敏感的精确匹配：`Cache` 与 `cache` 分别列出，因为不同工具
/// 的命名习惯不同，而模糊匹配会把 `CachedProfilesData` 之外的用户数据卷进来。
pub const CLEANABLE_DIR_NAMES: &[&str] = &[
    // 通用缓存
    "Cache",
    "cache",
    "GPUCache",
    "Code Cache",
    "CachedData",
    "CachedExtensionVSIXs",
    "CachedProfilesData",
    "CachedExtensions",
    // Chromium/Electron 的着色器与脚本缓存（可重建）
    "ShaderCache",
    "ScriptCache",
    "GraphiteDawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    // 崩溃报告与日志
    "Crashpad",
    "crash-reports",
    "logs",
    "log",
    // 临时目录与工具自身的可再生数据
    "tmp",
    "shell-snapshots",
    "statsig",
];

/// 绝不能清理的目录名（登录态 / 站点数据 / 会话 / 备份），测试会校验它们不在白名单里。
///
/// 为什么不能删：这些目录要么保存用户的登录凭证与浏览数据（`Cookies`、
/// `Local Storage`、`IndexedDB`、`WebStorage`、`Session Storage`、
/// `Service Worker`），要么是不可重建的工作内容（`sessions`、`projects`、
/// `backups`、`History`、`Bookmarks`），要么是用户自己安装/配置的东西
/// （`extensions`、`User`）。删掉它们轻则让用户退出登录、丢设置，重则丢
/// 会话记录和工程数据，而且无法通过重新联网恢复。
pub const FORBIDDEN_DIR_NAMES: &[&str] = &[
    // Chromium/Electron 站点数据：登录态、页面存储、离线资源
    "WebStorage",
    "IndexedDB",
    "Local Storage",
    "Session Storage",
    "Service Worker",
    "Cookies",
    // 浏览历史与书签
    "History",
    "Bookmarks",
    // 会话、工程与备份：不可重建
    "sessions",
    "projects",
    "backups",
    // 扩展与用户配置
    "extensions",
    "User",
];

/// 一条命中的缓存目录。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCacheEntry {
    pub tool_id: String,
    pub tool: String,
    /// 缓存目录名
    pub name: String,
    /// 绝对路径
    pub path: String,
    pub bytes: u64,
    pub files: u64,
}

/// 扫描所有声明的缓存目录：只收白名单目录名、跳过黑名单子树、不跟随符号链接、跨挂载点不进入。
///
/// 命中缓存目录后整体测厚并停止下钻（避免重复计量）。`max_depth` 是相对
/// 每个声明根的最大下钻层数（根自身 depth 0，语义与 `scan::scan_candidates`
/// 一致：只对 `depth < max_depth` 的目录继续下钻）。取消时返回已收集的部分。
pub fn scan(home: &Path, max_depth: usize, cancel: &AtomicBool) -> Vec<AppCacheEntry> {
    let mut entries = Vec::new();
    'specs: for spec in APP_CACHE_SPECS {
        for root in spec.roots {
            if cancel.load(Ordering::Relaxed) {
                break 'specs;
            }
            let root_path = home.join(root);
            // 声明根本身也可能是符号链接（如 ~/.cache）：不跟随，避免扫到别处。
            let Ok(root_meta) = fs::symlink_metadata(&root_path) else {
                continue;
            };
            if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
                continue;
            }
            let context = WalkContext {
                root_dev: device_of(&root_meta),
                max_depth,
                spec,
                cancel,
            };
            walk_dir(&root_path, 0, &context, &mut entries);
        }
    }
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    entries
}

/// 清理前校验：path 必须是某个 spec 根（canonicalize 后）的直接或间接子目录、
/// 目录名在白名单、路径组件不含黑名单名、非符号链接、位于 home 之下。
///
/// 扫描与清理之间用户可能替换路径，所以这里不信任何来自前端的元数据，
/// 全部重新走文件系统校验。
pub fn validate_clean_path(home: &Path, path: &Path) -> Result<(), String> {
    // 先看未解析的路径：canonicalize 会跟随符号链接，必须在此之前拒绝。
    let meta = fs::symlink_metadata(path)
        .map_err(|err| format!("路径不可访问：{}（{err}）", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("拒绝符号链接：{}", path.display()));
    }
    if !meta.is_dir() {
        return Err(format!("只允许清理目录：{}", path.display()));
    }
    let home = home
        .canonicalize()
        .map_err(|err| format!("家目录不可访问：{}（{err}）", home.display()))?;
    let target = path
        .canonicalize()
        .map_err(|err| format!("路径不可访问：{}（{err}）", path.display()))?;
    if !target.starts_with(&home) {
        return Err(format!("路径不在家目录之下：{}", target.display()));
    }
    // 黑名单优先：即使末级名字是白名单，祖先里有登录态/站点数据也拒绝。
    if let Ok(relative) = target.strip_prefix(&home) {
        for component in relative.components() {
            if let Component::Normal(name) = component {
                let name = name.to_string_lossy();
                if is_forbidden_name(name.as_ref()) {
                    return Err(format!("路径包含禁止清理的目录名：{name}"));
                }
            }
        }
    }
    let Some(name) = target.file_name().and_then(OsStr::to_str) else {
        return Err(format!("路径没有可识别的目录名：{}", target.display()));
    };
    // 必须落在某个声明根之下（不含根本身），且目录名在该应用的白名单内。
    for spec in APP_CACHE_SPECS {
        for root in spec.roots {
            let Ok(root_path) = home.join(root).canonicalize() else {
                continue;
            };
            if target == root_path || !target.starts_with(&root_path) {
                continue;
            }
            if is_cleanable_name(name) || spec.extra_names.contains(&name) {
                return Ok(());
            }
        }
    }
    Err(format!("目录不在应用缓存白名单内：{}", target.display()))
}

/// 一次扫描遍历的共享参数。
struct WalkContext<'a> {
    /// 声明根的设备号：跨挂载点不进入
    root_dev: u64,
    max_depth: usize,
    spec: &'a AppCacheSpec,
    cancel: &'a AtomicBool,
}

/// 遍历一个目录：黑名单剪枝、白名单测厚并停止下钻、其余目录按深度递归。
fn walk_dir(dir: &Path, depth: usize, context: &WalkContext, out: &mut Vec<AppCacheEntry>) {
    if context.cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        // 无权限/竞态删除：跳过并继续，扫描结果只是不完整，不应整体失败。
        return;
    };
    for entry in entries.flatten() {
        if context.cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // 符号链接一律跳过：既防环，也防把清理范围带到链接目标。
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        // 黑名单：不下钻、不记录（登录态/站点数据/会话/备份）。
        if is_forbidden_name(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // 跨挂载点不进入：删除不会跨卷，计量也不该把别的卷算进来。
        if device_of(&meta) != context.root_dev {
            continue;
        }
        let path = entry.path();
        if is_cleanable_name(&name) || context.spec.extra_names.contains(&name.as_str()) {
            let (bytes, files) = measure_dir(&path, context.root_dev, context.cancel);
            out.push(AppCacheEntry {
                tool_id: context.spec.id.to_string(),
                tool: context.spec.name.to_string(),
                name,
                path: path.to_string_lossy().into_owned(),
                bytes,
                files,
            });
        } else if depth < context.max_depth {
            walk_dir(&path, depth + 1, context, out);
        }
    }
}

/// 递归测厚：累加文件的分配大小与文件数，不跟随符号链接、不跨挂载点。
fn measure_dir(dir: &Path, root_dev: u64, cancel: &AtomicBool) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return (bytes, files);
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if device_of(&meta) == root_dev {
                    stack.push(entry.path());
                }
            } else if file_type.is_file() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                // 分配大小口径：删除后真正能释放的字节。
                bytes = bytes.saturating_add(allocated_size(&meta));
                files = files.saturating_add(1);
            }
        }
    }
    (bytes, files)
}

fn is_cleanable_name(name: &str) -> bool {
    CLEANABLE_DIR_NAMES.contains(&name)
}

fn is_forbidden_name(name: &str) -> bool {
    FORBIDDEN_DIR_NAMES.contains(&name)
}

#[cfg(unix)]
fn device_of(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.dev()
}

#[cfg(not(unix))]
fn device_of(_meta: &fs::Metadata) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn write_file(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; len]).unwrap();
    }

    /// 1. 只收白名单目录名；黑名单既不记录也不下钻。
    #[test]
    fn scan_collects_whitelisted_and_skips_forbidden() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let cursor = home.join("Library/Application Support/Cursor");
        write_file(&cursor.join("Cache/x.bin"), 4096);
        write_file(&cursor.join("WebStorage/y.bin"), 4096);
        // 黑名单子树里的白名单名字也不能被下钻发现
        write_file(&cursor.join("WebStorage/Cache/z.bin"), 4096);

        let entries = scan(home, 6, &AtomicBool::new(false));
        assert_eq!(entries.len(), 1, "只应有 Cache 一条：{entries:?}");
        let entry = &entries[0];
        assert_eq!(entry.tool_id, "cursor");
        assert_eq!(entry.tool, "Cursor");
        assert_eq!(entry.name, "Cache");
        assert!(Path::new(&entry.path).ends_with(Path::new("Cursor/Cache")));
        assert!(entry.bytes >= 4096, "分配大小口径：{}", entry.bytes);
        assert_eq!(entry.files, 1);
    }

    /// 2. 每个应用的 extra_names 生效。
    #[test]
    fn scan_honors_per_app_extra_names() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        write_file(&home.join(".claude/shell-snapshots/a.sh"), 128);

        let entries = scan(home, 6, &AtomicBool::new(false));
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].tool_id, "claude-code");
        assert_eq!(entries[0].name, "shell-snapshots");
        assert!(Path::new(&entries[0].path).ends_with(Path::new(".claude/shell-snapshots")));
    }

    /// 3. 符号链接目录不被跟随。
    #[cfg(unix)]
    #[test]
    fn scan_does_not_follow_symlinks() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        // 链接目标里有缓存目录，但只能通过符号链接到达
        let outside = home.join("outside");
        write_file(&outside.join("Cache/x.bin"), 4096);
        let claude = home.join(".claude");
        fs::create_dir_all(&claude).unwrap();
        symlink(&outside, claude.join("linked")).unwrap();
        // 名字本身命中白名单的符号链接也不能当成缓存目录
        symlink(outside.join("Cache"), claude.join("GPUCache")).unwrap();

        let entries = scan(home, 6, &AtomicBool::new(false));
        assert!(entries.is_empty(), "符号链接不应被跟随：{entries:?}");
    }

    /// 4. validate_clean_path 的护栏。
    #[test]
    fn validate_clean_path_enforces_guardrails() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let cursor = home.join("Library/Application Support/Cursor");
        let cache = cursor.join("Cache");
        fs::create_dir_all(&cache).unwrap();
        assert!(
            validate_clean_path(home, &cache).is_ok(),
            "spec 根下的白名单目录应接受"
        );

        let outside_whitelist = cursor.join("Preferences");
        fs::create_dir_all(&outside_whitelist).unwrap();
        assert!(
            validate_clean_path(home, &outside_whitelist).is_err(),
            "白名单外的名字应拒绝"
        );

        let blacklisted = cursor.join("WebStorage/Cache");
        fs::create_dir_all(&blacklisted).unwrap();
        assert!(
            validate_clean_path(home, &blacklisted).is_err(),
            "祖先含黑名单名应拒绝"
        );

        // 家目录之外（即使名字是白名单）
        let other_home = tempfile::tempdir().unwrap();
        let outside_home = other_home.path().join("Cache");
        fs::create_dir_all(&outside_home).unwrap();
        assert!(
            validate_clean_path(home, &outside_home).is_err(),
            "home 之外的路径应拒绝"
        );

        // 不在任何 spec 根之下（即使名字是白名单）
        let stray = home.join("Downloads/Cache");
        fs::create_dir_all(&stray).unwrap();
        assert!(
            validate_clean_path(home, &stray).is_err(),
            "不在 spec 根下应拒绝"
        );

        #[cfg(unix)]
        {
            let link = cursor.join("GPUCache");
            std::os::unix::fs::symlink(&cache, &link).unwrap();
            assert!(validate_clean_path(home, &link).is_err(), "符号链接应拒绝");
        }
    }

    /// 5. 白名单与黑名单无交集。
    #[test]
    fn whitelist_and_blacklist_do_not_overlap() {
        for name in CLEANABLE_DIR_NAMES {
            assert!(
                !FORBIDDEN_DIR_NAMES.contains(name),
                "`{name}` 不能同时在白名单和黑名单里"
            );
        }
    }

    /// 6. 取消标志置位后快速返回。
    #[test]
    fn scan_returns_quickly_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        write_file(
            &home.join("Library/Application Support/Cursor/Cache/x.bin"),
            4096,
        );
        let cancel = AtomicBool::new(true);
        let started = Instant::now();
        let entries = scan(home, 6, &cancel);
        assert!(entries.is_empty());
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "取消后应立即返回：{:?}",
            started.elapsed()
        );
    }

    /// 深度上限：太深的缓存目录不进入。
    #[test]
    fn scan_respects_max_depth() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        write_file(&home.join(".claude/a/b/Cache/x.bin"), 512);

        assert!(
            scan(home, 1, &AtomicBool::new(false)).is_empty(),
            "深度 1 到不了第 3 层"
        );
        assert_eq!(scan(home, 6, &AtomicBool::new(false)).len(), 1);
    }

    /// 结果按字节降序。
    #[test]
    fn scan_sorts_by_bytes_desc() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        write_file(&home.join(".claude/statsig/small.bin"), 512);
        write_file(
            &home.join("Library/Application Support/Cursor/Cache/big.bin"),
            8192,
        );

        let entries = scan(home, 6, &AtomicBool::new(false));
        assert_eq!(entries.len(), 2, "{entries:?}");
        assert!(entries[0].bytes >= entries[1].bytes);
        assert_eq!(entries[0].tool_id, "cursor");
    }
}
