use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{
    AppHandle, Manager, Wry,
    plugin::{Builder, PluginHandle, TauriPlugin},
};
use tauri_plugin_dialog::FilePath;
use tauri_plugin_fs::{FsExt, OpenOptions};

struct Native(PluginHandle<Wry>, std::sync::Mutex<bool>);

pub(crate) fn init() -> TauriPlugin<Wry> {
    Builder::new("zibblu-android")
        .setup(|app, api| {
            app.manage(Native(
                api.register_android_plugin("com.zibblu.android", "ZibbluPlugin")?,
                std::sync::Mutex::new(false),
            ));
            Ok(())
            });
            handle.run_mobile_plugin::<()>("setAccountLinkReceiver", serde_json::json!({ "handler": callback }))?;
            app.manage(Native(handle));
            Ok(())
        })
        .build()
}

fn call<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    command: &str,
    payload: serde_json::Value,
) -> Result<T> {
    Ok(app
        .state::<Native>()
        .0
        .run_mobile_plugin(command, payload)?)
}

pub(crate) fn install_account_link_receiver(app: &AppHandle) -> Result<()> {
    let native = app.state::<Native>();
    let mut installed = native.1.lock().map_err(|_| anyhow::anyhow!("Account sign-in unavailable"))?;
    if !*installed {
        let app = app.clone();
        let callback = tauri::ipc::Channel::<String>::new(move |value| {
            if let tauri::ipc::InvokeResponseBody::Json(raw) = value
                && let Ok(url) = serde_json::from_str::<String>(&raw)
            {
                app.state::<crate::account_link::AccountLinks>().deliver(&url);
            }
            Ok(())
        });
        native.0.run_mobile_plugin::<()>(
            "setAccountLinkReceiver",
            serde_json::json!({ "handler": callback }),
        )?;
        *installed = true;
    }
    Ok(())
}

pub(crate) fn layout(app: &AppHandle, back_enabled: Option<bool>) -> Result<()> {
    call(
        app,
        "layout",
        serde_json::json!({ "backEnabled": back_enabled }),
    )
}

pub(crate) fn copy_text(app: &AppHandle, text: &str) -> Result<()> {
    call(app, "copyText", serde_json::json!({ "text": text }))
}

pub(crate) fn share_file(app: &AppHandle, path: &Path) -> Result<()> {
    let path = path.to_str().context("Invalid attachment path")?;
    call(app, "shareFile", serde_json::json!({ "path": path }))
}

pub(crate) fn open_file(app: &AppHandle, path: &Path) -> Result<()> {
    #[derive(Deserialize)]
    struct Viewer {
        opened: bool,
    }
    let path = path.to_str().context("Invalid attachment path")?;
    let viewer = call::<Viewer>(app, "openFile", serde_json::json!({ "path": path }))
        .context("Could not open the saved file. Try again.")?;
    ensure!(
        viewer.opened,
        "This file type cannot be opened on this device. Try sharing the file instead."
    );
    Ok(())
}

#[derive(Deserialize)]
struct Name {
    name: Option<String>,
}

pub(crate) fn lan_available(app: &AppHandle) -> bool {
    #[derive(Deserialize)]
    struct Network {
        name: Option<String>,
        handle: Option<i64>,
    }
    let network = call::<Network>(app, "lan", serde_json::Value::Null)
        .ok()
        .and_then(|result| result.name.zip(result.handle));
    let available = network.is_some();
    zibblu_core::private_chat::set_android_lan_interface(network);
    available
}

pub(crate) fn stop_lan(app: &AppHandle) {
    zibblu_core::private_chat::set_android_lan_interface(None);
    let _ = call::<()>(app, "stopLan", serde_json::Value::Null);
}

pub(crate) fn export_file(
    app: &AppHandle,
    destination: FilePath,
    source: Option<File>,
) -> Result<()> {
    let FilePath::Url(uri) = destination else {
        anyhow::bail!("Choose a document location")
    };
    ensure!(uri.scheme() == "content", "Choose a document location");
    let result = (|| -> Result<()> {
        let mut source = source.context("The session has ended")?;
        let mut options = OpenOptions::new();
        options.write(true).truncate(true);
        let mut output = app.fs().open(FilePath::Url(uri.clone()), options)?;
        std::io::copy(&mut source, &mut output)?;
        output.flush()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = call::<()>(
            app,
            "discardDocument",
            serde_json::json!({"uri": uri.as_str()}),
        );
    }
    result.context("Could not export the saved attachment")
}

pub(crate) fn open_picked(app: &AppHandle, selection: FilePath) -> Result<(String, File)> {
    let (name, selection) = match selection {
        FilePath::Url(uri) if uri.scheme() == "content" => {
            let name =
                call::<Name>(app, "fileName", serde_json::json!({ "uri": uri.as_str() }))?.name;
            (name, FilePath::Url(uri))
        }
        other => {
            let path = other.into_path()?;
            (
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned),
                FilePath::Path(path),
            )
        }
    };
    let name = name
        .filter(|name| zibblu_core::safe_filename(name))
        .context("Choose a file with a valid name")?;
    let mut options = OpenOptions::new();
    options.read(true);
    Ok((name, app.fs().open(selection, options)?))
}

pub(crate) fn stage_file(
    app: &AppHandle,
    selection: FilePath,
    scratch: &Path,
) -> Result<(PathBuf, Arc<tempfile::TempDir>)> {
    let (name, source) = open_picked(app, selection)?;
    let temporary = Arc::new(
        tempfile::Builder::new()
            .prefix("picked-")
            .tempdir_in(scratch)?,
    );
    let path = temporary.path().join(name);
    let mut output = File::create(&path)?;
    let limit = zibblu_core::MAX_ATTACHMENT_SIZE;
    let size = std::io::copy(&mut source.take(limit + 1), &mut output)?;
    ensure!(
        size > 0 && size <= limit,
        "The selected attachment is empty or exceeds the size limit"
    );
    output.flush()?;
    Ok((path, temporary))
}
