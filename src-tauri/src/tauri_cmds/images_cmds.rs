//! 图片管理器:独立窗口、图库目录增量扫描、缩略图缓存、img:// 协议数据源、
//! 标签与收藏、精确去重(同尺寸 → blake3 → 分组)。
//! 架构参考 lap:索引/元数据进 SQLite,缩略图落盘缓存,图片经自定义协议 + WebView 缓存展示。

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};

use deskpet_os::thumbcache::{self, ThumbKind};
use fast_image_resize::FilterType;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use walkdir::WalkDir;

use crate::paths::data_dir;
use crate::state::AppState;

/// 支持解码的照片扩展名(HEIC/RAW 暂不支持,二期)。
const PHOTO_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];
/// 全盘扫描跳过的系统目录。
const FULL_DISK_SKIPS: &[&str] = &[
    "/System",
    "/Library",
    "/private",
    "/Applications",
    "/Volumes",
    "/dev",
    "/opt",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/var",
    "C:\\Windows",
    "C:\\Program Files",
    "C:\\Program Files (x86)",
    "C:\\ProgramData",
];
/// 缩略图缓存子目录(相对 data_dir)。
const THUMB_DIR: &str = "image_thumbs";
/// 图片内容的强缓存头(v 参数变更才会破缓存)。
const CACHE_IMMUTABLE: &str = "max-age=31536000, immutable";
/// 去重专用任务 key(与 dir_id 空间隔离)。
const DEDUP_TASK_KEY: i64 = -1;
/// 近似相似 phash 补算任务 key。
const PHASH_TASK_KEY: i64 = -2;

/// 协议响应字节类型。
type CowBytes = std::borrow::Cow<'static, [u8]>;

/* ---------------- 窗口 ---------------- */

/// 打开(或聚焦)图片管理器窗口,返回是否为新创建。
/// view: "compress" 直落压缩视图,其余落照片浏览;窗口已开时经事件切换视图。
#[tauri::command]
pub async fn images_open(app: AppHandle, view: Option<String>) -> Result<bool, String> {
    let tab = view.unwrap_or_default();
    let url = if tab.is_empty() {
        "index.html?view=images".to_string()
    } else {
        format!("index.html?view=images&tab={tab}")
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        let created =
            WebviewWindowBuilder::new(&app_for_window, "images", WebviewUrl::App(url.into()))
                .title("资料库")
                .inner_size(1100.0, 760.0)
                .min_inner_size(860.0, 600.0)
                .resizable(true)
                .decorations(false)
                .transparent(true)
                .shadow(true)
                .build()
                .is_ok();
        // 窗口已开:按需切换到目标视图
        if !created
            && let Some(window) = app_for_window.get_webview_window("images")
            && !tab.is_empty()
        {
            use tauri::Emitter;
            let _ = window.emit_to("images", "images://set-view", tab.clone());
        }
        // 隐藏 Dock(accessory)模式下新窗口不会自动前置,显式拉起
        if let Some(window) = app_for_window.get_webview_window("images") {
            #[cfg(target_os = "macos")]
            if let Ok(ns_window) = window.ns_window() {
                unsafe {
                    deskpet_os::window::round_window(ns_window, 12.0);
                }
            }
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        let _ = tx.send(created);
    })
    .map_err(|err| err.to_string())?;
    rx.await.map_err(|err| err.to_string())
}

/* ---------------- 图库目录 ---------------- */

#[tauri::command]
pub fn images_add_dir(app: AppHandle, path: String) -> Result<deskpet_store::ImageDir, String> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err("目录不能为空".into());
    }
    // 根路径（"/"、"C:\"）自动按全盘目录处理：扫描时跳过系统目录
    let full_disk = Path::new(&trimmed).parent().is_none();
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store
        .add_image_dir(&trimmed, full_disk)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn images_list_dirs(app: AppHandle) -> Result<Vec<deskpet_store::ImageDir>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.list_image_dirs().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[tauri::command]
pub fn images_remove_dir(app: AppHandle, id: i64) -> Result<(), String> {
    let thumbs = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.remove_image_dir(id).map_err(|e| e.to_string())?
    };
    remove_thumb_files(&data_dir(&app).map_err(|e| e.to_string())?, &thumbs);
    Ok(())
}

/* ---------------- 扫描 ---------------- */

/// 启动某图库目录的增量扫描(后台线程,进度经 images://scan-progress 事件推送)。
#[tauri::command]
pub async fn images_scan_start(app: AppHandle, dir_id: i64) -> Result<(), String> {
    let (root, full_disk) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let dirs = store.list_image_dirs().map_err(|e| e.to_string())?;
        match dirs.into_iter().find(|d| d.id == dir_id) {
            Some(d) => (d.path, d.full_disk),
            None => return Err("图库目录不存在".into()),
        }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut tasks = state.image_tasks.lock().unwrap();
        if tasks.contains_key(&dir_id) {
            return Err("该目录扫描进行中".into());
        }
        tasks.insert(dir_id, cancel.clone());
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        // 图库扫描含缩略图生成（重 CPU/IO）：降 utility 档
        let _ = deskpet_os::thread_qos::set_utility();
        scan_worker(app2, dir_id, PathBuf::from(&root), full_disk, cancel);
    });
    Ok(())
}

/// 取消进行中的任务(扫描/去重共用)。
#[tauri::command]
pub fn images_task_cancel(app: AppHandle, task_key: i64) -> Result<(), String> {
    if let Some(cancel) = app
        .state::<AppState>()
        .image_tasks
        .lock()
        .unwrap()
        .get(&task_key)
    {
        cancel.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ScanProgress {
    dir_id: i64,
    scanned: u64,
    added: u64,
    updated: u64,
    removed: u64,
    /// 缩略图生成进度(并行阶段)
    thumbs_done: u64,
    thumbs_total: u64,
    done: bool,
}

fn scan_worker(
    app: AppHandle,
    dir_id: i64,
    root: PathBuf,
    full_disk: bool,
    cancel: Arc<AtomicBool>,
) {
    let data_dir = match data_dir(&app) {
        Ok(d) => d,
        Err(_) => return,
    };
    let mut seen: HashSet<String> = HashSet::new();
    let (mut scanned, mut added, mut updated) = (0u64, 0u64, 0u64);
    let mut emit_tick = 0u64;
    // 待生成缩略图的条目(id, path):索引段收集、并行段消费
    let queue = Mutex::new(VecDeque::<(i64, String)>::new());

    let walker = WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let p = e.path();
            // 隐藏目录/文件一律跳过
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                return false;
            }
            // 全盘模式跳过系统目录(POSIX 按首组件忽略大小写;Windows 按前缀组件)
            if full_disk && p.is_dir() {
                #[cfg(target_os = "windows")]
                let skip = FULL_DISK_SKIPS.iter().any(|s| p.starts_with(s));
                #[cfg(not(target_os = "windows"))]
                let skip = {
                    let first = p.components().next().and_then(|c| c.as_os_str().to_str());
                    first.is_some_and(|f| FULL_DISK_SKIPS.iter().any(|s| f.eq_ignore_ascii_case(s)))
                };
                if skip {
                    return false;
                }
            }
            true
        });

    for entry in walker.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        else {
            continue;
        };
        if !PHOTO_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        let (size, mtime) = (meta.len(), mtime_secs(&meta));
        let path_str = path.to_string_lossy().to_string();
        seen.insert(path_str.clone());
        scanned += 1;

        // 增量:size+mtime 未变直接跳过(不解码)
        let stamp = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            store.get_image_item_stamp(&path_str).ok().flatten()
        };
        if let Some((_, old_size, old_mtime)) = stamp
            && old_size == size
            && old_mtime == mtime
        {
            continue;
        }

        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let pm = photo_meta(path, mtime);
        let m = deskpet_store::ImageItemMeta {
            dir_id,
            path: path_str.clone(),
            name,
            ext,
            size,
            mtime,
            width: pm.width,
            height: pm.height,
            taken_at: pm.taken_at,
            camera: pm.camera,
            lens: pm.lens,
            gps_lat: pm.gps_lat,
            gps_lon: pm.gps_lon,
            orientation: pm.orientation,
            doc: false,
        };
        // 一次锁内完成入库并取回条目,减少与 UI 线程的锁争用
        let outcome = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            match store.upsert_image_item(&m) {
                Ok((id, created)) => {
                    let item = store.get_image_item(id).ok().flatten();
                    Some((id, created, item))
                }
                Err(_) => None,
            }
        };
        let Some((item_id, created, item)) = outcome else {
            continue;
        };
        let _ = item;
        if created {
            added += 1;
        } else {
            updated += 1;
        }
        // 缩略图延后到并行阶段生成,索引段只做元数据,保持快
        queue.lock().unwrap().push_back((item_id, path_str.clone()));

        emit_tick += 1;
        if emit_tick.is_multiple_of(20) {
            let _ = app.emit_to(
                "images",
                "images://scan-progress",
                ScanProgress {
                    dir_id,
                    scanned,
                    added,
                    updated,
                    removed: 0,
                    thumbs_done: 0,
                    thumbs_total: queue.lock().unwrap().len() as u64,
                    done: false,
                },
            );
        }
    }

    // 清理已从磁盘消失的条目(只删索引与缩略图缓存,不动用户文件)。
    // 取消时 seen 不完整,跳过清理,否则会把未扫到的既有索引误删!
    let mut removed = 0u64;
    let mut stale_thumbs: Vec<String> = Vec::new();
    if !cancel.load(Ordering::Relaxed) {
        {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            if let Ok((items, _)) = store.query_image_items(&deskpet_store::ImageQuery {
                dir_id: Some(dir_id),
                limit: u32::MAX / 2,
                ..Default::default()
            }) {
                for item in items {
                    if !seen.contains(&item.path) {
                        if !item.thumb.is_empty() {
                            stale_thumbs.push(item.thumb);
                        }
                        let _ = store.delete_image_item(item.id);
                        removed += 1;
                    }
                }
            }
            let _ = store.touch_image_dir_scan(dir_id);
        }
        remove_thumb_files(&data_dir, &stale_thumbs);
    }

    // 并行缩略图阶段:索引已完成可浏览,缩略图后台多线程补齐
    let thumbs_total = queue.lock().unwrap().len() as u64;
    let thumbs_done = Arc::new(AtomicU64::new(0));
    if thumbs_total > 0 {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 6);
        let app_ref = &app;
        let data_ref = &data_dir;
        let queue_ref = &queue;
        let done_ref = &thumbs_done;
        let cancel_ref = &cancel;
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(move || {
                    loop {
                        if cancel_ref.load(Ordering::Relaxed) {
                            return;
                        }
                        let Some((item_id, path)) = queue_ref.lock().unwrap().pop_front() else {
                            return;
                        };
                        let _ = path;
                        let item = {
                            let state = app_ref.state::<AppState>();
                            let store = state.store.lock().unwrap();
                            store.get_image_item(item_id).ok().flatten()
                        };
                        let Some(item) = item else { continue };
                        if let Ok(rel) = ensure_thumbnail(data_ref, &item, ThumbKind::Grid) {
                            let state = app_ref.state::<AppState>();
                            let store = state.store.lock().unwrap();
                            if store.set_image_thumb(item_id, &rel).is_ok() {
                                let _ = app_ref.emit_to(
                                    "images",
                                    "images://thumb-ready",
                                    ThumbReady { id: item_id },
                                );
                            }
                        }
                        let n = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                        if n.is_multiple_of(4) || n == thumbs_total {
                            let _ = app_ref.emit_to(
                                "images",
                                "images://scan-progress",
                                ScanProgress {
                                    dir_id,
                                    scanned,
                                    added,
                                    updated,
                                    removed: 0,
                                    thumbs_done: n,
                                    thumbs_total,
                                    done: false,
                                },
                            );
                        }
                    }
                });
            }
        });
    }

    // 缩略图阶段结束:按预算淘汰最久未访问的缓存,避免无限膨胀
    let _ = thumbcache::enforce_budget(&data_dir.join(THUMB_DIR), thumbcache::DEFAULT_BUDGET_BYTES);
    let _ = app.emit_to(
        "images",
        "images://scan-progress",
        ScanProgress {
            dir_id,
            scanned,
            added,
            updated,
            removed,
            thumbs_done: thumbs_done.load(Ordering::Relaxed),
            thumbs_total,
            done: true,
        },
    );
    let state = app.state::<AppState>();
    state.image_tasks.lock().unwrap().remove(&dir_id);
    // 索引新增/删除后触发语义向量增量对账（未启用语义搜索时空操作）
    crate::tauri_cmds::embed_cmds::auto_reconcile_if_enabled(&app);
}

/// 缩略图生成完成事件(前端据此刷新对应网格图)。
#[derive(Serialize, Clone)]
struct ThumbReady {
    id: i64,
}

/// 照片元数据(扫描入库时填充)。
struct PhotoMeta {
    width: u32,
    height: u32,
    taken_at: u64,
    camera: String,
    lens: String,
    gps_lat: Option<f64>,
    gps_lon: Option<f64>,
    orientation: u16,
}

/// 照片元数据:宽高(仅读文件头)+ EXIF(拍摄时间/相机/镜头/GPS/方向)。
/// 宽容解析:任一步失败回退 mtime / 空值。
fn photo_meta(path: &Path, mtime: u64) -> PhotoMeta {
    let mut meta = PhotoMeta {
        width: 0,
        height: 0,
        taken_at: mtime,
        camera: String::new(),
        lens: String::new(),
        gps_lat: None,
        gps_lon: None,
        orientation: 0,
    };
    if let Ok(file) = fs::File::open(path)
        // into_dimensions 只读文件头取宽高,不解码像素
        && let Ok(reader) = image::ImageReader::new(BufReader::new(file)).with_guessed_format()
        && let Ok(dims) = reader.into_dimensions()
    {
        meta.width = dims.0;
        meta.height = dims.1;
    }
    if let Ok(file) = fs::File::open(path)
        && let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(file))
    {
        meta.taken_at = exif_taken_at(&exif).unwrap_or(mtime);
        meta.camera = exif_camera(&exif);
        meta.lens = exif_lens(&exif);
        meta.orientation = exif_orientation(&exif);
        (meta.gps_lat, meta.gps_lon) = exif_gps(&exif);
    }
    meta
}

/// 在全部 IFD(含 Exif/GPS 子 IFD)中按 tag 查找字段。
fn find_exif_field(exif: &exif::Exif, tag: exif::Tag) -> Option<&exif::Field> {
    exif.fields().find(|f| f.tag == tag)
}

/// 取 ASCII 字段首个值并去掉尾部 NUL/空白。
fn exif_ascii(exif: &exif::Exif, tag: exif::Tag) -> String {
    find_exif_field(exif, tag)
        .and_then(|f| match &f.value {
            exif::Value::Ascii(parts) => parts
                .first()
                .map(|b| String::from_utf8_lossy(b).to_string()),
            _ => None,
        })
        .unwrap_or_default()
        .trim()
        .trim_end_matches('\u{0}')
        .to_string()
}

/// EXIF DateTimeOriginal → Unix 秒(EXIF 无时区,按 UTC 折算,仅用于分组排序)。
fn exif_taken_at(exif: &exif::Exif) -> Option<u64> {
    let field = exif.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    let exif::Value::Ascii(parts) = &field.value else {
        return None;
    };
    let first = parts.first()?;
    let text = String::from_utf8_lossy(first);
    // "YYYY:MM:DD HH:MM:SS"
    let b = text.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |s: &[u8]| -> Option<i64> { std::str::from_utf8(s).ok()?.trim().parse().ok() };
    let (y, mo, d) = (num(&b[0..4])?, num(&b[5..7])?, num(&b[8..10])?);
    let (h, mi, s) = (num(&b[11..13])?, num(&b[14..16])?, num(&b[17..19])?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    Some(civil_to_epoch(y, mo, d, h, mi, s))
}

fn exif_camera(exif: &exif::Exif) -> String {
    let make = exif_ascii(exif, exif::Tag::Make);
    let model = exif_ascii(exif, exif::Tag::Model);
    match (make.is_empty(), model.is_empty()) {
        (true, true) => String::new(),
        (true, false) => model,
        (false, false) => format!("{make} {model}"),
        (false, true) => make,
    }
}

fn exif_lens(exif: &exif::Exif) -> String {
    exif_ascii(exif, exif::Tag::LensModel)
}

fn exif_orientation(exif: &exif::Exif) -> u16 {
    find_exif_field(exif, exif::Tag::Orientation)
        .and_then(|f| match &f.value {
            exif::Value::Short(v) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(0)
}

/// GPS 度分秒 → 十进制度,并按半球参考(S/W 取负)。
fn exif_gps(exif: &exif::Exif) -> (Option<f64>, Option<f64>) {
    let deg = |tag: exif::Tag| -> Option<f64> {
        let f = find_exif_field(exif, tag)?;
        let exif::Value::Rational(v) = &f.value else {
            return None;
        };
        if v.len() < 3 {
            return None;
        }
        let d = v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0;
        d.is_finite().then_some(d)
    };
    let mut lat = deg(exif::Tag::GPSLatitude);
    let mut lon = deg(exif::Tag::GPSLongitude);
    if exif_ascii(exif, exif::Tag::GPSLatitudeRef).starts_with('S') {
        lat = lat.map(|x| -x);
    }
    if exif_ascii(exif, exif::Tag::GPSLongitudeRef).starts_with('W') {
        lon = lon.map(|x| -x);
    }
    (lat, lon)
}

/// 天文算法:民用日期时间 → Unix 秒(Howard Hinnant days_from_civil)。
fn civil_to_epoch(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> u64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + h * 3600 + mi * 60 + s).max(0) as u64
}

fn mtime_secs(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/* ---------------- 缩略图 ---------------- */

/// 生成(或复用)条目缩略图,落盘 `data_dir/image_thumbs/{rel_path(kind,id)}`。
/// Grid 优先用 EXIF 内嵌预览(避免全量解码),Preview 长边更大供查看器使用。
/// 返回相对缓存根目录的路径(Grid 会写入 DB 的 thumb 字段);失败返回 Err(前端显示占位图标)。
fn ensure_thumbnail(
    data_dir: &Path,
    item: &deskpet_store::ImageItem,
    kind: ThumbKind,
) -> Result<String, String> {
    let root = data_dir.join(THUMB_DIR);
    let rel = thumbcache::rel_path(kind, item.id);
    if fs::metadata(root.join(&rel)).is_ok() {
        // 命中缓存:源文件未变才复用(Preview 不在 DB 追踪,必须比对源 mtime 防陈旧)
        if cache_is_fresh(&root, &rel, Path::new(&item.path)) {
            // 刷新 mtime 作为 LRU 访问标记
            thumbcache::touch(&root, &rel);
            return Ok(rel);
        }
    }
    // in-flight 去重:并行扫描线程与 img:// 协议按需生成可能同时命中同一张同一级别
    static INFLIGHT: OnceLock<Mutex<HashSet<(i64, u8)>>> = OnceLock::new();
    let inflight = INFLIGHT.get_or_init(|| Mutex::new(HashSet::new()));
    let key = (item.id, kind.key());
    if !inflight.lock().unwrap().insert(key) {
        return Err("缩略图正在其他线程生成".into());
    }
    let result = build_thumbnail(&root, item, kind, &rel);
    inflight.lock().unwrap().remove(&key);
    result
}

fn build_thumbnail(
    root: &Path,
    item: &deskpet_store::ImageItem,
    kind: ThumbKind,
    rel: &str,
) -> Result<String, String> {
    // Grid:优先 EXIF 内嵌缩略图(通常只有几十 KB,解码远快于原图);
    // Preview:内嵌图太小,直接解码原图按需缩放。
    let embedded = if kind == ThumbKind::Grid {
        load_embedded_thumbnail(Path::new(&item.path))
    } else {
        None
    };
    let img = match embedded {
        Some(bytes) => deskpet_os::imaging::decode_rgba(&bytes).map_err(|e| e.to_string())?,
        None => {
            let bytes = fs::read(&item.path).map_err(|e| format!("读取原图失败: {e}"))?;
            deskpet_os::imaging::decode_rgba(&bytes).map_err(|e| e.to_string())?
        }
    };
    let (w, h) = img.dimensions();
    let m = w.max(h);
    let edge = kind.edge();
    let resized = if m > edge {
        let scale = edge as f64 / m as f64;
        let nw = ((w as f64 * scale).round() as u32).max(1);
        let nh = ((h as f64 * scale).round() as u32).max(1);
        deskpet_os::imaging::resize_rgba(&img, nw, nh, FilterType::Bilinear)
    } else {
        img
    };
    let encoded = deskpet_os::imaging::encode_fmt(
        &resized,
        deskpet_os::imaging::EncFmt::Webp,
        kind.quality(),
    )
    .map_err(|e| e.to_string())?;
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&full, encoded).map_err(|e| e.to_string())?;
    maybe_enforce_budget(root);
    Ok(rel.to_string())
}

/// 缓存文件是否不旧于源文件(无法判断时保守沿用,避免反复重建)。
fn cache_is_fresh(root: &Path, rel: &str, src: &Path) -> bool {
    let cache_m = fs::metadata(root.join(rel)).and_then(|m| m.modified()).ok();
    let src_m = fs::metadata(src).and_then(|m| m.modified()).ok();
    match (cache_m, src_m) {
        (Some(c), Some(s)) => c >= s,
        _ => true,
    }
}

/// 读取 JPEG 文件头部若干字节并提取 EXIF 内嵌缩略图;非 JPEG 或无内嵌图返回 None。
fn load_embedded_thumbnail(path: &Path) -> Option<Vec<u8>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    if ext != "jpg" && ext != "jpeg" {
        return None;
    }
    // 内嵌缩略图位于 APP1/EXIF 段,通常在前 512KB 内;只读头部避免整文件 I/O
    let mut file = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 512 * 1024];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);
    deskpet_os::imaging::embedded_jpeg_thumbnail(&buf)
}

/// 每累计 128 次生成检查一次缓存预算(全量扫描目录较贵,做节流)。
fn maybe_enforce_budget(root: &Path) {
    static TICK: AtomicU64 = AtomicU64::new(0);
    let n = TICK.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_multiple_of(128) {
        let _ = thumbcache::enforce_budget(root, thumbcache::DEFAULT_BUDGET_BYTES);
    }
}

/// 删除缓存文件;对 Grid 路径同时清掉同 id 的 Preview 缓存。
fn remove_thumb_files(data_dir: &Path, thumbs: &[String]) {
    let root = data_dir.join(THUMB_DIR);
    for t in thumbs {
        if t.is_empty() {
            continue;
        }
        let _ = fs::remove_file(root.join(t));
        if !t.starts_with("preview/")
            && let Some(stem) = Path::new(t).file_stem().and_then(|s| s.to_str())
            && let Ok(id) = stem.parse::<i64>()
        {
            let _ = fs::remove_file(root.join(thumbcache::rel_path(ThumbKind::Preview, id)));
        }
    }
}

/// 用系统默认程序打开文件。
#[tauri::command]
pub fn images_open_path(path: String) -> Result<(), String> {
    deskpet_os::files::open_path(Path::new(&path));
    Ok(())
}

/* ---------------- 查询 / 详情 / 收藏 / 删除 ---------------- */

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageQueryDto {
    pub dir_id: Option<i64>,
    pub fav_only: bool,
    pub doc_only: bool,
    pub tag_id: Option<i64>,
    pub search: String,
    /// 隐藏小图:长边小于该值即过滤;0 = 不过滤
    pub min_edge: u32,
    pub limit: u32,
    pub offset: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagePage {
    pub items: Vec<deskpet_store::ImageItem>,
    pub has_more: bool,
    pub total: u64,
}

#[tauri::command]
pub async fn images_query(app: AppHandle, query: ImageQueryDto) -> Result<ImagePage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let q = deskpet_store::ImageQuery {
            dir_id: query.dir_id,
            fav_only: query.fav_only,
            doc_only: query.doc_only,
            photo_only: !query.doc_only,
            tag_id: query.tag_id,
            search: query.search,
            min_edge: query.min_edge,
            limit: query.limit,
            offset: query.offset,
        };
        let (items, has_more) = store.query_image_items(&q).map_err(|e| e.to_string())?;
        let total = store.count_image_items(&q).map_err(|e| e.to_string())?;
        Ok(ImagePage {
            items,
            has_more,
            total,
        })
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageDetail {
    pub item: deskpet_store::ImageItem,
    pub tags: Vec<deskpet_store::ImageTag>,
}

#[tauri::command]
pub async fn images_detail(app: AppHandle, id: i64) -> Result<Option<ImageDetail>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let Some(item) = store.get_image_item(id).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let tags = store.get_item_tags(id).map_err(|e| e.to_string())?;
        Ok(Some(ImageDetail { item, tags }))
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[tauri::command]
pub async fn images_set_fav(app: AppHandle, id: i64, fav: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.set_image_fav(id, fav).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

/// 删除单个条目:原图移入废纸篓 + 清索引与缩略图。
#[tauri::command]
pub async fn images_delete_item(app: AppHandle, id: i64) -> Result<(), String> {
    let (path, thumb) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let item = store
            .get_image_item(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "条目不存在".to_string())?;
        (item.path, item.thumb)
    };
    trash_delete(Path::new(&path))?;
    let thumbs = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.delete_image_item(id).map_err(|e| e.to_string())?;
        vec![thumb]
    };
    remove_thumb_files(&data_dir(&app).map_err(|e| e.to_string())?, &thumbs);
    Ok(())
}

/* ---------------- 标签 ---------------- */

#[tauri::command]
pub async fn images_list_tags(app: AppHandle) -> Result<Vec<deskpet_store::ImageTag>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.list_image_tags().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[tauri::command]
pub async fn images_add_tag(
    app: AppHandle,
    name: String,
    color: String,
    parent_id: Option<i64>,
) -> Result<deskpet_store::ImageTag, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("标签名不能为空".into());
        }
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .add_image_tag(&name, &color, parent_id.unwrap_or(0))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemTagPair {
    pub item_id: i64,
    pub tag_id: i64,
}

/// 全部条目-标签关系对(缩略图色点渲染用)。
#[tauri::command]
pub async fn images_item_tag_pairs(app: AppHandle) -> Result<Vec<ItemTagPair>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let pairs = store.list_item_tag_pairs().map_err(|e| e.to_string())?;
        Ok(pairs
            .into_iter()
            .map(|(item_id, tag_id)| ItemTagPair { item_id, tag_id })
            .collect())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[tauri::command]
pub async fn images_rename_tag(
    app: AppHandle,
    id: i64,
    name: String,
    color: String,
    parent_id: Option<i64>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .rename_image_tag(id, name.trim(), &color, parent_id.unwrap_or(0))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

/* ---------------- 保存视图(Smart Album) ---------------- */

#[tauri::command]
pub async fn images_list_saved_views(
    app: AppHandle,
) -> Result<Vec<deskpet_store::ImageSavedView>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.list_image_saved_views().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

#[tauri::command]
pub async fn images_add_saved_view(
    app: AppHandle,
    name: String,
    query: String,
) -> Result<deskpet_store::ImageSavedView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("视图名不能为空".into());
        }
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .add_image_saved_view(&name, &query)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

#[tauri::command]
pub async fn images_delete_saved_view(app: AppHandle, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.delete_image_saved_view(id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

#[tauri::command]
pub async fn images_delete_tag(app: AppHandle, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.delete_image_tag(id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

#[tauri::command]
pub async fn images_set_item_tag(
    app: AppHandle,
    item_id: i64,
    tag_id: i64,
    on: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .set_item_tag(item_id, tag_id, on)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("操作失败: {e}"))?
}

/* ---------------- 精确去重 ---------------- */

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DedupProgress {
    total: u64,
    done: u64,
    done_flag: bool,
}

/// 启动去重哈希:仅对同尺寸且未算过哈希的文件做 blake3,后台线程执行。
#[tauri::command]
pub async fn images_dedup_start(app: AppHandle) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut tasks = state.image_tasks.lock().unwrap();
        if tasks.contains_key(&DEDUP_TASK_KEY) {
            return Err("去重扫描进行中".into());
        }
        tasks.insert(DEDUP_TASK_KEY, cancel.clone());
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        let candidates = {
            let state = app2.state::<AppState>();
            let store = state.store.lock().unwrap();
            store.image_hash_candidates().unwrap_or_default()
        };
        let total = candidates.len() as u64;
        let mut done = 0u64;
        for (id, path) in candidates {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(hash) = file_blake3(Path::new(&path)) {
                let state = app2.state::<AppState>();
                let store = state.store.lock().unwrap();
                let _ = store.set_image_hash(id, &hash);
            }
            if let Ok(phash) = file_phash(Path::new(&path)) {
                let state = app2.state::<AppState>();
                let store = state.store.lock().unwrap();
                let _ = store.set_image_phash(id, &phash);
            }
            done += 1;
            if done.is_multiple_of(10) {
                let _ = app2.emit_to(
                    "images",
                    "images://dedup-progress",
                    DedupProgress {
                        total,
                        done,
                        done_flag: false,
                    },
                );
            }
        }
        let _ = app2.emit_to(
            "images",
            "images://dedup-progress",
            DedupProgress {
                total,
                done,
                done_flag: true,
            },
        );
        let state = app2.state::<AppState>();
        state.image_tasks.lock().unwrap().remove(&DEDUP_TASK_KEY);
    });
    Ok(())
}

#[tauri::command]
pub async fn images_dup_groups(
    app: AppHandle,
) -> Result<Vec<deskpet_store::ImageDupGroup>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.image_dup_groups().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

/// 启动近似相似 phash 补算：为尚未算过 phash 的存量条目后台计算(借鉴 lap perceptual)。
#[tauri::command]
pub async fn images_phash_start(app: AppHandle) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut tasks = state.image_tasks.lock().unwrap();
        if tasks.contains_key(&PHASH_TASK_KEY) {
            return Err("phash 扫描进行中".into());
        }
        tasks.insert(PHASH_TASK_KEY, cancel.clone());
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        let candidates = {
            let state = app2.state::<AppState>();
            let store = state.store.lock().unwrap();
            store.image_phash_candidates().unwrap_or_default()
        };
        let total = candidates.len() as u64;
        let mut done = 0u64;
        for (id, path) in candidates {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(phash) = file_phash(Path::new(&path)) {
                let state = app2.state::<AppState>();
                let store = state.store.lock().unwrap();
                let _ = store.set_image_phash(id, &phash);
            }
            done += 1;
            if done.is_multiple_of(10) {
                let _ = app2.emit_to(
                    "images",
                    "images://phash-progress",
                    DedupProgress {
                        total,
                        done,
                        done_flag: false,
                    },
                );
            }
        }
        let _ = app2.emit_to(
            "images",
            "images://phash-progress",
            DedupProgress {
                total,
                done,
                done_flag: true,
            },
        );
        let state = app2.state::<AppState>();
        state.image_tasks.lock().unwrap().remove(&PHASH_TASK_KEY);
    });
    Ok(())
}

/// 近似相似分组(phash 汉明距离阈值，默认 8 bits)。前端可传 threshold。
#[tauri::command]
pub async fn images_similar_groups(
    app: AppHandle,
    threshold: Option<u32>,
) -> Result<Vec<deskpet_store::ImageDupGroup>, String> {
    let threshold = threshold.unwrap_or(8);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .image_similar_groups(threshold)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("查询失败: {e}"))?
}

/// 批量移废纸篓(重复清理/多选删除),一次性提交全部路径——
/// trash crate 默认走 Finder 删除、每次调用都播一次系统音效,
/// 逐个循环会产生连续提示音;delete_all 合并为一次 Finder 删除,只播一次。
/// 成功后清对应索引与缩略图。
#[tauri::command]
pub async fn images_delete_paths(
    app: AppHandle,
    paths: Vec<String>,
    ids: Vec<i64>,
) -> Result<(), String> {
    let data = data_dir(&app).map_err(|e| e.to_string())?;
    let mut stale_thumbs = Vec::new();
    trash_delete_all(&paths)?;
    {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        for id in ids {
            if let Ok(Some(thumb)) = store.delete_image_item(id) {
                stale_thumbs.push(thumb);
            }
        }
    }
    remove_thumb_files(&data, &stale_thumbs);
    Ok(())
}

/* ---------------- img:// 协议 ---------------- */

fn mime_by_ext(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// img:// 协议处理:thumb/{id} 或 full/{id}。路径一律按 id 从 DB 反查,杜绝目录遍历。
/// 注意:调用方须在阻塞线程执行(解码原图是重活,严禁占用主线程)。
/// img:// 协议处理:thumb/{id}、preview/{id} 或 full/{id};路径按 id 从 DB 反查,杜绝目录遍历。
/// 支持 HEAD 与 Range(206) 请求:大图/视频由 WebView 分段拉取,避免整文件读入内存。
/// 注意:调用方须在阻塞线程执行(解码原图是重活,严禁占用主线程)。
pub fn handle_img_protocol(
    app: &AppHandle,
    req: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<CowBytes> {
    use tauri::http::Method;
    use tauri::http::header::RANGE;

    let uri = req.uri().to_string();
    let is_head = req.method() == Method::HEAD;
    let range = req
        .headers()
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let not_found = || {
        tauri::http::Response::builder()
            .status(404)
            .body(CowBytes::Borrowed(b"not found" as &[u8]))
            .unwrap()
    };

    // 兼容 img://localhost/{kind}/{id} 与 Windows 的 http://img.localhost/{kind}/{id} 两种形态
    let Some((kind, rest)) = ["/thumb/", "/preview/", "/full/"].iter().find_map(|seg| {
        uri.find(seg)
            .map(|pos| (seg.trim_matches('/'), &uri[pos + seg.len()..]))
    }) else {
        return not_found();
    };
    let id_str = rest.split(['?', '&', '/']).next().unwrap_or("");
    let Ok(id) = id_str.parse::<i64>() else {
        return not_found();
    };
    let Ok(data_dir) = data_dir(app) else {
        return not_found();
    };
    let item = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        match store.get_image_item(id) {
            Ok(Some(item)) => item,
            _ => return not_found(),
        }
    };

    if kind == "full" {
        return serve_full(Path::new(&item.path), &item.ext, range.as_deref(), is_head)
            .unwrap_or_else(not_found);
    }
    let Some(thumb_kind) = ThumbKind::parse(kind) else {
        return not_found();
    };
    // 扫描进行中不按需生成 Grid:流水线会产出并推 thumb-ready 刷新,
    // 避免首次渲染几十个并发解码任务挤占 CPU。Preview 只由查看器按需触发。
    if thumb_kind == ThumbKind::Grid && item.thumb.is_empty() {
        let tasks_active = {
            let state = app.state::<AppState>();
            !state.image_tasks.lock().unwrap().is_empty()
        };
        if tasks_active {
            return not_found();
        }
    }
    let rel = match ensure_thumbnail(&data_dir, &item, thumb_kind) {
        Ok(rel) => rel,
        Err(_) => return not_found(),
    };
    if thumb_kind == ThumbKind::Grid {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let _ = store.set_image_thumb(id, &rel);
    }
    let Ok(bytes) = fs::read(data_dir.join(THUMB_DIR).join(&rel)) else {
        return not_found();
    };
    serve_bytes(bytes, "image/webp", range.as_deref(), is_head)
}

/// 原图服务:HEAD 只回头;Range 只读请求区间;否则整文件。
fn serve_full(
    path: &Path,
    ext: &str,
    range: Option<&str>,
    is_head: bool,
) -> Option<tauri::http::Response<CowBytes>> {
    use tauri::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};

    let total = fs::metadata(path).ok()?.len();
    let mime = mime_by_ext(ext);
    if is_head {
        return tauri::http::Response::builder()
            .status(200)
            .header(CONTENT_TYPE, mime)
            .header(ACCEPT_RANGES, "bytes")
            .header(CONTENT_LENGTH, total.to_string())
            .header(CACHE_CONTROL, CACHE_IMMUTABLE)
            .body(CowBytes::Borrowed(b"" as &[u8]))
            .ok();
    }
    if let Some(header) = range {
        let Some((start, end)) = parse_range(header, total) else {
            return Some(range_unsatisfiable(total));
        };
        let mut file = fs::File::open(path).ok()?;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = vec![0u8; (end - start + 1) as usize];
        file.read_exact(&mut buf).ok()?;
        return Some(partial_response(buf, mime, start, end, total));
    }
    tauri::http::Response::builder()
        .status(200)
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, CACHE_IMMUTABLE)
        .body(CowBytes::Owned(fs::read(path).ok()?))
        .ok()
}

/// 内存字节响应(缩略图/预览):支持 HEAD 与单区间 Range。
fn serve_bytes(
    bytes: Vec<u8>,
    mime: &'static str,
    range: Option<&str>,
    is_head: bool,
) -> tauri::http::Response<CowBytes> {
    use tauri::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};

    let total = bytes.len() as u64;
    if let Some(header) = range {
        let Some((start, end)) = parse_range(header, total) else {
            return range_unsatisfiable(total);
        };
        let slice = bytes[start as usize..=end as usize].to_vec();
        let len = slice.len();
        let body = if is_head {
            CowBytes::Owned(Vec::new())
        } else {
            CowBytes::Owned(slice)
        };
        return tauri::http::Response::builder()
            .status(206)
            .header(CONTENT_TYPE, mime)
            .header(ACCEPT_RANGES, "bytes")
            .header(CONTENT_LENGTH, len.to_string())
            .header(
                tauri::http::header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total}"),
            )
            .header(CACHE_CONTROL, CACHE_IMMUTABLE)
            .body(body)
            .unwrap();
    }
    let body = if is_head {
        CowBytes::Owned(Vec::new())
    } else {
        CowBytes::Owned(bytes)
    };
    tauri::http::Response::builder()
        .status(200)
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, total.to_string())
        .header(CACHE_CONTROL, CACHE_IMMUTABLE)
        .body(body)
        .unwrap()
}

/// 206 分段响应。
fn partial_response(
    bytes: Vec<u8>,
    mime: &'static str,
    start: u64,
    end: u64,
    total: u64,
) -> tauri::http::Response<CowBytes> {
    use tauri::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};

    let len = bytes.len();
    tauri::http::Response::builder()
        .status(206)
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, len.to_string())
        .header(
            tauri::http::header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        )
        .header(CACHE_CONTROL, CACHE_IMMUTABLE)
        .body(CowBytes::Owned(bytes))
        .unwrap()
}

/// 416 区间无法满足。
fn range_unsatisfiable(total: u64) -> tauri::http::Response<CowBytes> {
    use tauri::http::header::CONTENT_RANGE;

    tauri::http::Response::builder()
        .status(416)
        .header(CONTENT_RANGE, format!("bytes */{total}"))
        .body(CowBytes::Borrowed(b"range not satisfiable" as &[u8]))
        .unwrap()
}

/// 解析单区间 `Range: bytes=start-end`,返回闭区间 [start, end]。
fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let spec = spec.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.trim().is_empty() {
        let n: u64 = b.trim().parse().ok()?;
        if n == 0 {
            return None;
        }
        (total.saturating_sub(n), total - 1)
    } else {
        let start: u64 = a.trim().parse().ok()?;
        let end = if b.trim().is_empty() {
            total - 1
        } else {
            b.trim().parse::<u64>().ok()?
        };
        (start, end)
    };
    if start > end || start >= total {
        return None;
    }
    Some((start, end.min(total - 1)))
}

/* ---------------- 工具 ---------------- */

fn trash_delete(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    trash::delete(path).map_err(|e| format!("移入废纸篓失败: {e}"))
}

/// 批量移入废纸篓:一次性提交全部路径。trash crate 在 macOS 默认走 Finder 删除,
/// 每次调用都会播放一次系统废纸篓音效;delete_all 把所有路径合并为一次 Finder
/// 删除,音效只播一次。
/// 跳过已不存在的路径:delete_all 会先 canonicalize,任一路径缺失都让整批失败;
/// 已被外部移动/删除的文件无需入篓,直接清索引即可。
fn trash_delete_all(paths: &[String]) -> Result<(), String> {
    let refs: Vec<&Path> = paths
        .iter()
        .map(|p| Path::new(p.as_str()))
        .filter(|p| p.exists())
        .collect();
    if refs.is_empty() {
        return Ok(());
    }
    trash::delete_all(refs).map_err(|e| format!("移入废纸篓失败: {e}"))
}

/// 文件 blake3(流式 64KB 分块)。
fn file_blake3(path: &Path) -> Result<String, String> {
    let mut hasher = blake3::Hasher::new();
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// 感知哈希 phash：resize 32x32 → 灰度 → DCT → 取左上 8x8 低频 → 均值阈值 → 64bit。
/// 用于「几乎一样但文件不同」的近似相似去重（借鉴 lap 的 perceptual dedup 思路）。
fn file_phash(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let img = deskpet_os::imaging::decode_rgba(&bytes).map_err(|e| e.to_string())?;
    let (w, h) = img.dimensions();
    if w < 8 || h < 8 {
        return Ok(String::new());
    }
    // 缩放到 32x32（梯形/双线性均可，感知哈希对缩放不敏感）
    let small =
        deskpet_os::imaging::resize_rgba(&img, 32, 32, fast_image_resize::FilterType::Bilinear);
    // 转灰度：ITU-R BT.601 luma
    let mut gray = [0u8; 32 * 32];
    for (i, px) in small.pixels().enumerate() {
        let (r, g, b) = (px[0] as u32, px[1] as u32, px[2] as u32);
        gray[i] = ((r * 66 + g * 129 + b * 26) / 256).min(255) as u8;
    }
    // 32x32 DCT-II（手动实现，避免引入新依赖）
    let mut dct = [[0f64; 32]; 32];
    for (u, row) in dct.iter_mut().enumerate() {
        for (v, cell) in row.iter_mut().enumerate() {
            let mut sum = 0f64;
            for x in 0..32 {
                for y in 0..32 {
                    sum += gray[x * 32 + y] as f64
                        * ((std::f64::consts::PI * (2 * x + 1) as f64 * u as f64) / 64.0).cos()
                        * ((std::f64::consts::PI * (2 * y + 1) as f64 * v as f64) / 64.0).cos();
                }
            }
            *cell = sum / 16.0; // 1/4 * 1/4
        }
    }
    // 取左上 8x8 低频（跳过 DC），64 个系数 → 64bit 哈希
    let mut bits = [false; 64];
    let mut idx = 0usize;
    let mut values = [0f64; 64];
    for row in dct.iter().take(8).skip(1) {
        for &val in row.iter().take(8) {
            values[idx] = val;
            idx += 1;
        }
    }
    let mean = values.iter().sum::<f64>() / 64.0;
    for (i, &val) in values.iter().enumerate() {
        bits[i] = val > mean;
    }
    let mut hash = 0u64;
    for (i, b) in bits.iter().enumerate() {
        if *b {
            hash |= 1 << i;
        }
    }
    Ok(format!("{hash:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_range_cases() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        // 尾部越界钳制到 total-1
        assert_eq!(parse_range("bytes=0-1999", 1000), Some((0, 999)));
        // 起点越界 / start>end / 非法单位 / 空尾 / total=0 均不可满足
        assert_eq!(parse_range("bytes=1000-1099", 1000), None);
        assert_eq!(parse_range("bytes=200-100", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=-0", 1000), None);
        assert_eq!(parse_range("bytes=0-9", 0), None);
        // 多区间只取第一段
        assert_eq!(parse_range("bytes=0-9,20-29", 100), Some((0, 9)));
    }

    #[test]
    fn cache_freshness_compares_source_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.jpg");
        let rel = "00/1.webp";
        let cache = dir.path().join(rel);
        std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
        std::fs::write(&src, b"x").unwrap();
        std::fs::write(&cache, b"y").unwrap();

        // 缓存比源旧 → 陈旧
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::open(&cache)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(!cache_is_fresh(dir.path(), rel, &src));

        // 缓存比源新 → 新鲜
        std::fs::File::open(&cache)
            .unwrap()
            .set_modified(std::time::SystemTime::now())
            .unwrap();
        assert!(cache_is_fresh(dir.path(), rel, &src));
    }

    fn sample_item(id: i64, path: &Path) -> deskpet_store::ImageItem {
        deskpet_store::ImageItem {
            id,
            dir_id: 1,
            path: path.to_string_lossy().to_string(),
            name: "photo.jpg".into(),
            ext: "jpg".into(),
            size: 1,
            mtime: 1,
            width: 64,
            height: 48,
            taken_at: 1,
            camera: String::new(),
            lens: String::new(),
            gps_lat: None,
            gps_lon: None,
            orientation: 1,
            is_fav: false,
            doc: false,
            thumb: String::new(),
            hash: String::new(),
            phash: String::new(),
        }
    }

    /// 真实 JPEG → Grid/Preview 两级缓存落盘,且输出为 WebP。
    #[test]
    fn build_thumbnail_writes_webp_for_both_tiers() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("photo.jpg");
        let img = image::RgbImage::from_fn(64, 48, |x, y| {
            image::Rgb([(x * 4) as u8, (y * 5) as u8, 120])
        });
        img.save(&src).unwrap();

        let item = sample_item(7, &src);
        let root = dir.path().join("image_thumbs");
        for kind in [ThumbKind::Grid, ThumbKind::Preview] {
            let rel = deskpet_os::thumbcache::rel_path(kind, item.id);
            let got = build_thumbnail(&root, &item, kind, &rel).unwrap();
            assert_eq!(got, rel);
            let bytes = std::fs::read(root.join(&got)).unwrap();
            assert_eq!(&bytes[..4], b"RIFF", "应为 WebP 容器");
            assert_eq!(&bytes[8..12], b"WEBP");
        }
    }
}
