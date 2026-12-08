//! 历史性能采样存储：周期采样入库 + 时间范围查询（工具箱「系统监控 → 历史」）。
//!
//! 采样行由 `src-tauri/src/history.rs` 采样器每 30s 写入一条，
//! 保留 30 天，超期数据在写入时顺带清理。

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::store::Store;

/// 查询降采样上限：窗口内原始点数超过该值时按时间均匀分桶聚合。
const MAX_POINTS: usize = 300;

/// 一次历史采样点（查询返回，serde camelCase 与前端 HistoryPoint 对齐）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricPoint {
    pub ts_ms: i64,
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub net_up: u64,
    pub net_down: u64,
    /// CPU 温度（°C），未采集为 None
    pub cpu_temp_c: Option<f32>,
}

/// 历史查询结果：降采样后的点列。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQueryResult {
    pub points: Vec<MetricPoint>,
}

/// 采样行插入入参。
pub struct MetricSampleInput {
    pub ts_ms: i64,
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub net_up: u64,
    pub net_down: u64,
    pub cpu_temp_c: Option<f32>,
    pub fan_rpm: Option<u32>,
    /// Top 应用内存快照 JSON：`[{"name":"...","memory":123}]`
    ///（由调用方把 `Monitor::app_memory_top` 的结果序列化后传入）
    pub top_apps_json: String,
}

/// Top 应用内存快照（top_apps JSON 的元素结构，查询时反序列化返回）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopAppSnapshot {
    pub name: String,
    pub memory: u64,
}

/// 插入一条采样（ts_ms 主键碰撞时整行覆盖，容忍采样器时钟回拨等极端情况）。
pub fn insert_sample(conn: &Connection, s: &MetricSampleInput) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO metric_sample
         (ts_ms, cpu, mem_used, mem_total, net_up, net_down, cpu_temp, fan_rpm, top_apps)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            s.ts_ms,
            s.cpu,
            s.mem_used as i64,
            s.mem_total as i64,
            s.net_up as i64,
            s.net_down as i64,
            s.cpu_temp_c,
            s.fan_rpm,
            s.top_apps_json,
        ],
    )?;
    Ok(())
}

/// 查询 [from_ms, to_ms] 时间窗内的采样点（按 ts 升序），
/// 原始点数超过 `MAX_POINTS` 时按时间均匀分桶：桶内 cpu/内存/网络取平均值、
/// CPU 温度取最大值、ts 取桶内首点。
pub fn query_range(conn: &Connection, from_ms: i64, to_ms: i64) -> Result<HistoryQueryResult> {
    let mut stmt = conn.prepare(
        "SELECT ts_ms, cpu, mem_used, mem_total, net_up, net_down, cpu_temp
         FROM metric_sample
         WHERE ts_ms >= ?1 AND ts_ms <= ?2
         ORDER BY ts_ms",
    )?;
    let raw: Vec<MetricPoint> = stmt
        .query_map(params![from_ms, to_ms], |row| {
            Ok(MetricPoint {
                ts_ms: row.get(0)?,
                cpu: row.get(1)?,
                mem_used: row.get::<_, i64>(2)?.max(0) as u64,
                mem_total: row.get::<_, i64>(3)?.max(0) as u64,
                net_up: row.get::<_, i64>(4)?.max(0) as u64,
                net_down: row.get::<_, i64>(5)?.max(0) as u64,
                cpu_temp_c: row.get(6)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    Ok(HistoryQueryResult {
        points: downsample(raw, from_ms),
    })
}

/// 超上限点列的分桶聚合（入参已按 ts 升序）。
/// 桶宽按「数据实际时间跨度」而非查询窗口计算：窗口远大于数据覆盖时
/// （如选 30 天但只采了 1 小时），按窗口分桶会把全部点塌缩进一两个桶。
/// 跨度/300 整除再 +1：比「向上取整」多进一位，否则跨度恰好被 300
/// 整除且末点贴右界时会切出 301 个桶。
fn downsample(points: Vec<MetricPoint>, from_ms: i64) -> Vec<MetricPoint> {
    if points.len() <= MAX_POINTS {
        return points;
    }
    let span = points
        .last()
        .map(|p| p.ts_ms - from_ms)
        .filter(|w| *w > 0)
        .unwrap_or(1);
    let bucket_ms = span / MAX_POINTS as i64 + 1;
    let mut out: Vec<MetricPoint> = Vec::with_capacity(MAX_POINTS);
    let mut cur_bucket: Option<i64> = None;
    let mut acc = BucketAcc::default();
    for p in points {
        let bucket = (p.ts_ms - from_ms) / bucket_ms;
        if cur_bucket != Some(bucket) {
            if cur_bucket.is_some() {
                out.push(acc.finish());
            }
            acc = BucketAcc::start(&p);
            cur_bucket = Some(bucket);
        } else {
            acc.add(&p);
        }
    }
    if cur_bucket.is_some() {
        out.push(acc.finish());
    }
    out
}

/// 桶内累加器：均值/最值聚合的中间状态。
#[derive(Default)]
struct BucketAcc {
    /// 桶内首点 ts（聚合点的 ts）
    ts_ms: i64,
    count: usize,
    cpu: f64,
    mem_used: f64,
    mem_total: f64,
    net_up: f64,
    net_down: f64,
    cpu_temp_max: Option<f32>,
}

impl BucketAcc {
    /// 以桶内首点初始化。
    fn start(p: &MetricPoint) -> Self {
        let mut acc = Self::default();
        acc.add(p);
        acc.ts_ms = p.ts_ms;
        acc
    }

    /// 累加一个点。
    fn add(&mut self, p: &MetricPoint) {
        self.count += 1;
        self.cpu += p.cpu as f64;
        self.mem_used += p.mem_used as f64;
        self.mem_total += p.mem_total as f64;
        self.net_up += p.net_up as f64;
        self.net_down += p.net_down as f64;
        self.cpu_temp_max = match (self.cpu_temp_max, p.cpu_temp_c) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
    }

    /// 收口为聚合点（cpu/内存/网络取均值，温度取最大值，ts 为桶内首点）。
    fn finish(&self) -> MetricPoint {
        let n = self.count.max(1) as f64;
        MetricPoint {
            ts_ms: self.ts_ms,
            cpu: (self.cpu / n) as f32,
            mem_used: (self.mem_used / n).round() as u64,
            mem_total: (self.mem_total / n).round() as u64,
            net_up: (self.net_up / n).round() as u64,
            net_down: (self.net_down / n).round() as u64,
            cpu_temp_c: self.cpu_temp_max,
        }
    }
}

/// ts_ms 附近（±60s）最近一条采样里的 Top 应用内存快照：
/// 优先取不晚于 ts 的最近一条，无则取之后最近的一条。
pub fn top_apps_at(conn: &Connection, ts_ms: i64) -> Result<Vec<TopAppSnapshot>> {
    const WINDOW_MS: i64 = 60_000;
    // 先查 [ts-60s, ts] 内最近的一条
    let before: Option<String> = conn
        .query_row(
            "SELECT top_apps FROM metric_sample
             WHERE ts_ms <= ?1 AND ts_ms >= ?1 - ?2
             ORDER BY ts_ms DESC LIMIT 1",
            params![ts_ms, WINDOW_MS],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| {
            if e == rusqlite::Error::QueryReturnedNoRows {
                Ok(None)
            } else {
                Err(e)
            }
        })?;
    let json = match before {
        Some(json) => Some(json),
        // 再查 (ts, ts+60s] 内最近的一条
        None => conn
            .query_row(
                "SELECT top_apps FROM metric_sample
                 WHERE ts_ms > ?1 AND ts_ms <= ?1 + ?2
                 ORDER BY ts_ms ASC LIMIT 1",
                params![ts_ms, WINDOW_MS],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| {
                if e == rusqlite::Error::QueryReturnedNoRows {
                    Ok(None)
                } else {
                    Err(e)
                }
            })?,
    };
    match json {
        // JSON 由采样器自己写入，解析失败按空快照处理（不阻断查询）
        Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
        None => Ok(Vec::new()),
    }
}

/// 删除 before_ms 之前的采样，返回删除条数（采样器每轮写入后调用，保留 30 天）。
pub fn delete_before(conn: &Connection, before_ms: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM metric_sample WHERE ts_ms < ?1",
        params![before_ms],
    )?)
}

impl Store {
    /// 插入一条历史采样。
    pub fn insert_metric_sample(&self, s: &MetricSampleInput) -> Result<()> {
        insert_sample(&self.conn, s)
    }

    /// 查询 [from_ms, to_ms] 窗口内的历史采样（超 300 点自动降采样）。
    pub fn query_metric_range(&self, from_ms: i64, to_ms: i64) -> Result<HistoryQueryResult> {
        query_range(&self.conn, from_ms, to_ms)
    }

    /// ts_ms 附近最近一条采样里的 Top 应用内存快照。
    pub fn top_metric_apps_at(&self, ts_ms: i64) -> Result<Vec<TopAppSnapshot>> {
        top_apps_at(&self.conn, ts_ms)
    }

    /// 删除 before_ms 之前的历史采样，返回删除条数。
    pub fn delete_metric_before(&self, before_ms: i64) -> Result<usize> {
        delete_before(&self.conn, before_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("内存库应能打开");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS metric_sample (
                ts_ms INTEGER PRIMARY KEY,
                cpu REAL NOT NULL,
                mem_used INTEGER NOT NULL,
                mem_total INTEGER NOT NULL,
                net_up INTEGER NOT NULL,
                net_down INTEGER NOT NULL,
                cpu_temp REAL,
                fan_rpm INTEGER,
                top_apps TEXT NOT NULL DEFAULT '[]'
            )",
        )
        .expect("建表应成功");
        conn
    }

    /// 构造一条采样入参（top_apps 恒为空 JSON，测试按需覆盖）。
    fn sample(ts_ms: i64, cpu: f32) -> MetricSampleInput {
        MetricSampleInput {
            ts_ms,
            cpu,
            mem_used: 4 * 1024 * 1024 * 1024,
            mem_total: 8 * 1024 * 1024 * 1024,
            net_up: 1024,
            net_down: 2048,
            cpu_temp_c: Some(45.5),
            fan_rpm: Some(1200),
            top_apps_json: "[]".into(),
        }
    }

    #[test]
    fn insert_then_query_window_ascending() {
        let conn = mem_conn();
        for ts in [1000, 2000, 3000, 4000] {
            insert_sample(&conn, &sample(ts, ts as f32 / 100.0)).unwrap();
        }
        // 窗口 [500, 3500]：只含 1000..3000 三点，按 ts 升序返回
        let result = query_range(&conn, 500, 3500).unwrap();
        let points = result.points;
        assert_eq!(points.len(), 3);
        assert_eq!(points[0].ts_ms, 1000);
        assert_eq!(points[2].ts_ms, 3000);
        assert!(
            !points.windows(2).any(|w| w[0].ts_ms >= w[1].ts_ms),
            "ts 应升序"
        );
        // 字段经 SQLite 往返保持
        assert_eq!(points[1].cpu, 20.0);
        assert_eq!(points[1].mem_used, 4 * 1024 * 1024 * 1024);
        assert_eq!(points[1].net_down, 2048);
        assert_eq!(points[1].cpu_temp_c, Some(45.5));
        // 空窗口
        assert!(query_range(&conn, 9000, 10000).unwrap().points.is_empty());
    }

    #[test]
    fn downsamples_400_points_into_buckets() {
        let conn = mem_conn();
        // 400 条、间隔 1s，全部 cpu=50 / 温度 40 与 60 交替
        for i in 0..400 {
            let mut s = sample(i * 1000, 50.0);
            s.cpu_temp_c = Some(if i % 2 == 0 { 40.0 } else { 60.0 });
            insert_sample(&conn, &s).unwrap();
        }
        let points = query_range(&conn, 0, 399_000).unwrap().points;
        assert!(!points.is_empty());
        assert!(
            points.len() <= 300,
            "降采样后点数应 ≤ 300，实际 {}",
            points.len()
        );
        assert!(points.len() > 1, "分桶聚合应产生多个桶");
        // ts 升序且均为桶内首点（首桶 ts = 0）
        assert_eq!(points[0].ts_ms, 0);
        assert!(points.windows(2).all(|w| w[0].ts_ms < w[1].ts_ms));
        // 桶内均值：cpu 恒 50、内存/网络保持原值
        for p in &points {
            assert!((p.cpu - 50.0).abs() < 1e-3, "桶内 cpu 均值应保持 50");
            assert_eq!(p.net_up, 1024);
            assert_eq!(p.net_down, 2048);
            // 温度取桶内最大值（60 高于 40，只要桶内有奇数下标点即为 60）
            if p.cpu_temp_c != Some(60.0) {
                // 只有全 40 的桶才允许 40
                assert_eq!(p.cpu_temp_c, Some(40.0));
            }
        }
    }

    #[test]
    fn top_apps_at_prefers_nearest_before_then_after() {
        let conn = mem_conn();
        let mut early = sample(1000, 10.0);
        early.top_apps_json = r#"[{"name":"Safari","memory":123456}]"#.into();
        let mut late = sample(70_000, 20.0);
        late.top_apps_json = r#"[{"name":"Xcode","memory":654321}]"#.into();
        insert_sample(&conn, &early).unwrap();
        insert_sample(&conn, &late).unwrap();

        // 窗口内且不晚于 ts：61_000 → 命中 1000（差值恰为 60s 边界）
        let apps = top_apps_at(&conn, 61_000).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Safari");
        assert_eq!(apps[0].memory, 123456);

        // 前窗无命中时取之后的最近一条：62_000 → 70_000
        let apps = top_apps_at(&conn, 62_000).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Xcode");

        // 两窗皆空 → 空列表
        assert!(top_apps_at(&conn, 500_000).unwrap().is_empty());
    }

    #[test]
    fn delete_before_purges_expired_rows() {
        let conn = mem_conn();
        for ts in [1000, 2000, 3000] {
            insert_sample(&conn, &sample(ts, 1.0)).unwrap();
        }
        assert_eq!(delete_before(&conn, 2500).unwrap(), 2);
        let remaining = query_range(&conn, 0, 10_000).unwrap().points;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].ts_ms, 3000);
        // 幂等：再删无行可删
        assert_eq!(delete_before(&conn, 2500).unwrap(), 0);
    }
}
