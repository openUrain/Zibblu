use crate::commands::{Desktop, Result, client_platform};
#[cfg(desktop)]
use tauri::AppHandle;
use tauri::{State, WebviewWindow};
use uuid::Uuid;
#[cfg(desktop)]
use zibblu_core::{Client, QrLoginIdentity};

fn require(allowed: bool, message: &str) -> Result<()> {
    if !allowed {
        return Err(anyhow::anyhow!("{message}").into());
    }
    Ok(())
}

#[cfg(desktop)]
pub(crate) struct Pending {
    id: Uuid,
    server: String,
    key: zeroize::Zeroizing<String>,
}

#[cfg(desktop)]
#[derive(serde::Serialize)]
pub(crate) struct Code {
    id: Uuid,
    value: String,
    server: String,
    expires_in: u64,
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn qr_sign_in_start(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    server: String,
) -> Result<Code> {
    require(window.label() == "main", "Open sign-in in the main window")?;
    require(
        state.client().await.is_err(),
        "Sign out before changing accounts",
    )?;
    let mut pending = state.qr_sign_in.lock().await;
    let platform = client_platform();
    let (server, challenge) = Client::start_qr_sign_in(&server, platform).await?;
    let code = Code {
        id: challenge.id,
        server: server.clone(),
        value: format!("{}.{}", challenge.id, challenge.approve_key),
        expires_in: challenge.expires_in,
    };
    *pending = Some(Pending {
        id: challenge.id,
        server,
        key: zeroize::Zeroizing::new(challenge.poll_key),
    });
    Ok(code)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn qr_sign_in_status(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<Option<QrLoginIdentity>> {
    require(window.label() == "main", "Open sign-in in the main window")?;
    let pending = state.qr_sign_in.lock().await;
    let pending = pending
        .as_ref()
        .filter(|entry| entry.id == id)
        .ok_or_else(|| anyhow::anyhow!("Show a new sign-in code"))?;
    Ok(Client::qr_sign_in_identity(&pending.server, pending.id, &pending.key).await?)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn qr_sign_in_finish(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
    account: Uuid,
) -> Result<crate::commands::SignedIn> {
    require(window.label() == "main", "Open sign-in in the main window")?;
    let mut pending = state.qr_sign_in.lock().await;
    let entry = pending
        .as_ref()
        .filter(|entry| entry.id == id)
        .ok_or_else(|| anyhow::anyhow!("Show a new sign-in code"))?;
    let user = Client::qr_sign_in_user(&entry.server, id, &entry.key)
        .await?
        .filter(|user| user.id == account)
        .ok_or_else(|| anyhow::anyhow!("Confirm sign-in on your phone"))?;
    let signed_in = state
        .finish_qr_sign_in(app, &entry.server, &user, id, &entry.key)
        .await?;
    pending.take();
    Ok(signed_in)
}

#[cfg(desktop)]
#[tauri::command]
pub(crate) async fn qr_sign_in_cancel(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    id: Uuid,
) -> Result<()> {
    require(window.label() == "main", "Open sign-in in the main window")?;
    let mut pending = state.qr_sign_in.lock().await;
    if pending.as_ref().is_some_and(|entry| entry.id == id) {
        pending.take();
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn qr_sign_in_approve(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    server: String,
    id: Uuid,
    key: String,
) -> Result<()> {
    require(
        window.label() == "main" && client_platform().is_mobile(),
        "Confirm this sign-in on your phone",
    )?;
    Ok(state
        .client()
        .await?
        .approve_qr_sign_in(&server, id, &key)
        .await?)
}
