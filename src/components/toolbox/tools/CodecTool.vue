<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import CryptoJS from "crypto-js";
import { DocumentCopy, Lock, Sort } from "@element-plus/icons-vue";
import { copyToClipboard } from "@/api/clipboard";

/**
 * 工具箱「编解码」：Base64 编解码、URL 编解码与 DES 加解密合并面板。
 * 顶部页签切换子面板，v-show 保留各自的输入与模式状态。
 */
const { t } = useI18n();

/** 当前子面板 */
type CodecTab = "base64" | "url" | "des";

const TABS: Array<{ id: CodecTab; key: string }> = [
  { id: "base64", key: "toolbox.tools.codec.tabBase64" },
  { id: "url", key: "toolbox.tools.codec.tabUrl" },
  { id: "des", key: "toolbox.tools.codec.tabDes" },
];

const tab = ref<CodecTab>("base64");

// ---------- Base64 ----------
type B64Mode = "encode" | "decode";
const b64Mode = ref<B64Mode>("encode");
const b64Input = ref("");
const b64Output = ref("");

function encodeUtf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let bin = "";
  for (const b of bytes) {
    bin += String.fromCharCode(b);
  }
  return btoa(bin);
}

function decodeUtf8(b64: string): string {
  const bin = atob(b64);
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

function b64Convert() {
  const text = b64Input.value.trim();
  if (!text) {
    ElMessage.warning(t("toolbox.tools.base64.emptyWarn"));
    return;
  }
  try {
    b64Output.value = b64Mode.value === "encode" ? encodeUtf8(text) : decodeUtf8(text);
  } catch {
    b64Output.value = "";
    ElMessage.error(t("toolbox.tools.base64.invalidInput"));
  }
}

function b64Swap() {
  if (!b64Output.value) {
    return;
  }
  b64Input.value = b64Output.value;
  b64Output.value = "";
  b64Mode.value = b64Mode.value === "encode" ? "decode" : "encode";
  b64Convert();
}

async function b64Copy() {
  await copyToClipboard(b64Output.value);
  ElMessage.success(t("toolbox.tools.base64.copied"));
}

// ---------- DES ----------
type DesMode = "encrypt" | "decrypt";
const desMode = ref<DesMode>("encrypt");
const desKey = ref("");
const desInput = ref("");
const desOutput = ref("");

/** DES 密钥固定 8 字节：截断或以 \0 补齐，行为与常见在线工具一致。 */
function parseKey(): CryptoJS.lib.WordArray {
  const k = desKey.value.length >= 8 ? desKey.value.slice(0, 8) : desKey.value.padEnd(8, "\0");
  return CryptoJS.enc.Utf8.parse(k);
}

const DES_OPTS = {
  mode: CryptoJS.mode.ECB,
  padding: CryptoJS.pad.Pkcs7,
} as const;

function desConvert() {
  const text = desInput.value;
  if (!text.trim()) {
    ElMessage.warning(t("toolbox.tools.des.emptyWarn"));
    return;
  }
  if (!desKey.value) {
    ElMessage.warning(t("toolbox.tools.des.keyWarn"));
    return;
  }
  const keyWA = parseKey();
  try {
    if (desMode.value === "encrypt") {
      desOutput.value = CryptoJS.DES.encrypt(text, keyWA, DES_OPTS).toString();
    } else {
      const cipher = CryptoJS.lib.CipherParams.create({
        ciphertext: CryptoJS.enc.Base64.parse(text.trim()),
      });
      const plain = CryptoJS.DES.decrypt(cipher, keyWA, DES_OPTS).toString(CryptoJS.enc.Utf8);
      if (!plain) {
        throw new Error("empty");
      }
      desOutput.value = plain;
    }
  } catch {
    desOutput.value = "";
    ElMessage.error(t("toolbox.tools.des.fail"));
  }
}

async function desCopy() {
  await copyToClipboard(desOutput.value);
  ElMessage.success(t("toolbox.tools.des.copied"));
}

// ---------- URL ----------
type UrlMode = "encode" | "decode";

const urlMode = ref<UrlMode>("encode");
const urlInput = ref("");
const urlOutput = ref("");

interface QueryParam {
  key: string;
  value: string;
}

/** 解码结果（或原输入）是合法 URL 时展开查询参数 */
const urlParams = computed<QueryParam[]>(() => {
  const source = urlMode.value === "decode" ? urlOutput.value || urlInput.value : urlInput.value;
  if (!source || !/^https?:\/\//i.test(source.trim())) {
    return [];
  }
  try {
    const url = new URL(source.trim());
    return Array.from(url.searchParams.entries()).map(([key, value]) => ({ key, value }));
  } catch {
    return [];
  }
});

function urlConvert() {
  const text = urlInput.value;
  if (!text.trim()) {
    ElMessage.warning(t("toolbox.tools.url.emptyWarn"));
    return;
  }
  try {
    // encodeURI/decodeURI 保留 URL 结构字符（/ ? & =），中文与空格安全互转
    urlOutput.value = urlMode.value === "encode" ? encodeURI(text) : decodeURI(text);
  } catch {
    urlOutput.value = "";
    ElMessage.error(t("toolbox.tools.url.invalid"));
  }
}

/** 组件级全编码（含 / ? & = 全部转义，适合单个参数值） */
function urlConvertComponent() {
  const text = urlInput.value;
  if (!text.trim()) {
    ElMessage.warning(t("toolbox.tools.url.emptyWarn"));
    return;
  }
  urlOutput.value = encodeURIComponent(text);
}

function urlSwap() {
  if (!urlOutput.value) {
    return;
  }
  urlInput.value = urlOutput.value;
  urlOutput.value = "";
  urlMode.value = urlMode.value === "encode" ? "decode" : "encode";
  urlConvert();
}

async function urlCopy() {
  await copyToClipboard(urlOutput.value);
  ElMessage.success(t("toolbox.tools.url.copied"));
}

async function urlCopyParam(param: QueryParam) {
  await copyToClipboard(`${param.key}=${param.value}`);
  ElMessage.success(t("toolbox.tools.url.copied"));
}
</script>

<template>
  <div class="view-root">
    <!-- 页签（Base64 / URL / DES）传送到工具箱标题栏右端（与左端标题两端展示） -->
    <Teleport to="#toolbox-toolbar-extra">
      <el-radio-group size="small" :model-value="tab" @change="(v: string | number | boolean) => (tab = v as CodecTab)">
        <el-radio-button v-for="item in TABS" :key="item.id" :value="item.id">
          {{ t(item.key) }}
        </el-radio-button>
      </el-radio-group>
    </Teleport>

    <el-scrollbar class="view-scroll">
      <!-- Base64 子面板 -->
      <div v-show="tab === 'base64'" class="px-2.5 pb-2">
        <div class="flex mb-2.5">
          <div class="flex gap-1">
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                b64Mode === 'encode'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="b64Mode = 'encode'"
            >
              {{ t("toolbox.tools.base64.encode") }}
            </button>
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                b64Mode === 'decode'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="b64Mode = 'decode'"
            >
              {{ t("toolbox.tools.base64.decode") }}
            </button>
          </div>
        </div>

        <el-input
          v-model="b64Input"
          type="textarea"
          :rows="4"
          :placeholder="t('toolbox.tools.base64.inputPh')"
        />
        <div class="flex gap-2 mt-2.5">
          <el-button type="primary" size="small" @click="b64Convert">
            {{
              b64Mode === "encode"
                ? t("toolbox.tools.base64.encode")
                : t("toolbox.tools.base64.decode")
            }}
          </el-button>
          <el-button size="small" :icon="Sort" :disabled="!b64Output" @click="b64Swap">
            {{ t("toolbox.tools.base64.swap") }}
          </el-button>
        </div>
        <el-input
          v-model="b64Output"
          type="textarea"
          :rows="4"
          readonly
          :placeholder="t('toolbox.tools.base64.outputPh')"
          class="mt-2.5"
        />
        <div v-if="b64Output" class="flex justify-end mt-1.5">
          <el-button size="small" text type="primary" :icon="DocumentCopy" @click="b64Copy">
            {{ t("toolbox.tools.base64.copyResult") }}
          </el-button>
        </div>
      </div>

      <!-- DES 子面板 -->
      <div v-show="tab === 'des'" class="px-2.5 pb-2">
        <div class="flex mb-2.5">
          <div class="flex gap-1">
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                desMode === 'encrypt'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="desMode = 'encrypt'"
            >
              {{ t("toolbox.tools.des.encrypt") }}
            </button>
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                desMode === 'decrypt'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="desMode = 'decrypt'"
            >
              {{ t("toolbox.tools.des.decrypt") }}
            </button>
          </div>
        </div>

        <el-input
          v-model="desKey"
          :placeholder="t('toolbox.tools.des.keyPh')"
          maxlength="32"
          clearable
          class="mb-2.5"
        >
          <template #prefix>
            <el-icon><Lock /></el-icon>
          </template>
        </el-input>
        <el-input
          v-model="desInput"
          type="textarea"
          :rows="4"
          :placeholder="
            desMode === 'encrypt'
              ? t('toolbox.tools.des.plainPh')
              : t('toolbox.tools.des.cipherPh')
          "
          class="mb-2.5"
        />
        <div class="flex gap-2 mb-2.5">
          <el-button type="primary" size="small" @click="desConvert">
            {{
              desMode === "encrypt"
                ? t("toolbox.tools.des.encrypt")
                : t("toolbox.tools.des.decrypt")
            }}
          </el-button>
        </div>
        <el-input
          v-model="desOutput"
          type="textarea"
          :rows="4"
          readonly
          :placeholder="t('toolbox.tools.des.outputPh')"
        />
        <div v-if="desOutput" class="flex justify-end mt-1.5">
          <el-button size="small" text type="primary" :icon="DocumentCopy" @click="desCopy">
            {{ t("toolbox.tools.des.copyResult") }}
          </el-button>
        </div>
      </div>

      <!-- URL 子面板 -->
      <div v-show="tab === 'url'" class="px-2.5 pb-2">
        <div class="flex mb-2.5">
          <div class="flex gap-1">
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                urlMode === 'encode'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="urlMode = 'encode'"
            >
              {{ t("toolbox.tools.url.encode") }}
            </button>
            <button
              class="text-xs px-3 py-1 rounded-full cursor-pointer transition-all duration-150 ease-[ease]"
              :class="
                urlMode === 'decode'
                  ? 'border-[color-mix(in_srgb,var(--dp-accent)_45%,transparent)] bg-dp-tag-soft font-medium text-[var(--dp-accent-text)]'
                  : 'border-dp-card-border bg-dp-card-bg text-dp-muted'
              "
              @click="urlMode = 'decode'"
            >
              {{ t("toolbox.tools.url.decode") }}
            </button>
          </div>
        </div>

        <el-input
          v-model="urlInput"
          type="textarea"
          :rows="4"
          :placeholder="t('toolbox.tools.url.inputPh')"
          class="mb-2.5"
        />

        <div class="flex gap-2 mb-2.5">
          <el-button type="primary" size="small" @click="urlConvert">
            {{ urlMode === "encode" ? t("toolbox.tools.url.encode") : t("toolbox.tools.url.decode") }}
          </el-button>
          <el-button size="small" @click="urlConvertComponent">
            {{ t("toolbox.tools.url.encodeAll") }}
          </el-button>
          <el-button size="small" :icon="Sort" :disabled="!urlOutput" @click="urlSwap">
            {{ t("toolbox.tools.url.swap") }}
          </el-button>
        </div>

        <el-input
          v-model="urlOutput"
          type="textarea"
          :rows="4"
          readonly
          :placeholder="t('toolbox.tools.url.outputPh')"
          class="mb-1.5"
        />
        <div v-if="urlOutput" class="flex justify-end mb-2.5">
          <el-button size="small" text type="primary" :icon="DocumentCopy" @click="urlCopy">
            {{ t("toolbox.tools.url.copyResult") }}
          </el-button>
        </div>

        <!-- 查询参数表 -->
        <template v-if="urlParams.length > 0">
          <div class="text-[11px] text-dp-muted mb-1.5">{{ t("toolbox.tools.url.params") }}</div>
          <div
            v-for="(param, i) in urlParams"
            :key="i"
            class="flex items-center gap-2 px-2.5 py-1.5 mb-1 rounded-lg bg-dp-card-bg border border-dp-card-border group"
          >
            <span class="max-w-[40%] truncate font-mono text-[11px] text-dp-accent">{{ param.key }}</span>
            <span class="flex-1 min-w-0 truncate font-mono text-[11px] text-dp-primary">{{ param.value }}</span>
            <button
              type="button"
              class="shrink-0 text-dp-tertiary cursor-pointer opacity-0 group-hover:opacity-100 transition-all hover:text-dp-accent"
              :title="t('toolbox.tools.url.copyResult')"
              @click="urlCopyParam(param)"
            >
              <el-icon :size="13"><DocumentCopy /></el-icon>
            </button>
          </div>
        </template>
      </div>
    </el-scrollbar>
  </div>
</template>
