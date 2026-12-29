use crate::saved_session::{self, SavedAccount, SavedSession};
use anyhow::{Context, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;
use zibblu_core::private_chat::{
    DiscoveryStatus, DismissedRooms, NearbyDevices, Phase, PrivateCode, PrivateLobby,
    PrivateSummary, PrivateView,
};
use zibblu_core::{
    CachedProfile, Client, ClientPlatform, ContactNotes, Conversation, ConversationRequest, Credentials, Device,
    Direction, Directory, FileFilter, GroupInvite, GroupInvitePreview, Message, MessageReceipt,
    OnlineError, Page, PublishAiReply, ReadUpdate, SendMessage, StorageStats, SyncUpdate,
    Transfer, User,
};

pub(crate) const OFFICIAL_SERVER: &str = "https://zibblu-api.openurain.com";

enum SessionEnd {
    SignOut,
    Expired,
    #[cfg(desktop)]
    SwitchAccount,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ViewedFile {
    Message(Uuid, i64),
    Prompt(Uuid, Uuid, Uuid),
}

pub(crate) struct Desktop {
    data: PathBuf,
    preferences: StdMutex<anyhow::Result<Preferences>>,
    session: Mutex<Option<Arc<Client>>>,
    outbox_wake: Arc<Notify>,
    session_workers: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
    pub(crate) ai: StdMutex<crate::ai::AiState>,
    pub(crate) ai_history: Mutex<()>,
    pub(crate) ai_catalog: Mutex<()>,
    pub(crate) private: Mutex<Option<Arc<PrivateLobby>>>,
    pub(crate) discovery: StdMutex<DiscoveryStatus>,
    pub(crate) dismissed_rooms: DismissedRooms,
    #[cfg(target_os = "ios")]
    pub(crate) private_generation: std::sync::atomic::AtomicU64,
    private_worker: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    #[cfg(windows)]
    ordinary_unread: std::sync::atomic::AtomicBool,
    attachment_offer: StdMutex<Option<(Uuid, Vec<PathBuf>)>>,
    file_handoff: Mutex<()>,
    open_files:
        StdMutex<std::collections::HashMap<ViewedFile, Arc<crate::attachment_open::ReadOnlyCopy>>>,
    pub(crate) drafts: crate::attachment_drafts::AttachmentDrafts,
    pub(crate) image_scope: std::sync::RwLock<Option<crate::image_viewer::ImageScope>>,
    pub(crate) video_exports: crate::video_edit::VideoExportRegistry,
    #[cfg(desktop)]
    pub(crate) image_window: Mutex<Option<crate::image_viewer::EditorLayout>>,
    last_sync_revision: std::sync::atomic::AtomicI64,
    saved_identity: StdMutex<Option<(User, Option<String>)>>,
    #[cfg(desktop)]
    pub(crate) qr_sign_in: Mutex<Option<crate::qr_sign_in::Pending>>,
}

impl Desktop {
    fn publish_history_revision(&self, app: &AppHandle, revision: i64) {
        if self
            .last_sync_revision
            .fetch_max(revision, std::sync::atomic::Ordering::Relaxed)
            < revision
        {
            let _ = app.emit("zibblu-chat-changed", ());
        }
    }

    fn close_file_views(&self, conversation: Uuid, seq: Option<i64>) {
        self.open_files
            .lock()
            .expect("open copies")
            .retain(|key, _| match key {
                ViewedFile::Message(chat, n) => *chat != conversation || seq.is_some_and(|s| s != *n),
                ViewedFile::Prompt(chat, ..) => *chat != conversation || seq.is_some(),
            });
    }

    pub(crate) fn close_prompt_views(&self, target: Option<(Uuid, Uuid)>) {
        self.open_files.lock().expect("open copies").retain(|key, _| match key {
            ViewedFile::Message(..) => true,
            ViewedFile::Prompt(chat, prompt, _) => target.is_some_and(|pair| pair != (*chat, *prompt)),
        });
    }

    pub(crate) fn clear_open_files(&self) {
        self.open_files.lock().expect("open copies").clear();
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data
    }

    pub(crate) fn last_server(&self) -> Option<String> {
        self.preferences
            .lock()
            .expect("preferences")
            .as_ref()
            .ok()
            .and_then(|prefs| zibblu_core::server_origin(&prefs.server).ok())
    }

    pub(crate) async fn remove_login_server(
        &self,
        book: &crate::server_book::ServerBook,
        address: &str,
    ) -> anyhow::Result<()> {
        let session = self.session.lock().await;
        ensure!(
            session.is_none() && address != OFFICIAL_SERVER,
            "Open the main sign-in window."
        );
        ensure!(
            !saved_session::accounts(&self.data)?
                .iter()
                .any(|account| account.server == address),
            "First forget the saved accounts for this server."
        );
        if self.last_server().as_deref() == Some(address) {
            self.update_preferences(|prefs| prefs.server = OFFICIAL_SERVER.into())?;
        }
        book.remove(&self.data, address)
    }

    pub(crate) fn app_language(&self) -> Option<AppLanguage> {
        let selected = self.preferences.lock().expect("preferences").as_ref().ok()
            .and_then(|preferences| preferences.app_language);
        #[cfg(windows)]
        let selected = selected.or_else(|| Some(crate::windows_shell::system_language()));
        selected
    }

    pub fn new(data: PathBuf) -> Self {
        let preferences = Preferences::load(&data);
        Self {
            data,
            preferences: StdMutex::new(preferences),
            session: Mutex::new(None),
            outbox_wake: Arc::new(Notify::new()),
            session_workers: Mutex::new(Vec::new()),
            ai: StdMutex::default(),
            ai_history: Mutex::default(),
            ai_catalog: Mutex::default(),
            private: Mutex::new(None),
            discovery: StdMutex::new(DiscoveryStatus::Starting),
            dismissed_rooms: DismissedRooms::default(),
            #[cfg(target_os = "ios")]
            private_generation: std::sync::atomic::AtomicU64::new(0),
            private_worker: Mutex::new(None),
            #[cfg(windows)]
            ordinary_unread: Default::default(),
            attachment_offer: StdMutex::new(None),
            file_handoff: Mutex::new(()),
            open_files: Default::default(),
            drafts: Default::default(),
            image_scope: Default::default(),
            video_exports: Default::default(),
            #[cfg(desktop)]
            image_window: Mutex::new(None),
            last_sync_revision: std::sync::atomic::AtomicI64::new(0),
            saved_identity: StdMutex::new(None),
            #[cfg(desktop)]
            qr_sign_in: Mutex::new(None),
        }
    }

    fn update_preferences(&self, change: impl FnOnce(&mut Preferences)) -> anyhow::Result<()> {
        let mut current = self.preferences.lock().expect("preferences");
        let mut next = current
            .as_ref()
            .map_err(|error| anyhow!("{error}"))?
            .clone();
        change(&mut next);
        let mut file = tempfile::NamedTempFile::new_in(&self.data)?;
        serde_json::to_writer(&mut file, &next)?;
        file.persist(self.data.join("preferences.json"))?;
        *current = Ok(next);
        Ok(())
    }

    pub(crate) async fn client(&self) -> Result<Arc<Client>> {
        Ok(self
            .session
            .lock()
            .await
            .clone()
            .context("Sign in to continue")?)
    }

    pub(crate) async fn signed_in(&self) -> bool {
        self.session.lock().await.is_some()
    }

    pub(crate) async fn is_current(&self, client: &Arc<Client>) -> bool {
        self.session.lock().await.as_ref().is_some_and(|active| Arc::ptr_eq(active, client))
    }

    pub(crate) fn wake_outbox(&self) {
        self.outbox_wake.notify_one();
    }

    pub(crate) fn offer_attachments(&self, paths: Vec<PathBuf>) -> DropOffer {
        let ticket = Uuid::new_v4();
        let names = paths.iter()
            .map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        *self.attachment_offer.lock().expect("attachment offer") = Some((ticket, paths));
        DropOffer { ticket, names }
    }

    pub(crate) fn take_attachment_offer(&self, ticket: Uuid) -> anyhow::Result<Vec<PathBuf>> {
        let mut offer = self.attachment_offer.lock().expect("attachment offer");
        if offer.as_ref().is_none_or(|(id, _)| *id != ticket) {
            anyhow::bail!("Drop the attachments again to add them");
        }
        Ok(offer.take().expect("matching attachment offer").1)
    }

    pub async fn close_private(&self, app: &AppHandle) {
        let mut worker = self.private_worker.lock().await;
        if let Some(task) = worker.take() {
            task.abort();
            let _ = task.await;
        }
        #[cfg(target_os = "android")]
        crate::android::stop_lan(app);
        if let Some(window) = app.get_webview_window(crate::private_runtime::INVITATION) {
            let _ = window.close();
        }
        let lobby = self.private.lock().await.take();
        if let Some(lobby) = lobby {
            lobby.quit().await;
        }
        self.dismissed_rooms.clear();
        *self.discovery.lock().expect("discovery status") = DiscoveryStatus::Starting;
    }

    pub(crate) fn private_available(&self) -> bool {
        #[cfg(target_os = "ios")]
        return crate::ios::allows_private(self.private_generation.load(std::sync::atomic::Ordering::Acquire));
        #[cfg(not(target_os = "ios"))]
        true
    }

    async fn lobby(&self) -> Result<Arc<PrivateLobby>> {
        let private = self.private.lock().await;
        let lobby = self
            .private_available()
            .then(|| private.clone())
            .flatten()
            .context("Private chat is unavailable. Check the local network and sign-in.")?;
        #[cfg(target_os = "ios")]
        if !lobby.lan_ready() {
            return Err(anyhow!("Private chat is unavailable. Allow Local Network access for Zibblu and check Wi-Fi.").into());
        }
        Ok(lobby)
    }

    pub(crate) fn private_quiet(&self) -> bool {
        self.preferences
            .lock()
            .expect("preferences")
            .as_ref()
            .is_ok_and(|preferences| preferences.private_quiet)
    }

    #[cfg(windows)]
    pub(crate) fn close_action(&self) -> Option<CloseAction> {
        self.preferences
            .lock()
            .expect("preferences")
            .as_ref()
            .map_or(Some(CloseAction::Exit), |preferences| {
                preferences.close_action
            })
    }

    #[cfg(desktop)]
    pub(crate) fn webview_directory(&self) -> PathBuf {
        self.data.join("webview")
    }

    fn remember(
        &self, client: &Client, display_name: Option<String>, avatar: Option<Vec<u8>>,
    ) -> anyhow::Result<()> {
        saved_session::save(
            &self.data,
            SavedSession {
                account: SavedAccount {
                    user: client.current_user(),
                    display_name,
                    server: client.server().into(),
                    avatar,
                },
                token: client.session_token().into(),
            },
        )
    }

    // Update only the display metadata of an existing saved session. Do not
    // recreate a forgotten sign-in or overwrite a newer public ID on avatar load.
    fn update_saved_account(&self, client: &Client, update: impl FnOnce(&mut SavedAccount) -> bool) -> anyhow::Result<()> {
        if let Some(mut saved) = saved_session::find(&self.data, client.server(), client.user.id)?
            && update(&mut saved.account)
        {
            saved_session::save(&self.data, saved)?;
        }
        Ok(())
    }

    // Called under the active session lock. Polling must not unseal the store on every sync.
    fn remember_identity(&self, client: &Client, display_name: Option<String>) {
        let identity = (client.current_user(), display_name);
        let mut last = self.saved_identity.lock().expect("saved identity");
        if last.as_ref() == Some(&identity) {
            return;
        }
        let result = self.update_saved_account(client, |account| {
            if account.user == identity.0 && account.display_name == identity.1 {
                return false;
            }
            account.user = identity.0.clone();
            account.display_name.clone_from(&identity.1);
            true
        });
        if result.is_ok() {
            *last = Some(identity);
        } else {
            eprintln!("Could not update the saved sign-in.");
        }
    }

    pub(crate) async fn remember_avatar(&self, client: &Arc<Client>, avatar: Vec<u8>) {
        let session = self.session.lock().await;
        if session
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, client))
            && self.update_saved_account(client, |account| {
                account.avatar = Some(avatar);
                true
            }).is_err()
        {
            eprintln!("Could not update the saved account avatar.");
        }
    }

    async fn start_session(
        &self,
        app: AppHandle,
        session: &mut Option<Arc<Client>>,
        client: Arc<Client>,
        notice: Option<&'static str>,
    ) -> SignedIn {
        let result = SignedIn {
            user: client.current_user(),
            server: client.server().into(),
            notice: notice.or_else(|| {
                client.device_re_registered().then_some(
                    "This device was registered again. Older messages may have expired while it was inactive.",
                )
            }),
        };
        self.last_sync_revision
            .store(0, std::sync::atomic::Ordering::Relaxed);
        #[cfg(desktop)]
        client.enable_auto_downloads();
        #[cfg(desktop)]
        if let Some(child) = app.get_webview_window(crate::utility_window::SERVER) {
            let _ = child.destroy();
        }
        *session = Some(client.clone());
        if client.server() != OFFICIAL_SERVER {
            crate::server_book::refresh_icon(app.clone(), client.server().to_owned());
        }
        crate::video_edit::cleanup_stale_trim_files(client.media_root());
        let mut workers = self.session_workers.lock().await;
        workers.push(tauri::async_runtime::spawn(run_outbox(
            app.clone(),
            client.clone(),
            self.outbox_wake.clone(),
        )));
        {
            let consistency_client = client.clone();
            workers.push(tauri::async_runtime::spawn(async move {
                let _ = consistency_client.run_consistency_check().await;
            }));
        }
        #[cfg(any(full_client, target_os = "ios"))]
        {
            let app = app.clone();
            let client = client.clone();
            workers.push(tauri::async_runtime::spawn(async move {
                let profile = match client.cached_profile(client.user.id).await {
                    Some(cached) => Some(cached.profile),
                    None => client.profile(client.user.id).await.ok(),
                };
                if let Some(profile) = profile
                    && let Some(version) = profile.avatar
                    && let Some(bytes) = match client.cached_profile_image(client.user.id, version).await {
                        Some(bytes) => Some(bytes),
                        None => client.profile_image(client.user.id, version).await.ok(),
                    }
                    && let Ok(avatar) = crate::images::saved_avatar(&bytes)
                {
                    app.state::<Desktop>().remember_avatar(&client, avatar).await;
                }
            }));
        }
        drop(workers);
        #[cfg(windows)]
        crate::windows_shell::set_workspace_visible(&app, true);
        #[cfg(target_os = "linux")]
        crate::utility_window::set_workspace_visible(&app, true);
        *self.private_worker.lock().await = Some(tauri::async_runtime::spawn(
            crate::private_runtime::run(app, client),
        ));
        result
    }

    async fn end_session(
        &self,
        app: &AppHandle,
        session: &mut Option<Arc<Client>>,
        reason: SessionEnd,
    ) -> anyhow::Result<()> {
        let cleared = match (session.as_ref(), &reason) {
            (Some(client), SessionEnd::SignOut | SessionEnd::Expired) => {
                saved_session::remove(&self.data, client.server(), client.user.id)
                    .context("Could not remove the saved sign-in from this device.")
            }
            _ => Ok(()),
        };
        self.image_scope.write().expect("image scope").take();
        if let Some(window) = app.get_webview_window(crate::image_viewer::LABEL) {
            let _ = window.destroy();
        }
        crate::chat_window::close_all_chat_windows(app);
        #[cfg(desktop)]
        if let Some(child) = app.get_webview_window(crate::utility_window::SETTINGS) {
            let _ = child.destroy();
        }
        self.video_exports.cancel_all().await;
        self.ai.lock().expect("AI state").clear();
        *self.saved_identity.lock().expect("saved identity") = None;
        self.last_sync_revision
            .store(0, std::sync::atomic::Ordering::Relaxed);
        let workers = std::mem::take(&mut *self.session_workers.lock().await);
        for task in &workers {
            task.abort();
        }
        for task in workers {
            let _ = task.await;
        }
        self.close_private(app).await;
        #[cfg(windows)]
        {
            self.ordinary_unread.store(false, std::sync::atomic::Ordering::Relaxed);
            crate::windows_shell::set_tray_unread(app, false);
        }
        *self.attachment_offer.lock().expect("attachment offer") = None;
        self.drafts.clear();
        self.clear_open_files();
        let revoked = match session.take() {
            Some(client) if matches!(reason, SessionEnd::SignOut) => client.logout().await,
            Some(client) => {
                client.close().await;
                Ok(())
            }
            None => Ok(()),
        };
        // The local session has ended even if removing saved credentials or revocation failed.
        #[cfg(windows)]
        crate::windows_shell::set_workspace_visible(app, false);
        #[cfg(target_os = "linux")]
        crate::utility_window::set_workspace_visible(app, false);
        cleared?;
        if let Err(error) = revoked {
            ensure!(
                is_unauthorized(&error),
                "Signed out on this device. The service could not confirm revocation."
            );
        }
        Ok(())
    }
}

async fn run_outbox(app: AppHandle, client: Arc<Client>, wake: Arc<Notify>) {
    let mut retry = tokio::time::interval(Duration::from_millis(750));
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = wake.notified() => {},
            _ = retry.tick() => {},
        }
        if client.flush_pending_messages().await.unwrap_or(false) {
            let _ = client.resume_queued().await;
            let _ = app.emit("message-outbox-changed", ());
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Preferences {
    server: String,
    #[serde(default)]
    private_quiet: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_action: Option<CloseAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app_language: Option<AppLanguage>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) enum AppLanguage {
    #[serde(rename = "en")]
    #[default]
    English,
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
}

impl AppLanguage {
    pub(crate) fn text<'a>(self, english: &'a str, chinese: &'a str) -> &'a str {
        match self {
            Self::English => english,
            Self::SimplifiedChinese => chinese,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CloseAction {
    Exit,
    Tray,
}

impl Preferences {
    fn load(data: &Path) -> anyhow::Result<Self> {
        match std::fs::read(data.join("preferences.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("Invalid server settings"),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self {
                server: OFFICIAL_SERVER.into(),
                private_quiet: false,
                close_action: None,
                app_language: None,
            }),
            Err(error) => Err(error.into()),
        }
        .context("Could not read saved server settings. Check preferences.json in your Zibblu data folder and restart the app.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_missing_settings_default_to_zibblu_online() -> anyhow::Result<()> {
        let data = tempfile::tempdir()?;
        assert_eq!(Preferences::load(data.path())?.server, OFFICIAL_SERVER);

        let file = data.path().join("preferences.json");
        for server in ["http://127.0.0.1:7841/", "https://chat.example.com:8443/"] {
            std::fs::write(
                &file,
                format!(r#"{{"server":"{server}","private_quiet":true}}"#),
            )?;
            let saved = Preferences::load(data.path())?;
            assert_eq!(saved.server, server);
            assert!(saved.private_quiet);
        }
        std::fs::write(file, b"{broken")?;
        assert!(Preferences::load(data.path()).is_err());
        Ok(())
    }

    #[test]
    fn close_action_persists_without_replacing_existing_preferences() -> anyhow::Result<()> {
        let data = tempfile::tempdir()?;
        std::fs::write(
            data.path().join("preferences.json"),
            br#"{"server":"https://chat.example.com","private_quiet":true}"#,
        )?;
        assert_eq!(Preferences::load(data.path())?.close_action, None);
        let desktop = Desktop::new(data.path().to_owned());
        desktop.update_preferences(|settings| settings.app_language = Some(AppLanguage::SimplifiedChinese))?;
        for action in [CloseAction::Tray, CloseAction::Exit] {
            desktop.update_preferences(|settings| settings.close_action = Some(action))?;
            let saved = Preferences::load(data.path())?;
            assert_eq!(saved.close_action, Some(action));
            assert_eq!(saved.server, "https://chat.example.com");
            assert!(saved.private_quiet);
            assert_eq!(saved.app_language, Some(AppLanguage::SimplifiedChinese));
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(crate) struct SignInPreferences {
    #[serde(flatten)]
    saved: Preferences,
    official_server: &'static str,
    #[cfg(mobile)]
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_account: Option<SavedAccount>,
    #[cfg(desktop)]
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_accounts: Option<Vec<SavedAccount>>,
    #[cfg(target_os = "android")]
    #[serde(skip_serializing_if = "Option::is_none")]
    active_session: Option<SignedIn>,
}

#[derive(Serialize)]
pub(crate) struct CommandError {
    message: String,
    expired: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

impl From<anyhow::Error> for CommandError {
    fn from(error: anyhow::Error) -> Self {
        let code = error
            .downcast_ref::<zibblu_core::SourceChangedError>()
            .map(|_| "source_changed");
        Self {
            message: error.to_string(),
            expired: is_unauthorized(&error),
            status: match error.downcast_ref::<OnlineError>() {
                Some(OnlineError::Rejected { status, .. }) => Some(status.as_u16()),
                _ => None,
            },
            code,
        }
    }
}

fn is_unauthorized(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref::<OnlineError>(),
        Some(OnlineError::Rejected { status, .. }) if status.as_u16() == 401)
}

fn invalid_saved_session() -> CommandError {
    CommandError {
        message: "The saved sign-in is unavailable. Enter your password to sign in.".into(),
        expired: true,
        status: Some(401),
        code: None,
    }
}

pub(crate) type Result<T> = std::result::Result<T, CommandError>;

#[tauri::command]
pub(crate) async fn ios_layout(window: WebviewWindow, back_enabled: Option<bool>) -> Result<()> {
    #[cfg(target_os = "ios")]
    if window.label() == "main" {
        crate::ios::request_layout(back_enabled);
    }
    #[cfg(target_os = "android")]
    if window.label() == "main" {
        crate::android::layout(window.app_handle(), back_enabled)?;
    }
    #[cfg(desktop)]
    let _ = (window, back_enabled);
    Ok(())
}

#[tauri::command]
pub(crate) async fn ios_scan_qr(window: WebviewWindow, state: State<'_, Desktop>) -> Result<Option<String>> {
    #[cfg(target_os = "ios")]
    {
        if window.label() != "main" {
            return Err(anyhow!("Open the QR scanner in the main window").into());
        }
        let client = state.client().await?;
        let code = crate::ios::scan_qr().await?;
        if !state.is_current(&client).await {
            return Err(anyhow!("The session has ended").into());
        }
        Ok(code)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (window, state);
        Err(anyhow!("Use your device's available camera").into())
    }
}

#[derive(Serialize)]
pub(crate) struct SignedIn {
    user: User,
    server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<&'static str>,
}

#[derive(Clone, Serialize)]
pub(crate) struct DropOffer {
    pub ticket: Uuid,
    pub names: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ShareSource {
    File,
    Folder,
    Dropped { ticket: Uuid },
}

#[tauri::command]
pub(crate) async fn preferences(
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> Result<SignInPreferences> {
    let saved = state
        .preferences
        .lock()
        .expect("preferences")
        .as_ref()
        .map_err(|error| anyhow!("{error}"))?
        .clone();
    #[cfg(windows)]
    let saved = Preferences {
        app_language: saved.app_language.or_else(|| Some(crate::windows_shell::system_language())),
        ..saved
    };
    #[cfg(target_os = "android")]
    let active_session = if window.label() == "main" {
        state.session.lock().await.as_ref().map(|client| SignedIn {
            user: client.current_user(),
            server: client.server().to_owned(),
            notice: None,
        })
    } else {
        None
    };
    #[cfg(mobile)]
    let saved_account = (window.label() == "main")
        .then(|| {
            saved_session::accounts(&state.data)
                .ok()?
                .into_iter()
                .find(|account| account.server == saved.server)
        })
        .flatten();
    #[cfg(desktop)]
    let saved_accounts = if window.label() == "main" {
        let session = state.session.lock().await;
        session
            .is_none()
            .then(|| saved_session::accounts(&state.data).unwrap_or_default())
    } else {
        None
    };
    Ok(SignInPreferences {
        saved,
        official_server: OFFICIAL_SERVER,
        #[cfg(mobile)]
        saved_account,
        #[cfg(desktop)]
        saved_accounts,
        #[cfg(target_os = "android")]
        active_session,
    })
}

#[tauri::command]
pub(crate) fn set_close_action(
    app: AppHandle,
    state: State<'_, Desktop>,
    action: CloseAction,
) -> Result<()> {
    state.update_preferences(|settings| settings.close_action = Some(action))?;
    let _ = app.emit("zibblu-close-action", action);
    Ok(())
}

#[tauri::command]
pub(crate) fn app_language(state: State<'_, Desktop>) -> Option<AppLanguage> {
    state.app_language()
}

#[tauri::command]
pub(crate) fn set_app_language(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    language: AppLanguage,
) -> Result<()> {
    if !matches!(window.label(), "main" | "settings") {
        return Err(anyhow!("Open General settings in the main window.").into());
    }
    state.update_preferences(|settings| settings.app_language = Some(language))?;
    #[cfg(windows)]
    crate::windows_shell::set_tray_language(&app, language);
    #[cfg(desktop)]
    crate::utility_window::localize(&app, language);
    let _ = app.emit("zibblu-app-language", language);
    Ok(())
}

#[tauri::command]
pub(crate) async fn login(
    app: AppHandle,
    state: State<'_, Desktop>,
    server: String,
    handle: String,
    password: String,
    register: bool,
) -> Result<SignedIn> {
    let mut session = state.session.lock().await;
    if session.is_some() {
        return Err(anyhow!("Sign out before changing accounts").into());
    }
    let client = Client::login_on(
        &state.data,
        &server,
        Credentials { handle, password },
        register,
        client_platform(),
    )
    .await?;
    Ok(state.finish_sign_in(app, &mut session, client).await)
}

#[tauri::command]
pub(crate) async fn account_sign_in_available(server: String) -> bool {
    server.trim_end_matches('/') == OFFICIAL_SERVER
        && Client::account_sign_in_available(OFFICIAL_SERVER, client_platform()).await
}

#[tauri::command]
pub(crate) async fn open_account_center(window: WebviewWindow, state: State<'_, Desktop>) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    const ERROR: &str = "Could not open the openUrain account center.";
    let allowed = window.label() == "main";
    #[cfg(desktop)]
    let allowed = allowed || window.label() == crate::utility_window::SETTINGS;
    let client = state.client().await?;
    if !allowed || client.server().trim_end_matches('/') != OFFICIAL_SERVER || !state.is_current(&client).await {
        return Err(anyhow!(ERROR).into());
    }
    // The system browser authenticates separately. Never forward a Zibblu session.
    window.opener().open_url("https://openurain.com/account", None::<&str>).context(ERROR)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn login_with_openurain(
    app: AppHandle,
    state: State<'_, Desktop>,
) -> Result<SignedIn> {
    use tauri_plugin_opener::OpenerExt;
    #[cfg(mobile)]
    {
        if state.session.lock().await.is_some() {
            return Err(anyhow!("Sign out before changing accounts").into());
        }
        #[cfg(target_os = "android")]
        crate::android::install_account_link_receiver(&app)?;
        let platform = client_platform();
        let mut returns = app.state::<crate::account_link::AccountLinks>().begin()?;
        let pending = zibblu_core::AccountBrowserSignIn::begin(OFFICIAL_SERVER, platform).await?;
        returns.ensure_not_canceled()?;
        app.opener().open_url(pending.browser_url(), None::<&str>).context("Open Account sign-in")?;
        let callback = tokio::time::timeout(
            Duration::from_secs(255),
            returns.receive(&pending),
        ).await.map_err(|_| anyhow!("Account sign-in timed out"))??;
        let mut session = state.session.lock().await;
        if session.is_some() {
            return Err(anyhow!("An account is already signed in").into());
        }
        let client = pending.finish_app_link(&state.data, callback.as_str()).await?;
        Ok(state.finish_sign_in(app, &mut session, client).await)
    }
    #[cfg(desktop)]
    {
        let mut session = state.session.lock().await;
        if session.is_some() {
            return Err(anyhow!("Sign out before changing accounts").into());
        }
        let client = Client::login_with_account(&state.data, OFFICIAL_SERVER, client_platform(), |url| {
            app.opener().open_url(url, None::<&str>)?;
            Ok(())
        }).await?;
        let signed_in = state.finish_sign_in(app.clone(), &mut session, client).await;
        if let Some(window) = app.get_webview_window("main") {
            // The callback opened in the system browser. Return focus only once the
            // app has received a Zibblu session, not merely an OAuth callback.
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        Ok(signed_in)
    }
}

#[cfg(mobile)]
#[tauri::command]
pub(crate) fn cancel_openurain_sign_in(app: AppHandle) {
    app.state::<crate::account_link::AccountLinks>().cancel();
}

#[tauri::command]
pub(crate) async fn recovery_email(state: State<'_, Desktop>) -> Result<Option<String>> {
    let client = state.client().await?;
    let email = client.recovery_email().await?;
    if !state.is_current(&client).await {
        return Err(anyhow!("The session has ended").into());
    }
    Ok(email)
}

#[tauri::command]
pub(crate) async fn send_binding_code(state: State<'_, Desktop>, email: String, password: String) -> Result<()> {
    Ok(state.client().await?.send_binding_code(email, password).await?)
}

#[tauri::command]
pub(crate) async fn verify_recovery_email(state: State<'_, Desktop>, email: String, code: String) -> Result<String> {
    Ok(state.client().await?.verify_recovery_email(email, code).await?)
}

#[tauri::command]
pub(crate) async fn unbind_recovery_email(state: State<'_, Desktop>, password: String) -> Result<()> {
    Ok(state.client().await?.unbind_recovery_email(password).await?)
}

#[tauri::command]
pub(crate) async fn send_reset_code(server: String, identifier: String) -> Result<()> {
    Ok(Client::send_reset_code(&server, identifier).await?)
}

#[tauri::command]
pub(crate) async fn verify_reset_code(server: String, identifier: String, code: String) -> Result<Uuid> {
    Ok(Client::verify_reset_code(&server, identifier, code).await?)
}

#[tauri::command]
pub(crate) async fn reset_password(server: String, grant: Uuid, password: String) -> Result<()> {
    Ok(Client::reset_password(&server, grant, password).await?)
}

pub(crate) const fn client_platform() -> ClientPlatform {
    if cfg!(target_os = "android") { ClientPlatform::Android }
    else if cfg!(target_os = "ios") { ClientPlatform::Ios }
    else if cfg!(target_os = "linux") { ClientPlatform::Linux }
    else { ClientPlatform::Windows }
}

impl Desktop {
    #[cfg(desktop)]
    pub(crate) async fn finish_qr_sign_in(&self, app: AppHandle, server: &str, user: &User, id: Uuid, key: &str) -> Result<SignedIn> {
        let mut session = self.session.lock().await;
        if session.is_some() {
            return Err(anyhow!("Sign out before changing accounts").into());
        }
        let client = Client::login_with_qr(&self.data, server, user, id, key).await?;
        Ok(self.finish_sign_in(app, &mut session, client).await)
    }

    async fn finish_sign_in(
        &self,
        app: AppHandle,
        session: &mut Option<Arc<Client>>,
        client: Arc<Client>,
    ) -> SignedIn {
        let address_saved = self
            .update_preferences(|value| value.server = client.server().into())
            .is_ok();
        let notice = if cfg!(any(full_client, target_os = "ios")) {
            let cached = client.cached_profile(client.user.id).await;
            let display_name = cached.as_ref().and_then(|card| card.profile.display_name.clone());
            let avatar = async {
                let version = cached?.profile.avatar?;
                let bytes = client.cached_profile_image(client.user.id, version).await?;
                crate::images::saved_avatar(&bytes).ok()
            }
            .await;
            if (address_saved || cfg!(desktop)) && self.remember(&client, display_name, avatar).is_ok() {
                (!address_saved).then_some("The server address could not be saved.")
            } else if saved_session::remove(&self.data, client.server(), client.user.id).is_ok() {
                Some("This sign-in could not be saved for next time.")
            } else {
                Some("The saved sign-in could not be replaced or removed.")
            }
        } else {
            (!address_saved).then_some("The server address could not be saved.")
        };
        self.start_session(app, session, client, notice).await
    }
}

#[tauri::command]
pub(crate) async fn restore_session(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    account_id: Uuid,
    server: String,
) -> Result<SignedIn> {
    if window.label() != "main" {
        return Err(invalid_saved_session());
    }
    let mut session = state.session.lock().await;
    if session.is_some() {
        return Err(anyhow!("Sign out before changing accounts").into());
    }
    let saved = saved_session::find(&state.data, &server, account_id)
        .context("Could not read the saved sign-in from this device.")?
        .ok_or_else(invalid_saved_session)?;
    #[cfg(mobile)]
    let selected = state
        .preferences
        .lock()
        .expect("preferences")
        .as_ref()
        .map_err(|error| anyhow!("{error}"))?
        .server
        .clone();
    #[cfg(mobile)]
    if selected != saved.account.server {
        return Err(invalid_saved_session());
    }
    let client = match Client::restore_saved(
        &state.data,
        &saved.account.server,
        saved.account.user.id,
        &saved.account.user.handle,
        &saved.token,
    )
    .await
    {
        Ok(client) => client,
        Err(error) if is_unauthorized(&error) => {
            if saved_session::remove(&state.data, &saved.account.server, saved.account.user.id)
                .is_err()
            {
                return Err(CommandError { message: "The saved sign-in was rejected and could not be removed. Enter your password to sign in.".into(), expired: true, status: Some(401), code: None });
            }
            return Err(error.into());
        }
        Err(error) => return Err(error.into()),
    };
    #[cfg(desktop)]
    let notice = {
        let address_saved = state
            .update_preferences(|value| value.server = client.server().into())
            .is_ok();
        // Promote the selected card without losing its thumbnail while the profile refreshes.
        if state
            .remember(&client, saved.account.display_name.clone(), saved.account.avatar.clone())
            .is_err()
        {
            Some("The saved sign-in could not be updated.")
        } else {
            (!address_saved).then_some("The server address could not be saved.")
        }
    };
    #[cfg(mobile)]
    let notice = None;
    Ok(state.start_session(app, &mut session, client, notice).await)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn forget_account(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    account_id: Uuid,
    server: String,
) -> Result<()> {
    let session = state.session.lock().await;
    if window.label() != "main" || session.is_some() {
        return Err(anyhow!("Remove a saved account from the main sign-in window.").into());
    }
    saved_session::remove(&state.data, &server, account_id)
        .context("Could not remove the saved sign-in from this device.")?;
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn switch_account(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> Result<()> {
    if window.label() != "main" {
        return Err(anyhow!("Switch accounts in the main window.").into());
    }
    // QR redemption also takes the pending challenge lock before the session lock.
    let mut pending = state.qr_sign_in.lock().await;
    let mut session = state.session.lock().await;
    let client = session.as_ref().context("Sign in to continue")?;
    const UNSAVED: &str = "This sign-in could not be saved. You are still signed in.";
    let saved =
        saved_session::find(&state.data, client.server(), client.user.id).context(UNSAVED)?;
    if !saved.is_some_and(|entry| entry.token == client.session_token()) {
        if !cfg!(full_client) {
            return Err(anyhow!(UNSAVED).into());
        }
        let name = client.membership_directory().await?.names.remove(&client.user.id);
        state.remember(client, name, None).context(UNSAVED)?;
    }
    pending.take();
    drop(pending);
    state
        .end_session(&app, &mut session, SessionEnd::SwitchAccount)
        .await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn logout(app: AppHandle, state: State<'_, Desktop>) -> Result<()> {
    let mut session = state.session.lock().await;
    Ok(state
        .end_session(&app, &mut session, SessionEnd::SignOut)
        .await?)
}

#[tauri::command]
pub(crate) async fn sync(app: AppHandle, state: State<'_, Desktop>) -> Result<SyncUpdate> {
    let client = state.client().await?;
    let result = client.sync_inbox().await;
    let mut session = state.session.lock().await;
    if !session
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, &client))
    {
        return Err(anyhow!("The session has ended").into());
    }
    let update = match result {
        Err(error) if is_unauthorized(&error) => {
            let cleanup = state
                .end_session(&app, &mut session, SessionEnd::Expired)
                .await;
            return Err(CommandError {
                expired: true,
                status: Some(401),
                code: None,
                message: match cleanup {
                    Ok(()) => "Your session has expired. Sign in again.".into(),
                    Err(error) => error.to_string(),
                },
            });
        }
        result => result?,
    };
    if update.revision == client.history_revision() {
        state.remember_identity(&client, update.directory.names.get(&client.user.id).cloned());
    }
    #[cfg(windows)]
    state.update_tray(&app, Some(&update.directory)).await;
    if let Some(lobby) = state.private.lock().await.as_ref() {
        lobby.set_memberships(crate::private_runtime::memberships(&client.membership_directory().await?));
        #[cfg(windows)]
        for chat in &update.directory.conversations {
            if chat.title.is_none() && lobby.has_active_conversation(chat.id) {
                crate::chat_window::close_chat_window(&app, chat.id);
            }
        }
    }
    if !update.recalled.is_empty() || !update.deleted.is_empty() {
        state
            .open_files
            .lock()
            .expect("open copies")
            .retain(|key, _| match key {
                ViewedFile::Message(_, seq) => !update.recalled.contains(seq) && !update.deleted.contains(seq),
                ViewedFile::Prompt(..) => true,
            });
    }
    crate::image_viewer::close_recalled(&app, &state, &update.recalled, &update.deleted);
    state.publish_history_revision(&app, update.revision);
    Ok(update)
}

#[tauri::command]
pub(crate) async fn directory(state: State<'_, Desktop>) -> Result<Directory> {
    Ok(state.client().await?.directory().await?)
}

#[tauri::command]
pub(crate) async fn membership_conversations(state: State<'_, Desktop>) -> Result<Vec<Conversation>> {
    Ok(state.client().await?.membership_directory().await?.conversations)
}

#[tauri::command]
pub(crate) async fn local_update(app: AppHandle, state: State<'_, Desktop>) -> Result<SyncUpdate> {
    #[cfg(windows)]
    {
        let session = state.session.lock().await;
        let client = session.as_ref().context("Sign in first")?;
        let update = client.local_update().await?;
        state.update_tray(&app, Some(&update.directory)).await;
        Ok(update)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Ok(state.client().await?.local_update().await?)
    }
}

#[cfg(windows)]
impl Desktop {
    pub(crate) async fn update_tray(&self, app: &AppHandle, directory: Option<&Directory>) {
        use std::sync::atomic::Ordering::Relaxed;
        let lobby = self.private.lock().await;
        if let Some(directory) = directory {
            self.ordinary_unread.store(
                directory
                    .conversations
                    .iter()
                    .any(|chat| !chat.muted && (chat.unread > 0 || chat.manual_unread)),
                Relaxed,
            );
        }
        let unread = self.ordinary_unread.load(Relaxed)
            || lobby.as_ref().is_some_and(|lobby| lobby.has_unread());
        crate::windows_shell::set_tray_unread(app, unread);
    }
}

#[tauri::command]
pub(crate) async fn devices(state: State<'_, Desktop>) -> Result<Vec<Device>> {
    Ok(state.client().await?.devices().await?)
}

#[tauri::command]
pub(crate) async fn retire_device(state: State<'_, Desktop>, id: Uuid) -> Result<()> {
    Ok(state.client().await?.retire_device(id).await?)
}

#[tauri::command]
pub(crate) async fn leave_group(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    state.client().await?.leave_group(conversation).await?;
    state.close_file_views(conversation, None);
    state.ai.lock().expect("AI state").clear_conversation(conversation);
    crate::chat_window::close_chat_window(&app, conversation);
    let _ = app.emit("zibblu-ai-changed", conversation);
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn messages(
    state: State<'_, Desktop>,
    conversation: Uuid,
    before: Option<i64>,
    search: Option<String>,
) -> Result<TimelinePage> {
    let client = state.client().await?;
    let page = client.search_messages(conversation, before, search.as_deref()).await?;
    let sizes = client.cached_thumbnail_sizes(&page.items).await.unwrap_or_default();
    if !state.is_current(&client).await {
        return Err(anyhow!("The session has ended").into());
    }
    Ok(TimelinePage {
        items: page.items.into_iter().map(|message| TimelineMessage {
            preview_size: sizes.get(&message.seq).copied(),
            message,
        }).collect(),
        has_more: page.has_more,
    })
}

#[derive(Serialize)]
pub(crate) struct TimelinePage {
    items: Vec<TimelineMessage>,
    has_more: bool,
}

#[derive(Serialize)]
struct TimelineMessage {
    #[serde(flatten)]
    message: Message,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_size: Option<(u32, u32)>,
}

#[tauri::command]
pub(crate) async fn files(
    state: State<'_, Desktop>,
    filter: FileFilter,
    before: Option<i64>,
) -> Result<Page> {
    Ok(state.client().await?.files(filter, before).await?)
}

#[tauri::command]
pub(crate) async fn find_user(state: State<'_, Desktop>, handle: String) -> Result<User> {
    Ok(state.client().await?.find_user(&handle).await?)
}

#[tauri::command]
pub(crate) async fn add_contact(
    state: State<'_, Desktop>,
    user_id: Uuid,
    greeting: String,
) -> Result<()> {
    Ok(state
        .client()
        .await?
        .request_contact(user_id, greeting)
        .await?)
}

#[tauri::command]
pub(crate) async fn respond_contact(
    state: State<'_, Desktop>,
    user_id: Uuid,
    accept: bool,
    request_id: Option<Uuid>,
) -> Result<()> {
    Ok(state
        .client()
        .await?
        .decide_contact(user_id, accept, request_id)
        .await?)
}

#[tauri::command]
pub(crate) async fn profile(state: State<'_, Desktop>, id: Uuid) -> Result<CachedProfile> {
    let client = state.client().await?;
    let profile = client.profile(id).await?;
    if !state.is_current(&client).await {
        return Err(anyhow!("The session has ended").into());
    }
    Ok(Client::fresh_profile(profile))
}

#[tauri::command]
pub(crate) async fn cached_profile(state: State<'_, Desktop>, id: Uuid) -> Result<Option<CachedProfile>> {
    let client = state.client().await?;
    let profile = client.cached_profile(id).await;
    if !state.is_current(&client).await {
        return Err(anyhow!("The session has ended").into());
    }
    Ok(profile)
}

#[tauri::command]
pub(crate) async fn set_public_handle(state: State<'_, Desktop>, expected: String, handle: String) -> Result<zibblu_core::Profile> {
    let client = state.client().await?;
    let profile = client.set_public_handle(expected, handle).await?;
    let session = state.session.lock().await;
    if !session.as_ref().is_some_and(|current| Arc::ptr_eq(current, &client)) {
        return Err(anyhow!("The session has ended").into());
    }
    state.remember_identity(&client, profile.display_name.clone());
    Ok(profile)
}

#[tauri::command]
pub(crate) async fn set_display_name(state: State<'_, Desktop>, name: String) -> Result<()> {
    let client = state.client().await?;
    let name = name.trim();
    client.set_display_name(name.to_owned()).await?;
    let session = state.session.lock().await;
    if !session.as_ref().is_some_and(|current| Arc::ptr_eq(current, &client)) {
        return Err(anyhow!("The session has ended").into());
    }
    state.remember_identity(&client, (!name.is_empty()).then(|| name.to_owned()));
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_bio(state: State<'_, Desktop>, bio: String) -> Result<()> {
    Ok(state.client().await?.set_bio(bio).await?)
}

#[tauri::command]
pub(crate) async fn set_contact_notes(
    state: State<'_, Desktop>,
    id: Uuid,
    notes: ContactNotes,
) -> Result<()> {
    Ok(state.client().await?.set_contact_notes(id, notes).await?)
}

#[tauri::command]
pub(crate) async fn set_read_receipts(
    app: AppHandle,
    state: State<'_, Desktop>,
    enabled: bool,
) -> Result<()> {
    state.client().await?.set_read_receipts(enabled).await?;
    let _ = app.emit_to("main", "zibblu-read-preference", enabled);
    Ok(())
}

#[tauri::command]
pub(crate) async fn read_update(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    update: ReadUpdate,
) -> Result<Option<MessageReceipt>> {
    let receipt = state
        .client()
        .await?
        .update_receipt(conversation, update)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(receipt)
}

#[tauri::command]
pub(crate) async fn hide_message(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    seq: i64,
) -> Result<()> {
    state.client().await?.hide_message(conversation, seq).await?;
    state.close_file_views(conversation, Some(seq));
    crate::image_viewer::close_deleted(&app, &state, conversation, Some(seq), false);
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn hide_pending_upload(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    id: Uuid,
) -> Result<()> {
    let client = state.client().await?;
    client.hide_pending_upload(conversation, id).await?;
    client.resume_queued().await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn clear_history(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    #[cfg(full_client)]
    let _ai_history = state.ai_history.lock().await;
    let client = state.client().await?;
    if cfg!(full_client) && conversation == zibblu_core::ZIBBLU_ASSISTANT {
        client.clear_assistant_history().await?;
    } else {
        client.clear_received_history(conversation).await?;
    }
    state.ai.lock().expect("AI state").clear_conversation(conversation);
    state.close_file_views(conversation, None);
    crate::image_viewer::close_deleted(&app, &state, conversation, None, false);
    let _ = app.emit("zibblu-ai-changed", conversation);
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn delete_conversation(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    let client = state.client().await?;
    if cfg!(full_client) && conversation == zibblu_core::ZIBBLU_ASSISTANT {
        return clear_history(app, state, conversation).await;
    }
    #[cfg(full_client)]
    let _ai_history = state.ai_history.lock().await;
    client.delete_conversation(conversation).await?;
    state.drafts.remove_conversation(&client, conversation);
    state.ai.lock().expect("AI state").clear_conversation(conversation);
    state.close_file_views(conversation, None);
    crate::image_viewer::close_deleted(&app, &state, conversation, None, true);
    crate::chat_window::close_chat_window(&app, conversation);
    state.outbox_wake.notify_one();
    let _ = app.emit("zibblu-ai-changed", conversation);
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_conversation_pinned(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    pinned: bool,
) -> Result<()> {
    state
        .client()
        .await?
        .set_conversation_pinned(conversation, pinned)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_conversation_manual_unread(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    unread: bool,
) -> Result<()> {
    state
        .client()
        .await?
        .set_conversation_manual_unread(conversation, unread)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_conversation_muted(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    muted: bool,
) -> Result<()> {
    state
        .client()
        .await?
        .set_conversation_muted(conversation, muted)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn hide_conversation(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    state
        .client()
        .await?
        .hide_conversation(conversation)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn hidden_group_conversations(state: State<'_, Desktop>) -> Result<Vec<Conversation>> {
    Ok(state.client().await?.hidden_group_conversations().await?)
}

#[tauri::command]
pub(crate) async fn unhide_conversation(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    state
        .client()
        .await?
        .unhide_conversation(conversation)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn mark_conversation_read_local(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    state
        .client()
        .await?
        .mark_conversation_read_local(conversation)
        .await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn open_chat_window(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<()> {
    crate::chat_window::open_chat_window(&app, &state, conversation).await
}

#[tauri::command]
pub(crate) async fn take_send_failure_notices(state: State<'_, Desktop>) -> Result<usize> {
    Ok(state.client().await?.take_send_failure_notices().await?)
}

#[tauri::command]
pub(crate) async fn quoted_message(
    state: State<'_, Desktop>,
    conversation: Uuid,
    seq: i64,
) -> Result<Option<Message>> {
    Ok(state
        .client()
        .await?
        .quoted_message(conversation, seq)
        .await?)
}

#[tauri::command]
pub(crate) async fn remove_contact(state: State<'_, Desktop>, user_id: Uuid) -> Result<()> {
    Ok(state.client().await?.remove_contact(user_id).await?)
}

#[tauri::command]
pub(crate) async fn create_conversation(
    app: AppHandle,
    state: State<'_, Desktop>,
    request: ConversationRequest,
) -> Result<Uuid> {
    let id = state.client().await?.create_conversation(request).await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(id)
}

#[tauri::command]
pub(crate) async fn send_message(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    message: SendMessage,
) -> Result<()> {
    let client = state.client().await?;
    client.queue_message(conversation, message).await?;
    state.outbox_wake.notify_one();
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn retry_message(
    app: AppHandle,
    state: State<'_, Desktop>,
    nonce: Uuid,
) -> Result<()> {
    state.client().await?.retry_message(nonce).await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn recall_message(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    seq: i64,
) -> Result<()> {
    state
        .client()
        .await?
        .recall_message(conversation, seq)
        .await?;
    state.close_file_views(conversation, Some(seq));
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn publish_ai_reply(
    app: AppHandle,
    state: State<'_, Desktop>,
    conversation: Uuid,
    mut reply: PublishAiReply,
    source_reply: Option<Uuid>,
) -> Result<()> {
    if reply.provider.is_managed() {
        return Err(anyhow::anyhow!("openUrain AI replies are local to this device.").into());
    }
    let client = state.client().await?;
    #[cfg(full_client)]
    {
        crate::ai::ensure_available(&state, &client, conversation, conversation).await?;
        let origin = if source_reply.is_some() { zibblu_core::ZIBBLU_ASSISTANT } else { conversation };
        if conversation == zibblu_core::ZIBBLU_ASSISTANT {
            return Err(anyhow::anyhow!("Select an ordinary chat to share this reply.").into());
        }
        let entry = client.ai_reply(source_reply.unwrap_or(reply.nonce)).await?
            .filter(|entry| entry.conversation_id == origin && entry.text == reply.text
                && entry.provider == reply.provider && entry.created_at == reply.created_at);
        if source_reply.is_some() && entry.is_none() {
            return Err(anyhow::anyhow!("This reply is unavailable.").into());
        }
        reply.sources = if let Some(entry) = entry {
            crate::ai::agent::share_sources(&state, &client, &entry).await
        } else {
            Vec::new()
        };
    }
    #[cfg(not(full_client))]
    {
        let _ = source_reply;
        reply.sources.clear();
    }
    client.publish_ai_reply(conversation, reply).await?;
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn private_start(
    state: State<'_, Desktop>,
    conversation: Option<Uuid>,
    invited: Vec<Uuid>,
    open: bool,
) -> Result<Uuid> {
    let id = state.lobby().await?.create(conversation, invited, open)?;
    state.ai.lock().expect("AI state").clear_pending_views();
    Ok(id)
}

#[tauri::command]
pub(crate) async fn private_nearby(state: State<'_, Desktop>) -> Result<NearbyDevices> {
    if !state.private_available() {
        return Ok(NearbyDevices { status: DiscoveryStatus::NetworkUnavailable, devices: Vec::new() });
    }
    let lobby = state.private.lock().await.clone();
    Ok(match lobby {
        Some(lobby) => lobby.nearby_devices().await,
        None => NearbyDevices {
            status: *state.discovery.lock().expect("discovery status"),
            devices: Vec::new(),
        },
    })
}

#[tauri::command]
pub(crate) async fn private_invite_nearby(
    state: State<'_, Desktop>,
    device: Uuid,
    account: Option<Uuid>,
) -> Result<Uuid> {
    let id = state.lobby().await?.invite_nearby(device, account).await?;
    state.ai.lock().expect("AI state").clear_pending_views();
    Ok(id)
}

#[derive(Serialize)]
pub(crate) struct PrivateList {
    rooms: Vec<PrivateSummary>,
    prompt: Option<Uuid>,
}

#[tauri::command]
pub(crate) async fn private_list(
    state: State<'_, Desktop>,
    app: AppHandle,
    window: WebviewWindow,
) -> Result<PrivateList> {
    if !state.private_available() {
        return Ok(PrivateList { rooms: Vec::new(), prompt: None });
    }
    let rooms = state
        .private
        .lock()
        .await
        .as_ref()
        .map_or_else(Vec::new, |lobby| lobby.list());
    let prompt = crate::private_runtime::prompt_window(&app, &state)
        .filter(|label| *label == window.label())
        .and_then(|_| rooms.iter().find(|room| room.phase == Phase::Invited))
        .map(|room| room.id);
    Ok(PrivateList { rooms, prompt })
}

#[tauri::command]
pub(crate) async fn private_view(
    state: State<'_, Desktop>,
    window: WebviewWindow,
    id: Uuid,
    after: u64,
) -> Result<PrivateView> {
    if window.label() != "main" {
        return Err(anyhow!("Open private messages in the main window").into());
    }
    Ok(state.lobby().await?.view(id, after)?)
}

#[tauri::command]
pub(crate) fn private_preview(window: WebviewWindow, enabled: bool) -> Result<()> {
    if window.label() != "main" {
        return Err(anyhow!("Open private messages in the main window").into());
    }
    #[cfg(windows)]
    crate::windows_shell::set_private_preview(&window, enabled)?;
    #[cfg(not(windows))]
    let _ = enabled;
    Ok(())
}

#[tauri::command]
pub(crate) async fn private_mark_read(
    state: State<'_, Desktop>,
    window: WebviewWindow,
    id: Uuid,
    connection: Uuid,
    through: u64,
) -> Result<bool> {
    if window.label() == "main" && window.is_focused().unwrap_or(false) {
        return Ok(state.lobby().await?.mark_read(id, connection, through));
    }
    Ok(false)
}

#[tauri::command]
pub(crate) async fn private_respond(
    state: State<'_, Desktop>,
    app: AppHandle,
    _window: WebviewWindow,
    id: Uuid,
    accept: bool,
) -> Result<()> {
    let lobby = state.lobby().await?;
    let response = lobby.respond(id, accept)?;
    if accept && response.applied && let Some(_main) = app.get_webview_window("main") {
        let active = state.private.lock().await;
        if !active.as_ref().is_some_and(|active| Arc::ptr_eq(active, &lobby)) {
            return Ok(());
        }
        if let Some(conversation) = response.conversation {
            crate::ai::suspend_conversation(&app, conversation);
        }
        #[cfg(not(full_client))]
        state.ai.lock().expect("AI state").clear_pending_views();
        let _ = app.emit_to(
            "main",
            "private-invitation-accepted",
            serde_json::json!({ "id": id, "conversation": response.conversation }),
        );
        #[cfg(desktop)]
        if _window.label() == crate::private_runtime::INVITATION {
            let _ = _main.unminimize();
            let _ = _main.set_focus();
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn private_send(state: State<'_, Desktop>, id: Uuid, text: String) -> Result<()> {
    Ok(state.lobby().await?.send(id, text)?)
}

#[tauri::command]
pub(crate) async fn private_end(state: State<'_, Desktop>, id: Uuid) -> Result<()> {
    if let Some(lobby) = state.private.lock().await.as_ref() {
        lobby.end(id);
    } else {
        state.dismissed_rooms.record(id);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn private_qr(state: State<'_, Desktop>, id: Uuid) -> Result<PrivateCode> {
    Ok(state.lobby().await?.code(id)?)
}

#[tauri::command]
pub(crate) async fn private_scan(state: State<'_, Desktop>, code: PrivateCode) -> Result<Uuid> {
    let id = state.lobby().await?.scan(code).await?;
    state.ai.lock().expect("AI state").clear_pending_views();
    Ok(id)
}

#[tauri::command]
pub(crate) fn set_private_quiet(
    app: AppHandle,
    state: State<'_, Desktop>,
    quiet: bool,
) -> Result<()> {
    state.update_preferences(|preferences| preferences.private_quiet = quiet)?;
    let _ = app.emit_to("main", "zibblu-private-quiet", quiet);
    Ok(())
}

#[tauri::command]
pub(crate) async fn group_invite(
    state: State<'_, Desktop>,
    conversation: Uuid,
) -> Result<GroupInvite> {
    Ok(state
        .client()
        .await?
        .issue_group_invite(conversation)
        .await?)
}

#[tauri::command]
pub(crate) async fn group_preview(
    state: State<'_, Desktop>,
    code: Uuid,
) -> Result<GroupInvitePreview> {
    Ok(state.client().await?.preview_group_invite(code).await?)
}

#[tauri::command]
pub(crate) async fn group_join(state: State<'_, Desktop>, code: Uuid) -> Result<Uuid> {
    Ok(state.client().await?.join_group_invite(code).await?)
}

#[tauri::command]
pub(crate) async fn offer_clipboard_files(
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> Result<Option<DropOffer>> {
    #[cfg(windows)]
    {
        let session = state.session.lock().await;
        session.as_ref().context("Sign in to continue")?;
        let paths = crate::clipboard::read_files(&window).await?;
        return Ok((!paths.is_empty()).then(|| state.offer_attachments(paths)));
    }
    #[cfg(not(windows))]
    {
        let _ = (window, state);
        Ok(None)
    }
}

#[tauri::command]
pub(crate) fn cancel_attachment_offer(state: State<'_, Desktop>, ticket: Uuid) {
    let mut offer = state.attachment_offer.lock().expect("attachment offer");
    if offer.as_ref().is_some_and(|(id, _)| *id == ticket) {
        *offer = None;
    }
}

#[tauri::command]
pub(crate) async fn share(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    conversation: Uuid,
    source: ShareSource,
) -> Result<()> {
    let client = state.client().await?;
    let paths = match source {
        ShareSource::Dropped { ticket } => {
            let mut offer = state.attachment_offer.lock().expect("attachment offer");
            if offer.as_ref().is_none_or(|(id, _)| *id != ticket) {
                return Err(anyhow!("Paste or drop the attachments again to share them").into());
            }
            offer.take().expect("matching attachment offer").1
        }
        source => tauri::async_runtime::spawn_blocking(move || {
            let dialog = window.dialog().file();
            #[cfg(desktop)]
            let dialog = dialog.set_parent(&window);
            let chosen = match source {
                ShareSource::File => dialog.set_title("Share a file").blocking_pick_file(),
                #[cfg(desktop)]
                ShareSource::Folder => dialog.set_title("Share a folder").blocking_pick_folder(),
                #[cfg(mobile)]
                ShareSource::Folder => anyhow::bail!("Choose a file or ZIP archive on iOS."),
                ShareSource::Dropped { .. } => unreachable!(),
            };
            Ok::<_, anyhow::Error>(chosen.map(|path| path.into_path()).transpose()?)
        })
        .await
        .context("File picker was interrupted")?
        .context("Choose a local file or folder")?.into_iter().collect(),
    };
    let mut failures = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Err(error) = client.queue_upload(conversation, path).await {
            failures.push(format!("{name}: {error}"));
        }
    }
    if !failures.is_empty() {
        return Err(anyhow!(failures.join("\n")).into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn save_attachment(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<Option<Transfer>> {
    let viewer = window.label() == crate::image_viewer::LABEL;
    let client = if viewer {
        crate::image_viewer::authorize(&state, id).await?
    } else {
        state.client().await?
    };
    let message = client.preview_attachment(id).await?;
    if !viewer
        && !crate::chat_window::window_allows_conversation(window.label(), message.conversation_id)
    {
        return Err(anyhow!("This attachment is unavailable").into());
    }
    let attachment = message
        .attachment
        .as_ref()
        .filter(|file| file.id == id && file.is_valid())
        .context("Invalid attachment")?;
    #[cfg(mobile)]
    {
        view_or_download(
            &window,
            &state,
            client,
            &message,
            attachment,
            FileAction::Share,
        )
        .await
    }
    #[cfg(desktop)]
    {
        let app = window.app_handle().clone();
        let filename = attachment.name.clone();
        let title = if state.app_language() == Some(AppLanguage::SimplifiedChinese) {
            "另存为"
        } else {
            "Save As"
        };
        let path = tauri::async_runtime::spawn_blocking(move || {
            window
                .dialog()
                .file()
                .set_parent(&window)
                .set_title(title)
                .set_file_name(&filename)
                .blocking_save_file()
                .map(|path| path.into_path())
                .transpose()
        })
        .await
        .context("Save dialog was interrupted")?
        .context("Choose a local save location")?;
        match path {
            Some(path) => {
                if viewer {
                    let current = crate::image_viewer::authorize(&state, id).await?;
                    if app.get_webview_window(crate::image_viewer::LABEL).is_none()
                        || !Arc::ptr_eq(&current, &client)
                    {
                        return Err(anyhow!("The image viewer has closed").into());
                    }
                }
                if !state.is_current(&client).await {
                    return Err(anyhow!("The session has ended").into());
                }
                let current = client.preview_attachment(id).await?;
                if current.conversation_id != message.conversation_id
                    || current.seq != message.seq
                    || current.attachment.as_ref() != Some(attachment)
                {
                    return Err(anyhow!("This attachment is unavailable").into());
                }
                crate::attachment_open::check_export_location(&path, state.data_dir())?;
                #[cfg(windows)]
                let transfer = client.queue_windows_save(id, path).await?;
                #[cfg(not(windows))]
                let transfer = client.queue_download(id, path).await?;
                Ok(Some(transfer))
            }
            None => Ok(None),
        }
    }
}

#[cfg(target_os = "android")]
fn verify_saved_file(path: &Path, attachment: &zibblu_core::Attachment) -> anyhow::Result<std::fs::File> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "The saved attachment is unavailable.");
    let mut hash = Sha256::new();
    let size = std::io::copy(&mut (&mut file).take(attachment.size + 1), &mut hash)?;
    ensure!(
        size == attachment.size && format!("{:x}", hash.finalize()) == attachment.sha256,
        "The saved file no longer matches this attachment."
    );
    file.rewind()?;
    Ok(file)
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn export_saved_attachment(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<()> {
    if window.label() != "main" {
        return Err(anyhow!("Export the attachment from the main window").into());
    }
    let client = state.client().await?;
    let message = client.preview_attachment(id).await?;
    let attachment = message
        .attachment
        .clone()
        .filter(|file| file.id == id && file.is_valid())
        .context("Invalid attachment")?;
    let path = client
        .verified_attachment_path(id)
        .await?
        .context("The saved attachment is unavailable.")?;
    let app = window.app_handle().clone();
    let selection = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<_> {
        let file = verify_saved_file(&path, &attachment)?;
        Ok(window
            .dialog()
            .file()
            .set_file_name(&attachment.name)
            .blocking_save_file()
            .map(|path| (path, file)))
    })
    .await
    .context("Save dialog was interrupted")??;
    if let Some((destination, source)) = selection {
        let current = client.preview_attachment(id).await.is_ok_and(|row| {
            row.conversation_id == message.conversation_id
                && row.seq == message.seq
                && row.attachment == message.attachment
        }) && state.is_current(&client).await;
        tauri::async_runtime::spawn_blocking(move || {
            crate::android::export_file(&app, destination, current.then_some(source))
        })
        .await
        .context("File export was interrupted")??;
    }
    Ok(())
}

// Resolve only a verified attachment for the invoking chat. The WebView cannot
// supply a filesystem path or request a download through this command.
#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn reveal_saved_attachment(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<()> {
    let client = state.client().await?;
    let message = client.preview_attachment(id).await?;
    if !crate::chat_window::window_allows_conversation(window.label(), message.conversation_id) {
        return Err(anyhow!("This attachment is unavailable").into());
    }
    let file = message.attachment.as_ref().filter(|a| a.id == id && a.is_valid())
        .context("Invalid attachment")?;
    // Deliberately ignore prior Save As paths. Reveal the same named,
    // read-only copy as Open, never the hash-named managed store.
    view_or_download(&window, &state, client, &message, file, FileAction::Reveal).await?;
    Ok(())
}

// A cache miss only queues the download. Launching a viewer always takes a separate action.
#[tauri::command]
pub(crate) async fn open_saved_attachment(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<bool> {
    let client = state.client().await?;
    let message = client.preview_attachment(id).await?;
    if !crate::chat_window::window_allows_conversation(window.label(), message.conversation_id) {
        return Err(anyhow!("This attachment is unavailable").into());
    }
    let file = message
        .attachment
        .as_ref()
        .filter(|a| a.id == id && a.is_valid())
        .context("Invalid attachment")?;
    #[cfg(desktop)]
    if !crate::attachment_open::can_view(&file.name) {
        save_attachment(window, state, id).await?;
        return Ok(false);
    }
    Ok(
        view_or_download(&window, &state, client, &message, file, FileAction::Open)
            .await?
            .is_none(),
    )
}

#[derive(Clone, Copy)]
enum FileAction {
    Open,
    #[cfg(desktop)]
    Reveal,
    #[cfg(mobile)]
    Share,
}

#[tauri::command]
pub(crate) async fn open_ai_prompt_file(
    window: WebviewWindow, state: State<'_, Desktop>, conversation: Uuid, prompt: Uuid, file: Uuid,
) -> Result<()> {
    if !crate::chat_window::window_allows_conversation(window.label(), conversation) {
        return Err(anyhow!("This attachment is unavailable").into());
    }
    let _history = state.ai_history.lock().await;
    let _handoff = state.file_handoff.lock().await;
    let client = state.client().await?;
    crate::ai::ensure_available(&state, &client, conversation, conversation).await?;
    let (attachment, source) = client.ai_prompt_file(conversation, prompt, file).await?;
    view_file_copy(&window, &state, client, &attachment, source,
        ViewedFile::Prompt(conversation, prompt, file), FileAction::Open).await
}

async fn view_or_download(
    window: &WebviewWindow,
    state: &Desktop,
    client: Arc<Client>,
    origin: &Message,
    file: &zibblu_core::Attachment,
    action: FileAction,
) -> Result<Option<Transfer>> {
    // Receiving apps can read a shared URI after the system chooser has returned.
    // Serialize handoff so a second tap can safely reuse the same verified path.
    let _handoff = state.file_handoff.lock().await;
    let id = file.id;
    let Some(source) = client.verified_attachment_path(id).await? else {
        #[cfg(desktop)]
        if matches!(action, FileAction::Reveal) {
            return Err(anyhow!("The local file is no longer available.").into());
        }
        return Ok(Some(client.queue_managed_download(id).await?));
    };
    view_file_copy(window, state, client, file, source,
        ViewedFile::Message(origin.conversation_id, origin.seq), action).await?;
    Ok(None)
}

async fn view_file_copy(
    window: &WebviewWindow, state: &Desktop, client: Arc<Client>, file: &zibblu_core::Attachment,
    source: PathBuf, key: ViewedFile, action: FileAction,
) -> Result<()> {
    #[cfg(desktop)]
    let temp = std::env::temp_dir();
    #[cfg(mobile)]
    let temp = window
        .path()
        .app_cache_dir()
        .context("Could not prepare the app's download folder")?
        .join("file-views");
    let previous = state
        .open_files
        .lock()
        .expect("open copies")
        .get(&key)
        .cloned();
    let expected = file.clone();
    let (copy, reused) = tauri::async_runtime::spawn_blocking(move || {
        if let Some(copy) = previous.filter(|view| view.reusable(&expected)) {
            return Ok((copy, true));
        }
        #[cfg(desktop)]
        if matches!(action, FileAction::Reveal) {
            return crate::attachment_open::ReadOnlyCopy::for_reveal(&source, &expected, &temp)
                .map(|copy| (Arc::new(copy), false));
        }
        crate::attachment_open::ReadOnlyCopy::create(&source, &expected, &temp)
            .map(|copy| (Arc::new(copy), false))
    })
    .await
    .context("Opening the saved attachment was interrupted")?
    .context(match key {
        ViewedFile::Message(..) => "Could not prepare a read-only copy. Try Save As.",
        ViewedFile::Prompt(..) => "This attachment is unavailable",
    })?;
    let conversation = match key {
        ViewedFile::Message(chat, seq) => {
            let message = client.preview_attachment(file.id).await?;
            if message.conversation_id != chat || message.seq != seq || message.attachment.as_ref() != Some(file) {
                return Err(anyhow!("This attachment is unavailable").into());
            }
            chat
        }
        ViewedFile::Prompt(chat, ..) => {
            // The caller holds ai_history until handoff. Recheck a private transition after copying.
            crate::ai::ensure_available(state, &client, chat, chat).await?;
            chat
        }
    };
    if !crate::chat_window::window_allows_conversation(window.label(), conversation)
        || window.get_webview_window(window.label()).is_none()
    {
        return Err(anyhow!("This attachment is unavailable").into());
    }
    {
        let session = state.session.lock().await;
        if !session
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &client))
        {
            return Err(anyhow!("The session has ended").into());
        }
        let mut opened = state.open_files.lock().expect("open copies");
        if reused {
            if !opened
                .get(&key)
                .is_some_and(|entry| Arc::ptr_eq(entry, &copy))
            {
                return Err(anyhow!("This attachment is unavailable").into());
            }
        } else {
            opened.insert(key, copy.clone());
        }
    }
    let handle = window.clone();
    let shown = copy.clone();
    let result = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<()> {
        let path = shown.path();
        #[cfg(desktop)]
        if matches!(action, FileAction::Reveal) {
            return tauri_plugin_opener::reveal_item_in_dir(path)
                .context("Could not show the file in its folder.");
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::UI::{
                Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL,
            };
            let owner = handle.hwnd()?.0;
            let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let opened = unsafe {
                ShellExecuteW(
                    owner as _,
                    windows_sys::w!("open"),
                    path.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                )
            };
            ensure!(
                opened as isize > 32,
                "Windows could not open the saved file. Check the default app and file permissions."
            );
        }
        #[cfg(all(desktop, not(windows)))]
        {
            use tauri_plugin_opener::OpenerExt;
            handle.opener().open_path(
                path.to_str().context("Invalid attachment path")?,
                None::<&str>,
            )?;
        }
        #[cfg(target_os = "android")]
        match action {
            FileAction::Open => crate::android::open_file(handle.app_handle(), path)?,
            FileAction::Share => crate::android::share_file(handle.app_handle(), path)?,
        }
        #[cfg(target_os = "ios")]
        {
            let _ = handle;
            match action {
                FileAction::Open => crate::ios::open_file(path)?,
                FileAction::Share => crate::ios::share_file(path)?,
            }
        }
        Ok(())
    })
    .await
    .context("Opening the saved attachment was interrupted")
    .and_then(|result| result);
    if result.is_err() && !reused {
        state
            .open_files
            .lock()
            .expect("open copies")
            .retain(|_, current| !Arc::ptr_eq(&copy, current));
    }
    result?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn transfers(app: AppHandle, state: State<'_, Desktop>) -> Result<Vec<Transfer>> {
    let client = state.client().await?;
    let jobs = client.transfers_for_ui().await?;
    // A cache-only download can finish between two polls, including while offline.
    let session = state.session.lock().await;
    if !session
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, &client))
    {
        return Err(anyhow!("The session has ended").into());
    }
    state.publish_history_revision(&app, client.history_revision());
    Ok(jobs)
}

#[tauri::command]
pub(crate) async fn pause_transfer(
    state: State<'_, Desktop>,
    id: Uuid,
    direction: Direction,
) -> Result<()> {
    Ok(state.client().await?.pause(id, direction).await?)
}

#[tauri::command]
pub(crate) async fn resume_transfer(
    state: State<'_, Desktop>,
    id: Uuid,
    direction: Direction,
) -> Result<Transfer> {
    Ok(state.client().await?.resume(id, direction).await?)
}

#[tauri::command]
pub(crate) async fn discard_transfer(
    state: State<'_, Desktop>,
    id: Uuid,
    direction: Direction,
) -> Result<()> {
    Ok(state.client().await?.discard(id, direction).await?)
}

#[tauri::command]
pub(crate) async fn clear_cache(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> Result<zibblu_core::CacheCleanupReport> {
    if !matches!(window.label(), "main" | "settings") {
        return Err(anyhow!("Clear cache from the main window").into());
    }
    let report = state.client().await?.clear_cache().await?;
    state.clear_open_files();
    let _ = app.emit("zibblu-chat-changed", ());
    Ok(report)
}

#[tauri::command]
pub(crate) async fn storage_stats(
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> Result<DesktopStorageStats> {
    if !matches!(window.label(), "main" | "settings") {
        return Err(anyhow!("Check storage usage from the main window").into());
    }
    let client = state.client().await?;
    let app_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let usage = client.storage_stats(app_dir.as_deref()).await?;
    #[cfg(windows)]
    let volumes = crate::windows_shell::storage_volumes([
        (app_dir.as_deref(), usage.app_bytes),
        (Some(client.profile_dir()), usage.total_bytes.saturating_sub(usage.app_bytes)),
    ]);
    Ok(DesktopStorageStats {
        usage,
        #[cfg(windows)]
        volumes,
    })
}

#[derive(Serialize)]
pub(crate) struct DesktopStorageStats {
    #[serde(flatten)]
    usage: StorageStats,
    #[cfg(windows)]
    volumes: Vec<crate::windows_shell::StorageVolume>,
}
