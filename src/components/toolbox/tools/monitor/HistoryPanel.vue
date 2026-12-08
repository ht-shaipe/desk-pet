<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { historyQuery, historyAppsAt, type HistoryPoint, type HistoryRange } from "@/api/history";
import type { AppMemory } from "@/api/statusPop";
import { fmtBytes, fmtRate } from "@/lib/monitorFormat";

/**
 * 系统监控「历史」页：时间范围选择 + CPU/内存/网络 SVG 趋势图 + 忙碌应用快照。
 * 数据来自后台采样器（30s 一条，保留 30 天），点击图表某时刻查看当时 Top 应用。
 */
const { t } = useI18n();

const range = ref<HistoryRange>("24h");
const points = ref<HistoryPoint[]>([]);
const busyApps = ref<AppMemory[]>([]);
const loaded = ref(false);
const appsLoading = ref(false);
/** 图表点击选中的时刻（毫秒），null 表示未选中 */
const selectedTs = ref<number | null>(null);

const RANGES: HistoryRange[] = ["1h", "6h", "24h", "7d", "30d"];

// 序号守卫：范围快速切换时丢弃过期响应
let querySeq = 0;
// 忙碌应用查询的序号守卫（连续点击图表）
let appsSeq = 0;

// SVG 逻辑视口：宽 300 高 60，preserveAspectRatio="none" 拉伸铺满卡片宽度
const VIEW_W = 300;
const VIEW_H = 60;

const tsLo = computed(() => (points.value.length ? points.value[0].tsMs : 0));
const tsHi = computed(() =>
  points.value.length ? points.value[points.value.length - 1].tsMs : 0,
);
const last = computed(() => (points.value.length ? points.value[points.value.length - 1] : null));

/** 时间戳 → 图内 x 坐标（按时间比例铺满）。 */
function xOf(tsMs: number): number {
  const span = tsHi.value - tsLo.value;
  if (span <= 0) return 0;
  return ((tsMs - tsLo.value) / span) * VIEW_W;
}

/** 选中的时刻在各图中的竖线 x 坐标。 */
const selectedX = computed(() => (selectedTs.value === null ? null : xOf(selectedTs.value)));

const cpuVals = computed(() => points.value.map((p) => p.cpu));
const memPctVals = computed(() =>
  points.value.map((p) => (p.memTotal > 0 ? (p.memUsed / p.memTotal) * 100 : 0)),
);
const netDownVals = computed(() => points.value.map((p) => p.netDown));
const netUpVals = computed(() => points.value.map((p) => p.netUp));
/** 网络两线共用值域上限（全 0 时取 1 防除零，折线平铺底部） */
const netMax = computed(() => Math.max(1, ...netDownVals.value, ...netUpVals.value));

interface ChartGeom {
  /** 折线 path（M x y L ...） */
  line: string;
  /** 面积 path（折线 + 底边闭合） */
  area: string;
  /** 单点时折线退化为一个点，补画圆点保证可见 */
  dot: { x: number; y: number } | null;
}

/** 点列 → SVG 图形：y 按值域 [0, max] 线性映射，x 按时间比例。 */
function buildChart(vals: number[], max: number): ChartGeom {
  const pts = points.value;
  if (pts.length === 0) return { line: "", area: "", dot: null };
  const top = max > 0 ? max : 1;
  const coords = pts.map((p, i) => {
    const x = xOf(p.tsMs);
    const y = VIEW_H - (Math.min(Math.max(vals[i], 0), top) / top) * VIEW_H;
    return [x, y] as const;
  });
  const segs = coords.map(([x, y]) => `${x.toFixed(2)} ${y.toFixed(2)}`);
  const line = `M${segs.join(" L")}`;
  const [x0] = coords[0];
  const [xn] = coords[coords.length - 1];
  const area = `M${x0.toFixed(2)} ${VIEW_H} L${segs.join(" L")} L${xn.toFixed(2)} ${VIEW_H} Z`;
  return {
    line,
    area,
    dot: coords.length === 1 ? { x: coords[0][0], y: coords[0][1] } : null,
  };
}

// CPU/内存固定 0-100 定标；网络上下行共用动态上限
const cpuChart = computed(() => buildChart(cpuVals.value, 100));
const memChart = computed(() => buildChart(memPctVals.value, 100));
const netDownChart = computed(() => buildChart(netDownVals.value, netMax.value));
const netUpChart = computed(() => buildChart(netUpVals.value, netMax.value));

/** 选中时刻的显示文本：长范围补月/日，短范围仅时分。 */
function fmtTime(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return range.value === "7d" || range.value === "30d"
    ? `${d.getMonth() + 1}/${d.getDate()} ${hm}`
    : hm;
}

function resetSelection() {
  selectedTs.value = null;
  busyApps.value = [];
}

async function refresh() {
  const my = ++querySeq;
  try {
    const result = await historyQuery(range.value);
    if (my !== querySeq) return;
    points.value = result.points;
    loaded.value = true;
  } catch (e) {
    if (my !== querySeq) return;
    ElMessage.error(t("toolbox.tools.history.loadFailed", { err: String(e) }));
  }
}

function onRangeChange(v: string | number | boolean | undefined) {
  range.value = v as HistoryRange;
  resetSelection();
  void refresh();
}

/** 点击图表：横向比例换算目标时刻，取最近采样点查询当时的忙碌应用。 */
function onChartClick(ev: MouseEvent) {
  const pts = points.value;
  if (!pts.length) return;
  const rect = (ev.currentTarget as SVGSVGElement).getBoundingClientRect();
  if (rect.width <= 0) return;
  const frac = Math.min(Math.max((ev.clientX - rect.left) / rect.width, 0), 1);
  const ts = tsLo.value + frac * (tsHi.value - tsLo.value);
  let nearest = pts[0];
  for (const p of pts) {
    if (Math.abs(p.tsMs - ts) < Math.abs(nearest.tsMs - ts)) nearest = p;
  }
  selectedTs.value = nearest.tsMs;
  void loadAppsAt(nearest.tsMs);
}

async function loadAppsAt(tsMs: number) {
  const my = ++appsSeq;
  appsLoading.value = true;
  try {
    const apps = await historyAppsAt(tsMs);
    if (my !== appsSeq) return;
    busyApps.value = apps;
  } catch (e) {
    if (my !== appsSeq) return;
    busyApps.value = [];
    ElMessage.error(t("toolbox.tools.history.loadFailed", { err: String(e) }));
  } finally {
    if (my === appsSeq) appsLoading.value = false;
  }
}

onMounted(() => void refresh());
</script>

<template>
  <div class="view-root">
    <el-scrollbar class="view-scroll">
      <div class="px-2.5 pb-2">
        <!-- 时间范围 -->
        <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]">
          <el-radio-group size="small" :model-value="range" @change="onRangeChange">
            <el-radio-button v-for="r in RANGES" :key="r" :value="r">
              {{ t(`toolbox.tools.history.range${r}`) }}
            </el-radio-button>
          </el-radio-group>
        </section>

        <!-- 整体空态：有数据前只显示提示卡片 -->
        <section
          v-if="loaded && points.length === 0"
          class="rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-6 text-center text-[10.5px] text-dp-muted"
        >
          {{ t("toolbox.tools.history.empty") }}
        </section>

        <template v-else>
          <!-- CPU 使用率 -->
          <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]">
            <div class="flex items-center justify-between">
              <span class="text-[10.5px] font-semibold tracking-[0.03em] text-dp-tertiary">
                {{ t("toolbox.tools.history.cpuChart") }}
              </span>
              <span
                class="text-[11px] font-semibold text-dp-primary tabular-nums transition-opacity duration-300 motion-reduce:transition-none"
              >
                {{ last ? `${last.cpu.toFixed(1)}%` : "--" }}
              </span>
            </div>
            <svg
              class="mt-1.5 h-16 w-full cursor-pointer"
              viewBox="0 0 300 60"
              preserveAspectRatio="none"
              @click="onChartClick"
            >
              <defs>
                <linearGradient id="history-cpu-area" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stop-color="var(--dp-accent)" stop-opacity="0.22" />
                  <stop offset="100%" stop-color="var(--dp-accent)" stop-opacity="0.02" />
                </linearGradient>
              </defs>
              <path :d="cpuChart.area" fill="url(#history-cpu-area)" />
              <path
                :d="cpuChart.line"
                fill="none"
                stroke="var(--dp-accent)"
                stroke-width="1.5"
                stroke-linejoin="round"
                stroke-linecap="round"
                vector-effect="non-scaling-stroke"
              />
              <circle v-if="cpuChart.dot" :cx="cpuChart.dot.x" :cy="cpuChart.dot.y" r="2" fill="var(--dp-accent)" />
              <line
                v-if="selectedX !== null"
                :x1="selectedX"
                :x2="selectedX"
                y1="0"
                y2="60"
                stroke="var(--dp-accent)"
                stroke-width="1"
                stroke-dasharray="3 2"
                opacity="0.5"
                vector-effect="non-scaling-stroke"
              />
            </svg>
          </section>

          <!-- 内存占用 -->
          <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]">
            <div class="flex items-center justify-between">
              <span class="text-[10.5px] font-semibold tracking-[0.03em] text-dp-tertiary">
                {{ t("toolbox.tools.history.memChart") }}
              </span>
              <span
                class="text-[11px] font-semibold text-dp-primary tabular-nums transition-opacity duration-300 motion-reduce:transition-none"
              >
                {{
                  last && last.memTotal > 0
                    ? `${((last.memUsed / last.memTotal) * 100).toFixed(1)}%`
                    : "--"
                }}
              </span>
            </div>
            <svg
              class="mt-1.5 h-16 w-full cursor-pointer"
              viewBox="0 0 300 60"
              preserveAspectRatio="none"
              @click="onChartClick"
            >
              <defs>
                <linearGradient id="history-mem-area" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stop-color="#67c23a" stop-opacity="0.22" />
                  <stop offset="100%" stop-color="#67c23a" stop-opacity="0.02" />
                </linearGradient>
              </defs>
              <path :d="memChart.area" fill="url(#history-mem-area)" />
              <path
                :d="memChart.line"
                fill="none"
                stroke="#67c23a"
                stroke-width="1.5"
                stroke-linejoin="round"
                stroke-linecap="round"
                vector-effect="non-scaling-stroke"
              />
              <circle v-if="memChart.dot" :cx="memChart.dot.x" :cy="memChart.dot.y" r="2" fill="#67c23a" />
              <line
                v-if="selectedX !== null"
                :x1="selectedX"
                :x2="selectedX"
                y1="0"
                y2="60"
                stroke="#67c23a"
                stroke-width="1"
                stroke-dasharray="3 2"
                opacity="0.5"
                vector-effect="non-scaling-stroke"
              />
            </svg>
          </section>

          <!-- 网络速率（下行 + 上行两条线） -->
          <section class="mb-2 rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]">
            <div class="flex items-center justify-between">
              <span class="text-[10.5px] font-semibold tracking-[0.03em] text-dp-tertiary">
                {{ t("toolbox.tools.history.netChart") }}
              </span>
              <div class="flex items-center gap-2 text-[10px] tabular-nums transition-opacity duration-300 motion-reduce:transition-none">
                <span class="text-[#3d8bfd]">↓ {{ last ? fmtRate(last.netDown) : "--" }}</span>
                <span class="text-[#7265e6]">↑ {{ last ? fmtRate(last.netUp) : "--" }}</span>
              </div>
            </div>
            <svg
              class="mt-1.5 h-16 w-full cursor-pointer"
              viewBox="0 0 300 60"
              preserveAspectRatio="none"
              @click="onChartClick"
            >
              <defs>
                <linearGradient id="history-net-down-area" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stop-color="#3d8bfd" stop-opacity="0.2" />
                  <stop offset="100%" stop-color="#3d8bfd" stop-opacity="0.02" />
                </linearGradient>
              </defs>
              <path :d="netDownChart.area" fill="url(#history-net-down-area)" />
              <path
                :d="netDownChart.line"
                fill="none"
                stroke="#3d8bfd"
                stroke-width="1.5"
                stroke-linejoin="round"
                stroke-linecap="round"
                vector-effect="non-scaling-stroke"
              />
              <path
                :d="netUpChart.line"
                fill="none"
                stroke="#7265e6"
                stroke-width="1.5"
                stroke-linejoin="round"
                stroke-linecap="round"
                vector-effect="non-scaling-stroke"
              />
              <circle v-if="netDownChart.dot" :cx="netDownChart.dot.x" :cy="netDownChart.dot.y" r="2" fill="#3d8bfd" />
              <circle v-if="netUpChart.dot" :cx="netUpChart.dot.x" :cy="netUpChart.dot.y" r="2" fill="#7265e6" />
              <line
                v-if="selectedX !== null"
                :x1="selectedX"
                :x2="selectedX"
                y1="0"
                y2="60"
                stroke="var(--dp-accent)"
                stroke-width="1"
                stroke-dasharray="3 2"
                opacity="0.5"
                vector-effect="non-scaling-stroke"
              />
            </svg>
          </section>
        </template>

        <!-- 忙碌应用（点击图表某时刻后展示） -->
        <section
          v-if="selectedTs !== null"
          class="rounded-[10px] border border-dp-card-border bg-dp-card-bg px-2.5 py-[9px]"
        >
          <div class="flex items-center justify-between">
            <span class="text-[10.5px] font-semibold tracking-[0.03em] text-dp-tertiary">
              {{ t("toolbox.tools.history.busyApps") }}
            </span>
            <span class="text-[10px] text-dp-muted tabular-nums">{{ fmtTime(selectedTs) }}</span>
          </div>
          <div v-if="appsLoading" class="mt-1.5 text-[10px] text-dp-muted">--</div>
          <template v-else-if="busyApps.length">
            <div
              v-for="(app, i) in busyApps"
              :key="`${app.name}-${i}`"
              class="mt-1 flex items-center justify-between gap-2"
            >
              <span class="min-w-0 truncate text-[11px] text-dp-secondary" :title="app.name">
                {{ app.name }}
              </span>
              <span class="shrink-0 text-[10.5px] text-dp-muted tabular-nums">
                {{ fmtBytes(app.memory) }}
              </span>
            </div>
          </template>
          <div v-else class="mt-1.5 text-[10px] text-dp-muted">
            {{ t("toolbox.tools.history.appsEmpty") }}
          </div>
        </section>
      </div>
    </el-scrollbar>
  </div>
</template>
