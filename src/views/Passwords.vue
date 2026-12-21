<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { open as openFileDialog, save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import {
  CopyDocument,
  Delete,
  Download,
  Edit,
  Plus,
  Star,
  StarFilled,
} from "@element-plus/icons-vue";
import { copyToClipboard } from "@/api/clipboard";
import PasswordGenerator from "@/components/password/PasswordGenerator.vue";
import { PASSWORD_KINDS, pwdKindOf, type PwdField } from "@/components/password/kinds";
import {
  copyPasswordSecret,
  deletePassword,
  exportPasswords,
  importPasswords,
  importPasswordsCsv,
  listPasswords,
  readPasswordImportFile,
  upsertPassword,
  writePasswordExportFile,
} from "@/api/passwords";
import type { PasswordEntry } from "@/types";

const { t } = useI18n();

/** 密码保险箱：本地轻量加密存储（AES-256-GCM + vault.key），
 *  复制机密不进剪贴板历史且 20s 后自动清除，导出备份为口令真加密。
 *  条目分六类（网站/服务器/数据库/支付/私密笔记/WiFi），字段由 kinds.ts 注册表驱动。 */

const entries = ref<PasswordEntry[]>([]);
const loading = ref(false);

/** 复制机密后剪贴板自动清除的毫秒数。 */
const COPY_TTL_MS = 20_000;

const keyword = ref("");
const kindFilter = ref<string>("");
const categoryFilter = ref<string>("");

/** 现有条目用到的分类（下拉筛选与编辑表单 allow-create 共用）。 */
const categoryOptions = computed(() => [
  ...new Set(entries.value.map((e) => e.category).filter(Boolean)),
].sort((a, b) => a.localeCompare(b)));

/** extra JSON 解析（损坏返回空对象，条目仍可展示）。 */
function parseExtra(entry: PasswordEntry): Record<string, string> {
  if (!entry.extra) {
    return {};
  }
  try {
    const parsed = JSON.parse(entry.extra) as Record<string, string>;
    return typeof parsed === "object" && parsed !== null ? parsed : {};
  } catch {
    return {};
  }
}

/** 类型 + 分类双筛选 + 关键字（标题/用户名/URL/分类/备注/extra 各值）本地过滤。 */
const filtered = computed(() => {
  const k = keyword.value.trim().toLowerCase();
  return entries.value.filter((e) => {
    if (kindFilter.value && e.kind !== kindFilter.value) {
      return false;
    }
    if (categoryFilter.value && e.category !== categoryFilter.value) {
      return false;
    }
    if (!k) {
      return true;
    }
    const extraText = Object.values(parseExtra(e)).join(" ").toLowerCase();
    return (
      e.title.toLowerCase().includes(k) ||
      e.username.toLowerCase().includes(k) ||
      e.url.toLowerCase().includes(k) ||
      e.category.toLowerCase().includes(k) ||
      e.notes.toLowerCase().includes(k) ||
      extraText.includes(k)
    );
  });
});

/** 列表渲染数据：每个条目只解析一次 extra、生成一次 chips。 */
const richEntries = computed(() =>
  filtered.value.map((entry) => ({ entry, chips: chipsOf(entry) })),
);

async function refresh() {
  loading.value = true;
  try {
    entries.value = await listPasswords();
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

function formatTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) {
    return "";
  }
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return d.getFullYear() === now.getFullYear() ? hm : `${d.getFullYear()}-${hm}`;
}

// ---------- 列表操作 ----------

interface SubChip {
  key: string;
  text: string;
  copyValue: string;
  secret: boolean;
  isUrl: boolean;
}

/** 敏感字段掩码：卡号仅露末 4 位，其余统一 ••••。 */
function maskSecret(key: string, value: string): string {
  if (key === "card_number") {
    const tail = value.replace(/\s+/g, "").slice(-4);
    return tail ? `•••• ${tail}` : "••••";
  }
  return "••••";
}

/** 摘要行 chips：extra/明文列字段点击复制；secrets 字段掩码展示、复制自动清；密码列由主按钮覆盖。 */
function chipsOf(entry: PasswordEntry): SubChip[] {
  const kind = pwdKindOf(entry.kind);
  const extra = parseExtra(entry);
  const chips: SubChip[] = [];
  for (const f of kind.fields) {
    if (f.secret === true && f.target === "col") {
      continue;
    }
    let value = "";
    if (f.target === "col") {
      value = f.key === "username" ? entry.username : f.key === "url" ? entry.url : "";
    } else if (f.target === "extra") {
      value = extra[f.key] ?? "";
    } else {
      value = entry.secrets?.[f.key] ?? "";
    }
    if (!value) {
      continue;
    }
    chips.push({
      key: `${entry.id}:${f.key}`,
      text: f.secret === true ? maskSecret(f.key, value) : value,
      copyValue: value,
      secret: f.secret === true,
      isUrl: f.key === "url" && f.target === "col",
    });
  }
  return chips;
}

/** 行内主复制按钮取值：网站/服务器/数据库/笔记/WiFi 为密码，支付为卡号。 */
function primarySecretOf(entry: PasswordEntry): string {
  const kind = pwdKindOf(entry.kind);
  if (kind.primarySecret.target === "col") {
    return kind.primarySecret.key === "password" ? (entry.password ?? "") : "";
  }
  return entry.secrets?.[kind.primarySecret.key] ?? "";
}

async function onCopyPrimary(entry: PasswordEntry) {
  const value = primarySecretOf(entry);
  if (!value) {
    ElMessage.warning(t("passwords.noSecret"));
    return;
  }
  try {
    await copyPasswordSecret(value, COPY_TTL_MS);
    ElMessage.success(t("passwords.copiedAuto"));
  } catch (e) {
    ElMessage.error(t("common.copyFail", { err: String(e) }));
  }
}

async function onCopyChip(chip: SubChip) {
  try {
    await copyToClipboard(chip.copyValue);
    ElMessage.success(t("common.copied"));
  } catch (e) {
    ElMessage.error(t("common.copyFail", { err: String(e) }));
  }
}

async function onCopySecretChip(chip: SubChip) {
  try {
    await copyPasswordSecret(chip.copyValue, COPY_TTL_MS);
    ElMessage.success(t("passwords.copiedAuto"));
  } catch (e) {
    ElMessage.error(t("common.copyFail", { err: String(e) }));
  }
}

async function onToggleFavorite(entry: PasswordEntry) {
  try {
    await upsertPassword({
      ...entry,
      favorite: !entry.favorite,
      password: entry.password,
      update_time: new Date().toISOString().replace("T", " ").slice(0, 19),
    });
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onDelete(entry: PasswordEntry) {
  try {
    await ElMessageBox.confirm(
      t("passwords.deleteConfirm", { title: entry.title || entry.username }),
      t("common.delete"),
      {
        type: "warning",
        confirmButtonText: t("common.confirm"),
        cancelButtonText: t("common.cancel"),
      },
    );
  } catch {
    return;
  }
  try {
    await deletePassword(entry.id);
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

// ---------- 编辑对话框 ----------

const editVisible = ref(false);
const editAdding = ref(false);
const editing = ref<PasswordEntry | null>(null);
/** 当前编辑条目的类型定义（标题图标与动态字段共用）。 */
const editingKind = computed(() => pwdKindOf(editing.value?.kind ?? "website"));
/** 编辑态 extra / secrets 的对象化视图（保存时序列化/合并回 entry）。 */
const editExtra = ref<Record<string, string>>({});
const editSecrets = ref<Record<string, string>>({});

function blankEntry(): PasswordEntry {
  return {
    id: "",
    kind: "website",
    category: "",
    title: "",
    username: "",
    password_enc: "",
    url: "",
    notes: "",
    extra: "",
    secret_fields_enc: "",
    favorite: false,
    create_time: "",
    update_time: "",
    password: "",
    secrets: {},
  };
}

function openAdd() {
  editAdding.value = true;
  editing.value = blankEntry();
  editExtra.value = {};
  editSecrets.value = {};
  editVisible.value = true;
}

function openEdit(entry: PasswordEntry) {
  editAdding.value = false;
  editing.value = { ...entry, secrets: { ...(entry.secrets ?? {}) } };
  editExtra.value = parseExtra(entry);
  editSecrets.value = { ...(entry.secrets ?? {}) };
  editVisible.value = true;
}

function fieldValue(f: PwdField): string {
  const e = editing.value;
  if (!e) {
    return "";
  }
  if (f.target === "col") {
    if (f.key === "username") {
      return e.username;
    }
    if (f.key === "password") {
      return e.password ?? "";
    }
    if (f.key === "url") {
      return e.url;
    }
    return "";
  }
  if (f.target === "extra") {
    return editExtra.value[f.key] ?? "";
  }
  return editSecrets.value[f.key] ?? "";
}

function setFieldValue(f: PwdField, v: string) {
  const e = editing.value;
  if (!e) {
    return;
  }
  if (f.target === "col") {
    if (f.key === "username") {
      e.username = v;
    } else if (f.key === "password") {
      e.password = v;
    } else if (f.key === "url") {
      e.url = v;
    }
    return;
  }
  if (f.target === "extra") {
    editExtra.value[f.key] = v;
  } else {
    editSecrets.value[f.key] = v;
  }
}

async function saveEdit() {
  const form = editing.value;
  if (!form) {
    return;
  }
  if (!form.title.trim()) {
    ElMessage.warning(t("passwords.titleRequired"));
    return;
  }
  try {
    await upsertPassword({
      ...form,
      extra: JSON.stringify(editExtra.value),
      // 编辑未改密码（password 为空）时后端保留原密文
      password: form.password ?? "",
      // secrets 为全量期望状态（含清空），后端据此重加密 secret_fields_enc
      secrets: { ...editSecrets.value },
    });
    editVisible.value = false;
    ElMessage.success(t("common.saved"));
    await refresh();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

// ---------- 导入 / 导出 ----------

type MenuCommand = "export" | "import" | "importCsv";

/** ElMessageBox.prompt 输入口令（inputType=password，非空校验）。 */
async function promptPassphrase(title: string, message: string): Promise<string | null> {
  try {
    const { value } = await ElMessageBox.prompt(message, title, {
      confirmButtonText: t("common.confirm"),
      cancelButtonText: t("common.cancel"),
      inputType: "password",
      inputValidator: (v: string) => (v.trim() ? true : t("passwords.passphraseRequired")),
    });
    return value.trim();
  } catch {
    return null;
  }
}

async function onExport() {
  const passphrase = await promptPassphrase(
    t("passwords.exportTitle"),
    t("passwords.exportPrompt"),
  );
  if (!passphrase) {
    return;
  }
  let content: string;
  try {
    content = await exportPasswords(passphrase);
  } catch (e) {
    ElMessage.error(t("passwords.exportFail", { err: String(e) }));
    return;
  }
  const date = new Date().toISOString().slice(0, 10);
  const picked = await saveFileDialog({ defaultPath: `passwords_backup_${date}.json` });
  if (!picked || typeof picked !== "string") {
    return;
  }
  try {
    await writePasswordExportFile(picked, content);
    ElMessage.success(t("passwords.exportSaved"));
  } catch (e) {
    ElMessage.error(t("passwords.exportFail", { err: String(e) }));
  }
}

async function onImport() {
  const picked = await openFileDialog({
    multiple: false,
    filters: [{ name: "JSON", extensions: ["json"] }],
  });
  if (typeof picked !== "string" || !picked) {
    return;
  }
  let content: string;
  try {
    content = await readPasswordImportFile(picked);
  } catch (e) {
    ElMessage.error(t("passwords.importFail", { err: String(e) }));
    return;
  }
  const passphrase = await promptPassphrase(
    t("passwords.importTitle"),
    t("passwords.importPrompt"),
  );
  if (!passphrase) {
    return;
  }
  try {
    const n = await importPasswords(content, passphrase);
    ElMessage.success(t("passwords.importOk", { n }));
    await refresh();
  } catch (e) {
    ElMessage.error(t("passwords.importFail", { err: String(e) }));
  }
}

async function onImportCsv() {
  const picked = await openFileDialog({
    multiple: false,
    filters: [{ name: "CSV", extensions: ["csv"] }],
  });
  if (typeof picked !== "string" || !picked) {
    return;
  }
  try {
    const content = await readPasswordImportFile(picked);
    const n = await importPasswordsCsv(content);
    ElMessage.success(t("passwords.importCsvOk", { n }));
    await refresh();
  } catch (e) {
    ElMessage.error(t("passwords.importFail", { err: String(e) }));
  }
}

function onMenuCommand(cmd: MenuCommand) {
  if (cmd === "export") {
    void onExport();
  } else if (cmd === "import") {
    void onImport();
  } else if (cmd === "importCsv") {
    void onImportCsv();
  }
}

onMounted(() => {
  void refresh();
});
</script>

<template>
  <div class="view-root">
    <div class="view-toolbar">
      <el-input
        v-model="keyword"
        size="small"
        clearable
        :placeholder="t('passwords.searchPh')"
        class="min-w-0 [&_.el-input\_\_inner]:text-[12px]"
      />
      <el-select
        v-model="kindFilter"
        size="small"
        clearable
        :placeholder="t('passwords.allKinds')"
        class="shrink-0 w-[80px] [&_.el-input\_\_inner]:text-[12px]"
        :teleported="false"
      >
        <el-option v-for="k in PASSWORD_KINDS" :key="k.key" :label="t(k.labelKey)" :value="k.key" />
      </el-select>
      <el-select
        v-model="categoryFilter"
        size="small"
        clearable
        :placeholder="t('passwords.allCats')"
        class="shrink-0 w-[92px] [&_.el-input\_\_inner]:text-[12px]"
        :teleported="false"
      >
        <el-option v-for="c in categoryOptions" :key="c" :label="c" :value="c" />
      </el-select>
      <el-dropdown trigger="click" @command="(c: MenuCommand) => onMenuCommand(c)">
        <el-tooltip
          :content="t('passwords.menuTitle')"
          placement="bottom"
          :show-after="300"
          :teleported="false"
          effect="light"
          popper-class="dp-tip"
        >
          <el-button size="small" text class="!p-0" :icon="Download" />
        </el-tooltip>
        <template #dropdown>
          <el-dropdown-menu class="!text-[12px]">
            <el-dropdown-item command="export">{{ t("passwords.menuExport") }}</el-dropdown-item>
            <el-dropdown-item command="import">{{ t("passwords.menuImport") }}</el-dropdown-item>
            <el-dropdown-item command="importCsv" divided>{{ t("passwords.menuImportCsv") }}</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
      <el-tooltip
        :content="t('passwords.add')"
        placement="bottom"
        :show-after="300"
        :teleported="false"
        effect="light"
        popper-class="dp-tip"
      >
        <el-button size="small" text class="!p-0 !pr-1.5" :icon="Plus" @click="openAdd" />
      </el-tooltip>
    </div>
    <el-scrollbar class="view-scroll">
      <el-empty
        v-if="filtered.length === 0"
        :description="entries.length > 0 ? t('passwords.noMatch') : t('passwords.empty')"
        :image-size="60"
      />
      <div
        v-for="item in richEntries"
        :key="item.entry.id"
        class="group relative mb-1.5 cursor-pointer rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2 transition-[border-color,box-shadow] duration-150 ease-[ease] hover:border-dp-card-hover-border hover:shadow-dp-card-hover focus-visible:border-dp-card-hover-border"
        tabindex="0"
        @click="openEdit(item.entry)"
        @keydown.enter.prevent="openEdit(item.entry)"
      >
        <div class="flex min-w-0 items-center gap-2">
          <span
            class="relative inline-flex size-7 shrink-0 items-center justify-center rounded-[8px] bg-dp-tag-soft text-dp-accent"
          >
            <el-icon :size="14"><component :is="pwdKindOf(item.entry.kind).icon" /></el-icon>
            <el-icon
              v-if="item.entry.favorite"
              :size="9"
              class="absolute -right-0.5 -top-0.5 text-[#f5c518]"
            >
              <StarFilled />
            </el-icon>
          </span>
          <span
            class="min-w-0 flex-1 truncate text-[13px] font-medium text-dp-primary"
            :title="item.entry.title || item.entry.username"
          >
            {{ item.entry.title || item.entry.username }}
          </span>
          <span
            v-if="item.entry.category"
            class="max-w-[88px] shrink-0 truncate rounded-[4px] bg-dp-tag-soft px-1.5 py-0.5 text-[10px] leading-none text-dp-tertiary"
            :title="item.entry.category"
          >
            {{ item.entry.category }}
          </span>
          <span class="shrink-0 text-[10px] tabular-nums text-dp-tertiary">
            {{ formatTime(item.entry.update_time) }}
          </span>
        </div>

        <div class="mt-1 flex min-w-0 items-center gap-1 pl-9 text-[11px] text-dp-tertiary">
          <template v-for="(chip, i) in item.chips.slice(0, 3)" :key="chip.key">
            <span v-if="i > 0" class="shrink-0 text-dp-divider" aria-hidden="true">·</span>
            <span
              class="min-w-0 truncate transition-colors duration-150 ease-[ease] hover:text-dp-accent"
              :title="chip.secret ? t('passwords.copySecretAuto') : chip.text"
              @click.stop="chip.secret ? onCopySecretChip(chip) : onCopyChip(chip)"
            >
              {{ chip.isUrl ? chip.text.replace(/^https?:\/\//, "") : chip.text }}
            </span>
          </template>
          <span
            v-if="item.chips.length > 3"
            class="shrink-0"
            :title="item.chips.slice(3).map((chip) => chip.text).join(' · ')"
          >
            +{{ item.chips.length - 3 }}
          </span>
          <span v-if="item.entry.notes" class="min-w-0 flex-1 truncate" :title="item.entry.notes">
            {{ item.entry.notes }}
          </span>
          <span
            class="ml-auto inline-flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity duration-150 ease-[ease] group-hover:opacity-100 group-focus-within:opacity-100"
          >
            <span
              class="inline-flex cursor-pointer items-center rounded-[5px] p-[3px] transition-colors duration-150 ease-[ease] hover:bg-dp-tag-soft"
              :class="item.entry.favorite ? 'text-[#f5c518]' : 'text-dp-muted hover:text-[#f5c518]'"
              :title="item.entry.favorite ? t('passwords.unfavorite') : t('passwords.favorite')"
              @click.stop="onToggleFavorite(item.entry)"
            >
              <el-icon :size="12">
                <StarFilled v-if="item.entry.favorite" />
                <Star v-else />
              </el-icon>
            </span>
            <el-tooltip
              :content="t(pwdKindOf(item.entry.kind).copyLabelKey)"
              placement="bottom"
              :show-after="300"
              :teleported="false"
              effect="light"
              popper-class="dp-tip"
            >
              <span
                class="inline-flex cursor-pointer items-center rounded-[5px] p-[3px] text-dp-muted transition-colors duration-150 ease-[ease] hover:bg-dp-tag-soft hover:text-dp-accent"
                @click.stop="onCopyPrimary(item.entry)"
              >
                <el-icon :size="12"><CopyDocument /></el-icon>
              </span>
            </el-tooltip>
            <span
              class="inline-flex cursor-pointer items-center rounded-[5px] p-[3px] text-dp-muted transition-colors duration-150 ease-[ease] hover:bg-dp-tag-soft hover:text-dp-accent"
              :title="t('passwords.edit')"
              @click.stop="openEdit(item.entry)"
            >
              <el-icon :size="12"><Edit /></el-icon>
            </span>
            <span
              class="inline-flex cursor-pointer items-center rounded-[5px] p-[3px] text-dp-muted transition-colors duration-150 ease-[ease] hover:bg-dp-danger-soft hover:text-[var(--el-color-danger)]"
              :title="t('common.delete')"
              @click.stop="onDelete(item.entry)"
            >
              <el-icon :size="12"><Delete /></el-icon>
            </span>
          </span>
        </div>
      </div>
      <div v-if="entries.length > 0" class="px-1 py-2 text-[10px] leading-[1.5] text-dp-tertiary select-none">
        {{ t("passwords.securityNote") }}
      </div>
    </el-scrollbar>

    <!-- 新增 / 编辑 -->
    <el-dialog
      v-model="editVisible"
      width="min(380px, calc(100vw - 24px))"
      :teleported="false"
      class="dp-dialog-compact"
    >
      <template #header>
        <div class="flex min-w-0 items-center gap-2.5 pr-6">
          <span
            class="inline-flex size-6 shrink-0 items-center justify-center rounded-[8px] bg-dp-tag-soft text-dp-accent"
          >
            <el-icon :size="13"><component :is="editingKind.icon" /></el-icon>
          </span>
          <span class="truncate text-[13px] font-semibold text-dp-secondary">
            {{ editAdding ? t("passwords.addTitle") : t("passwords.editTitle") }}
          </span>
        </div>
      </template>
      <el-scrollbar class="dp-scroll pr-1">
        <el-form
          v-if="editing"
          label-position="left"
          label-width="auto"
          size="small"
          class="dp-form"
        >
          <!-- 类型：图标瓦片，选中即切换下方字段 -->
          <div class="mb-1.5">
            <div class="mb-1 text-[10px] leading-[1.3] text-dp-tertiary">
              {{ t("passwords.fKind") }}
            </div>
            <div class="grid grid-cols-3 gap-1.5">
              <button
                v-for="k in PASSWORD_KINDS"
                :key="k.key"
                type="button"
                class="flex h-[26px] cursor-pointer items-center gap-1.5 rounded-[7px] border px-1.5 text-[11px] leading-none transition-[background,border-color,color] duration-150"
                :class="
                  editing.kind === k.key
                    ? 'border-[color-mix(in_srgb,var(--dp-accent)_55%,transparent)] bg-dp-tag-soft text-dp-accent'
                    : 'border-dp-card-border bg-transparent text-dp-tertiary hover:border-dp-card-hover-border hover:text-dp-secondary'
                "
                @click="editing.kind = k.key"
              >
                <el-icon :size="12" class="shrink-0"><component :is="k.icon" /></el-icon>
                <span class="truncate">{{ t(k.labelKey) }}</span>
              </button>
            </div>
          </div>
          <el-form-item :label="t('passwords.fieldTitle')" required>
            <el-input
              v-model="editing.title"
              :placeholder="t('passwords.fieldTitlePh')"
              class="[&_.el-input\_\_inner]:text-[13px] [&_.el-input\_\_inner]:font-medium"
            />
          </el-form-item>
          <el-form-item :label="t('passwords.fieldCategory')">
            <el-select
              v-model="editing.category"
              filterable
              allow-create
              default-first-option
              clearable
              class="w-full"
              :teleported="false"
              :placeholder="t('passwords.fieldCategoryPh')"
            >
              <el-option v-for="c in categoryOptions" :key="c" :value="c" :label="c" />
            </el-select>
          </el-form-item>

          <div
            class="mb-1 mt-0.5 flex items-center gap-1.5 text-[10px] font-semibold tracking-[0.03em] text-dp-secondary"
          >
            <span class="size-1 shrink-0 rounded-full bg-dp-accent" aria-hidden="true" />
            {{ t("passwords.sectionCredentials") }}
            <span class="h-px flex-1 bg-dp-divider" aria-hidden="true" />
          </div>
          <div class="grid grid-cols-2 gap-x-2.5">
            <el-form-item
              v-for="f in editingKind.fields"
              :key="f.key"
              :label="t(f.labelKey)"
              :class="f.span === 'half' ? '' : 'col-span-2'"
            >
              <el-select
                v-if="f.type === 'select'"
                :model-value="fieldValue(f)"
                filterable
                allow-create
                default-first-option
                clearable
                class="w-full"
                :teleported="false"
                @update:model-value="(v: string) => setFieldValue(f, v)"
              >
                <el-option v-for="o in f.options ?? []" :key="o" :value="o" :label="o" />
              </el-select>
              <el-input
                v-else-if="f.secret"
                :model-value="fieldValue(f)"
                type="password"
                show-password
                autocomplete="new-password"
                :placeholder="
                  f.key === 'password' && !editAdding ? t('passwords.fieldPasswordPh') : undefined
                "
                @update:model-value="(v: string) => setFieldValue(f, v)"
              >
                <!-- 生成器收进输入框尾部，不再单独占一列 -->
                <template v-if="f.generator" #suffix>
                  <PasswordGenerator @use="(pw: string) => setFieldValue(f, pw)" />
                </template>
              </el-input>
              <el-input
                v-else
                :model-value="fieldValue(f)"
                @update:model-value="(v: string) => setFieldValue(f, v)"
              />
            </el-form-item>
          </div>

          <div
            class="mb-1 mt-1 flex items-center gap-1.5 text-[10px] font-semibold tracking-[0.03em] text-dp-secondary"
          >
            <span class="size-1 shrink-0 rounded-full bg-dp-accent" aria-hidden="true" />
            {{ t("passwords.fieldNotes") }}
            <span class="h-px flex-1 bg-dp-divider" aria-hidden="true" />
          </div>
          <el-input
            v-model="editing.notes"
            type="textarea"
            :autosize="{ minRows: editing.kind === 'note' ? 4 : 2, maxRows: 6 }"
            :placeholder="t('passwords.fieldNotesPh')"
          />
        </el-form>
      </el-scrollbar>
      <template #footer>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="inline-flex h-6 cursor-pointer items-center gap-1 rounded-full border px-2.5 text-[11px] leading-none transition-colors duration-150"
            :class="
              editing?.favorite
                ? 'border-[#f5c51866] bg-[#f5c5181a] text-[#f5c518]'
                : 'border-dp-card-border bg-transparent text-dp-tertiary hover:border-[#f5c51866] hover:text-[#f5c518]'
            "
            :title="editing?.favorite ? t('passwords.unfavorite') : t('passwords.favorite')"
            @click="editing && (editing.favorite = !editing.favorite)"
          >
            <el-icon :size="11">
              <StarFilled v-if="editing?.favorite" />
              <Star v-else />
            </el-icon>
            {{ t("passwords.favorite") }}
          </button>
          <el-button size="small" class="ml-auto" @click="editVisible = false">
            {{ t("common.cancel") }}
          </el-button>
          <el-button size="small" type="primary" @click="saveEdit">
            {{ t("common.confirm") }}
          </el-button>
        </div>
      </template>
    </el-dialog>

  </div>
</template>
