<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { CircleClose, Right, Search, VideoPause } from "@element-plus/icons-vue";
import {
  portConnections,
  portScanLocalIp,
  portScanParse,
  portScanSingle,
  processTerminate,
  type PortConnection,
} from "@/api/netTools";
import { launchItem } from "@/api/launcher";

/**
 * 工具箱「端口工具」：
 * - 本机连接：按端口筛选 TCP/UDP 连接及所属进程，确认后可直接结束进程；
 * - 端口扫描：TCP connect 扫描 IP 范围 × 端口列表，前端并发调度支持进度与停止。
 */
const { t } = useI18n();

const mode = ref<"conn" | "scan">("conn");

/* ---------- 本机连接 ---------- */

const port = ref<number | null>(null);
const conns = ref<PortConnection[]>([]);
/** 是否已查询过（区分「未查询」与「查无匹配」两种空态） */
const queried = ref(false);
const loading = ref(false);

/** 协议徽标配色：TCP 蓝（EP primary）、UDP 灰。 */
function protoClass(proto: string): string {
  return proto === "TCP" ? "bg-[#409eff]/12 text-[#409eff]" : "bg-dp-btn-bg text-dp-muted";
}

/** 状态徽标配色：LISTEN 橙（EP warning）、ESTABLISHED 绿（EP success）、其余灰。 */
function stateClass(state: string): string {
  if (state === "LISTEN") return "bg-[#e6a23c]/15 text-[#e6a23c]";
  if (state === "ESTABLISHED") return "bg-[#67c23a]/15 text-[#67c23a]";
  return "bg-dp-btn-bg text-dp-muted";
}

/** 校验并归一化端口：1-65535 整数；非法输入清空（留空 = 查全部）。 */
function normalizePort(): number | null {
  const raw =
    typeof port.value === "number" ? port.value : Number.parseInt(String(port.value ?? ""), 10);
  if (Number.isInteger(raw) && raw >= 1 && raw <= 65535) {
    return raw;
  }
  port.value = null;
  return null;
}

async function query() {
  if (loading.value) return;
  const target = normalizePort();
  loading.value = true;
  try {
    conns.value = await portConnections(target);
    queried.value = true;
  } catch (e) {
    ElMessage.error(t("toolbox.tools.port.loadFailed", { err: String(e) }));
  } finally {
    loading.value = false;
  }
}

async function terminate(c: PortConnection) {
  try {
    await ElMessageBox.confirm(
      t("toolbox.tools.port.terminateConfirm", { name: c.pname, pid: c.pid }),
    );
  } catch {
    return; // 取消结束：静默
  }
  try {
    await processTerminate(c.pid);
    ElMessage.success(t("toolbox.tools.port.terminated"));
  } catch (e) {
    ElMessage.error(t("toolbox.tools.port.loadFailed", { err: String(e) }));
    return;
  }
  await query();
}

/* ---------- 端口扫描 ---------- */

/** 单个扫描目标的前端状态 */
interface ScanTarget {
  ip: string;
  port: number;
  status: "pending" | "open" | "closed";
  latencyMs: number | null;
}

/** 前端并发数（每个 worker 串行拉取，总并发 = worker 数） */
const CONCURRENCY = 32;

const ipRange = ref("");
const portsStr = ref("80,443");
const timeoutMs = ref(500);
const showOpenOnly = ref(false);
const scanLoading = ref(false);
/** 停止标志：置位后 worker 取完当前目标即退出，未开始的保持 pending */
const scanStopped = ref(false);
const targets = ref<ScanTarget[]>([]);

const doneCount = computed(() => targets.value.filter((i) => i.status !== "pending").length);
const openCount = computed(() => targets.value.filter((i) => i.status === "open").length);
const progress = computed(() =>
  targets.value.length > 0 ? Math.round((doneCount.value / targets.value.length) * 100) : 0,
);
const shownTargets = computed(() =>
  showOpenOnly.value ? targets.value.filter((i) => i.status === "open") : targets.value,
);

onMounted(async () => {
  // 预填本机所在 /24 网段（探测失败保持空串由占位符示例）
  try {
    const ip = await portScanLocalIp();
    const prefix = ip.replace(/\.\d+$/, "");
    if (prefix) ipRange.value = `${prefix}.1-254`;
  } catch {
    // 无默认路由 / 无 IPv4：留空
  }
});

async function runScan() {
  if (scanLoading.value) return;
  let parsed;
  try {
    parsed = await portScanParse(ipRange.value, portsStr.value);
  } catch (e) {
    ElMessage.error(String(e));
    return;
  }
  if (parsed.length === 0) return;

  targets.value = parsed.map(({ ip, port }) => ({
    ip,
    port,
    status: "pending" as const,
    latencyMs: null,
  }));
  scanStopped.value = false;
  scanLoading.value = true;

  let cursor = 0;
  const next = async (): Promise<void> => {
    while (!scanStopped.value && cursor < targets.value.length) {
      const item = targets.value[cursor++];
      try {
        const r = await portScanSingle(item.ip, item.port, timeoutMs.value);
        item.status = r.open ? "open" : "closed";
        item.latencyMs = r.latency_ms;
      } catch {
        item.status = "closed";
        item.latencyMs = null;
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, targets.value.length) }, next));

  scanLoading.value = false;
  if (scanStopped.value) {
    ElMessage.info(t("toolbox.tools.port.scanStopped"));
  } else {
    ElMessage.success(
      t("toolbox.tools.port.scanDone", { open: openCount.value, total: targets.value.length }),
    );
  }
}

function stopScan() {
  scanStopped.value = true;
}

/** 在默认浏览器打开开放端口对应地址（复用快速启动的 url 启动链路；443 走 https）。 */
async function openInBrowser(item: ScanTarget) {
  const scheme = item.port === 443 ? "https" : "http";
  try {
    await launchItem({
      id: "",
      name: "",
      icon: "",
      item_type: "url",
      value: `${scheme}://${item.ip}:${item.port}`,
      color: "",
    });
  } catch (e) {
    ElMessage.error(String(e));
  }
}
</script>

<template>
  <div class="view-root">
    <!-- 模式切换传送到工具箱标题栏右端（与左端标题两端展示）；
         shrink-0 + nowrap 防止四字标签被 flex-1 分栏压缩换行，放不下时向左侧空区溢出 -->
    <Teleport to="#toolbox-toolbar-extra">
      <el-radio-group
        v-model="mode"
        size="small"
        class="shrink-0 [&_.el-radio-button\_\_inner]:whitespace-nowrap [&_.el-radio-button\_\_inner]:px-3"
      >
        <el-radio-button value="conn">{{ t("toolbox.tools.port.modeConn") }}</el-radio-button>
        <el-radio-button value="scan">{{ t("toolbox.tools.port.modeScan") }}</el-radio-button>
      </el-radio-group>
    </Teleport>
    <el-scrollbar class="view-scroll">
      <div class="px-2.5 pb-2">
        <!-- 本机连接面板 -->
        <div v-show="mode === 'conn'">
          <!-- 说明 + 查询区（合并一张卡） -->
          <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2">
            <div class="mb-1.5 text-[10px] leading-[1.7] text-dp-muted">
              {{ t("toolbox.tools.port.intro") }}
            </div>
            <div class="flex items-center gap-1.5">
              <el-input
                v-model.number="port"
                size="small"
                inputmode="numeric"
                pattern="[0-9]*"
                :placeholder="t('toolbox.tools.port.portPh')"
                :disabled="loading"
                clearable
                class="w-20 [&_.el-input__inner]:text-[10.5px] [&_.el-input__wrapper]:px-2 [&_.el-input__wrapper]:py-0"
                @keyup.enter="() => void query()"
              />
              <el-button
                size="small"
                type="primary"
                :icon="Search"
                :loading="loading"
                @click="() => void query()"
              >
                {{ t("toolbox.tools.port.query") }}
              </el-button>
            </div>
          </section>

          <!-- 连接列表 / 空态（自然撑开，整页单层滚动） -->
          <section class="rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2 py-2">
            <template v-if="conns.length">
              <div class="mb-1 px-0.5 text-[10px] text-dp-muted">
                {{ t("toolbox.tools.port.count", { n: conns.length }) }}
              </div>
              <div class="flex flex-col divide-y divide-dp-divider">
                <div
                  v-for="c in conns"
                  :key="`${c.pid}-${c.proto}-${c.local}-${c.remote}-${c.state}`"
                  class="flex items-center gap-2 py-[7px] pl-1 pr-0.5 transition-colors first:pt-1 hover:bg-dp-hover-bg motion-reduce:transition-none"
                >
                  <div class="min-w-0 flex-1">
                    <!-- 地址行：协议 + 本地 → 远程 -->
                    <div class="flex min-w-0 items-center gap-1.5">
                      <span
                        class="shrink-0 rounded-[4px] px-1 py-px text-[9px] font-semibold leading-[1.5]"
                        :class="protoClass(c.proto)"
                      >
                        {{ c.proto }}
                      </span>
                      <span
                        class="min-w-0 truncate font-mono text-[11px] text-dp-secondary"
                        :title="c.local"
                      >
                        {{ c.local }}
                      </span>
                      <el-icon v-if="c.remote" :size="9" class="shrink-0 text-dp-tertiary">
                        <Right />
                      </el-icon>
                      <span
                        v-if="c.remote"
                        class="min-w-0 truncate font-mono text-[11px] text-dp-muted"
                        :title="c.remote"
                      >
                        {{ c.remote }}
                      </span>
                    </div>
                    <!-- 进程行：状态徽标 + 进程 + PID -->
                    <div class="mt-[3px] flex min-w-0 items-center gap-1.5">
                      <span
                        v-if="c.state"
                        class="shrink-0 rounded-[4px] px-1 py-px text-[9px] font-medium leading-[1.5]"
                        :class="stateClass(c.state)"
                      >
                        {{ c.state }}
                      </span>
                      <span
                        class="min-w-0 truncate text-[10.5px] text-dp-primary"
                        :title="c.pname"
                      >
                        {{ c.pname }}
                      </span>
                      <span class="shrink-0 text-[9.5px] tabular-nums text-dp-muted">
                        PID {{ c.pid }}
                      </span>
                    </div>
                  </div>
                  <el-button
                    size="small"
                    text
                    type="danger"
                    :icon="CircleClose"
                    class="!px-1"
                    @click="() => void terminate(c)"
                  />
                </div>
              </div>
            </template>
            <div v-else class="py-6 text-center text-[10.5px] text-dp-muted">
              {{ queried ? t("toolbox.tools.port.none") : t("toolbox.tools.port.empty") }}
            </div>
          </section>
        </div>

        <!-- 端口扫描面板 -->
        <div v-show="mode === 'scan'">
          <!-- 说明 + 输入区 -->
          <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-2">
            <div class="mb-1.5 text-[10px] leading-[1.7] text-dp-muted">
              {{ t("toolbox.tools.port.scanIntro") }}
            </div>
            <div class="flex flex-col gap-1.5">
              <div class="flex items-center gap-1.5">
                <el-input
                  v-model="ipRange"
                  size="small"
                  :placeholder="t('toolbox.tools.port.ipRangePh')"
                  :disabled="scanLoading"
                  class="flex-1 [&_.el-input__inner]:text-[10.5px] [&_.el-input__wrapper]:px-2 [&_.el-input__wrapper]:py-0"
                  @keyup.enter="() => void runScan()"
                />
                <el-select
                  v-model="timeoutMs"
                  size="small"
                  :disabled="scanLoading"
                  class="w-[86px] shrink-0"
                >
                  <el-option :value="200" label="200ms" />
                  <el-option :value="500" label="500ms" />
                  <el-option :value="1000" label="1000ms" />
                  <el-option :value="2000" label="2000ms" />
                </el-select>
              </div>
              <div class="flex items-center gap-1.5">
                <el-input
                  v-model="portsStr"
                  size="small"
                  :placeholder="t('toolbox.tools.port.portsPh')"
                  :disabled="scanLoading"
                  class="flex-1 [&_.el-input__inner]:text-[10.5px] [&_.el-input__wrapper]:px-2 [&_.el-input__wrapper]:py-0"
                  @keyup.enter="() => void runScan()"
                />
                <el-button
                  v-if="!scanLoading"
                  size="small"
                  type="primary"
                  :icon="Search"
                  class="shrink-0"
                  @click="() => void runScan()"
                >
                  {{ t("toolbox.tools.port.scanStart") }}
                </el-button>
                <el-button
                  v-else
                  size="small"
                  type="warning"
                  :icon="VideoPause"
                  class="shrink-0"
                  @click="stopScan"
                >
                  {{ t("toolbox.tools.port.scanStop") }}
                </el-button>
              </div>
            </div>
          </section>

          <!-- 进度 + 结果列表 / 空态 -->
          <section class="rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2 py-2">
            <template v-if="targets.length">
              <div class="mb-1.5 flex items-center gap-2 px-0.5">
                <el-progress
                  :percentage="progress"
                  :stroke-width="4"
                  :show-text="false"
                  class="min-w-0 flex-1 [&_.el-progress-bar\_\_outer]:bg-dp-btn-bg"
                />
                <span class="shrink-0 text-[9.5px] tabular-nums text-dp-muted">
                  {{ doneCount }}/{{ targets.length }}
                </span>
                <el-checkbox
                  v-model="showOpenOnly"
                  size="small"
                  class="shrink-0 [&_.el-checkbox\_\_label]:text-[10px] [&_.el-checkbox\_\_label]:pr-0 [&_.el-checkbox\_\_label]:pl-1"
                >
                  {{ t("toolbox.tools.port.openOnly") }}
                </el-checkbox>
              </div>
              <div class="flex flex-col divide-y divide-dp-divider">
                <div
                  v-for="item in shownTargets"
                  :key="`${item.ip}:${item.port}`"
                  class="group flex items-center gap-2 py-[6px] pl-1 pr-0.5 transition-colors first:pt-1 hover:bg-dp-hover-bg motion-reduce:transition-none"
                >
                  <span
                    class="min-w-0 flex-1 truncate font-mono text-[11px] text-dp-secondary"
                    :title="`${item.ip}:${item.port}`"
                  >
                    {{ item.ip }}:{{ item.port }}
                  </span>
                  <span
                    class="shrink-0 text-[9.5px] tabular-nums text-dp-muted"
                    :class="item.latencyMs != null && item.status === 'open' ? '' : 'opacity-0'"
                  >
                    {{ item.latencyMs }} ms
                  </span>
                  <span
                    class="w-[46px] shrink-0 rounded-[4px] px-1 py-px text-center text-[9px] font-semibold leading-[1.5]"
                    :class="
                      item.status === 'open'
                        ? 'bg-[#67c23a]/15 text-[#67c23a]'
                        : item.status === 'closed'
                          ? 'bg-dp-btn-bg text-dp-muted'
                          : 'bg-dp-btn-bg text-dp-tertiary animate-pulse'
                    "
                  >
                    {{
                      item.status === "open"
                        ? t("toolbox.tools.port.open")
                        : item.status === "closed"
                          ? t("toolbox.tools.port.closed")
                          : t("toolbox.tools.port.scanning")
                    }}
                  </span>
                  <!-- 开放端口：悬停显示打开按钮，浏览器访问 -->
                  <button
                    v-if="item.status === 'open'"
                    class="shrink-0 cursor-pointer rounded-[4px] bg-dp-btn-bg px-1 py-px text-[10px] leading-[1.5] text-dp-accent opacity-0 transition-opacity group-hover:opacity-100 hover:brightness-95 motion-reduce:transition-none motion-reduce:opacity-100"
                    @click="() => void openInBrowser(item)"
                  >
                    {{ t("toolbox.tools.port.openAddr") }}
                  </button>
                </div>
              </div>
            </template>
            <div v-else class="py-6 text-center text-[10.5px] text-dp-muted">
              {{ t("toolbox.tools.port.scanEmpty") }}
            </div>
          </section>
        </div>
      </div>
    </el-scrollbar>
  </div>
</template>
