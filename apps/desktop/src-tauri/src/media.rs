use crate::commands::{Desktop, Result as CommandResult};
use crate::images;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "ios"))]
use std::io::Read;
#[cfg(not(target_os = "ios"))]
use tauri_plugin_dialog::DialogExt;
use tauri::{
    AppHandle, Manager, State, UriSchemeContext, UriSchemeResponder, WebviewWindow, Wry,
    http::{Method, Request, Response, StatusCode, header, response::Builder},
    ipc::InvokeBody,
};
use tokio::sync::{Mutex, Semaphore};
use uuid::Uuid;
use zibblu_core::{Attachment, CHUNK_SIZE, Client, MAX_PASTED_IMAGE_BYTES, MediaVariant, OnlineError, ProfileImage, Transfer};

pub(crate) static IMAGE_JOBS: Semaphore = Semaphore::const_new(2);
static PREVIEW_LOCKS: [Mutex<()>; 16] = [const { Mutex::const_new(()) }; 16];

#[tauri::command]
pub(crate) async fn upload_video_cover(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<tauri::ipc::Response> {
    let bytes = async {
        #[cfg(desktop)]
        {
            let client = state.client().await.map_err(|_| anyhow::anyhow!("Sign in to preview uploads"))?;
            let (conversation, path, _input) = client.staged_video(id).await?;
            ensure!(crate::chat_window::is_chat_or_main_window(window.label())
                && crate::chat_window::window_allows_conversation(window.label(), conversation),
                "Upload belongs to another conversation");
            let _permit = IMAGE_JOBS.acquire().await?;
            let bundled = state.video_exports.bundled_ffmpeg_dir();
            let bytes = crate::video_edit::extract_video_cover(&path, bundled.as_deref()).await?;
            ensure!(state.is_current(&client).await, "The session has ended");
            Ok::<_, anyhow::Error>(bytes)
        }
        #[cfg(not(desktop))]
        {
            let _ = (window, state, id);
            Ok::<Vec<u8>, anyhow::Error>(Vec::new())
        }
    }.await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub(crate) async fn preview_video_cover_bytes(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<tauri::ipc::Response> {
    let bytes = async {
        ensure!(
            crate::chat_window::is_chat_or_main_window(window.label()),
            "Open the preview in a chat window"
        );
        let client = state.client().await.map_err(|_| anyhow::anyhow!("Sign in to preview media"))?;
        let message = client.preview_attachment(id).await?;
        ensure!(
            crate::chat_window::window_allows_conversation(window.label(), message.conversation_id),
            "Attachment belongs to another conversation"
        );
        let file = message.attachment.context("Missing attachment")?;
        ensure!(
            file.preview_mime().is_some_and(|mime| mime.starts_with("video/")),
            "Unsupported video type"
        );
        let bytes = video_cover(&state, &client, message.conversation_id, message.seq, &file)
            .await?
            .map(|(_, b)| b)
            .unwrap_or_default();
        ensure_current(window.app_handle(), &client, &file).await?;
        Ok::<_, anyhow::Error>(bytes)
    }
    .await?;
    Ok(tauri::ipc::Response::new(bytes))
}

async fn video_cover(
    state: &Desktop,
    client: &Client,
    conversation: Uuid,
    seq: i64,
    file: &Attachment,
) -> Result<Option<(String, Vec<u8>)>> {
    #[cfg(desktop)]
    {
        let _request = PREVIEW_LOCKS[file.id.as_bytes()[0] as usize % PREVIEW_LOCKS.len()].lock().await;
        if let Some(cover) = client.cached_local_video_cover(conversation, seq, file).await? {
            return Ok(Some(cover));
        }
        if let Some(path) = client.local_video_original_path(conversation, seq, file, true).await? {
            let _permit = IMAGE_JOBS.acquire().await?;
            let bundled = state.video_exports.bundled_ffmpeg_dir();
            if let Ok(bytes) = crate::video_edit::extract_video_cover(&path, bundled.as_deref()).await
                && !bytes.is_empty()
            {
                client.remember_local_video_cover(conversation, seq, file, &bytes).await?;
                return Ok(Some(("image/jpeg".into(), bytes)));
            }
        }
        client.video_cover(conversation, seq, file).await
    }
    #[cfg(not(desktop))]
    {
        let _ = state;
        client.video_cover(conversation, seq, file).await
    }
}

#[tauri::command]
pub(crate) async fn upload_image_size(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> CommandResult<(u32, u32)> {
    let size = async {
        ensure!(
            crate::chat_window::is_chat_or_main_window(window.label()),
            "Open the preview in a chat window"
        );
        let client = state.client().await.map_err(|_| anyhow::anyhow!("Sign in to preview media"))?;
        let input = client.staged_image(id).await?;
        let permit = IMAGE_JOBS.acquire().await?;
        let size = tauri::async_runtime::spawn_blocking(move || {
            use std::io::Read;
            let _permit = permit;
            let mut bytes = Vec::new();
            input.take((MAX_PASTED_IMAGE_BYTES + 1) as u64).read_to_end(&mut bytes)?;
            images::preview_dimensions(&bytes)
        }).await??;
        ensure!(state.is_current(&client).await, "The session has ended");
        Ok::<_, anyhow::Error>(size)
    }.await?;
    Ok(size)
}

#[tauri::command]
pub(crate) async fn preview_image_bytes(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    profile_version: Option<Uuid>,
) -> CommandResult<tauri::ipc::Response> {
    let bytes = async {
        ensure!(
            crate::chat_window::is_chat_or_main_window(window.label())
                || (window.label() == "settings" && profile_version.is_some()),
            "Open the preview in a chat window"
        );
        let client = state.client().await.map_err(|_| anyhow::anyhow!("Sign in to preview media"))?;
        let bytes = if let Some(version) = profile_version {
            profile_image(&client, id, version).await?
        } else {
            let message = client.preview_attachment(id).await?;
            ensure!(
                crate::chat_window::window_allows_conversation(window.label(), message.conversation_id),
                "Attachment belongs to another conversation"
            );
            let file = message.attachment.context("Missing attachment")?;
            let conv_id = message.conversation_id;
            let seq = message.seq;
            let (_, bytes) = image_preview(&client, conv_id, seq, file.clone(), true).await?;
            if client
                .has_cached_media_variant(conv_id, seq, Some(file.id), MediaVariant::ImageOriginal, &file.sha256)
                .await
                .is_ok_and(|present| !present)
            {
                let bg_client = client.clone();
                let bg_file = file;
                tauri::async_runtime::spawn(async move {
                    let _ = image_preview(&bg_client, conv_id, seq, bg_file, false).await;
                });
            }
            client.preview_attachment(id).await?;
            bytes
        };
        ensure!(state.is_current(&client).await, "The session has ended");
        Ok::<_, anyhow::Error>(bytes)
    }.await?;
    Ok(tauri::ipc::Response::new(bytes))
}

async fn profile_image(client: &Client, id: Uuid, version: Uuid) -> Result<Vec<u8>> {
    let _request = PREVIEW_LOCKS[id.as_bytes()[0] as usize % PREVIEW_LOCKS.len()].lock().await;
    if let Some(bytes) = client.cached_profile_image(id, version).await {
        images::check_stored_profile(&bytes)?;
        return Ok(bytes);
    }
    match client
        .profile_image_verified(id, version, images::check_stored_profile)
        .await
    {
        Ok(bytes) => Ok(bytes),
        Err(error) => {
            let revoked = matches!(
                error.downcast_ref::<OnlineError>(),
                Some(OnlineError::Rejected { status, .. })
                    if matches!(*status, reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN)
            );
            if !revoked
                && let Some((_, fallback)) = client.active_profile_image_for_request(id, version).await
                && images::check_stored_profile(&fallback).is_ok()
            {
                return Ok(fallback);
            }
            Err(error)
        }
    }
}

fn image_body(body: &InvokeBody) -> Result<&[u8]> {
    let InvokeBody::Raw(bytes) = body else {
        anyhow::bail!("Choose a {} image.", images::FORMATS);
    };
    ensure!(
        bytes.len() <= MAX_PASTED_IMAGE_BYTES,
        "Images can be up to 16 MiB."
    );
    Ok(bytes)
}

async fn process_upload<T: Send + 'static>(
    body: &InvokeBody,
    work: impl FnOnce(Vec<u8>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let bytes = image_body(body)?;
    let permit = IMAGE_JOBS.acquire().await?;
    let bytes = bytes.to_vec();
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        work(bytes)
    })
    .await?
}

#[tauri::command]
pub(crate) async fn pick_image(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    for_profile: bool,
) -> CommandResult<tauri::ipc::Response> {
    if window.label() != "main" {
        return Err(anyhow::anyhow!("Open the profile in the main window").into());
    }
    let client = state.client().await?;
    #[cfg(target_os = "ios")]
    let selected = {
        let _ = for_profile;
        crate::ios::pick_photo().await?
    };
    #[cfg(not(target_os = "ios"))]
    let selected = tauri::async_runtime::spawn_blocking(move || -> Result<Option<Vec<u8>>> {
        let picker = window.dialog().file()
            .set_title(if for_profile { "Choose a profile image" } else { "Choose a QR image" })
            .add_filter("Images", &["png", "apng", "jpg", "jpeg", "webp", "gif", "bmp"]);
        #[cfg(desktop)]
        let picker = picker.set_parent(&window);
        let Some(path) = picker.blocking_pick_file() else { return Ok(None) };
        #[cfg(target_os = "android")]
        let (_, file) = crate::android::open_picked(window.app_handle(), path)?;
        #[cfg(not(target_os = "android"))]
        let file = {
            let file = std::fs::File::open(path.into_path()?).context("Could not open the selected image")?;
            ensure!(file.metadata()?.is_file(), "Choose a regular image file");
            file
        };
        let mut bytes = Vec::new();
        file.take(MAX_PASTED_IMAGE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_PASTED_IMAGE_BYTES, "Choose an image up to 16 MiB");
        Ok(Some(bytes))
    }).await.context("Image picker was interrupted")??;
    let Some(bytes) = selected else { return Ok(tauri::ipc::Response::new(Vec::<u8>::new())) };
    let body = InvokeBody::Raw(bytes);
    let png = process_upload(&body, |bytes| images::profile_png(&bytes)).await?;
    if !state.is_current(&client).await {
        return Err(anyhow::anyhow!("The session has ended").into());
    }
    Ok(tauri::ipc::Response::new(png))
}

#[tauri::command]
pub(crate) async fn set_profile_image(
    state: State<'_, Desktop>,
    request: tauri::ipc::Request<'_>,
) -> CommandResult<Uuid> {
    let kind = match request
        .headers()
        .get("zibblu-profile-image")
        .and_then(|value| value.to_str().ok())
    {
        Some("avatar") => ProfileImage::Avatar,
        Some("cover") => ProfileImage::Cover,
        _ => return Err(anyhow::anyhow!("Choose an avatar or cover image").into()),
    };
    let client = state.client().await?;
    let (png, thumbnail) = process_upload(request.body(), move |bytes| {
        let png = images::profile_png(&bytes)?;
        let thumbnail = if cfg!(any(full_client, target_os = "ios")) && matches!(kind, ProfileImage::Avatar) {
            images::saved_avatar(&png).ok()
        } else {
            None
        };
        Ok((png, thumbnail))
    })
    .await?;
    let version = client.set_profile_image(kind, png).await?;
    if let Some(thumbnail) = thumbnail {
        state.remember_avatar(&client, thumbnail).await;
    }
    Ok(version)
}

#[tauri::command]
pub(crate) async fn check_pasted_image(
    request: tauri::ipc::Request<'_>,
) -> CommandResult<&'static str> {
    Ok(process_upload(request.body(), |bytes| images::verified_mime(&bytes)).await?)
}

#[tauri::command]
pub(crate) async fn read_clipboard_image(window: WebviewWindow) -> CommandResult<tauri::ipc::Response> {
    #[cfg(windows)]
    {
        let _permit = IMAGE_JOBS.acquire().await.map_err(anyhow::Error::from)?;
        let bytes = tauri::async_runtime::spawn_blocking(move || -> CommandResult<Vec<u8>> {
            let Some(bitmap) = crate::clipboard::read_bitmap(&window)? else {
                return Ok(Vec::new());
            };
            Ok(images::clipboard_png(&bitmap)?)
        })
        .await
        .context("Opening the clipboard was interrupted")??;
        Ok(tauri::ipc::Response::new(bytes))
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Err(anyhow::anyhow!("Use the system Paste action").into())
    }
}

#[tauri::command]
pub(crate) async fn paste_image(
    state: State<'_, Desktop>,
    request: tauri::ipc::Request<'_>,
) -> CommandResult<Transfer> {
    let conversation = request
        .headers()
        .get("zibblu-conversation")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .context("Open a normal chat before pasting an image")?;
    let client = state.client().await?;
    let bytes = process_upload(request.body(), |bytes| {
        images::verified_mime(&bytes)?;
        Ok(bytes)
    })
    .await?;
    Ok(client.queue_pasted_image(conversation, bytes).await?)
}

pub(crate) fn preview(
    context: UriSchemeContext<'_, Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let webview_label = context.webview_label().to_owned();
    let viewer = webview_label == crate::image_viewer::LABEL;
    if !crate::chat_window::is_chat_or_main_window(&webview_label) && !viewer {
        responder.respond(
            Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Vec::new())
                .unwrap(),
        );
        return;
    }
    let app = context.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        let annotation_origin = if cfg!(windows) && viewer {
            request.headers().get(header::ORIGIN).filter(|origin| {
                *origin == "http://tauri.localhost"
                    || *origin == "https://tauri.localhost"
                    || (cfg!(debug_assertions) && *origin == "http://127.0.0.1:1420")
            }).cloned()
        } else {
            None
        };
        let mut response = match media_response(&app, request, &webview_label, viewer).await {
            Ok(response) => response,
            Err(_) => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Vec::new())
                .unwrap(),
        };
        if let Some(origin) = annotation_origin
            && response.status().is_success()
            && response.headers().get(header::CONTENT_TYPE).is_some_and(|mime| mime.as_bytes().starts_with(b"image/"))
        {
            response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
        responder.respond(response);
    });
}

async fn media_response(
    app: &AppHandle,
    request: Request<Vec<u8>>,
    webview_label: &str,
    viewer: bool,
) -> Result<Response<Vec<u8>>> {
    ensure!(
        *request.method() == Method::GET || *request.method() == Method::HEAD,
        "Invalid media request"
    );
    ensure!(
        request
            .headers()
            .get("sec-fetch-dest")
            .is_none_or(|value| value == "image" || value == "video"),
        "Open the preview in a normal message"
    );
    let path = request.uri().path().trim_start_matches('/');
    let client = app
        .state::<Desktop>()
        .client()
        .await
        .map_err(|_| anyhow::anyhow!("Sign in to preview media"))?;
    if let Some((id, version)) = path
        .strip_prefix("profile_")
        .and_then(|path| path.split_once('_'))
    {
        ensure!(!viewer, "Profile images belong to the main window");
        let id = Uuid::parse_str(id)?;
        let version = Uuid::parse_str(version)?;
        let bytes = profile_image(&client, id, version).await?;
        ensure!(app.state::<Desktop>().is_current(&client).await, "The session has ended");
        return Ok(preview_headers("image/png")
            .header(header::CONTENT_LENGTH, bytes.len())
            .body(if *request.method() == Method::HEAD {
                Vec::new()
            } else {
                bytes
            })?);
    }
    if let Some(draft_id) = path.strip_prefix("draft_") {
        let id = Uuid::parse_str(draft_id)?;
        if viewer {
            let scoped = crate::image_viewer::authorize_draft(&app.state::<Desktop>(), id).await?;
            ensure!(std::sync::Arc::ptr_eq(&client, &scoped), "The session has ended");
        }
        let drafts = &app.state::<Desktop>().drafts;
        if let Some(conv) = drafts.draft_conversation(&client, id) {
            ensure!(
                viewer || crate::chat_window::window_allows_conversation(webview_label, conv),
                "Draft attachment belongs to another conversation"
            );
        }
        if !viewer
            && let Ok((_, _, mime, size)) = drafts.preview_video_info(&client, id).await
        {
            let response = preview_headers(mime).header(header::ACCEPT_RANGES, "bytes");
            if *request.method() == Method::HEAD {
                return Ok(response
                    .header(header::CONTENT_LENGTH, size)
                    .body(Vec::new())?);
            }
            let range = request.headers().get(header::RANGE);
            let (start, end) = if let Some(value) = range {
                match value
                    .to_str()
                    .ok()
                    .and_then(|value| preview_range(value, size))
                {
                    Some(range) => range,
                    None => {
                        return Ok(response
                            .status(StatusCode::RANGE_NOT_SATISFIABLE)
                            .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                            .body(Vec::new())?);
                    }
                }
            } else {
                (0, size.saturating_sub(1))
            };
            let (mime, size, start, end, body) = drafts
                .read_video_range(&client, id, start, end)
                .await?;
            ensure!(app.state::<Desktop>().is_current(&client).await, "The session has ended");
            return Ok(preview_headers(mime)
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
                .header(header::CONTENT_LENGTH, body.len())
                .body(body)?);
        }
        let query = request.uri().query().and_then(|query| query.split('&').next());
        let (mime, bytes) = drafts
            .preview_image(&client, id, query == Some("thumbnail"))
            .await?;
        ensure!(app.state::<Desktop>().is_current(&client).await, "The session has ended");
        if viewer {
            let scoped = crate::image_viewer::authorize_draft(&app.state::<Desktop>(), id).await?;
            ensure!(std::sync::Arc::ptr_eq(&client, &scoped), "The session has ended");
        }
        return Ok(preview_headers(&mime)
            .header(header::ACCEPT_RANGES, "none")
            .header(header::CONTENT_LENGTH, bytes.len())
            .body(if *request.method() == Method::HEAD {
                Vec::new()
            } else {
                bytes
            })?);
    }
    let id = Uuid::parse_str(path)?;
    if viewer {
        let scoped = crate::image_viewer::authorize(&app.state::<Desktop>(), id).await?;
        ensure!(std::sync::Arc::ptr_eq(&client, &scoped), "The session has ended");
    }
    let message = client.preview_attachment(id).await?;
    ensure!(
        viewer || crate::chat_window::window_allows_conversation(webview_label, message.conversation_id),
        "Attachment belongs to another conversation"
    );
    let file = message.attachment.clone().context("Missing attachment")?;
    let mime_hint = file.preview_mime().context("Unsupported media type")?;
    let query = request.uri().query().and_then(|query| query.split('&').next());
    if mime_hint.starts_with("video/") {
        if query == Some("video-cover") {
            let Some((mime, bytes)) = video_cover(&app.state::<Desktop>(), &client, message.conversation_id, message.seq, &file)
                .await?
            else {
                anyhow::bail!("Video cover unavailable");
            };
            ensure_current(app, &client, &file).await?;
            return Ok(preview_headers(&mime)
                .header(header::ACCEPT_RANGES, "none")
                .header(header::CONTENT_LENGTH, bytes.len())
                .body(if *request.method() == Method::HEAD {
                    Vec::new()
                } else {
                    bytes
                })?);
        }
        let original_only = query == Some("video-original");
        let info = client
            .video_stream_info(&message, &file, original_only)
            .await?;
        let response = preview_headers(&info.mime).header(header::ACCEPT_RANGES, "bytes");
        if *request.method() == Method::HEAD {
            return Ok(response
                .header(header::CONTENT_LENGTH, info.total_size)
                .body(Vec::new())?);
        }
        let range = request.headers().get(header::RANGE);
        let (start, end) = if let Some(value) = range {
            match value
                .to_str()
                .ok()
                .and_then(|value| preview_range(value, info.total_size))
            {
                Some(bounds) => bounds,
                None => {
                    return Ok(response
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{}", info.total_size))
                        .body(Vec::new())?);
                }
            }
        } else {
            (0, info.total_size.saturating_sub(1))
        };
        let chunk = client
            .read_video_stream_range(&message, &file, start, Some(end), original_only)
            .await?;
        ensure_current(app, &client, &file).await?;
        let mut builder = preview_headers(&chunk.mime).header(header::ACCEPT_RANGES, "bytes");
        if range.is_some() || chunk.bytes.len() as u64 != chunk.total_size {
            builder = builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {}-{}/{}", chunk.start, chunk.end, chunk.total_size),
                );
        }
        return Ok(builder
            .header(header::CONTENT_LENGTH, chunk.bytes.len())
            .body(chunk.bytes)?);
    }
    let (mime, bytes) = if query == Some("cached-thumbnail") {
        client
            .cached_image_variant(message.conversation_id, message.seq, Some(file.id), &file.sha256, true)
            .await?
            .context("No cached thumbnail")?
    } else {
        image_preview(&client, message.conversation_id, message.seq, file.clone(), query == Some("thumbnail")).await?
    };
    ensure_current(app, &client, &file).await?;
    if viewer {
        let scoped = crate::image_viewer::authorize(&app.state::<Desktop>(), id).await?;
        ensure!(std::sync::Arc::ptr_eq(&client, &scoped), "The session has ended");
    }
    Ok(preview_headers(&mime)
        .header(header::ACCEPT_RANGES, "none")
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(if *request.method() == Method::HEAD {
            Vec::new()
        } else {
            bytes
        })?)
}

async fn ensure_current(app: &AppHandle, client: &std::sync::Arc<Client>, file: &Attachment) -> Result<()> {
    ensure!(
        client.preview_attachment(file.id).await?.attachment.as_ref() == Some(file)
            && app.state::<Desktop>().is_current(client).await,
        "The attachment is no longer available"
    );
    Ok(())
}

pub(crate) async fn image_preview(
    client: &Client,
    conversation_id: Uuid,
    seq: i64,
    file: Attachment,
    thumbnail: bool,
) -> Result<(String, Vec<u8>)> {
    ensure!(file.size <= MAX_PASTED_IMAGE_BYTES as u64, "Image too large for inline preview");
    ensure!(file.preview_mime().is_some_and(|mime| mime.starts_with("image/")), "Unsupported image type");
    let _request = PREVIEW_LOCKS[file.id.as_bytes()[0] as usize % PREVIEW_LOCKS.len()].lock().await;
    if let Some(cached) = client
        .cached_image_variant(conversation_id, seq, Some(file.id), &file.sha256, thumbnail)
        .await
        .ok()
        .flatten()
    {
        return Ok(cached);
    }
    let permit = IMAGE_JOBS.acquire().await?;
    let cached = client
        .cached_image_variant(conversation_id, seq, Some(file.id), &file.sha256, false)
        .await
        .ok()
        .flatten();
    let bytes = if let Some((_, bytes)) = cached {
        bytes
    } else {
        let mut bytes = Vec::with_capacity(file.size as usize);
        for offset in (0..file.size).step_by(CHUNK_SIZE as usize) {
            bytes.extend(client.read_attachment_chunk(file.id, offset, (file.size - offset).min(CHUNK_SIZE) as usize).await?);
        }
        bytes
    };
    let sha256 = file.sha256.clone();
    let (mime, bytes, small) = tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == sha256,
            "Image verification failed"
        );
        let (mime, small) = images::preview_image(&bytes)?;
        Ok((mime, bytes, small))
    })
    .await??;
    let _ = client
        .remember_image_variant(conversation_id, seq, Some(file.id), &file.sha256, false, mime, &bytes)
        .await;
    let _ = client
        .remember_image_variant(conversation_id, seq, Some(file.id), &file.sha256, true, "image/png", &small)
        .await;
    drop(permit);
    Ok(if thumbnail { ("image/png".into(), small) } else { (mime.into(), bytes) })
}

fn preview_headers(mime: &str) -> Builder {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
}

fn preview_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let length: u64 = end.parse().ok()?;
        return (length > 0).then(|| (size.saturating_sub(length), size - 1));
    }
    let start = start.parse().ok()?;
    let end = if end.is_empty() {
        size - 1
    } else {
        end.parse::<u64>().ok()?.min(size - 1)
    };
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_preview_accepts_a_single_satisfiable_range() {
        assert_eq!(preview_range("bytes=0-", 500), Some((0, 499)));
        assert_eq!(preview_range("bytes=-10", 500), Some((490, 499)));
        assert_eq!(preview_range("bytes=200-800", 500), Some((200, 499)));
        assert_eq!(preview_range("bytes=500-", 500), None);
        assert_eq!(preview_range("bytes=0-1,3-4", 500), None);
    }
}
