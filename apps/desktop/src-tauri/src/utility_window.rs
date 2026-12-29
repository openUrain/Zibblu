use crate::commands::{AppLanguage, Desktop, Result};
use anyhow::anyhow;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tauri::utils::config::WindowConfig;
use tauri::{Emitter, Manager, State, WebviewWindow};
use tokio::sync::Mutex;

pub(crate) fn sign_in_config(workspace: &WindowConfig) -> WindowConfig {
    WindowConfig {
        width: 400.0,
        height: if cfg!(windows) { 552.0 } else { 508.0 },
        min_width: Some(364.0),
        min_height: Some(440.0),
        resizable: false,
        maximized: false,
        maximizable: false,
        ..workspace.clone()
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn set_workspace_visible(app: &tauri::AppHandle, workspace: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let config = &app.config().app.windows[0];
    let target = if workspace {
        config.clone()
    } else {
        sign_in_config(config)
    };
    let update = || -> tauri::Result<()> {
        if window.is_maximized()? {
            window.unmaximize()?;
        }
        window.set_resizable(true)?;
        window.set_min_size(Some(tauri::LogicalSize::new(
            target.min_width.unwrap_or_default(),
            target.min_height.unwrap_or_default(),
        )))?;
        window.set_size(tauri::LogicalSize::new(target.width, target.height))?;
        window.set_maximizable(target.maximizable)?;
        window.set_resizable(target.resizable)?;
        window.center()
    };
    if let Err(error) = update() {
        eprintln!("Could not change the main window layout: {error}");
    }
}

pub(crate) const SETTINGS: &str = "settings";
pub(crate) const SERVER: &str = "add-server";

#[derive(Default)]
pub(crate) struct UtilityWindows {
    // Serialize creation and identify the session that owns the settings window
    // without keeping that session or its local profile lock alive.
    creating: Mutex<Weak<zibblu_core::Client>>,
    assistants: AtomicBool,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Tool {
    Settings,
    AddServer,
}

pub(crate) fn allows(label: &str, command: &str) -> bool {
    match label {
        SERVER => matches!(command, "app_language" | "submit_server"),
        SETTINGS => matches!(
            command,
            "app_language"
                | "settings_data"
                | "preferences"
                | "set_app_language"
                | "set_close_action"
                | "set_private_quiet"
                | "set_read_receipts"
                | "devices"
                | "retire_device"
                | "open_account_center"
                | "recovery_email"
                | "send_binding_code"
                | "verify_recovery_email"
                | "unbind_recovery_email"
                | "storage_stats"
                | "clear_cache"
                | "clear_ai_prompt_items"
                | "ai_terms"
                | "ai_data_access"
                | "ai_change_data_access"
                | "ai_assistants"
                | "ai_platform_quota"
                | "ai_save_assistant"
                | "ai_remove_assistant"
                | "preview_image_bytes"
                | "copy_text"
                | "paste_text"
        ),
        _ => true,
    }
}

fn position(parent: &WebviewWindow, child: &WebviewWindow, settings: bool) -> tauri::Result<()> {
    let origin = parent.outer_position()?;
    let size = parent.outer_size()?;
    let child_size = child.outer_size()?;
    let scale = parent.scale_factor()?;
    let inset = if settings {
        (64.0 * scale) as i32
    } else {
        (size.width as i32 - child_size.width as i32) / 2
    };
    let x = origin.x + inset;
    let y = origin.y + (size.height as i32 - child_size.height as i32) / 2;
    let Some(display) = parent.current_monitor()? else {
        return child.center();
    };
    let work = display.work_area();
    let fit = |p: i32, start: i32, available: u32, item: u32| {
        p.clamp(start, start + available.saturating_sub(item) as i32)
    };
    child.set_position(tauri::PhysicalPosition::new(
        fit(x, work.position.x, work.size.width, child_size.width),
        fit(y, work.position.y, work.size.height, child_size.height),
    ))
}

fn utility_title(settings: bool, language: Option<AppLanguage>) -> &'static str {
    match (settings, language) {
        (true, Some(AppLanguage::SimplifiedChinese)) => "设置 · Zibblu",
        (false, Some(AppLanguage::SimplifiedChinese)) => "添加服务器 · Zibblu",
        (true, _) => "Settings · Zibblu",
        (false, _) => "Add server · Zibblu",
    }
}

pub(crate) fn localize(app: &tauri::AppHandle, language: AppLanguage) {
    for label in [SETTINGS, SERVER] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.set_title(utility_title(label == SETTINGS, Some(language)));
        }
    }
}

fn build_utility(
    window: &WebviewWindow,
    state: &Desktop,
    settings: bool,
) -> tauri::Result<WebviewWindow> {
    let label = if settings { SETTINGS } else { SERVER };
    let app = window.app_handle();
    let builder =
        tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("index.html".into()))
            .title(utility_title(settings, state.app_language()))
            .on_navigation(crate::local_navigation)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .data_directory(state.webview_directory())
            .visible(false)
            .resizable(false)
            .maximizable(false);
    #[cfg(windows)]
    let builder = builder
        .window_classname(format!("Zibblu.{label}"))
        .general_autofill_enabled(false)
        .decorations(false);
    let (mut width, mut height) = if settings {
        (720.0, 540.0)
    } else {
        (400.0, 300.0)
    };
    if let Ok(Some(monitor)) = window.current_monitor() {
        let area = monitor
            .work_area()
            .size
            .to_logical::<f64>(monitor.scale_factor());
        width = area.width.min(width);
        height = area.height.min(height);
    }
    builder.inner_size(width, height).build()
}

const OPEN_FAILED: &str = "Could not open the window. Please try again.";
const STATE_CHANGED: &str = "The sign-in state changed.";
const OPEN_DELAYS_MS: [u64; 3] = [0, 45, 120];

// tauri 2.12 wraps a private runtime error type. Match only the two fixed
// dispatch errors. Never print the underlying error, paths or form contents.
fn dispatch_failure(message: &str) -> bool {
    matches!(
        message,
        "failed to send message to the webview" | "failed to receive message from webview"
    )
}

fn diagnose(stage: &'static str, error: &tauri::Error) -> bool {
    let transient = match error {
        tauri::Error::Runtime(cause) => dispatch_failure(&cause.to_string()),
        tauri::Error::WindowLabelAlreadyExists(_) | tauri::Error::WebviewLabelAlreadyExists(_) => {
            true
        }
        _ => false,
    };
    let kind = if transient {
        "dispatch or label in use"
    } else {
        "native error"
    };
    eprintln!("Utility window {stage} failed ({kind}).");
    transient
}

async fn current_session(state: &Desktop, owner: Option<&Weak<zibblu_core::Client>>) -> bool {
    match owner {
        Some(owner) => match owner.upgrade() {
            Some(client) => state.is_current(&client).await,
            None => false,
        },
        None => !state.signed_in().await,
    }
}

async fn discard(child: &WebviewWindow) {
    if let Err(error) = child.destroy() {
        diagnose("destroy", &error);
        if let Err(error) = child.hide() {
            diagnose("hide invalid window", &error);
        }
        tokio::time::sleep(Duration::from_millis(OPEN_DELAYS_MS[1])).await;
        if let Err(error) = child.destroy() {
            diagnose("destroy retry", &error);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Display {
    Ready,
    Retry,
    Hidden,
    Unconfirmed,
}

fn display_state(visible: Option<bool>, minimized: Option<bool>, retry: bool) -> Display {
    match (visible, minimized) {
        (Some(true), Some(false)) => Display::Ready,
        _ if retry => Display::Retry,
        (Some(false), _) => Display::Hidden,
        _ => Display::Unconfirmed,
    }
}

fn show_utility(child: &WebviewWindow, existing: bool, mut retry: bool) -> Display {
    if existing && let Err(error) = child.unminimize() {
        retry &= diagnose("restore", &error);
    }
    if let Err(error) = child.show() {
        retry &= diagnose("show", &error);
    }
    // On Windows show() only queues a message. Read back the actual state
    // before deciding that the window opened or that it needs to be removed.
    let visible = child
        .is_visible()
        .map_err(|e| retry &= diagnose("visibility check", &e))
        .ok();
    let minimized = if visible == Some(true) && existing {
        child
            .is_minimized()
            .map_err(|e| retry &= diagnose("minimized check", &e))
            .ok()
    } else {
        Some(false)
    };
    display_state(visible, minimized, retry)
}

#[tauri::command]
pub(crate) async fn open_utility(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    tools: State<'_, UtilityWindows>,
    tool: Tool,
    assistants: bool,
) -> Result<()> {
    if window.label() != "main" {
        return Err(anyhow!("Open this window from the main window.").into());
    }
    let settings = matches!(tool, Tool::Settings);
    let label = if settings { SETTINGS } else { SERVER };
    let app = window.app_handle();
    let requested = if settings {
        Some(Arc::downgrade(&state.client().await?))
    } else {
        if state.signed_in().await {
            return Err(anyhow!("Sign out before changing servers.").into());
        }
        None
    };
    let mut owner = tools.creating.lock().await;
    // Re-query the registry after every delay. A queued destroy or a prior
    // create may have completed while this command was waiting.
    for (attempt, delay) in OPEN_DELAYS_MS.into_iter().enumerate() {
        if delay != 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        if !current_session(&state, requested.as_ref()).await {
            return Err(anyhow!(STATE_CHANGED).into());
        }
        let retry = attempt + 1 < OPEN_DELAYS_MS.len();
        let current = app.get_webview_window(label);
        let existing = current.is_some();
        let child = if let Some(child) = current {
            if requested
                .as_ref()
                .is_some_and(|client| !Weak::ptr_eq(client, &owner))
            {
                discard(&child).await;
                if retry {
                    continue;
                }
                return Err(anyhow!(STATE_CHANGED).into());
            }
            child
        } else {
            if settings {
                tools.assistants.store(assistants, Ordering::Release);
            }
            let child = match build_utility(&window, &state, settings) {
                Ok(child) => child,
                Err(error) => {
                    if diagnose("create", &error) && retry {
                        continue;
                    }
                    return Err(anyhow!(OPEN_FAILED).into());
                }
            };
            if let Some(client) = &requested {
                *owner = client.clone();
            }
            if let Err(error) = position(&window, &child, settings) {
                diagnose("position", &error);
                if let Err(error) = child.center() {
                    diagnose("center", &error);
                }
            }
            child
        };
        if !current_session(&state, requested.as_ref()).await {
            discard(&child).await;
            return Err(anyhow!(STATE_CHANGED).into());
        }
        match show_utility(&child, existing, retry) {
            Display::Ready => {}
            Display::Retry => continue,
            Display::Hidden => {
                eprintln!("Utility window is still hidden after show.");
                discard(&child).await;
                return Err(anyhow!(OPEN_FAILED).into());
            }
            Display::Unconfirmed => {
                eprintln!("Utility window display could not be confirmed.");
                return Err(anyhow!(OPEN_FAILED).into());
            }
        }
        // A focus failure must never tear down a visible form or lose input.
        if let Err(error) = child.set_focus()
            && diagnose("focus", &error)
        {
            tokio::time::sleep(Duration::from_millis(OPEN_DELAYS_MS[1])).await;
            if current_session(&state, requested.as_ref()).await
                && let Err(error) = child.set_focus()
            {
                diagnose("focus retry", &error);
            }
        }
        if !current_session(&state, requested.as_ref()).await {
            discard(&child).await;
            return Err(anyhow!(STATE_CHANGED).into());
        }
        if settings {
            if existing
                && assistants
                && let Err(error) = child.emit_to(SETTINGS, "zibblu-focus-assistants", ())
            {
                diagnose("select assistants", &error);
            }
            if let Err(error) = app.emit_to("main", "zibblu-settings-window", true) {
                diagnose("notify main", &error);
            }
        }
        return Ok(());
    }
    Err(anyhow!(OPEN_FAILED).into())
}

#[derive(Serialize)]
struct SettingsCover {
    version: uuid::Uuid,
    expires_at: i64,
}

// The settings window may display only the signed-in user's cached cover.
// It has no profile lookup command and receives no biography or contact notes.
fn settings_cover(owner: uuid::Uuid, cached: zibblu_core::CachedProfile) -> Option<SettingsCover> {
    if cached.profile.user.id != owner || !matches!(cached.profile.relation, zibblu_core::ProfileRelation::Own) {
        return None;
    }
    Some(SettingsCover {
        version: cached.profile.cover?,
        expires_at: cached.expires_at,
    })
}

#[derive(Serialize)]
pub(crate) struct SettingsData {
    user: zibblu_core::User,
    server: String,
    assistants: bool,
    directory: zibblu_core::Directory,
    own_cover: Option<SettingsCover>,
}

#[tauri::command]
pub(crate) async fn settings_data(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    tools: State<'_, UtilityWindows>,
) -> Result<SettingsData> {
    if window.label() != SETTINGS {
        return Err(anyhow!("Open the Settings window first.").into());
    }
    let client = state.client().await?;
    if !Weak::ptr_eq(&*tools.creating.lock().await, &Arc::downgrade(&client)) {
        return Err(anyhow!(STATE_CHANGED).into());
    }
    let mut directory = client.membership_directory().await?;
    let own_cover = client.cached_profile(client.user.id).await
        .and_then(|snapshot| settings_cover(client.user.id, snapshot));
    // The storage list needs names and avatars but never a message preview.
    directory.contacts.clear();
    directory.pending_contacts.clear();
    for conversation in &mut directory.conversations {
        conversation.preview = None;
        conversation.preview_attachment_kind = None;
    }
    if !state.is_current(&client).await {
        return Err(anyhow!("The session has ended").into());
    }
    Ok(SettingsData {
        user: client.current_user(),
        server: client.server().into(),
        directory,
        own_cover,
        assistants: tools.assistants.swap(false, Ordering::AcqRel),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_cover_only_exposes_own_version_and_expiry() {
        use zibblu_core::{CachedProfile, Profile, ProfileRelation, User};
        let owner = uuid::Uuid::from_u128(1);
        let version = uuid::Uuid::from_u128(2);
        let sample = |id, relation, cover| CachedProfile {
            profile: Profile {
                user: User { id, handle: "sample".into() },
                relation,
                display_name: None,
                next_handle_change_at: None,
                avatar: None,
                cover,
                bio: Some("not in settings".into()),
                notes: None,
            },
            expires_at: 9000,
        };
        let cover = settings_cover(owner, sample(owner, ProfileRelation::Own, Some(version)));
        assert_eq!(
            serde_json::to_value(cover).unwrap(),
            serde_json::json!({"version": version, "expires_at": 9000})
        );
        assert!(settings_cover(owner, sample(owner, ProfileRelation::Own, None)).is_none());
        assert!(settings_cover(owner, sample(owner, ProfileRelation::Contact, Some(version))).is_none());
        assert!(settings_cover(owner, sample(uuid::Uuid::nil(), ProfileRelation::Own, Some(version))).is_none());
        assert!(!allows(SETTINGS, "profile"));
        assert!(!allows(SETTINGS, "cached_profile"));
    }

    #[test]
    fn utility_titles_follow_the_active_language() {
        assert_eq!(
            utility_title(true, Some(AppLanguage::English)),
            "Settings · Zibblu"
        );
        assert_eq!(
            utility_title(true, Some(AppLanguage::SimplifiedChinese)),
            "设置 · Zibblu"
        );
        assert_eq!(
            utility_title(false, Some(AppLanguage::SimplifiedChinese)),
            "添加服务器 · Zibblu"
        );
        assert_eq!(utility_title(false, None), "Add server · Zibblu");
    }

    #[test]
    fn only_temporary_dispatch_and_in_use_labels_allow_another_open() {
        assert!(dispatch_failure("failed to send message to the webview"));
        assert!(dispatch_failure("failed to receive message from webview"));
        assert!(!dispatch_failure("failed to create window"));
        assert!(!dispatch_failure(
            "failed to create webview: permanent error"
        ));
        assert!(diagnose(
            "create",
            &tauri::Error::WindowLabelAlreadyExists(SERVER.into())
        ));
        assert!(diagnose(
            "create",
            &tauri::Error::WebviewLabelAlreadyExists(SETTINGS.into())
        ));
        assert_eq!(OPEN_DELAYS_MS[0], 0);
        assert!(OPEN_DELAYS_MS.len() <= 3 && OPEN_DELAYS_MS.iter().sum::<u64>() < 300);
    }

    #[test]
    fn visible_forms_survive_focus_errors_and_missing_window_state() {
        assert_eq!(display_state(Some(true), Some(false), true), Display::Ready);
        assert_eq!(display_state(Some(false), None, true), Display::Retry);
        assert_eq!(display_state(Some(true), Some(true), true), Display::Retry);
        assert_eq!(display_state(None, None, true), Display::Retry);
        assert_eq!(display_state(Some(false), None, false), Display::Hidden);
        assert_eq!(
            display_state(Some(true), Some(true), false),
            Display::Unconfirmed
        );
        assert_eq!(display_state(Some(true), None, false), Display::Unconfirmed);
        assert_eq!(display_state(None, None, false), Display::Unconfirmed);
    }

    #[test]
    fn login_size_does_not_lock_the_chat_workspace() {
        let workspace = WindowConfig::default();
        let login = sign_in_config(&workspace);
        assert_eq!(login.width, 400.0);
        assert_eq!(login.height, if cfg!(windows) { 552.0 } else { 508.0 });
        assert!(!login.resizable && !login.maximizable && !login.maximized);
        assert!(workspace.resizable && workspace.maximizable);
    }

    #[test]
    fn tool_windows_only_receive_the_commands_for_their_tasks() {
        for label in [SETTINGS, SERVER] {
            for command in [
                "login",
                "logout",
                "restore_session",
                "devices_export",
                "messages",
                "open_utility",
                "send_message",
                "ai_send",
                "ai_prepare",
                "open_saved_attachment",
                "reveal_saved_attachment",
                "private_view",
            ] {
                assert!(!allows(label, command));
            }
        }
        assert!(allows(SERVER, "submit_server"));
        assert!(!allows(SERVER, "preferences"));
        assert!(!allows(SERVER, "settings_data"));
        assert!(allows(SETTINGS, "open_account_center"));
        assert!(!allows(SERVER, "open_account_center"));
        assert!(!allows(SETTINGS, "open_message_link"));
        assert!(allows(SETTINGS, "ai_data_access"));
        assert!(allows(SETTINGS, "ai_change_data_access"));
        assert!(!allows(SETTINGS, "ai_record_use"));
        assert!(!allows(SERVER, "ai_change_data_access"));
        assert!(!allows(SETTINGS, "submit_server"));
        assert!(allows(SETTINGS, "storage_stats"));
        assert!(allows(SETTINGS, "clear_ai_prompt_items"));
        assert!(!allows(SETTINGS, "open_ai_prompt_file"));
        assert!(!allows(SETTINGS, "ai_prompt_thumbnail"));
        assert!(allows(SETTINGS, "ai_platform_quota"));
        assert!(!allows(SERVER, "ai_platform_quota"));
        assert!(!allows(SETTINGS, "ai_start_agent"));
        assert!(!allows(SETTINGS, "ai_start_builtin"));
    }
}
