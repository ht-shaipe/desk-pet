//! 计量网络探测：当前网络路径是否「昂贵」（个人热点 / iPhone USB 共享等）。
//!
//! 借鉴 Arke 的更新纪律「计量网络从不下载更新」：macOS 对「计量」的定义就是
//! Network framework 的 `nw_path_is_expensive`（Wi-Fi 不昂贵，热点/网络共享昂贵）。
//! 实现走 Network framework 的 C API：应用启动时开一个 nw_path_monitor 常驻，
//! 每次路径变化把最新状态缓存进原子变量；查询直接读缓存，无阻塞无回调竞争。

/// 当前网络是否计量（expensive path）。
/// `None` = 未知（回调未到 / 非 macOS / 网络不可用），调用方按不计量处理。
pub fn is_network_expensive() -> Option<bool> {
    imp::is_network_expensive()
}

/// 预热路径监听：应用启动时调用一次，让查询前缓存就已就绪（重复调用无副作用）。
pub fn start_path_monitor() {
    imp::start_path_monitor();
}

mod state {
    /// 原子缓存值：未知 / 满足且不昂贵 / 满足且昂贵 / 路径不可用。
    pub const UNKNOWN: u8 = 0;
    pub const SATISFIED_NOT_EXPENSIVE: u8 = 1;
    pub const SATISFIED_EXPENSIVE: u8 = 2;
    pub const UNSATISFIED: u8 = 3;
}

#[cfg(target_os = "macos")]
mod imp {
    use super::state;
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicU8, Ordering};

    type NwPathMonitor = *mut c_void;
    type NwPath = *mut c_void;
    type DispatchQueue = *mut c_void;

    // Network framework：nw_path_* / nw_path_monitor_* 系列 C API
    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> NwPathMonitor;
        fn nw_path_monitor_set_queue(monitor: NwPathMonitor, queue: DispatchQueue);
        // handler 为 Objective-C block（block2 构造的 C block 指针）
        fn nw_path_monitor_set_update_handler(monitor: NwPathMonitor, handler: *mut c_void);
        fn nw_path_monitor_start(monitor: NwPathMonitor);
        fn nw_path_is_expensive(path: NwPath) -> bool;
        fn nw_path_get_status(path: NwPath) -> i32;
    }

    // libSystem 默认链接，dispatch 符号可直接解析
    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> DispatchQueue;
    }

    /// nw_path_status_satisfied
    const NW_PATH_STATUS_SATISFIED: i32 = 2;

    static PATH_STATE: AtomicU8 = AtomicU8::new(state::UNKNOWN);
    static START: Once = Once::new();

    pub fn start_path_monitor() {
        START.call_once(|| unsafe {
            let monitor = nw_path_monitor_create();
            if monitor.is_null() {
                return;
            }
            // dispatch_get_global_queue(0, 0) 恒返回有效全局队列；
            // 防御性判空下不释放（失败路径本就随进程生命周期泄漏，无实际影响）
            let queue = dispatch_get_global_queue(0, 0);
            if queue.is_null() {
                return;
            }
            // 回调 block：读当前路径状态缓存进原子变量。block 不捕获环境，
            // 构造后连同 monitor 一起泄漏——两者都随应用生命周期常驻。
            let handler = block2::RcBlock::new(|path: NwPath| {
                if path.is_null() {
                    return;
                }
                let value = if nw_path_get_status(path) == NW_PATH_STATUS_SATISFIED {
                    if nw_path_is_expensive(path) {
                        state::SATISFIED_EXPENSIVE
                    } else {
                        state::SATISFIED_NOT_EXPENSIVE
                    }
                } else {
                    state::UNSATISFIED
                };
                PATH_STATE.store(value, Ordering::SeqCst);
            });
            nw_path_monitor_set_queue(monitor, queue);
            nw_path_monitor_set_update_handler(monitor, &*handler as *const _ as *mut c_void);
            nw_path_monitor_start(monitor);
            std::mem::forget(handler);
        });
    }

    pub fn is_network_expensive() -> Option<bool> {
        start_path_monitor();
        match PATH_STATE.load(Ordering::SeqCst) {
            state::SATISFIED_NOT_EXPENSIVE => Some(false),
            state::SATISFIED_EXPENSIVE => Some(true),
            _ => None,
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::state;
    use std::sync::atomic::{AtomicU8, Ordering};

    static PATH_STATE: AtomicU8 = AtomicU8::new(state::UNKNOWN);

    pub fn start_path_monitor() {}

    pub fn is_network_expensive() -> Option<bool> {
        match PATH_STATE.load(Ordering::SeqCst) {
            state::SATISFIED_NOT_EXPENSIVE => Some(false),
            state::SATISFIED_EXPENSIVE => Some(true),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn network_expensive_returns_option() {
        // 只验证调用链可用且返回 Option；具体值依赖系统网络状态，不断言。
        let _ = super::is_network_expensive();
    }
}
