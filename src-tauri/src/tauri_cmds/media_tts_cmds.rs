//! 文字转语音(TTS):macOS 系统自带 say(合成)/afplay(播放),零模型零下载。
//! 声音列表解析 `say -v '?'`;试听 = 临时 AIFF + afplay(可停);
//! 保存 = say 生成 AIFF,ffmpeg 可用时转 M4A(AAC)后删除中间产物。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use super::media_cmds::tool_path;

/* ---------------- 声音列表 ---------------- */

/// 一个系统 TTS 声音。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TtsVoice {
    /// say -v 参数用的声音名(可含空格)
    pub name: String,
    /// BCP-47 语言标签(zh_CN / en_US / ...),解析失败为空
    pub locale: String,
}

/// 列出系统 TTS 声音(解析 `say -v '?'`)。
/// async:say 枚举声音需秒级,须避开主线程(同步命令会冻结 UI)。
#[tauri::command]
pub async fn media_tts_voices() -> Result<Vec<TtsVoice>, String> {
    #[cfg(not(target_os = "macos"))]
    {
        return Err("当前平台不支持系统语音合成".into());
    }
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("say")
            .arg("-v")
            .arg("?")
            .output()
            .map_err(|err| format!("无法调用 say: {err}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut voices = Vec::new();
        for line in text.lines() {
            if let Some(voice) = parse_voice_line(line) {
                voices.push(voice);
            }
        }
        Ok(voices)
    }
}

/// 解析 `say -v '?'` 输出行:`名称(可含空格)   locale   # 示例语句`。
/// 名字与 locale 之间、locale 与 # 之间均为不定长空白;部分老声音无 locale。
#[cfg(target_os = "macos")]
fn parse_voice_line(line: &str) -> Option<TtsVoice> {
    let left = line.split('#').next()?.trim_end();
    if left.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = left.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    // 尾部 token 是 locale(xx_XX / xx-XX / xx),前面 join 为声音名
    let last = tokens[tokens.len() - 1];
    let is_locale = last.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && last
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let (name, locale) = if is_locale {
        (tokens[..tokens.len() - 1].join(" "), last.to_string())
    } else {
        (left.to_string(), String::new())
    };
    if name.is_empty() {
        return None;
    }
    Some(TtsVoice { name, locale })
}

/* ---------------- 试听(say + afplay) ---------------- */

/// 试听播放/合成句柄,供停止时 kill。
static SPEAK_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
static SPEAKING: AtomicBool = AtomicBool::new(false);

/// 试听被用户停止的哨兵错误;对外不算错误,结束事件不带它。
#[cfg(target_os = "macos")]
const STOPPED: &str = "已停止";

fn speak_child_cell() -> &'static Mutex<Option<Child>> {
    SPEAK_CHILD.get_or_init(|| Mutex::new(None))
}

/// 试听是否已被用户停止(stop 会立即置 false,各阶段推进前检查)。
#[cfg(target_os = "macos")]
fn speak_stopped() -> bool {
    !SPEAKING.load(Ordering::SeqCst)
}

/// 试听结束事件(media://tts-speak-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SpeakDone {
    error: Option<String>,
}

/// 停止试听。
#[tauri::command]
pub fn media_tts_speak_stop() {
    SPEAKING.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = speak_child_cell().lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 试听:say 合成临时 AIFF → afplay 播放至结束,结束事件 media://tts-speak-done。
#[tauri::command]
pub fn media_tts_speak(app: AppHandle, text: String, voice: String) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, text, voice);
        return Err("当前平台不支持系统语音合成".into());
    }
    #[cfg(target_os = "macos")]
    {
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
                // 用户主动停止不算错误,前端只复位播放态
                .filter(|err| err != STOPPED);
            SPEAKING.store(false, Ordering::SeqCst);
            let _ = app.emit("media://tts-speak-done", SpeakDone { error });
        });
        Ok(())
    }
}

/// 试听管线:临时 AIFF 合成 + afplay 播放,任一环节报错即返回。
/// 每阶段推进前检查停止标志:合成被停后不再进入播放(避免播出半成品)。
#[cfg(target_os = "macos")]
fn speak_and_play(app: &AppHandle, text: &str, voice: &str) -> Result<(), String> {
    let dir = cache_dir(app)?;
    let aiff = dir.join("tts-preview.aiff");
    let result = (|| {
        run_say(text, voice, &aiff, true)?;
        if speak_stopped() {
            return Err(STOPPED.into());
        }
        run_afplay(&aiff)
    })();
    let _ = fs::remove_file(&aiff);
    result
}

/* ---------------- 保存为文件 ---------------- */

/// 保存结束事件(media://tts-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TtsDone {
    pub ok: bool,
    pub path: Option<String>,
    pub error: Option<String>,
}

/// 合成并保存到指定文件(后台线程,结果经 media://tts-done 通知)。
/// 输出扩展名:.m4a 需 ffmpeg 转码(AAC 64k);.aiff 直出。
#[tauri::command]
pub fn media_tts_save(
    app: AppHandle,
    text: String,
    voice: String,
    output: String,
) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, text, voice, output);
        return Err("当前平台不支持系统语音合成".into());
    }
    #[cfg(target_os = "macos")]
    {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return Err("文本为空".into());
        }
        let out = output.trim().to_string();
        if out.is_empty() {
            return Err("保存路径为空".into());
        }
        std::thread::spawn(move || {
            let done = run_tts_save(&app, &trimmed, &voice, &out);
            let _ = app.emit("media://tts-done", done);
        });
        Ok(())
    }
}

/// 合成保存管线:AIFF 中间产物 → .m4a 时经 ffmpeg 转码;失败清理目标残留。
#[cfg(target_os = "macos")]
fn run_tts_save(app: &AppHandle, text: &str, voice: &str, output: &str) -> TtsDone {
    let fail = |error: String| TtsDone {
        ok: false,
        path: None,
        error: Some(error),
    };
    let dir = match cache_dir(app) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    let aiff = dir.join("tts-save.aiff");
    if let Err(err) = run_say(text, voice, &aiff, false) {
        let _ = fs::remove_file(&aiff);
        return fail(err);
    }
    let result = if output.ends_with(".m4a") {
        let Some(ffmpeg) = tool_path("ffmpeg") else {
            let _ = fs::remove_file(&aiff);
            return fail("保存 M4A 需要 ffmpeg,请先在视频处理标签安装".into());
        };
        let out = Command::new(ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&aiff)
            .args(["-c:a", "aac", "-b:a", "64k"])
            .arg(output)
            .output();
        let _ = fs::remove_file(&aiff);
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(format!(
                "转码 M4A 失败: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(err) => Err(err.to_string()),
        }
    } else {
        fs::rename(&aiff, output).map_err(|err| err.to_string())
    };
    match result {
        Ok(()) => TtsDone {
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

/* ---------------- 子进程执行 ---------------- */

/// say 合成到 AIFF(voice 为空用系统默认声音)。
/// interruptible=true(试听)时句柄入槽、不判定退出码(被 stop 杀掉属正常);
/// false(保存)时同步跑完并检查退出码。
#[cfg(target_os = "macos")]
fn run_say(text: &str, voice: &str, output: &Path, interruptible: bool) -> Result<(), String> {
    let mut cmd = Command::new("say");
    cmd.arg("-o").arg(output);
    if !voice.trim().is_empty() {
        cmd.arg("-v").arg(voice.trim());
    }
    cmd.arg(text);
    if !interruptible {
        let out = cmd.output().map_err(|err| format!("无法调用 say: {err}"))?;
        if out.status.success() {
            return Ok(());
        }
        let msg = String::from_utf8_lossy(&out.stderr);
        let hint = msg.trim().lines().last().unwrap_or("say 失败");
        return Err(format!("语音合成失败: {hint}"));
    }
    // 试听:入槽轮询(锁外 sleep,不阻塞 stop 抢锁),stop 杀掉后立即返回。
    // spawn 前后都检查停止标志,堵住「stop 落在入槽前」的空窗。
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    if speak_stopped() {
        return Err(STOPPED.into());
    }
    let mut child = cmd.spawn().map_err(|err| format!("无法调用 say: {err}"))?;
    if speak_stopped() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(STOPPED.into());
    }
    if let Ok(mut guard) = speak_child_cell().lock() {
        *guard = Some(child);
    }
    wait_speak_child(Duration::from_millis(50));
    Ok(())
}

/// afplay 播放音频文件至结束(句柄入槽,stop 可停;被停不算错误)。
#[cfg(target_os = "macos")]
fn run_afplay(audio: &Path) -> Result<(), String> {
    // 播放前的最后检查:stop 已发生则不再起 afplay(否则无人再能停它)
    if speak_stopped() {
        return Err(STOPPED.into());
    }
    let child = Command::new("afplay")
        .arg(audio)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("无法调用 afplay: {err}"))?;
    if let Ok(mut guard) = speak_child_cell().lock() {
        *guard = Some(child);
    }
    wait_speak_child(Duration::from_millis(80));
    Ok(())
}

/// 等待槽内子进程退出(被 stop 清槽也视为结束);sleep 在锁外,不阻塞 stop 抢锁。
#[cfg(target_os = "macos")]
fn wait_speak_child(interval: Duration) {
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
        std::thread::sleep(interval);
    }
}

/// 应用缓存目录(不存在则创建)。
#[cfg(target_os = "macos")]
fn cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|err| format!("无法获取缓存目录: {err}"))?;
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建缓存目录: {err}"))?;
    Ok(dir)
}
