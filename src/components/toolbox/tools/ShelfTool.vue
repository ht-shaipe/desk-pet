<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { Box, Close, CopyDocument, FolderOpened, Plus, TopRight, View } from "@element-plus/icons-vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { copyFileToClipboard, shelfAdd, shelfClear, shelfList, shelfOpen, shelfRemove, previewPath } from "@/api/shelf";
import { dragOut } from "@/lib/dragOut";
import type { ShelfItem } from "@/types";

const { t } = useI18n();
const items = ref<ShelfItem[]>([]);
let unlisten: UnlistenFn | undefined;

async function load() {
  items.value = await shelfList();
}

async function addFiles() {
  try {
    const picked = await open({ multiple: true });
    if (!picked || typeof picked === "string") {
      return;
    }
    items.value = await shelfAdd(picked);
    ElMessage.success(t("toolbox.tools.shelf.added", { n: picked.length }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function remove(id: number) {
  await shelfRemove(id);
  await load();
}

async function clearAll() {
  if (!items.value.length) {
    return;
  }
  try {
    await ElMessageBox.confirm(
      t("toolbox.tools.shelf.clearConfirm"),
      t("toolbox.tools.shelf.clear"),
      { type: "warning" },
    );
  } catch {
    return;
  }
  await shelfClear();
  await load();
}

function reveal(path: string) {
  void invoke("reveal_path", { path });
}

function space(path: string) {
  void previewPath(path);
}

function openFile(path: string) {
  void shelfOpen(path);
}

function onDragStart(path: string) {
  void dragOut([path], "copy");
}

async function copyFile(path: string) {
  try {
    await copyFileToClipboard(path);
    ElMessage.success(t("toolbox.tools.shelf.copied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

onMounted(async () => {
  await load();
  // 拖入：拖到本窗口即加入暂存架（原文件不动）
  unlisten = await getCurrentWindow().onDragDropEvent((e) => {
    if (e.payload.type === "drop" && e.payload.paths.length) {
      void shelfAdd(e.payload.paths).then((list) => {
        items.value = list;
      });
    }
  });
});

onBeforeUnmount(() => unlisten?.());
</script>

<template>
  <div class="view-root">
    <el-scrollbar class="view-scroll">
      <div class="p-2.5 bg-dp-card-bg border border-dp-card-border rounded-[10px]">
        <div class="flex items-center gap-1.5">
          <span class="text-xs font-medium text-dp-primary flex-1">
            {{ t("toolbox.tools.shelf.title") }}
          </span>
          <el-button size="small" :icon="Plus" @click="addFiles">
            {{ t("toolbox.tools.shelf.add") }}
          </el-button>
          <el-button
            size="small"
            text
            type="danger"
            :disabled="!items.length"
            @click="clearAll"
          >
            {{ t("toolbox.tools.shelf.clear") }}
          </el-button>
        </div>
        <div class="mt-1 text-[11px] text-dp-tertiary leading-[1.6]">
          {{ t("toolbox.tools.shelf.dropHint") }}
        </div>

        <div class="mt-2 flex flex-col gap-1">
          <div
            v-for="it in items"
            :key="it.id"
            class="group flex items-center gap-1.5 px-2 py-1.5 rounded-md border border-dp-card-border bg-dp-btn-bg cursor-grab active:cursor-grabbing"
            draggable="true"
            @dragstart="onDragStart(it.path)"
          >
            <el-icon :size="13" class="shrink-0 text-dp-muted"><Box /></el-icon>
            <div class="min-w-0 flex-1">
              <div class="truncate text-[12px] text-dp-primary" :title="it.path">{{ it.name }}</div>
              <div class="truncate text-[10px] text-dp-tertiary" :title="it.path">{{ it.path }}</div>
            </div>
            <el-button
              size="small"
              text
              :icon="View"
              :title="t('toolbox.tools.shelf.preview')"
              @click="space(it.path)"
            />
            <el-button
              size="small"
              text
              :icon="CopyDocument"
              :title="t('toolbox.tools.shelf.copyFile')"
              @click="copyFile(it.path)"
            />
            <el-button
              size="small"
              text
              :icon="FolderOpened"
              :title="t('toolbox.tools.shelf.reveal')"
              @click="reveal(it.path)"
            />
            <el-button
              size="small"
              text
              :icon="TopRight"
              :title="t('toolbox.tools.shelf.open')"
              @click="openFile(it.path)"
            />
            <el-button size="small" text type="danger" :icon="Close" @click="remove(it.id)" />
          </div>
          <el-empty
            v-if="!items.length"
            :description="t('toolbox.tools.shelf.empty')"
            :image-size="56"
          />
        </div>
      </div>
    </el-scrollbar>
  </div>
</template>
