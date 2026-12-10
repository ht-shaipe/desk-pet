//! 语义搜索命令：嵌入配置、状态查询、本地模型下载、标题向量化对账与余弦检索。
//!
//! 后台任务（下载 / 向量化）以 std::thread 运行，取消标志与进行中状态存于
//! AppState；进度经全局事件广播（`embed://download-progress` 等），设置页与
//! 快捷搜索窗均可监听。文档/图片目录扫描完成时自动触发增量对账（未启用时
//! 为空操作）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use deskpet_store::settings::EmbedConfig;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::paths::data_dir;
use crate::state::AppState;

/* ---------------- 内部工具 ---------------- */

/// 当前嵌入配置（settings.embed，未配置时为全默认值）。
fn current_config(app: &AppHandle) -> Result<EmbedConfig, String> {
    let dir = data_dir(app)?;
    Ok(deskpet_store::settings::load(&dir)
        .embed
        .unwrap_or_default())
}

/// 本地模型产物目录（app data/models/bge-small-zh-v1.5）。
fn local_model_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?
        .join("models")
        .join(deskpet_embed::LOCAL_MODEL_DIR_NAME))
}

/// API 来源必填项校验（base_url 与模型名）。
fn validate_api_fields(config: &EmbedConfig) -> Result<(), String> {
    if config.api_base_url.trim().is_empty() {
        return Err("API 地址不能为空".into());
    }
    if config.api_model.trim().is_empty() {
        return Err("API 模型名不能为空".into());
    }
    Ok(())
}

/// 由配置构建嵌入来源（检索与对账共用）。
fn build_source(
    app: &AppHandle,
    config: &EmbedConfig,
) -> Result<deskpet_embed::EmbedSource, String> {
    match config.source.as_str() {
        "api" => {
            validate_api_fields(config)?;
            Ok(deskpet_embed::EmbedSource::Api {
                base_url: config.api_base_url.trim().trim_end_matches('/').to_string(),
                api_key: config.api_key.trim().to_string(),
                model: config.api_model.trim().to_string(),
            })
        }
        "local" => {
            let dir = local_model_dir(app)?;
            if !deskpet_embed::model_files_ready(&dir) {
                return Err("本地模型未下载，请先在设置中下载".into());
            }
            let state = app.state::<AppState>();
            state
                .embed
                .local_model(&dir)
                .map(deskpet_embed::EmbedSource::Local)
                .map_err(|e| e.to_string())
        }
        _ => Err("语义搜索未启用".into()),
    }
}

/* ---------------- 进度事件 DTO ---------------- */

/// 下载进度（`embed://download-progress`）。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DownloadProgressDto {
    downloaded: u64,
    total: u64,
    file: String,
    /// 结束帧（成功 / 失败 / 取消后发送一次，error 为 None 即成功）
    finished: bool,
    error: Option<String>,
}

/// 下载启动结果（`embed_local_download_start`）：started=false 表示已有下载在进行中。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DownloadStartDto {
    pub started: bool,
}

/// 向量化进度（`embed://backfill-progress`）。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct BackfillProgressDto {
    done: usize,
    total: usize,
    finished: bool,
    error: Option<String>,
}

/// 语义搜索状态（设置页展示）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedStatusDto {
    pub source: String,
    pub model_label: String,
    /// 内存缓存向量条数
    pub cached: usize,
    pub dims: u32,
    /// 本地模型文件是否已下载齐全
    pub local_model_ready: bool,
    /// 本地模型文件目录（app data/models/bge-small-zh-v1.5，路径不可得为 None）
    pub local_model_dir: Option<String>,
    pub backfill_running: bool,
    pub download_running: bool,
}

/* ---------------- 后台向量化（对账） ---------------- */

/// 尝试占用向量化任务槽；已在进行中返回 None。
fn try_begin_backfill(app: &AppHandle) -> Option<Arc<AtomicBool>> {
    let state = app.state::<AppState>();
    let mut guard = state.embed_backfill.lock().ok()?;
    if let Some(prev) = guard.as_ref()
        && !prev.load(Ordering::Relaxed)
    {
        return None;
    }
    let flag = Arc::new(AtomicBool::new(false));
    *guard = Some(flag.clone());
    Some(flag)
}

/// 执行一轮对账并广播进度；结束后清任务槽，期间有新触发则补跑一轮。
fn run_backfill(app: &AppHandle, config: &EmbedConfig) {
    let result: std::result::Result<deskpet_embed::ReconcileStats, String> = (|| {
        let source = build_source(app, config)?;
        let state = app.state::<AppState>();
        let cancel = state
            .embed_backfill
            .lock()
            .ok()
            .and_then(|g| g.as_ref().cloned())
            .unwrap_or_default();
        state
            .embed
            .reconcile(
                &state.store,
                config,
                &source,
                &|done, total| {
                    let _ = app.emit(
                        "embed://backfill-progress",
                        BackfillProgressDto {
                            done,
                            total,
                            finished: false,
                            error: None,
                        },
                    );
                },
                &cancel,
            )
            .map_err(|e| e.to_string())
    })();
    {
        let state = app.state::<AppState>();
        if let Ok(mut guard) = state.embed_backfill.lock() {
            *guard = None;
        }
    }
    let error = result.as_ref().err().cloned();
    let _ = app.emit(
        "embed://backfill-progress",
        BackfillProgressDto {
            done: 0,
            total: 0,
            finished: true,
            error,
        },
    );
    // 对账期间又有新触发（另一目录扫描完成）→ 正常结束后补跑一轮
    if result.is_ok() {
        let state = app.state::<AppState>();
        if state.embed_backfill_retry.swap(false, Ordering::Relaxed) {
            // state 的借用在上行 swap 处已结束（NLL），无需显式 drop 即可再次借用 app
            auto_reconcile_if_enabled(app);
        }
    }
}

/// 索引变化（扫描完成 / 配置切换 / 下载完成）后的自动增量向量化；
/// 未启用语义搜索时空操作；已在向量化中则记补跑标记。
pub fn auto_reconcile_if_enabled(app: &AppHandle) {
    let Ok(config) = current_config(app) else {
        return;
    };
    if deskpet_embed::model_label(&config).is_empty() {
        return;
    }
    if try_begin_backfill(app).is_none() {
        let state = app.state::<AppState>();
        state.embed_backfill_retry.store(true, Ordering::Relaxed);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // 后台向量化是重活：降 utility 档，不与交互线程抢资源
        let _ = deskpet_os::thread_qos::set_utility();
        run_backfill(&app, &config)
    });
}

/* ---------------- 命令 ---------------- */

/// 读取当前嵌入配置。
#[tauri::command]
pub fn embed_get_config(app: AppHandle) -> EmbedConfig {
    current_config(&app).unwrap_or_default()
}

/// 保存嵌入配置：校验 → 持久化 → 切换缓存标签并预热 → 自动增量向量化。
#[tauri::command]
pub fn embed_set_config(app: AppHandle, config: EmbedConfig) -> Result<(), String> {
    match config.source.as_str() {
        "off" => {}
        "api" => validate_api_fields(&config)?,
        "local" => {}
        other => return Err(format!("未知嵌入来源：{other}")),
    }
    let dir = data_dir(&app)?;
    let mut settings = deskpet_store::settings::load(&dir);
    settings.embed = Some(config.clone());
    deskpet_store::settings::save(&dir, &settings).map_err(|e| e.to_string())?;
    let _ = app.emit("embed://config-changed", ());
    // 切换模型标签（变化即清缓存）并从库重建
    {
        let state = app.state::<AppState>();
        state
            .embed
            .set_model_label(&deskpet_embed::model_label(&config));
        let _ = state.embed.reload(&state.store);
    }
    auto_reconcile_if_enabled(&app);
    Ok(())
}

/// 语义搜索状态。
#[tauri::command]
pub fn embed_status(app: AppHandle) -> EmbedStatusDto {
    let config = current_config(&app).unwrap_or_default();
    let state = app.state::<AppState>();
    let (cached, dims) = state.embed.cache_stats();
    let local_model_ready = local_model_dir(&app)
        .map(|d| deskpet_embed::model_files_ready(&d))
        .unwrap_or(false);
    let running = |slot: &Mutex<Option<Arc<AtomicBool>>>| {
        slot.lock()
            .map(|g| g.as_ref().is_some_and(|f| !f.load(Ordering::Relaxed)))
            .unwrap_or(false)
    };
    EmbedStatusDto {
        source: config.source.clone(),
        model_label: deskpet_embed::model_label(&config),
        cached,
        dims,
        local_model_ready,
        local_model_dir: local_model_dir(&app)
            .ok()
            .map(|p| p.to_string_lossy().into_owned()),
        backfill_running: running(&state.embed_backfill),
        download_running: running(&state.embed_download),
    }
}

/// 启动本地模型下载（已在下载中时返回 started=false），进度经
/// `embed://download-progress` 广播；完成后重置模型缓存并自动向量化。
/// 线程启动即发一帧 0 进度事件，前端无需等待首次网络探测即可切到下载中状态。
#[tauri::command]
pub fn embed_local_download_start(app: AppHandle) -> Result<DownloadStartDto, String> {
    {
        let state = app.state::<AppState>();
        let mut guard = state.embed_download.lock().map_err(|e| e.to_string())?;
        if let Some(prev) = guard.as_ref()
            && !prev.load(Ordering::Relaxed)
        {
            return Ok(DownloadStartDto { started: false });
        }
        *guard = Some(Arc::new(AtomicBool::new(false)));
    }
    std::thread::spawn(move || {
        // 模型下载为后台任务：降 utility 档
        let _ = deskpet_os::thread_qos::set_utility();
        // 立即广播首帧（下载中，0 进度）：UI 即时反馈，不等 HEAD 探测
        let _ = app.emit(
            "embed://download-progress",
            DownloadProgressDto {
                downloaded: 0,
                total: 0,
                file: String::new(),
                finished: false,
                error: None,
            },
        );
        let result: std::result::Result<(), String> = (|| {
            let dir = local_model_dir(&app)?;
            let config = current_config(&app)?;
            let mirror = config
                .download_base
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cancel = {
                let state = app.state::<AppState>();
                state
                    .embed_download
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().cloned())
                    .unwrap_or_default()
            };
            deskpet_embed::download_model(
                &dir,
                mirror,
                &|p| {
                    let _ = app.emit(
                        "embed://download-progress",
                        DownloadProgressDto {
                            downloaded: p.downloaded,
                            total: p.total,
                            file: p.file.clone(),
                            finished: false,
                            error: None,
                        },
                    );
                },
                &cancel,
            )
            .map_err(|e| e.to_string())
        })();
        // 结束：清任务槽 + 丢弃旧模型句柄（重下载后内容可能变化）
        {
            let state = app.state::<AppState>();
            state.embed.reset_local_model();
            if let Ok(mut guard) = state.embed_download.lock() {
                *guard = None;
            }
        }
        let error = match &result {
            Ok(()) => None,
            Err(msg) => Some(msg.clone()),
        };
        let _ = app.emit(
            "embed://download-progress",
            DownloadProgressDto {
                downloaded: 0,
                total: 0,
                file: String::new(),
                finished: true,
                error,
            },
        );
        if result.is_ok() {
            auto_reconcile_if_enabled(&app);
        }
    });
    Ok(DownloadStartDto { started: true })
}

/// 取消本地模型下载（已下载完整的文件保留，下次续传）。
#[tauri::command]
pub fn embed_local_download_cancel(app: AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(guard) = state.embed_download.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 手动触发一轮全量对账（设置页「立即向量化」）。
#[tauri::command]
pub fn embed_backfill_start(app: AppHandle) -> Result<(), String> {
    let config = current_config(&app)?;
    if deskpet_embed::model_label(&config).is_empty() {
        return Err("语义搜索未启用".into());
    }
    if try_begin_backfill(&app).is_none() {
        return Ok(()); // 已在进行中
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // 后台向量化是重活：降 utility 档，不与交互线程抢资源
        let _ = deskpet_os::thread_qos::set_utility();
        run_backfill(&app, &config)
    });
    Ok(())
}

/// 取消进行中的向量化（已完成批次保留）。
#[tauri::command]
pub fn embed_backfill_cancel(app: AppHandle) {
    let state = app.state::<AppState>();
    state.embed_backfill_retry.store(false, Ordering::Relaxed);
    if let Ok(guard) = state.embed_backfill.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 语义检索：嵌入查询词 → 内存缓存余弦 top-k（阻塞嵌入放独立线程池）。
#[tauri::command]
pub async fn embed_search(
    app: AppHandle,
    query: String,
    top_k: Option<usize>,
) -> Result<Vec<deskpet_embed::SemanticHit>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = current_config(&app)?;
        let source = build_source(&app, &config)?;
        let top_k = top_k.unwrap_or(deskpet_embed::SEMANTIC_TOP_K);
        let state = app.state::<AppState>();
        state
            .embed
            .search(&source, &query, top_k, deskpet_embed::SEMANTIC_THRESHOLD)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("语义检索失败: {e}"))?
}

/// 启动预热：按配置加载本地模型句柄并从库重建向量缓存。
/// 只读已有向量，不发起任何嵌入请求（避免启动即意外联网）。
pub fn startup_prewarm(app: AppHandle) {
    std::thread::spawn(move || {
        // 预热含整库向量重建（重 IO）：降 utility 档
        let _ = deskpet_os::thread_qos::set_utility();
        let Ok(config) = current_config(&app) else {
            return;
        };
        if config.source == "local"
            && let Ok(dir) = local_model_dir(&app)
            && deskpet_embed::model_files_ready(&dir)
        {
            let state = app.state::<AppState>();
            let _ = state.embed.local_model(&dir);
        }
        let label = deskpet_embed::model_label(&config);
        if label.is_empty() {
            return;
        }
        let state = app.state::<AppState>();
        state.embed.set_model_label(&label);
        let _ = state.embed.reload(&state.store);
    });
}
