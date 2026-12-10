<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { CircleCheck, Delete, FolderOpened, Headset, Microphone, VideoPlay, VideoPause } from "@element-plus/icons-vue";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { copyToClipboard } from "@/api/clipboard";
import {
  ffmpegDetect,
  mediaReveal,
  mediaSttModelCancel,
  mediaSttModelDelete,
  mediaSttModelDownload,
  mediaSttModels,
  mediaSttModelSpecs,
  mediaTranscribe,
  mediaTranscribeCancel,
  mediaTtsNnCancel,
  mediaTtsNnDetect,
  mediaTtsNnInstall,
  mediaTtsNnSave,
  mediaTtsNnSpeak,
  mediaTtsNnSpeakStop,
  mediaTtsNnVoiceDelete,
  mediaTtsNnVoiceDownload,
  mediaTtsNnVoices,
  mediaTtsSave,
  mediaTtsSpeak,
  mediaTtsSpeakStop,
  mediaTtsVoices,
  whisperDetect,
  whisperInstall,
} from "@/api/media";
import type {
  MediaSttLocalModel,
  MediaSttModelSpec,
  MediaTtsNnVoice,
  MediaTtsVoice,
} from "@/types";

/** 安装日志最大保留行数，防止长安装刷爆内存 */
const INSTALL_LOG_LIMIT = 500;

const { t } = useI18n();

/* ---------- 左侧标签:语音转文字 / 文字转语音 ---------- */

const activeSection = ref<"stt" | "tts">("stt");

/** 左侧标签项(与下方 activeSection 对应) */
const sections = computed(() => [
  { key: "stt" as const, label: t("media.stt.title"), icon: Microphone },
  { key: "tts" as const, label: t("media.tts.title"), icon: Headset },
]);

/* ---------- whisper-cli 环境(检测 / 安装 / 日志) ---------- */

const whisperPath = ref<string | null>(null);
const whisperDetecting = ref(true);
const installing = ref(false);
const installError = ref<string | null>(null);
const installLogs = ref<string[]>([]);
const logBox = ref<HTMLElement | null>(null);

function pushLog(line: string) {
  installLogs.value.push(line);
  if (installLogs.value.length > INSTALL_LOG_LIMIT) {
    installLogs.value.splice(0, installLogs.value.length - INSTALL_LOG_LIMIT);
  }
  requestAnimationFrame(() => {
    logBox.value?.scrollTo({ top: logBox.value.scrollHeight });
  });
}

/** 发起 brew 安装 whisper.cpp;日志与结果经 media:// 事件通知 */
async function startInstall() {
  if (installing.value) return;
  installing.value = true;
  installLogs.value = [];
  installError.value = null;
  try {
    await whisperInstall();
  } catch (e) {
    installing.value = false;
    installError.value = String(e);
  }
}

/** ffmpeg 是否可用(TTS 保存 .m4a 需要) */
const ffmpegInstalled = ref(false);

/* ---------- 语音转文字（STT） ---------- */

const sttSpecs = ref<MediaSttModelSpec[]>([]);
const localModels = ref<MediaSttLocalModel[]>([]);
const modelLoaded = ref(false);

const useMirror = ref(true);
const downloading = ref(false);
const downloadBytes = ref(0);
const downloadTotal = ref(0);
const downloadError = ref<string | null>(null);

const sttInput = ref("");
const sttInputName = computed(() => sttInput.value.split(/[\\/]/).pop() || "");
const sttLang = ref<"auto" | "zh" | "en">("auto");
const sttModel = ref("turbo");
const sttPrompt = ref("");
const transcribing = ref(false);
const transcribePhase = ref<"prepare" | "transcribe">("prepare");
const transcribeProgress = ref(0);
const transcribeError = ref<string | null>(null);
/** 转写中实时累计的已识别文本(流式预览),完成后由最终结果替代 */
const sttPartial = ref("");
const sttResult = ref("");

const hasLocalModel = (name: string) => localModels.value.some((m) => m.name === name);
/** 当前选中档位对应的本地已下载模型(未下载为 null) */
const currentLocalModel = computed(
  () => localModels.value.find((m) => m.name === sttModel.value) ?? null,
);
const sttModelReady = computed(() => hasLocalModel(sttModel.value));
const sttModelSpec = computed(() => sttSpecs.value.find((s) => s.name === sttModel.value) ?? null);
const canTranscribe = computed(
  () =>
    !!whisperPath.value &&
    sttModelReady.value &&
    !!sttInput.value &&
    !transcribing.value &&
    !downloading.value,
);

async function refreshModels() {
  try {
    const [specs, models] = await Promise.all([mediaSttModelSpecs(), mediaSttModels()]);
    sttSpecs.value = specs;
    localModels.value = models;
    // 选中档位未下载时,回退到本地已有的第一个;本地没有则保持默认引导下载
    if (!hasLocalModel(sttModel.value) && models.length > 0) {
      sttModel.value = models[0]?.name ?? sttModel.value;
    }
  } catch {
    // 列表失败不阻塞界面,下载/转写时报错
  } finally {
    modelLoaded.value = true;
  }
}

function fmtBytes(bytes: number): string {
  if (bytes <= 0) return "";
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
  if (bytes >= 1024 * 1024) return `${Math.round(bytes / 1024 / 1024)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

async function chooseSttInput() {
  const picked = await openDialog({
    multiple: false,
    directory: false,
    title: t("media.stt.chooseFile"),
    filters: [
      {
        name: t("media.stt.mediaFiles"),
        extensions: ["mp4", "mov", "mkv", "avi", "webm", "m4v", "mp3", "m4a", "wav", "aac", "flac", "ogg", "wma", "aiff"],
      },
    ],
  });
  if (typeof picked !== "string" || !picked) return;
  sttInput.value = picked;
  transcribeError.value = null;
  sttResult.value = "";
}

async function startDownload() {
  if (downloading.value) return;
  downloading.value = true;
  downloadBytes.value = 0;
  downloadTotal.value = 0;
  downloadError.value = null;
  try {
    await mediaSttModelDownload(sttModel.value, useMirror.value);
  } catch (e) {
    downloading.value = false;
    downloadError.value = String(e);
  }
}

/** 正在删除的模型档位名（按钮 loading 用） */
const deletingModel = ref("");

/** 删除本地模型：二次确认后删文件并刷新列表 */
async function deleteModel(model: MediaSttLocalModel) {
  if (deletingModel.value || downloading.value || transcribing.value) return;
  try {
    await ElMessageBox.confirm(
      t("media.stt.deleteModelConfirm", { name: model.name, path: model.path }),
      t("media.stt.deleteModel"),
      { type: "warning", confirmButtonText: t("media.stt.deleteModel"), cancelButtonText: t("media.cancel") },
    );
  } catch {
    return; // 用户取消
  }
  deletingModel.value = model.name;
  try {
    await mediaSttModelDelete(model.name);
    ElMessage.success(t("media.stt.modelDeleted", { name: model.name }));
    await refreshModels();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    deletingModel.value = "";
  }
}

async function startTranscribe() {
  if (!canTranscribe.value) return;
  transcribing.value = true;
  transcribePhase.value = "prepare";
  transcribeProgress.value = 0;
  transcribeError.value = null;
  sttPartial.value = "";
  sttResult.value = "";
  try {
    await mediaTranscribe(sttInput.value, sttLang.value, sttModel.value, sttPrompt.value.trim() || undefined);
  } catch (e) {
    transcribing.value = false;
    transcribeError.value = String(e);
  }
}

async function copyResult() {
  if (!sttResult.value) return;
  try {
    await copyToClipboard(sttResult.value);
    ElMessage.success(t("media.stt.copied"));
  } catch {
    // 复制失败静默
  }
}

/* ---------- 文字转语音（TTS） ---------- */

const ttsText = ref("");
const voices = ref<MediaTtsVoice[]>([]);
const voiceFilter = ref<"all" | "zh" | "en">("zh");
const selectedVoice = ref("");

const filteredVoices = computed(() => {
  if (voiceFilter.value === "zh") {
    return voices.value.filter((v) => v.locale.toLowerCase().startsWith("zh"));
  }
  if (voiceFilter.value === "en") {
    return voices.value.filter((v) => v.locale.toLowerCase().startsWith("en"));
  }
  return voices.value;
});

const speaking = ref(false);
const ttsSaving = ref(false);
const ttsError = ref<string | null>(null);
const ttsDonePath = ref("");

/** 发起试听/保存的输入条件;与播放态无关,试听中仍可点「停止」 */
const canSpeak = computed(() => {
  if (!ttsText.value.trim() || ttsSaving.value) return false;
  if (ttsEngine.value === "neural") {
    return !!nnCurrentVoice.value?.installed;
  }
  return !!selectedVoice.value;
});

/* ---------- 神经网络 TTS(sherpa-onnx):运行时 + 声音模型 ---------- */

/** 合成引擎:system(macOS say)/ neural(sherpa-onnx) */
const ttsEngine = ref<"system" | "neural">("system");

// 运行时(sherpa-onnx 合成 CLI)
const nnInstalled = ref(false);
const nnPath = ref<string | null>(null);
const nnInstalling = ref(false);
const nnInstallError = ref<string | null>(null);
const nnInstallLogs = ref<string[]>([]);
const nnLogBox = ref<HTMLElement | null>(null);
const nnRtBytes = ref(0);
const nnRtTotal = ref(0);

// 声音模型(piper vits)
const nnVoices = ref<MediaTtsNnVoice[]>([]);
const nnVoice = ref("");
const nnDownloading = ref(false);
const nnDownloadBytes = ref(0);
const nnDownloadTotal = ref(0);
const nnDownloadError = ref<string | null>(null);

const nnCurrentVoice = computed(() => nnVoices.value.find((v) => v.name === nnVoice.value));

function pushNnLog(line: string) {
  nnInstallLogs.value.push(line);
  if (nnInstallLogs.value.length > INSTALL_LOG_LIMIT) {
    nnInstallLogs.value.splice(0, nnInstallLogs.value.length - INSTALL_LOG_LIMIT);
  }
  requestAnimationFrame(() => {
    nnLogBox.value?.scrollTo({ top: nnLogBox.value.scrollHeight });
  });
}

async function refreshNnVoices() {
  try {
    const list = await mediaTtsNnVoices();
    nnVoices.value = list;
    if (!nnVoice.value || !list.some((v) => v.name === nnVoice.value)) {
      const zh = list.find((v) => v.lang === "zh");
      nnVoice.value = zh?.name ?? (list[0]?.name ?? "");
    }
  } catch {
    // 列表失败按无模型处理,不阻断系统引擎使用
  }
}

async function startNnInstall() {
  nnInstalling.value = true;
  nnInstallError.value = null;
  nnInstallLogs.value = [];
  nnRtBytes.value = 0;
  nnRtTotal.value = 0;
  try {
    await mediaTtsNnInstall();
  } catch (e) {
    nnInstalling.value = false;
    nnInstallError.value = String(e);
  }
}

async function downloadNnVoice() {
  if (!nnVoice.value) return;
  nnDownloading.value = true;
  nnDownloadError.value = null;
  nnDownloadBytes.value = 0;
  nnDownloadTotal.value = 0;
  try {
    await mediaTtsNnVoiceDownload(nnVoice.value);
  } catch (e) {
    nnDownloading.value = false;
    nnDownloadError.value = String(e);
  }
}

async function deleteNnVoice() {
  const current = nnCurrentVoice.value;
  if (!current) return;
  try {
    await ElMessageBox.confirm(t("media.tts.nnDeleteConfirm", { name: current.label }), {
      type: "warning",
    });
  } catch {
    return;
  }
  try {
    await mediaTtsNnVoiceDelete(current.name);
    ElMessage.success(t("media.tts.nnDeleted", { name: current.label }));
    await refreshNnVoices();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function loadVoices() {
  try {
    const list = await mediaTtsVoices();
    voices.value = list;
    if (!selectedVoice.value) {
      const zh = list.find((v) => v.locale.toLowerCase().startsWith("zh"));
      selectedVoice.value = zh?.name ?? (list[0]?.name ?? "");
    }
  } catch (e) {
    ttsError.value = String(e);
  }
}

async function toggleSpeak() {
  if (speaking.value) {
    if (ttsEngine.value === "neural") {
      mediaTtsNnSpeakStop();
    } else {
      mediaTtsSpeakStop();
    }
    return;
  }
  if (!canSpeak.value) return;
  ttsError.value = null;
  // 先置播放态再 invoke:speak-done 事件可能在 invoke resolve 之后立即到达
  speaking.value = true;
  try {
    if (ttsEngine.value === "neural") {
      await mediaTtsNnSpeak(ttsText.value, nnVoice.value);
    } else {
      await mediaTtsSpeak(ttsText.value, selectedVoice.value);
    }
  } catch (e) {
    speaking.value = false;
    ttsError.value = String(e);
  }
}

async function saveTts() {
  if (speaking.value || !canSpeak.value) return;
  const neural = ttsEngine.value === "neural";
  const ext = neural
    ? ffmpegInstalled.value
      ? "m4a"
      : "wav"
    : ffmpegInstalled.value
      ? "m4a"
      : "aiff";
  const picked = await saveDialog({
    title: t("media.tts.chooseOutput"),
    defaultPath: `speech-${Date.now()}.${ext}`,
    filters: neural
      ? [
          { name: "M4A", extensions: ["m4a"] },
          { name: "WAV", extensions: ["wav"] },
        ]
      : [
          { name: "M4A", extensions: ["m4a"] },
          { name: "AIFF", extensions: ["aiff"] },
        ],
  });
  if (typeof picked !== "string" || !picked) return;
  ttsSaving.value = true;
  ttsError.value = null;
  ttsDonePath.value = "";
  try {
    if (neural) {
      await mediaTtsNnSave(ttsText.value, nnVoice.value, picked);
    } else {
      await mediaTtsSave(ttsText.value, selectedVoice.value, picked);
    }
  } catch (e) {
    ttsSaving.value = false;
    ttsError.value = String(e);
  }
}

async function revealTts() {
  if (!ttsDonePath.value) return;
  try {
    await mediaReveal(ttsDonePath.value);
  } catch {
    // 定位失败不影响主流程
  }
}

/* ---------- 生命周期与事件 ---------- */

let unlisteners: UnlistenFn[] = [];

onMounted(async () => {
  void whisperDetect()
    .then((path) => {
      whisperPath.value = path;
    })
    .catch(() => {
      // 检测失败按未安装展示
    })
    .finally(() => {
      whisperDetecting.value = false;
    });
  void ffmpegDetect()
    .then((status) => {
      ffmpegInstalled.value = status.installed;
    })
    .catch(() => {
      // 检测失败按未安装处理,TTS 保存回退 AIFF
    });
  void refreshModels();
  void loadVoices();
  void mediaTtsNnDetect()
    .then((status) => {
      nnInstalled.value = status.installed;
      nnPath.value = status.path;
    })
    .catch(() => {
      // 检测失败按未安装展示
    });
  void refreshNnVoices();
  unlisteners = [
    // 安装日志:仅在自身发起的安装期间收集,避免收到其他包的日志
    await listen<{ line: string }>("media://install-log", (event) => {
      if (installing.value) pushLog(event.payload.line);
      if (nnInstalling.value) pushNnLog(event.payload.line);
    }),
    await listen<{ package: string; installed: string | null; failed: string | null }>(
      "media://install-done",
      (event) => {
        if (event.payload.package === "whisper-cpp") {
          installing.value = false;
          if (event.payload.failed) {
            installError.value = event.payload.failed;
            return;
          }
          installError.value = null;
          installLogs.value = [];
          whisperPath.value = event.payload.installed;
          return;
        }
        if (event.payload.package === "sherpa-onnx") {
          nnInstalling.value = false;
          nnRtBytes.value = 0;
          nnRtTotal.value = 0;
          if (event.payload.failed) {
            nnInstallError.value = event.payload.failed;
            return;
          }
          nnInstallError.value = null;
          nnInstalled.value = true;
          nnPath.value = event.payload.installed;
        }
      },
    ),
    // 神经网络下载进度:runtime(运行时安装)或声音模型
    await listen<{
      target: string;
      downloaded: number;
      total: number;
      finished: boolean;
      error: string | null;
    }>("media://tts-nn-download", (event) => {
      if (event.payload.target === "runtime") {
        nnRtBytes.value = event.payload.downloaded;
        nnRtTotal.value = event.payload.total;
        return;
      }
      if (event.payload.finished) {
        nnDownloading.value = false;
        if (event.payload.error) {
          nnDownloadError.value = event.payload.error;
        } else {
          void refreshNnVoices();
        }
      } else {
        nnDownloadBytes.value = event.payload.downloaded;
        nnDownloadTotal.value = event.payload.total;
      }
    }),
    await listen<{ error: string | null }>("media://tts-nn-speak-done", (event) => {
      speaking.value = false;
      if (event.payload.error) {
        ttsError.value = event.payload.error;
      }
    }),
    await listen<{
      model: string;
      downloaded: number;
      total: number;
      finished: boolean;
      error: string | null;
    }>("media://stt-model-download", (event) => {
      if (event.payload.finished) {
        downloading.value = false;
        if (event.payload.error) {
          downloadError.value = event.payload.error;
        } else {
          void refreshModels();
        }
      } else {
        downloadBytes.value = event.payload.downloaded;
        downloadTotal.value = event.payload.total;
      }
    }),
    await listen<{ phase: "prepare" | "transcribe"; progress: number }>(
      "media://transcribe-progress",
      (event) => {
        transcribePhase.value = event.payload.phase;
        transcribeProgress.value = event.payload.progress;
      },
    ),
    // 实时增量:whisper 每完成一段推理转发一行,边转写边预览
    await listen<{ line: string }>("media://transcribe-partial", (event) => {
      sttPartial.value += event.payload.line;
    }),
    await listen<{ ok: boolean; text: string; error: string }>("media://transcribe-done", (event) => {
      transcribing.value = false;
      sttPartial.value = "";
      if (event.payload.ok) {
        sttResult.value = event.payload.text;
      } else {
        transcribeError.value = event.payload.error || t("media.stt.failed");
      }
    }),
    await listen<{ error: string | null }>("media://tts-speak-done", (event) => {
      speaking.value = false;
      if (event.payload.error) {
        ttsError.value = event.payload.error;
      }
    }),
    await listen<{ ok: boolean; path: string | null; error: string | null }>(
      "media://tts-done",
      (event) => {
        ttsSaving.value = false;
        if (event.payload.ok && event.payload.path) {
          ttsDonePath.value = event.payload.path;
        } else {
          ttsError.value = event.payload.error || t("media.tts.failed");
        }
      },
    ),
  ];
});

onBeforeUnmount(() => {
  for (const unlisten of unlisteners) unlisten();
  unlisteners = [];
});
</script>

<template>
  <div class="flex gap-3 items-start">
    <!-- 左侧标签:语音转文字 / 文字转语音 -->
    <div class="w-28 shrink-0 flex flex-col gap-1.5 sticky top-0">
      <button
        v-for="section in sections"
        :key="section.key"
        type="button"
        :class="
          activeSection === section.key
            ? 'bg-dp-panel-bg text-dp-accent border-dp-accent'
            : 'bg-dp-card-bg text-dp-secondary border-dp-card-border hover:text-dp-primary'
        "
        class="flex items-center gap-1.5 px-2.5 py-2 text-xs font-medium border rounded-[8px] text-left transition-colors"
        @click="activeSection = section.key"
      >
        <el-icon :size="14" class="shrink-0"><component :is="section.icon" /></el-icon>
        <span class="truncate">{{ section.label }}</span>
      </button>
    </div>

    <!-- 语音转文字 -->
    <div v-show="activeSection === 'stt'" class="flex-1 min-w-0 flex flex-col gap-3">
      <!-- 转写 -->
      <div class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2.5">
        <div class="text-[13px] font-semibold">{{ t("media.stt.title") }}</div>
        <div class="text-xs text-dp-muted leading-[1.7]">{{ t("media.stt.hint") }}</div>

        <div v-if="!whisperDetecting && !whisperPath" class="text-xs text-[var(--el-color-warning)] leading-[1.7]">
          {{ t("media.stt.needWhisper") }}
        </div>

        <!-- 模型管理 -->
        <div class="flex flex-col gap-1.5">
          <div class="text-xs font-medium text-dp-secondary">{{ t("media.stt.model") }}</div>
          <div class="flex flex-wrap items-center gap-2">
            <el-radio-group v-model="sttModel" size="small" :disabled="transcribing || downloading">
              <el-radio v-for="spec in sttSpecs" :key="spec.name" :value="spec.name">
                {{ spec.name }}{{ hasLocalModel(spec.name) ? " ✓" : "" }}
              </el-radio>
            </el-radio-group>
          </div>
          <div v-if="sttModelSpec" class="text-[11px] text-dp-tertiary leading-[1.6]">
            {{ t(`media.stt.modelDesc.${sttModelSpec.name}`) }}
          </div>

          <!-- 选中档位已下载:显示本地路径,可删除 -->
          <div
            v-if="currentLocalModel"
            class="flex items-center gap-2 rounded-[8px] border border-dp-card-border bg-dp-panel-bg px-2.5 py-1.5"
          >
            <span
              class="min-w-0 flex-1 truncate font-mono text-[11px] text-dp-tertiary"
              :title="currentLocalModel.path"
            >
              {{ currentLocalModel.path }}
            </span>
            <el-tooltip :content="t('media.stt.deleteModel')" placement="top">
              <el-button
                size="small"
                type="danger"
                plain
                :icon="Delete"
                :loading="deletingModel === currentLocalModel.name"
                :disabled="!!deletingModel || downloading || transcribing"
                class="shrink-0"
                @click="deleteModel(currentLocalModel)"
              />
            </el-tooltip>
          </div>

          <!-- 选中档位未下载:下载当前档位 -->
          <template v-else>
            <div class="flex flex-wrap items-center gap-2">
              <el-button size="small" type="primary" :loading="downloading" @click="startDownload">
                {{ t("media.stt.downloadModel", { name: sttModel, size: sttModelSpec?.sizeHint ?? "" }) }}
              </el-button>
              <el-checkbox v-model="useMirror" size="small" :disabled="downloading">
                {{ t("media.stt.mirror") }}
              </el-checkbox>
              <el-button v-if="downloading" size="small" type="danger" plain @click="mediaSttModelCancel">
                {{ t("media.cancel") }}
              </el-button>
            </div>
            <el-progress
              v-if="downloading"
              :percentage="downloadTotal > 0 ? Math.round((downloadBytes / downloadTotal) * 100) : 0"
              :indeterminate="downloadTotal === 0"
              :show-text="false"
              :stroke-width="6"
            />
            <div v-if="downloading && downloadTotal" class="text-[11px] text-dp-tertiary">
              {{ fmtBytes(downloadBytes) }} / {{ fmtBytes(downloadTotal) }}
            </div>
            <div v-if="downloadError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
              {{ downloadError }}
            </div>
          </template>
        </div>

        <!-- 输入与语言 -->
        <div class="flex flex-col gap-1.5">
          <div class="text-xs font-medium text-dp-secondary">{{ t("media.stt.stepFile") }}</div>
          <div class="flex items-center gap-2">
            <el-button size="small" :icon="FolderOpened" @click="chooseSttInput">
              {{ t("media.stt.chooseFile") }}
            </el-button>
            <span v-if="sttInputName" class="text-xs text-dp-secondary truncate">{{ sttInputName }}</span>
          </div>
          <div class="flex items-center gap-2">
            <span class="text-xs text-dp-secondary">{{ t("media.stt.lang") }}</span>
            <el-radio-group v-model="sttLang" size="small" :disabled="transcribing">
              <el-radio value="auto">{{ t("media.stt.langAuto") }}</el-radio>
              <el-radio value="zh">{{ t("media.stt.langZh") }}</el-radio>
              <el-radio value="en">{{ t("media.stt.langEn") }}</el-radio>
            </el-radio-group>
          </div>
          <!-- 识别提示词:可选,引导术语/简体输出 -->
          <el-input
            v-model="sttPrompt"
            size="small"
            :placeholder="t('media.stt.promptPh')"
            :disabled="transcribing"
            clearable
          />
        </div>

        <!-- 执行与结果 -->
        <div class="flex items-center gap-2">
          <el-button
            v-if="!transcribing"
            type="primary"
            size="small"
            :disabled="!canTranscribe"
            @click="startTranscribe"
          >
            {{ t("media.stt.start") }}
          </el-button>
          <template v-else>
            <el-button size="small" type="danger" plain @click="mediaTranscribeCancel">
              {{ t("media.cancel") }}
            </el-button>
            <span class="text-xs text-dp-muted">
              {{ transcribePhase === "prepare" ? t("media.stt.preparing") : t("media.stt.transcribing") }}
              <template v-if="transcribePhase === 'transcribe' && transcribeProgress > 0">
                {{ Math.round(transcribeProgress * 100) }}%
              </template>
            </span>
          </template>
        </div>

        <el-progress
          v-if="transcribing"
          :percentage="Math.round(transcribeProgress * 100)"
          :indeterminate="transcribePhase === 'prepare' || transcribeProgress === 0"
          :show-text="false"
          :stroke-width="6"
        />

        <!-- 实时预览:转写中流式显示已识别文本 -->
        <template v-if="transcribing && sttPartial">
          <div class="flex items-center gap-2">
            <span class="text-xs font-medium text-dp-secondary animate-pulse motion-reduce:animate-none">
              {{ t("media.stt.partial") }}
            </span>
            <span class="text-[11px] text-dp-tertiary ml-auto">
              {{ t("media.stt.partialChars", { n: sttPartial.length }) }}
            </span>
          </div>
          <el-input :model-value="sttPartial" type="textarea" :rows="6" resize="vertical" readonly />
        </template>

        <div v-if="transcribeError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
          {{ transcribeError }}
        </div>

        <template v-if="sttResult">
          <div class="flex items-center gap-2">
            <span class="text-xs font-medium text-dp-secondary">{{ t("media.stt.result") }}</span>
            <el-button size="small" text type="primary" class="ml-auto" @click="copyResult">
              {{ t("media.stt.copy") }}
            </el-button>
          </div>
          <el-input
            :model-value="sttResult"
            type="textarea"
            :rows="6"
            resize="vertical"
            readonly
          />
        </template>
      </div>
      <!-- whisper-cli 环境 -->
      <div class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2">
        <div class="text-[13px] font-semibold">{{ t("media.envTitle") }}</div>

        <div v-if="whisperDetecting" class="text-xs text-dp-muted">{{ t("media.detecting") }}</div>

        <template v-else>
          <div class="flex items-center gap-2 text-xs">
            <span class="w-20 shrink-0 text-dp-secondary">whisper-cli</span>
            <template v-if="whisperPath">
              <el-tag type="success" size="small" disable-transitions class="shrink-0">
                {{ t("media.installed") }}
              </el-tag>
              <span class="truncate text-dp-tertiary font-mono text-[11px]" :title="whisperPath">
                {{ whisperPath }}
              </span>
            </template>
            <template v-else>
              <el-tag type="danger" size="small" disable-transitions class="shrink-0">
                {{ t("media.notInstalled") }}
              </el-tag>
              <el-button size="small" type="primary" :loading="installing" @click="startInstall">
                {{ t("media.install") }}
              </el-button>
            </template>
          </div>

          <div v-if="installError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
            {{ installError }}
          </div>
          <!-- 安装日志:终端风格,自动滚底 -->
          <div
            v-if="installing && installLogs.length"
            ref="logBox"
            class="max-h-52 overflow-y-auto rounded-[8px] bg-[#0d1117] px-3 py-2 font-mono text-[11px] leading-[1.7] text-[#7ee787] break-all"
          >
            <div v-for="(line, idx) in installLogs" :key="idx">{{ line }}</div>
          </div>
        </template>
      </div>

    </div>

    <!-- 文字转语音 -->
    <div v-show="activeSection === 'tts'" class="flex-1 min-w-0 flex flex-col gap-3">
      <div class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2.5">
        <div class="text-[13px] font-semibold">{{ t("media.tts.title") }}</div>
        <div class="text-xs text-dp-muted leading-[1.7]">{{ t("media.tts.hint") }}</div>

        <el-input
          v-model="ttsText"
          type="textarea"
          :rows="5"
          resize="vertical"
          :placeholder="t('media.tts.textPh')"
          maxlength="5000"
          show-word-limit
        />

        <!-- 引擎选择:系统声音(即时可用)/ 神经网络(更自然,需装运行时+模型) -->
        <div class="flex flex-wrap items-center gap-2">
          <span class="text-xs text-dp-secondary">{{ t("media.tts.engine") }}</span>
          <el-radio-group v-model="ttsEngine" size="small" :disabled="speaking || ttsSaving">
            <el-radio-button value="system">{{ t("media.tts.engineSystem") }}</el-radio-button>
            <el-radio-button value="neural">{{ t("media.tts.engineNeural") }}</el-radio-button>
          </el-radio-group>
        </div>

        <!-- 系统声音(引擎=system) -->
        <template v-if="ttsEngine === 'system'">
          <div class="flex flex-wrap items-center gap-2">
            <span class="text-xs text-dp-secondary">{{ t("media.tts.voice") }}</span>
            <el-select
              v-model="selectedVoice"
              size="small"
              filterable
              class="w-56"
              :placeholder="t('media.tts.voicePh')"
            >
              <el-option
                v-for="v in filteredVoices"
                :key="`${v.name} (${v.locale})`"
                :label="`${v.name} (${v.locale})`"
                :value="v.name"
              />
            </el-select>
            <el-radio-group v-model="voiceFilter" size="small">
              <el-radio-button value="zh">{{ t("media.tts.filterZh") }}</el-radio-button>
              <el-radio-button value="en">{{ t("media.tts.filterEn") }}</el-radio-button>
              <el-radio-button value="all">{{ t("media.tts.filterAll") }}</el-radio-button>
            </el-radio-group>
          </div>

          <div class="text-[11px] text-dp-tertiary leading-[1.6]">
            {{ t("media.tts.voiceQualityHint") }}
          </div>
        </template>

        <!-- 神经网络声音模型(引擎=neural) -->
        <div v-else class="flex flex-col gap-1.5">
          <div class="text-xs font-medium text-dp-secondary">{{ t("media.tts.nnVoice") }}</div>
          <div class="flex flex-wrap items-center gap-2">
            <el-radio-group v-model="nnVoice" size="small" :disabled="speaking || nnDownloading">
              <el-radio v-for="v in nnVoices" :key="v.name" :value="v.name">
                {{ v.label }}{{ v.installed ? " ✓" : "" }}
              </el-radio>
            </el-radio-group>
          </div>

          <div v-if="!nnInstalled" class="text-xs text-[var(--el-color-warning)] leading-[1.7]">
            {{ t("media.tts.nnNeedRuntime") }}
          </div>

          <!-- 选中模型:已下载可删除;未下载可下载 -->
          <template v-if="nnCurrentVoice">
            <div v-if="nnCurrentVoice.installed" class="flex items-center gap-2">
              <span class="text-xs text-dp-tertiary">{{ t("media.tts.nnVoiceReady") }}</span>
              <el-button size="small" :icon="Delete" :disabled="speaking || nnDownloading" @click="deleteNnVoice">
                {{ t("media.stt.deleteModel") }}
              </el-button>
            </div>
            <template v-else>
              <div class="flex flex-wrap items-center gap-2">
                <el-button size="small" type="primary" :loading="nnDownloading" @click="downloadNnVoice">
                  {{ t("media.tts.nnDownload", { size: nnCurrentVoice.sizeHint }) }}
                </el-button>
                <el-button v-if="nnDownloading" size="small" type="danger" plain @click="mediaTtsNnCancel">
                  {{ t("media.cancel") }}
                </el-button>
              </div>
              <el-progress
                v-if="nnDownloading"
                :percentage="
                  nnDownloadTotal > 0 ? Math.round((nnDownloadBytes / nnDownloadTotal) * 100) : 0
                "
                :indeterminate="nnDownloadTotal === 0"
                :show-text="false"
                :stroke-width="6"
              />
              <div v-if="nnDownloading && nnDownloadTotal" class="text-[11px] text-dp-tertiary">
                {{ fmtBytes(nnDownloadBytes) }} / {{ fmtBytes(nnDownloadTotal) }}
              </div>
              <div v-if="nnDownloadError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
                {{ nnDownloadError }}
              </div>
            </template>
          </template>
        </div>

        <div class="flex items-center gap-2">
          <el-button
            size="small"
            :type="speaking ? 'danger' : 'primary'"
            :icon="speaking ? VideoPause : VideoPlay"
            :disabled="!canSpeak"
            :loading="ttsSaving"
            @click="toggleSpeak"
          >
            {{ speaking ? t("media.tts.stop") : t("media.tts.speak") }}
          </el-button>
          <el-button size="small" :disabled="!canSpeak || speaking" @click="saveTts">
            {{ t("media.tts.save") }}
          </el-button>
          <span v-if="ttsSaving" class="text-xs text-dp-muted">{{ t("media.tts.saving") }}</span>
        </div>

        <div v-if="ttsError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
          {{ ttsError }}
        </div>

        <template v-if="ttsDonePath">
          <div class="flex items-center gap-2">
            <el-icon :size="14" class="text-[var(--el-color-success)] shrink-0"><CircleCheck /></el-icon>
            <span class="text-xs text-dp-secondary truncate">{{ t("media.done") }}</span>
            <el-button size="small" text type="primary" class="ml-auto shrink-0" @click="revealTts">
              {{ t("media.reveal") }}
            </el-button>
          </div>
          <div class="text-[11px] text-dp-tertiary truncate">{{ ttsDonePath }}</div>
        </template>
      </div>

      <!-- 神经网络运行环境(引擎=neural 时显示,操作卡下方) -->
      <div
        v-if="ttsEngine === 'neural'"
        class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2"
      >
        <div class="text-[13px] font-semibold">{{ t("media.tts.nnEnvTitle") }}</div>

        <div class="flex items-center gap-2 text-xs">
          <span class="w-20 shrink-0 text-dp-secondary">sherpa-onnx</span>
          <template v-if="nnInstalled">
            <el-tag type="success" size="small" disable-transitions class="shrink-0">
              {{ t("media.installed") }}
            </el-tag>
            <span class="truncate text-dp-tertiary font-mono text-[11px]" :title="nnPath ?? ''">
              {{ nnPath }}
            </span>
          </template>
          <template v-else>
            <el-tag type="danger" size="small" disable-transitions class="shrink-0">
              {{ t("media.notInstalled") }}
            </el-tag>
            <el-button size="small" type="primary" :loading="nnInstalling" @click="startNnInstall">
              {{ t("media.install") }}
            </el-button>
          </template>
        </div>

        <el-progress
          v-if="nnInstalling"
          :percentage="nnRtTotal > 0 ? Math.round((nnRtBytes / nnRtTotal) * 100) : 0"
          :indeterminate="nnRtTotal === 0"
          :show-text="false"
          :stroke-width="6"
        />
        <div v-if="nnInstalling && nnRtTotal" class="text-[11px] text-dp-tertiary">
          {{ fmtBytes(nnRtBytes) }} / {{ fmtBytes(nnRtTotal) }}
        </div>

        <div v-if="nnInstallError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
          {{ nnInstallError }}
        </div>
        <!-- 安装日志:终端风格,自动滚底 -->
        <div
          v-if="nnInstalling && nnInstallLogs.length"
          ref="nnLogBox"
          class="max-h-52 overflow-y-auto rounded-[8px] bg-[#0d1117] px-3 py-2 font-mono text-[11px] leading-[1.7] text-[#7ee787] break-all"
        >
          <div v-for="(line, idx) in nnInstallLogs" :key="idx">{{ line }}</div>
        </div>
      </div>
    </div>
  </div>
</template>
