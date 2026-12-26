use deskpet_store::ClipEntry;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;

const MAX_ENTRIES: usize = 500;
const MAX_CHARS: usize = 4000;
const POLL_INTERVAL_MS: u64 = 1000;
/// 图片 RGBA 字节数上限（约 12MB，超出跳过）
const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
/// 剪贴板图片目录总体积预算（200MB，超出按最旧非置顶淘汰）
const MAX_IMAGE_DIR_BYTES: u64 = 200 * 1024 * 1024;

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// FNV-1a 64 位哈希（图片内容签名，跨进程/重启稳定）。
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn persist(app: &AppHandle) -> Result<(), String> {
    let snapshot = app.state::<AppState>().clipboard.lock().unwrap().clone();
    app.state::<AppState>()
        .store
        .lock()
        .unwrap()
        .save_clipboard(&snapshot)
        .map_err(|e| e.to_string())
}

/// 删除磁盘上的剪贴板图片文件（条目被删除/截断/清空时调用）。
fn cleanup_image_files(app: &AppHandle, filenames: &[String]) {
    let Ok(dir) = crate::paths::data_dir(app) else {
        return;
    };
    let img_dir = dir.join("clip_images");
    for name in filenames {
        let _ = std::fs::remove_file(img_dir.join(name));
    }
}

/// 置顶在前，其余按更新时间倒序。
fn sort_entries(list: &mut [ClipEntry]) {
    list.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
}

/// 归一化剪贴板列表：置顶优先排序 → 条数上限淘汰（跳过置顶）→
/// 图片目录总体积预算淘汰（跳过置顶）。返回被淘汰的图片文件名供清盘。
fn normalize_entries(
    list: &mut Vec<ClipEntry>,
    max: usize,
    img_dir: Option<&Path>,
    budget: u64,
) -> Vec<String> {
    sort_entries(list);
    let mut orphans = Vec::new();
    // 条数上限：从尾部（最旧、非置顶）开始淘汰
    while list.len() > max {
        let Some(pos) = list.iter().rposition(|e| !e.pinned) else {
            break;
        };
        let e = list.remove(pos);
        if e.kind == "image" {
            orphans.push(e.text);
        }
    }
    // 图片目录体积预算
    if let Some(dir) = img_dir
        && budget > 0
    {
        let mut total: u64 = list
            .iter()
            .filter(|e| e.kind == "image")
            .filter_map(|e| std::fs::metadata(dir.join(&e.text)).ok())
            .map(|m| m.len())
            .sum();
        while total > budget {
            let Some(pos) = list.iter().rposition(|e| e.kind == "image" && !e.pinned) else {
                break;
            };
            let e = list.remove(pos);
            if let Ok(m) = std::fs::metadata(dir.join(&e.text)) {
                total = total.saturating_sub(m.len());
            }
            orphans.push(e.text);
        }
    }
    orphans
}

#[tauri::command]
pub fn get_clipboard_history(app: AppHandle) -> Vec<ClipEntry> {
    app.state::<AppState>().clipboard.lock().unwrap().clone()
}

#[tauri::command]
pub fn clear_clipboard_history(app: AppHandle) -> Result<(), String> {
    let image_files: Vec<String> = {
        let state = app.state::<AppState>();
        state
            .clipboard
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.kind == "image")
            .map(|e| e.text.clone())
            .collect()
    };
    cleanup_image_files(&app, &image_files);
    app.state::<AppState>().clipboard.lock().unwrap().clear();
    persist(&app)
}

/// 置顶/取消置顶（置顶条目不参与条数与图片体积淘汰）。
#[tauri::command]
pub fn set_clipboard_pinned(app: AppHandle, id: String, pinned: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut list = state.clipboard.lock().unwrap();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.pinned = pinned;
        }
        sort_entries(&mut list);
    }
    persist(&app)?;
    let _ = app.emit("clipboard://changed", ());
    Ok(())
}

#[tauri::command]
pub fn delete_clipboard_entry(app: AppHandle, id: String) -> Result<(), String> {
    let image_files: Vec<String> = {
        let state = app.state::<AppState>();
        state
            .clipboard
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.id == id && e.kind == "image")
            .map(|e| e.text.clone())
            .collect()
    };
    cleanup_image_files(&app, &image_files);
    {
        let state = app.state::<AppState>();
        state.clipboard.lock().unwrap().retain(|e| e.id != id);
    }
    persist(&app)
}

/// 批量删除剪贴板条目（按类型/日期条件清空时一次提交，避免逐条全量落库）。
#[tauri::command]
pub fn delete_clipboard_entries(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let image_files: Vec<String> = {
        let state = app.state::<AppState>();
        let list = state.clipboard.lock().unwrap();
        let id_set: std::collections::HashSet<&String> = ids.iter().collect();
        list.iter()
            .filter(|e| id_set.contains(&e.id) && e.kind == "image")
            .map(|e| e.text.clone())
            .collect()
    };
    cleanup_image_files(&app, &image_files);
    {
        let state = app.state::<AppState>();
        let id_set: std::collections::HashSet<&String> = ids.iter().collect();
        state
            .clipboard
            .lock()
            .unwrap()
            .retain(|e| !id_set.contains(&e.id));
    }
    persist(&app)
}

#[tauri::command]
pub fn copy_to_clipboard(text: String) -> Result<(), String> {
    deskpet_os::clipboard::copy_text(&text).map_err(|e| e.to_string())
}

/// 将 PNG 图片复制到系统剪贴板（按条目 id 查找文件）。
#[tauri::command]
pub fn copy_image_to_clipboard(app: AppHandle, filename: String) -> Result<(), String> {
    let dir = crate::paths::data_dir(&app)?;
    let path = dir.join("clip_images").join(&filename);
    let payload = deskpet_os::clipboard::read_png(&path).map_err(|e| e.to_string())?;
    let mut board = deskpet_os::clipboard::Clipboard::new().map_err(|e| e.to_string())?;
    board.write_image(&payload).map_err(|e| e.to_string())
}

/// 返回剪贴板图片目录的完整路径（前端用 convertFileSrc 拼接 asset URL）。
#[tauri::command]
pub fn get_clip_image_dir(app: AppHandle) -> Result<String, String> {
    let dir = crate::paths::data_dir(&app)?;
    Ok(dir.join("clip_images").to_string_lossy().to_string())
}

/// 云端拉取合并：按 id/内容去重合并进内存历史并落库，返回发生变更的条数。
/// deleted 为云端已删条目 id 列表，按 id 移除（含可能存在的图片条目，文件一并清理）。
#[tauri::command]
pub fn merge_clipboard_entries(
    app: AppHandle,
    entries: Vec<ClipEntry>,
    deleted: Vec<String>,
) -> Result<usize, String> {
    let mut merged = 0usize;
    // 锁内只做内存操作；图片文件清理（磁盘 I/O）收集起来在锁外执行，
    // 避免拿着剪贴板锁做文件系统访问。
    let mut images_to_cleanup: Vec<String> = Vec::new();
    let orphan_imgs: Vec<String> = {
        let state = app.state::<AppState>();
        let mut list = state.clipboard.lock().unwrap();

        if !deleted.is_empty() {
            let del_set: std::collections::HashSet<&String> = deleted.iter().collect();
            let removed_imgs: Vec<String> = list
                .iter()
                .filter(|e| del_set.contains(&e.id) && e.kind == "image")
                .map(|e| e.text.clone())
                .collect();
            list.retain(|e| !del_set.contains(&e.id));
            images_to_cleanup.extend(removed_imgs);
        }

        for e in entries {
            // 图片条目依赖本地文件，不参与云端合并
            if e.kind == "image" {
                continue;
            }
            let text = truncate_chars(e.text.trim(), MAX_CHARS);
            if text.is_empty() {
                continue;
            }
            let updated_at = e.updated_at;
            let copy_count = e.copy_count.max(1);
            let sig = e.sig.trim().to_string();
            // 同 id 优先命中，其次同内容条目（跨设备 id 不同但内容相同）
            let pos = list
                .iter()
                .position(|x| x.id == e.id)
                .or_else(|| list.iter().position(|x| x.kind == "text" && x.text == text));
            match pos {
                Some(i) => {
                    let cur = &mut list[i];
                    if updated_at > cur.updated_at {
                        *cur = ClipEntry {
                            id: cur.id.clone(),
                            text,
                            kind: "text".into(),
                            updated_at,
                            copy_count: copy_count.max(cur.copy_count),
                            sig,
                            pinned: cur.pinned,
                        };
                        merged += 1;
                    } else if copy_count > cur.copy_count {
                        cur.copy_count = copy_count;
                        merged += 1;
                    }
                }
                None => {
                    list.push(ClipEntry {
                        id: e.id,
                        text,
                        kind: "text".into(),
                        updated_at,
                        copy_count,
                        sig,
                        pinned: false,
                    });
                    merged += 1;
                }
            }
        }

        let img_dir = crate::paths::data_dir(&app)
            .ok()
            .map(|d| d.join("clip_images"));
        normalize_entries(
            &mut list,
            MAX_ENTRIES,
            img_dir.as_deref(),
            MAX_IMAGE_DIR_BYTES,
        )
    };
    images_to_cleanup.extend(orphan_imgs);
    if !images_to_cleanup.is_empty() {
        cleanup_image_files(&app, &images_to_cleanup);
    }
    persist(&app)?;
    let _ = app.emit("clipboard://changed", ());
    Ok(merged)
}

/// 启动剪贴板轮询线程：每秒读取一次系统剪贴板，捕获新文本/图片并广播事件。
pub fn start_poll(app: AppHandle) {
    // 启动时载入持久化的历史（SQLite）
    {
        let state = app.state::<AppState>();
        let mut history = state
            .store
            .lock()
            .unwrap()
            .get_clipboard()
            .unwrap_or_default();
        sort_entries(&mut history);
        *state.clipboard.lock().unwrap() = history;
    }

    std::thread::spawn(move || {
        let mut board = match deskpet_os::clipboard::Clipboard::new() {
            Ok(b) => b,
            Err(_) => return,
        };
        let mut last_text: Option<String> = None;
        let mut last_image_sig: Option<u64> = None;
        let img_dir = crate::paths::data_dir(&app)
            .ok()
            .map(|d| d.join("clip_images"));
        loop {
            std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));

            // 先尝试读文本；空文本或读取失败时 fall through 到图片检测
            let text = board
                .read_text()
                .ok()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());

            if let Some(text) = text {
                // 密码保险箱复制的敏感文本：命中跳过集合则完全不进入历史
                // （不更新 last_text、不落库、不广播）；集合过期清理由复制命令的 TTL 线程负责
                if app
                    .state::<AppState>()
                    .clipboard_secrets
                    .lock()
                    .unwrap()
                    .contains_key(&text)
                {
                    continue;
                }
                if last_text.as_deref() == Some(text.as_str()) {
                    continue;
                }
                last_text = Some(text.clone());
                last_image_sig = None;

                let stored = truncate_chars(&text, MAX_CHARS);
                let orphan_imgs: Vec<String> = {
                    let state = app.state::<AppState>();
                    let mut list = state.clipboard.lock().unwrap();
                    if list.first().map(|e| e.text.as_str()) == Some(stored.as_str()) {
                        continue;
                    }
                    // 全局去重：相同内容的历史条目上移为新条目，并累计复制次数
                    let prev = list
                        .iter()
                        .position(|e| e.kind == "text" && e.text == stored);
                    let count = prev.map_or(1, |i| list[i].copy_count.saturating_add(1));
                    if let Some(i) = prev {
                        list.remove(i);
                    }
                    let entry = ClipEntry {
                        id: format!("c-{}", now_millis()),
                        text: stored,
                        kind: "text".into(),
                        updated_at: now_millis(),
                        copy_count: count,
                        sig: String::new(),
                        pinned: false,
                    };
                    list.insert(0, entry);
                    normalize_entries(
                        &mut list,
                        MAX_ENTRIES,
                        img_dir.as_deref(),
                        MAX_IMAGE_DIR_BYTES,
                    )
                };
                cleanup_image_files(&app, &orphan_imgs);
                let _ = persist(&app);
                let _ = app.emit("clipboard://changed", ());
                continue;
            }

            // 文本为空或读取失败，尝试读图片
            let Ok(Some(img)) = board.read_image() else {
                continue;
            };
            if img.rgba.len() > MAX_IMAGE_BYTES {
                continue;
            }
            // 内容级签名：对解码后的 RGBA 字节做哈希（宽高/字节数会误判同尺寸不同图）
            let sig = fnv1a64(&img.rgba);
            if last_image_sig == Some(sig) {
                continue;
            }
            last_image_sig = Some(sig);
            last_text = None;
            let sig_str = format!("fnv64:{sig:016x}");

            // 历史同签名条目：命中则复用其 id/文件名（缩略图不失效）并累计次数
            let (entry_id, filename, count) = {
                let state = app.state::<AppState>();
                let list = state.clipboard.lock().unwrap();
                match list
                    .iter()
                    .position(|e| e.kind == "image" && e.sig == sig_str)
                {
                    Some(i) => (
                        list[i].id.clone(),
                        list[i].text.clone(),
                        list[i].copy_count.saturating_add(1),
                    ),
                    None => {
                        let filename = format!("c-{}.png", now_millis());
                        (filename[..filename.len() - 4].to_string(), filename, 1)
                    }
                }
            };

            // 保存 PNG 到 app_data_dir/clip_images/（复用旧文件名时原地覆盖）
            {
                let Ok(dir) = crate::paths::data_dir(&app) else {
                    continue;
                };
                let img_dir = dir.join("clip_images");
                let _ = std::fs::create_dir_all(&img_dir);
                let path = img_dir.join(&filename);
                if deskpet_os::clipboard::save_png(&path, &img).is_err() {
                    continue;
                }
            }

            let orphan_imgs: Vec<String> = {
                let state = app.state::<AppState>();
                let mut list = state.clipboard.lock().unwrap();
                // 图片内容级去重：同签名旧条目上移为新条目
                list.retain(|e| !(e.kind == "image" && e.sig == sig_str));
                let entry = ClipEntry {
                    id: entry_id,
                    text: filename,
                    kind: "image".into(),
                    updated_at: now_millis(),
                    copy_count: count,
                    sig: sig_str,
                    pinned: false,
                };
                list.insert(0, entry);
                normalize_entries(
                    &mut list,
                    MAX_ENTRIES,
                    img_dir.as_deref(),
                    MAX_IMAGE_DIR_BYTES,
                )
            };
            cleanup_image_files(&app, &orphan_imgs);
            let _ = persist(&app);
            let _ = app.emit("clipboard://changed", ());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: &str, text: &str, ts: u64, pinned: bool) -> ClipEntry {
        ClipEntry {
            id: id.into(),
            text: text.into(),
            kind: kind.into(),
            updated_at: ts,
            copy_count: 1,
            sig: String::new(),
            pinned,
        }
    }

    #[test]
    fn normalize_prunes_oldest_non_pinned() {
        let mut list = vec![
            entry("p", "text", "pinned", 100, true),
            entry("a", "text", "a", 500, false),
            entry("b", "text", "b", 400, false),
            entry("c", "text", "c", 300, false),
        ];
        let orphans = normalize_entries(&mut list, 3, None, 0);
        assert!(orphans.is_empty());
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["p", "a", "b"], "置顶保留，最旧的非置顶被淘汰");
    }

    #[test]
    fn normalize_enforces_image_budget_by_size() {
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path();
        std::fs::write(img.join("old.png"), vec![0u8; 100]).unwrap();
        std::fs::write(img.join("new.png"), vec![0u8; 100]).unwrap();
        let mut list = vec![
            entry("new", "image", "new.png", 200, false),
            entry("old", "image", "old.png", 100, false),
        ];
        // 总量 200 > 预算 150 → 删最旧的 old.png
        let orphans = normalize_entries(&mut list, 500, Some(img), 150);
        assert_eq!(orphans, vec!["old.png".to_string()]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "new");
    }

    #[test]
    fn normalize_keeps_pinned_images_over_budget() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p.png"), vec![0u8; 100]).unwrap();
        let mut list = vec![entry("p", "image", "p.png", 1, true)];
        let orphans = normalize_entries(&mut list, 500, Some(dir.path()), 1);
        assert!(orphans.is_empty(), "置顶图片即使超预算也不删");
        assert_eq!(list.len(), 1);
    }
}
