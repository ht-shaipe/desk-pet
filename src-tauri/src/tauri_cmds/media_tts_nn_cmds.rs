//! 神经网络 TTS(sherpa-onnx):本地离线语音合成,跨平台(macOS/Windows),
//! 声音模型为 piper vits(onnx)。运行时与模型包均从 GitHub release 下载:
//! 官方源失败自动回退 gh-proxy 镜像,断点续传应对大文件传输中断。
//! 合成 CLI 参数按模型目录内容自适应组装(lexicon/dict/espeak-data 有则传)。

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use super::media_cmds::{INSTALLING, InstallDone, InstallLog, tool_path};

/* ---------------- 常量与清单 ---------------- */

/// sherpa-onnx 预编译运行时版本(GitHub release tag 的一部分)。
/// 固定 v1.12.34:v2.0+ 弃用 `--vits-data-dir`(piper 模型音素化依赖它),
/// v1 系对 piper 声音模型开箱即用。
const SHERPA_VERSION: &str = "1.12.34";

/// sherpa 合成 CLI 可执行文件名(Windows 带 .exe)。
fn tts_bin_name() -> &'static str {
    if cfg!(windows) {
        "sherpa-onnx-offline-tts.exe"
    } else {
        "sherpa-onnx-offline-tts"
    }
}

/// 本平台 sherpa-onnx 预编译包(GitHub release 资产,全平台 tar.bz2)。
fn sherpa_asset() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "sherpa-onnx-v1.12.34-osx-arm64-shared.tar.bz2"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "sherpa-onnx-v1.12.34-osx-x64-shared.tar.bz2"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "sherpa-onnx-v1.12.34-win-x64-shared-MD-Release.tar.bz2"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "sherpa-onnx-v1.12.34-win-arm64-shared-MD-Release.tar.bz2"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "sherpa-onnx-v1.12.34-linux-x64-shared.tar.bz2"
    }
}

/// 预置声音模型(piper vits,托管在 sherpa-onnx 的 tts-models release)。
struct SherpaVoiceSpec {
    /// 声音标识(= tar 包内目录名 `vits-piper-<name>` 的一部分)
    name: &'static str,
    /// 展示名
    label: &'static str,
    /// 语言(zh/en)
    lang: &'static str,
    /// 大小提示
    size_hint: &'static str,
}

const SHERPA_VOICES: &[SherpaVoiceSpec] = &[
    SherpaVoiceSpec {
        name: "zh_CN-huayan-medium",
        label: "中文 · 华燕(女声)",
        lang: "zh",
        size_hint: "约 70 MB",
    },
    SherpaVoiceSpec {
        name: "en_US-amy-low",
        label: "English · Amy(女声)",
        lang: "en",
        size_hint: "约 70 MB",
    },
    SherpaVoiceSpec {
        name: "en_US-lessac-medium",
        label: "English · Lessac(女声)",
        lang: "en",
        size_hint: "约 70 MB",
    },
];

/// GitHub 下载源:官方 + gh-proxy 镜像(国内网络对 github 大文件不稳,镜像回退)。
fn gh_urls(repo_path: &str) -> Vec<String> {
    let official = format!("https://github.com/{repo_path}");
    vec![official.clone(), format!("https://gh-proxy.com/{official}")]
}

/* ---------------- 目录定位 ---------------- */

/// sherpa-onnx 运行时安装目录:<data>/sherpa-onnx(内含 bin/ 与 lib/)。
fn sherpa_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("无法获取应用数据目录: {err}"))?
        .join("sherpa-onnx");
    Ok(dir)
}

/// 声音模型根目录:<data>/models/sherpa。
fn voice_model_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("无法获取应用数据目录: {err}"))?
        .join("models")
        .join("sherpa");
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建模型目录: {err}"))?;
    Ok(dir)
}

/// 单个声音模型目录:<data>/models/sherpa/vits-piper-<voice>。
fn voice_model_dir(app: &AppHandle, voice: &str) -> Result<PathBuf, String> {
    Ok(voice_model_root(app)?.join(format!("vits-piper-{voice}")))
}

/// 下载临时目录:<data>/downloads。
fn downloads_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("无法获取应用数据目录: {err}"))?
        .join("downloads");
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建下载目录: {err}"))?;
    Ok(dir)
}

/// 应用缓存目录(合成临时 wav)。
fn cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|err| format!("无法获取缓存目录: {err}"))?;
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建缓存目录: {err}"))?;
    Ok(dir)
}

/* ---------------- 检测 ---------------- */

/// sherpa-onnx 运行时状态。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SherpaStatus {
    pub installed: bool,
    pub path: Option<String>,
}

/// 检测 sherpa-onnx 合成 CLI:先查 PATH,再查应用数据目录安装位。
#[tauri::command]
pub fn media_tts_nn_detect(app: AppHandle) -> SherpaStatus {
    if let Some(path) = tool_path(tts_bin_name()) {
        return SherpaStatus {
            installed: true,
            path: Some(path.display().to_string()),
        };
    }
    let installed = sherpa_root(&app)
        .ok()
        .map(|root| root.join("bin").join(tts_bin_name()))
        .filter(|p| p.is_file());
    SherpaStatus {
        installed: installed.is_some(),
        path: installed.map(|p| p.display().to_string()),
    }
}

/* ---------------- 下载器(断点续传 + 镜像回退) ---------------- */

/// 下载进度事件(media://tts-nn-download)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NnDownload {
    /// 下载目标:"runtime" 或声音名
    target: String,
    downloaded: u64,
    /// 总大小(字节),HEAD 未知时为 0
    total: u64,
    finished: bool,
    error: Option<String>,
}

/// 下载取消标记(运行时与声音模型共用)。
static NN_DL_CANCEL: AtomicBool = AtomicBool::new(false);

/// 取消进行中的下载。
#[tauri::command]
pub fn media_tts_nn_cancel() {
    NN_DL_CANCEL.store(true, Ordering::SeqCst);
}

/// 发送一次下载进度事件。
fn emit_download(app: &AppHandle, target: &str, downloaded: u64, total: u64) {
    let _ = app.emit(
        "media://tts-nn-download",
        NnDownload {
            target: target.to_string(),
            downloaded,
            total,
            finished: false,
            error: None,
        },
    );
}

/// 多源断点续传下载:`.part` 已有字节为续传起点,GET Range 续传;
/// 服务器忽略 Range(响应 200)则从头覆盖写;循环重试直至完整,原子 rename。
/// 进度经 media://tts-nn-download 事件通知(target 标识下载对象)。
fn download_resumable(
    app: &AppHandle,
    urls: &[String],
    target_path: &Path,
    target_id: &str,
) -> Result<(), String> {
    use reqwest::blocking::Client;
    use reqwest::header::{CONTENT_LENGTH, RANGE};

    let part = PathBuf::from(format!("{}.part", target_path.display()));
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| err.to_string())?;

    let mut source_idx = 0usize;
    let mut failures = 0u32;
    let mut total = 0u64;
    let mut last_emit = 0u64;

    loop {
        if NN_DL_CANCEL.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&part);
            return Err("已取消".into());
        }
        let url = &urls[source_idx % urls.len()];
        // 首轮 HEAD 预取总大小(失败不阻断,按未知进度继续)
        if total == 0
            && let Ok(resp) = client.head(url).send()
            && let Some(v) = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
        {
            total = v;
            emit_download(app, target_id, part_size(&part), total);
        }
        let have = part_size(&part);
        if total > 0 && have == total {
            break; // 已完整
        }

        let mut request = client.get(url);
        if have > 0 {
            request = request.header(RANGE, format!("bytes={have}-"));
        }
        let resp = match request.send() {
            Ok(r) => r,
            Err(_) => {
                failures += 1;
                source_idx += 1; // 换源
                if failures > 24 {
                    return Err("下载多次中断,请检查网络后重试".into());
                }
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        let status = resp.status();
        if !status.is_success() {
            failures += 1;
            source_idx += 1;
            if failures > 24 {
                return Err(format!("下载失败: HTTP {status}"));
            }
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        // 206 = 续传;200 = 服务器忽略 Range,从头覆盖
        let append = status.as_u16() == 206;
        let mut downloaded = if append { have } else { 0 };
        let mut reader = resp;
        let mut buf = [0u8; 64 * 1024];
        let file_result = (|| -> Result<(), String> {
            let mut f = if append {
                fs::OpenOptions::new()
                    .append(true)
                    .open(&part)
                    .map_err(|err| err.to_string())?
            } else {
                fs::File::create(&part).map_err(|err| err.to_string())?
            };
            loop {
                if NN_DL_CANCEL.load(Ordering::Relaxed) {
                    let _ = fs::remove_file(&part);
                    return Err("已取消".into());
                }
                let n = reader
                    .read(&mut buf)
                    .map_err(|err| format!("下载中断: {err}"))?;
                if n == 0 {
                    break;
                }
                f.write_all(&buf[..n]).map_err(|err| err.to_string())?;
                downloaded += n as u64;
                if downloaded - last_emit >= 512 * 1024 {
                    last_emit = downloaded;
                    emit_download(app, target_id, downloaded, total);
                }
            }
            Ok(())
        })();
        match file_result {
            Ok(()) => {
                // 读到 EOF:校验完整性(已知 total 时)
                let size = part_size(&part);
                if total > 0 && size == total {
                    break;
                }
                if total == 0 {
                    break; // 大小未知,按 EOF 视为完整
                }
                // EOF 但未读满:中途截断,续传重试
                failures += 1;
                if failures > 24 {
                    return Err("下载多次中断,请检查网络后重试".into());
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(err) => return Err(err),
        }
    }
    fs::rename(&part, target_path).map_err(|err| err.to_string())?;
    emit_download(app, target_id, total.max(part_size(target_path)), total);
    Ok(())
}

/// `.part` 文件当前大小(不存在为 0)。
fn part_size(part: &Path) -> u64 {
    fs::metadata(part).map(|m| m.len()).unwrap_or(0)
}

/* ---------------- tar.bz2 解压 ---------------- */

/// 解压 tar.bz2 到 dest。
/// strip_top=true 时去掉包内顶层目录(runtime 包:`<top>/bin/...` → `bin/...`);
/// keep 过滤包内相对路径(顶层 strip 后),None 全保留。
fn extract_tar_bz2(
    archive: &Path,
    dest: &Path,
    strip_top: bool,
    keep: Option<&dyn Fn(&Path) -> bool>,
) -> Result<(), String> {
    let f = fs::File::open(archive).map_err(|err| format!("打开压缩包失败: {err}"))?;
    let dec = bzip2_rs::DecoderReader::new(f);
    let mut tar = tar::Archive::new(dec);
    fs::create_dir_all(dest).map_err(|err| err.to_string())?;
    for entry in tar
        .entries()
        .map_err(|err| format!("读取压缩包失败: {err}"))?
    {
        let mut entry = entry.map_err(|err| format!("读取压缩包失败: {err}"))?;
        let path = entry.path().map_err(|err| err.to_string())?.to_path_buf();
        let rel: PathBuf = if strip_top {
            let mut comps = path.components();
            comps.next();
            comps.collect()
        } else {
            path
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        if let Some(filter) = keep
            && !filter(&rel)
        {
            continue;
        }
        let out = dest.join(&rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        entry
            .unpack(&out)
            .map_err(|err| format!("解压失败: {err}"))?;
    }
    Ok(())
}

/* ---------------- 运行时安装 ---------------- */

/// 安装日志行(media://install-log 复用,package 语义为 sherpa-onnx)。
fn log_line(app: &AppHandle, line: &str) {
    let _ = app.emit(
        "media://install-log",
        InstallLog {
            line: line.to_string(),
        },
    );
}

/// 下载并安装 sherpa-onnx 运行时(后台线程):
/// 下载官方/镜像源 tar.bz2 → 断点续传 → 解压 bin/+lib/ 到 <data>/sherpa-onnx。
/// 结束经 media://install-done 通知(package="sherpa-onnx")。
#[tauri::command]
pub fn media_tts_nn_install(app: AppHandle) -> Result<(), String> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("安装已在进行中".into());
    }
    std::thread::spawn(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let done = run_install(&app);
        INSTALLING.store(false, Ordering::SeqCst);
        let _ = app.emit("media://install-done", done);
    });
    Ok(())
}

/// 安装管线:下载 → 解压 → 验证。
fn run_install(app: &AppHandle) -> InstallDone {
    let fail = |msg: String| InstallDone {
        package: "sherpa-onnx".into(),
        installed: None,
        failed: Some(msg),
    };
    let asset = sherpa_asset();
    log_line(
        app,
        &format!("开始下载 sherpa-onnx v{SHERPA_VERSION} 运行时({asset},约 30 MB)…"),
    );
    let urls = gh_urls(&format!(
        "k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/{asset}"
    ));
    let Ok(dl_dir) = downloads_dir(app) else {
        return fail("无法创建下载目录".into());
    };
    let archive = dl_dir.join(asset);
    if let Err(err) = download_resumable(app, &urls, &archive, "runtime") {
        return fail(err);
    }
    log_line(app, "下载完成,正在解压…");
    let Ok(root) = sherpa_root(app) else {
        return fail("无法获取应用数据目录".into());
    };
    // 重装前清掉旧运行时(保留目录级原子性:先解压到临时目录再整体替换)
    let staging = root.with_extension("staging");
    let _ = fs::remove_dir_all(&staging);
    let keep = |rel: &Path| rel.starts_with("bin") || rel.starts_with("lib");
    if let Err(err) = extract_tar_bz2(&archive, &staging, true, Some(&keep)) {
        let _ = fs::remove_dir_all(&staging);
        return fail(err);
    }
    let tts = staging.join("bin").join(tts_bin_name());
    if !tts.is_file() {
        let _ = fs::remove_dir_all(&staging);
        return fail("解压后未找到 sherpa-onnx-offline-tts".into());
    }
    let _ = fs::remove_dir_all(&root);
    if let Err(err) = fs::rename(&staging, &root) {
        let _ = fs::remove_dir_all(&staging);
        return fail(format!("安装失败: {err}"));
    }
    let _ = fs::remove_file(&archive);
    log_line(app, "安装完成");
    InstallDone {
        package: "sherpa-onnx".into(),
        installed: Some(format!("sherpa-onnx v{SHERPA_VERSION}: {}", tts.display())),
        failed: None,
    }
}

/* ---------------- 声音模型管理 ---------------- */

/// 声音模型条目(预置清单 + 本地下载状态)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SherpaVoice {
    pub name: String,
    pub label: String,
    pub lang: String,
    pub size_hint: String,
    pub installed: bool,
}

/// 列出预置声音模型及本地下载状态。
#[tauri::command]
pub fn media_tts_nn_voices(app: AppHandle) -> Result<Vec<SherpaVoice>, String> {
    let root = voice_model_root(&app)?;
    Ok(SHERPA_VOICES
        .iter()
        .map(|spec| SherpaVoice {
            name: spec.name.to_string(),
            label: spec.label.to_string(),
            lang: spec.lang.to_string(),
            size_hint: spec.size_hint.to_string(),
            installed: root
                .join(format!("vits-piper-{}", spec.name))
                .join(format!("{}.onnx", spec.name))
                .is_file(),
        })
        .collect())
}

/// 下载声音模型(后台线程):tts-models release tar.bz2 → 断点续传 →
/// 解压到 <data>/models/sherpa/vits-piper-<voice>/。
#[tauri::command]
pub fn media_tts_nn_voice_download(app: AppHandle, voice: String) -> Result<(), String> {
    let Some(spec) = SHERPA_VOICES.iter().find(|spec| spec.name == voice) else {
        return Err(format!("未知声音模型: {voice}"));
    };
    NN_DL_CANCEL.store(false, Ordering::SeqCst);
    let name = spec.name.to_string();
    std::thread::spawn(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let error = download_voice(&app, &name).err();
        let _ = app.emit(
            "media://tts-nn-download",
            NnDownload {
                target: name,
                downloaded: 0,
                total: 0,
                finished: true,
                error,
            },
        );
    });
    Ok(())
}

/// 声音模型下载管线。
fn download_voice(app: &AppHandle, voice: &str) -> Result<(), String> {
    let dir = voice_model_dir(app, voice)?;
    let onnx = dir.join(format!("{voice}.onnx"));
    if onnx.is_file() {
        return Ok(()); // 已下载
    }
    let dl_dir = downloads_dir(app)?;
    let archive = dl_dir.join(format!("vits-piper-{voice}.tar.bz2"));
    let urls = gh_urls(&format!(
        "k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-{voice}.tar.bz2"
    ));
    download_resumable(app, &urls, &archive, voice)?;
    let root = voice_model_root(app)?;
    extract_tar_bz2(&archive, &root, false, None)?;
    let _ = fs::remove_file(&archive);
    if !onnx.is_file() {
        return Err("解压后未找到声音模型文件".into());
    }
    Ok(())
}

/// 删除本地声音模型(整个 vits-piper-<voice> 目录),清理残留 tar.bz2/.part。
#[tauri::command]
pub fn media_tts_nn_voice_delete(app: AppHandle, voice: String) -> Result<(), String> {
    let Some(spec) = SHERPA_VOICES.iter().find(|spec| spec.name == voice) else {
        return Err(format!("未知声音模型: {voice}"));
    };
    let dir = voice_model_dir(&app, &voice)?;
    if !dir.is_dir() {
        return Err("声音模型不存在".into());
    }
    fs::remove_dir_all(&dir).map_err(|err| format!("删除失败: {err}"))?;
    let dl_dir = downloads_dir(&app).ok();
    if let Some(dl) = dl_dir {
        let _ = fs::remove_file(dl.join(format!("vits-piper-{}.tar.bz2", spec.name)));
        let _ = fs::remove_file(dl.join(format!("vits-piper-{}.tar.bz2.part", spec.name)));
    }
    Ok(())
}

/* ---------------- 合成 / 播放 / 保存 ---------------- */

/// 试听播放/合成句柄,供停止时 kill。
static SPEAK_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
static SPEAKING: AtomicBool = AtomicBool::new(false);

/// 试听被用户停止的哨兵错误;对外不算错误,结束事件不带它。
const STOPPED: &str = "已停止";

fn speak_child_cell() -> &'static Mutex<Option<Child>> {
    SPEAK_CHILD.get_or_init(|| Mutex::new(None))
}

/// 试听是否已被用户停止。
fn speak_stopped() -> bool {
    !SPEAKING.load(Ordering::SeqCst)
}

/// 停止神经网络试听(杀合成/播放进程,两阶段间不再推进)。
#[tauri::command]
pub fn media_tts_nn_speak_stop() {
    SPEAKING.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = speak_child_cell().lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 试听结束事件(media://tts-nn-speak-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NnSpeakDone {
    error: Option<String>,
}

/// 试听:sherpa 合成临时 wav → 播放至结束,结束事件 media://tts-nn-speak-done。
#[tauri::command]
pub fn media_tts_nn_speak(app: AppHandle, text: String, voice: String) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("文本为空".into());
    }
    if SPEAKING.swap(true, Ordering::SeqCst) {
        return Err("已有试听在播放".into());
    }
    std::thread::spawn(move || {
        let error = speak_and_play(&app, &trimmed, &voice)
            .err()
            .filter(|err| err != STOPPED);
        SPEAKING.store(false, Ordering::SeqCst);
        let _ = app.emit("media://tts-nn-speak-done", NnSpeakDone { error });
    });
    Ok(())
}

/// 试听管线:临时 wav 合成 + 播放,每阶段推进前检查停止标志。
fn speak_and_play(app: &AppHandle, text: &str, voice: &str) -> Result<(), String> {
    let dir = cache_dir(app)?;
    let wav = dir.join("tts-nn-preview.wav");
    let result = (|| {
        run_sherpa_tts(app, text, voice, &wav, true)?;
        if speak_stopped() {
            return Err(STOPPED.into());
        }
        play_wav(&wav)
    })();
    let _ = fs::remove_file(&wav);
    result
}

/// 组装 sherpa-offline-tts 合成参数;模型目录内可选文件(lexicon/dict/
/// espeak-data/number.fst)按存在性自适应传入。
fn build_sherpa_args(model_dir: &Path, voice: &str, out_wav: &Path, text: &str) -> Vec<String> {
    let mut args = vec![
        format!(
            "--vits-model={}",
            model_dir.join(format!("{voice}.onnx")).display()
        ),
        format!("--vits-tokens={}", model_dir.join("tokens.txt").display()),
    ];
    let lexicon = model_dir.join("lexicon.txt");
    if lexicon.is_file() {
        args.push(format!("--vits-lexicon={}", lexicon.display()));
    }
    let dict = model_dir.join("dict");
    if dict.is_dir() {
        args.push(format!("--vits-dict-dir={}", dict.display()));
    }
    let espeak = model_dir.join("espeak-ng-data");
    if espeak.is_dir() {
        args.push(format!("--vits-data-dir={}", espeak.display()));
    }
    let fst = model_dir.join("number.fst");
    if fst.is_file() {
        args.push(format!("--tts-rule-fsts={}", fst.display()));
    }
    args.push(format!("--output-filename={}", out_wav.display()));
    args.push(text.to_string());
    args
}

/// 运行 sherpa 合成。interruptible=true(试听)时句柄入槽、被停不视为错误;
/// false(保存)时同步跑完并检查退出码。
fn run_sherpa_tts(
    app: &AppHandle,
    text: &str,
    voice: &str,
    out_wav: &Path,
    interruptible: bool,
) -> Result<(), String> {
    let model_dir = voice_model_dir(app, voice)?;
    if !model_dir.join(format!("{voice}.onnx")).is_file() {
        return Err(format!("声音模型 {voice} 未下载"));
    }
    let Some(bin) = media_tts_nn_detect(app.clone()).path else {
        return Err("sherpa-onnx 未安装,请先安装运行时".into());
    };
    let mut cmd = Command::new(bin);
    cmd.args(build_sherpa_args(&model_dir, voice, out_wav, text));
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    if !interruptible {
        let out = cmd
            .output()
            .map_err(|err| format!("无法调用 sherpa-onnx: {err}"))?;
        if out.status.success() {
            return Ok(());
        }
        let msg = String::from_utf8_lossy(&out.stderr);
        let hint = msg.trim().lines().last().unwrap_or("合成失败");
        return Err(format!("语音合成失败: {hint}"));
    }
    // 试听:入槽轮询(锁外 sleep,不阻塞 stop 抢锁),spawn 前后检查停止标志
    if speak_stopped() {
        return Err(STOPPED.into());
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("无法调用 sherpa-onnx: {err}"))?;
    if speak_stopped() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(STOPPED.into());
    }
    if let Ok(mut guard) = speak_child_cell().lock() {
        *guard = Some(child);
    }
    wait_speak_child();
    Ok(())
}

/// 播放 wav 至结束(句柄入槽,可停;被停不算错误)。
fn play_wav(wav: &Path) -> Result<(), String> {
    if speak_stopped() {
        return Err(STOPPED.into());
    }
    let child = spawn_wav_player(wav)?;
    if let Ok(mut guard) = speak_child_cell().lock() {
        *guard = Some(child);
    }
    wait_speak_child();
    Ok(())
}

/// 起平台播放器进程:macOS afplay;Windows PowerShell SoundPlayer。
fn spawn_wav_player(wav: &Path) -> Result<Child, String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("afplay")
            .arg(wav)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("无法调用 afplay: {err}"))
    }
    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "(New-Object Media.SoundPlayer '{}').PlaySync()",
            wav.display()
        );
        Command::new("powershell")
            .args(["-NoProfile", "-c", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("无法调用播放器: {err}"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = wav;
        Err("当前平台不支持播放".into())
    }
}

/// 等待槽内子进程退出(被 stop 清槽也视为结束);sleep 在锁外,不阻塞 stop 抢锁。
fn wait_speak_child() {
    loop {
        let finished = match speak_child_cell().lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(c) => c.try_wait().ok().flatten().is_some(),
                None => true,
            },
            Err(_) => true,
        };
        if finished {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/* ---------------- 保存为文件 ---------------- */

/// 合成并保存(后台线程,结果经 media://tts-done 通知)。
/// .wav 直出;.m4a 经 ffmpeg 转码(AAC 64k)。
#[tauri::command]
pub fn media_tts_nn_save(
    app: AppHandle,
    text: String,
    voice: String,
    output: String,
) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("文本为空".into());
    }
    let out = output.trim().to_string();
    if out.is_empty() {
        return Err("保存路径为空".into());
    }
    std::thread::spawn(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let done = run_nn_save(&app, &trimmed, &voice, &out);
        let _ = app.emit("media://tts-done", done);
    });
    Ok(())
}

/// 保存管线:合成临时 wav → .m4a 时 ffmpeg 转码;失败清理目标残留。
fn run_nn_save(
    app: &AppHandle,
    text: &str,
    voice: &str,
    output: &str,
) -> super::media_tts_cmds::TtsDone {
    let fail = |error: String| super::media_tts_cmds::TtsDone {
        ok: false,
        path: None,
        error: Some(error),
    };
    let dir = match cache_dir(app) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    let wav = dir.join("tts-nn-save.wav");
    if let Err(err) = run_sherpa_tts(app, text, voice, &wav, false) {
        let _ = fs::remove_file(&wav);
        return fail(err);
    }
    let result = if output.ends_with(".m4a") {
        let Some(ffmpeg) = tool_path("ffmpeg") else {
            let _ = fs::remove_file(&wav);
            return fail("保存 M4A 需要 ffmpeg,请先在视频处理标签安装".into());
        };
        let out = Command::new(ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&wav)
            .args(["-c:a", "aac", "-b:a", "64k"])
            .arg(output)
            .output();
        let _ = fs::remove_file(&wav);
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(format!(
                "转码 M4A 失败: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(err) => Err(err.to_string()),
        }
    } else {
        fs::rename(&wav, output).map_err(|err| err.to_string())
    };
    match result {
        Ok(()) => super::media_tts_cmds::TtsDone {
            ok: true,
            path: Some(output.to_string()),
            error: None,
        },
        Err(err) => {
            let _ = fs::remove_file(output);
            fail(err)
        }
    }
}
