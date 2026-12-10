<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { CircleCheck, FolderOpened } from "@element-plus/icons-vue";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { ffmpegDetect, ffmpegInstall, mediaExtractAudio, mediaExtractCancel, mediaProbeAudio, mediaReveal } from "@/api/media";
import type { FfmpegStatus, MediaAudioProbe, MediaExtractDone } from "@/types";

/** 安装日志最大保留行数，防止长安装刷爆内存 */
const INSTALL_LOG_LIMIT = 500;

const { t } = useI18n();

/* ---------- ffmpeg 环境（检测 / 安装 / 日志） ---------- */

const ffmpeg = ref<FfmpegStatus>({ installed: false, path: null, version: null });
const envDetecting = ref(true);
const installing = ref(false);
const installError = ref<string | null>(null);
const installLogs = ref<string[]>([]);
const logBox = ref<HTMLElement | null>(null);

function pushLog(line: string) {
  installLogs.value.push(line);
  if (installLogs.value.length > INSTALL_LOG_LIMIT) {
    installLogs.value.splice(0, installLogs.value.length - INSTALL_LOG_LIMIT);
  }
  // 日志追加后滚到底部
  requestAnimationFrame(() => {
    logBox.value?.scrollTo({ top: logBox.value.scrollHeight });
  });
}

/** 发起 brew 安装 ffmpeg;日志与结果经 media:// 事件通知 */
async function startInstall() {
  if (installing.value) return;
  installing.value = true;
  installLogs.value = [];
  installError.value = null;
  try {
    await ffmpegInstall();
  } catch (e) {
    installing.value = false;
    installError.value = String(e);
  }
}

/* ---------- 音轨提取 ---------- */

const inputPath = ref("");
const inputName = computed(() => inputPath.value.split(/[\\/]/).pop() || "");
const probe = ref<MediaAudioProbe | null>(null);
const probing = ref(false);
const probeError = ref<string | null>(null);

const mode = ref<"copy" | "mp3" | "wav">("copy");
const outputPath = ref("");
const extracting = ref(false);
const extractProgress = ref(0);
const extractOutUs = ref(0);
const extractTotalUs = ref(0);
const extractError = ref<string | null>(null);
const extractDonePath = ref("");

/** copy 模式可用的输出扩展名（其余编码直接抽取兼容性差，禁用） */
const copyExt = computed(() => {
  if (probe.value?.codec === "aac") return ".m4a";
  if (probe.value?.codec === "mp3") return ".mp3";
  return null;
});

const outputExt = computed(() => {
  if (mode.value === "mp3") return ".mp3";
  if (mode.value === "wav") return ".wav";
  return copyExt.value ?? "";
});

function resetExtractState() {
  probe.value = null;
  probeError.value = null;
  outputPath.value = "";
  extracting.value = false;
  extractProgress.value = 0;
  extractOutUs.value = 0;
  extractTotalUs.value = 0;
  extractError.value = null;
  extractDonePath.value = "";
  mode.value = "copy";
}

async function chooseInput() {
  const picked = await openDialog({
    multiple: false,
    directory: false,
    title: t("media.chooseFile"),
    filters: [
      {
        name: t("media.videoFiles"),
        extensions: ["mp4", "mov", "mkv", "avi", "webm", "flv", "m4v", "wmv", "ts", "mpg", "mpeg", "3gp"],
      },
    ],
  });
  if (typeof picked !== "string" || !picked) return;
  resetExtractState();
  inputPath.value = picked;
  probing.value = true;
  probeError.value = null;
  try {
    probe.value = await mediaProbeAudio(inputPath.value);
    if (!copyExt.value) {
      mode.value = "mp3";
    }
  } catch (e) {
    probeError.value = String(e);
  } finally {
    probing.value = false;
  }
}

async function chooseOutput() {
  const base = inputName.value.replace(/\.[^.]+$/, "") || "audio";
  const picked = await saveDialog({
    title: t("media.chooseOutput"),
    defaultPath: `${base}${outputExt.value || ".m4a"}`,
  });
  if (typeof picked === "string" && picked) {
    outputPath.value = picked;
  }
}

const canStart = computed(
  () =>
    ffmpeg.value.installed &&
    !!inputPath.value &&
    !!outputPath.value &&
    !extracting.value &&
    !probing.value &&
    (mode.value !== "copy" || !!copyExt.value),
);

async function startExtract() {
  if (!canStart.value) return;
  extracting.value = true;
  extractProgress.value = 0;
  extractOutUs.value = 0;
  extractTotalUs.value = probe.value?.durationUs ?? 0;
  extractError.value = null;
  extractDonePath.value = "";
  try {
    await mediaExtractAudio(inputPath.value, mode.value, outputPath.value, extractTotalUs.value);
  } catch (e) {
    extracting.value = false;
    extractError.value = String(e);
  }
}

async function revealDone() {
  if (!extractDonePath.value) return;
  try {
    await mediaReveal(extractDonePath.value);
  } catch {
    // 定位失败不影响主流程
  }
}

function fmtUs(us: number): string {
  const total = Math.floor(us / 1_000_000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${m}:${ss}`;
}

function fmtBitrate(bps: number): string {
  if (bps <= 0) return "-";
  if (bps >= 1_000_000) return `${(bps / 1_000_000).toFixed(1)} Mbps`;
  return `${Math.round(bps / 1000)} kbps`;
}

let unlisteners: UnlistenFn[] = [];

onMounted(async () => {
  void ffmpegDetect()
    .then((status) => {
      ffmpeg.value = status;
    })
    .catch(() => {
      // 检测失败按未安装展示
    })
    .finally(() => {
      envDetecting.value = false;
    });
  unlisteners = [
    // 安装日志:仅在自身发起的安装期间收集,避免收到其他包的日志
    await listen<{ line: string }>("media://install-log", (event) => {
      if (installing.value) pushLog(event.payload.line);
    }),
    await listen<{ package: string; installed: string | null; failed: string | null }>(
      "media://install-done",
      (event) => {
        if (event.payload.package !== "ffmpeg") return;
        installing.value = false;
        if (event.payload.failed) {
          installError.value = event.payload.failed;
          return;
        }
        installError.value = null;
        installLogs.value = [];
        void ffmpegDetect().then((status) => {
          ffmpeg.value = status;
        });
      },
    ),
    await listen<{ progress: number; outUs: number; totalUs: number }>(
      "media://extract-progress",
      (event) => {
        extractProgress.value = event.payload.progress;
        extractOutUs.value = event.payload.outUs;
        extractTotalUs.value = event.payload.totalUs;
      },
    ),
    await listen<MediaExtractDone>("media://extract-done", (event) => {
      extracting.value = false;
      if (event.payload.ok && event.payload.path) {
        extractDonePath.value = event.payload.path;
      } else {
        extractError.value = event.payload.error || t("media.failed");
      }
    }),
  ];
});

onBeforeUnmount(() => {
  for (const unlisten of unlisteners) unlisten();
  unlisteners = [];
});
</script>

<template>
  <div class="flex flex-col gap-3">
    <!-- 音轨提取 -->
    <div class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2.5">
      <div class="text-[13px] font-semibold">{{ t("media.extractTitle") }}</div>
      <div v-if="!envDetecting && !ffmpeg.installed" class="text-xs text-[var(--el-color-warning)] leading-[1.7]">
        {{ t("media.needFfmpeg") }}
      </div>
      <div class="text-xs text-dp-muted leading-[1.7]">{{ t("media.extractHint") }}</div>

      <!-- 步骤1:选视频 -->
      <div class="flex flex-col gap-1.5">
        <div class="text-xs font-medium text-dp-secondary">{{ t("media.stepFile") }}</div>
        <div class="flex items-center gap-2">
          <el-button size="small" :icon="FolderOpened" @click="chooseInput">
            {{ t("media.chooseFile") }}
          </el-button>
          <span v-if="inputName" class="text-xs text-dp-secondary truncate">{{ inputName }}</span>
        </div>
        <div v-if="probing" class="text-xs text-dp-muted">{{ t("media.probing") }}</div>
        <template v-else-if="probe">
          <div class="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-dp-secondary">
            <span>{{ t("media.audioTrack") }}: <span class="font-mono uppercase">{{ probe.codec }}</span></span>
            <span v-if="probe.durationUs">{{ t("media.duration") }}: {{ fmtUs(probe.durationUs) }}</span>
            <span v-if="probe.bitrate">{{ t("media.bitrate") }}: {{ fmtBitrate(probe.bitrate) }}</span>
          </div>
        </template>
        <div v-else-if="probeError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
          {{ probeError }}
        </div>
      </div>

      <!-- 步骤2:输出格式 -->
      <div class="flex flex-col gap-1.5">
        <div class="text-xs font-medium text-dp-secondary">{{ t("media.stepMode") }}</div>
        <el-radio-group v-model="mode" size="small" :disabled="extracting">
          <el-radio value="copy" :disabled="!copyExt">
            {{ t("media.modeCopy") }}{{ copyExt ? ` (${copyExt.toUpperCase()})` : "" }}
          </el-radio>
          <el-radio value="mp3">{{ t("media.modeMp3") }} (MP3)</el-radio>
          <el-radio value="wav">{{ t("media.modeWav") }} (WAV)</el-radio>
        </el-radio-group>
        <div class="text-[11px] text-dp-tertiary leading-[1.6]">
          <template v-if="mode === 'copy'">{{ t("media.modeCopyHint") }}</template>
          <template v-else-if="mode === 'mp3'">{{ t("media.modeMp3Hint") }}</template>
          <template v-else>{{ t("media.modeWavHint") }}</template>
        </div>
      </div>

      <!-- 步骤3:保存位置 -->
      <div class="flex flex-col gap-1.5">
        <div class="text-xs font-medium text-dp-secondary">{{ t("media.stepOutput") }}</div>
        <div class="flex items-center gap-2">
          <el-button size="small" :icon="FolderOpened" :disabled="!inputPath" @click="chooseOutput">
            {{ t("media.chooseOutput") }}
          </el-button>
          <span v-if="outputPath" class="text-xs text-dp-secondary truncate">{{ outputPath }}</span>
        </div>
      </div>

      <!-- 执行与结果 -->
      <div class="flex flex-col gap-2">
        <div class="flex items-center gap-2">
          <el-button
            v-if="!extracting"
            type="primary"
            size="small"
            :disabled="!canStart"
            @click="startExtract"
          >
            {{ t("media.start") }}
          </el-button>
          <template v-else>
            <el-button size="small" type="danger" plain @click="mediaExtractCancel">
              {{ t("media.cancel") }}
            </el-button>
            <span class="text-xs text-dp-muted">
              {{ t("media.extracting") }}
              <template v-if="extractTotalUs">
                {{ Math.round(extractProgress * 100) }}% ·
                {{ fmtUs(extractOutUs) }} / {{ fmtUs(extractTotalUs) }}
              </template>
              <template v-else-if="extractOutUs">{{ fmtUs(extractOutUs) }}</template>
            </span>
          </template>
        </div>

        <el-progress
          v-if="extracting"
          :percentage="Math.round(extractProgress * 100)"
          :indeterminate="extractTotalUs === 0"
          :show-text="false"
          :stroke-width="6"
        />

        <template v-if="extractDonePath">
          <div class="flex items-center gap-2">
            <el-icon :size="14" class="text-[var(--el-color-success)] shrink-0"><CircleCheck /></el-icon>
            <span class="text-xs text-dp-secondary truncate">{{ t("media.done") }}</span>
            <el-button size="small" text type="primary" class="ml-auto shrink-0" @click="revealDone">
              {{ t("media.reveal") }}
            </el-button>
          </div>
          <div class="text-[11px] text-dp-tertiary truncate">{{ extractDonePath }}</div>
        </template>

        <div v-if="extractError" class="text-xs text-[var(--el-color-danger)] leading-[1.6]">
          {{ extractError }}
        </div>
      </div>
    </div>
    <!-- ffmpeg 环境:检测状态 + 一键安装 + 安装日志 -->
    <div class="p-3 bg-dp-card-bg border border-dp-card-border rounded-[10px] shadow-dp-card flex flex-col gap-2">
      <div class="text-[13px] font-semibold">{{ t("media.envTitle") }}</div>

      <div v-if="envDetecting" class="text-xs text-dp-muted">{{ t("media.detecting") }}</div>

      <template v-else>
        <div class="flex items-center gap-2 text-xs">
          <span class="w-20 shrink-0 text-dp-secondary">ffmpeg</span>
          <template v-if="ffmpeg.installed">
            <el-tag type="success" size="small" disable-transitions class="shrink-0">
              {{ t("media.installed") }}
            </el-tag>
            <span class="truncate text-dp-tertiary font-mono text-[11px]" :title="ffmpeg.path ?? ''">
              {{ ffmpeg.path }}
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
        <div v-if="ffmpeg.installed && ffmpeg.version" class="text-[11px] text-dp-tertiary pl-[5.5rem] font-mono">
          {{ ffmpeg.version }}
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
</template>