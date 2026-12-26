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

/// CI 窗口截图（借鉴 Arke window-shots：发版自动截各窗口图）。
///
/// 把当前进程所有在屏窗口逐个截成 PNG 写入 `dir`，返回写入的文件路径。
/// 只截自有窗口——macOS 免屏幕录制权限（TCC 只管截其他进程的窗口内容）。
/// 供 window-shots workflow 用 `DESKPET_CI_SHOTS` 环境变量触发，非 CI 场景无副作用。
pub fn capture_own_windows(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    capture::capture_own_windows(dir)
}

/// 是否有其他 App 的全屏窗口铺满主屏（用于全屏自动隐藏桌宠）。
pub fn frontmost_fullscreen() -> bool {
    capture::frontmost_fullscreen()
}

mod capture {
    use core_graphics::geometry::CGRect;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    type CFArrayRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFNumberRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFURLRef = *const c_void;
    type CFTypeRef = *const c_void;
    type CGImageRef = *const c_void;

    /// kCGWindowListOptionOnScreenOnly
    const OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
    /// kCGWindowListOptionIncludingWindow
    const OPTION_INCLUDING_WINDOW: u32 = 1 << 3;
    /// kCGWindowImageDefault
    const IMAGE_OPTION_DEFAULT: u32 = 0;
    /// kCFStringEncodingUTF8
    const CF_ENCODING_UTF8: u32 = 0x0800_0100;
    /// kCFURLPOSIXPathStyle
    const CF_URL_POSIX_PATH_STYLE: isize = 0;
    /// kCFNumberSInt32Type
    const CF_NUMBER_SINT32: isize = 3;

    unsafe extern "C" {
        // CoreGraphics
        static kCGWindowNumber: CFStringRef;
        static kCGWindowOwnerPID: CFStringRef;
        static kCGWindowBounds: CFStringRef;
        static kCGWindowLayer: CFStringRef;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect)
        -> bool;
        fn CGWindowListCreateImage(
            screen_bounds: CGRect,
            list_option: u32,
            window_id: u32,
            image_option: u32,
        ) -> CGImageRef;
        // CoreFoundation
        fn CFRelease(obj: CFTypeRef);
        fn CFArrayGetCount(array: CFArrayRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFDictionaryRef, key: CFStringRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFNumberRef, the_type: isize, value_ptr: *mut c_void) -> bool;
        fn CFStringCreateWithCString(
            alloc: CFTypeRef,
            c_str: *const u8,
            encoding: u32,
        ) -> CFStringRef;
        fn CFURLCreateWithFileSystemPath(
            alloc: CFTypeRef,
            file_path: CFStringRef,
            path_style: isize,
            is_directory: bool,
        ) -> CFURLRef;
    }

    // ImageIO（独立 framework，单独 extern 块挂 link 属性）
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(
            url: CFURLRef,
            type_id: CFStringRef,
            count: isize,
            options: CFDictionaryRef,
        ) -> CFTypeRef;
        fn CGImageDestinationAddImage(
            dest: CFTypeRef,
            image: CGImageRef,
            properties: CFDictionaryRef,
        ) -> bool;
        fn CGImageDestinationFinalize(dest: CFTypeRef) -> bool;
    }

    /// 从窗口信息字典里读 i32（窗口号 / PID）。
    ///
    /// # Safety
    /// `dict` 必须是 CGWindowListCopyWindowInfo 返回数组里的有效窗口信息字典。
    unsafe fn dict_i32(dict: CFDictionaryRef, key: CFStringRef) -> Option<i32> {
        unsafe {
            let value = CFDictionaryGetValue(dict, key);
            if value.is_null() {
                return None;
            }
            let mut out: i32 = 0;
            if CFNumberGetValue(
                value as CFNumberRef,
                CF_NUMBER_SINT32,
                &mut out as *mut i32 as *mut c_void,
            ) {
                Some(out)
            } else {
                None
            }
        }
    }

    /// 把单个窗口截成 `dir/cgwindow-<id>.png`。
    fn write_window_png(dir: &Path, window_id: u32, bounds: CGRect) -> Option<PathBuf> {
        // SAFETY: bounds 来自系统返回的窗口信息字典；各 CF 对象 +1 引用按位释放，
        // 任何一步失败都不泄漏（未写入的临时文件留待 workflow 上传时忽略）。
        unsafe {
            let image = CGWindowListCreateImage(
                bounds,
                OPTION_INCLUDING_WINDOW | OPTION_ON_SCREEN_ONLY,
                window_id,
                IMAGE_OPTION_DEFAULT,
            );
            if image.is_null() {
                return None;
            }
            let path = dir.join(format!("cgwindow-{window_id}.png"));
            let Some(c_path) = path.to_str() else {
                CFRelease(image);
                return None;
            };
            let cf_path =
                CFStringCreateWithCString(std::ptr::null(), c_path.as_ptr(), CF_ENCODING_UTF8);
            let cf_url = CFURLCreateWithFileSystemPath(
                std::ptr::null(),
                cf_path,
                CF_URL_POSIX_PATH_STYLE,
                false,
            );
            // CGImageDestination 的 type 参数直接吃 UTI 字符串（"public.png"），
            // 无需 UTType 对象（legacy UTTypeCreateFromIdentifier 已从 macOS 26 SDK 移除）
            let png_uti = CFStringCreateWithCString(
                std::ptr::null(),
                c"public.png".as_ptr() as *const u8,
                CF_ENCODING_UTF8,
            );
            let dest = if png_uti.is_null() || cf_url.is_null() {
                std::ptr::null()
            } else {
                CGImageDestinationCreateWithURL(cf_url, png_uti, 1, std::ptr::null())
            };
            let written = !dest.is_null()
                && CGImageDestinationAddImage(dest, image, std::ptr::null())
                && CGImageDestinationFinalize(dest);
            if !dest.is_null() {
                CFRelease(dest);
            }
            if !png_uti.is_null() {
                CFRelease(png_uti);
            }
            if !cf_url.is_null() {
                CFRelease(cf_url);
            }
            if !cf_path.is_null() {
                CFRelease(cf_path);
            }
            CFRelease(image);
            if written { Some(path) } else { None }
        }
    }

    /// 是否有其他 App 的普通窗口（layer 0）完全铺满主显示器，用于全屏自动隐藏。
    pub fn frontmost_fullscreen() -> bool {
        let display = core_graphics::display::CGDisplay::main().bounds();
        let pid = std::process::id() as i32;
        // SAFETY: 所有 CF 对象按位释放；窗口信息只读，不涉及截屏内容（免屏幕录制权限）。
        unsafe {
            let array = CGWindowListCopyWindowInfo(OPTION_ON_SCREEN_ONLY, 0);
            if array.is_null() {
                return false;
            }
            let count = CFArrayGetCount(array);
            let mut full = false;
            for i in 0..count {
                let dict = CFArrayGetValueAtIndex(array, i) as CFDictionaryRef;
                if dict.is_null() {
                    continue;
                }
                // 跳过自己的窗口（桌宠/面板）
                if let Some(wpid) = dict_i32(dict, kCGWindowOwnerPID)
                    && wpid == pid
                {
                    continue;
                }
                // 只认普通应用窗口层（排除菜单栏/Dock/浮层）
                if let Some(layer) = dict_i32(dict, kCGWindowLayer)
                    && layer != 0
                {
                    continue;
                }
                let bounds_val = CFDictionaryGetValue(dict, kCGWindowBounds);
                if bounds_val.is_null() {
                    continue;
                }
                let mut rect: CGRect = std::mem::zeroed();
                if !CGRectMakeWithDictionaryRepresentation(bounds_val as CFDictionaryRef, &mut rect)
                {
                    continue;
                }
                // 全屏窗口 bounds 与主显示器 bounds 一致（2pt 容差）
                if (rect.origin.x - display.origin.x).abs() <= 2.0
                    && (rect.origin.y - display.origin.y).abs() <= 2.0
                    && (rect.size.width - display.size.width).abs() <= 2.0
                    && (rect.size.height - display.size.height).abs() <= 2.0
                {
                    full = true;
                    break;
                }
            }
            CFRelease(array as CFTypeRef);
            full
        }
    }

    pub fn capture_own_windows(dir: &Path) -> Vec<PathBuf> {
        let pid = std::process::id() as i32;
        let mut saved = Vec::new();
        // SAFETY: 窗口列表为系统拷贝（+1 引用，用毕释放）；逐项只读字典标量，
        // 截图与写盘均为自有窗口，不受 TCC 屏幕录制限制。
        unsafe {
            let list = CGWindowListCopyWindowInfo(OPTION_ON_SCREEN_ONLY, 0);
            if list.is_null() {
                return saved;
            }
            let count = CFArrayGetCount(list);
            for idx in 0..count {
                let info = CFArrayGetValueAtIndex(list, idx) as CFDictionaryRef;
                if info.is_null() {
                    continue;
                }
                let owner = dict_i32(info, kCGWindowOwnerPID);
                if owner != Some(pid) {
                    continue;
                }
                let Some(window_id) = dict_i32(info, kCGWindowNumber) else {
                    continue;
                };
                let bounds_dict = CFDictionaryGetValue(info, kCGWindowBounds) as CFDictionaryRef;
                let mut bounds = CGRect::new(
                    &core_graphics::geometry::CGPoint::new(0.0, 0.0),
                    &core_graphics::geometry::CGSize::new(0.0, 0.0),
                );
                if bounds_dict.is_null()
                    || !CGRectMakeWithDictionaryRepresentation(bounds_dict, &mut bounds)
                    || bounds.size.width < 8.0
                    || bounds.size.height < 8.0
                {
                    continue;
                }
                if let Some(path) = write_window_png(dir, window_id as u32, bounds) {
                    saved.push(path);
                }
            }
            CFRelease(list);
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fullscreen_detect_does_not_panic() {
        // 真正调用 CGWindowList：只需验证 FFI 不崩溃（是否有全屏窗口取决于当前桌面）
        let _ = super::frontmost_fullscreen();
    }
}
