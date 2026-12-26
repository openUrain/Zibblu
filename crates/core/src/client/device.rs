use super::{Api, Client, OnlineError};
use crate::{Device, DeviceSession, Session, valid_handle};
use anyhow::{Context, Result, ensure};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

#[cfg(not(any(target_os = "ios", target_os = "android", all(target_os = "linux", feature = "desktop-secrets"))))]
use std::io::{ErrorKind, Read, Write};

#[derive(Serialize, Deserialize)]
pub(super) struct Installation {
    pub key: String,
    pub account: Option<Uuid>,
    #[serde(default)]
    password_device: Option<Uuid>,
}

impl Drop for Installation {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

const SCOPE: &[u8] = b"Zibblu Local-First installation v2";

#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool, scope: &[u8]) -> Result<Vec<u8>> {
    crate::dpapi::transform(bytes, scope, encrypt)
}

#[cfg(not(any(windows, target_os = "ios", target_os = "android", all(target_os = "linux", feature = "desktop-secrets"))))]
fn protect(bytes: &[u8], _: bool, _: &[u8]) -> Result<Vec<u8>> {
    Ok(bytes.to_vec())
}

impl Installation {
    fn new() -> Self {
        Self {
            key: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
            account: None,
            password_device: None,
        }
    }

    #[cfg(not(any(target_os = "ios", target_os = "android", all(target_os = "linux", feature = "desktop-secrets"))))]
    fn load(path: &Path, scope: &[u8]) -> Result<Option<Self>> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut sealed = Zeroizing::new(Vec::new());
        file.take(4097).read_to_end(&mut sealed)?;
        ensure!(sealed.len() <= 4096, "Invalid device credential");
        let plain = Zeroizing::new(protect(&sealed, false, scope)?);
        Ok(Some(serde_json::from_slice(&plain)?))
    }

    #[cfg(not(any(target_os = "ios", target_os = "android", all(target_os = "linux", feature = "desktop-secrets"))))]
    fn save(&self, path: &Path, scope: &[u8]) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(self)?);
        let sealed = Zeroizing::new(protect(&plain, true, scope)?);
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().context("Missing device directory")?)?;
        file.write_all(&sealed)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    #[cfg(target_os = "ios")]
    fn load(_: &Path, scope: &[u8]) -> Result<Option<Self>> {
        let account = format!("installation/{:x}", Sha256::digest(scope));
        crate::keychain::read_secret(&account, 4096)?
            .map(|plain| serde_json::from_slice(&plain).map_err(Into::into))
            .transpose()
    }

    #[cfg(target_os = "ios")]
    fn save(&self, _: &Path, scope: &[u8]) -> Result<()> {
        let account = format!("installation/{:x}", Sha256::digest(scope));
        let plain = Zeroizing::new(serde_json::to_vec(self)?);
        crate::keychain::store_secret(&account, &plain)
    }

    #[cfg(any(target_os = "android", all(target_os = "linux", feature = "desktop-secrets")))]
    fn secret_account(path: &Path, scope: &[u8]) -> Result<String> {
        let directory = path.parent().context("Missing device directory")?;
        Ok(crate::platform_secrets::account_at(directory, &format!("installation/{:x}", Sha256::digest(scope))))
    }

    #[cfg(any(target_os = "android", all(target_os = "linux", feature = "desktop-secrets")))]
    fn load(path: &Path, scope: &[u8]) -> Result<Option<Self>> {
        crate::platform_secrets::read_secret(&Self::secret_account(path, scope)?, 4096)?
            .map(|plain| serde_json::from_slice(&plain).map_err(Into::into))
            .transpose()
    }

    #[cfg(any(target_os = "android", all(target_os = "linux", feature = "desktop-secrets")))]
    fn save(&self, path: &Path, scope: &[u8]) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(self)?);
        crate::platform_secrets::store_secret(&Self::secret_account(path, scope)?, &plain)
    }
}

// The slot is scoped by server as well as identity on every platform,
// including keychain backends which never read the filesystem path itself.
struct DeviceSlot {
    path: PathBuf,
    scope: Vec<u8>,
}

impl DeviceSlot {
    fn at(dir: &Path, api: &Api, identity: &str) -> Self {
        let id = Sha256::digest(format!("{}\n{identity}", api.base));
        let mut scope = SCOPE.to_vec();
        scope.extend_from_slice(&id);
        Self { path: dir.join(format!("{id:x}.bin")), scope }
    }

    fn lock(&self) -> Result<fs::File> {
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().context("A sign-in is already in progress for this account")?;
        Ok(lock)
    }

    fn load(&self) -> Result<Option<Installation>> {
        Installation::load(&self.path, &self.scope)
    }

    fn save(&self, installation: &Installation) -> Result<()> {
        installation.save(&self.path, &self.scope)
    }
}

impl Client {
    // Only call this with an own ID returned by an authenticated server
    // response. A directory sync or session restore can learn a rename too.
    pub(super) fn remember_authenticated_handle(&self, handle: &str) -> Result<()> {
        ensure!(valid_handle(handle), OnlineError::InvalidResponse);
        let mut previous = self.installation_handle.lock().expect("installation handle");
        if *previous == handle {
            return Ok(());
        }
        let dir = self.profile_dir().parent().and_then(Path::parent)
            .context("Missing local profile")?.join("devices-v2");
        let canonical = DeviceSlot::at(&dir, &self.api, &format!("account:{}", self.user.id));
        let saved = canonical.load()?.filter(|v| {
            v.account == Some(self.user.id) && v.password_device == Some(self.device_id)
        });
        // Pre-upgrade password installations only have a handle-scoped key.
        // Import a saved card's key only for the UUID proved by the session.
        let saved = if saved.is_none() && valid_handle(&previous) {
            let legacy = DeviceSlot::at(&dir, &self.api, &previous.to_ascii_lowercase());
            let matching = legacy.load()?.filter(|v| v.account == Some(self.user.id)
                && v.password_device.is_none_or(|id| id == self.device_id));
            if let Some(mut value) = matching {
                value.password_device = Some(self.device_id);
                let _lock = canonical.lock()?;
                canonical.save(&value)?;
                Some(value)
            } else {
                None
            }
        } else {
            saved
        };
        if let Some(saved) = saved {
            let next = DeviceSlot::at(&dir, &self.api, &handle.to_ascii_lowercase());
            let _lock = next.lock()?;
            next.save(&saved)?;
        }
        *previous = handle.to_owned();
        Ok(())
    }

    pub(super) fn profile_at(data: &Path, api: &Api, user: Uuid) -> PathBuf {
        let id = format!("{:x}", Sha256::digest(format!("{}\n{}", api.base, user)));
        data.join("profiles-v2").join(id)
    }

    pub(super) async fn sign_in(
        data: &Path,
        mut api: Api,
        handle: &str,
        retry_retired: bool,
        expected_account: Option<Uuid>,
        request: impl Fn(&Api, &str, Option<Uuid>) -> RequestBuilder,
    ) -> Result<Arc<Self>> {
        let handle = handle.trim().to_ascii_lowercase();
        ensure!(valid_handle(&handle), "Enter a valid account handle");
        // A verified Account/QR identity survives public ID edits. Import an
        // existing handle-scoped installation only when its UUID also matches.
        let dir = data.join("devices-v2");
        fs::create_dir_all(&dir)?;
        let slot = match expected_account {
            Some(account) => DeviceSlot::at(&dir, &api, &format!("account:{account}")),
            None => DeviceSlot::at(&dir, &api, &handle),
        };
        let _lock = slot.lock()?;
        let mut previous = slot.load()?;
        if previous.is_none() && expected_account.is_some() {
            previous = DeviceSlot::at(&dir, &api, &handle).load()?
                .filter(|saved| saved.account == expected_account);
        }
        let mut installation = match previous {
            // Never reuse a previous owner's key for a fresh registration.
            // A rejected registration must also leave the old key intact.
            Some(saved) if !retry_retired && saved.account.is_some() => Installation::new(),
            Some(saved)
                if saved.account.is_none_or(|account| {
                    Self::profile_at(data, &api, account)
                        .join("chat.sqlite3")
                        .is_file()
                }) =>
            {
                saved
            }
            _ => {
                let fresh = Installation::new();
                slot.save(&fresh)?;
                fresh
            }
        };
        let session = match api.json::<Session>(request(&api, &installation.key, installation.account)).await {
            Err(OnlineError::Rejected {
                status: StatusCode::GONE,
                ..
            }) if retry_retired => {
                installation = Installation::new();
                slot.save(&installation)?;
                api.json(request(&api, &installation.key, installation.account)).await?
            }
            result => result?,
        };
        ensure!(expected_account.is_none_or(|account| session.user.id == account), "The account approved for this sign-in changed");
        api.token = Some(session.token);
        let client = Self::open(
            data,
            api,
            DeviceSession {
                user: session.user,
                device_id: session.device_id,
                cursor: session.cursor,
            },
            false,
        )
        .await?;
        installation.account = Some(client.user.id);
        if expected_account.is_none() {
            // Keep an immutable lookup even after the previous name is reused.
            installation.password_device = Some(client.device_id);
            let canonical = DeviceSlot::at(&dir, &client.api, &format!("account:{}", client.user.id));
            let _lock = canonical.lock()?;
            canonical.save(&installation)?;
        }
        slot.save(&installation)?;
        client.reconcile_history().await?;
        Ok(client)
    }

    pub async fn devices(&self) -> Result<Vec<Device>> {
        self.ensure_open()?;
        Ok(self
            .api
            .json(self.api.request(Method::GET, "/v2/devices"))
            .await?)
    }

    pub async fn retire_device(&self, id: Uuid) -> Result<()> {
        self.ensure_open()?;
        self.api
            .send(
                self.api
                    .request(Method::DELETE, &format!("/v2/devices/{id}")),
            )
            .await?;
        Ok(())
    }
}
