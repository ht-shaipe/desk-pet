//! 线程 QoS：把后台重活（索引、扫描、缩略图）降到 utility 档，
//! 不与 UI/交互线程抢 CPU/IO（借鉴 Arke 的 efficiency mode 纪律）。
//!
//! macOS 用 `pthread_set_qos_class_self_np(QOS_CLASS_UTILITY)`：
//! GCD/调度器会给 utility 线程降优先级，系统繁忙时先让路给交互任务；
//! 剩余平台暂无对应实现（no-op），调用方无须分支。

/// 把当前线程降为 utility 档。返回是否设置成功；失败不影响功能（保持默认优先级）。
pub fn set_utility() -> bool {
    imp::set_utility()
}

#[cfg(target_os = "macos")]
mod imp {
    /// qos_class_t：QOS_CLASS_UTILITY
    const QOS_CLASS_UTILITY: u32 = 0x11;

    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }

    pub fn set_utility() -> bool {
        // SAFETY: 仅影响调用线程自身的调度等级，无跨线程副作用。
        unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0) == 0 }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn set_utility() -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utility_qos_settable() {
        // 只验证调用链可用；具体调度等级由系统裁决，不断言。
        let _ = super::set_utility();
    }
}
