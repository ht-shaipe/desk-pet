//! 语音转文字(STT):whisper.cpp(brew 包 whisper-cpp,可执行文件 whisper-cli)+
//! ggml 模型按需下载(HuggingFace,支持 hf-mirror.com 镜像)。
//! 转写管线:ffmpeg 先转 16kHz 单声道 WAV(whisper 输入格式)→ whisper-cli 转写,
//! 进度经 media://transcribe-progress、结果经 media://transcribe-done 事件通知。

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use super::media_cmds::{brew_install_start, tool_path};

/* ---------------- whisper.cpp 检测与安装 ---------------- */

/// whisper.cpp 可执行文件名(brew 包 whisper-cpp 提供)。
const WHISPER_BIN: &str = "whisper-cli";

/// whisper-cli 可执行文件路径(未安装为 None)。
pub(crate) fn whisper_path() -> Option<PathBuf> {
    tool_path(WHISPER_BIN)
}

/// 检测 whisper.cpp 是否已安装,返回可执行文件路径。
/// async:检测结果由前端在挂载时并发拉取,统一避开主线程。
#[tauri::command]
pub async fn whisper_detect() -> Result<Option<String>, String> {
    Ok(whisper_path().map(|p| p.display().to_string()))
}

/// 安装成功后的验证描述:可执行文件路径。
fn whisper_installed_desc() -> Option<String> {
    whisper_path().map(|p| p.display().to_string())
}

/// 经 Homebrew 一键安装 whisper.cpp。
#[tauri::command]
pub fn whisper_install(app: AppHandle) -> Result<(), String> {
    brew_install_start(app, "whisper-cpp", whisper_installed_desc)
}

/* ---------------- ggml 模型管理 ---------------- */

/// 可下载的 ggml 模型档位。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SttModelSpec {
    /// 档位名(前端选择用):base / small / medium / turbo
    pub name: &'static str,
    /// 模型文件名
    pub file: &'static str,
    /// 大小提示
    pub size_hint: &'static str,
}

/// 内置模型档位:
/// - base/small:多语言经典档,体积小速度快,中文准确率一般;
/// - medium:1.5GB,准确率明显提升;
/// - turbo:large-v3-turbo Q5 量化(574MB),质量接近 large-v3、速度快于 small,
///   中文准确率与简体输出显著优于 base/small,作为推荐默认。
const STT_MODELS: &[SttModelSpec] = &[
    SttModelSpec {
        name: "base",
        file: "ggml-base.bin",
        size_hint: "147 MB",
    },
    SttModelSpec {
        name: "small",
        file: "ggml-small.bin",
        size_hint: "488 MB",
    },
    SttModelSpec {
        name: "turbo",
        file: "ggml-large-v3-turbo-q5_0.bin",
        size_hint: "574 MB",
    },
    SttModelSpec {
        name: "medium",
        file: "ggml-medium.bin",
        size_hint: "1.5 GB",
    },
];

/// 内置模型档位列表(前端选择下载用)。
#[tauri::command]
pub fn media_stt_model_specs() -> Vec<SttModelSpec> {
    STT_MODELS.to_vec()
}

/// 本地已下载模型信息。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SttLocalModel {
    /// 档位名(与 STT_MODELS 对齐;非内置文件回退为文件名)
    pub name: String,
    /// 文件大小(字节)
    pub size: u64,
    /// 模型文件完整路径
    pub path: String,
}

/// whisper ggml 模型存放目录:<data>/models/whisper。
fn stt_model_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("无法获取应用数据目录: {err}"))?
        .join("models")
        .join("whisper");
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建模型目录: {err}"))?;
    Ok(dir)
}

/// 列出本地已下载的 ggml 模型。
#[tauri::command]
pub fn media_stt_models(app: AppHandle) -> Result<Vec<SttLocalModel>, String> {
    let dir = stt_model_dir(&app)?;
    let mut models = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("ggml-") || !name.ends_with(".bin") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // 文件名映射回档位名,非内置档位用去扩展名的文件名
        let tier = STT_MODELS
            .iter()
            .find(|spec| spec.file == name)
            .map(|spec| spec.name.to_string())
            .unwrap_or_else(|| name.trim_end_matches(".bin").to_string());
        models.push(SttLocalModel {
            name: tier,
            size: meta.len(),
            path: path.display().to_string(),
        });
    }
    models.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(models)
}

/// 删除本地已下载的 ggml 模型(按档位名;非内置档位按 `{model}.bin` 解析),
/// 同时清理残留的 `.part` 临时文件。
#[tauri::command]
pub fn media_stt_model_delete(app: AppHandle, model: String) -> Result<(), String> {
    if model.trim().is_empty() {
        return Err("模型名为空".into());
    }
    let file = STT_MODELS
        .iter()
        .find(|spec| spec.name == model)
        .map(|spec| spec.file.to_string())
        .unwrap_or_else(|| format!("{model}.bin"));
    let dir = stt_model_dir(&app)?;
    let target = dir.join(&file);
    if !target.is_file() {
        return Err(format!("模型 {model} 不存在"));
    }
    fs::remove_file(&target).map_err(|err| format!("删除模型失败: {err}"))?;
    // 清理可能残留的下载临时文件
    let _ = fs::remove_file(dir.join(format!("{file}.part")));
    Ok(())
}

/// 模型下载进度事件(media://stt-model-download)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SttModelDownload {
    model: String,
    downloaded: u64,
    /// 总大小(字节),HEAD 未知时为 0(前端显示不确定进度)
    total: u64,
    finished: bool,
    error: Option<String>,
}

/// 模型下载取消标记。
static STT_MODEL_CANCEL: AtomicBool = AtomicBool::new(false);

/// 取消模型下载。
#[tauri::command]
pub fn media_stt_model_cancel() {
    STT_MODEL_CANCEL.store(true, Ordering::SeqCst);
}

/// 下载 ggml 模型(HuggingFace 直链,`.part` 临时文件 + 原子 rename,可取消)。
/// mirror=true 走 hf-mirror.com(国内网络)。
#[tauri::command]
pub fn media_stt_model_download(app: AppHandle, model: String, mirror: bool) -> Result<(), String> {
    let Some(spec) = STT_MODELS.iter().find(|spec| spec.name == model) else {
        return Err(format!("未知模型档位: {model}"));
    };
    STT_MODEL_CANCEL.store(false, Ordering::SeqCst);
    let file = spec.file.to_string();
    let tier = spec.name.to_string();
    std::thread::spawn(move || {
        // 大文件后台下载:降 utility 档
        let _ = deskpet_os::thread_qos::set_utility();
        let result = download_ggml(&app, &file, mirror);
        let error = result.err();
        let _ = app.emit(
            "media://stt-model-download",
            SttModelDownload {
                model: tier,
                downloaded: 0,
                total: 0,
                finished: true,
                error,
            },
        );
    });
    Ok(())
}

/// 单文件流式下载:HEAD 预取大小 → GET 流式写 `.part` → 原子 rename。
fn download_ggml(app: &AppHandle, file: &str, mirror: bool) -> Result<(), String> {
    use reqwest::blocking::Client;
    use reqwest::header::CONTENT_LENGTH;

    let dir = stt_model_dir(app)?;
    let target = dir.join(file);
    let part = dir.join(format!("{file}.part"));
    if target.is_file() {
        return Ok(()); // 已下载
    }
    let base = if mirror {
        "https://hf-mirror.com"
    } else {
        "https://huggingface.co"
    };
    let url = format!("{base}/ggerganov/whisper.cpp/resolve/main/{file}");
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| err.to_string())?;
    // HEAD 预取总大小(拿不到就 0,前端显示不确定进度)
    let total = client
        .head(&url)
        .send()
        .ok()
        .and_then(|resp| resp.headers().get(CONTENT_LENGTH).cloned())
        .and_then(|v| v.to_str().ok().and_then(|s| s.parse::<u64>().ok()))
        .unwrap_or(0);

    let emit = |downloaded: u64| {
        let _ = app.emit(
            "media://stt-model-download",
            SttModelDownload {
                model: file.to_string(),
                downloaded,
                total,
                finished: false,
                error: None,
            },
        );
    };
    emit(0);

    let resp = client
        .get(&url)
        .send()
        .map_err(|err| format!("下载失败: {err}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败: HTTP {}", resp.status()));
    }
    let mut reader = resp;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut f = fs::File::create(&part).map_err(|err| err.to_string())?;
    let mut last_emit = 0u64;
    loop {
        if STT_MODEL_CANCEL.load(Ordering::Relaxed) {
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
        // 进度节流:每 512KB 或首帧
        if downloaded - last_emit >= 512 * 1024 {
            last_emit = downloaded;
            emit(downloaded);
        }
    }
    drop(f);
    fs::rename(&part, &target).map_err(|err| err.to_string())?;
    emit(downloaded);
    Ok(())
}

/* ---------------- 转写 ---------------- */

/// 转写进度事件(media://transcribe-progress)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TranscribeProgress {
    /// prepare:ffmpeg 转 WAV;transcribe:whisper 推理
    phase: String,
    progress: f64,
}

/// 转写实时增量事件(media://transcribe-partial):
/// whisper-cli 每输出一段文本(一行)即转发,前端流式拼接预览。
#[derive(Serialize, Clone)]
struct TranscribePartial {
    line: String,
}

/// 转写结束事件(media://transcribe-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TranscribeDone {
    ok: bool,
    text: String,
    error: String,
}

/// 转写子进程句柄(ffmpeg 转码与 whisper 推理共用,供取消时 kill)。
static TRANSCRIBE_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
static TRANSCRIBE_CANCEL: AtomicBool = AtomicBool::new(false);

fn transcribe_child_cell() -> &'static Mutex<Option<Child>> {
    TRANSCRIBE_CHILD.get_or_init(|| Mutex::new(None))
}

/// 取消进行中的转写(kill 当前子进程)。
#[tauri::command]
pub fn media_transcribe_cancel() {
    TRANSCRIBE_CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut guard) = transcribe_child_cell().lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 中文转写默认初始提示:引导 whisper 输出简体中文(多语言模型默认偏繁体)。
const ZH_DEFAULT_PROMPT: &str = "以下是普通话的句子。";

/// 转写输入文件(音频或视频):ffmpeg 转 16k WAV → whisper-cli 推理。
/// lang: "auto" / "zh" / "en";model: base/small/turbo/medium(本地已下载);
/// prompt: 可选初始提示词(领域术语、简体引导;lang=zh 且未提供时注入默认简体引导)。
/// 解码固定 beam search(-bs 5),比贪心解码显著减少错字。
/// 结果文本经 media://transcribe-done 返回,进度经 media://transcribe-progress。
#[tauri::command]
pub fn media_transcribe(
    app: AppHandle,
    input: String,
    lang: String,
    model: String,
    prompt: Option<String>,
) -> Result<(), String> {
    let trimmed = input.trim().to_string();
    if trimmed.is_empty() {
        return Err("文件路径为空".into());
    }
    let whisper = whisper_path().ok_or("未找到 whisper-cli,请先安装 whisper.cpp")?;
    let Some(spec) = STT_MODELS.iter().find(|spec| spec.name == model) else {
        return Err(format!("未知模型档位: {model}"));
    };
    let model_path = stt_model_dir(&app)?.join(spec.file);
    if !model_path.is_file() {
        return Err(format!("模型 {} 尚未下载", spec.name));
    }
    if let Ok(guard) = transcribe_child_cell().lock()
        && guard.is_some()
    {
        return Err("已有转写任务在进行中".into());
    }
    TRANSCRIBE_CANCEL.store(false, Ordering::SeqCst);

    // 临时 WAV 落在 cache 目录,转写结束(含失败/取消)清理
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|err| format!("无法获取缓存目录: {err}"))?;
    fs::create_dir_all(&cache_dir).map_err(|err| err.to_string())?;
    let tmp_wav = cache_dir.join(format!("stt-{}.wav", std::process::id()));

    let lang_arg = if lang == "zh" || lang == "en" {
        lang
    } else {
        "auto".to_string()
    };
    // 初始提示:用户提供的优先;中文且未提供时注入默认简体引导
    let trimmed_prompt = prompt
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| {
            if lang_arg == "zh" {
                ZH_DEFAULT_PROMPT.to_string()
            } else {
                String::new()
            }
        });
    let model_file = model_path.display().to_string();
    std::thread::spawn(move || {
        let done = run_transcribe(
            &app,
            &whisper,
            &trimmed,
            &tmp_wav,
            &lang_arg,
            &model_file,
            &trimmed_prompt,
        );
        let _ = fs::remove_file(&tmp_wav);
        let _ = app.emit("media://transcribe-done", done);
    });
    Ok(())
}

/// 执行转写管线,返回结束事件 payload。
#[allow(clippy::too_many_arguments)]
fn run_transcribe(
    app: &AppHandle,
    whisper: &Path,
    input: &str,
    tmp_wav: &Path,
    lang: &str,
    model_file: &str,
    prompt: &str,
) -> TranscribeDone {
    // 阶段一:准备 16k WAV(取消经由 TRANSCRIBE_CHILD 由 run_ffmpeg_to_wav 处理)
    let _ = app.emit(
        "media://transcribe-progress",
        TranscribeProgress {
            phase: "prepare".into(),
            progress: 0.0,
        },
    );
    if let Err(err) = run_ffmpeg_to_wav(input, tmp_wav) {
        TRANSCRIBE_CANCEL.store(false, Ordering::SeqCst);
        let cancelled = err == "已取消";
        return TranscribeDone {
            ok: false,
            text: String::new(),
            error: if cancelled { "已取消".into() } else { err },
        };
    }
    // 阶段二:whisper 推理(beam search 减少错字;prompt 引导术语与简体输出)
    let _ = app.emit(
        "media://transcribe-progress",
        TranscribeProgress {
            phase: "transcribe".into(),
            progress: 0.0,
        },
    );
    let mut cmd = Command::new(whisper);
    cmd.args([
        "-m",
        model_file,
        "-f",
        &tmp_wav.display().to_string(),
        "-l",
        lang,
        "-nt",
        "-np",
        "-pp",
        "-bs",
        "5",
    ]);
    if !prompt.is_empty() {
        cmd.arg("--prompt").arg(prompt);
    }
    cmd.stderr(Stdio::piped());
    // Unix 下 stdout 接伪终端:管道场景 whisper-cli 的 stdio 是全缓冲,
    // 全部文本要等进程退出才 flush;PTY 让其行缓冲,每完成一段推理即读到。
    #[cfg(unix)]
    let (mut child, stdout_reader) = match spawn_stdout_pty(&mut cmd) {
        Ok(v) => v,
        Err(err) => {
            return TranscribeDone {
                ok: false,
                text: String::new(),
                error: err,
            };
        }
    };
    #[cfg(not(unix))]
    let (mut child, stdout_reader) = {
        cmd.stdout(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                return TranscribeDone {
                    ok: false,
                    text: String::new(),
                    error: format!("启动 whisper-cli 失败: {err}"),
                };
            }
        };
        let stdout = child.stdout.take();
        (child, stdout.map(BufReader::new))
    };
    // Unix PTY:slave fd 的所有权在 Command 的 Stdio 内,spawn 后必须立即释放;
    // 父进程若持有 slave,macOS 上 master 永远等不到 EOF(EIO),转写结束判定死锁
    // (症状:文本已输出、whisper 已退出,但读取循环永久阻塞,界面卡在"转写中")。
    // 实测:drop 前 read 永久阻塞;drop 后子进程退出即收到 EOF,13 秒死锁 → 1.3 秒完成。
    drop(cmd);
    let stderr = child.stderr.take();
    if let Err(err) = transcribe_child_cell()
        .lock()
        .map(|mut guard| *guard = Some(child))
    {
        return TranscribeDone {
            ok: false,
            text: String::new(),
            error: err.to_string(),
        };
    }
    // whisper -pp 的 "progress = N%" 走 stderr,逐行解析转发
    if let Some(err) = stderr {
        let app2 = app.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Some(rest) = line.trim().strip_prefix("progress = ")
                    && let Ok(pct) = rest.trim_end_matches('%').trim().parse::<f64>()
                {
                    let _ = app2.emit(
                        "media://transcribe-progress",
                        TranscribeProgress {
                            phase: "transcribe".into(),
                            progress: (pct / 100.0).min(1.0),
                        },
                    );
                }
            }
        });
    }
    let mut text = String::new();
    if let Some(reader) = stdout_reader {
        // 逐行读取:whisper 每完成一段推理输出一行文本,
        // 实时转发增量事件,前端边转写边显示已识别内容
        let app2 = app.clone();
        for line in reader.lines().map_while(Result::ok) {
            text.push_str(&line);
            text.push('\n');
            let _ = app2.emit(
                "media://transcribe-partial",
                TranscribePartial {
                    line: format!("{line}\n"),
                },
            );
        }
    }
    let cancelled = TRANSCRIBE_CANCEL.load(Ordering::SeqCst);
    let status = transcribe_child_cell()
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .and_then(|mut child| child.wait().ok());
    TRANSCRIBE_CANCEL.store(false, Ordering::SeqCst);
    let ok = matches!(&status, Some(s) if s.success()) && !text.trim().is_empty();
    if ok {
        TranscribeDone {
            ok: true,
            text: text.trim().to_string(),
            error: String::new(),
        }
    } else if cancelled {
        TranscribeDone {
            ok: false,
            text: String::new(),
            error: "已取消".into(),
        }
    } else {
        TranscribeDone {
            ok: false,
            text: String::new(),
            error: "转写失败,请确认模型与输入文件".into(),
        }
    }
}

/// Unix:为 whisper-cli 的 stdout 分配伪终端(PTY)。
/// 管道场景 stdio 是全缓冲,全部文本要等进程退出才 flush,实时预览失效;
/// PTY 让子进程 stdio 行缓冲,每完成一段推理即可读到一行。
/// macOS 上子进程退出后 master 读到 EIO,属正常 EOF,读取循环自然结束。
#[cfg(unix)]
fn spawn_stdout_pty(
    cmd: &mut Command,
) -> Result<(std::process::Child, Option<BufReader<std::fs::File>>), String> {
    use std::fs::File;
    use std::os::fd::FromRawFd;
    let mut master: i32 = -1;
    let mut slave: i32 = -1;
    // SAFETY: openpty 仅写两个 int 出参,失败返回非 0
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0
    {
        return Err("无法创建伪终端".into());
    }
    // slave 归子进程,master 留给本进程读取
    let slave_stdio = unsafe { Stdio::from_raw_fd(slave) };
    cmd.stdout(slave_stdio);
    match cmd.spawn() {
        Ok(child) => Ok((
            child,
            Some(BufReader::new(unsafe { File::from_raw_fd(master) })),
        )),
        Err(err) => {
            // SAFETY: master 由本函数创建,spawn 失败路径关闭防泄漏
            unsafe { libc::close(master) };
            Err(format!("启动 whisper-cli 失败: {err}"))
        }
    }
}

/// ffmpeg 转 16k WAV,子进程句柄入转写槽以支持取消。
fn run_ffmpeg_to_wav(input: &str, output: &Path) -> Result<(), String> {
    let ffmpeg = tool_path("ffmpeg").ok_or("未找到 ffmpeg,请先在视频处理标签安装")?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        input,
        "-ar",
        "16000",
        "-ac",
        "1",
        "-c:a",
        "pcm_s16le",
    ])
    .arg(output)
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| err.to_string())?;
    let stderr = child.stderr.take();
    if let Err(err) = transcribe_child_cell()
        .lock()
        .map(|mut guard| *guard = Some(child))
    {
        return Err(err.to_string());
    }
    let mut err_text = String::new();
    if let Some(err) = stderr {
        let _ = BufReader::new(err).read_to_string(&mut err_text);
    }
    let cancelled = TRANSCRIBE_CANCEL.load(Ordering::SeqCst);
    let status = transcribe_child_cell()
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .and_then(|mut child| child.wait().ok());
    if matches!(&status, Some(s) if s.success()) {
        return Ok(());
    }
    if cancelled {
        return Err("已取消".into());
    }
    Err(format!(
        "音频准备失败: {}",
        err_text.trim().lines().last().unwrap_or("ffmpeg 失败")
    ))
}
