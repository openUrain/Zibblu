use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};
use zibblu_core::User;
#[cfg(desktop)]
use zibblu_core::server_origin;

#[cfg(windows)]
use std::{
    fs,
    io::{ErrorKind, Read, Write},
};

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct SavedAccount {
    pub user: User,
    #[serde(default)]
    pub display_name: Option<String>,
    pub server: String,
    pub avatar: Option<Vec<u8>>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct SavedSession {
    pub account: SavedAccount,
    pub token: String,
}

impl Drop for SavedSession {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

#[cfg(windows)]
const FILE: &str = "saved-session.bin";
#[cfg(windows)]
const SCOPE: &[u8] = b"Zibblu saved sign-in v1";
#[cfg(mobile)]
const MAX_BYTES: usize = 256 * 1024;
// A desktop store includes the 96 px profile thumbnails for multiple accounts.
#[cfg(desktop)]
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[cfg(windows)]
fn read(data: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let file = match fs::File::open(data.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut sealed = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut sealed)?;
    ensure!(
        !sealed.is_empty() && sealed.len() <= MAX_BYTES,
        "Invalid saved sign-in"
    );
    Ok(Some(Zeroizing::new(crate::dpapi::transform(
        &sealed, SCOPE, false,
    )?)))
}

#[cfg(windows)]
fn write(data: &Path, plain: &[u8]) -> Result<()> {
    let sealed = crate::dpapi::transform(plain, SCOPE, true)?;
    ensure!(sealed.len() <= MAX_BYTES, "Saved sign-in is too large");
    let mut temporary = tempfile::NamedTempFile::new_in(data)?;
    temporary.write_all(&sealed)?;
    temporary.as_file().sync_all()?;
    temporary.persist(data.join(FILE))?;
    Ok(())
}

#[cfg(windows)]
fn clear(data: &Path) -> Result<()> {
    match fs::remove_file(data.join(FILE)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(target_os = "ios")]
const ACCOUNT: &str = "saved-sign-in";

#[cfg(target_os = "ios")]
fn read(_: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    zibblu_core::keychain::read_secret(ACCOUNT, MAX_BYTES)
}

#[cfg(target_os = "ios")]
fn write(_: &Path, bytes: &[u8]) -> Result<()> {
    zibblu_core::keychain::store_secret(ACCOUNT, bytes)
}

#[cfg(target_os = "ios")]
fn clear(_: &Path) -> Result<()> {
    zibblu_core::keychain::delete_secret(ACCOUNT)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn account(data: &Path) -> String {
    zibblu_core::platform_secrets::account_at(data, "saved-sign-in")
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn read(data: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    zibblu_core::platform_secrets::read_secret(&account(data), MAX_BYTES)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn write(data: &Path, bytes: &[u8]) -> Result<()> {
    zibblu_core::platform_secrets::store_secret(&account(data), bytes)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn clear(data: &Path) -> Result<()> {
    zibblu_core::platform_secrets::delete_secret(&account(data))
}

#[cfg(not(any(full_client, target_os = "ios")))]
fn read(_: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    Ok(None)
}
#[cfg(not(any(full_client, target_os = "ios")))]
fn write(_: &Path, _: &[u8]) -> Result<()> {
    Ok(())
}
#[cfg(not(any(full_client, target_os = "ios")))]
fn clear(_: &Path) -> Result<()> {
    Ok(())
}

// v1 stored one JSON object. Decode it directly and only upgrade on a successful
// write. No temporary serde_json::Value holds a second copy of the token.
fn decode(bytes: &[u8]) -> Result<Vec<SavedSession>> {
    ensure!(bytes.len() <= MAX_BYTES, "Saved sign-in is too large");
    #[cfg(mobile)]
    return Ok(vec![serde_json::from_slice(bytes)?]);
    #[cfg(desktop)]
    {
        let mut entries: Vec<SavedSession> =
            if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
                serde_json::from_slice(bytes)?
            } else {
                vec![serde_json::from_slice(bytes)?]
            };
        let mut seen = std::collections::HashSet::new();
        for entry in &mut entries {
            let account = &mut entry.account;
            account.server = server_origin(&account.server)?;
            ensure!(
                seen.insert((account.server.clone(), account.user.id)),
                "Duplicate saved sign-in"
            );
        }
        Ok(entries)
    }
}

fn load(data: &Path) -> Result<Vec<SavedSession>> {
    match read(data)? {
        Some(bytes) => decode(&bytes),
        None => Ok(Vec::new()),
    }
}

fn persist(data: &Path, entries: &[SavedSession]) -> Result<()> {
    let bytes = Zeroizing::new(match entries {
        [] => return clear(data),
        [single] => serde_json::to_vec(single)?,
        many => serde_json::to_vec(many)?,
    });
    ensure!(bytes.len() <= MAX_BYTES, "Saved sign-in is too large");
    write(data, &bytes)
}

pub(crate) fn accounts(data: &Path) -> Result<Vec<SavedAccount>> {
    Ok(load(data)?
        .iter()
        .map(|entry| entry.account.clone())
        .collect())
}

pub(crate) fn find(data: &Path, server: &str, id: Uuid) -> Result<Option<SavedSession>> {
    #[cfg(desktop)]
    let server = server_origin(server)?;
    Ok(load(data)?
        .into_iter()
        .find(|entry| entry.account.user.id == id && entry.account.server == server))
}

#[cfg(desktop)]
fn upsert(entries: &mut Vec<SavedSession>, mut session: SavedSession) -> Result<()> {
    session.account.server = server_origin(&session.account.server)?;
    entries.retain(|entry| {
        entry.account.user.id != session.account.user.id
            || entry.account.server != session.account.server
    });
    entries.insert(0, session);
    Ok(())
}

// Desktop::session serializes every writer, including asynchronous avatar
// updates. An unreadable store must never be treated as an empty one on write.
pub(crate) fn save(data: &Path, session: SavedSession) -> Result<()> {
    #[cfg(desktop)]
    {
        let mut entries = load(data)?;
        upsert(&mut entries, session)?;
        persist(data, &entries)
    }
    #[cfg(mobile)]
    persist(data, &[session])
}

pub(crate) fn remove(data: &Path, server: &str, id: Uuid) -> Result<()> {
    #[cfg(mobile)]
    {
        let _ = (server, id);
        clear(data)
    }
    #[cfg(desktop)]
    {
        let server = server_origin(server)?;
        let mut entries = load(data)?;
        let count = entries.len();
        entries.retain(|entry| entry.account.user.id != id || entry.account.server != server);
        if entries.len() == count {
            return Ok(());
        }
        persist(data, &entries)
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;

    fn fixture(server: &str, id: Uuid, tag: u8) -> SavedSession {
        SavedSession {
            account: SavedAccount {
                user: User {
                    id,
                    handle: "FixtureAccount".into(),
                },
                display_name: Some(format!("Name {tag}")),
                server: server.into(),
                avatar: Some(vec![tag]),
            },
            token: format!("{tag:02x}").repeat(32),
        }
    }

    #[test]
    fn legacy_card_upgrades_and_only_the_matching_origin_and_id_are_replaced() -> Result<()> {
        let id = Uuid::new_v4();
        let second = Uuid::new_v4();
        let server = "https://example.com";
        let other = "https://example.com:8443";
        let initial = fixture("https://Example.com:443/", id, 1);
        let mut legacy = serde_json::to_value(&initial)?;
        legacy["account"].as_object_mut().unwrap().remove("display_name");
        let mut entries = decode(&serde_json::to_vec(&legacy)?)?;
        assert_eq!(entries[0].account.display_name, None);
        assert_eq!(entries[0].account.server, server);
        upsert(&mut entries, fixture(other, id, 2))?;
        upsert(&mut entries, fixture(server, second, 3))?;
        upsert(&mut entries, fixture("https://EXAMPLE.com/", id, 4))?;
        let decoded = decode(&serde_json::to_vec(&entries)?)?;
        assert_eq!(decoded.len(), 3);
        assert_eq!(decoded[0].account.avatar, Some(vec![4]));
        assert!(decoded[0].token == fixture(server, id, 4).token);
        assert_eq!(decoded[1].account.user.id, second);
        assert!(decoded[1].token == fixture(server, second, 3).token);
        assert_eq!(decoded[2].account.server, other);
        assert!(decoded[2].token == fixture(other, id, 2).token);
        let card = serde_json::to_value(&decoded[0].account)?;
        assert_eq!(card["display_name"], "Name 4");
        assert!(card.get("token").is_none());
        assert!(!card.to_string().contains(&decoded[0].token));
        Ok(())
    }

    #[test]
    fn duplicate_and_invalid_saved_origins_are_rejected() -> Result<()> {
        let id = Uuid::new_v4();
        let entries = [
            fixture("https://example.com", id, 1),
            fixture("https://EXAMPLE.COM:443/", id, 2),
        ];
        assert!(decode(&serde_json::to_vec(&entries)?).is_err());
        for server in [
            "http://example.com",
            "https://example.com/path",
            "https://a@b",
        ] {
            assert!(decode(&serde_json::to_vec(&fixture(server, id, 1))?).is_err());
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn saved_sign_in_is_sealed_and_replaced_with_the_latest_account() -> Result<()> {
        let data = tempfile::tempdir()?;
        let server = "https://example.com";
        let id = Uuid::new_v4();
        let saved = fixture("https://example.com/", id, 1);
        // Recreate a v1 file, including the trailing slash used by older clients.
        write(data.path(), &serde_json::to_vec(&saved)?)?;
        let raw = fs::read(data.path().join(FILE))?;
        assert!(
            !raw.windows(saved.token.len())
                .any(|part| part == saved.token.as_bytes())
        );
        assert!(
            !raw.windows(saved.account.user.handle.len())
                .any(|part| part == saved.account.user.handle.as_bytes())
        );
        let opened = find(data.path(), server, id)?.unwrap();
        assert_eq!(opened.account.user, saved.account.user);
        assert_eq!(opened.account.server, server);
        assert_eq!(opened.account.avatar, saved.account.avatar);
        assert!(opened.token == saved.token);
        assert!(crate::dpapi::transform(&raw, b"other scope", false).is_err());

        let other = "https://other.example.com";
        let second = Uuid::new_v4();
        save(data.path(), fixture(other, id, 2))?;
        save(data.path(), fixture(server, second, 3))?;
        assert_eq!(accounts(data.path())?.len(), 3);
        let raw = fs::read(data.path().join(FILE))?;
        let second_token = fixture(server, second, 3);
        assert!(
            !raw.windows(64)
                .any(|part| part == second_token.token.as_bytes())
        );
        assert!(find(data.path(), other, second)?.is_none());
        remove(data.path(), other, second)?;
        assert_eq!(fs::read(data.path().join(FILE))?, raw);
        remove(data.path(), "https://EXAMPLE.com:443/", id)?;
        assert!(find(data.path(), server, id)?.is_none());
        assert!(find(data.path(), server, second)?.is_some());
        assert!(find(data.path(), other, id)?.is_some());
        remove(data.path(), other, id)?;
        assert_eq!(accounts(data.path())?.len(), 1);
        remove(data.path(), server, second)?;
        assert!(accounts(data.path())?.is_empty());
        assert!(!data.path().join(FILE).exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_store_survives_save_and_remove() -> Result<()> {
        let data = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let server = "https://example.com";
        fs::write(data.path().join(FILE), b"invalid file")?;
        assert!(load(data.path()).is_err());
        assert!(save(data.path(), fixture(server, id, 1)).is_err());
        assert!(remove(data.path(), server, id).is_err());
        assert_eq!(fs::read(data.path().join(FILE))?, b"invalid file");
        Ok(())
    }
}
