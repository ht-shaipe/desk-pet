//! 全局快捷搜索窗：Spotlight 式呼出，聚合启动项 / 已装应用 / 收藏 / 剪贴板 / 工具。
//! 窗口常驻（首次创建后隐藏复用），失焦 / Esc 由前端隐藏。

use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindowBuilder,
};

pub const QUICKSEARCH_LABEL: &str = "quicksearch";

/// 逻辑尺寸（乘以显示器缩放比换算物理像素）。
const QUICKSEARCH_W: f64 = 640.0;
const QUICKSEARCH_H: f64 = 460.0;

/// 呼出 / 隐藏快捷搜索窗（全局快捷键入口，也注册为命令供前端调用）。
pub fn toggle_quicksearch(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(QUICKSEARCH_LABEL) {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
            return;
        }
        // 显示路径含 NSWindow 指针操作与 AppKit activate（须主线程）；
        // 命令调用（设置页测试按钮）在 worker 线程，统一调度到主线程执行
        let app_for_show = app.clone();
        let _ = app.run_on_main_thread(move || position_and_show(&app_for_show));
        return;
    }
    let app_for_window = app.clone();
    let _ = app.run_on_main_thread(move || {
        let created = WebviewWindowBuilder::new(
            &app_for_window,
            QUICKSEARCH_LABEL,
            WebviewUrl::App("index.html?view=quicksearch".into()),
        )
        .title("快捷搜索")
        .inner_size(QUICKSEARCH_W, QUICKSEARCH_H)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .visible(false)
        .build()
        .is_ok();
        if !created {
            return;
        }
        position_and_show(&app_for_window);
    });
}

/// 把搜索窗定位到光标所在显示器（找不到用主屏）顶部约 18% 处并显示。
fn position_and_show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(QUICKSEARCH_LABEL) else {
        return;
    };
    // 无边框透明窗：内容层裁圆角（与其他窗口同一套外观语言）。
    // 半径与卡片圆角同心：卡片 rounded-2xl(16) + 边距 p-2(8) = 24（同主窗）
    #[cfg(target_os = "macos")]
    if let Ok(ns_window) = window.ns_window() {
        unsafe {
            deskpet_os::window::round_window(ns_window, 24.0);
        }
    }
    let monitor = app.cursor_position().ok().and_then(|cursor| {
        let (cx, cy) = (cursor.x as i64, cursor.y as i64);
        app.available_monitors()
            .ok()?
            .into_iter()
            .find(|m| {
                let (mx, my) = (m.position().x as i64, m.position().y as i64);
                let (mw, mh) = (m.size().width as i64, m.size().height as i64);
                cx >= mx && cx < mx + mw && cy >= my && cy < my + mh
            })
    });
    let fallback_scale = window.scale_factor().unwrap_or(1.0);
    let (origin, size, scale) = match &monitor {
        Some(m) => (
            (m.position().x as f64, m.position().y as f64),
            (m.size().width as f64, m.size().height as f64),
            m.scale_factor(),
        ),
        None => ((0.0, 0.0), (1280.0 * fallback_scale, 800.0 * fallback_scale), fallback_scale),
    };
    let w = QUICKSEARCH_W * scale;
    let h = QUICKSEARCH_H * scale;
    let x = origin.0 + (size.0 - w) / 2.0;
    let y = origin.1 + size.1 * 0.18;
    let _ = window.set_size(PhysicalSize::new(w.round() as u32, h.round() as u32));
    let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = window.unminimize();
    // 全局快捷键触发时应用在后台：仅 set_focus（makeKeyAndOrderFront）不会把
    // 键盘焦点从当前应用切过来，必须先激活本应用，否则搜索窗无法打字
    #[cfg(target_os = "macos")]
    deskpet_os::window::activate_app();
    let _ = window.show();
    let _ = window.set_focus();
    // 前端收到后清空输入并聚焦（隐藏后再次呼出也走这里）
    let _ = app.emit_to(QUICKSEARCH_LABEL, "quicksearch://shown", ());
}

/// 前端调用：呼出 / 隐藏快捷搜索窗（设置页测试按钮等入口）。
#[tauri::command]
pub fn quicksearch_toggle(app: AppHandle) {
    toggle_quicksearch(&app);
}
