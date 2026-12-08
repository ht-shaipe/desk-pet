<script setup lang="ts">
import { ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { CircleClose, Folder, FolderOpened, Search } from "@element-plus/icons-vue";
import { open } from "@tauri-apps/plugin-dialog";
import { fileLockHolders, processTerminate, type FileHolder } from "@/api/netTools";
/**
 * 工具箱「文件占用」：选择/拖入文件或文件夹 → 列出占用它的进程 → 确认后结束。
 */
const { t } = useI18n();

const path = ref("");
const holders = ref<FileHolder[]>([]);
/** 是否已查询过（区分「未查询」与「查无占用」两种空态） */
const queried = ref(false);
const loading = ref(false);

async function query() {
  const target = path.value.trim();
  if (!target || loading.value) return;
  loading.value = true;
  try {
    holders.value = await fileLockHolders(target);
    queried.value = true;
  } catch (e) {
    ElMessage.error(t("toolbox.tools.filelock.loadFailed", { err: String(e) }));
  } finally {
    loading.value = false;
  }
}

/** 系统对话框选择文件（plugin-dialog），选中后直接查询。 */
async function pickFile() {
  const picked = await open({ multiple: false });
  if (typeof picked !== "string" || !picked) return;
  path.value = picked;
  await query();
}

/** 系统对话框选择文件夹，选中后直接查询。 */
async function pickDir() {
  const picked = await open({ directory: true });
  if (typeof picked !== "string" || !picked) return;
  path.value = picked;
  await query();
}

/** 拖入文件/文件夹：Tauri webview（dragDropEnabled）可能拦截 drop 事件，
 *  取不到路径就静默降级为按钮选择，不报错。 */
function onDrop(event: DragEvent) {
  const file = event.dataTransfer?.files[0] as (File & { path?: string }) | undefined;
  const dropped = file?.path;
  if (!dropped) return;
  path.value = dropped;
  void query();
}

async function terminate(h: FileHolder) {
  try {
    await ElMessageBox.confirm(
      t("toolbox.tools.filelock.terminateConfirm", { name: h.pname, pid: h.pid }),
    );
  } catch {
    return; // 取消结束：静默
  }
  try {
    await processTerminate(h.pid);
    ElMessage.success(t("toolbox.tools.filelock.terminated"));
  } catch (e) {
    ElMessage.error(t("toolbox.tools.filelock.loadFailed", { err: String(e) }));
    return;
  }
  await query();
}
</script>

<template>
  <div class="view-root" @dragover.prevent @drop.prevent="onDrop">
    <el-scrollbar class="view-scroll">
      <div class="px-2.5 pb-2">
        <!-- 说明 + 查询区（合并一张卡） -->
        <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2">
          <div class="mb-1.5 text-[10px] leading-[1.7] text-dp-muted">
            {{ t("toolbox.tools.filelock.intro") }}
          </div>
          <div class="flex items-center gap-1.5">
            <el-input
              v-model="path"
              size="small"
              :placeholder="t('toolbox.tools.filelock.ph')"
              :disabled="loading"
              clearable
              @keyup.enter="() => void query()"
            />
            <el-button size="small" :icon="FolderOpened" @click="() => void pickFile()">
              {{ t("toolbox.tools.filelock.pick") }}
            </el-button>
            <el-button size="small" :icon="Folder" @click="() => void pickDir()">
              {{ t("toolbox.tools.filelock.pickDir") }}
            </el-button>
            <el-button
              size="small"
              type="primary"
              :icon="Search"
              :loading="loading"
              @click="() => void query()"
            >
              {{ t("toolbox.tools.filelock.query") }}
            </el-button>
          </div>
        </section>

        <!-- 结果列表 / 空态 -->
        <section class="rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2 py-2">
          <template v-if="holders.length">
            <div class="mb-1 px-0.5 text-[10px] text-dp-muted">
              {{ t("toolbox.tools.filelock.count", { n: holders.length }) }}
            </div>
            <div class="flex flex-col divide-y divide-dp-divider">
              <div
                v-for="h in holders"
                :key="h.pid"
                class="flex items-center gap-2 py-[7px] pl-1 pr-0.5 transition-colors first:pt-1 hover:bg-dp-hover-bg motion-reduce:transition-none"
              >
                <div class="min-w-0 flex-1">
                  <!-- 进程行：进程名 + PID -->
                  <div class="flex min-w-0 items-center gap-1.5">
                    <span
                      class="min-w-0 truncate text-[11px] font-medium text-dp-primary"
                      :title="h.bundle ?? h.pname"
                    >
                      {{ h.pname }}
                    </span>
                    <span
                      class="shrink-0 rounded-[4px] bg-dp-btn-bg px-1 py-px text-[9px] tabular-nums leading-[1.5] text-dp-muted"
                    >
                      PID {{ h.pid }}
                    </span>
                  </div>
                  <!-- 归属 .app 包路径（非应用进程不显示） -->
                  <div
                    v-if="h.bundle"
                    class="mt-[2px] min-w-0 truncate pl-0.5 text-[9.5px] text-dp-tertiary"
                    :title="h.bundle"
                  >
                    {{ h.bundle }}
                  </div>
                </div>
                <el-button
                  size="small"
                  text
                  type="danger"
                  :icon="CircleClose"
                  class="!px-1"
                  @click="() => void terminate(h)"
                />
              </div>
            </div>
          </template>
          <div v-else class="py-6 text-center text-[10.5px] text-dp-muted">
            {{ queried ? t("toolbox.tools.filelock.none") : t("toolbox.tools.filelock.empty") }}
          </div>
        </section>
      </div>
    </el-scrollbar>
  </div>
</template>
