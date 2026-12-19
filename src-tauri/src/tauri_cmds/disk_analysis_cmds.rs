//! 通用磁盘分析：目录总大小 / 大文件 / 过期文件，通过本地 SSE
//! （`http://127.0.0.1:<随机端口>/analysis/events/<job>`）实时推送进度。
//!
//! 扫描逻辑在 `deskpet-disk` 的 `analysis` 模块（可独立测试）；这里只做
//! 任务编排：SSE 事件流、取消、展示路径映射。与清理扫描（`cleanup_cmds`）
//! 共用同一套本地 SSE 约定：仅监听回环地址、校验 Origin、支持断线重连。

use std::{
    collections::HashMap,
    convert::Infallible,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use super::cleanup_cmds::{
    self, CleanupEvent, CleanupStream, FailureDto, PlanResponse, PlanTargetDto,
};
use axum::{
    Router,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::get,
};
use deskpet_disk::{
    analysis::{self, AnalysisEntry, AnalysisOptions},
    removal::{self, RemovalMode},
};
use serde::Serialize;
use tokio::sync::{OnceCell, mpsc};
use tokio_stream::StreamExt;

static SERVICE: OnceCell<Arc<AnalysisService>> = OnceCell::const_new();
static JOB_SEQ: AtomicU64 = AtomicU64::new(1);
/// 任务结束后保留 job 条目的宽限期（支持 SSE 断线重连/迟到连接）
const JOB_GRACE: Duration = Duration::from_secs(30);
/// 分析结果（删除计划用）缓存时长与份数
const SNAPSHOT_TTL: Duration = Duration::from_secs(10 * 60);
const SNAPSHOT_MAX: usize = 4;

/// 分析任务事件（SSE `data` 为 JSON，`type` 区分阶段）。
#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum AnalysisEvent {
    Started {
        root: String,
    },
    Progress {
        dirs: u64,
        files: u64,
        bytes: u64,
        current: String,
        elapsed_ms: u64,
    },
    Done {
        root: String,
        total_bytes: u64,
        total_files: u64,
        total_dirs: u64,
        errors: u64,
        truncated: bool,
        duration_ms: u64,
        large_files: Vec<AnalysisEntry>,
        old_files: Vec<AnalysisEntry>,
    },
    Cancelled,
    Failed {
        error: String,
    },
}

/// 启动分析任务后的返回值：任务 id 与 SSE 地址。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStream {
    pub(crate) job_id: String,
    pub(crate) url: String,
}

struct JobEntry {
    rx: Arc<Mutex<mpsc::UnboundedReceiver<AnalysisEvent>>>,
    cancel: Arc<AtomicBool>,
}

/// 分析结果快照（供删除计划/删除命令按 jobId 取用）。
struct Snapshot {
    root: PathBuf,
    display_root: PathBuf,
    home: Option<PathBuf>,
    /// 展示路径 -> (真实路径, 分配大小, 是否目录)
    entries: HashMap<String, (PathBuf, u64, bool)>,
}

struct SnapshotEntry {
    job_id: String,
    inserted_at: std::time::Instant,
    snapshot: Arc<Snapshot>,
}

struct AnalysisService {
    port: u16,
    jobs: Mutex<HashMap<String, JobEntry>>,
    snapshots: Mutex<Vec<SnapshotEntry>>,
}

impl AnalysisService {
    fn create_job(
        &self,
    ) -> (
        String,
        mpsc::UnboundedSender<AnalysisEvent>,
        Arc<AtomicBool>,
    ) {
        let millis = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let id = format!("{millis:x}-{}", JOB_SEQ.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.lock().unwrap().insert(
            id.clone(),
            JobEntry {
                rx: Arc::new(Mutex::new(rx)),
                cancel: cancel.clone(),
            },
        );
        (id, tx, cancel)
    }

    fn remove_job(&self, id: &str) {
        self.jobs.lock().unwrap().remove(id);
    }

    fn put_snapshot(&self, job_id: String, snapshot: Arc<Snapshot>) {
        let mut guard = self.snapshots.lock().unwrap();
        guard.retain(|entry| entry.inserted_at.elapsed() < SNAPSHOT_TTL);
        guard.retain(|entry| entry.job_id != job_id);
        guard.push(SnapshotEntry {
            job_id,
            inserted_at: std::time::Instant::now(),
            snapshot,
        });
        if guard.len() > SNAPSHOT_MAX {
            guard.remove(0);
        }
    }

    fn snapshot(&self, job_id: &str) -> Option<Arc<Snapshot>> {
        let mut guard = self.snapshots.lock().unwrap();
        guard.retain(|entry| entry.inserted_at.elapsed() < SNAPSHOT_TTL);
        guard
            .iter()
            .find(|entry| entry.job_id == job_id)
            .map(|entry| entry.snapshot.clone())
    }
}

/// 任务结束后延迟移除 job 条目：宽限期内仍可重连读取缓冲事件。
fn retire_job(service: Arc<AnalysisService>, job_id: String) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(JOB_GRACE).await;
        service.remove_job(&job_id);
    });
}

/// 懒启动本地 SSE 服务（仅回环地址，端口由系统分配）。
async fn service() -> Result<Arc<AnalysisService>, String> {
    SERVICE
        .get_or_try_init(|| async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|e| format!("无法启动磁盘分析进度服务: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("无法获取磁盘分析进度服务端口: {e}"))?
                .port();
            let svc = Arc::new(AnalysisService {
                port,
                jobs: Mutex::new(HashMap::new()),
                snapshots: Mutex::new(Vec::new()),
            });
            let router = Router::new()
                .route("/analysis/events/{job}", get(events))
                .with_state(svc.clone());
            tauri::async_runtime::spawn(async move {
                if let Err(err) = axum::serve(listener, router).await {
                    eprintln!("disk analysis SSE server stopped: {err}");
                }
            });
            Ok::<_, String>(svc)
        })
        .await
        .cloned()
}

/// SSE 端点只对本应用 WebView 放行（事件包含完整本地路径）。
fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    const ALLOWED: &[&str] = &[
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
        "http://localhost",
    ];
    if ALLOWED.contains(&origin) {
        return true;
    }
    #[cfg(debug_assertions)]
    if origin.starts_with("http://localhost:") || origin.starts_with("http://127.0.0.1:") {
        return true;
    }
    false
}

/// 共享 receiver 的轮询流：多连接/重连复用同一个 receiver。
struct SharedRxStream(Arc<Mutex<mpsc::UnboundedReceiver<AnalysisEvent>>>);

impl tokio_stream::Stream for SharedRxStream {
    type Item = AnalysisEvent;
    fn poll_next(
        self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<AnalysisEvent>> {
        self.0.lock().unwrap().poll_recv(cx)
    }
}

async fn events(
    State(svc): State<Arc<AnalysisService>>,
    headers: HeaderMap,
    AxumPath(job_id): AxumPath<String>,
) -> Response {
    if !origin_allowed(&headers) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let Some(rx) = svc
        .jobs
        .lock()
        .unwrap()
        .get(&job_id)
        .map(|job| job.rx.clone())
    else {
        return (StatusCode::NOT_FOUND, "analysis job not found").into_response();
    };

    let stream = SharedRxStream(rx).map(|event| {
        let data = serde_json::to_string(&event)
            .unwrap_or_else(|_| "{\"type\":\"failed\",\"error\":\"serialize error\"}".to_string());
        Ok::<_, Infallible>(Event::default().data(data))
    });

    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
        .into_response();
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    response
}

/// 展示路径：保留用户输入的根前缀（如 `/tmp` → `/private/tmp` 时仍显示 `/tmp/...`）。
fn to_display(path: &Path, root: &Path, display_root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rest) => display_root.join(rest).to_string_lossy().to_string(),
        Err(_) => path.to_string_lossy().to_string(),
    }
}

fn map_entries(entries: &[AnalysisEntry], root: &Path, display_root: &Path) -> Vec<AnalysisEntry> {
    entries
        .iter()
        .map(|entry| {
            let mut mapped = entry.clone();
            mapped.path = to_display(Path::new(&entry.path), root, display_root);
            mapped
        })
        .collect()
}

/// 启动磁盘分析任务，返回 SSE 地址。
///
/// - `min_large_mb`：大文件阈值（MiB），默认 100；
/// - `old_days`：过期文件天数，默认 90，0 = 不收集；
/// - `max_depth`：最大递归深度，默认 30（clamp 1..=64）。
#[tauri::command]
pub async fn disk_analysis_start(
    root: String,
    min_large_mb: Option<u64>,
    old_days: Option<u32>,
    max_depth: Option<u32>,
) -> Result<AnalysisStream, String> {
    let display_root = PathBuf::from(root.trim());
    let root = display_root
        .canonicalize()
        .map_err(|e| format!("无法访问目录: {e}"))?;
    if !root.is_dir() {
        return Err("请选择有效的目录".to_string());
    }
    deskpet_disk::removal::validate_scan_root(&root)?;

    let options = AnalysisOptions {
        min_large_bytes: min_large_mb
            .unwrap_or(1024 / 10)
            .clamp(0, 1024 * 1024)
            .saturating_mul(1024 * 1024),
        old_days: old_days.unwrap_or(90).min(3650),
        max_depth: max_depth.unwrap_or(30).clamp(1, 64),
        ..AnalysisOptions::default()
    };

    let svc = service().await?;
    let (job_id, tx, cancel) = svc.create_job();
    let url = format!("http://127.0.0.1:{}/analysis/events/{}", svc.port, job_id);
    let job_service = svc.clone();
    let snapshot_service = svc.clone();
    let job_id_for_task = job_id.clone();
    let display_for_task = display_root.clone();
    let home = std::env::var_os("HOME").map(PathBuf::from);

    tauri::async_runtime::spawn_blocking(move || {
        // 分析是重 IO：降 utility 档，避免与交互线程抢 IO
        let _ = deskpet_os::thread_qos::set_utility();
        let _ = tx.send(AnalysisEvent::Started {
            root: display_for_task.to_string_lossy().to_string(),
        });
        let result = analysis::analyze(&root, options, &cancel, &mut |progress| {
            let _ = tx.send(AnalysisEvent::Progress {
                dirs: progress.dirs,
                files: progress.files,
                bytes: progress.bytes,
                current: to_display(Path::new(&progress.current), &root, &display_for_task),
                elapsed_ms: progress.elapsed_ms,
            });
        });
        match result {
            Ok(report) => {
                // 缓存本次结果供删除计划使用（展示路径 -> 真实路径/大小/类型）
                let mut entries = HashMap::new();
                for entry in report.large_files.iter().chain(report.old_files.iter()) {
                    let display = to_display(Path::new(&entry.path), &root, &display_for_task);
                    entries.insert(
                        display,
                        (PathBuf::from(&entry.path), entry.bytes, entry.is_dir),
                    );
                }
                snapshot_service.put_snapshot(
                    job_id_for_task.clone(),
                    Arc::new(Snapshot {
                        root: root.clone(),
                        display_root: display_for_task.clone(),
                        home,
                        entries,
                    }),
                );
                let _ = tx.send(AnalysisEvent::Done {
                    root: display_for_task.to_string_lossy().to_string(),
                    total_bytes: report.total_bytes,
                    total_files: report.total_files,
                    total_dirs: report.total_dirs,
                    errors: report.errors,
                    truncated: report.truncated,
                    duration_ms: report.duration_ms,
                    large_files: map_entries(&report.large_files, &root, &display_for_task),
                    old_files: map_entries(&report.old_files, &root, &display_for_task),
                });
            }
            Err(deskpet_disk::DiskError::Cancelled) => {
                let _ = tx.send(AnalysisEvent::Cancelled);
            }
            Err(err) => {
                let _ = tx.send(AnalysisEvent::Failed {
                    error: err.to_string(),
                });
            }
        }
        retire_job(job_service, job_id_for_task);
    });

    Ok(AnalysisStream { job_id, url })
}

/// 取消指定分析任务（幂等；任务不存在时返回错误便于前端提示）。
#[tauri::command]
pub async fn disk_analysis_cancel(job_id: String) -> Result<(), String> {
    let svc = service().await?;
    let jobs = svc.jobs.lock().unwrap();
    let Some(job) = jobs.get(&job_id) else {
        return Err("分析任务不存在或已结束".to_string());
    };
    job.cancel.store(true, Ordering::Relaxed);
    Ok(())
}

/// 从分析快照构造删除计划（展示路径 -> 真实路径/大小/类型）。
fn request_from_snapshot(
    snapshot: &Snapshot,
    paths: &[String],
) -> Result<Vec<(PathBuf, u64, bool)>, String> {
    if paths.is_empty() {
        return Err("请先选择要处理的项目".to_string());
    }
    let mut requested = Vec::with_capacity(paths.len());
    for path in paths {
        let Some((real, bytes, is_dir)) = snapshot.entries.get(path) else {
            return Err(format!("找不到该项的分析记录（{path}），请重新分析"));
        };
        requested.push((real.clone(), *bytes, *is_dir));
    }
    Ok(requested)
}

fn target_dto(snapshot: &Snapshot, path: &Path, bytes: u64, is_dir: bool) -> PlanTargetDto {
    PlanTargetDto {
        path: to_display(path, &snapshot.root, &snapshot.display_root),
        bytes,
        is_dir,
        git_repos: None,
        non_reclaimable_bytes: None,
    }
}

fn plan_response(snapshot: &Snapshot, plan: &removal::Plan) -> PlanResponse {
    PlanResponse {
        targets: plan
            .targets
            .iter()
            .map(|target| target_dto(snapshot, &target.path, target.bytes, target.is_dir))
            .collect(),
        covered: plan
            .covered
            .iter()
            .map(|covered| target_dto(snapshot, &covered.path, covered.bytes, false))
            .collect(),
        blocked: plan
            .blocked
            .iter()
            .map(|blocked| FailureDto {
                path: to_display(&blocked.path, &snapshot.root, &snapshot.display_root),
                error: blocked.reason.clone(),
            })
            .collect(),
        reclaim: plan.reclaim,
    }
}

/// 计算删除计划（复核清单）：targets / covered / blocked / 可释放字节。
///
/// 只接受本分析任务结果中的条目；所有路径仍会经 `removal::plan` 的守卫
/// 检查（系统目录、家目录、跨挂载、符号链接、类型变化等），未通过者进入 blocked。
#[tauri::command]
pub async fn disk_analysis_plan(
    job_id: String,
    paths: Vec<String>,
) -> Result<PlanResponse, String> {
    let svc = service().await?;
    let snapshot = svc
        .snapshot(&job_id)
        .ok_or_else(|| "分析结果已失效，请重新分析".to_string())?;
    if snapshot.home.is_none() {
        return Err("无法确定家目录，已拒绝生成删除计划".to_string());
    }
    let requested = request_from_snapshot(&snapshot, &paths)?;
    let plan_snap = snapshot.clone();
    let plan = tauri::async_runtime::spawn_blocking(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let Some(home) = plan_snap.home.as_deref() else {
            return Err("无法确定家目录，已拒绝生成删除计划".to_string());
        };
        Ok(removal::plan(&plan_snap.root, home, &requested))
    })
    .await
    .map_err(|err| err.to_string())??;
    Ok(plan_response(&snapshot, &plan))
}

/// 按分析结果执行删除（移入废纸篓 / 永久删除），返回清理 SSE 地址
/// （生命周期事件复用 `/cleanup/events/<job>` 的删除阶段事件）。
#[tauri::command]
pub async fn disk_analysis_delete(
    job_id: String,
    paths: Vec<String>,
    mode: String,
) -> Result<CleanupStream, String> {
    let mode_label: &'static str = match mode.as_str() {
        "trash" => "trash",
        "permanent" => "permanent",
        _ => return Err(format!("未知删除模式: {mode}")),
    };
    let removal_mode = match mode_label {
        "trash" => RemovalMode::Trash,
        _ => RemovalMode::Permanent,
    };

    let svc = service().await?;
    let snapshot = svc
        .snapshot(&job_id)
        .ok_or_else(|| "分析结果已失效，请重新分析".to_string())?;
    let Some(home) = snapshot.home.clone() else {
        return Err("无法确定家目录，已拒绝删除".to_string());
    };
    let requested = request_from_snapshot(&snapshot, &paths)?;

    // 删除前重新生成计划（守卫复查，避免分析后路径/类型变化）
    let plan_snap = snapshot.clone();
    let plan_home = home.clone();
    let plan = tauri::async_runtime::spawn_blocking(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        removal::plan(&plan_snap.root, &plan_home, &requested)
    })
    .await
    .map_err(|err| err.to_string())?;
    if plan.targets.is_empty() {
        let reasons = plan
            .blocked
            .iter()
            .take(5)
            .map(|blocked| format!("{}: {}", blocked.path.display(), blocked.reason))
            .collect::<Vec<_>>()
            .join("；");
        return Err(format!(
            "所选项目均未通过安全检查{}{reasons}",
            if reasons.is_empty() { "" } else { "：" }
        ));
    }

    let cleanup_svc = cleanup_cmds::service().await?;
    let (delete_job, tx, cancel) = cleanup_svc.create_job();
    let url = format!(
        "http://127.0.0.1:{}/cleanup/events/{}",
        cleanup_svc.port, delete_job
    );
    let job_service = cleanup_svc.clone();
    let job_id_for_task = delete_job.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let _ = tx.send(CleanupEvent::Started {
            mode: "delete",
            root: snapshot.display_root.to_string_lossy().to_string(),
        });
        let tx_start = tx.clone();
        let snap_start = snapshot.clone();
        let mut on_start = |target: &removal::Target| {
            let _ = tx_start.send(CleanupEvent::Deleting {
                path: to_display(&target.path, &snap_start.root, &snap_start.display_root),
                bytes: target.bytes,
                mode: mode_label,
            });
        };
        let tx_done = tx.clone();
        let snap_done = snapshot.clone();
        let mut on_done = |target: &removal::Target, ok: bool, bytes: u64, error: Option<&str>| {
            let _ = tx_done.send(CleanupEvent::Deleted {
                path: to_display(&target.path, &snap_done.root, &snap_done.display_root),
                ok,
                bytes,
                error: error.map(|err| err.to_string()),
            });
        };
        let outcome = removal::execute(
            &plan,
            removal_mode,
            &home,
            &cancel,
            &mut on_start,
            &mut on_done,
        );
        if cancel.load(Ordering::Relaxed) {
            let _ = tx.send(CleanupEvent::Cancelled { mode: "delete" });
        } else {
            let failures = outcome
                .failures
                .iter()
                .map(|failure| FailureDto {
                    path: to_display(&failure.path, &snapshot.root, &snapshot.display_root),
                    error: failure.error.clone(),
                })
                .collect();
            let _ = tx.send(CleanupEvent::DeleteDone {
                removed: outcome.removed,
                failed: outcome.failed,
                bytes: outcome.estimated_bytes,
                freed_bytes: outcome.free_after.saturating_sub(outcome.free_before),
                free_before: outcome.free_before,
                free_after: outcome.free_after,
                failures,
            });
        }
        cleanup_cmds::retire_job(job_service, job_id_for_task);
    });

    Ok(CleanupStream {
        job_id: delete_job,
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_display_prefix() {
        let display = to_display(
            Path::new("/private/tmp/scan/logs/app.log"),
            Path::new("/private/tmp/scan"),
            Path::new("/tmp/scan"),
        );
        assert_eq!(display, "/tmp/scan/logs/app.log");
    }

    #[test]
    fn rejects_foreign_origin() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert!(!origin_allowed(&headers));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://tauri.localhost"),
        );
        assert!(origin_allowed(&headers));
    }
}
