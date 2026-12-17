//! Sign-in server bookmarks. No passwords or saved session handles belong here.
use crate::commands::{Desktop, OFFICIAL_SERVER};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{io::ErrorKind, path::Path, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use zibblu_core::server_origin;

#[derive(Default)]
pub(crate) struct ServerBook(Mutex<()>);

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Bookmark {
    address: String,
    note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<Vec<u8>>,
}

const ICON_LIMIT: usize = 256 * 1024;
const FILENAME: &str = "login-servers.json";

impl ServerBook {
    fn read(&self, root: &Path) -> Result<Vec<Bookmark>> {
        let data = match std::fs::read(root.join(FILENAME)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(error.into()),
        };
        let records: Vec<Bookmark> =
            serde_json::from_slice(&data).context("Could not load saved servers.")?;
        Ok(records
            .into_iter()
            .filter(|server| {
                server_origin(&server.address).ok().as_ref() == Some(&server.address)
                    && server.address != OFFICIAL_SERVER
            })
            .collect())
    }

    fn edit(&self, root: &Path, change: impl FnOnce(&mut Vec<Bookmark>) -> bool) -> Result<()> {
        let _guard = self.0.lock().expect("server list");
        let mut records = self.read(root)?;
        if change(&mut records) {
            let mut out = tempfile::NamedTempFile::new_in(root)?;
            serde_json::to_writer(&mut out, &records)?;
            out.persist(root.join(FILENAME))
                .context("Could not save the server list.")?;
        }
        Ok(())
    }

    fn including_previous(&self, root: &Path, previous: Option<String>) -> Result<Vec<Bookmark>> {
        // Keep the custom server from older clients when a second one is added.
        if let Some(address) = previous.filter(|address| address != OFFICIAL_SERVER) {
            self.edit(root, |records| {
                if records.iter().any(|item| item.address == address) {
                    return false;
                }
                records.push(Bookmark {
                    address,
                    note: String::new(),
                    icon: None,
                });
                true
            })?;
        }
        self.read(root)
    }

    pub(crate) fn remove(&self, root: &Path, address: &str) -> Result<()> {
        self.edit(root, |records| {
            let n = records.len();
            records.retain(|item| item.address != address);
            n != records.len()
        })
    }

    fn add(&self, root: &Path, address: &str, note: &str) -> Result<Bookmark> {
        let address = server_origin(address)?;
        ensure!(
            address != OFFICIAL_SERVER,
            "Zibblu Online is already available."
        );
        let note = note.trim();
        ensure!(
            note.chars().count() <= 40 && !note.contains(char::is_control),
            "Use a shorter server label."
        );
        let mut item = Bookmark {
            address,
            note: note.to_owned(),
            icon: None,
        };
        self.edit(root, |records| {
            if let Some(old) = records.iter_mut().find(|row| row.address == item.address) {
                item.icon.clone_from(&old.icon);
                old.note.clone_from(&item.note);
            } else {
                records.push(item.clone());
            }
            true
        })?;
        Ok(item)
    }
}

// Fetch only the fixed public icon from an explicitly selected origin. Never reuse the
// authenticated chat client, follow redirects, or expose downloaded bytes to a WebView.
async fn fetch_icon(address: &str) -> Result<Option<Vec<u8>>> {
    let url = reqwest::Url::parse(&format!("{}/icon.ico", server_origin(address)?))?;
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none());
    if matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) {
        builder = builder.no_proxy();
    }
    let mut response = builder.build()?.get(url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    ensure!(response.status() == reqwest::StatusCode::OK);
    ensure!(response.content_length().unwrap_or(0) <= ICON_LIMIT as u64);
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= ICON_LIMIT);
        bytes.extend_from_slice(&chunk);
    }
    tauri::async_runtime::spawn_blocking(move || crate::images::server_icon(&bytes))
        .await?
        .map(Some)
}

pub(crate) fn refresh_icon(app: AppHandle, address: String) {
    tauri::async_runtime::spawn(async move {
        let Ok(icon) = fetch_icon(&address).await else {
            return;
        };
        let root = app.state::<Desktop>();
        let mut changed = None;
        let result = app.state::<ServerBook>().edit(root.data_dir(), |records| {
            let Some(item) = records.iter_mut().find(|item| item.address == address) else {
                return false;
            };
            if item.icon == icon {
                return false;
            }
            item.icon = icon;
            changed = Some(item.clone());
            true
        });
        if result.is_ok()
            && let Some(record) = changed
        {
            let _ = app.emit_to("main", "zibblu-server-icon", record);
        }
    });
}

#[tauri::command]
pub(crate) fn list_servers(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    book: State<'_, ServerBook>,
) -> crate::commands::Result<Vec<Bookmark>> {
    Ok((|| -> Result<_> {
        ensure!(window.label() == "main", "Open the main sign-in window.");
        book.including_previous(state.data_dir(), state.last_server())
    })()?)
}

/// Saving and notifying the original window are separate outcomes. Only
/// the bookmark itself is persisted.
#[derive(Serialize)]
pub(crate) struct Submission {
    #[serde(flatten)]
    server: Bookmark,
    selected: bool,
}

#[tauri::command]
pub(crate) async fn submit_server(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    book: State<'_, ServerBook>,
    address: String,
    note: String,
) -> crate::commands::Result<Submission> {
    #[cfg(desktop)]
    let authorized = window.label() == crate::utility_window::SERVER;
    #[cfg(mobile)]
    let authorized = window.label() == "main";
    if !authorized || state.signed_in().await {
        return Err(anyhow::anyhow!("Use Add server before signing in.").into());
    }
    let item = book.add(state.data_dir(), &address, &note)?;
    #[cfg(desktop)]
    let selected = window
        .emit_to("main", "zibblu-server-selected", &item)
        .is_ok();
    #[cfg(mobile)]
    let selected = true;
    refresh_icon(window.app_handle().clone(), item.address.clone());
    Ok(Submission {
        server: item,
        selected,
    })
}

#[tauri::command]
pub(crate) async fn remove_server(
    window: WebviewWindow,
    state: State<'_, Desktop>,
    book: State<'_, ServerBook>,
    address: String,
) -> crate::commands::Result<()> {
    if window.label() != "main" || state.signed_in().await {
        return Err(anyhow::anyhow!("Open the main sign-in window.").into());
    }
    let address = server_origin(&address)?;
    state.remove_login_server(&book, &address).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses_match_login_origins_and_preserve_other_bookmarks() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let book = ServerBook::default();
        book.add(tmp.path(), "https://Example.net/", " Studio ")?;
        book.add(tmp.path(), "http://127.0.0.1:4222", "dev")?;
        book.add(tmp.path(), "https://example.net:443", "Renamed")?;
        for bad in [
            "https://a:b@host",
            "ftp://host",
            "https://host/path",
            "http://host",
            "https://example.net?a",
            "https://example.net#b",
            OFFICIAL_SERVER,
        ] {
            assert!(book.add(tmp.path(), bad, "bad").is_err());
        }
        let entries = book.read(tmp.path())?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].address, "https://example.net");
        assert_eq!(entries[0].note, "Renamed");
        assert_eq!(entries[1].note, "dev");
        Ok(())
    }

    // This integration path checks the protected account store. The Windows
    // implementation is isolated to the temp directory, unlike Secret Service.
    #[cfg(windows)]
    #[test]
    fn legacy_server_keeps_its_note_and_removal_survives_restart() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let server = "https://studio.example";
        std::fs::write(
            tmp.path().join("preferences.json"),
            serde_json::to_vec(&serde_json::json!({"server": server, "private_quiet": true}))?,
        )?;
        let book = ServerBook::default();
        let desktop = Desktop::new(tmp.path().to_owned());
        assert_eq!(
            book.including_previous(tmp.path(), desktop.last_server())?
                .len(),
            1
        );
        book.add(tmp.path(), server, "Studio")?;
        book.add(tmp.path(), "https://second.example", "Second")?;
        let both = book.including_previous(tmp.path(), desktop.last_server())?;
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].note, "Studio");
        tauri::async_runtime::block_on(desktop.remove_login_server(&book, server))?;
        let restarted = Desktop::new(tmp.path().to_owned());
        assert_eq!(restarted.last_server().as_deref(), Some(OFFICIAL_SERVER));
        let entries = book.including_previous(tmp.path(), restarted.last_server())?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].note, "Second");
        Ok(())
    }

    #[test]
    fn only_decoded_icons_are_sent_to_the_picker() -> Result<()> {
        let png = crate::images::server_icon(include_bytes!("../icons/icon.ico"))?;
        assert!(png.starts_with(b"\x89PNG"));
        assert!(crate::images::server_icon(b"not an icon").is_err());
        Ok(())
    }
}
