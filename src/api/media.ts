import { invoke } from "@tauri-apps/api/core";
import type {
  FfmpegStatus,
  MediaAudioProbe,
  MediaSttLocalModel,
  MediaSttModelSpec,
  MediaTtsEdgeVoice,
  MediaTtsVoice,
} from "@/types";

/** 检测 ffmpeg 环境：安装与否、可执行文件路径、版本描述 */
export const ffmpegDetect = () => invoke<FfmpegStatus>("ffmpeg_detect");

/** 经 Homebrew 一键安装 ffmpeg，日志与结果经 media:// 事件通知 */
export const ffmpegInstall = () => invoke<void>("ffmpeg_install");

/** 探测视频文件第一条音轨（编码 / 时长 / 码率） */
export const mediaProbeAudio = (input: string) =>
  invoke<MediaAudioProbe>("media_probe_audio", { input });

/** 提取视频音轨：mode = copy | mp3 | wav，进度经 media:// 事件通知 */
export const mediaExtractAudio = (input: string, mode: string, output: string, totalUs: number) =>
  invoke<void>("media_extract_audio", { input, mode, output, totalUs });

/** 取消进行中的音轨提取 */
export const mediaExtractCancel = () => invoke<void>("media_extract_cancel");

/** 在访达/资源管理器中显示文件 */
export const mediaReveal = (path: string) => invoke<void>("media_reveal", { path });

/* ---------- 语音转文字（whisper.cpp） ---------- */

/** 检测 whisper.cpp 是否已安装，返回 whisper-cli 可执行文件路径 */
export const whisperDetect = () => invoke<string | null>("whisper_detect");

/** 经 Homebrew 一键安装 whisper.cpp（brew 包 whisper-cpp） */
export const whisperInstall = () => invoke<void>("whisper_install");

/** 内置可下载的 ggml 模型档位（base / small） */
export const mediaSttModelSpecs = () => invoke<MediaSttModelSpec[]>("media_stt_model_specs");

/** 列出本地已下载的 ggml 模型 */
export const mediaSttModels = () => invoke<MediaSttLocalModel[]>("media_stt_models");

/** 下载 ggml 模型（mirror=true 走 hf-mirror.com 国内镜像），进度经事件通知 */
export const mediaSttModelDownload = (model: string, mirror: boolean) =>
  invoke<void>("media_stt_model_download", { model, mirror });

/** 取消模型下载 */
export const mediaSttModelCancel = () => invoke<void>("media_stt_model_cancel");

/** 删除本地已下载的 ggml 模型（同时清理残留的 .part 临时文件） */
export const mediaSttModelDelete = (model: string) => invoke<void>("media_stt_model_delete", { model });

/** 转写输入文件（音频/视频）：lang = auto | zh | en，model = base | small | turbo | medium；prompt 为可选识别提示词 */
export const mediaTranscribe = (input: string, lang: string, model: string, prompt?: string) =>
  invoke<void>("media_transcribe", { input, lang, model, prompt });

/** 取消进行中的转写 */
export const mediaTranscribeCancel = () => invoke<void>("media_transcribe_cancel");

/* ---------- 文字转语音（macOS say） ---------- */

/** 列出系统 TTS 声音 */
export const mediaTtsVoices = () => invoke<MediaTtsVoice[]>("media_tts_voices");

/** 试听：合成临时 AIFF 并播放，结束经 media://tts-speak-done 通知 */
export const mediaTtsSpeak = (text: string, voice: string) =>
  invoke<void>("media_tts_speak", { text, voice });

/** 停止试听 */
export const mediaTtsSpeakStop = () => invoke<void>("media_tts_speak_stop");

/** 合成并保存（.m4a 需 ffmpeg 转码；.aiff 直出），结束经 media://tts-done 通知 */
export const mediaTtsSave = (text: string, voice: string, output: string) =>
  invoke<void>("media_tts_save", { text, voice, output });

/* ---------- 文字转语音（微软在线神经声音 Edge TTS） ---------- */

/** 预置微软在线声音列表（静态，无需网络） */
export const mediaTtsEdgeVoices = () => invoke<MediaTtsEdgeVoice[]>("media_tts_edge_voices");

/** 在线试听：合成后播放，结束经 media://tts-edge-speak-done 通知；speed 语速 1.0 为常速 */
export const mediaTtsEdgeSpeak = (text: string, voice: string, speed: number) =>
  invoke<void>("media_tts_edge_speak", { text, voice, speed });

/** 停止在线试听 */
export const mediaTtsEdgeSpeakStop = () => invoke<void>("media_tts_edge_speak_stop");

/** 在线合成并保存（.mp3 直出；.m4a/.wav 需 ffmpeg 转码），结束经 media://tts-done 通知；speed 语速 1.0 为常速 */
export const mediaTtsEdgeSave = (text: string, voice: string, output: string, speed: number) =>
  invoke<void>("media_tts_edge_save", { text, voice, output, speed });
