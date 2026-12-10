//! 系统监控采样命令（工具箱「系统监控」工具）、悬浮监控条窗口，
//! 以及点击菜单栏芯片弹出的状态浮层（清理释放 / 系统功能）。

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use deskpet_os::menubar::ChipSections;
use deskpet_os::monitor::{AppMemory, SystemSample};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::state::AppState;

/// 悬浮监控条窗口 label。
pub const MONITORBAR_LABEL: &str = "monitorbar";

/// 菜单栏芯片点击弹出的状态浮层窗口 label。
pub const STATUS_POPOVER_LABEL: &str = "statuspop";

/// 状态浮层逻辑尺寸（与前端 StatusPopoverApp.vue 保持一致）。
const STATUS_POPOVER_WIDTH: f64 = 336.0;
const STATUS_POPOVER_HEIGHT: f64 = 480.0;

/// 最近一次「失焦关闭」时间：点击菜单栏芯片时先触发浮层失焦关闭、再触发按钮回调，
/// 用该时间戳避免同一次点击又立刻把浮层重新打开。
static LAST_BLUR_CLOSE: Mutex<Option<Instant>> = Mutex::new(None);

/// 采样一次系统运行状态：CPU 使用率、内存、网络上下行速率、磁盘卷空间。
#[tauri::command]
pub async fn monitor_sample(app: AppHandle) -> Result<SystemSample, String> {
    // CPU 使用率需相邻两次刷新间隔 ≥ MINIMUM_CPU_UPDATE_INTERVAL，可能短暂阻塞，
    // 同步命令会占用主线程，丢到阻塞线程池执行
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state.monitor.lock().unwrap().sample()
    })
    .await
    .map_err(|err| err.to_string())
}

/// 切换悬浮监控条：已开则关闭并返回 false，未开则创建并返回 true。
/// 成功后广播 `monitorbar://state` 事件（主窗口据此持久化开关，托盘/工具页共用）。
#[tauri::command]
pub async fn monitorbar_toggle(app: AppHandle) -> Result<bool, String> {
    if app.get_webview_window(MONITORBAR_LABEL).is_some() {
        close_monitorbar(&app);
        return Ok(false);
    }
    open_monitorbar(&app).await?;
    Ok(true)
}

/// 打开悬浮监控条窗口（已存在则空操作），成功后广播状态。
pub(crate) async fn open_monitorbar(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(MONITORBAR_LABEL).is_some() {
        return Ok(());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        // 模板同 updater_cmds：无边框透明置顶小窗；HUD 形态不抢焦点、跨工作区可见。
        // 内容宽度随分区开关变化，由悬浮条窗口前端按实际渲染尺寸自适应修正。
        let created = WebviewWindowBuilder::new(
            &app_for_window,
            MONITORBAR_LABEL,
            WebviewUrl::App("index.html?view=monitorbar".into()),
        )
        .title("系统监控")
        .inner_size(220.0, 36.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible_on_all_workspaces(true)
        .build()
        .is_ok();
        if let Some(window) = app_for_window.get_webview_window(MONITORBAR_LABEL) {
            // 无边框透明窗：内容层裁胶囊圆角
            #[cfg(target_os = "macos")]
            if let Ok(ns_window) = window.ns_window() {
                unsafe {
                    deskpet_os::window::round_window(ns_window, 8.0);
                }
            }
            let _ = window.show();
        }
        let _ = tx.send(created);
    })
    .map_err(|err| err.to_string())?;
    let open = rx.await.map_err(|err| err.to_string())?;
    let _ = app.emit("monitorbar://state", open);
    if open {
        Ok(())
    } else {
        Err("悬浮监控条创建失败".to_string())
    }
}

/// 关闭悬浮监控条（不存在则空操作），并广播状态。
pub(crate) fn close_monitorbar(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MONITORBAR_LABEL) {
        let _ = window.close();
        let _ = app.emit("monitorbar://state", false);
    }
}

/// 更新菜单栏监控（macOS：采样绘制为双行芯片图显示在状态项上，只渲染 `sections`
/// 启用的分区（与悬浮条共用同一组开关）；sample 为空即清除）。
/// `show_icon` 控制监控显示期间是否保留桌宠托盘图标。
#[tauri::command]
pub async fn monitor_menubar_set(
    app: AppHandle,
    sample: Option<SystemSample>,
    show_icon: bool,
    sections: Option<ChipSections>,
) -> Result<(), String> {
    // 点击菜单栏芯片 → 打开/关闭状态浮层（每次刷新都重挂，避免芯片重建后丢回调）
    let app_for_click = app.clone();
    deskpet_os::menubar::set_click_handler(move || {
        let app = app_for_click.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = status_popover_toggle(app).await {
                eprintln!("[statuspop] 打开失败: {err}");
            }
        });
    });
    #[cfg(target_os = "macos")]
    {
        let app_for_tray = app.clone();
        app.run_on_main_thread(move || {
            let res = match &sample {
                Some(s) => deskpet_os::menubar::set_chip(s, &sections.unwrap_or_default()),
                None => deskpet_os::menubar::hide(),
            };
            if let Err(err) = res {
                eprintln!("[monitor] 菜单栏状态项更新失败: {err}");
            }
            if let Some(tray) = app_for_tray.tray_by_id("desk-pet-tray") {
                let _ = tray.set_visible(sample.is_none() || show_icon);
            }
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, sample, show_icon, sections);
        Ok(())
    }
}

/// 按应用聚合的内存占用排行（点击菜单栏芯片后的「清理释放」页使用）。
#[tauri::command]
pub async fn app_memory_top(
    app: AppHandle,
    limit: Option<usize>,
) -> Result<Vec<AppMemory>, String> {
    let limit = limit.unwrap_or(12).clamp(1, 50);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state
            .monitor
            .lock()
            .map(|mut monitor| monitor.app_memory_top(limit))
            .map_err(|_| "监控采样器状态异常".to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 释放内存（macOS：`purge` 清理非活跃内存，需管理员授权）。
/// 返回 `true` 表示已执行，`false` 表示用户取消了授权弹窗。
#[tauri::command]
pub async fn memory_release() -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            let output = std::process::Command::new("osascript")
                .args([
                    "-e",
                    "do shell script \"purge\" with administrator privileges",
                ])
                .output()
                .map_err(|err| err.to_string())?;
            if output.status.success() {
                return Ok(true);
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            // 用户点「取消」时 osascript 报 -128，属于正常操作而非错误
            if stderr.contains("User canceled") || stderr.contains("-128") {
                return Ok(false);
            }
            let message = stderr.trim();
            Err(if message.is_empty() {
                "内存释放失败".to_string()
            } else {
                message.to_string()
            })
        })
        .await
        .map_err(|err| err.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("内存释放暂仅支持 macOS".to_string())
    }
}

/// 结束指定 `.app` 包的全部进程（状态浮层应用列表的「关闭」按钮）。
/// 返回 `true` 表示已发送结束信号；包路径非法或目标是本应用时直接报错。
#[tauri::command]
pub async fn app_terminate(app: AppHandle, bundle: String) -> Result<bool, String> {
    let path = PathBuf::from(&bundle);
    if !path.is_absolute() || !path.extension().is_some_and(|ext| ext == "app") {
        return Err("非法的应用包路径".to_string());
    }
    if let Ok(exe) = std::env::current_exe()
        && exe.starts_with(&path)
    {
        return Err("不能关闭 Desk Pet 自身".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state
            .monitor
            .lock()
            .map(|mut monitor| monitor.app_terminate(&bundle))
            .map_err(|_| "监控采样器状态异常".to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// 切换菜单栏状态浮层：可见则隐藏；已存在（隐藏态）则按当前芯片位置重定位并
/// 即时显示（webview 常驻，无重载不闪白）；不存在才创建。
#[tauri::command]
pub async fn status_popover_toggle(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(STATUS_POPOVER_LABEL)
        && window.is_visible().unwrap_or(false)
    {
        let _ = window.hide();
        return Ok(());
    }
    // 同一次点击里「失焦关闭」刚发生：不再重新打开
    if let Ok(slot) = LAST_BLUR_CLOSE.lock()
        && let Some(at) = *slot
        && at.elapsed() < Duration::from_millis(300)
    {
        return Ok(());
    }
    if app.get_webview_window(STATUS_POPOVER_LABEL).is_some() {
        reposition_status_popover(&app);
        return Ok(());
    }
    open_status_popover(&app).await
}

/// 前端主动关闭浮层（失焦 / Esc）：记录时间戳，避免紧接着的芯片点击又把它打开。
/// 窗口常驻复用（同快捷搜索窗模式），只隐藏不销毁——重显无 webview 重载，
/// 不闪白底也不卡顿。
#[tauri::command]
pub async fn status_popover_close(app: AppHandle) -> Result<(), String> {
    if let Ok(mut slot) = LAST_BLUR_CLOSE.lock() {
        *slot = Some(Instant::now());
    }
    if let Some(window) = app.get_webview_window(STATUS_POPOVER_LABEL) {
        let _ = window.hide();
    }
    Ok(())
}

/// 芯片正下方的浮层原点：x 居中芯片并钳位到芯片所在屏（多屏下主屏宽度会跨屏
/// 钳位，副屏点击浮层被拉到主屏 → 视觉上「点不开」）；y 紧贴芯片下沿。
/// 必须在主线程调用（item_frame 的 AppKit 约束）。
fn popover_origin(app: &AppHandle, frame: (f64, f64, f64, f64)) -> (f64, f64) {
    let (x, y, width, height) = frame;
    // 芯片中心（全局逻辑坐标，x 与 Tauri/tao 的 top-left 原点空间一致）
    let chip_center_x = x + width / 2.0;
    let mut px = chip_center_x - STATUS_POPOVER_WIDTH / 2.0;
    let py = y + height + 4.0;
    // 按 x 落区找芯片所在屏，找不到回退主屏
    let monitor = app
        .available_monitors()
        .ok()
        .and_then(|monitors| {
            monitors
                .iter()
                .find(|m| {
                    let scale = m.scale_factor();
                    let mx = f64::from(m.position().x) / scale;
                    let mw = f64::from(m.size().width) / scale;
                    chip_center_x >= mx && chip_center_x < mx + mw
                })
                .cloned()
        })
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor();
        let mx = f64::from(monitor.position().x) / scale;
        let screen_w = f64::from(monitor.size().width) / scale;
        let left = mx + 8.0;
        let right = (mx + screen_w - STATUS_POPOVER_WIDTH - 8.0).max(left);
        px = px.clamp(left, right);
    }
    (px.round(), py.round())
}

/// 常驻窗口重显：按当前芯片 frame 重定位（芯片可能已随活跃屏切换）后显示并
/// 聚焦，同时广播 `statuspop://shown` 供前端刷新数据/外观（隐藏期间可能已变）。
fn reposition_status_popover(app: &AppHandle) {
    let app_show = app.clone();
    let _ = app.run_on_main_thread(move || {
        let frame = deskpet_os::menubar::item_frame();
        let Some(window) = app_show.get_webview_window(STATUS_POPOVER_LABEL) else {
            return;
        };
        if let Some(frame) = frame {
            let (px, py) = popover_origin(&app_show, frame);
            let _ = window.set_position(tauri::LogicalPosition::new(px, py));
        }
        let _ = window.show();
        let _ = window.set_focus();
    });
    let _ = app.emit_to(STATUS_POPOVER_LABEL, "statuspop://shown", ());
}

/// 首次创建状态浮层窗口（建后隐藏，显示时机交前端）。
async fn open_status_popover(app: &AppHandle) -> Result<(), String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_for_window = app.clone();
    app.run_on_main_thread(move || {
        // 芯片 frame 必须在主线程读取（AppKit 约束）：async 命令跑在异步线程池上，
        // 在外面调用 item_frame() 会因主线程校验静默返回 None，浮层落不到芯片下方。
        let frame = deskpet_os::menubar::item_frame();
        let created = WebviewWindowBuilder::new(
            &app_for_window,
            STATUS_POPOVER_LABEL,
            WebviewUrl::App("index.html?view=statuspop".into()),
        )
        .title("系统状态")
        .inner_size(STATUS_POPOVER_WIDTH, STATUS_POPOVER_HEIGHT)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        // 系统阴影会围绕窗口半透明边距渲染出一圈灰色边框（与全应用其他透明窗口
        // 不一致）；浮层深度感由卡片自身的 CSS 阴影提供，这里必须关闭
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(true)
        .build()
        .is_ok();
        if let Some(window) = app_for_window.get_webview_window(STATUS_POPOVER_LABEL) {
            if let Some(frame) = frame {
                let (px, py) = popover_origin(&app_for_window, frame);
                let _ = window.set_position(tauri::LogicalPosition::new(px, py));
            }
            #[cfg(target_os = "macos")]
            if let Ok(ns_window) = window.ns_window() {
                unsafe {
                    // 与卡片圆角同心：卡片 rounded-12 + 内缩边距 6 → 18（见 window.rs 约定）
                    deskpet_os::window::round_window(ns_window, 18.0);
                }
            }
            // 不在此处 show：新建 webview 尚未加载页面/应用主题，立即显示会闪一帧
            // 默认底色；显示时机交前端（外观同步 + 首帧绘制完成后自行 show，见
            // StatusPopoverApp.vue onMounted）。仅首次创建走此路径，之后 hide/show 复用。
        }
        let _ = tx.send(created);
    })
    .map_err(|err| err.to_string())?;
    let created = rx.await.map_err(|err| err.to_string())?;
    if !created {
        return Err("状态浮层创建失败".to_string());
    }
    // 兜底：webview 加载异常导致前端未能 show 时，1.2s 后强制显示，
    // 避免「点击无反应」（窗口存在但不可见，再次点击反而会走隐藏分支）。
    // 取 1.2s 是为避开正常加载窗口（约几百毫秒），不与前端 show 抢先。
    let app_fallback = app.clone();
    let app_probe = app_fallback.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let _ = app_probe.run_on_main_thread(move || {
            if let Some(window) = app_fallback.get_webview_window(STATUS_POPOVER_LABEL)
                && !window.is_visible().unwrap_or(true)
            {
                let _ = window.show();
                let _ = window.set_focus();
            }
        });
    });
    Ok(())
}
