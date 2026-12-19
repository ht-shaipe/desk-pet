//! 通用磁盘分析：目录总大小、大文件排行、过期文件排行（只读）。
//!
//! 能力来自 deployer `deployer-cleaner` 的磁盘分析（`dir_size` /
//! `list_large_files` / `list_old_files`），按本 crate 的口径重写：
//! - 单遍遍历同时产出「总大小 + 大文件 + 过期文件」，不再扫两次；
//! - 按磁盘分配大小计量（与 [`crate::size::allocated_size`] 一致，硬链接去重）；
//! - 支持取消（[`AtomicBool`]）与节流进度回调（默认 150ms），供 SSE 实时展示；
//! - 深度/条目/结果数量都有上限，异常目录树不会拖垮内存。
//!
//! 本模块不依赖 Tauri/UI/SSE：进度通过回调交给调用方决定怎么推送。

use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use crate::{DiskError, size::allocated_size};

/// 默认“大文件”阈值：100 MiB。
pub const DEFAULT_MIN_LARGE_BYTES: u64 = 100 * 1024 * 1024;
/// 默认最大递归深度（防异常深层嵌套）。
pub const DEFAULT_MAX_DEPTH: u32 = 30;
/// 默认最多访问的条目数（超出后标记不完整）。
pub const DEFAULT_MAX_ENTRIES: u64 = 500_000;
/// 默认大文件/过期文件各自最多返回的条数。
pub const DEFAULT_MAX_RESULTS: usize = 500;
/// 默认进度回调节流间隔。
pub const DEFAULT_PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// 分析选项。
#[derive(Debug, Clone, Copy)]
pub struct AnalysisOptions {
    /// 大文件阈值（字节）。
    pub min_large_bytes: u64,
    /// 过期文件天数（按修改时间）；0 = 不收集过期文件。
    pub old_days: u32,
    /// 最大递归深度。
    pub max_depth: u32,
    /// 最多访问的条目数（含目录与文件）。
    pub max_entries: u64,
    /// 大文件/过期文件各自最多返回条数。
    pub max_results: usize,
    /// 进度回调节流间隔；`Duration::ZERO` 表示每条都回调（测试用）。
    pub progress_interval: Duration,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        Self {
            min_large_bytes: DEFAULT_MIN_LARGE_BYTES,
            old_days: 90,
            max_depth: DEFAULT_MAX_DEPTH,
            max_entries: DEFAULT_MAX_ENTRIES,
            max_results: DEFAULT_MAX_RESULTS,
            progress_interval: DEFAULT_PROGRESS_INTERVAL,
        }
    }
}

/// 分析结果条目（大文件 / 过期文件共用）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisEntry {
    /// 绝对路径。
    pub path: String,
    /// 文件/目录名。
    pub name: String,
    /// 是否为目录（目录的 `bytes` 为子树总大小）。
    pub is_dir: bool,
    /// 磁盘分配大小（目录为子树聚合值）。
    pub bytes: u64,
    /// 修改时间（Unix 秒，0 = 未知）。
    pub modified: i64,
}

/// 进度快照（回调参数，按 `progress_interval` 节流）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisProgress {
    /// 已访问目录数。
    pub dirs: u64,
    /// 已访问文件数。
    pub files: u64,
    /// 已统计的分配大小（字节）。
    pub bytes: u64,
    /// 当前正在访问的路径。
    pub current: String,
    /// 已耗时（毫秒）。
    pub elapsed_ms: u64,
}

/// 分析报告。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisReport {
    /// 实际扫描根（顶层符号链接已解析）。
    pub root: String,
    /// 根目录子树总分配大小（字节）。
    pub total_bytes: u64,
    /// 文件总数。
    pub total_files: u64,
    /// 目录总数（不含根自身）。
    pub total_dirs: u64,
    /// 读取失败次数（权限等）。
    pub errors: u64,
    /// 大文件排行（按大小降序）。
    pub large_files: Vec<AnalysisEntry>,
    /// 过期文件排行（按修改时间升序，最旧优先）。
    pub old_files: Vec<AnalysisEntry>,
    /// 达到条目/深度/结果上限，结果不完整。
    pub truncated: bool,
    /// 耗时（毫秒）。
    pub duration_ms: u64,
}

/// 扫描/分析上下文（单遍遍历的共享状态）。
struct Ctx<'a> {
    opts: AnalysisOptions,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(AnalysisProgress),
    started: Instant,
    last_emit: Instant,
    /// 过期阈值（Unix 秒）；`i64::MAX` 表示不收集过期文件。
    old_cutoff: i64,
    dirs: u64,
    files: u64,
    bytes: u64,
    errors: u64,
    visited: u64,
    truncated: bool,
    /// 硬链接去重：`(dev, ino)` 只计一次。
    seen: HashSet<(u64, u64)>,
    large: Vec<AnalysisEntry>,
    old: Vec<AnalysisEntry>,
}

impl Ctx<'_> {
    fn emit(&mut self, current: &Path) {
        if !self.opts.progress_interval.is_zero()
            && self.last_emit.elapsed() < self.opts.progress_interval
        {
            return;
        }
        self.last_emit = Instant::now();
        (self.progress)(AnalysisProgress {
            dirs: self.dirs,
            files: self.files,
            bytes: self.bytes,
            current: current.to_string_lossy().to_string(),
            elapsed_ms: self.started.elapsed().as_millis() as u64,
        });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// 硬链接去重后的文件大小。
    fn file_bytes(&mut self, meta: &fs::Metadata) -> u64 {
        let bytes = allocated_size(meta);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() > 1 {
                let key = (meta.dev(), meta.ino());
                if !self.seen.insert(key) {
                    return 0;
                }
            }
        }
        bytes
    }

    fn entry(&self, path: &Path, is_dir: bool, bytes: u64, modified: i64) -> AnalysisEntry {
        AnalysisEntry {
            path: path.to_string_lossy().to_string(),
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
            is_dir,
            bytes,
            modified,
        }
    }
}

/// 分析 `root`：目录总大小 + 大文件 + 过期文件（只读，不跟随内部符号链接）。
///
/// - `cancel` 置位后尽快返回 [`DiskError::Cancelled`]；
/// - `progress` 按 `opts.progress_interval` 节流回调（至少含开始/结束状态由调用方补齐）。
pub fn analyze(
    root: &Path,
    opts: AnalysisOptions,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(AnalysisProgress),
) -> Result<AnalysisReport, DiskError> {
    let started = Instant::now();
    // 顶层符号链接跟随一次（同 du 对命令行入参的行为），内部不跟随
    let target = match fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
        }
        Ok(_) => root.to_path_buf(),
        Err(err) => return Err(err.into()),
    };

    let now = unix_now();
    let old_cutoff = if opts.old_days == 0 {
        i64::MAX
    } else {
        now.saturating_sub(i64::from(opts.old_days).saturating_mul(86_400))
    };

    let mut ctx = Ctx {
        opts,
        cancel,
        progress,
        started,
        last_emit: started - opts.progress_interval,
        old_cutoff,
        dirs: 0,
        files: 0,
        bytes: 0,
        errors: 0,
        visited: 0,
        truncated: false,
        seen: HashSet::new(),
        large: Vec::new(),
        old: Vec::new(),
    };

    let total_bytes = walk(&mut ctx, &target, 0)?;
    if ctx.cancelled() {
        return Err(DiskError::Cancelled);
    }
    // 结束时补一次进度（保证小目录树也能拿到最终计数）
    ctx.opts.progress_interval = Duration::ZERO;
    ctx.emit(&target);

    ctx.large
        .sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    ctx.old.sort_by_key(|entry| entry.modified);
    let max_results = ctx.opts.max_results.max(1);
    if ctx.large.len() > max_results {
        ctx.large.truncate(max_results);
        ctx.truncated = true;
    }
    if ctx.old.len() > max_results {
        ctx.old.truncate(max_results);
        ctx.truncated = true;
    }

    Ok(AnalysisReport {
        root: target.to_string_lossy().to_string(),
        total_bytes,
        total_files: ctx.files,
        total_dirs: ctx.dirs,
        errors: ctx.errors,
        large_files: ctx.large,
        old_files: ctx.old,
        truncated: ctx.truncated,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// 递归遍历并返回子树分配大小。
fn walk(ctx: &mut Ctx<'_>, path: &Path, depth: u32) -> Result<u64, DiskError> {
    if ctx.cancelled() {
        return Err(DiskError::Cancelled);
    }
    if depth > ctx.opts.max_depth {
        ctx.truncated = true;
        return Ok(0);
    }

    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => {
            ctx.errors += 1;
            return Ok(0);
        }
    };

    // 顶层文件（root 传文件）直接计量
    if meta.is_file() {
        ctx.visited += 1;
        let bytes = ctx.file_bytes(&meta);
        ctx.files += 1;
        ctx.bytes = ctx.bytes.saturating_add(bytes);
        let modified = modified_secs(&meta);
        ctx.consider(path, false, bytes, modified);
        ctx.emit(path);
        return Ok(bytes);
    }
    if !meta.is_dir() {
        // 符号链接/设备等一律跳过，避免循环与重复计数
        return Ok(0);
    }

    let mut total = 0u64;
    let dir_modified = modified_secs(&meta);
    let Ok(entries) = fs::read_dir(path) else {
        ctx.errors += 1;
        return Ok(0);
    };
    for entry in entries.flatten() {
        if ctx.cancelled() {
            return Err(DiskError::Cancelled);
        }
        ctx.visited += 1;
        if ctx.visited > ctx.opts.max_entries {
            ctx.truncated = true;
            break;
        }
        let entry_path = entry.path();
        let Ok(entry_meta) = entry.metadata() else {
            ctx.errors += 1;
            continue;
        };
        if entry_meta.is_dir() {
            ctx.dirs += 1;
            let sub = walk(ctx, &entry_path, depth + 1)?;
            total = total.saturating_add(sub);
            let modified = modified_secs(&entry_meta);
            ctx.consider(&entry_path, true, sub, modified);
            ctx.emit(&entry_path);
        } else if entry_meta.is_file() {
            let bytes = ctx.file_bytes(&entry_meta);
            ctx.files += 1;
            ctx.bytes = ctx.bytes.saturating_add(bytes);
            total = total.saturating_add(bytes);
            let modified = modified_secs(&entry_meta);
            ctx.consider(&entry_path, false, bytes, modified);
            ctx.emit(&entry_path);
        }
        // 内部符号链接/设备文件不跟随
    }
    // 目录自身大小以子树聚合值上报（根自身不入排行，避免“整盘”占用榜单）
    if depth > 0 {
        ctx.consider(path, true, total, dir_modified);
    }
    Ok(total)
}

impl Ctx<'_> {
    /// 视阈值把条目记入大文件/过期文件列表。
    fn consider(&mut self, path: &Path, is_dir: bool, bytes: u64, modified: i64) {
        if bytes >= self.opts.min_large_bytes && bytes > 0 {
            let entry = self.entry(path, is_dir, bytes, modified);
            self.large.push(entry);
        }
        if modified > 0 && modified <= self.old_cutoff {
            let entry = self.entry(path, is_dir, bytes, modified);
            self.old.push(entry);
        }
    }
}

/// 当前 Unix 秒。
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// 修改时间转 Unix 秒（未知为 0）。
fn modified_secs(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}
