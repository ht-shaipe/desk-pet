//! 多媒体处理:独立窗口 + ffmpeg 检测/一键安装(brew)/视频音轨提取。
//! ffmpeg 与 ffprobe 经显式候选路径 + PATH 查找——从 Finder/Dock 启动的 GUI 进程
//! PATH 只有 /usr/bin 等系统目录,不含 /opt/homebrew/bin,必须显式兜底。

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/* ---------------- 窗口 ---------------- */

/// 打开(或聚焦)多媒体处理窗口,返回是否为新创建。
#[tauri::command]
pub async fn media_open(app: AppHandle) -> Result<bool, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        let created = WebviewWindowBuilder::new(
            &app_for_window,
            "media",
            WebviewUrl::App("index.html?view=media".into()),
        )
        .title("多媒体处理")
        .inner_size(900.0, 640.0)
        .min_inner_size(760.0, 540.0)
        .resizable(true)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .build()
        .is_ok();
        if let Some(window) = app_for_window.get_webview_window("media") {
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

/* ---------------- ffmpeg / brew 查找 ---------------- */

/// PATH 分隔符。
const PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };

/// 可执行文件后缀。
#[cfg(windows)]
const EXE_SUFFIX: &str = ".exe";
#[cfg(not(windows))]
const EXE_SUFFIX: &str = "";

/// GUI 进程 PATH 不含 Homebrew,显式候选目录优先于 PATH。
const TOOL_CANDIDATE_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

/// 在候选目录与 PATH 中查找工具可执行文件。
pub(crate) fn tool_path(tool: &str) -> Option<PathBuf> {
    let name = format!("{tool}{EXE_SUFFIX}");
    for dir in TOOL_CANDIDATE_DIRS {
        let p = Path::new(dir).join(&name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(PATH_SEP) {
            if dir.is_empty() {
                continue;
            }
            let p = Path::new(dir).join(&name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Homebrew 可执行文件路径。
pub(crate) fn brew_path() -> Option<PathBuf> {
    for dir in TOOL_CANDIDATE_DIRS {
        let p = Path::new(dir).join(format!("brew{EXE_SUFFIX}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// ffmpeg 环境状态(ffmpeg_detect 返回值):安装与否、可执行文件路径、版本描述。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegStatus {
    pub installed: bool,
    /// 可执行文件绝对路径(未安装为 None)
    pub path: Option<String>,
    /// 首行版本描述(未安装为 None)
    pub version: Option<String>,
}

/// 内部检测:ffmpeg 可执行文件路径与首行版本描述。
fn ffmpeg_env() -> (Option<PathBuf>, Option<String>) {
    let Some(exe) = tool_path("ffmpeg") else {
        return (None, None);
    };
    let out = match Command::new(&exe).arg("-version").output() {
        Ok(out) if out.status.success() => out,
        _ => return (None, None),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let version = text.lines().next().map(str::trim).map(str::to_string);
    (Some(exe), version)
}

/// 检测 ffmpeg 是否已安装:安装路径 + 版本描述。
/// async:须运行 `ffmpeg -version` 子进程(数百毫秒),避开主线程。
#[tauri::command]
pub async fn ffmpeg_detect() -> Result<FfmpegStatus, String> {
    let (path, version) = ffmpeg_env();
    Ok(FfmpegStatus {
        installed: path.is_some(),
        path: path.map(|p| p.display().to_string()),
        version,
    })
}

/* ---------------- 一键安装(brew) ---------------- */

/// 安装进行中标记,防重复触发(ffmpeg/whisper 共用一个安装槽)。
pub(crate) static INSTALLING: AtomicBool = AtomicBool::new(false);

/// 安装日志行事件(media://install-log)。
#[derive(Serialize, Clone)]
pub(crate) struct InstallLog {
    pub line: String,
}

/// 安装结束事件(media://install-done)。
#[derive(Serialize, Clone)]
pub(crate) struct InstallDone {
    /// 本次安装的 brew 包名(ffmpeg / whisper-cpp)
    pub package: String,
    pub installed: Option<String>,
    pub failed: Option<String>,
}

/// 经 Homebrew 一键安装 ffmpeg。进度行经 media://install-log 事件转发,
/// 结束经 media://install-done 通知(成功时带新版本描述)。
#[tauri::command]
pub fn ffmpeg_install(app: AppHandle) -> Result<(), String> {
    brew_install_start(app, "ffmpeg", ffmpeg_installed_desc)
}

/// ffmpeg 安装成功后的验证描述:版本首行。
fn ffmpeg_installed_desc() -> Option<String> {
    ffmpeg_env().1
}

/// 启动 brew install <package>(后台线程),ffmpeg/whisper-cpp 共用一条安装管线与
/// INSTALLING 安装槽。`verify` 在安装成功后调用,返回值作为 install-done 的
/// installed 字段(如版本描述或路径),None 表示安装后仍未检测到目标。
/// 日志逐行经 media://install-log 转发,结束经 media://install-done 通知。
pub(crate) fn brew_install_start(
    app: AppHandle,
    package: &str,
    verify: fn() -> Option<String>,
) -> Result<(), String> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("安装已在进行中".into());
    }
    let Some(brew) = brew_path().or_else(|| tool_path("brew")) else {
        INSTALLING.store(false, Ordering::SeqCst);
        return Err("未找到 Homebrew,请先从 brew.sh 安装 Homebrew".into());
    };
    let pkg = package.to_string();
    std::thread::spawn(move || {
        let done = run_brew_install(&app, &brew, &pkg, verify);
        INSTALLING.store(false, Ordering::SeqCst);
        let _ = app.emit("media://install-done", done);
    });
    Ok(())
}

/// 执行 brew install <package> 并流式转发输出。
fn run_brew_install(
    app: &AppHandle,
    brew: &Path,
    package: &str,
    verify: fn() -> Option<String>,
) -> InstallDone {
    let mut cmd = Command::new(brew);
    cmd.arg("install")
        .arg(package)
        // 跳过 brew 自更新,安装更快更稳
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            return InstallDone {
                package: package.to_string(),
                installed: None,
                failed: Some(format!("启动 brew 失败: {err}")),
            };
        }
    };
    // brew 进度主要走 stderr,两路都逐行转发
    if let Some(stdout) = child.stdout.take() {
        let app2 = app.clone();
        std::thread::spawn(move || pipe_lines(stdout, &app2));
    }
    if let Some(stderr) = child.stderr.take() {
        let app2 = app.clone();
        std::thread::spawn(move || pipe_lines(stderr, &app2));
    }
    let ok = child.wait().map(|status| status.success()).unwrap_or(false);
    if ok {
        let installed = verify();
        let failed = installed
            .is_none()
            .then(|| format!("brew 执行成功但未检测到 {package}"));
        InstallDone {
            package: package.to_string(),
            installed,
            failed,
        }
    } else {
        InstallDone {
            package: package.to_string(),
            installed: None,
            failed: Some(format!("brew install {package} 未成功完成,请查看上方日志")),
        }
    }
}

/// 逐行读取子进程输出并转发为安装日志事件。
pub(crate) fn pipe_lines<R: Read>(reader: R, app: &AppHandle) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let _ = app.emit("media://install-log", InstallLog { line });
    }
}

/* ---------------- 音轨探测 ---------------- */

/// 音轨探测结果(media_probe_audio 返回值)。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioProbe {
    /// 音频编码名(aac / mp3 / ...)
    pub codec: String,
    /// 总时长(微秒),未知为 0
    pub duration_us: u64,
    /// 容器总码率(bps),未知为 0
    pub bitrate: u64,
}

/// ffprobe JSON 原始结构(仅取所需字段)。
#[derive(Deserialize)]
struct ProbeRaw {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    #[serde(default)]
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    #[serde(default)]
    codec_name: String,
}

#[derive(Deserialize)]
struct ProbeFormat {
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    bit_rate: Option<String>,
}

/// ffprobe JSON 里数值字段是字符串,宽松解析(解析失败或缺失返回 0)。
fn parse_num(raw: Option<&str>) -> f64 {
    raw.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0)
}

/// 探测视频文件第一条音轨:编码名、总时长、码率。无音轨返回错误。
#[tauri::command]
pub fn media_probe_audio(input: String) -> Result<AudioProbe, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("文件路径为空".into());
    }
    let probe = tool_path("ffprobe").ok_or("未找到 ffprobe")?;
    let out = Command::new(probe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name",
            "-show_entries",
            "format=duration,bit_rate",
            "-of",
            "json",
            trimmed,
        ])
        .output()
        .map_err(|err| err.to_string())?;
    if !out.status.success() {
        return Err("无法解析该文件,可能没有音轨或格式不受支持".into());
    }
    let raw: ProbeRaw = serde_json::from_slice(&out.stdout).map_err(|err| err.to_string())?;
    let Some(stream) = raw.streams.first() else {
        return Err("该文件没有音轨".into());
    };
    if stream.codec_name.is_empty() {
        return Err("该文件没有音轨".into());
    }
    Ok(AudioProbe {
        codec: stream.codec_name.clone(),
        duration_us: (parse_num(raw.format.as_ref().and_then(|f| f.duration.as_deref()))
            * 1_000_000.0) as u64,
        bitrate: parse_num(raw.format.as_ref().and_then(|f| f.bit_rate.as_deref())) as u64,
    })
}

/* ---------------- 音轨提取 ---------------- */

/// 提取取消标记。
static EXTRACT_CANCEL: AtomicBool = AtomicBool::new(false);

/// 提取子进程句柄,供取消时 kill。
static EXTRACT_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

fn extract_child_cell() -> &'static Mutex<Option<Child>> {
    EXTRACT_CHILD.get_or_init(|| Mutex::new(None))
}

/// 提取进度事件(media://extract-progress)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExtractProgress {
    /// 0.0 - 1.0
    progress: f64,
    out_us: u64,
    total_us: u64,
}

/// 提取结束事件(media://extract-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExtractDone {
    ok: bool,
    path: Option<String>,
    error: Option<String>,
}

/// 取消进行中的提取(kill ffmpeg 并清理半成品)。
#[tauri::command]
pub fn media_extract_cancel() {
    EXTRACT_CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut guard) = extract_child_cell().lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 提取视频音轨。
/// mode: "copy" 直接抽取不重编码 / "mp3" 转 MP3(VBR ~190k) / "wav" 转无损 PCM WAV。
/// total_us: 前端探测到的总时长(微秒),用于进度百分比;0 表示未知(只报已处理时长)。
/// 进度经 media://extract-progress、结束经 media://extract-done 事件通知。
#[tauri::command]
pub fn media_extract_audio(
    app: AppHandle,
    input: String,
    mode: String,
    output: String,
    total_us: u64,
) -> Result<(), String> {
    let trimmed_input = input.trim().to_string();
    let trimmed_output = output.trim().to_string();
    if trimmed_input.is_empty() || trimmed_output.is_empty() {
        return Err("文件路径为空".into());
    }
    let ffmpeg = tool_path("ffmpeg").ok_or("未找到 ffmpeg,请先安装")?;
    // 复位上次残留的取消标记;若上次提取仍在进行则拒绝并发
    if let Ok(guard) = extract_child_cell().lock()
        && guard.is_some()
    {
        return Err("已有提取任务在进行中".into());
    }
    EXTRACT_CANCEL.store(false, Ordering::SeqCst);

    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        trimmed_input,
        "-vn".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
    ];
    match mode.as_str() {
        "copy" => {
            args.push("-acodec".into());
            args.push("copy".into());
        }
        "mp3" => {
            args.extend([
                "-c:a".into(),
                "libmp3lame".into(),
                "-q:a".into(),
                "2".into(),
            ]);
        }
        "wav" => {
            args.extend(["-c:a".into(), "pcm_s16le".into()]);
        }
        other => return Err(format!("不支持的输出模式: {other}")),
    }
    args.push(trimmed_output.clone());

    let mut cmd = Command::new(ffmpeg);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| err.to_string())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    if let Err(err) = extract_child_cell()
        .lock()
        .map(|mut guard| *guard = Some(child))
    {
        return Err(err.to_string());
    }

    std::thread::spawn(move || {
        // 进度:解析 ffmpeg -progress 的 out_time_us 行
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let Some(rest) = line.strip_prefix("out_time_us=") else {
                    continue;
                };
                let Ok(us) = rest.trim().parse::<u64>() else {
                    continue;
                };
                let progress = if total_us > 0 {
                    (us as f64 / total_us as f64).min(1.0)
                } else {
                    0.0
                };
                let _ = app.emit(
                    "media://extract-progress",
                    ExtractProgress {
                        progress,
                        out_us: us,
                        total_us,
                    },
                );
            }
        }
        // stderr 收尾诊断(kill 后子进程退出,管道自然 EOF)
        let mut err_text = String::new();
        if let Some(err) = stderr {
            let _ = BufReader::new(err).read_to_string(&mut err_text);
        }
        let cancelled = EXTRACT_CANCEL.load(Ordering::SeqCst);
        let status = extract_child_cell()
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .and_then(|mut child| child.wait().ok());
        EXTRACT_CANCEL.store(false, Ordering::SeqCst);
        let ok = matches!(&status, Some(s) if s.success());

        let done = if ok {
            ExtractDone {
                ok: true,
                path: Some(trimmed_output.clone()),
                error: None,
            }
        } else {
            // 取消/失败都清掉半成品,不留损坏文件
            let _ = std::fs::remove_file(&trimmed_output);
            if cancelled {
                ExtractDone {
                    ok: false,
                    path: None,
                    error: Some("已取消".into()),
                }
            } else {
                let detail = err_text.trim();
                let error = if detail.is_empty() {
                    "ffmpeg 提取失败".to_string()
                } else {
                    // 只留首行,ffmpeg 错误往往一屏
                    format!("ffmpeg: {}", detail.lines().next().unwrap_or(""))
                };
                ExtractDone {
                    ok: false,
                    path: None,
                    error: Some(error),
                }
            }
        };
        let _ = app.emit("media://extract-done", done);
    });
    Ok(())
}

/* ---------------- 文件定位 ---------------- */

/// 在访达/资源管理器中显示文件。
#[tauri::command]
pub fn media_reveal(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("文件路径为空".into());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", trimmed])
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(format!("/select,{trimmed}"))
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = trimmed;
        return Err("当前平台不支持显示于文件夹".into());
    }
    Ok(())
}
