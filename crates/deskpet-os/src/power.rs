//! 系统电源状态：低电量模式（macOS Low Power Mode）探测。
//!
//! 借鉴 Arke 的「静默空闲纪律」：系统明确要求省电时，常驻桌宠应暂停
//! 装饰性动画等非必要渲染。macOS 12+ 提供 `isLowPowerModeEnabled`，
//! 更老系统恒为 `false`。

/// 系统是否处于低电量模式（macOS Low Power Mode）。
/// 非 macOS 平台或 API 不可用（macOS < 12）时恒为 `false`。
pub fn is_low_power_mode() -> bool {
    imp::is_low_power_mode()
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::runtime::{AnyClass, NSObject};
    use objc2::{available, msg_send, rc::Retained};

    pub fn is_low_power_mode() -> bool {
        // isLowPowerModeEnabled 需 macOS 12+；available! 在部署目标更低时
        // 退化为缓存过的运行时版本检查，老系统安全返回 false。
        if !available!(macos = 12.0) {
            return false;
        }
        let Some(cls) = AnyClass::get(c"NSProcessInfo") else {
            return false;
        };
        // SAFETY: NSProcessInfo 类由系统框架注册；processInfo 是无参类方法，
        // 返回的共享实例由 ARC 持有（Retained），不会悬垂。
        let info: Retained<NSObject> = unsafe { msg_send![cls, processInfo] };
        // SAFETY: available! 已确认系统版本 ≥ 12，选择器必然存在；
        // isLowPowerModeEnabled 无参数且返回 BOOL（Rust bool 同布局）。
        unsafe { msg_send![&*info, isLowPowerModeEnabled] }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn is_low_power_mode() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn low_power_mode_returns_bool() {
        // 只验证调用链可用且返回 bool；具体值依赖系统设置，不断言。
        let _ = super::is_low_power_mode();
    }
}
