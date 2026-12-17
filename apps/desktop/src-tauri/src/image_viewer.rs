use crate::commands::{Desktop, Result as CommandResult};
use crate::media;
use anyhow::{Context, Result, ensure};
#[cfg(desktop)]
use image::{ImageDecoder, metadata::Orientation};
use serde::{Deserialize, Serialize};
#[cfg(desktop)]
use std::io::Cursor;
use std::sync::{Arc, Weak};
#[cfg(desktop)]
use tauri::{LogicalSize, Manager, PhysicalPosition, PhysicalSize};
use tauri::{AppHandle, Emitter, State, WebviewWindow, ipc::InvokeBody};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;
use zibblu_core::{
    Attachment, Client, ConversationRequest, Direction, Directory, FileFilter, ForwardRequest,
    ForwardTarget, MAX_PASTED_IMAGE_BYTES, MediaVariant, Message, OriginalDownloadStatus, Transfer,
    ViewerForwardItem,
};

pub(crate) const LABEL: &str = "image-viewer";

#[cfg(desktop)]
pub(crate) fn release_closed_viewer(app: &AppHandle) {
    let desktop = app.state::<Desktop>();
    let scope = desktop.image_scope.write().expect("image scope").take();
    if let Some(scope) = scope.filter(|scope| !scope.draft) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let desktop = app.state::<Desktop>();
            desktop.video_exports.cancel_for_generation(scope.generation).await;
            if let Ok(client) = scope.client(&desktop).await {
                let _ = client.cancel_original_video_download(scope.id).await;
            }
        });
    }
}

pub(crate) fn close_deleted(app: &tauri::AppHandle, state: &Desktop, conversation: Uuid, seq: Option<i64>, include_drafts: bool) {
    #[cfg(desktop)]
    {
        let mut scope = state.image_scope.write().expect("image scope");
        let close_id = scope
            .as_ref()
            .filter(|selection| {
                selection.conversation == conversation
                    && (!selection.draft || include_drafts)
                    && seq.is_none_or(|seq| selection.seq == seq)
            })
            .map(|selection| (selection.id, selection.generation, selection.draft));
        if let Some((att_id, generation, is_draft)) = close_id {
            scope.take();
            drop(scope);
            if !is_draft {
                let app_handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let desktop = app_handle.state::<Desktop>();
                    desktop.video_exports.cancel_for_generation(generation).await;
                    if let Ok(client) = desktop.client().await {
                        let _ = client.cancel_original_video_download(att_id).await;
                    }
                });
            }
            if let Some(viewer) = app.get_webview_window(LABEL) {
                let _ = viewer.close();
            }
        }
    }
    #[cfg(not(desktop))]
    let _ = (app, state, conversation, seq, include_drafts);
}

pub(crate) fn close_recalled(app: &tauri::AppHandle, state: &Desktop, recalled: &[i64], deleted: &[i64]) {
    #[cfg(desktop)]
    {
        if recalled.is_empty() && deleted.is_empty() {
            return;
        }
        let mut scope = state.image_scope.write().expect("image scope");
        let close_id = scope
            .as_ref()
            .filter(|selection| {
                !selection.draft && (recalled.contains(&selection.seq) || deleted.contains(&selection.seq))
            })
            .map(|selection| (selection.id, selection.generation));
        if let Some((att_id, generation)) = close_id {
            scope.take();
            drop(scope);
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let desktop = app_handle.state::<Desktop>();
                desktop.video_exports.cancel_for_generation(generation).await;
                if let Ok(client) = desktop.client().await {
                    let _ = client.cancel_original_video_download(att_id).await;
                }
            });
            if let Some(viewer) = app.get_webview_window(LABEL) {
                let _ = viewer.close();
            }
        }
    }
    #[cfg(not(desktop))]
    let _ = (app, state, recalled, deleted);
}
#[cfg(any(desktop, test))]
// Full-size controls, group and column gaps, split button, and clearance beside each caption area.
const MIN_VIEWER_WIDTH: f64 = 560.0;

#[derive(Clone)]
pub(crate) struct ImageScope {
    generation: Uuid,
    client: Weak<Client>,
    conversation: Uuid,
    seq: i64,
    id: Uuid,
    draft: bool,
    #[cfg(desktop)]
    incoming: Option<Arc<MediaSwitch>>,
}

// Keep the requested target on the native side until the current editor is
// ready. The webview can resolve a single opaque request, never pick a path.
#[cfg(desktop)]
struct MediaSwitch {
    target: ImageScope,
    dimensions: Option<(u32, u32)>,
    source_origin: Option<Uuid>,
}

#[cfg(desktop)]
impl ImageScope {
    fn queue_switch(&mut self, change: MediaSwitch) -> bool {
        let target = &change.target;
        if self.incoming.is_some()
            || self.id == target.id && self.draft == target.draft
                && self.conversation == target.conversation && self.seq == target.seq
                && self.client.ptr_eq(&target.client)
        {
            return false;
        }
        self.incoming = Some(Arc::new(change));
        true
    }

    fn take_switch(&mut self, request: Uuid) -> Option<Arc<MediaSwitch>> {
        self.incoming.take_if(|next| next.target.generation == request)
    }
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn viewer_answer_switch(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    request: Uuid,
    accept: bool,
) -> CommandResult<bool> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let mut layout = state.image_window.lock().await;
    let (generation, change) = {
        let mut active = state.image_scope.write().expect("image scope");
        let Some(previous) = active.as_mut().filter(|scope| scope.id == id) else {
            return Ok(false);
        };
        let Some(change) = previous.take_switch(request) else { return Ok(false); };
        (previous.generation, change)
    };
    if !accept {
        return Ok(false);
    }

    // Recheck both access and the original AI source, even if the chat was
    // still visible when the user first requested this item.
    let next = &change.target;
    let client = next.client(&state).await?;
    if next.draft {
        let (conversation, _) = state.drafts.draft_image_entry(&client, next.id)?;
        require(conversation == next.conversation, "This draft image is no longer available")?;
    } else {
        next.image(&client).await?;
        if let Some(origin) = change.source_origin {
            crate::ai::ensure_available(&state, &client, origin, next.conversation).await?;
        }
    }
    require(state.is_current(&client).await, "The session has ended")?;
    {
        let mut active = state.image_scope.write().expect("image scope");
        let Some(previous) = active.as_ref().filter(|scope| scope.generation == generation
            && scope.client.ptr_eq(&next.client)) else { return Ok(false); };
        debug_assert_eq!(previous.id, id);
        *active = Some(next.clone());
    }
    *layout = None;
    state.video_exports.cancel_for_generation(generation).await;
    // The change is already committed. A window manager refusing to resize
    // must not cause a second switch or leave the previous canvas on screen.
    let _ = fit_open_window(&window, change.dimensions);
    Ok(true)
}

fn viewer_generation(state: &Desktop, id: Uuid) -> Result<Uuid> {
    state.image_scope.read().expect("image scope").as_ref().filter(|scope| scope.id == id)
        .map(|scope| scope.generation).context("The media viewer has closed")
}

impl ImageScope {
    async fn client(&self, state: &Desktop) -> Result<Arc<Client>> {
        let client = self.client.upgrade().context("The session has ended")?;
        ensure!(state.is_current(&client).await, "The session has ended");
        Ok(client)
    }

    pub(crate) fn allows_media_file(file: &Attachment) -> bool {
        let Some(mime) = file.preview_mime() else {
            return false;
        };
        if mime.starts_with("image/") {
            return file.size <= zibblu_core::MAX_PASTED_IMAGE_BYTES as u64;
        }
        mime.starts_with("video/")
    }

    fn allows(&self, message: &Message, cutoff: i64, now: i64) -> bool {
        message.conversation_id == self.conversation
            && message.seq > cutoff
            && !message.recalled
            && (message.local_file
                || message.expires_at.is_none_or(|end| end > now) && message.expired.is_none())
            && message.attachment.as_ref().is_some_and(Self::allows_media_file)
    }

    async fn allows_async(&self, client: &Client, message: &Message, cutoff: i64, now: i64) -> bool {
        if self.allows(message, cutoff, now) {
            return true;
        }
        if message.conversation_id != self.conversation || message.seq <= cutoff || message.recalled {
            return false;
        }
        let Some(ref file) = message.attachment else {
            return false;
        };
        if !Self::allows_media_file(file) {
            return false;
        }
        let variant = if file.preview_mime().is_some_and(|m| m.starts_with("video/")) {
            MediaVariant::VideoPreview
        } else {
            MediaVariant::ImageOriginal
        };
        client
            .has_cached_media_variant(message.conversation_id, message.seq, Some(file.id), variant, &file.sha256)
            .await
            .unwrap_or(false)
    }

    async fn cutoff(&self, client: &Client) -> Result<i64> {
        Ok(client
            .directory()
            .await?
            .conversations
            .into_iter()
            .find(|chat| chat.id == self.conversation)
            .context("This conversation is no longer available")?
            .joined_after
            .unwrap_or(0))
    }

    async fn image(&self, client: &Client) -> Result<Message> {
        let message = client.attachment(self.id).await?;
        let cutoff = self.cutoff(client).await?;
        ensure!(
            message.seq == self.seq
                && self.allows_async(client, &message, cutoff, client.server_now()).await,
            "This media has expired or is no longer available"
        );
        Ok(message)
    }

    async fn neighbor(
        &self,
        client: &Client,
        forward: bool,
        cutoff: i64,
    ) -> Result<Option<Message>> {
        let mut cursor = self.seq;
        loop {
            let page = client
                .files(
                    FileFilter {
                        conversation_id: Some(self.conversation),
                        oldest_first: forward,
                        ..Default::default()
                    },
                    Some(cursor),
                )
                .await?;
            let now = client.server_now();
            for message in &page.items {
                if self.allows_async(client, message, cutoff, now).await {
                    return Ok(Some(message.clone()));
                }
            }
            match page.items.last() {
                Some(last) if page.has_more && last.seq != cursor => cursor = last.seq,
                _ => return Ok(None),
            }
        }
    }
}

fn require(condition: bool, message: &str) -> Result<()> {
    ensure!(condition, "{message}");
    Ok(())
}

fn scope(state: &Desktop) -> Result<ImageScope> {
    state
        .image_scope
        .read()
        .expect("image scope")
        .clone()
        .context("Open an image from chat")
}

pub(crate) async fn authorize(state: &Desktop, id: Uuid) -> Result<Arc<Client>> {
    let selection = scope(state)?;
    ensure!(!selection.draft && selection.id == id, "This image is outside the viewer");
    let client = selection.client(state).await?;
    selection.image(&client).await?;
    let selected = scope(state)?;
    ensure!(
        !selected.draft && selected.id == id && selected.generation == selection.generation && selected.client.ptr_eq(&selection.client),
        "The selected image changed"
    );
    Ok(client)
}

pub(crate) async fn authorize_draft(state: &Desktop, id: Uuid) -> Result<Arc<Client>> {
    let selection = scope(state)?;
    ensure!(selection.draft && selection.id == id, "This image is outside the viewer");
    let client = selection.client(state).await?;
    let (conversation, _) = state.drafts.draft_image_entry(&client, id)?;
    ensure!(conversation == selection.conversation, "This image is outside the viewer");
    let selected = scope(state)?;
    ensure!(
        selected.draft && selected.id == id && selected.generation == selection.generation && selected.client.ptr_eq(&selection.client),
        "The selected image changed"
    );
    Ok(client)
}

#[tauri::command]
pub(crate) async fn open_draft_image_viewer(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<()> {
    #[cfg(desktop)]
    {
        require(
            crate::chat_window::is_chat_or_main_window(window.label()),
            "Open an image from chat",
        )?;
        let _opening = state.image_window.lock().await;
        let client = state.client().await?;
        let (conversation, _) = state.drafts.draft_image_entry(&client, id)?;
        require(
            crate::chat_window::window_allows_conversation(window.label(), conversation),
            "Open this draft image from its own chat window",
        )?;
        let (_, bytes) = state.drafts.preview_image(&client, id, false).await?;
        let dimensions = bytes_dimensions(bytes).await;
        require(state.is_current(&client).await, "The session has ended")?;
        let (latest_conv, _) = state.drafts.draft_image_entry(&client, id)?;
        require(latest_conv == conversation, "This draft image is no longer available")?;
        let scope = ImageScope {
            generation: Uuid::new_v4(),
            client: Arc::downgrade(&client),
            conversation,
            seq: 0,
            id,
            draft: true,
            incoming: None,
        };
        open_or_reuse_viewer(&window, &state, &client, scope, dimensions, None).await
    }
    #[cfg(not(desktop))]
    {
        let _ = (window, state, id);
        Err(anyhow::anyhow!("Open the preview from the current chat").into())
    }
}

#[tauri::command]
pub(crate) async fn open_image_viewer(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<()> {
    #[cfg(desktop)]
    {
        require(
            crate::chat_window::is_chat_or_main_window(window.label()),
            "Open an image from chat",
        )?;
        let client = state.client().await?;
        let message = client.attachment(id).await?;
        open_chat_media(&window, &state, &client, &message, None).await
    }
    #[cfg(not(desktop))]
    {
        let _ = (window, state, id);
        Err(anyhow::anyhow!("Open the preview from the current chat").into())
    }
}

#[cfg(desktop)]
pub(crate) async fn open_chat_media(
    window: &WebviewWindow, state: &Desktop, client: &Arc<Client>, message: &Message,
    source_origin: Option<Uuid>,
) -> CommandResult<()> {
    require(
        crate::chat_window::window_allows_conversation(window.label(), message.conversation_id),
        "Open this attachment from its own chat window",
    )?;
    let _opening = state.image_window.lock().await;
    let scope = ImageScope {
        generation: Uuid::new_v4(),
        client: Arc::downgrade(client),
        conversation: message.conversation_id,
        seq: message.seq,
        id: message.attachment.as_ref().context("Missing image")?.id,
        draft: false,
        incoming: None,
    };
    let file = scope.image(client).await?.attachment.context("Missing image")?;
    let dimensions = image_dimensions(client, message.conversation_id, message.seq, file).await;
    require(state.is_current(client).await, "The session has ended")?;
    scope.image(client).await?;
    if let Some(origin) = source_origin {
        crate::ai::ensure_available(state, client, origin, message.conversation_id).await?;
    }
    open_or_reuse_viewer(window, state, client, scope, dimensions, source_origin).await
}

#[cfg(desktop)]
async fn open_or_reuse_viewer(
    window: &WebviewWindow,
    state: &Desktop,
    client: &Arc<Client>,
    scope: ImageScope,
    dimensions: Option<(u32, u32)>,
    source_origin: Option<Uuid>,
) -> CommandResult<()> {
    let app = window.app_handle();
    if let Some(viewer) = app.get_webview_window(LABEL) {
        let queued = {
            let mut current = state.image_scope.write().expect("image scope");
            let active = current.as_mut()
                .filter(|old| old.client.ptr_eq(&scope.client))
                .context("The media viewer has closed")?;
            active.queue_switch(MediaSwitch { target: scope, dimensions, source_origin })
        };
        if queued {
            // The normal selection refresh also sees the pending request if
            // the viewer is still booting and hasn't mounted its listener.
            let _ = viewer.emit_to(LABEL, "media-open-requested", ());
        }
        viewer.unminimize().map_err(anyhow::Error::from)?;
        viewer.set_focus().map_err(anyhow::Error::from)?;
        return Ok(());
    }
    let monitor = window
        .current_monitor()
        .map_err(anyhow::Error::from)?
        .or(window.primary_monitor().map_err(anyhow::Error::from)?)
        .context("No display is available")?;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let work = area.size.to_logical::<f64>(scale);
    let (width, height) = initial_size(dimensions, work.width, work.height);
    *state.image_scope.write().expect("image scope") = Some(scope);
    let viewer =
        tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("index.html".into()))
            .title("Image viewer")
            .on_navigation(crate::local_navigation)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .general_autofill_enabled(false)
            .data_directory(state.webview_directory())
            .decorations(!cfg!(windows))
            .inner_size(width, height)
            .min_inner_size(MIN_VIEWER_WIDTH.min(width), 176.0_f64.min(height))
            .visible(false)
            .build()
            .map_err(anyhow::Error::from)?;
    let position = PhysicalPosition::new(area.position.x, area.position.y);
    let result = (|| {
        viewer.set_position(position)?;
        viewer.set_size(LogicalSize::new(width, height).to_physical::<u32>(scale))?;
        let outer = viewer.outer_size()?;
        let inner = viewer.inner_size()?;
        let limit = PhysicalSize::new(
            area.size
                .width
                .saturating_sub(outer.width.saturating_sub(inner.width)),
            area.size
                .height
                .saturating_sub(outer.height.saturating_sub(inner.height)),
        );
        if inner.width > limit.width || inner.height > limit.height {
            viewer.set_size(PhysicalSize::new(
                inner.width.min(limit.width),
                inner.height.min(limit.height),
            ))?;
        }
        let outer = viewer.outer_size()?;
        viewer.set_position(PhysicalPosition::new(
            position.x + (area.size.width.saturating_sub(outer.width) / 2) as i32,
            position.y + (area.size.height.saturating_sub(outer.height) / 2) as i32,
        ))?;
        viewer.show()?;
        viewer.set_focus()
    })();
    if let Err(error) = result {
        let _ = viewer.destroy();
        return Err(anyhow::Error::from(error).into());
    }
    // The account may have signed out while the native window was being created.
    if !state.is_current(client).await {
        let _ = viewer.destroy();
    }
    Ok(())
}

#[cfg(desktop)]
async fn bytes_dimensions(bytes: Vec<u8>) -> Option<(u32, u32)> {
    tauri::async_runtime::spawn_blocking(move || {
        let reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        Some(match decoder.orientation().ok()? {
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH => (height, width),
            _ => (width, height),
        })
    })
    .await
    .ok()
    .flatten()
}

#[cfg(desktop)]
async fn image_dimensions(
    client: &Client,
    conversation_id: Uuid,
    seq: i64,
    file: Attachment,
) -> Option<(u32, u32)> {
    if file.preview_mime().is_some_and(|mime| mime.starts_with("video/")) {
        if let Ok(Some((_, bytes))) = client
            .read_media_bytes(conversation_id, seq, Some(file.id), MediaVariant::VideoCover, &file.sha256)
            .await
            && let Some(dims) = bytes_dimensions(bytes).await
        {
            return Some(dims);
        }
        return Some((720, 440));
    }
    let (_, bytes) = media::image_preview(client, conversation_id, seq, file, false)
        .await
        .ok()?;
    bytes_dimensions(bytes).await
}

#[cfg(desktop)]
fn fit_open_window(viewer: &WebviewWindow, dimensions: Option<(u32, u32)>) -> Result<()> {
    let Some(dimensions) = dimensions else {
        return Ok(());
    };
    if viewer.is_maximized()? || viewer.is_fullscreen()? {
        return Ok(());
    }
    let Some(monitor) = viewer.current_monitor()?.or(viewer.primary_monitor()?) else {
        return Ok(());
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let work = area.size.to_logical::<f64>(scale);
    let (width, height) = initial_size(Some(dimensions), work.width, work.height);
    let desired = LogicalSize::new(width, height).to_physical::<u32>(scale);
    let inner = viewer.inner_size()?;
    let outer = viewer.outer_size()?;
    let position = viewer.outer_position()?;
    viewer.set_size(PhysicalSize::new(
        desired.width.min(
            area.size
                .width
                .saturating_sub(outer.width.saturating_sub(inner.width)),
        ),
        desired.height.min(
            area.size
                .height
                .saturating_sub(outer.height.saturating_sub(inner.height)),
        ),
    ))?;
    let fitted = viewer.outer_size()?;
    let x = position.x + (outer.width as i32 - fitted.width as i32) / 2;
    let y = position.y + (outer.height as i32 - fitted.height as i32) / 2;
    viewer.set_position(PhysicalPosition::new(
        x.clamp(
            area.position.x,
            area.position.x + area.size.width.saturating_sub(fitted.width) as i32,
        ),
        y.clamp(
            area.position.y,
            area.position.y + area.size.height.saturating_sub(fitted.height) as i32,
        ),
    ))?;
    Ok(())
}

/// Window bounds are read only from the OS. The webview can request the
/// editing layout, but can't set arbitrary screen coordinates or sizes.
#[cfg(desktop)]
pub(crate) struct EditorLayout {
    generation: Uuid,
    original: PhysicalSize<u32>,
    origin: PhysicalPosition<i32>,
    expanded: PhysicalSize<u32>,
    center: PhysicalPosition<i32>,
}

#[cfg(desktop)]
fn editor_size(inner: PhysicalSize<u32>, limit: PhysicalSize<u32>, scale: f64) -> PhysicalSize<u32> {
    let target = LogicalSize::new(1080.,720.).to_physical::<u32>(scale);
    PhysicalSize::new(
        target.width.min(limit.width).max(inner.width),
        target.height.min(limit.height).max(inner.height),
    )
}

#[cfg(desktop)]
fn switch_layout(viewer: &WebviewWindow, previous: &mut Option<EditorLayout>,
    generation: Uuid, editing: bool) -> Result<()> {
    if previous.as_ref().is_some_and(|layout| layout.generation != generation) {
        *previous = None;
    }
    if previous.is_some() == editing { return Ok(()); }
    if viewer.is_maximized()? || viewer.is_fullscreen()? || viewer.is_minimized()? {
        *previous = None;
        return Ok(());
    }
    let Some(monitor) = viewer.current_monitor()?.or(viewer.primary_monitor()?) else { return Ok(()); };
    let work = monitor.work_area();
    let inner = viewer.inner_size()?;
    let outer = viewer.outer_size()?;
    let position = viewer.outer_position()?;
    let limit = PhysicalSize::new(
        work.size.width.saturating_sub(outer.width.saturating_sub(inner.width)),
        work.size.height.saturating_sub(outer.height.saturating_sub(inner.height)),
    );
    if editing {
        let size = editor_size(inner,limit,monitor.scale_factor());
        if size == inner { return Ok(()); }
        viewer.set_size(size)?;
        let fitted = viewer.outer_size()?;
        viewer.set_position(PhysicalPosition::new(
            work.position.x + (work.size.width.saturating_sub(fitted.width)/2) as i32,
            work.position.y + (work.size.height.saturating_sub(fitted.height)/2) as i32,
        ))?;
        *previous = Some(EditorLayout { generation, original:inner, origin:position,
            expanded:viewer.inner_size()?, center:viewer.outer_position()? });
    } else if let Some(layout) = previous.take() {
        // A manual resize or move always wins over the automatic restore.
        if layout.expanded != inner || layout.center != position { return Ok(()); }
        viewer.set_size(PhysicalSize::new(
            layout.original.width.min(limit.width),
            layout.original.height.min(limit.height),
        ))?;
        let fitted = viewer.outer_size()?;
        viewer.set_position(PhysicalPosition::new(
            layout.origin.x.clamp(work.position.x, work.position.x + work.size.width.saturating_sub(fitted.width) as i32),
            layout.origin.y.clamp(work.position.y, work.position.y + work.size.height.saturating_sub(fitted.height) as i32),
        ))?;
    }
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn viewer_set_editing(window: WebviewWindow, state: State<'_, Desktop>,
    id: Uuid, editing: bool) -> CommandResult<()> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let mut layout = state.image_window.lock().await;
    let generation = viewer_generation(&state, id)?;
    switch_layout(&window, &mut layout, generation, editing)?;
    Ok(())
}

#[cfg(any(desktop, test))]
fn initial_size(dimensions: Option<(u32, u32)>, width: f64, height: f64) -> (f64, f64) {
    const CHROME_HEIGHT: f64 = 44.0;
    let (w, h) = dimensions.unwrap_or((416, 280));
    let (w, h) = (f64::from(w), f64::from(h));
    let factor = ((width * 0.9) / w)
        .min((height * 0.9 - CHROME_HEIGHT).max(1.0) / h)
        .min(dimensions.map_or(1.0, |_| (MIN_VIEWER_WIDTH / w.max(h)).max(1.0)));
    (
        (w * factor).max(MIN_VIEWER_WIDTH).min(width),
        (h * factor + CHROME_HEIGHT).max(176.0).min(height),
    )
}

#[derive(Serialize)]
pub(crate) struct ViewerVideoState {
    has_local_original: bool,
    has_local_preview: bool,
    has_local_cover: bool,
    original_size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_download: Option<OriginalDownloadStatus>,
}

#[derive(Serialize)]
pub(crate) struct ViewerSelection {
    #[cfg(desktop)]
    #[serde(skip_serializing_if = "Option::is_none")]
    switch_request: Option<Uuid>,
    conversation_id: Uuid,
    seq: i64,
    file: Attachment,
    media_kind: &'static str,
    previous: bool,
    next: bool,
    download: Option<Transfer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video: Option<ViewerVideoState>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    draft: bool,
}

#[tauri::command]
pub(crate) async fn image_viewer_selection(
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> CommandResult<ViewerSelection> {
    require(window.label() == LABEL, "Open the image viewer")?;
    let selection = scope(&state)?;
    let client = selection.client(&state).await?;
    if selection.draft {
        let (conversation, file) = state.drafts.draft_image_entry(&client, selection.id)?;
        require(conversation == selection.conversation, "This draft image is no longer available")?;
        let previous = state
            .drafts
            .draft_image_neighbor(&client, conversation, selection.id, false)
            .is_some();
        let next = state
            .drafts
            .draft_image_neighbor(&client, conversation, selection.id, true)
            .is_some();
        authorize_draft(&state, file.id).await?;
        return Ok(ViewerSelection {
            #[cfg(desktop)]
            switch_request: selection.incoming.as_ref().map(|change| change.target.generation),
            conversation_id: conversation,
            seq: 0,
            file,
            media_kind: "image",
            previous,
            next,
            download: None,
            video: None,
            draft: true,
        });
    }
    let message = selection.image(&client).await?;
    let file = message.attachment.context("Missing media")?;
    let cutoff = selection.cutoff(&client).await?;
    let (previous, next) = tokio::try_join!(
        selection.neighbor(&client, false, cutoff),
        selection.neighbor(&client, true, cutoff)
    )?;
    let download = client.transfers().await?.into_iter().find(|transfer| {
        transfer.direction == Direction::Download && transfer.attachment.id == file.id
    });
    let is_video = file.preview_mime().is_some_and(|mime| mime.starts_with("video/"));
    let video = if is_video {
        let (has_orig, has_prev, has_cov, dl) = tokio::join!(
            client.has_cached_media_variant(
                message.conversation_id,
                message.seq,
                Some(file.id),
                MediaVariant::VideoOriginal,
                &file.sha256,
            ),
            client.has_cached_media_variant(
                message.conversation_id,
                message.seq,
                Some(file.id),
                MediaVariant::VideoPreview,
                &file.sha256,
            ),
            client.has_cached_media_variant(
                message.conversation_id,
                message.seq,
                Some(file.id),
                MediaVariant::VideoCover,
                &file.sha256,
            ),
            client.original_video_download_status(file.id),
        );
        Some(ViewerVideoState {
            has_local_original: has_orig.unwrap_or(false),
            has_local_preview: has_prev.unwrap_or(false),
            has_local_cover: has_cov.unwrap_or(false),
            original_size: file.size,
            original_download: dl,
        })
    } else {
        None
    };
    authorize(&state, file.id).await?;
    Ok(ViewerSelection {
        #[cfg(desktop)]
        switch_request: selection.incoming.as_ref().map(|change| change.target.generation),
        conversation_id: message.conversation_id,
        seq: message.seq,
        file,
        media_kind: if is_video { "video" } else { "image" },
        previous: previous.is_some(),
        next: next.is_some(),
        download,
        video,
        draft: false,
    })
}

#[tauri::command]
pub(crate) async fn viewer_download_original_video(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<OriginalDownloadStatus> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let generation = viewer_generation(&state, id)?;
    let client = authorize(&state, id).await?;
    require(viewer_generation(&state, id)? == generation, "The media viewer has closed")?;
    let download = client.start_original_video_download(id).await?;
    if viewer_generation(&state, id).is_err() {
        let _ = client.cancel_original_video_download(id).await;
    }
    require(viewer_generation(&state, id)? == generation, "The media viewer has closed")?;
    Ok(download)
}

#[tauri::command]
pub(crate) async fn viewer_cancel_original_video(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<()> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let client = authorize(&state, id).await?;
    Ok(client.cancel_original_video_download(id).await?)
}

async fn verify_video_selection(state: &Desktop, id: Uuid, generation: Uuid, client: &Arc<Client>) -> Result<()> {
    let current = authorize(state, id).await?;
    ensure!(
        Arc::ptr_eq(client, &current) && viewer_generation(state, id)? == generation,
        "The media viewer has closed"
    );
    Ok(())
}

async fn authorize_video_original(
    state: &Desktop,
    id: Uuid,
) -> Result<(Arc<Client>, std::path::PathBuf, Uuid)> {
    let generation = viewer_generation(state, id)?;
    let client = authorize(state, id).await?;
    let message = client.attachment(id).await?;
    let file = message.attachment.context("Missing video")?;
    ensure!(
        file.preview_mime().is_some_and(|mime| mime.starts_with("video/")),
        "Only video attachments can be trimmed"
    );
    let path = client
        .local_video_original_path(message.conversation_id, message.seq, &file, true)
        .await?
        .context("Download and verify the original video before editing")?;
    verify_video_selection(state, id, generation, &client).await?;
    Ok((client, path, generation))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let combined = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((combined >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((combined >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((combined >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(combined & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[tauri::command]
pub(crate) async fn viewer_video_probe(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<crate::video_edit::VideoProbeInfo> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let (client, path, generation) = authorize_video_original(&state, id).await?;
    let bundled = state.video_exports.bundled_ffmpeg_dir();
    let info = crate::video_edit::probe_video(&path, bundled.as_deref()).await?;
    verify_video_selection(&state, id, generation, &client).await?;
    Ok(info)
}

#[tauri::command]
pub(crate) async fn viewer_video_thumbnails(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    count: Option<usize>,
) -> CommandResult<Vec<String>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let (client, path, generation) = authorize_video_original(&state, id).await?;
    let bundled = state.video_exports.bundled_ffmpeg_dir();
    let frames = crate::video_edit::extract_thumbnails(&path, count.unwrap_or(10), bundled.as_deref()).await?;
    verify_video_selection(&state, id, generation, &client).await?;
    Ok(frames
        .into_iter()
        .map(|bytes| format!("data:image/jpeg;base64,{}", encode_base64(&bytes)))
        .collect())
}

#[tauri::command]
pub(crate) async fn viewer_video_peaks(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<Vec<f32>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let (client, path, generation) = authorize_video_original(&state, id).await?;
    let bundled = state.video_exports.bundled_ffmpeg_dir();
    let peaks = crate::video_edit::audio_peaks(&path, bundled.as_deref()).await?;
    verify_video_selection(&state, id, generation, &client).await?;
    Ok(peaks)
}

#[tauri::command]
pub(crate) async fn viewer_start_video_export(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    plan: crate::video_edit::EditPlan,
    format: crate::video_edit::ExportFormat,
) -> CommandResult<crate::video_edit::VideoExportProgress> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let (client, path, generation) = authorize_video_original(&state, id).await?;
    let export = state
        .video_exports
        .start_export(crate::video_edit::ExportSource {
            attachment_id: id, generation, path: &path, media_root:client.media_root(), client: Some(client.as_ref()),
        }, plan, format)
        .await?;
    if viewer_generation(&state, id).ok() != Some(generation) {
        state.video_exports.cleanup_entry(export.export_id).await;
        return Err(anyhow::anyhow!("The media viewer has closed").into());
    }
    Ok(export)
}

#[tauri::command]
pub(crate) async fn viewer_video_export_status(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    export_id: Uuid,
) -> CommandResult<Option<crate::video_edit::VideoExportProgress>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let selection = scope(&state)?;
    Ok(state.video_exports.viewer_status(export_id, selection.id, selection.generation))
}

#[tauri::command]
pub(crate) async fn viewer_cancel_video_export(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    export_id: Uuid,
) -> CommandResult<Option<crate::video_edit::VideoExportProgress>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let selection = scope(&state)?;
    if state.video_exports.viewer_status(export_id, selection.id, selection.generation).is_none() {
        return Ok(None);
    }
    let status = state.video_exports.cancel(export_id).await;
    state.video_exports.cleanup_entry(export_id).await;
    Ok(status)
}

#[derive(Serialize)]
pub(crate) struct ViewerForwardTargets {
    own_id: Uuid,
    current_conversation_id: Uuid,
    directory: Directory,
}

#[derive(Clone, Serialize)]
struct ViewerMediaSentEvent {
    sent: usize,
    queued: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnnotatedSendMeta {
    source_id: Uuid,
    batch_id: Uuid,
    targets: Vec<ForwardTarget>,
    file_name: String,
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    ensure!(bytes.len() % 4 == 0, "Invalid metadata encoding");
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let a = val(chunk[0]).context("Invalid base64 byte")?;
        let b = val(chunk[1]).context("Invalid base64 byte")?;
        let c = if chunk[2] == b'=' {
            None
        } else {
            Some(val(chunk[2]).context("Invalid base64 byte")?)
        };
        let d = if chunk[3] == b'=' {
            None
        } else {
            Some(val(chunk[3]).context("Invalid base64 byte")?)
        };
        let combined = (a << 18) | (b << 12) | (c.unwrap_or(0) << 6) | d.unwrap_or(0);
        out.push(((combined >> 16) & 0xff) as u8);
        if c.is_some() {
            out.push(((combined >> 8) & 0xff) as u8);
        }
        if d.is_some() {
            out.push((combined & 0xff) as u8);
        }
    }
    Ok(out)
}

fn sanitize_viewer_filename(raw: &str, fallback_stem: &str, ext: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_end_matches(['.', ' ']);
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let candidate = if trimmed.is_empty() {
        format!("{fallback_stem}.{ext}")
    } else if !trimmed.contains('.') {
        format!("{trimmed}.{ext}")
    } else {
        trimmed.to_owned()
    };
    if candidate.len() > 160 {
        format!("{fallback_stem}.{ext}")
    } else {
        candidate
    }
}

fn emit_viewer_media_sent(app: &AppHandle, state: &Desktop, items: &[ViewerForwardItem]) {
    let sent = items.iter().filter(|item| item.status == "sent").count();
    let queued = items.iter().filter(|item| item.status == "queued").count();
    if queued > 0 {
        state.wake_outbox();
    }
    if sent > 0 || queued > 0 {
        let _ = app.emit_to("main", "viewer-media-sent", ViewerMediaSentEvent { sent, queued });
    }
}

#[tauri::command]
pub(crate) async fn viewer_forward_targets(
    window: WebviewWindow,
    state: State<'_, Desktop>,
) -> CommandResult<ViewerForwardTargets> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let selection = scope(&state)?;
    require(!selection.draft, "Draft media cannot be forwarded")?;
    let client = selection.client(&state).await?;
    let directory = client.directory().await?;
    Ok(ViewerForwardTargets {
        own_id: client.user.id,
        current_conversation_id: selection.conversation,
        directory,
    })
}

#[tauri::command]
pub(crate) async fn viewer_resolve_direct_target(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    contact_id: Uuid,
) -> CommandResult<Uuid> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let selection = scope(&state)?;
    require(!selection.draft, "Draft media cannot be forwarded")?;
    let client = selection.client(&state).await?;
    Ok(client
        .create_conversation(ConversationRequest::Direct { contact_id })
        .await?)
}

#[tauri::command]
pub(crate) async fn viewer_send_unedited(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    source_id: Uuid,
    batch_id: Uuid,
    targets: Vec<ForwardTarget>,
) -> CommandResult<Vec<ViewerForwardItem>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let client = authorize(&state, source_id).await?;
    let items = client
        .forward_or_queue_media(
            source_id,
            &ForwardRequest {
                batch_id,
                targets,
                skip_attachment_ids: Vec::new(),
            },
        )
        .await?;
    emit_viewer_media_sent(&app, &state, &items);
    Ok(items)
}

#[tauri::command]
pub(crate) async fn viewer_send_annotated_image(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    request: tauri::ipc::Request<'_>,
) -> CommandResult<Vec<ViewerForwardItem>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let encoded_meta = request
        .headers()
        .get("zibblu-forward-meta")
        .and_then(|value| value.to_str().ok())
        .context("Missing send metadata")?;
    let meta_bytes = decode_base64(encoded_meta)?;
    let meta: AnnotatedSendMeta = serde_json::from_slice(&meta_bytes).context("Invalid send metadata")?;

    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(anyhow::anyhow!("Missing exported image payload").into());
    };
    require(
        !bytes.is_empty() && bytes.len() <= MAX_PASTED_IMAGE_BYTES,
        "Annotated images must be between 1 byte and 16 MiB",
    )?;
    let owned = bytes.to_vec();
    let mime = {
        let permit = media::IMAGE_JOBS.acquire().await.map_err(anyhow::Error::from)?;
        let bytes_for_check = owned.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            crate::images::verified_mime(&bytes_for_check)
        })
        .await
        .map_err(anyhow::Error::from)??
    };
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/gif" => "gif",
        _ => "png",
    };
    let safe_name = sanitize_viewer_filename(&meta.file_name, "annotated", ext);
    let client = authorize(&state, meta.source_id).await?;
    let tmp_dir = client.media_root().join("tmp");
    tokio::fs::create_dir_all(&tmp_dir)
        .await
        .context("Could not prepare temporary directory")?;
    let prefix = format!("annotated-{}-", Uuid::new_v4().simple());
    let _temp_guard = client.track_temp_prefix(&prefix);
    let tmp_path = tmp_dir.join(format!("{prefix}export.{ext}"));
    tokio::fs::write(&tmp_path, &owned)
        .await
        .context("Could not write temporary annotated image")?;

    let queue_res = client
        .queue_edited_media_batch(safe_name, tmp_path.clone(), meta.batch_id, meta.targets.clone())
        .await;
    let _ = tokio::fs::remove_file(&tmp_path).await;
    queue_res?;

    let items: Vec<ViewerForwardItem> = meta
        .targets
        .into_iter()
        .map(|target| ViewerForwardItem {
            target,
            status: "queued".into(),
            error: None,
            cache_error: None,
        })
        .collect();
    emit_viewer_media_sent(&app, &state, &items);
    Ok(items)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn viewer_save_edited_image(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    request: tauri::ipc::Request<'_>,
) -> CommandResult<bool> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let id: Uuid = request.headers().get("zibblu-source-id").and_then(|value| value.to_str().ok())
        .context("Missing image attachment")?.parse().context("Invalid image attachment")?;
    let generation = viewer_generation(&state, id)?;
    let client = authorize(&state, id).await?;
    let source = client.preview_attachment(id).await?.attachment.context("Image is unavailable")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(anyhow::anyhow!("Missing exported image payload").into());
    };
    require(!bytes.is_empty() && bytes.len() <= MAX_PASTED_IMAGE_BYTES, "Annotated images must be at most 16 MiB")?;
    let owned = bytes.clone();
    let display = window.clone();
    let selection = tauri::async_runtime::spawn_blocking(move || {
        let ext = match crate::images::verified_mime(&owned)? {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            _ => anyhow::bail!("The edited copy must be PNG or JPEG"),
        };
        let stem = source.name.rsplit_once('.').map_or(source.name.as_str(), |(stem, _)| stem);
        let name = sanitize_viewer_filename(&format!("{stem}_annotated.{ext}"), "annotated", ext);
        let path = display.dialog().file().set_parent(&display).set_title("Save edited copy")
            .set_file_name(name).blocking_save_file().map(|path| path.into_path()).transpose()?;
        Ok::<_, anyhow::Error>(path.map(|path| (path, owned)))
    }).await.context("Save dialog was interrupted")??;
    let Some((destination, bytes)) = selection else { return Ok(false); };
    let current = authorize(&state, id).await?;
    require(Arc::ptr_eq(&client, &current) && viewer_generation(&state, id)? == generation,
        "The image viewer has closed")?;
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        let parent = destination.parent().context("Choose a local directory")?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(destination).map_err(|error| error.error)
            .context("Choose a new filename for the edited copy")?;
        Ok::<_, anyhow::Error>(())
    }).await.context("Saving the edited copy was interrupted")??;
    Ok(true)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn viewer_save_video_export(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    export_id: Uuid,
) -> CommandResult<bool> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let generation = viewer_generation(&state, id)?;
    let client = authorize(&state,id).await?;
    let format = state.video_exports.completed_format(export_id, id, generation)
        .context("The edited file is not ready")?;
    let source = client.attachment(id).await?.attachment.context("Missing video")?;
    let ext = format.suffix();
    let chinese = state.app_language() == Some(crate::commands::AppLanguage::SimplifiedChinese);
    let title = match (format == crate::video_edit::ExportFormat::Mp4, chinese) {
        (true, true) => "导出视频", (false, true) => "导出音频",
        (true, false) => "Export video", (false, false) => "Export audio",
    };
    let stem = source.name.rsplit_once('.').map_or(source.name.as_str(), |(stem, _)| stem);
    let name = sanitize_viewer_filename(&format!("{stem}_edit.{ext}"), "export", ext);
    // No path or extension from IPC. Re-authorize after the user finishes the
    // native dialog and just before making the completed copy visible.
    let destination = tauri::async_runtime::spawn_blocking(move || {
        window.dialog().file().set_parent(&window).set_title(title)
            .add_filter(ext.to_uppercase(), &[ext]).set_file_name(name)
            .blocking_save_file().map(|path|path.into_path()).transpose().context("Choose a local save location")
    }).await.context("Save dialog was interrupted")??;
    let Some(mut destination) = destination else {
        state.video_exports.cleanup_entry(export_id).await;
        return Ok(false);
    };
    if destination.extension().is_none() {destination.set_extension(ext);}
    require(destination.extension().is_some_and(|suffix|suffix.eq_ignore_ascii_case(ext)),
        "Keep the selected file format")?;
    crate::attachment_open::check_export_location(&destination,state.data_dir())?;
    let current = authorize(&state,id).await?;
    require(Arc::ptr_eq(&client,&current) && viewer_generation(&state,id)? == generation,
        "The media viewer has closed")?;
    let path = state.video_exports.take_completed_path(export_id,id,generation,format)
        .context("The edited file is not ready")?;
    let result = async {
        let parent = destination.parent().context("Choose a local directory")?;
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut copy = tokio::fs::File::from_std(temp.reopen()?);
        let mut original = tokio::fs::File::open(&path).await?;
        let size = tokio::io::copy(&mut original,&mut copy).await?;
        ensure!(size>0 && size == original.metadata().await?.len(), "Could not save the edited copy");
        copy.sync_all().await?;
        drop(copy);
        #[cfg(windows)]
        zibblu_core::mark_export(temp.path())?;
        let current = authorize(&state,id).await?;
        ensure!(Arc::ptr_eq(&client,&current) && viewer_generation(&state,id)? == generation,
            "The media viewer has closed");
        crate::attachment_open::check_export_location(&destination,state.data_dir())?;
        temp.persist_noclobber(destination).map_err(|err|err.error)
            .context("Choose a new filename for the edited copy")?;
        Ok::<_,anyhow::Error>(true)
    }.await;
    let _ = tokio::fs::remove_file(path).await;
    state.video_exports.cleanup_entry(export_id).await;
    Ok(result?)
}

#[tauri::command]
pub(crate) async fn viewer_send_trimmed_video(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    source_id: Uuid,
    export_id: Uuid,
    batch_id: Uuid,
    targets: Vec<ForwardTarget>,
    file_name: String,
) -> CommandResult<Vec<ViewerForwardItem>> {
    require(window.label() == LABEL, "Open the media viewer")?;
    let client = authorize(&state, source_id).await?;
    let path = state
        .video_exports
        .take_completed_path(export_id, source_id, viewer_generation(&state,source_id)?, crate::video_edit::ExportFormat::Mp4)
        .context("Trimmed video export is not ready")?;
    let safe_name = sanitize_viewer_filename(&file_name, "trimmed", "mp4");
    let safe_name = if safe_name.to_ascii_lowercase().ends_with(".mp4") {safe_name} else {"trimmed.mp4".to_owned()};
    let queue_res = client
        .queue_edited_media_batch(safe_name, path.clone(), batch_id, targets.clone())
        .await;
    state.video_exports.cleanup_entry(export_id).await;
    let _ = tokio::fs::remove_file(&path).await;
    queue_res?;

    let items: Vec<ViewerForwardItem> = targets
        .into_iter()
        .map(|target| ViewerForwardItem {
            target,
            status: "queued".into(),
            error: None,
            cache_error: None,
        })
        .collect();
    emit_viewer_media_sent(&app, &state, &items);
    Ok(items)
}

#[tauri::command]
pub(crate) async fn image_viewer_step(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    forward: bool,
) -> CommandResult<()> {
    require(window.label() == LABEL, "Open the image viewer")?;
    #[cfg(desktop)]
    let _opening = state.image_window.lock().await;
    let selection = scope(&state)?;
    if selection.draft {
        let client = authorize_draft(&state, id).await?;
        let Some(next_id) =
            state
                .drafts
                .draft_image_neighbor(&client, selection.conversation, id, forward)
        else {
            return Ok(());
        };
        let (_, bytes) = state.drafts.preview_image(&client, next_id, false).await?;
        #[cfg(desktop)]
        let dimensions = bytes_dimensions(bytes).await;
        #[cfg(not(desktop))]
        let _ = bytes;
        let next = ImageScope {
            generation: Uuid::new_v4(),
            id: next_id,
            #[cfg(desktop)]
            incoming: None,
            ..selection.clone()
        };
        {
            let mut active = state.image_scope.write().expect("image scope");
            if !active.as_ref().is_some_and(|active| {
                active.draft && active.id == id && active.client.ptr_eq(&selection.client)
            }) {
                return Ok(());
            }
            *active = Some(next);
        }
        #[cfg(desktop)]
        fit_open_window(&window, dimensions)?;
        return Ok(());
    }
    let client = authorize(&state, id).await?;
    let cutoff = selection.cutoff(&client).await?;
    let Some(message) = selection.neighbor(&client, forward, cutoff).await? else {
        return Ok(());
    };
    let file = message.attachment.context("Missing image")?;
    let next = ImageScope {
        generation: Uuid::new_v4(),
        seq: message.seq,
        id: file.id,
        #[cfg(desktop)]
        incoming: None,
        ..selection.clone()
    };
    #[cfg(desktop)]
    let dimensions = image_dimensions(&client, next.conversation, next.seq, file).await;
    next.image(&client).await?;
    {
        let mut active = state.image_scope.write().expect("image scope");
        if !active
            .as_ref()
            .is_some_and(|active| active.id == id && active.client.ptr_eq(&selection.client))
        {
            return Ok(());
        }
        *active = Some(next);
    }
    state.video_exports.cancel_for_generation(selection.generation).await;
    #[cfg(desktop)]
    fit_open_window(&window, dimensions)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn copy_viewer_image(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<()> {
    #[cfg(windows)]
    {
        require(
            window.label() == LABEL && window.is_focused().map_err(anyhow::Error::from)?,
            "Focus the image viewer before copying",
        )?;
        let selection = scope(&state)?;
        let bytes = if selection.draft {
            let client = authorize_draft(&state, id).await?;
            state.drafts.preview_image(&client, id, false).await?.1
        } else {
            let client = authorize(&state, id).await?;
            let message = client.attachment(id).await?;
            media::image_preview(
                &client,
                message.conversation_id,
                message.seq,
                message.attachment.context("Missing image")?,
                false,
            )
            .await?
            .1
        };
        let permit = media::IMAGE_JOBS
            .acquire()
            .await
            .map_err(anyhow::Error::from)?;
        let png = tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            crate::images::clipboard_formats(&bytes)
        })
        .await
        .map_err(anyhow::Error::from)??;
        if selection.draft {
            authorize_draft(&state, id).await?;
        } else {
            authorize(&state, id).await?;
        }
        require(
            window.is_focused().map_err(anyhow::Error::from)?,
            "Focus the image viewer before copying",
        )?;
        crate::clipboard::write_image(&window, &png.0, &png.1)?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (window, state, id);
        Err(anyhow::anyhow!("Image copying is available on Windows").into())
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_VIEWER_WIDTH, initial_size};

    #[test]
    #[cfg(desktop)]
    fn opening_the_same_item_keeps_the_edit_and_only_one_new_item_can_be_confirmed() {
        use super::{ImageScope, MediaSwitch, Uuid, Weak};
        let mut selected = ImageScope {
            generation: Uuid::new_v4(),
            client: Weak::new(),
            conversation: Uuid::new_v4(),
            seq: 10,
            id: Uuid::new_v4(),
            draft: false,
            incoming: None,
        };
        let original = selected.generation;
        let request = |target| MediaSwitch { target, dimensions: None, source_origin: None };
        let mut another = ImageScope { generation: Uuid::new_v4(), ..selected.clone() };
        assert!(!selected.queue_switch(request(another.clone())));
        assert!(selected.incoming.is_none());
        assert_eq!(selected.generation, original);
        another.seq += 1;
        another.id = Uuid::new_v4();
        assert!(selected.queue_switch(request(another.clone())));
        let third = ImageScope { generation: Uuid::new_v4(), id: Uuid::new_v4(), ..another.clone() };
        assert!(!selected.queue_switch(request(third.clone())));
        assert!(selected.take_switch(third.generation).is_none());
        let chosen = selected.take_switch(another.generation).unwrap();
        assert_eq!(chosen.target.id, another.id);
        assert_eq!(selected.generation, original);
        assert!(selected.take_switch(another.generation).is_none());
        assert!(selected.queue_switch(request(third)));
    }

    #[test]
    fn size_respects_image_ratio_and_logical_work_area() {
        assert_eq!(
            initial_size(Some((640, 640)), 1920.0, 1080.0),
            (640.0, 684.0)
        );
        let (w, h) = initial_size(Some((3600, 2400)), 1280.0, 720.0);
        assert!((w / (h - 44.0) - 3.0 / 2.0).abs() < 0.001);
        assert!(w <= 1280.0 && h <= 720.0);
        assert_eq!(
            initial_size(Some((320, 440)), 1280.0, 720.0).0,
            MIN_VIEWER_WIDTH
        );
    }

    #[test]
    #[cfg(desktop)]
    fn editing_expands_only_the_small_dimensions_within_the_work_area() {
        use super::{PhysicalSize, editor_size};
        let size = PhysicalSize::new;
        assert_eq!(editor_size(size(720,484), size(1920,1040), 1.),size(1080,720));
        assert_eq!(editor_size(size(1190,790), size(1920,1040), 1.),size(1190,790));
        assert_eq!(editor_size(size(900,605), size(1280,720), 1.25),size(1280,720));
        assert_eq!(editor_size(size(1680,510), size(1920,1040), 1.25),size(1680,900));
    }

    #[test]
    fn small_images_get_room_to_browse_at_their_aspect_ratio() {
        let (landscape_w, landscape_h) = initial_size(Some((120, 80)), 1280.0, 720.0);
        assert_eq!(landscape_w, MIN_VIEWER_WIDTH);
        assert!((landscape_w / (landscape_h - 44.0) - 1.5).abs() < 0.001);
        let (portrait_w, portrait_h) = initial_size(Some((80, 120)), 1280.0, 720.0);
        assert_eq!(portrait_w, MIN_VIEWER_WIDTH);
        assert!(portrait_h > landscape_h && portrait_h <= 720.0);
    }
}
