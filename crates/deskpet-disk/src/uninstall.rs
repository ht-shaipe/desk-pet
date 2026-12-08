//! 应用卸载残留：扫描 `.app` 包关联的偏好/缓存/容器等数据，支持一键移入废纸篓。
//!
//! 触发链路（Tauri 侧）：`~/.Trash` 轮询发现新移入的 .app → 读 Info.plist 取
//! bundle id → 在固定 Library 位置按 bundle id / 应用名匹配残留 → 弹窗列出 →
//! 用户确认后逐项移入废纸篓（可恢复，对齐 [`crate::removal`] 的护栏约定）。
//!
//! 匹配口径：bundle id 命中（`contains`，如 `group.{id}`、`{id}.savedState`）
//! 为主，应用名精确命中只用于 Application Support / Logs 两个目录。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::size::allocated_size;

/// 单条残留数据（path/size/kind 由扫描结果决定，清除护栏以此为准）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppTrace {
    pub path: String,
    pub size: u64,
    /// 残留类别（preferences/caches/support/containers/logs/state/webkit/...）
    pub kind: String,
}

/// 一个应用的全部关联残留。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppTraces {
    pub bundle_id: String,
    pub name: String,
    pub traces: Vec<AppTrace>,
    pub total_size: u64,
}

/// 残留扫描位置：Library 相对目录 + 类别名。
/// `match_name = true` 时额外允许条目名与应用名精确相等（仅限内容型目录）。
const TRACE_DIRS: &[(&str, &str, bool)] = &[
    ("Library/Preferences", "preferences", false),
    ("Library/Caches", "caches", false),
    ("Library/Application Support", "support", true),
    ("Library/Containers", "containers", false),
    ("Library/Group Containers", "group-containers", false),
    ("Library/Logs", "logs", true),
    ("Library/Saved Application State", "state", false),
    ("Library/WebKit", "webkit", false),
    ("Library/HTTPStorages", "httpstorages", false),
    ("Library/Application Scripts", "scripts", false),
    ("Library/Cookies", "cookies", false),
    ("Library/LaunchAgents", "launchagents", false),
];

/// 读 `.app` 包的 CFBundleIdentifier（Info.plist 解析失败或为空返回 None）。
pub fn read_bundle_id(bundle_path: &Path) -> Option<String> {
    let value = plist::Value::from_file(bundle_path.join("Contents/Info.plist")).ok()?;
    let dict = value.as_dictionary()?;
    let id = dict.get("CFBundleIdentifier")?.as_string()?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// 扫描一个 `.app` 包的关联残留。bundle_path 可为废纸篓里的任意路径；
/// 返回 None 表示不是 .app 包或读不到 Info.plist。
pub fn scan_app_traces(bundle_path: &Path) -> Option<AppTraces> {
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    collect_traces(&home, bundle_path)
}

/// 以显式 home 收集残留（Tauri 侧与测试共用）。
fn collect_traces(home: &Path, bundle_path: &Path) -> Option<AppTraces> {
    let name = bundle_path.file_stem()?.to_string_lossy().into_owned();
    let bundle_id = read_bundle_id(bundle_path)?;
    Some(scan_traces_with_home(home, bundle_id.trim(), &name))
}

/// 以显式 home 扫描（测试友好）：bundle_path 仅用于日志语义，匹配不依赖它。
pub fn scan_traces_with_home(home: &Path, bundle_id: &str, name: &str) -> AppTraces {
    let mut traces: Vec<AppTrace> = Vec::new();
    let mut seen = BTreeSet::new();
    let bundle_id = bundle_id.trim();
    for (rel, kind, match_name) in TRACE_DIRS {
        let dir = home.join(rel);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            // 跳过隐藏文件与当前应用自身的可执行残留（bundle 本体已在废纸篓）
            if file_name.starts_with('.') {
                continue;
            }
            let id_hit = !bundle_id.is_empty() && file_name.contains(bundle_id);
            let name_hit = *match_name && !name.is_empty() && file_name == name;
            if !id_hit && !name_hit {
                continue;
            }
            let path = entry.path();
            let key = path.to_string_lossy().into_owned();
            if !seen.insert(key.clone()) {
                continue;
            }
            let size = path_size(&path);
            traces.push(AppTrace {
                path: key,
                size,
                kind: (*kind).to_string(),
            });
        }
    }
    traces.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    let total_size = traces.iter().map(|t| t.size).sum();
    AppTraces {
        bundle_id: bundle_id.to_string(),
        name: name.to_string(),
        traces,
        total_size,
    }
}

/// 清除残留：把请求路径逐个移入废纸篓（可恢复）。
///
/// 护栏：只接受**当前扫描结果**里存在的路径（防过期/篡改路径误删），
/// 且路径必须位于用户 Library 或系统 /Library 树内。
/// 返回 (成功条数, 释放字节)。
pub fn clean_traces(
    home: &Path,
    bundle_path: &Path,
    requested: &[String],
) -> Result<(usize, u64), String> {
    clean_traces_with(home, bundle_path, requested, &|path| {
        trash::delete(path).map_err(|err| format!("移入废纸篓失败: {err}"))
    })
}

/// 删除操作可注入版本（测试用真实 fs 删除，避免把临时目录内容塞进系统废纸篓）。
pub fn clean_traces_with(
    home: &Path,
    bundle_path: &Path,
    requested: &[String],
    remove: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<(usize, u64), String> {
    let traces = collect_traces(home, bundle_path).ok_or("无法读取应用信息，已取消清理")?;
    let known: BTreeSet<&str> = traces.traces.iter().map(|t| t.path.as_str()).collect();
    let mut removed = 0usize;
    let mut freed = 0u64;
    for raw in requested {
        if !known.contains(raw.as_str()) {
            continue;
        }
        let path = PathBuf::from(raw);
        if !is_library_path(home, &path) {
            continue;
        }
        remove(&path)?;
        freed += traces
            .traces
            .iter()
            .find(|t| t.path == *raw)
            .map(|t| t.size)
            .unwrap_or(0);
        removed += 1;
    }
    Ok((removed, freed))
}

/// 护栏：路径必须位于 ~/Library 或 /Library 树内（残留数据只可能在这两处）。
fn is_library_path(home: &Path, path: &Path) -> bool {
    path.starts_with(home.join("Library")) || path.starts_with("/Library")
}

/// 路径体积：文件按磁盘分配大小；目录递归求和（限深，防符号链接循环）。
fn path_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        dir_size(path, 0)
    } else {
        allocated_size(&meta)
    }
}

fn dir_size(dir: &Path, depth: usize) -> u64 {
    if depth > 12 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            total += dir_size(&entry.path(), depth + 1);
        } else {
            total += allocated_size(&meta);
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 搭一个假 home + 假 .app 包（含 Info.plist），返回 (home, bundle_path)。
    fn setup_home(home: &Path) -> PathBuf {
        let bundle = home.join("Trash/StubApp.app");
        fs::create_dir_all(bundle.join("Contents")).unwrap();
        fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.deskpet.stubapp</string>
</dict></plist>"#,
        )
        .unwrap();

        // bundle id 命中的各类残留
        fs::create_dir_all(home.join("Library/Preferences")).unwrap();
        fs::write(
            home.join("Library/Preferences/com.deskpet.stubapp.plist"),
            "x",
        )
        .unwrap();
        fs::create_dir_all(home.join("Library/Caches/com.deskpet.stubapp.sub")).unwrap();
        fs::write(
            home.join("Library/Caches/com.deskpet.stubapp.sub/blob"),
            "yyy",
        )
        .unwrap();
        fs::create_dir_all(home.join("Library/Containers/com.deskpet.stubapp/Data")).unwrap();
        fs::create_dir_all(home.join("Library/Saved Application State")).unwrap();
        fs::write(
            home.join("Library/Saved Application State/com.deskpet.stubapp.savedState"),
            "z",
        )
        .unwrap();
        // 应用名命中（Application Support 允许按名匹配）
        fs::create_dir_all(home.join("Library/Application Support/StubApp")).unwrap();
        fs::write(home.join("Library/Application Support/StubApp/db"), "data").unwrap();
        // 不应命中的条目
        fs::write(home.join("Library/Preferences/com.other.plist"), "n").unwrap();
        fs::write(home.join("Library/Preferences/StubApp.plist"), "n").unwrap();
        bundle
    }

    #[test]
    fn scan_matches_bundle_id_and_name_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        let bundle = setup_home(&home);

        // bundle id 由 Info.plist 读出，扫描限定在测试 home 内
        assert_eq!(
            read_bundle_id(&bundle).as_deref(),
            Some("com.deskpet.stubapp")
        );
        let traces = scan_traces_with_home(&home, "com.deskpet.stubapp", "StubApp");
        let paths: Vec<&str> = traces.traces.iter().map(|t| t.path.as_str()).collect();

        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("Preferences/com.deskpet.stubapp.plist"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("Caches/com.deskpet.stubapp.sub"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("Containers/com.deskpet.stubapp"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("com.deskpet.stubapp.savedState"))
        );
        assert!(
            paths
                .iter()
                .any(|p| p.ends_with("Application Support/StubApp"))
        );
        // 不命中项不应出现
        assert!(!paths.iter().any(|p| p.ends_with("com.other.plist")));
        assert!(
            !paths
                .iter()
                .any(|p| p.ends_with("Preferences/StubApp.plist"))
        );
        assert_eq!(traces.traces.len(), 5);
        assert!(traces.total_size > 0);
        // 按体积降序
        let sizes: Vec<u64> = traces.traces.iter().map(|t| t.size).collect();
        let mut sorted = sizes.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(sizes, sorted);
    }

    #[test]
    fn read_bundle_id_rejects_missing_plist() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("Bare.app");
        fs::create_dir_all(bare.join("Contents")).unwrap();
        assert!(read_bundle_id(&bare).is_none());
        assert!(scan_app_traces(&bare).is_none());
    }

    #[test]
    fn clean_rejects_paths_outside_latest_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        let bundle = setup_home(&home);
        let trace = scan_traces_with_home(&home, "com.deskpet.stubapp", "StubApp");
        assert!(!trace.traces.is_empty());
        let known = &trace.traces[0].path;

        // 在扫描结果内的路径 + Library 外路径 + 未知路径
        let requested = vec![
            known.to_string(),
            home.join("Desktop/evil.txt").to_string_lossy().into_owned(),
            "/etc/passwd".to_string(),
            home.join("Library/Preferences/com.other.plist")
                .to_string_lossy()
                .into_owned(),
        ];
        // 用真实 fs 删除（不进系统废纸篓）
        let (removed, _) = clean_traces_with(&home, &bundle, &requested, &|p| {
            let meta = fs::symlink_metadata(p);
            if meta.is_ok_and(|m| m.is_dir()) {
                fs::remove_dir_all(p).map_err(|e| e.to_string())
            } else {
                fs::remove_file(p).map_err(|e| e.to_string())
            }
        })
        .expect("清理不应报错");
        // 只有扫描结果内的 1 条会被处理；Library 外/未知路径全部拒绝
        assert_eq!(removed, 1);
        // 被清除项已不在磁盘
        assert!(!Path::new(known).exists());
        // 未列入请求的扫描项仍在
        assert!(home.join("Library/Caches/com.deskpet.stubapp.sub").exists());
        assert!(home.join("Library/Containers/com.deskpet.stubapp").exists());
    }

    #[test]
    fn clean_fails_without_valid_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("Bare.app");
        fs::create_dir_all(&bare).unwrap();
        let err = clean_traces(tmp.path(), &bare, &[]).unwrap_err();
        assert!(err.contains("无法读取应用信息"));
    }
}
