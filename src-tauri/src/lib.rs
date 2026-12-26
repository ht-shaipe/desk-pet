mod channel;
mod history;
mod mcp;
pub mod mcp_server;
mod paths;
mod state;
mod tauri_cmds;
mod tray;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_drag::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            tauri_cmds::settings_cmds::get_settings,
            tauri_cmds::settings_cmds::save_settings,
            tauri_cmds::settings_cmds::set_pet_avatar,
            tauri_cmds::settings_cmds::reset_pet_avatar,
            tauri_cmds::launcher_cmds::get_launcher,
            tauri_cmds::launcher_cmds::save_launcher,
            tauri_cmds::launcher_cmds::launch_item,
            tauri_cmds::launcher_cmds::get_app_icon,
            tauri_cmds::launcher_cmds::get_app_icon_by_value,
            tauri_cmds::launcher_cmds::list_apps,
            tauri_cmds::chat_cmds::get_chat_messages,
            tauri_cmds::chat_cmds::add_chat_message,
            tauri_cmds::chat_cmds::delete_chat_message,
            tauri_cmds::chat_cmds::delete_chat_messages_from,
            tauri_cmds::chat_cmds::clear_chat_messages,
            tauri_cmds::clipboard_cmds::get_clipboard_history,
            tauri_cmds::clipboard_cmds::clear_clipboard_history,
            tauri_cmds::clipboard_cmds::set_clipboard_pinned,
            tauri_cmds::clipboard_cmds::delete_clipboard_entry,
            tauri_cmds::clipboard_cmds::delete_clipboard_entries,
            tauri_cmds::clipboard_cmds::merge_clipboard_entries,
            tauri_cmds::clipboard_cmds::copy_to_clipboard,
            tauri_cmds::clipboard_cmds::copy_image_to_clipboard,
            tauri_cmds::clipboard_cmds::get_clip_image_dir,
            tauri_cmds::shelf_cmds::shelf_list,
            tauri_cmds::shelf_cmds::shelf_add,
            tauri_cmds::shelf_cmds::shelf_remove,
            tauri_cmds::shelf_cmds::shelf_clear,
            tauri_cmds::shelf_cmds::shelf_open,
            tauri_cmds::shelf_cmds::preview_path,
            tauri_cmds::shelf_cmds::copy_file_to_clipboard,
            tauri_cmds::backup_cmds::backup_export,
            tauri_cmds::backup_cmds::backup_import,
            tauri_cmds::screentime_cmds::screen_time_samples,
            tauri_cmds::screentime_cmds::screen_time_clear,
            tauri_cmds::fullscreen_cmds::set_fullscreen_hide,
            tauri_cmds::favorite_cmds::get_favorites,
            tauri_cmds::favorite_cmds::upsert_favorites,
            tauri_cmds::favorite_cmds::delete_favorites,
            tauri_cmds::favorite_cmds::clear_favorites,
            tauri_cmds::favorite_cmds::read_favorite_import_file,
            tauri_cmds::favorite_cmds::write_favorite_export_file,
            tauri_cmds::schedule_cmds::schedule_list,
            tauri_cmds::schedule_cmds::schedule_upsert,
            tauri_cmds::schedule_cmds::schedule_delete,
            tauri_cmds::schedule_cmds::schedule_mark_status,
            tauri_cmds::schedule_cmds::schedule_due,
            tauri_cmds::schedule_cmds::schedule_mark_reminded,
            tauri_cmds::schedule_cmds::schedule_open,
            tauri_cmds::schedule_cmds::schedule_list_subtasks,
            tauri_cmds::schedule_cmds::schedule_list_all_subtasks,
            tauri_cmds::schedule_cmds::schedule_add_subtask,
            tauri_cmds::schedule_cmds::schedule_update_subtask,
            tauri_cmds::schedule_cmds::schedule_delete_subtask,
            tauri_cmds::system_cmds::quick_action,
            tauri_cmds::system_cmds::get_platform,
            tauri_cmds::system_cmds::is_low_power_mode,
            tauri_cmds::system_cmds::network_is_expensive,
            tauri_cmds::system_cmds::ci_shots_dir,
            tauri_cmds::system_cmds::set_show_dock,
            tauri_cmds::system_cmds::debug_log,
            tauri_cmds::pointer_cmds::pointer_state,
            tauri_cmds::toolbox_cmds::get_clipboard_image,
            tauri_cmds::toolbox_cmds::set_clipboard_image,
            tauri_cmds::toolbox_cmds::save_qr_png,
            tauri_cmds::toolbox_cmds::save_image,
            tauri_cmds::toolbox_cmds::list_image_files,
            tauri_cmds::toolbox_cmds::compress_image_data,
            tauri_cmds::toolbox_cmds::compress_image_file,
            tauri_cmds::toolbox_cmds::save_compressed_image,
            tauri_cmds::toolbox_cmds::reveal_path,
            tauri_cmds::toolbox_cmds::http_request,
            tauri_cmds::toolbox_cmds::document_convert,
            tauri_cmds::toolbox_cmds::save_document_markdown,
            tauri_cmds::toolbox_cmds::hash_file,
            tauri_cmds::cleanup_cmds::disk_cleanup_scan,
            tauri_cmds::cleanup_cmds::disk_cleanup_plan,
            tauri_cmds::cleanup_cmds::disk_cleanup_delete,
            tauri_cmds::cleanup_cmds::disk_cleanup_cancel,
            tauri_cmds::cleanup_cmds::disk_cleanup_candidates,
            tauri_cmds::cleanup_cmds::app_cache_scan,
            tauri_cmds::cleanup_cmds::app_cache_clean,
            tauri_cmds::cleanup_cmds::disk_cleanup_usage,
            tauri_cmds::cleanup_cmds::disk_list_volumes,
            tauri_cmds::cleanup_cmds::disk_open_full_disk_access,
            tauri_cmds::disk_analysis_cmds::disk_analysis_start,
            tauri_cmds::disk_analysis_cmds::disk_analysis_cancel,
            tauri_cmds::disk_analysis_cmds::disk_analysis_plan,
            tauri_cmds::disk_analysis_cmds::disk_analysis_delete,
            tauri_cmds::analyze_cmds::disk_analyzer_open,
            tauri_cmds::analyze_cmds::disk_analyze_scan,
            tauri_cmds::analyze_cmds::disk_analyze_layout,
            tauri_cmds::analyze_cmds::disk_analyze_marks,
            tauri_cmds::analyze_cmds::disk_analyze_top_files,
            tauri_cmds::analyze_cmds::disk_analyze_plan,
            tauri_cmds::analyze_cmds::disk_analyze_delete,
            tauri_cmds::analyze_cmds::disk_analyze_close,
            tauri_cmds::analyze_cmds::disk_snapshot_list,
            tauri_cmds::analyze_cmds::disk_snapshot_save,
            tauri_cmds::analyze_cmds::disk_snapshot_delete,
            tauri_cmds::analyze_cmds::disk_growth_compare,
            tauri_cmds::analyze_cmds::disk_growth_details,
            tauri_cmds::analyze_cmds::disk_growth_file_details,
            tauri_cmds::analyze_cmds::disk_growth_export_html,
            tauri_cmds::analyze_cmds::disk_system_info,
            tauri_cmds::analyze_cmds::disk_analyze_insights,
            tauri_cmds::updater_cmds::updater_open,
            tauri_cmds::diff_cmds::text_diff,
            tauri_cmds::channel_cmds::channel_start,
            tauri_cmds::channel_cmds::channel_stop,
            tauri_cmds::channel_cmds::channel_report_user,
            tauri_cmds::channel_cmds::channel_task_ack,
            tauri_cmds::channel_cmds::channel_task_progress,
            tauri_cmds::mcp_cmds::mcp_connect,
            tauri_cmds::mcp_cmds::mcp_disconnect,
            tauri_cmds::mcp_cmds::mcp_server_tools,
            tauri_cmds::mcp_cmds::mcp_call_tool,
            tauri_cmds::mcp_cmds::mcp_server_status,
            tauri_cmds::docs_cmds::docs_open,
            tauri_cmds::http_cmds::http_open,
            tauri_cmds::media_cmds::media_open,
            tauri_cmds::media_cmds::ffmpeg_detect,
            tauri_cmds::media_cmds::ffmpeg_install,
            tauri_cmds::media_cmds::media_probe_audio,
            tauri_cmds::media_cmds::media_extract_audio,
            tauri_cmds::media_cmds::media_extract_cancel,
            tauri_cmds::media_cmds::media_reveal,
            tauri_cmds::media_stt_cmds::whisper_detect,
            tauri_cmds::media_stt_cmds::whisper_install,
            tauri_cmds::media_stt_cmds::media_stt_model_specs,
            tauri_cmds::media_stt_cmds::media_stt_models,
            tauri_cmds::media_stt_cmds::media_stt_model_download,
            tauri_cmds::media_stt_cmds::media_stt_model_delete,
            tauri_cmds::media_stt_cmds::media_stt_model_cancel,
            tauri_cmds::media_stt_cmds::media_transcribe,
            tauri_cmds::media_stt_cmds::media_transcribe_cancel,
            tauri_cmds::media_tts_cmds::media_tts_voices,
            tauri_cmds::media_tts_cmds::media_tts_speak,
            tauri_cmds::media_tts_cmds::media_tts_speak_stop,
            tauri_cmds::media_tts_cmds::media_tts_save,
            tauri_cmds::media_tts_edge_cmds::media_tts_edge_voices,
            tauri_cmds::media_tts_edge_cmds::media_tts_edge_speak,
            tauri_cmds::media_tts_edge_cmds::media_tts_edge_speak_stop,
            tauri_cmds::media_tts_edge_cmds::media_tts_edge_save,
            tauri_cmds::http_store_cmds::list_http_saved,
            tauri_cmds::http_store_cmds::upsert_http_saved,
            tauri_cmds::http_store_cmds::delete_http_saved,
            tauri_cmds::http_store_cmds::rename_http_group,
            tauri_cmds::http_store_cmds::delete_http_group,
            tauri_cmds::http_store_cmds::list_http_history,
            tauri_cmds::http_store_cmds::clear_http_history,
            tauri_cmds::http_store_cmds::list_http_envs,
            tauri_cmds::http_store_cmds::upsert_http_env,
            tauri_cmds::http_store_cmds::delete_http_env,
            tauri_cmds::http_store_cmds::set_active_http_env,
            tauri_cmds::http_store_cmds::list_http_responses,
            tauri_cmds::http_store_cmds::clear_http_responses,
            tauri_cmds::http_store_cmds::http_cookie_list,
            tauri_cmds::http_store_cmds::http_cookie_clear,
            tauri_cmds::http_store_cmds::http_sse_start,
            tauri_cmds::http_store_cmds::http_sse_stop,
            tauri_cmds::textdiff_cmds::textdiff_open,
            tauri_cmds::docs_cmds::docs_add_dir,
            tauri_cmds::docs_cmds::docs_list_dirs,
            tauri_cmds::docs_cmds::docs_remove_dir,
            tauri_cmds::docs_cmds::docs_scan_start,
            tauri_cmds::docs_cmds::docs_task_cancel,
            tauri_cmds::docs_cmds::docs_query,
            tauri_cmds::docs_cmds::docs_list_exts,
            tauri_cmds::docs_cmds::docs_delete_item,
            tauri_cmds::images_cmds::images_open,
            tauri_cmds::images_cmds::images_open_path,
            tauri_cmds::images_cmds::images_add_dir,
            tauri_cmds::images_cmds::images_list_dirs,
            tauri_cmds::images_cmds::images_remove_dir,
            tauri_cmds::images_cmds::images_scan_start,
            tauri_cmds::images_cmds::images_task_cancel,
            tauri_cmds::images_cmds::images_query,
            tauri_cmds::images_cmds::images_detail,
            tauri_cmds::images_cmds::images_set_fav,
            tauri_cmds::images_cmds::images_delete_item,
            tauri_cmds::images_cmds::images_list_tags,
            tauri_cmds::images_cmds::images_item_tag_pairs,
            tauri_cmds::images_cmds::images_add_tag,
            tauri_cmds::images_cmds::images_rename_tag,
            tauri_cmds::images_cmds::images_delete_tag,
            tauri_cmds::images_cmds::images_set_item_tag,
            tauri_cmds::images_cmds::images_list_saved_views,
            tauri_cmds::images_cmds::images_add_saved_view,
            tauri_cmds::images_cmds::images_delete_saved_view,
            tauri_cmds::images_cmds::images_dedup_start,
            tauri_cmds::images_cmds::images_dup_groups,
            tauri_cmds::images_cmds::images_phash_start,
            tauri_cmds::images_cmds::images_similar_groups,
            tauri_cmds::images_cmds::images_delete_paths,
            tauri_cmds::monitor_cmds::monitor_sample,
            tauri_cmds::monitor_cmds::monitorbar_toggle,
            tauri_cmds::monitor_cmds::monitor_menubar_set,
            tauri_cmds::monitor_cmds::app_memory_top,
            tauri_cmds::monitor_cmds::memory_release,
            tauri_cmds::monitor_cmds::app_terminate,
            tauri_cmds::monitor_cmds::status_popover_toggle,
            tauri_cmds::monitor_cmds::status_popover_close,
            tauri_cmds::quicksearch_cmds::quicksearch_toggle,
            tauri_cmds::shortcut_cmds::set_shortcuts,
            tauri_cmds::system_cmds::system_state_get,
            tauri_cmds::system_cmds::system_state_set,
            tauri_cmds::system_cmds::main_open,
            tauri_cmds::system_cmds::app_exit,
            tauri_cmds::uninstall_cmds::uninstall_rescan,
            tauri_cmds::uninstall_cmds::uninstall_current,
            tauri_cmds::uninstall_cmds::uninstall_clean,
            tauri_cmds::uninstall_cmds::uninstall_close,
            tauri_cmds::net_tools_cmds::port_scan_parse,
            tauri_cmds::net_tools_cmds::port_scan_single,
            tauri_cmds::net_tools_cmds::port_scan_local_ip,
            tauri_cmds::embed_cmds::embed_get_config,
            tauri_cmds::embed_cmds::embed_set_config,
            tauri_cmds::embed_cmds::embed_status,
            tauri_cmds::embed_cmds::embed_local_download_start,
            tauri_cmds::embed_cmds::embed_local_download_cancel,
            tauri_cmds::embed_cmds::embed_backfill_start,
            tauri_cmds::embed_cmds::embed_backfill_cancel,
            tauri_cmds::embed_cmds::embed_search,
            tauri_cmds::history_cmds::history_query,
            tauri_cmds::history_cmds::history_apps_at,
            tauri_cmds::net_tools_cmds::file_lock_holders,
            tauri_cmds::net_tools_cmds::port_connections,
            tauri_cmds::net_tools_cmds::process_terminate,
            tauri_cmds::net_tools_cmds::app_cpu_top,
            tauri_cmds::mcp_server_cmds::mcp_builtin_status,
            tauri_cmds::mcp_server_cmds::mcp_builtin_set_enabled,
            tauri_cmds::password_cmds::list_passwords,
            tauri_cmds::password_cmds::upsert_password,
            tauri_cmds::password_cmds::delete_password,
            tauri_cmds::password_cmds::rename_password_category,
            tauri_cmds::password_cmds::delete_password_category,
            tauri_cmds::password_cmds::copy_password_secret,
            tauri_cmds::password_cmds::export_passwords,
            tauri_cmds::password_cmds::import_passwords,
            tauri_cmds::password_cmds::import_passwords_csv,
            tauri_cmds::password_cmds::read_password_import_file,
            tauri_cmds::password_cmds::write_password_export_file,
        ])
        // img:// 图片数据源:缩略图与原图按 id 反查 DB,配合 WebView immutable 缓存。
        // 异步注册:协议回调在主线程触发,解码/读盘必须丢到阻塞线程池,否则卡死整个界面
        .register_asynchronous_uri_scheme_protocol("img", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let response = tauri_cmds::images_cmds::handle_img_protocol(&app, &request);
                responder.respond(response);
            });
        })
        .setup(|app| {
            use tauri::{Listener, Manager};

            let handle = app.handle();
            let dir = paths::data_dir(handle)?;
            let store = deskpet_store::Store::open(&dir)?;
            handle.manage(state::AppState::new(store));

            // 全屏自动隐藏：从设置初始化开关并启动检测线程
            let settings = deskpet_store::settings::load(&dir);
            if settings.hide_on_fullscreen == Some(true) {
                tauri_cmds::fullscreen_cmds::HIDE_ON_FULLSCREEN
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            tauri_cmds::fullscreen_cmds::start_watcher(handle.clone());

            // 预热计量网络监听：让更新下载前的流量守卫查询时缓存已就绪
            deskpet_os::network::start_path_monitor();

            // CI 窗口截图（借鉴 Arke window-shots）：设置 DESKPET_CI_SHOTS=<dir> 后，
            // 前端演示态打开面板与各独立窗口，12s 后这里截全部自有窗口并退出
            #[cfg(target_os = "macos")]
            if let Ok(dir) = std::env::var("DESKPET_CI_SHOTS")
                && !dir.trim().is_empty()
            {
                let shot_handle = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(12));
                    let dir = std::path::PathBuf::from(dir.trim());
                    if let Err(err) = std::fs::create_dir_all(&dir) {
                        eprintln!("[ci-shots] create dir failed: {err}");
                        shot_handle.exit(1);
                        return;
                    }
                    let shots = deskpet_os::window::capture_own_windows(&dir);
                    eprintln!(
                        "[ci-shots] captured {} windows -> {}",
                        shots.len(),
                        dir.display()
                    );
                    shot_handle.exit(0);
                });
            }

            // 窗口最外层圆角：卡片 CSS 阴影延伸进透明边距后被方形窗口边界硬裁，
            // 底部露出直角半透明带（阴影向下偏移，底边最明显）。把窗口内容层裁成
            // 圆角，半径与卡片圆角 + 边距同心（主窗 16+8=24，通知窗卡片贴边 20）。
            #[cfg(target_os = "macos")]
            for (label, radius) in [("main", 24.0), ("notify", 20.0)] {
                if let Some(win) = handle.get_webview_window(label)
                    && let Ok(ptr) = win.ns_window()
                {
                    unsafe { deskpet_os::window::round_window(ptr, radius) };
                }
            }

            let mut settings = deskpet_store::settings::load(&dir);
            // 旧版聊天历史存于 settings.json，启动时迁入 SQLite 并从设置中清除
            {
                let state = handle.state::<state::AppState>();
                let st = state.store.lock().unwrap();
                if st.migrate_chat_messages(&settings.ai_messages).unwrap_or(0) > 0 {
                    settings.ai_messages.clear();
                    let _ = deskpet_store::settings::save(&dir, &settings);
                }
            }
            let locale = settings
                .locale
                .clone()
                .unwrap_or_else(|| "zh-CN".to_string());
            let app_name = settings
                .app_name
                .clone()
                .unwrap_or_else(|| "Desk Pet".to_string());

            // 启动时应用「在 Dock 中显示」设置（仅 macOS；仅在用户明确隐藏时才改激活策略）
            // 切换激活策略会隐藏/降级主窗口，需要重新拉起精灵窗口
            #[cfg(target_os = "macos")]
            if settings.show_dock == Some(false) {
                let _ = handle.set_dock_visibility(false);
                if let Some(main) = handle.get_webview_window("main") {
                    let _ = main.show();
                    let _ = main.set_always_on_top(true);
                    let _ = main.set_visible_on_all_workspaces(true);
                }
            }
            // notify 提醒窗口启动时强制隐藏（macOS 透明窗口有创建时短暂可见的怪癖，
            // 防止一块全透明区域遮挡点击）
            if let Some(notify_win) = handle.get_webview_window("notify") {
                let _ = notify_win.hide();
            }
            tray::create_tray(handle, &locale, &app_name)?;
            tauri_cmds::clipboard_cmds::start_poll(handle.clone());
            tauri_cmds::screentime_cmds::start_sampler(handle.clone());
            // 废纸篓轮询：检测新移入的 .app 并弹出卸载残留提示
            tauri_cmds::uninstall_cmds::start_trash_watcher(handle.clone());
            // MCP：静默连接启用的外部服务器（失败只记日志）
            mcp::connect_enabled_at_startup(handle);
            // 语义搜索：预热标题向量缓存与本地模型句柄（只读库，不联网嵌入）
            tauri_cmds::embed_cmds::startup_prewarm(handle.clone());
            // 历史性能采样：每 30s 入库一条，供监控工具「历史」页回溯查询
            history::start_sampler(handle.clone());

            // 界面语言切换时重建托盘菜单
            let h = handle.clone();
            app.listen("i18n://locale-changed", move |event| {
                if let Ok(locale) = serde_json::from_str::<String>(event.payload()) {
                    let dir = paths::data_dir(&h).unwrap_or_default();
                    let name = deskpet_store::settings::load(&dir)
                        .app_name
                        .unwrap_or_else(|| "Desk Pet".to_string());
                    let _ = tray::rebuild_tray(&h, &locale, &name);
                }
            });

            // 应用名称变更时更新托盘提示
            let h = handle.clone();
            app.listen("app://name-changed", move |event| {
                if let Ok(name) = serde_json::from_str::<String>(event.payload()) {
                    let locale = {
                        let dir = paths::data_dir(&h).unwrap_or_default();
                        deskpet_store::settings::load(&dir)
                            .locale
                            .unwrap_or_else(|| "zh-CN".to_string())
                    };
                    let _ = tray::rebuild_tray(&h, &locale, &name);
                }
            });

            handle.plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                            // 命中面板/快捷搜索快捷键已分发；未命中（理论不会发生）静默忽略
                            if !tauri_cmds::shortcut_cmds::handle_shortcut(app, shortcut) {
                                tray::toggle_main(app);
                            }
                        }
                    })
                    .build(),
            )?;

            // 注册全局快捷键（设置中可自定义；面板默认 Cmd/Ctrl+Shift+P）。
            // 启动时注册失败不阻断应用（如默认键被其他应用占用），设置页可改键重试。
            if let Err(err) = tauri_cmds::shortcut_cmds::apply_shortcuts(
                handle,
                settings.shortcut_panel.as_deref(),
                settings.shortcut_search.as_deref(),
            ) {
                eprintln!("[desk-pet] 全局快捷键注册失败: {err}");
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
