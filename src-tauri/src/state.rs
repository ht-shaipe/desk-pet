use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use deskpet_os::monitor::Monitor;
use deskpet_store::{ClipEntry, Store};

use crate::channel::ChannelHandle;
use crate::mcp::McpServerHandle;

/// 保持唤醒（caffeinate）子进程句柄：Drop 时杀掉进程，防止应用退出后系统仍被阻止休眠。
pub struct KeepAwakeGuard(pub std::process::Child);

impl Drop for KeepAwakeGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct AppState {
    pub clipboard: Mutex<Vec<ClipEntry>>,
    pub store: Mutex<Store>,
    pub channel: Mutex<Option<ChannelHandle>>,
    /// 已连接的 MCP 服务器（AI 对话可调用的外部工具），key 为服务器配置 id
    pub mcp: Mutex<HashMap<String, McpServerHandle>>,
    /// 图片管理器后台任务取消标志：key 为 dir_id(扫描) / -1(去重)
    pub image_tasks: Mutex<HashMap<i64, Arc<AtomicBool>>>,
    /// 文档管理后台扫描取消标志：key 为 doc dir_id
    pub doc_tasks: Mutex<HashMap<i64, Arc<AtomicBool>>>,
    /// 系统监控采样器：跨调用保存计数，用于计算 CPU 使用率与网络速率差值
    pub monitor: Mutex<Monitor>,
    /// 保持唤醒（caffeinate -i）子进程，开启时存在
    pub keep_awake: Mutex<Option<KeepAwakeGuard>>,
    /// 语义搜索：标题向量缓存管线（模型标签 + 内存余弦检索）
    pub embed: deskpet_embed::EmbedPipeline,
    /// 语义搜索：后台向量化（对账）取消标志，None 表示空闲
    pub embed_backfill: Mutex<Option<Arc<AtomicBool>>>,
    /// 向量化进行中又有新触发（如另一目录扫描完成）时置位，本轮结束后补跑一轮
    pub embed_backfill_retry: AtomicBool,
    /// 语义搜索：本地模型下载取消标志，None 表示空闲
    pub embed_download: Mutex<Option<Arc<AtomicBool>>>,
    /// 密码保险箱：敏感文本的剪贴板跳过集合（key = 文本，value = 过期时间戳 ms）。
    /// 命中集合的剪贴板捕获不进历史；过期清理由复制命令的 TTL 线程负责
    /// （轮询不做过期清理：到期瞬间剪贴板可能尚未被清空，提前摘除会泄露进历史）。
    pub clipboard_secrets: Mutex<HashMap<String, u64>>,
}

impl AppState {
    pub fn new(store: Store) -> Self {
        Self {
            clipboard: Mutex::new(Vec::new()),
            store: Mutex::new(store),
            channel: Mutex::new(None),
            mcp: Mutex::new(HashMap::new()),
            image_tasks: Mutex::new(HashMap::new()),
            doc_tasks: Mutex::new(HashMap::new()),
            monitor: Mutex::new(Monitor::new()),
            keep_awake: Mutex::new(None),
            embed: deskpet_embed::EmbedPipeline::new(),
            embed_backfill: Mutex::new(None),
            embed_backfill_retry: AtomicBool::new(false),
            embed_download: Mutex::new(None),
            clipboard_secrets: Mutex::new(HashMap::new()),
        }
    }
}
