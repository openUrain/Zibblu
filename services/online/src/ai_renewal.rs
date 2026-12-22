//! A refresh grant belongs to one verified Account, native client and device
//! session. The Account access token and the AI grant itself are never extended
//! locally. Gateway introspection still precedes every use.
use super::{Access, Relay, reconnect, unavailable};
use crate::{App, Auth, Error, Result};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use std::sync::Arc;
use uuid::Uuid;
use zeroize::Zeroizing;

pub(super) struct Vault(aead::LessSafeKey);

impl Vault {
    pub(super) fn from_env() -> anyhow::Result<Option<Arc<Self>>> {
        let Some(file) = std::env::var_os("ZIBBLU_AI_SESSION_KEY_FILE") else {
            return Ok(None);
        };
        let path = std::path::Path::new(&file);
        let info = std::fs::symlink_metadata(path)?;
        anyhow::ensure!(
            path.is_absolute() && info.is_file() && info.len() == 32,
            "Invalid session key file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            anyhow::ensure!(
                info.permissions().mode() & 0o037 == 0,
                "Unsafe session key mode"
            );
        }
        let bytes = Zeroizing::new(std::fs::read(path)?);
        Ok(Some(Arc::new(Self::new(&bytes)?)))
    }

    pub(super) fn new(key: &[u8]) -> anyhow::Result<Self> {
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key)
            .map_err(|_| anyhow::anyhow!("Invalid session key"))?;
        Ok(Self(aead::LessSafeKey::new(key)))
    }

    fn seal(&self, aad: &[u8], token: &str) -> Result<Vec<u8>> {
        if !(16..=16384).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(reconnect());
        }
        let mut nonce = [0; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| unavailable())?;
        let mut bytes = token.as_bytes().to_vec();
        self.0
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut bytes,
            )
            .map_err(|_| unavailable())?;
        bytes.extend_from_slice(&nonce);
        Ok(bytes)
    }

    fn open(&self, aad: &[u8], bytes: &mut [u8]) -> Result<Zeroizing<String>> {
        let split = bytes
            .len()
            .checked_sub(aead::NONCE_LEN)
            .ok_or_else(reconnect)?;
        let (body, nonce) = bytes.split_at_mut(split);
        let clear = self
            .0
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| reconnect())?,
                aead::Aad::from(aad),
                body,
            )
            .map_err(|_| reconnect())?;
        Ok(Zeroizing::new(
            std::str::from_utf8(clear)
                .map_err(|_| reconnect())?
                .to_owned(),
        ))
    }
}

impl Relay {
    pub(crate) fn rotates(&self) -> bool {
        self.vault.is_some()
    }

    pub(crate) async fn initialize(&self, db: &sqlx::PgPool) -> anyhow::Result<()> {
        if self.rotates() {
            // Optional module with its own versioned schema. Previous binaries
            // can start against the same DB and cascade logout without this module.
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS ai_refresh_v1 (
                token_hash BYTEA PRIMARY KEY REFERENCES sessions(token_hash) ON DELETE CASCADE,
                ciphertext BYTEA NOT NULL CHECK(octet_length(ciphertext) BETWEEN 44 AND 16412)
            )",
            )
            .execute(db)
            .await?;
        }
        Ok(())
    }

    fn context(&self, hash: &[u8], user: Uuid, subject: &str, client: &str) -> Result<Vec<u8>> {
        serde_json::to_vec(&(
            "zibblu/ai_refresh_v1",
            &self.project,
            client,
            subject,
            user,
            hash,
        ))
        .map_err(|_| Error::internal())
    }

    pub(crate) async fn remember(
        &self,
        db: &mut sqlx::PgConnection,
        hash: &[u8],
        access: &mut Access,
        client: &str,
    ) -> Result<()> {
        if let (Some(vault), Some(token)) = (&self.vault, access.renewal.take()) {
            let aad = self.context(hash, access.user, &access.subject, client)?;
            let cipher = vault.seal(&aad, &token)?;
            sqlx::query("INSERT INTO ai_refresh_v1 (token_hash,ciphertext) VALUES ($1,$2)")
                .bind(hash)
                .bind(cipher)
                .execute(db)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn ensure_access(&self, app: &App, auth: &Auth) -> Result<()> {
        if self.access(auth).is_ok() {
            return Ok(());
        }
        let vault = self.vault.as_ref().ok_or_else(reconnect)?;
        let account = app.account_sign_in.as_ref().ok_or_else(reconnect)?;
        let client = account.renewal_client(&auth.platform)?;
        // Serialize rotations even if two workers wake for the same device.
        // Bound the number of pooled connections held during the short exchange.
        let _permit = self
            .rotations
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| unavailable())?;
        let mut tx = app.db.begin().await?;
        let (subject, cipher): (String, Vec<u8>) = sqlx::query_as(
            "SELECT i.subject, r.ciphertext FROM ai_refresh_v1 r
             JOIN sessions s USING (token_hash)
             JOIN openurain_account_identities i ON s.account_id=i.account_id
             WHERE s.token_hash=$1 AND s.account_id=$2 AND s.device_id=$3
               AND i.issuer='https://openurain.com' AND s.platform=$4
             FOR UPDATE OF r",
        )
        .bind(&auth.token_hash)
        .bind(auth.user_id)
        .bind(auth.device_id)
        .bind(&auth.platform)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(reconnect)?;
        if self.access(auth).is_ok() {
            return Ok(());
        }
        auth.require(&mut tx).await?;
        let aad = self.context(&auth.token_hash, auth.user_id, &subject, client)?;
        let refresh = vault.open(&aad, &mut Zeroizing::new(cipher))?;
        let mut access = account
            .renew(client, &refresh, subject, auth.user_id)
            .await?;
        if let Some(rotated) = access.renewal.take() {
            let updated = vault.seal(&aad, &rotated)?;
            sqlx::query("UPDATE ai_refresh_v1 SET ciphertext=$1 WHERE token_hash=$2")
                .bind(updated)
                .bind(&auth.token_hash)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.bind(auth.token_hash.clone(), access);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_accepts_a_swapped_or_modified_grant() {
        let vault = Vault::new(&[17; 32]).unwrap();
        let token = "synthetic-opaque-refresh";
        let mut data = vault.seal(b"one", token).ok().unwrap();
        assert!(vault.open(b"two", &mut data.clone()).is_err());
        assert_eq!(
            vault.open(b"one", &mut data.clone()).ok().unwrap().as_str(),
            token
        );
        data[0] ^= 1;
        assert!(vault.open(b"one", &mut data).is_err());
    }
}
