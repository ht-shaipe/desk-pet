//! 窗口外观辅助（macOS）。

use objc2::MainThreadMarker;
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSApplication;

/// 激活当前应用并把键盘焦点抢过来（全局快捷键呼出窗口场景）。
///
/// macOS 上后台应用的窗口经 `makeKeyAndOrderFront`（Tauri `set_focus`）只会
/// 置前窗口，不会激活应用，键盘事件仍发往原前台应用（表现为呼出的搜索窗
/// 无法打字、Esc 无响应）。`activateIgnoringOtherApps` 在 accessory
/// （隐藏 Dock）模式下同样有效。仅主线程生效（内部经 MainThreadMarker 校验）。
pub fn activate_app() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)] // activate()（macOS 14+）只在无前台应用时才激活，抢焦点场景必须 ignore
    app.activateIgnoringOtherApps(true);
}

/// 把 NSWindow 内容层裁成圆角。
///
/// 面板/通知卡片的 CSS 阴影会延伸进窗口四周的透明边距，被方形窗口边界硬裁出
/// 直角半透明带（阴影向下偏移，底边最明显）；裁剪后窗体最外层轮廓变为圆角，
/// 阴影带随之圆角收边。`radius_points` 应与页面卡片圆角 + 内缩边距同心：
/// 主窗口 16 + 8 = 24，通知窗口卡片贴边 20 → 20。
///
/// # Safety
/// `ns_window` 必须是有效的 NSWindow 指针（Tauri `ns_window()` 的返回值），
/// 且窗口已创建。
pub unsafe fn round_window(ns_window: *mut std::ffi::c_void, radius_points: f64) {
    let window = ns_window as *mut AnyObject;
    let content: *mut AnyObject = msg_send![window, contentView];
    if content.is_null() {
        return;
    }
    let mut layer: *mut AnyObject = msg_send![content, layer];
    if layer.is_null() {
        // 非层守护视图先开启层守护再取层（WKWebView 本身层守护，通常不会走到）
        let _: () = msg_send![content, setWantsLayer: true];
        layer = msg_send![content, layer];
    }
    if layer.is_null() {
        return;
    }
    let _: () = msg_send![layer, setCornerRadius: radius_points];
    let _: () = msg_send![layer, setMasksToBounds: true];
}
