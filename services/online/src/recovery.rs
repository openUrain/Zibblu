use crate::{App, Auth, Error, Result, accounts, chats::lock_message_feed};
use anyhow::Context;
use argon2::password_hash::rand_core::{OsRng, RngCore};
use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{StatusCode, request::Parts},
};
use hmac::{Hmac, Mac};
use lettre::{
    Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::Mailbox,
    transport::smtp::authentication::Credentials,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgExecutor, PgPool};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;
use zibblu_core::valid_handle;

const FROM: &str = "openurain@gmail.com";
const CODE_MINUTES: i32 = 10;
const GRANT_MINUTES: i32 = 10;
const MAX_ATTEMPTS: i16 = 5;
const HOUR: i32 = 3600;
const BIND: &str = "bind";
const RESET: &str = "reset";

#[derive(Clone)]
pub(crate) struct Recovery {
    key: Arc<str>,
    mail: Mail,
    proxy_ip: Option<IpAddr>,
}

#[derive(Clone)]
enum Mail {
    Gmail(AsyncSmtpTransport<Tokio1Executor>),
    #[cfg(test)]
    Test(Arc<tests::Inbox>),
}

impl Recovery {
    pub(crate) fn from_env() -> anyhow::Result<Option<Self>> {
        let password = std::env::var("ZIBBLU_GMAIL_APP_PASSWORD").unwrap_or_default();
        let key = std::env::var("ZIBBLU_RECOVERY_HMAC_KEY").unwrap_or_default();
        if password.trim().is_empty() && key.trim().is_empty() {
            return Ok(None);
        }
        anyhow::ensure!(
            !password.trim().is_empty(),
            "Set ZIBBLU_GMAIL_APP_PASSWORD to enable email recovery"
        );
        anyhow::ensure!(
            key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
            "Set ZIBBLU_RECOVERY_HMAC_KEY to 32 random bytes encoded as hex"
        );
        let proxy_ip = std::env::var("ZIBBLU_RECOVERY_PROXY_IP")
            .ok()
            .filter(|ip| !ip.is_empty())
            .map(|ip| ip.parse::<IpAddr>().map(|ip| ip.to_canonical()))
            .transpose()
            .context("ZIBBLU_RECOVERY_PROXY_IP must be the address of the trusted HTTP proxy")?;
        let mail = AsyncSmtpTransport::<Tokio1Executor>::relay("smtp.gmail.com")
            .context("Could not configure Gmail TLS transport")?
            .credentials(Credentials::new(
                FROM.into(),
                password.trim().replace(' ', ""),
            ))
            .timeout(Some(Duration::from_secs(10)))
            .build();
        Ok(Some(Self {
            key: key.into(),
            mail: Mail::Gmail(mail),
            proxy_ip,
        }))
    }

    fn mac(&self, nonce: Uuid, code: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(nonce.as_bytes());
        mac.update(code.as_bytes());
        mac
    }

    async fn deliver(&self, db: &PgPool, delivery: Delivery) -> Result<()> {
        let Delivery {
            account,
            purpose,
            email,
            nonce,
            code,
        } = delivery;
        let failed = || {
            Error(
                StatusCode::BAD_GATEWAY,
                "Could not send the verification email. Try again in a minute.",
            )
        };
        match &self.mail {
            Mail::Gmail(smtp) => {
                let from = FROM.parse::<Mailbox>().expect("valid configured sender");
                let to = email.parse::<Mailbox>().map_err(|_| Error::internal())?;
                let subject = if purpose == BIND {
                    "Zibblu 邮箱绑定 / Verify your email"
                } else {
                    "Zibblu 密码重置 / Reset your password"
                };
                let message = Message::builder().from(from).to(to).subject(subject)
                    .header(lettre::message::header::ContentType::TEXT_PLAIN)
                    .body(format!(
                        "验证码 / Verification code: {code}\n\n{CODE_MINUTES} 分钟内有效。请勿向他人透露验证码。若非本人操作，可忽略此邮件。\n\
                         Valid for {CODE_MINUTES} minutes. Keep this code private. If you did not request it, ignore this email.\n"
                    )).map_err(|_| Error::internal())?;
                if !matches!(
                    tokio::time::timeout(Duration::from_secs(12), smtp.send(message)).await,
                    Ok(Ok(_))
                ) {
                    eprintln!("Account verification email delivery failed.");
                    return Err(failed());
                }
            }
            #[cfg(test)]
            Mail::Test(inbox) => inbox
                .receive(purpose, &email, &code)
                .map_err(|()| failed())?,
        }
        sqlx::query(
            "UPDATE account_recovery_codes SET sent = TRUE
            WHERE account_id = $1 AND purpose = $2 AND nonce = $3",
        )
        .bind(account)
        .bind(purpose)
        .bind(nonce)
        .execute(db)
        .await?;
        Ok(())
    }
}

pub(crate) struct RecoveryIp(IpAddr);

impl FromRequestParts<App> for RecoveryIp {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .ok_or_else(Error::internal)?
            .0
            .ip()
            .to_canonical();
        if app.recovery.as_ref().and_then(|value| value.proxy_ip) == Some(peer) {
            // The configured proxy appends the address it observed as the rightmost entry.
            let forwarded = parts
                .headers
                .get_all("x-forwarded-for")
                .iter()
                .last()
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next()?.trim().parse::<IpAddr>().ok());
            return Ok(Self(forwarded.map_or(peer, |ip| ip.to_canonical())));
        }
        Ok(Self(peer))
    }
}

#[derive(Deserialize)]
pub(crate) struct EmailRequest {
    email: String,
    password: String,
}
#[derive(Deserialize)]
pub(crate) struct EmailVerification {
    email: String,
    code: String,
}
#[derive(Deserialize)]
pub(crate) struct CurrentPassword {
    password: String,
}
#[derive(Deserialize)]
pub(crate) struct ResetRequest {
    identifier: String,
}
#[derive(Deserialize)]
pub(crate) struct ResetVerification {
    identifier: String,
    code: String,
}
#[derive(Deserialize)]
pub(crate) struct NewPassword {
    grant: Uuid,
    password: String,
}

fn configured(app: &App) -> Result<&Recovery> {
    app.recovery.as_ref().ok_or(Error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Email verification is unavailable on this server.",
    ))
}

fn normalized_email(input: &str) -> Result<String> {
    let email = input.trim();
    if !email.is_ascii() || email.len() > 254 || email.parse::<Address>().is_err() {
        return Err(Error::bad("Enter a valid email address."));
    }
    Ok(email.to_ascii_lowercase())
}

fn identifier(input: &str) -> Result<String> {
    let input = input.trim();
    if input.contains('@') {
        return normalized_email(input);
    }
    let input = input.to_ascii_lowercase();
    if !valid_handle(&input) {
        return Err(Error::bad("Enter your username or verified email address."));
    }
    Ok(input)
}

async fn lookup(db: &PgPool, identifier: &str) -> Result<Option<(Uuid, String)>> {
    let query = if identifier.contains('@') {
        "SELECT id, recovery_email FROM accounts WHERE recovery_email = $1 AND revoked_at IS NULL"
    } else {
        "SELECT id, recovery_email FROM accounts WHERE lower(handle COLLATE \"C\") = $1
         AND revoked_at IS NULL AND recovery_email IS NOT NULL"
    };
    Ok(sqlx::query_as(query)
        .bind(identifier)
        .fetch_optional(db)
        .await?)
}

async fn lock_account(
    db: &mut PgConnection,
    account: Uuid,
) -> Result<Option<(String, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT password_hash, recovery_email FROM accounts
        WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(account)
    .fetch_optional(db)
    .await?)
}

async fn allow<'e>(
    db: impl PgExecutor<'e>,
    scope: &str,
    value: &str,
    window: i32,
    max: i32,
) -> Result<bool> {
    let key = Sha256::digest(format!("{scope}\0{value}"));
    Ok(sqlx::query_scalar::<_, bool>(
        "INSERT INTO account_recovery_limits AS limits (key, attempts, expires_at)
         VALUES ($1, 1, clock_timestamp() + make_interval(secs => $2))
         ON CONFLICT (key) DO UPDATE SET
           attempts = CASE WHEN limits.expires_at <= clock_timestamp() THEN 1 ELSE limits.attempts + 1 END,
           expires_at = CASE WHEN limits.expires_at <= clock_timestamp() THEN EXCLUDED.expires_at ELSE limits.expires_at END
         WHERE limits.expires_at <= clock_timestamp() OR limits.attempts < $3 RETURNING TRUE",
    ).bind(key.as_slice()).bind(window).bind(max).fetch_optional(db).await?.is_some())
}

fn limited() -> Error {
    Error(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many recovery requests. Wait and try again.",
    )
}

async fn limit_ip(app: &App, ip: RecoveryIp, scope: &str, max: i32) -> Result<()> {
    if !allow(&app.db, scope, &ip.0.to_string(), HOUR, max).await? {
        return Err(limited());
    }
    Ok(())
}

fn wrong_password() -> Error {
    Error::bad("Check your current password.")
}

async fn check_password(app: &App, account: Uuid, password: String) -> Result<String> {
    if password.is_empty() || password.len() > 256 {
        return Err(wrong_password());
    }
    if !allow(&app.db, "current-password", &account.to_string(), HOUR, 10).await? {
        return Err(limited());
    }
    let hash: String = sqlx::query_scalar(
        "SELECT password_hash FROM accounts WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(account)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(Error::unauthorized)?;
    if !accounts::password_matches(app, password, hash.clone()).await? {
        return Err(wrong_password());
    }
    Ok(hash)
}

struct Delivery {
    account: Uuid,
    purpose: &'static str,
    email: String,
    nonce: Uuid,
    code: String,
}

async fn reserve_code(
    db: &mut PgConnection,
    recovery: &Recovery,
    account: Uuid,
    email: String,
    purpose: &'static str,
) -> Result<Option<Delivery>> {
    if !allow(&mut *db, "email-account", &account.to_string(), HOUR, 5).await?
        || !allow(&mut *db, "email-address", &email, HOUR, 5).await?
    {
        return Ok(None);
    }
    let nonce = Uuid::new_v4();
    let code = format!("{:06}", OsRng.next_u32() % 1_000_000);
    let mac = recovery.mac(nonce, &code).finalize().into_bytes();
    let issued = sqlx::query(
        "INSERT INTO account_recovery_codes AS codes (account_id, purpose, email, nonce, code_mac, expires_at)
         VALUES ($1,$2,$3,$4,$5,clock_timestamp() + make_interval(mins => $6))
         ON CONFLICT (account_id, purpose) DO UPDATE SET email = EXCLUDED.email, nonce = EXCLUDED.nonce,
           code_mac = EXCLUDED.code_mac, expires_at = EXCLUDED.expires_at, issued_at = EXCLUDED.issued_at,
           sent = FALSE, grant_hash = NULL, attempts = 0
         WHERE codes.issued_at <= clock_timestamp() - interval '1 minute'",
    ).bind(account).bind(purpose).bind(&email).bind(nonce).bind(mac.as_slice()).bind(CODE_MINUTES)
        .execute(db).await?.rows_affected() == 1;
    Ok(issued.then_some(Delivery {
        account,
        purpose,
        email,
        nonce,
        code,
    }))
}

fn invalid_code() -> Error {
    Error::bad("The code is incorrect, expired, or used. Request a new code if needed.")
}

async fn check_code(
    db: &mut PgConnection,
    recovery: &Recovery,
    account: Uuid,
    purpose: &str,
    email: &str,
    code: &str,
) -> Result<bool> {
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let candidate: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
        "UPDATE account_recovery_codes SET attempts = attempts + 1
         WHERE account_id = $1 AND purpose = $2 AND email = $3 AND sent AND code_mac IS NOT NULL
           AND expires_at > clock_timestamp() AND attempts < $4 RETURNING nonce, code_mac",
    )
    .bind(account)
    .bind(purpose)
    .bind(email)
    .bind(MAX_ATTEMPTS)
    .fetch_optional(db)
    .await?;
    Ok(candidate.is_some_and(|(nonce, mac)| recovery.mac(nonce, code).verify_slice(&mac).is_ok()))
}

fn duplicate_email() -> Error {
    Error::conflict("This email is already linked to another account.")
}

pub(crate) async fn email(State(app): State<App>, auth: Auth) -> Result<Json<Option<String>>> {
    let email = sqlx::query_scalar("SELECT recovery_email FROM accounts WHERE id = $1")
        .bind(auth.user_id)
        .fetch_one(&app.db)
        .await?;
    Ok(Json(email))
}

pub(crate) async fn send_binding_code(
    State(app): State<App>,
    auth: Auth,
    ip: RecoveryIp,
    Json(input): Json<EmailRequest>,
) -> Result<StatusCode> {
    let recovery = configured(&app)?;
    limit_ip(&app, ip, "ip-send", 25).await?;
    let email = normalized_email(&input.email)?;
    let account = auth.user_id;
    let hash = check_password(&app, account, input.password).await?;
    let mut tx = app.db.begin().await?;
    let (current_hash, current_email) = lock_account(&mut tx, account)
        .await?
        .ok_or_else(Error::unauthorized)?;
    auth.require(&mut tx).await?;
    if current_hash != hash {
        return Err(wrong_password());
    }
    if current_email.as_deref() == Some(&email) {
        return Err(Error::bad(
            "This email is already verified for your account.",
        ));
    }
    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE recovery_email = $1)")
            .bind(&email)
            .fetch_one(&mut *tx)
            .await?;
    if taken {
        return Err(duplicate_email());
    }
    let delivery = reserve_code(&mut tx, recovery, account, email, BIND)
        .await?
        .ok_or_else(limited)?;
    tx.commit().await?;
    recovery.deliver(&app.db, delivery).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn bind(
    State(app): State<App>,
    auth: Auth,
    ip: RecoveryIp,
    Json(input): Json<EmailVerification>,
) -> Result<Json<String>> {
    let recovery = configured(&app)?;
    limit_ip(&app, ip, "ip-verify", 60).await?;
    let email = normalized_email(&input.email)?;
    let account = auth.user_id;
    let mut tx = app.db.begin().await?;
    lock_account(&mut tx, account)
        .await?
        .ok_or_else(Error::unauthorized)?;
    auth.require(&mut tx).await?;
    if !check_code(&mut tx, recovery, account, BIND, &email, &input.code).await? {
        tx.commit().await?;
        return Err(invalid_code());
    }
    set_email(&mut tx, account, Some(&email)).await?;
    tx.commit().await?;
    Ok(Json(email))
}

pub(crate) async fn unbind(
    State(app): State<App>,
    auth: Auth,
    ip: RecoveryIp,
    Json(input): Json<CurrentPassword>,
) -> Result<StatusCode> {
    limit_ip(&app, ip, "ip-unbind", 25).await?;
    let account = auth.user_id;
    let hash = check_password(&app, account, input.password).await?;
    let mut tx = app.db.begin().await?;
    let (current_hash, _) = lock_account(&mut tx, account)
        .await?
        .ok_or_else(Error::unauthorized)?;
    auth.require(&mut tx).await?;
    if current_hash != hash {
        return Err(wrong_password());
    }
    set_email(&mut tx, account, None).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_email(db: &mut PgConnection, account: Uuid, email: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE accounts SET recovery_email = $2 WHERE id = $1")
        .bind(account)
        .bind(email)
        .execute(&mut *db)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .is_some_and(|error| error.is_unique_violation())
            {
                duplicate_email()
            } else {
                error.into()
            }
        })?;
    clear_codes(db, account).await
}

async fn clear_codes(db: &mut PgConnection, account: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM account_recovery_codes WHERE account_id = $1")
        .bind(account)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn send_reset_code(
    State(app): State<App>,
    ip: RecoveryIp,
    Json(input): Json<ResetRequest>,
) -> Result<StatusCode> {
    let recovery = configured(&app)?.clone();
    limit_ip(&app, ip, "ip-send", 25).await?;
    let id = identifier(&input.identifier)?;
    if !allow(&app.db, "reset-identifier", &id, 60, 1).await? {
        return Err(limited());
    }
    // Respond before account lookup or delivery so their timing cannot reveal an account.
    tokio::spawn(async move {
        let _ = deliver_reset_code(&app.db, &recovery, &id).await;
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn deliver_reset_code(db: &PgPool, recovery: &Recovery, id: &str) -> Result<()> {
    let Some((account, email)) = lookup(db, id).await? else {
        return Ok(());
    };
    let mut tx = db.begin().await?;
    let current = lock_account(&mut tx, account)
        .await?
        .and_then(|(_, email)| email);
    if current.as_deref() == Some(&email)
        && let Some(delivery) = reserve_code(&mut tx, recovery, account, email, RESET).await?
    {
        tx.commit().await?;
        recovery.deliver(db, delivery).await?;
    }
    Ok(())
}

pub(crate) async fn verify_reset_code(
    State(app): State<App>,
    ip: RecoveryIp,
    Json(input): Json<ResetVerification>,
) -> Result<Json<Uuid>> {
    let recovery = configured(&app)?;
    limit_ip(&app, ip, "ip-verify", 60).await?;
    let id = identifier(&input.identifier)?;
    let (account, email) = lookup(&app.db, &id).await?.ok_or_else(invalid_code)?;
    let mut tx = app.db.begin().await?;
    let current = lock_account(&mut tx, account)
        .await?
        .and_then(|(_, email)| email);
    if current.as_deref() != Some(&email) {
        return Err(invalid_code());
    }
    if !check_code(&mut tx, recovery, account, RESET, &email, &input.code).await? {
        tx.commit().await?;
        return Err(invalid_code());
    }
    let grant = Uuid::new_v4();
    let hash = Sha256::digest(grant.as_bytes());
    sqlx::query("UPDATE account_recovery_codes SET code_mac = NULL, grant_hash = $2,
        expires_at = clock_timestamp() + make_interval(mins => $3) WHERE account_id = $1 AND purpose = 'reset'")
        .bind(account).bind(hash.as_slice()).bind(GRANT_MINUTES).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(grant))
}

fn invalid_grant() -> Error {
    Error::bad("The reset authorization has expired or was used. Request a new code.")
}

pub(crate) async fn reset_password(
    State(app): State<App>,
    ip: RecoveryIp,
    Json(input): Json<NewPassword>,
) -> Result<StatusCode> {
    limit_ip(&app, ip, "ip-reset", 20).await?;
    if !accounts::valid_new_password(&input.password) {
        return Err(Error::bad(
            "Use a password of at least 12 characters (256 bytes maximum).",
        ));
    }
    let hash = Sha256::digest(input.grant.as_bytes());
    let (account, email): (Uuid, String) = sqlx::query_as(
        "SELECT account_id, email FROM account_recovery_codes
        WHERE grant_hash = $1 AND purpose = 'reset' AND expires_at > clock_timestamp()",
    )
    .bind(hash.as_slice())
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(invalid_grant)?;
    let password_hash = accounts::hash_password(&app, input.password).await?;

    let mut tx = app.db.begin().await?;
    // Serialize with password and QR sign-in before revoking the account's sessions.
    lock_message_feed(&mut tx).await?;
    let current = lock_account(&mut tx, account)
        .await?
        .and_then(|(_, email)| email);
    if current.as_deref() != Some(&email) {
        return Err(invalid_grant());
    }
    let consumed = sqlx::query(
        "DELETE FROM account_recovery_codes
        WHERE account_id = $1 AND grant_hash = $2 AND expires_at > clock_timestamp()",
    )
    .bind(account)
    .bind(hash.as_slice())
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !consumed {
        return Err(invalid_grant());
    }
    sqlx::query("UPDATE accounts SET password_hash = $2 WHERE id = $1")
        .bind(account)
        .bind(password_hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE account_id = $1")
        .bind(account)
        .execute(&mut *tx)
        .await?;
    clear_codes(&mut tx, account).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
