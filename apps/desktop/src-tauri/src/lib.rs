#[cfg(mobile)]
mod account_link;
mod ai;
mod ai_terms;
#[cfg(target_os = "android")]
mod android;
mod attachment_drafts;
mod attachment_open;
mod chat_window;
mod clipboard;
mod commands;
#[cfg(windows)]
mod dpapi;
mod images;
mod image_viewer;
#[cfg(target_os = "ios")]
mod ios;
mod media;
mod private_runtime;
mod qr_sign_in;
mod remote_image;
mod saved_session;
mod server_book;
#[cfg(desktop)]
mod utility_window;
mod video_edit;
#[cfg(windows)]
mod windows_shell;

use commands::Desktop;
#[cfg(desktop)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, WebviewWindowBuilder, WindowEvent};

fn quit(app: &AppHandle) {
    static EXITING: AtomicBool = AtomicBool::new(false);
    if !EXITING.swap(true, Ordering::Relaxed) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            app.state::<Desktop>().clear_open_files();
            app.state::<Desktop>().close_private(&app).await;
            app.exit(0);
        });
    }
}

fn local_navigation(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "tauri") && url.host_str() == Some("localhost")
        || matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost")
        || cfg!(debug_assertions) && url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1") && url.port() == Some(1420)
}

fn restrict_viewer(
    handler: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    move |invoke| {
        #[cfg(desktop)]
        if !utility_window::allows(invoke.message.webview().label(), invoke.message.command()) {
            invoke
                .resolver
                .reject("This command is unavailable in this window");
            return true;
        }
        if invoke.message.webview().label() == image_viewer::LABEL
            && !matches!(
                invoke.message.command(),
                "app_language"
                    | "image_viewer_selection"
                    | "image_viewer_step"
                    | "viewer_answer_switch"
                    | "copy_viewer_image"
                    | "save_attachment"
                    | "viewer_download_original_video"
                    | "viewer_cancel_original_video"
                    | "viewer_video_probe"
                    | "viewer_video_thumbnails"
                    | "viewer_video_peaks"
                    | "viewer_set_editing"
                    | "viewer_save_video_export"
                    | "viewer_start_video_export"
                    | "viewer_video_export_status"
                    | "viewer_cancel_video_export"
                    | "viewer_forward_targets"
                    | "viewer_resolve_direct_target"
                    | "viewer_send_unedited"
                    | "viewer_send_annotated_image"
                    | "viewer_save_edited_image"
                    | "viewer_send_trimmed_video"
            )
        {
            invoke.resolver.reject("This command is unavailable in the image viewer");
            return true;
        }
        handler(invoke)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().manage(server_book::ServerBook::default());
    #[cfg(mobile)]
    let builder = builder.manage(account_link::AccountLinks::default());
    #[cfg(desktop)]
    let builder = builder.manage(utility_window::UtilityWindows::default());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_fs::init()).plugin(android::init());
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(remote_image::RemotePreview::default())
        .register_asynchronous_uri_scheme_protocol("zibblu-media", media::preview)
        .setup(|app| {
            #[cfg(target_os = "ios")]
            let data = ios::data_directory()?;
            #[cfg(target_os = "android")]
            let data = {
                let scratch = app.path().app_cache_dir()?.join("attachment-picks");
                if scratch.exists() { std::fs::remove_dir_all(&scratch)?; }
                std::fs::create_dir_all(scratch)?;
                app.path().app_local_data_dir()?.join("files")
            };
            #[cfg(desktop)]
            let data = match std::env::var_os("ZIBBLU_DATA_DIR") {
                Some(path) => std::path::absolute(PathBuf::from(path))?,
                None => app.path().app_local_data_dir()?,
            };
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&data)?;
                let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(data.join("client.lock"))?;
                lock.try_lock().map_err(|_| anyhow::anyhow!("Zibblu is already using this profile"))?;
                app.manage(lock);
            }
            #[cfg(not(target_os = "linux"))]
            std::fs::create_dir_all(&data)?;
            #[cfg(windows)]
            let window_class = match windows_shell::claim_profile(&data)? {
                Some((lock, window_class)) => {
                    app.manage(lock);
                    window_class
                }
                None => {
                    app.handle().exit(0);
                    return Ok(());
                }
            };
            app.manage(Desktop::new(data.clone()));
            #[cfg(windows)]
            if let Ok(resource_dir) = app.path().resource_dir() {
                app.state::<Desktop>()
                    .video_exports
                    .set_bundled_ffmpeg_dir(resource_dir.join("ffmpeg"));
            }
            #[cfg(target_os = "ios")]
            ios::install();
            let config = &app.config().app.windows[0];
            #[cfg(windows)]
            let config = &windows_shell::initial_main_window(app.handle(), config);
            #[cfg(target_os = "linux")]
            let config = &utility_window::sign_in_config(config);
            let builder = WebviewWindowBuilder::from_config(app, config)?.on_navigation(local_navigation);
            #[cfg(desktop)]
            let builder = builder
                .general_autofill_enabled(false)
                .data_directory(data.join("webview"));
            #[cfg(windows)]
            {
                let window = builder
                    .window_classname(window_class)
                    .transparent(true)
                    .effects(tauri::utils::config::WindowEffectsConfig {
                        effects: vec![tauri::utils::WindowEffect::Acrylic],
                        ..Default::default()
                    })
                    .visible(false)
                    .decorations(false)
                    .build()?;
                windows_shell::place_main_window(&window, config, true)?;
                windows_shell::create_tray(app.handle())?;
                window.show()?;
            }
            #[cfg(target_os = "ios")]
            ios::install_layout(&builder.build()?)?;
            #[cfg(not(any(windows, target_os = "ios")))]
            builder.build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            let label = window.label().to_owned();
            #[cfg(desktop)]
            if label == image_viewer::LABEL && matches!(event, WindowEvent::Destroyed) {
                image_viewer::release_closed_viewer(window.app_handle());
                return;
            }
            #[cfg(desktop)]
            if label == utility_window::SETTINGS && matches!(event, WindowEvent::Destroyed) {
                let _ = window.emit_to("main", "zibblu-settings-window", false);
                return;
            }
            let is_main = label == "main";
            let is_chat = chat_window::is_chat_window(&label);
            if !is_main && !is_chat {
                return;
            }
            #[cfg(windows)]
            if is_main && matches!(event, WindowEvent::Focused(true) | WindowEvent::Resized(_)) {
                windows_shell::apply_pending_layout(window.app_handle());
            }
            if is_main && let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                #[cfg(windows)]
                windows_shell::request_close(window);
                #[cfg(not(windows))]
                quit(window.app_handle());
                return;
            }
            let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event else {
                return;
            };
            let state = window.state::<Desktop>();
            if paths.is_empty() || paths.len() > attachment_drafts::MAX_DRAFT_ATTACHMENTS {
                let _ = window.emit_to(
                    &label,
                    "attachment-drop-error",
                    format!(
                        "Drop up to {} files or folders at a time.",
                        attachment_drafts::MAX_DRAFT_ATTACHMENTS
                    ),
                );
                return;
            }
            let offer = state.offer_attachments(paths.clone());
            let _ = window.emit_to(&label, "attachment-drop", offer);
        })
        .invoke_handler(restrict_viewer(tauri::generate_handler![
            clipboard::copy_text,
            clipboard::paste_text,
            commands::ios_layout,
            commands::ios_scan_qr,
            commands::preferences,
            #[cfg(desktop)]
            utility_window::open_utility,
            #[cfg(desktop)]
            utility_window::settings_data,
            server_book::list_servers,
            server_book::submit_server,
            server_book::remove_server,
            commands::set_close_action,
            commands::app_language,
            commands::set_app_language,
            commands::login,
            commands::account_sign_in_available,
            commands::open_account_center,
            commands::login_with_openurain,
            #[cfg(mobile)]
            commands::cancel_openurain_sign_in,
            commands::recovery_email,
            commands::send_binding_code,
            commands::verify_recovery_email,
            commands::unbind_recovery_email,
            commands::send_reset_code,
            commands::verify_reset_code,
            commands::reset_password,
            commands::restore_session,
            #[cfg(desktop)]
            commands::forget_account,
            #[cfg(desktop)]
            commands::switch_account,
            #[cfg(desktop)]
            qr_sign_in::qr_sign_in_start,
            #[cfg(desktop)]
            qr_sign_in::qr_sign_in_status,
            #[cfg(desktop)]
            qr_sign_in::qr_sign_in_finish,
            #[cfg(desktop)]
            qr_sign_in::qr_sign_in_cancel,
            qr_sign_in::qr_sign_in_approve,
            commands::logout,
            commands::sync,
            commands::directory,
            commands::membership_conversations,
            commands::local_update,
            commands::devices,
            commands::retire_device,
            commands::messages,
            commands::files,
            commands::find_user,
            commands::add_contact,
            commands::respond_contact,
            commands::remove_contact,
            commands::profile,
            commands::cached_profile,
            commands::set_public_handle,
            commands::set_display_name,
            commands::set_bio,
            commands::set_contact_notes,
            media::pick_image,
            media::set_profile_image,
            media::preview_image_bytes,
            media::preview_video_cover_bytes,
            remote_image::open_message_link,
            remote_image::preview_message_image,
            remote_image::cancel_message_image,
            media::upload_image_size,
            media::upload_video_cover,
            commands::set_read_receipts,
            commands::read_update,
            commands::hide_message,
            commands::hide_pending_upload,
            commands::clear_history,
            commands::delete_conversation,
            commands::set_conversation_pinned,
            commands::set_conversation_manual_unread,
            commands::set_conversation_muted,
            commands::hide_conversation,
            commands::unhide_conversation,
            commands::hidden_group_conversations,
            commands::mark_conversation_read_local,
            commands::open_chat_window,
            chat_window::chat_window_session,
            commands::take_send_failure_notices,
            commands::quoted_message,
            commands::create_conversation,
            commands::group_invite,
            commands::group_preview,
            commands::group_join,
            commands::leave_group,
            commands::send_message,
            commands::retry_message,
            commands::recall_message,
            commands::publish_ai_reply,
            media::paste_image,
            media::check_pasted_image,
            media::read_clipboard_image,
            ai::ai_assistants,
            ai::ai_save_assistant,
            ai::ai_platform_quota,
            ai::ai_remove_assistant,
            ai::ai_open_view,
            ai::ai_close_view,
            ai::ai_begin,
            ai::ai_cancel,
            ai::ai_pick_file,
            ai::ai_paste_file,
            ai::ai_remove_file,
            ai::ai_prepare,
            ai::ai_send,
            ai_terms::ai_terms,
            #[cfg(not(windows))]
            ai_terms::ai_record_use,
            ai::ai_data_access,
            ai::ai_change_data_access,
            ai::agent::ai_start_agent,
            #[cfg(full_client)]
            ai::agent::ai_start_builtin,
            #[cfg(full_client)]
            ai::threads::ai_threads,
            #[cfg(full_client)]
            ai::threads::ai_edit_thread,
            #[cfg(full_client)]
            ai::lookup::ai_confirm_lookup,
            #[cfg(full_client)]
            ai::agent::ai_builtin_model,
            #[cfg(full_client)]
            ai::agent::ai_open_builtin_settings,
            ai::agent::ai_source,
            ai::agent::ai_locate_source,
            ai::agent::ai_shared_source,
            ai::ai_prompts,
            ai::ai_prompt_thumbnail,
            ai::clear_ai_prompt_items,
            commands::open_ai_prompt_file,
            ai::ai_jobs,
            ai::ai_replies,
            ai::ai_cancel_job,
            ai::ai_dismiss_job,
            ai::ai_dismiss_reply,
            #[cfg(full_client)]
            ai::ai_delete_local,
            commands::private_start,
            commands::private_nearby,
            commands::private_invite_nearby,
            commands::private_list,
            commands::private_view,
            commands::private_preview,
            commands::private_mark_read,
            commands::private_respond,
            commands::private_send,
            commands::private_end,
            commands::private_qr,
            commands::private_scan,
            commands::set_private_quiet,
            commands::offer_clipboard_files,
            commands::cancel_attachment_offer,
            commands::share,
            attachment_drafts::add_clipboard_files,
            attachment_drafts::add_dropped_files,
            attachment_drafts::pick_draft_attachments,
            attachment_drafts::add_pasted_draft,
            attachment_drafts::remove_draft_attachment,
            attachment_drafts::enqueue_draft_attachment,
            commands::save_attachment,
            #[cfg(target_os = "android")]
            commands::export_saved_attachment,
            commands::open_saved_attachment,
            #[cfg(desktop)]
            commands::reveal_saved_attachment,
            image_viewer::open_image_viewer,
            image_viewer::open_draft_image_viewer,
            image_viewer::image_viewer_selection,
            image_viewer::image_viewer_step,
            #[cfg(desktop)]
            image_viewer::viewer_answer_switch,
            image_viewer::copy_viewer_image,
            image_viewer::viewer_download_original_video,
            image_viewer::viewer_cancel_original_video,
            image_viewer::viewer_video_probe,
            image_viewer::viewer_video_thumbnails,
            image_viewer::viewer_video_peaks,
            #[cfg(desktop)]
            image_viewer::viewer_set_editing,
            #[cfg(desktop)]
            image_viewer::viewer_save_video_export,
            image_viewer::viewer_start_video_export,
            image_viewer::viewer_video_export_status,
            image_viewer::viewer_cancel_video_export,
            image_viewer::viewer_forward_targets,
            image_viewer::viewer_resolve_direct_target,
            image_viewer::viewer_send_unedited,
            image_viewer::viewer_send_annotated_image,
            #[cfg(desktop)]
            image_viewer::viewer_save_edited_image,
            image_viewer::viewer_send_trimmed_video,
            commands::transfers,
            commands::pause_transfer,
            commands::resume_transfer,
            commands::discard_transfer,
            commands::clear_cache,
            commands::storage_stats,
        ]))
        .build(tauri::generate_context!())
        .expect("Could not start Zibblu")
        .run(|_app, _event| {
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::Opened { urls, .. } = _event {
                let links = _app.state::<account_link::AccountLinks>();
                for url in urls {
                    links.deliver(url.as_str());
                }
            }
        });
}
