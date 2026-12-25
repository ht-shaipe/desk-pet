//! 磁盘快照与增长分析：把一次目录树扫描落盘，与上一份快照对比找出“哪里变大了”。
//!
//! 设计（借鉴 LightC 的快照对比思路，独立实现，只做目录级聚合）：
//! - 快照条目与 [`ScanTree`] 同口径：每个目录一条（相对快照根的路径、子树
//!   大小、修改时间），文件已聚合进所在目录，条目数压到目录数量级；
//! - 仓库就是应用数据目录下的一组 JSON 文件（`disk_growth_<timestamp>.json`），
//!   按时间只保留最近 3 份；损坏文件在列表时跳过，不让一份坏文件挡住其余快照；
//! - 对比以相对路径为键，输出按 |diff| 降序并分级，前端据此展示增长榜与下钻。
//!
//! 本模块不依赖 Tauri/UI：仓库目录由调用方传入；快照用 serde_json 读写，
//! u64 字节数不经过 f64，不会丢精度。

use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    DiskError,
    tree::{ScanTree, TreeNode},
};

/// 快照格式版本。字段不兼容变更时递增，读取端遇到未知版本可据此降级。
const SNAPSHOT_VERSION: u8 = 1;
/// 仓库最多保留的快照份数（按 timestamp 新的优先）。
const MAX_SNAPSHOTS: usize = 3;
/// 快照文件名：`disk_growth_<timestamp>.json`。
const SNAPSHOT_PREFIX: &str = "disk_growth_";
const SNAPSHOT_SUFFIX: &str = ".json";

/// 显著增长阈值：1 GiB。
const SIGNIFICANT_DIFF: i64 = 1024 * 1024 * 1024;
/// 快速增长阈值：300 MiB。
const FAST_DIFF: i64 = 300 * 1024 * 1024;

/// 快照中的单个目录条目。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotEntry {
    /// 相对快照根的路径（根自身为 ""，分隔符统一为 `/`）。
    pub path: String,
    /// 子树分配大小（字节，文件已聚合进目录）。
    pub size: u64,
    /// 子树最新修改时间（Unix 秒，0 = 未知）。
    pub modified: i64,
}

/// 一份完整的目录快照（一次扫描的落盘单元）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSnapshot {
    /// 生成时间（Unix 秒），也是仓库保留策略的排序依据。
    pub timestamp: i64,
    /// 展示日期 "YYYY-MM-DD HH:MM"（UTC，避免为了本地时区引入日期库）。
    pub date: String,
    /// 快照根路径（用户选择的展示路径，仅用于展示与分组）。
    pub root: String,
    /// 根目录子树总大小（字节）。
    pub total_size: u64,
    /// 全部目录条目（根在首位，其余按遍历顺序）。
    pub entries: Vec<SnapshotEntry>,
    /// 文件级条目（相对根路径，只含 ≥1 MB 的文件；旧快照没有该字段时为空）。
    #[serde(default)]
    pub files: Vec<SnapshotEntry>,
    /// 格式版本（字段不兼容变更时递增）。
    pub version: u8,
}

/// 快照文件元信息（列表用，不携带全部条目，避免前端拿到整棵树）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotMeta {
    /// 仓库内的文件名（不含目录）。
    pub file: String,
    pub timestamp: i64,
    pub date: String,
    pub root: String,
    pub total_size: u64,
    pub entry_count: usize,
}

/// 快照仓库：读写应用数据目录下的快照文件，保留最近 [`MAX_SNAPSHOTS`] 份。
///
/// 目录由调用方（Tauri 层）传入应用数据目录；`new` 不创建目录，
/// `save` 时才按需创建，因此空仓库/目录不存在时的 `list` 是空列表而不是错误。
pub struct SnapshotStore {
    dir: PathBuf,
}

impl SnapshotStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    /// 按时间从新到旧列出全部快照；读取/解析失败的文件静默跳过。
    ///
    /// 排序只依赖文件内容里的 timestamp，不信任文件名，改名不会改变顺序。
    pub fn list(&self) -> Vec<SnapshotMeta> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut metas: Vec<SnapshotMeta> = entries
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                if !is_snapshot_file(&file) {
                    return None;
                }
                let snapshot = self.load(&file).ok()?;
                Some(SnapshotMeta {
                    file,
                    timestamp: snapshot.timestamp,
                    date: snapshot.date,
                    root: snapshot.root,
                    total_size: snapshot.total_size,
                    entry_count: snapshot.entries.len(),
                })
            })
            .collect();
        metas.sort_by(|a, b| {
            b.timestamp
                .cmp(&a.timestamp)
                .then_with(|| b.file.cmp(&a.file))
        });
        metas
    }

    /// 读取一份快照。`file` 必须是仓库内的纯文件名（拒绝路径分隔符与 `..`）。
    pub fn load(&self, file: &str) -> Result<DiskSnapshot, DiskError> {
        validate_file_name(file)?;
        let text = fs::read_to_string(self.dir.join(file))?;
        DiskSnapshot::from_json(&text)
    }

    /// 写入快照并按 timestamp 清理旧文件，返回新快照的元信息。
    ///
    /// 先写 `.tmp` 再改名：中途崩溃只会留下不被 `list` 识别的临时文件，
    /// 不会出现半截 JSON 被当成有效快照。
    pub fn save(&self, snapshot: &DiskSnapshot) -> Result<SnapshotMeta, DiskError> {
        fs::create_dir_all(&self.dir)?;
        let file = format!(
            "{}{}{}",
            SNAPSHOT_PREFIX, snapshot.timestamp, SNAPSHOT_SUFFIX
        );
        let path = self.dir.join(&file);
        let tmp = self.dir.join(format!("{file}.tmp"));
        fs::write(&tmp, snapshot.to_json())?;
        fs::rename(&tmp, &path)?;
        self.prune()?;
        Ok(SnapshotMeta {
            file,
            timestamp: snapshot.timestamp,
            date: snapshot.date.clone(),
            root: snapshot.root.clone(),
            total_size: snapshot.total_size,
            entry_count: snapshot.entries.len(),
        })
    }

    /// 删除一份快照。`file` 的校验规则与 [`SnapshotStore::load`] 相同。
    pub fn delete(&self, file: &str) -> Result<(), DiskError> {
        validate_file_name(file)?;
        fs::remove_file(self.dir.join(file))?;
        Ok(())
    }

    /// 保留最近 [`MAX_SNAPSHOTS`] 份有效快照；损坏文件没有可信 timestamp，不参与清理。
    fn prune(&self) -> Result<(), DiskError> {
        for meta in self.list().into_iter().skip(MAX_SNAPSHOTS) {
            fs::remove_file(self.dir.join(&meta.file))?;
        }
        Ok(())
    }
}

/// 从已扫描的目录树生成快照（根自身 path 为 ""）。
///
/// 大小直接取节点的子树聚合值：扫描阶段已经完成硬链接去重与跨挂载点裁剪，
/// 这里不重新计量，保证快照与 treemap 展示的数字完全一致。
pub fn snapshot_from_tree(tree: &ScanTree) -> DiskSnapshot {
    let mut entries = Vec::new();
    collect_entries(&tree.tree, "", &mut entries);
    // 文件条目来自扫描时保留的 ≥1 MB 文件索引（绝对路径 → 相对快照根）
    let files = tree
        .files
        .iter()
        .filter_map(|file| {
            let path = relative_path(&tree.root, Path::new(&file.path))?;
            Some(SnapshotEntry {
                path,
                size: file.bytes,
                modified: file.modified,
            })
        })
        .collect();
    let timestamp = unix_now();
    DiskSnapshot {
        timestamp,
        date: format_date(timestamp),
        root: tree.display_root.to_string_lossy().to_string(),
        total_size: tree.stats.total_bytes,
        entries,
        files,
        version: SNAPSHOT_VERSION,
    }
}

/// 绝对路径 → 相对快照根的 `/` 分隔路径（不在根下返回 None）。
fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// 先序遍历：每个目录一条，子目录路径用 `/` 拼接（跨平台统一）。
fn collect_entries(node: &TreeNode, path: &str, entries: &mut Vec<SnapshotEntry>) {
    entries.push(SnapshotEntry {
        path: path.to_string(),
        size: node.bytes,
        modified: node.modified,
    });
    for child in &node.children {
        let child_path = if path.is_empty() {
            child.name.clone()
        } else {
            format!("{path}/{}", child.name)
        };
        collect_entries(child, &child_path, entries);
    }
}

/// 增长分级：按目录相对上一份快照的字节差划分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrowthLevel {
    /// 显著增长（>= 1 GiB）
    Significant,
    /// 快速增长（>= 300 MiB）
    Fast,
    /// 一般增长（> 0）
    Minor,
    /// 无变化
    Stable,
    /// 变小或消失
    Decreased,
    /// 上一份快照没有该路径
    New,
}

/// 单个目录的增长条目。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthEntry {
    pub path: String,
    pub name: String,
    pub old_size: u64,
    pub new_size: u64,
    /// 字节差（新增为正，变小/消失为负）；超出 i64 时饱和。
    pub diff: i64,
    /// 相对旧大小的百分比（old_size = 0 时为 0，保留 1 位小数由前端负责）。
    pub diff_percent: f64,
    pub level: GrowthLevel,
}

/// 两份快照的对比报告。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthReport {
    pub root: String,
    pub previous: SnapshotMeta,
    pub current: SnapshotMeta,
    pub total_old: u64,
    pub total_new: u64,
    /// 按 |diff| 降序，最多 max_entries 条。
    pub entries: Vec<GrowthEntry>,
}

/// 对比两份同根快照。`max_entries` 由调用方钳制在 50..=1000。
///
/// 以相对路径为键取并集：两份快照都有的路径按大小差分级；只在新快照出现的
/// 标记 `New`；只在旧快照出现的按“变小到 0”处理（`Decreased`），
/// 否则删掉一个大目录反而不会出现在报告里。
pub fn compare(
    previous: &DiskSnapshot,
    previous_meta: &SnapshotMeta,
    current: &DiskSnapshot,
    current_meta: &SnapshotMeta,
    max_entries: usize,
) -> GrowthReport {
    let previous_by_path: HashMap<&str, &SnapshotEntry> = previous
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let current_by_path: HashMap<&str, &SnapshotEntry> = current
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();

    let mut entries = Vec::with_capacity(current.entries.len().max(previous.entries.len()));
    for entry in &previous.entries {
        if !current_by_path.contains_key(entry.path.as_str()) {
            entries.push(entry_from_diff(
                &entry.path,
                entry_name(&entry.path, &previous.root),
                Some(entry.size),
                None,
            ));
        }
    }
    for entry in &current.entries {
        let old = previous_by_path
            .get(entry.path.as_str())
            .map(|item| item.size);
        entries.push(entry_from_diff(
            &entry.path,
            entry_name(&entry.path, &current.root),
            old,
            Some(entry.size),
        ));
    }
    sort_by_abs_diff(&mut entries);
    entries.truncate(max_entries);
    GrowthReport {
        root: current.root.clone(),
        previous: previous_meta.clone(),
        current: current_meta.clone(),
        total_old: previous.total_size,
        total_new: current.total_size,
        entries,
    }
}

/// 某个目录的直接子项变化（分页），用于从增长榜下钻。
///
/// `path` 必须是快照条目的相对路径（根为 ""）；与 [`compare`] 一致，
/// 未变化的子项也返回（`Stable` 排在末尾），方便下钻时看到目录全貌。
pub fn details(
    previous: &DiskSnapshot,
    current: &DiskSnapshot,
    path: &str,
    offset: usize,
    limit: usize,
) -> Vec<GrowthEntry> {
    let previous_children = direct_children(previous, path);
    let current_children = direct_children(current, path);

    let mut entries = Vec::with_capacity(previous_children.len().max(current_children.len()));
    for (child_path, entry) in &previous_children {
        if !current_children.contains_key(child_path) {
            entries.push(entry_from_diff(
                child_path,
                leaf_name(child_path).to_string(),
                Some(entry.size),
                None,
            ));
        }
    }
    for (child_path, entry) in &current_children {
        let old = previous_children.get(child_path).map(|item| item.size);
        entries.push(entry_from_diff(
            child_path,
            leaf_name(child_path).to_string(),
            old,
            Some(entry.size),
        ));
    }
    sort_by_abs_diff(&mut entries);
    entries.into_iter().skip(offset).take(limit).collect()
}

/// 某个目录直接子文件的变化（分页），与 [`details`] 同一分级 / 排序口径。
///
/// 只比较 ≥1 MB 的文件（快照的文件阈值）；`path` 为相对路径，根为 ""。
pub fn file_details(
    previous: &DiskSnapshot,
    current: &DiskSnapshot,
    path: &str,
    offset: usize,
    limit: usize,
) -> Vec<GrowthEntry> {
    let collect = |snapshot: &DiskSnapshot| -> HashMap<String, u64> {
        snapshot
            .files
            .iter()
            .filter(|file| is_direct_child(path, &file.path))
            .map(|file| (leaf_name(&file.path).to_string(), file.size))
            .collect()
    };
    let old = collect(previous);
    let new = collect(current);
    let mut names: Vec<&String> = old.keys().chain(new.keys()).collect();
    names.sort();
    names.dedup();
    let mut entries: Vec<GrowthEntry> = names
        .into_iter()
        .map(|name| {
            let full = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}/{name}")
            };
            entry_from_diff(
                &full,
                name.clone(),
                old.get(name).copied(),
                new.get(name).copied(),
            )
        })
        .collect();
    sort_by_abs_diff(&mut entries);
    entries.into_iter().skip(offset).take(limit).collect()
}

/// 收集某个目录在两份快照中的直接子项（路径 -> 条目）。
fn direct_children<'a>(
    snapshot: &'a DiskSnapshot,
    parent: &str,
) -> HashMap<&'a str, &'a SnapshotEntry> {
    snapshot
        .entries
        .iter()
        .filter(|entry| is_direct_child(parent, &entry.path))
        .map(|entry| (entry.path.as_str(), entry))
        .collect()
}

/// `candidate` 是否是 `parent` 的直接子项（只多一层路径）。
fn is_direct_child(parent: &str, candidate: &str) -> bool {
    if parent.is_empty() {
        !candidate.is_empty() && !candidate.contains('/')
    } else {
        candidate
            .strip_prefix(parent)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
    }
}

/// 构造一条增长条目；`old`/`new` 为 None 表示该路径只存在于另一侧。
fn entry_from_diff(path: &str, name: String, old: Option<u64>, new: Option<u64>) -> GrowthEntry {
    let old_size = old.unwrap_or(0);
    let new_size = new.unwrap_or(0);
    // 用 i128 计算再饱和到 i64：u64 的大小差在极端值下会溢出 i64
    let diff = (i128::from(new_size) - i128::from(old_size))
        .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
    let level = if old.is_none() {
        GrowthLevel::New
    } else {
        level_of(diff)
    };
    let diff_percent = if old_size > 0 {
        diff as f64 / old_size as f64 * 100.0
    } else {
        0.0
    };
    GrowthEntry {
        path: path.to_string(),
        name,
        old_size,
        new_size,
        diff,
        diff_percent,
        level,
    }
}

/// 分级规则：新增由调用方单独判断，这里只看有符号差值。
fn level_of(diff: i64) -> GrowthLevel {
    if diff >= SIGNIFICANT_DIFF {
        GrowthLevel::Significant
    } else if diff >= FAST_DIFF {
        GrowthLevel::Fast
    } else if diff > 0 {
        GrowthLevel::Minor
    } else if diff == 0 {
        GrowthLevel::Stable
    } else {
        GrowthLevel::Decreased
    }
}

/// 按 |diff| 降序；同差值按路径升序，保证结果稳定可测试。
fn sort_by_abs_diff(entries: &mut [GrowthEntry]) {
    entries.sort_by(|a, b| {
        b.diff
            .unsigned_abs()
            .cmp(&a.diff.unsigned_abs())
            .then_with(|| a.path.cmp(&b.path))
    });
}

/// 条目的展示名：根用根路径的最后一段，其余用路径最后一段。
fn entry_name(path: &str, root: &str) -> String {
    if path.is_empty() {
        root_name(root)
    } else {
        leaf_name(path).to_string()
    }
}

fn leaf_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn root_name(root: &str) -> String {
    Path::new(root).file_name().map_or_else(
        || root.to_string(),
        |name| name.to_string_lossy().to_string(),
    )
}

/// 当前 Unix 秒。
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

/// Unix 秒 -> "YYYY-MM-DD HH:MM"（UTC）。
///
/// 手写 civil_from_days（Howard Hinnant 算法）而不是引入 chrono：
/// timestamp 才是排序依据，date 只是给列表展示用。
fn format_date(timestamp: i64) -> String {
    let secs = timestamp.max(0) as u64;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// 自 1970-01-01 起的天数 -> (年, 月, 日)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

/// 只接受仓库内的纯文件名：拒绝路径分隔符、`..`、`.`、空串与绝对路径。
///
/// 用路径组件判断而不是字符串前缀，Windows 的盘符/前缀与 Unix 的根都能覆盖；
/// 额外显式拒绝反斜杠，保证同一份代码在两个平台上语义一致。
fn validate_file_name(file: &str) -> Result<(), DiskError> {
    let single_component = {
        let mut components = Path::new(file).components();
        matches!(
            (components.next(), components.next()),
            (Some(Component::Normal(_)), None)
        )
    };
    if file.contains('/') || file.contains('\\') || file.contains("..") || !single_component {
        return Err(invalid_input("快照文件名不合法：不能包含路径分隔符或 .."));
    }
    Ok(())
}

/// 是否是快照文件名（前缀 + 整数 timestamp + 后缀）。
fn is_snapshot_file(file: &str) -> bool {
    file.strip_prefix(SNAPSHOT_PREFIX)
        .and_then(|rest| rest.strip_suffix(SNAPSHOT_SUFFIX))
        .is_some_and(|stamp| !stamp.is_empty() && stamp.parse::<i64>().is_ok())
}

fn invalid_input(message: impl Into<String>) -> DiskError {
    DiskError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message.into(),
    ))
}

impl DiskSnapshot {
    /// 序列化为仓库使用的 JSON（camelCase 字段与前端共享）。
    fn to_json(&self) -> String {
        serde_json::to_string(self).expect("快照只含可序列化字段")
    }

    /// 从仓库 JSON 还原；损坏文件按 InvalidData 报错，由调用方跳过。
    fn from_json(text: &str) -> Result<Self, DiskError> {
        serde_json::from_str(text).map_err(|err| {
            DiskError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                err.to_string(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{TreeLimits, TreeProgress, scan_tree};
    use std::sync::atomic::AtomicBool;

    fn no_progress() -> impl FnMut(TreeProgress) {
        |_| {}
    }

    fn entry(path: &str, size: u64) -> SnapshotEntry {
        SnapshotEntry {
            path: path.to_string(),
            size,
            modified: 0,
        }
    }

    fn snapshot(timestamp: i64, entries: Vec<SnapshotEntry>) -> DiskSnapshot {
        let total_size = entries
            .iter()
            .find(|item| item.path.is_empty())
            .map_or(0, |item| item.size);
        DiskSnapshot {
            timestamp,
            date: format_date(timestamp),
            root: "/tmp/root".to_string(),
            total_size,
            entries,
            files: Vec::new(),
            version: SNAPSHOT_VERSION,
        }
    }

    fn meta_of(snapshot: &DiskSnapshot) -> SnapshotMeta {
        SnapshotMeta {
            file: format!("disk_growth_{}.json", snapshot.timestamp),
            timestamp: snapshot.timestamp,
            date: snapshot.date.clone(),
            root: snapshot.root.clone(),
            total_size: snapshot.total_size,
            entry_count: snapshot.entries.len(),
        }
    }

    fn level_of_path(report: &GrowthReport, path: &str) -> GrowthLevel {
        report
            .entries
            .iter()
            .find(|item| item.path == path)
            .unwrap_or_else(|| panic!("报告里缺少 {path}"))
            .level
    }

    #[test]
    fn date_formats_as_utc_minutes() {
        assert_eq!(format_date(0), "1970-01-01 00:00");
        assert_eq!(format_date(1_700_000_000), "2023-11-14 22:13");
    }

    #[test]
    fn snapshot_from_tree_walks_real_directory_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("proj/src")).unwrap();
        fs::write(root.join("proj/src/main.rs"), vec![0u8; 4096]).unwrap();
        fs::write(root.join("top.bin"), vec![0u8; 1024]).unwrap();

        let tree = scan_tree(
            &root,
            &root,
            None,
            TreeLimits::default(),
            &AtomicBool::new(false),
            &mut no_progress(),
        )
        .unwrap();
        let snapshot = snapshot_from_tree(&tree);

        assert_eq!(snapshot.entries.first().map(|e| e.path.as_str()), Some(""));
        assert_eq!(snapshot.total_size, tree.stats.total_bytes);
        assert_eq!(snapshot.entries[0].size, tree.stats.total_bytes);
        assert_eq!(snapshot.version, SNAPSHOT_VERSION);
        assert_eq!(snapshot.root, root.to_string_lossy());
        assert_eq!(snapshot.date.len(), 16);
        assert!(snapshot.entries[0].modified > 0);

        let proj = snapshot
            .entries
            .iter()
            .find(|e| e.path == "proj")
            .expect("proj 目录条目");
        let src = snapshot
            .entries
            .iter()
            .find(|e| e.path == "proj/src")
            .expect("子目录用 / 拼接相对路径");
        assert_eq!(proj.size, src.size, "父目录是子树聚合值");
        assert!(src.size >= 4096, "文件字节已聚合进目录: {}", src.size);
        assert!(snapshot.entries[0].size >= proj.size + 1024);
        assert!(
            snapshot
                .entries
                .iter()
                .all(|e| !e.path.ends_with(".rs") && !e.path.ends_with(".bin")),
            "快照只记录目录"
        );
    }

    #[test]
    fn store_roundtrip_and_keeps_latest_three() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(&tmp.path().join("snapshots"));

        for timestamp in [100, 200, 300] {
            store
                .save(&snapshot(timestamp, vec![entry("", timestamp as u64 * 10)]))
                .unwrap();
        }
        let listed = store.list();
        assert_eq!(listed.len(), 3);
        assert_eq!(
            listed.iter().map(|m| m.timestamp).collect::<Vec<_>>(),
            vec![300, 200, 100],
            "列表按时间从新到旧"
        );

        // 落盘后再读回：字段逐一还原
        let loaded = store.load(&listed[0].file).unwrap();
        assert_eq!(loaded.timestamp, 300);
        assert_eq!(loaded.root, "/tmp/root");
        assert_eq!(loaded.total_size, 3000);
        assert_eq!(loaded.entries, vec![entry("", 3000)]);
        assert_eq!(loaded.version, SNAPSHOT_VERSION);

        // 损坏文件被跳过，但不会被清理误删
        let corrupt = tmp.path().join("snapshots/disk_growth_999.json");
        fs::write(&corrupt, "not json").unwrap();
        assert_eq!(store.list().len(), 3);

        // 第四次保存后最旧的 100 被清理
        let saved = store.save(&snapshot(400, vec![entry("", 1)])).unwrap();
        assert_eq!(saved.file, "disk_growth_400.json");
        assert_eq!(saved.entry_count, 1);
        let listed = store.list();
        assert_eq!(
            listed.iter().map(|m| m.timestamp).collect::<Vec<_>>(),
            vec![400, 300, 200]
        );
        assert!(!tmp.path().join("snapshots/disk_growth_100.json").exists());
        assert!(corrupt.exists(), "损坏文件没有可信 timestamp，不参与清理");

        // 删除
        store.delete(&listed[2].file).unwrap();
        assert_eq!(
            store.list().iter().map(|m| m.timestamp).collect::<Vec<_>>(),
            vec![400, 300]
        );
    }

    #[test]
    fn load_and_delete_reject_traversal_names() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(tmp.path());
        // 穿越目标真实存在，更说明必须在碰文件系统之前拒绝
        fs::write(tmp.path().join("x.json"), "{}").unwrap();
        for bad in [
            "../x.json",
            "a/b.json",
            "..\\x.json",
            "..",
            ".",
            "",
            "/abs.json",
        ] {
            for result in [store.load(bad).map(|_| ()), store.delete(bad)] {
                match result {
                    Err(DiskError::Io(err)) => {
                        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}")
                    }
                    other => panic!("{bad:?} 应被拒绝: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn json_roundtrip_preserves_escapes_and_large_sizes() {
        let snapshot = DiskSnapshot {
            timestamp: 42,
            date: "2024-01-02 03:04".to_string(),
            root: "/tmp/quote\" and \\ and 中文".to_string(),
            total_size: u64::MAX - 1,
            entries: vec![
                SnapshotEntry {
                    path: "a/\"x\"".to_string(),
                    size: u64::MAX,
                    modified: -1,
                },
                SnapshotEntry {
                    path: String::new(),
                    size: 0,
                    modified: 1_700_000_000,
                },
            ],
            files: Vec::new(),
            version: SNAPSHOT_VERSION,
        };
        let parsed = DiskSnapshot::from_json(&snapshot.to_json()).unwrap();
        assert_eq!(parsed.timestamp, snapshot.timestamp);
        assert_eq!(parsed.date, snapshot.date);
        assert_eq!(parsed.root, snapshot.root);
        assert_eq!(parsed.total_size, snapshot.total_size);
        assert_eq!(parsed.entries, snapshot.entries);
        assert_eq!(parsed.version, snapshot.version);

        assert!(DiskSnapshot::from_json("not json").is_err());
        assert!(DiskSnapshot::from_json("{\"timestamp\": 1}").is_err());
    }

    #[test]
    fn compare_classifies_sorts_and_truncates() {
        const MIB: u64 = 1024 * 1024;
        const GIB: u64 = 1024 * MIB;
        let previous = snapshot(
            100,
            vec![
                entry("", 1_000_000),
                entry("big", GIB),
                entry("fast", 100 * MIB),
                entry("minor", 1_000),
                entry("stable", 5_000),
                entry("shrink", 10_000),
                entry("gone", 700),
            ],
        );
        let current = snapshot(
            200,
            vec![
                entry("", 1_000_000),
                entry("big", 2 * GIB),
                entry("fast", 400 * MIB),
                entry("minor", 1_500),
                entry("stable", 5_000),
                entry("shrink", 2_000),
                entry("new", 800),
            ],
        );

        let report = compare(
            &previous,
            &meta_of(&previous),
            &current,
            &meta_of(&current),
            100,
        );
        assert_eq!(report.root, "/tmp/root");
        assert_eq!(report.total_old, previous.total_size);
        assert_eq!(report.total_new, current.total_size);
        assert_eq!(report.previous.timestamp, 100);
        assert_eq!(report.current.timestamp, 200);

        // 六种分级
        assert_eq!(level_of_path(&report, "new"), GrowthLevel::New);
        assert_eq!(level_of_path(&report, "big"), GrowthLevel::Significant);
        assert_eq!(level_of_path(&report, "fast"), GrowthLevel::Fast);
        assert_eq!(level_of_path(&report, "minor"), GrowthLevel::Minor);
        assert_eq!(level_of_path(&report, "stable"), GrowthLevel::Stable);
        assert_eq!(level_of_path(&report, "shrink"), GrowthLevel::Decreased);
        assert_eq!(
            level_of_path(&report, "gone"),
            GrowthLevel::Decreased,
            "消失的路径按变小到 0 处理"
        );

        // 按 |diff| 降序（同差值按路径）
        assert_eq!(
            report
                .entries
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>(),
            vec![
                "big", "fast", "shrink", "new", "gone", "minor", "", "stable"
            ]
        );
        assert!(
            report
                .entries
                .windows(2)
                .all(|pair| pair[0].diff.unsigned_abs() >= pair[1].diff.unsigned_abs())
        );

        let fast = report.entries.iter().find(|e| e.path == "fast").unwrap();
        assert_eq!(fast.old_size, 100 * MIB);
        assert_eq!(fast.new_size, 400 * MIB);
        assert_eq!(fast.diff, 300 * MIB as i64);
        assert!((fast.diff_percent - 300.0).abs() < 1e-9);

        let new = report.entries.iter().find(|e| e.path == "new").unwrap();
        assert_eq!((new.old_size, new.diff_percent), (0, 0.0));

        // max_entries 截断
        let top3 = compare(
            &previous,
            &meta_of(&previous),
            &current,
            &meta_of(&current),
            3,
        );
        assert_eq!(
            top3.entries
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>(),
            vec!["big", "fast", "shrink"]
        );
    }

    #[test]
    fn details_lists_direct_children_with_paging() {
        let previous = snapshot(
            100,
            vec![
                entry("", 1_000),
                entry("a", 900),
                entry("a/x", 100),
                entry("a/y", 500),
                entry("a/same", 10),
                entry("a/deep/z", 1),
                entry("b", 5),
            ],
        );
        let current = snapshot(
            200,
            vec![
                entry("", 1_000),
                entry("a", 800),
                entry("a/x", 300),
                entry("a/y", 100),
                entry("a/new", 50),
                entry("a/same", 10),
                entry("a/deep/z", 1),
                entry("b", 5),
            ],
        );

        let all = details(&previous, &current, "a", 0, 10);
        assert_eq!(
            all.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["a/y", "a/x", "a/new", "a/same"],
            "只取直接子项，按 |diff| 降序"
        );
        let y = &all[0];
        assert_eq!((y.old_size, y.new_size, y.diff), (500, 100, -400));
        assert_eq!(y.level, GrowthLevel::Decreased);
        assert_eq!(all[2].level, GrowthLevel::New);

        // 分页切片
        let page = details(&previous, &current, "a", 1, 2);
        assert_eq!(
            page.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["a/x", "a/new"]
        );

        // 根下钻
        assert_eq!(
            details(&previous, &current, "", 0, 10)
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );

        assert!(details(&previous, &current, "nope", 0, 10).is_empty());
        assert!(details(&previous, &current, "a", 0, 0).is_empty());
    }

    #[test]
    fn file_details_compares_direct_child_files() {
        let file = |path: &str, size: u64| SnapshotEntry {
            path: path.to_string(),
            size,
            modified: 0,
        };
        let previous = DiskSnapshot {
            files: vec![
                file("proj/a.bin", 10),
                file("proj/gone.bin", 5),
                file("proj/sub/deep.bin", 7),
            ],
            ..snapshot(1, vec![])
        };
        let current = DiskSnapshot {
            files: vec![file("proj/a.bin", 30), file("proj/new.bin", 20)],
            ..snapshot(2, vec![])
        };

        let rows = file_details(&previous, &current, "proj", 0, 10);
        let by_name: HashMap<&str, &GrowthEntry> =
            rows.iter().map(|row| (row.name.as_str(), row)).collect();
        // 只比较直接子文件：更深层的 deep.bin 不在这一层
        assert!(!by_name.contains_key("deep.bin"));
        let grown = by_name["a.bin"];
        assert_eq!((grown.old_size, grown.new_size, grown.diff), (10, 30, 20));
        assert_eq!(grown.level, GrowthLevel::Minor);
        assert_eq!(by_name["new.bin"].level, GrowthLevel::New);
        assert_eq!(by_name["gone.bin"].level, GrowthLevel::Decreased);

        // 分页
        assert_eq!(file_details(&previous, &current, "proj", 1, 1).len(), 1);
        assert!(file_details(&previous, &current, "nope", 0, 10).is_empty());
    }
}
