use crate::{App, Error, Result, accounts, chats::lock_message_feed, devices};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use zibblu_core::{ClientPlatform, Session, User};

const ISSUER: &str = "https://openurain.com";

const AUTH_URL: &str = "https://openurain.com/oauth/v2/authorize";
const TOKEN_URL: &str = "https://openurain.com/oauth/v2/token";
const JWKS_URL: &str = "https://openurain.com/oauth/v2/keys";
const LIFETIME: Duration = Duration::from_secs(300);
const GRANT_LIFETIME: Duration = Duration::from_secs(45);
const MAX_GRANTS: usize = 1024;

#[derive(Clone)]
pub(crate) struct AccountSignIn {
    pub(crate) ai: Option<crate::ai_gateway::Relay>,
    desktop_client: Option<String>,
    desktop_project: Option<String>,
    ios_client: Option<String>,
    ios_project: Option<String>,
    android_client: Option<String>,
    android_project: Option<String>,
    allow_approved_registration: bool,
    allow_public_registration: bool,
    http: reqwest::Client,
    pending: Arc<Mutex<HashMap<String, Pending>>>,
    upstream: Arc<tokio::sync::Semaphore>,
    grants: Arc<Mutex<HashMap<String, Grant>>>,
}

struct Grant {
    access: Option<crate::ai_gateway::Access>,
    user: User,
    challenge: String,
    platform: ClientPlatform,
    started: Instant,
    retired_retry_used: bool,
}

#[derive(Serialize)]
pub(crate) struct Authorized {
    user: User,
    grant: String,
}

#[derive(Deserialize)]
pub(crate) struct Redeem {
    grant: String,
    verifier: String,
    device_key: String,
}

struct Pending {
    nonce: String,
    challenge: String,
    device: Vec<u8>,
    platform: ClientPlatform,
    started: Instant,
}

#[derive(Deserialize)]
pub(crate) struct Start {
    challenge: String,
    device_key: String,
    platform: ClientPlatform,
}

#[derive(Serialize)]
pub(crate) struct Started {
    authorization_url: String,
    state: String,
}

#[derive(Deserialize)]
pub(crate) struct Finish {
    code: String,
    state: String,
    verifier: String,
    device_key: String,
}

impl AccountSignIn {
    pub(crate) fn from_env() -> anyhow::Result<Option<Self>> {
        fn id_env(name: &str) -> anyhow::Result<Option<String>> {
            match env::var(name) {
                Ok(value) => {
                    anyhow::ensure!(
                        protocol_value(&value, 1, 200),
                        "Invalid dedicated Account client or project ID"
                    );
                    Ok(Some(value))
                }
                Err(env::VarError::NotPresent) => Ok(None),
                Err(error) => Err(error.into()),
            }
        }
        let desktop_client = id_env("ZIBBLU_ACCOUNT_OIDC_CLIENT_ID")?;
        let desktop_project = id_env("ZIBBLU_ACCOUNT_OIDC_DESKTOP_PROJECT_ID")?;
        let ai_project = id_env("ZIBBLU_AI_PROJECT_ID")?;
        let ai = crate::ai_gateway::Relay::from_env(ai_project.as_deref())?;
        let ios_client = id_env("ZIBBLU_ACCOUNT_OIDC_IOS_CLIENT_ID")?;
        let ios_project = id_env("ZIBBLU_ACCOUNT_OIDC_IOS_PROJECT_ID")?;
        let android_client = id_env("ZIBBLU_ACCOUNT_OIDC_ANDROID_CLIENT_ID")?;
        let android_project = id_env("ZIBBLU_ACCOUNT_OIDC_ANDROID_PROJECT_ID")?;
        anyhow::ensure!(
            (desktop_project.is_none() || desktop_client.is_some())
                && (ios_project.is_none() || ios_client.is_some())
                && (android_project.is_none() || android_client.is_some()),
            "Each Account project requires its corresponding client ID"
        );
        let configured: Vec<_> = [
            &desktop_client,
            &ios_client,
            &android_client,
            &desktop_project,
            &ios_project,
            &android_project,
        ]
        .into_iter()
        .flatten()
        .collect();
        if configured.is_empty() {
            anyhow::ensure!(ai.is_none(), "AI service requires Account sign-in");
            return Ok(None);
        }
        anyhow::ensure!(
            ai_project.as_ref().is_none_or(|p| !configured.contains(&p)),
            "AI and Account client/project IDs must be distinct"
        );
        anyhow::ensure!(
            configured
                .iter()
                .enumerate()
                .all(|(index, id)| !configured[..index].contains(id)),
            "Account client and project IDs must be distinct"
        );
        let http = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()?;
        Ok(Some(Self {
            ai,
            desktop_client,
            desktop_project,
            ios_client,
            ios_project,
            android_client,
            android_project,
            allow_approved_registration: env::var("ZIBBLU_ACCOUNT_APPROVED_REGISTRATION")
                .as_deref()
                == Ok("1"),
            allow_public_registration: env::var("ZIBBLU_ACCOUNT_PUBLIC_REGISTRATION").as_deref()
                == Ok("1"),
            http,
            pending: Arc::default(),
            grants: Arc::default(),
            upstream: Arc::new(tokio::sync::Semaphore::new(8)),
        }))
    }

    fn client(&self, platform: ClientPlatform) -> Result<&str> {
        match platform {
            ClientPlatform::Windows | ClientPlatform::Linux => &self.desktop_client,
            ClientPlatform::Ios => &self.ios_client,
            ClientPlatform::Android => &self.android_client,
        }
        .as_deref()
        .ok_or_else(Error::missing)
    }

    pub(crate) fn renewal_client(&self, platform: &str) -> Result<&str> {
        self.client(match platform {
            "windows" => ClientPlatform::Windows,
            "linux" => ClientPlatform::Linux,
            "ios" => ClientPlatform::Ios,
            "android" => ClientPlatform::Android,
            _ => return Err(Error::unauthorized()),
        })
    }

    pub(crate) async fn renew(
        &self,
        client: &str,
        token: &str,
        subject: String,
        user: Uuid,
    ) -> Result<crate::ai_gateway::Access> {
        #[derive(Deserialize)]
        struct Renewed {
            access_token: String,
            refresh_token: String,
            expires_in: u64,
        }
        #[cfg(not(test))]
        let url = TOKEN_URL;
        #[cfg(test)]
        let url = "http://account/oauth/v2/token";
        let _permit = self
            .upstream
            .acquire()
            .await
            .map_err(|_| Error::internal())?;
        let response = self
            .http
            .post(url)
            .form(&[
                ("client_id", client),
                ("grant_type", "refresh_token"),
                ("refresh_token", token),
            ])
            .send()
            .await
            .map_err(|_| Error(StatusCode::SERVICE_UNAVAILABLE, "Account is unavailable."))?;
        let login = || {
            Error(
                StatusCode::FORBIDDEN,
                "Sign in again with openUrain Account to use AI.",
            )
        };
        if response.status().is_server_error() || response.status() == StatusCode::TOO_MANY_REQUESTS
        {
            return Err(Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Account is unavailable.",
            ));
        }
        let fresh: Renewed = bounded_json(response).await.map_err(|_| login())?;
        let mut access =
            crate::ai_gateway::Access::new(fresh.access_token, fresh.expires_in, subject, user)
                .ok_or_else(login)?;
        access.renewal = Some(zeroize::Zeroizing::new(fresh.refresh_token));
        Ok(access)
    }

    fn project(&self, platform: ClientPlatform) -> Option<&str> {
        match platform {
            ClientPlatform::Windows | ClientPlatform::Linux => self.desktop_project.as_deref(),
            ClientPlatform::Ios => self.ios_project.as_deref(),
            ClientPlatform::Android => self.android_project.as_deref(),
        }
    }
}

fn protocol_value(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
}

fn random_value() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

#[derive(Deserialize)]
pub(crate) struct Availability {
    platform: ClientPlatform,
}

fn available(app: &App, platform: ClientPlatform) -> Result<StatusCode> {
    app.account_sign_in
        .as_ref()
        .ok_or_else(Error::missing)?
        .client(platform)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn availability(State(app): State<App>) -> Result<StatusCode> {
    available(&app, ClientPlatform::Windows)
}

pub(crate) async fn mobile_availability(
    State(app): State<App>,
    Query(input): Query<Availability>,
) -> Result<StatusCode> {
    if !input.platform.is_mobile() {
        return Err(Error::missing());
    }
    available(&app, input.platform)
}

pub(crate) async fn start(
    State(app): State<App>,
    Json(input): Json<Start>,
) -> Result<Json<Started>> {
    let config = app.account_sign_in.as_ref().ok_or_else(Error::missing)?;
    let client_id = config.client(input.platform)?;
    let device = devices::credential_hash(&input.device_key)?;
    if !protocol_value(&input.challenge, 43, 43)
        || URL_SAFE_NO_PAD
            .decode(&input.challenge)
            .map_or(true, |bytes| bytes.len() != 32)
    {
        return Err(Error::bad("Unsupported Account sign-in request."));
    }
    let state = random_value();
    let nonce = random_value();
    let mut url = reqwest::Url::parse(AUTH_URL).map_err(|_| Error::internal())?;
    let scope = config.ai.as_ref().map_or_else(
        || "openid email".to_owned(),
        |ai| {
            format!(
                "openid email {}urn:zitadel:iam:org:project:id:{}:aud",
                if ai.rotates() { "offline_access " } else { "" },
                ai.project
            )
        },
    );
    url.query_pairs_mut().extend_pairs([
        ("client_id", client_id),
        ("redirect_uri", input.platform.account_callback()),
        ("response_type", "code"),
        ("scope", &scope),
        ("state", &state),
        ("nonce", &nonce),
        ("code_challenge", &input.challenge),
        ("code_challenge_method", "S256"),
    ]);
    let mut awaiting = config.pending.lock().map_err(|_| Error::internal())?;
    awaiting.retain(|_, item| item.started.elapsed() < LIFETIME && item.device != device);
    if awaiting.len() >= 1024 {
        return Err(Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Account sign-in is busy. Try again shortly.",
        ));
    }
    awaiting.insert(
        state.clone(),
        Pending {
            nonce,
            challenge: input.challenge,
            device,
            platform: input.platform,
            started: Instant::now(),
        },
    );
    Ok(Json(Started {
        authorization_url: url.into(),
        state,
    }))
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<RsaJwk>,
}

#[derive(Deserialize)]
struct RsaJwk {
    kid: Option<String>,
    alg: Option<String>,
    kty: String,
    #[serde(rename = "use")]
    usage: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Aud {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Aud,
    azp: Option<String>,
    iat: u64,
    nonce: String,
    email: Option<String>,
    email_verified: Option<bool>,
}

#[cfg(test)]
fn validate_identity(
    id_token: &str,
    set: KeySet,
    client: &str,
    project: Option<&str>,
    nonce: &str,
) -> Result<Claims> {
    validate_for_projects(id_token, set, client, project, None, nonce)
}

fn validate_for_projects(
    id_token: &str,
    set: KeySet,
    client: &str,
    project: Option<&str>,
    gateway: Option<&str>,
    nonce: &str,
) -> Result<Claims> {
    let invalid = Error::unauthorized;
    let header = decode_header(id_token).map_err(|_| invalid())?;
    if header.alg != Algorithm::RS256 {
        return Err(invalid());
    }
    let kid = header.kid.ok_or_else(invalid)?;
    let mut matching = set
        .keys
        .iter()
        .filter(|key| key.kid.as_deref() == Some(kid.as_str()));
    let key = matching.next().ok_or_else(invalid)?;
    if matching.next().is_some()
        || key.kty != "RSA"
        || key.alg.as_deref().is_some_and(|alg| alg != "RS256")
        || key.usage.as_deref().is_some_and(|usage| usage != "sig")
    {
        return Err(invalid());
    }
    let n = key.n.as_deref().ok_or_else(invalid)?;
    let e = key.e.as_deref().ok_or_else(invalid)?;
    if URL_SAFE_NO_PAD
        .decode(n)
        .map_or(true, |bytes| bytes.len() < 256 || bytes.len() > 1024)
    {
        return Err(invalid());
    }
    let decoder = DecodingKey::from_rsa_components(n, e).map_err(|_| invalid())?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[client]);
    validation.set_required_spec_claims(&["iss", "sub", "aud", "exp", "iat"]);
    validation.validate_nbf = true;
    validation.leeway = 30;
    let claims = decode::<Claims>(id_token, &decoder, &validation)
        .map_err(|_| invalid())?
        .claims;
    let audiences = match &claims.aud {
        Aud::Single(one) => std::slice::from_ref(one),
        Aud::Multiple(many) => many.as_slice(),
    };
    // A dedicated ZITADEL project adds its own ID to the ID token audience.
    // Never authorize other project clients or silently fall back to singleton mode.
    let valid_audience = match (project, audiences, claims.azp.as_deref()) {
        // Only the configured extra audience may accompany this client's own project.
        (Some(project), [_, _, _], Some(azp)) => gateway.is_some_and(|ai| {
            client != project
                && ai != client
                && ai != project
                && azp == client
                && [client, project, ai]
                    .iter()
                    .all(|expected| audiences.iter().any(|value| value == *expected))
        }),
        (Some(project), [a, b], Some(azp)) => {
            project != client
                && azp == client
                && ((a == client && b == project) || (a == project && b == client))
        }
        (None, [aud], azp) => aud == client && azp.is_none_or(|azp| azp == client),
        _ => false,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::internal())?
        .as_secs();
    if claims.iss != ISSUER
        || !valid_audience
        || claims.nonce != nonce
        || claims.iat > now + 30
        || claims.iat.saturating_add(330) < now
        || claims.sub.trim().is_empty()
        || claims.sub.len() > 255
    {
        return Err(invalid());
    }
    Ok(claims)
}

async fn bounded_json<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T> {
    if !response.status().is_success() {
        return Err(Error::unauthorized());
    }
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::unauthorized())? {
        if raw.len() + chunk.len() > 64 * 1024 {
            return Err(Error::unauthorized());
        }
        raw.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&raw).map_err(|_| Error::unauthorized())
}

pub(crate) async fn finish(
    State(app): State<App>,
    Json(input): Json<Finish>,
) -> Result<Json<Authorized>> {
    let config = app.account_sign_in.as_ref().ok_or_else(Error::missing)?;
    let device = devices::credential_hash(&input.device_key)?;
    if !protocol_value(&input.verifier, 43, 128)
        || !protocol_value(&input.state, 64, 64)
        || input.code.is_empty()
        || input.code.len() > 2048
        || !input.code.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Error::unauthorized());
    }
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(input.verifier.as_bytes()));
    let _permit = config.upstream.clone().try_acquire_owned().map_err(|_| {
        Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Account sign-in is busy. Try again shortly.",
        )
    })?;
    let pending = {
        let mut waiting = config.pending.lock().map_err(|_| Error::internal())?;
        match waiting.get(&input.state) {
            Some(saved)
                if saved.started.elapsed() < LIFETIME
                    && saved.device == device
                    && saved.challenge == challenge =>
            {
                waiting
                    .remove(&input.state)
                    .ok_or_else(Error::unauthorized)?
            }
            _ => return Err(Error::unauthorized()),
        }
    };
    let client_id = config.client(pending.platform)?;
    let token = bounded_json::<TokenResponse>(
        config
            .http
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("redirect_uri", pending.platform.account_callback()),
                ("code", &input.code),
                ("code_verifier", &input.verifier),
            ])
            .send()
            .await
            .map_err(|_| Error::unauthorized())?,
    )
    .await?;
    let keys = bounded_json::<KeySet>(
        config
            .http
            .get(JWKS_URL)
            .send()
            .await
            .map_err(|_| Error::unauthorized())?,
    )
    .await?;
    let claims = validate_for_projects(
        &token.id_token,
        keys,
        client_id,
        config.project(pending.platform),
        config.ai.as_ref().map(|ai| ai.project.as_str()),
        &pending.nonce,
    )?;
    // Argon2 is intentionally outside the global message-feed transaction for public sign-ups.
    // This lookup is only a work hint; the identity and admission are checked again under lock.
    let public_password_hash = if config.allow_public_registration
        && claims.email_verified == Some(true)
        && claims.email.is_some()
        && !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM openurain_account_identities WHERE issuer=$1 AND subject=$2)")
            .bind(&claims.iss)
            .bind(&claims.sub)
            .fetch_one(&app.db)
            .await?
    {
        Some(accounts::hash_password(&app, random_value()).await?)
    } else {
        None
    };
    let mut tx = app.db.begin().await?;
    lock_message_feed(&mut tx).await?;
    let id: Option<Uuid> = sqlx::query_scalar("SELECT link_openurain_legacy_account($1,$2,$3,$4)")
        .bind(&claims.iss)
        .bind(&claims.sub)
        .bind(&claims.email)
        .bind(claims.email_verified)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .and_then(|e| e.code())
                .is_some_and(|code| code == "23505" || code == "23514")
            {
                Error::unauthorized()
            } else {
                error.into()
            }
        })?;
    let id = match id {
        Some(id) => id,
        None if (config.allow_approved_registration || config.allow_public_registration)
            && claims.email_verified == Some(true) =>
        {
            let email = claims.email.as_deref().ok_or_else(Error::unauthorized)?;
            let approved = if config.allow_approved_registration {
                sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM openurain_registration_approvals WHERE subject=$1 AND email=lower(btrim($2) COLLATE \"C\") AND used_by IS NULL AND expires_at > clock_timestamp())")
                    .bind(&claims.sub).bind(email).fetch_one(&mut *tx).await?
            } else {
                false
            };
            let provision = if approved {
                "SELECT provision_approved_openurain_account($1,$2,$3,true,$4,$5)"
            } else if config.allow_public_registration {
                "SELECT provision_public_openurain_account($1,$2,$3,true,$4,$5)"
            } else {
                return Err(Error::unauthorized());
            };
            let password_hash = match public_password_hash {
                Some(hash) => hash,
                None if config.allow_public_registration => return Err(Error::unauthorized()),
                None => accounts::hash_password(&app, random_value()).await?,
            };
            sqlx::query_scalar::<_, Option<Uuid>>(provision)
                .bind(&claims.iss)
                .bind(&claims.sub)
                .bind(email)
                .bind(Uuid::new_v4())
                .bind(password_hash)
                .fetch_one(&mut *tx)
                .await
                .map_err(|error| {
                    if error
                        .as_database_error()
                        .and_then(|e| e.code())
                        .is_some_and(|code| code == "23505" || code == "23514")
                    {
                        Error::unauthorized()
                    } else {
                        error.into()
                    }
                })?
                .ok_or_else(Error::unauthorized)?
        }
        None => return Err(Error::unauthorized()),
    };
    let handle =
        sqlx::query_scalar("SELECT handle FROM accounts WHERE id = $1 AND revoked_at IS NULL")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    let user = User { id, handle };
    tx.commit().await?;
    let mut grants = config.grants.lock().map_err(|_| Error::internal())?;
    grants.retain(|_, grant| grant.started.elapsed() < GRANT_LIFETIME);
    if grants.len() >= MAX_GRANTS {
        return Err(Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Account sign-in is busy. Try again shortly.",
        ));
    }
    let grant = random_value();
    grants.insert(
        grant.clone(),
        Grant {
            access: config.ai.as_ref().and_then(|_| {
                let mut access = crate::ai_gateway::Access::new(
                    token.access_token?,
                    token.expires_in?,
                    claims.sub,
                    user.id,
                )?;
                access.renewal = token.refresh_token.map(zeroize::Zeroizing::new);
                Some(access)
            }),
            user: user.clone(),
            challenge,
            platform: pending.platform,
            started: Instant::now(),
            retired_retry_used: false,
        },
    );
    Ok(Json(Authorized { user, grant }))
}

pub(crate) async fn redeem(
    State(app): State<App>,
    Json(input): Json<Redeem>,
) -> Result<Json<Session>> {
    let config = app.account_sign_in.as_ref().ok_or_else(Error::missing)?;
    let device = devices::credential_hash(&input.device_key)?;
    if !protocol_value(&input.grant, 64, 64) || !protocol_value(&input.verifier, 43, 128) {
        return Err(Error::unauthorized());
    }
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(input.verifier.as_bytes()));
    let mut grant = {
        let mut grants = config.grants.lock().map_err(|_| Error::internal())?;
        match grants.get(&input.grant) {
            Some(saved)
                if saved.started.elapsed() < GRANT_LIFETIME && saved.challenge == challenge =>
            {
                grants
                    .remove(&input.grant)
                    .ok_or_else(Error::unauthorized)?
            }
            _ => return Err(Error::unauthorized()),
        }
    };
    let mut tx = app.db.begin().await?;
    lock_message_feed(&mut tx).await?;
    let handle = sqlx::query_scalar(
        "SELECT handle FROM accounts WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(grant.user.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::unauthorized)?;
    let session = match accounts::issue_session(
        &mut tx,
        &app,
        User {
            id: grant.user.id,
            handle,
        },
        &device,
        grant.platform.as_str(),
    )
    .await
    {
        Ok(session) => session,
        // No session was issued. Release the transaction before restoring the
        // same verifier-bound grant for exactly one fresh installation attempt.
        Err(error) if error.0 == StatusCode::GONE && !grant.retired_retry_used => {
            tx.rollback().await?;
            grant.retired_retry_used = true;
            let mut grants = config.grants.lock().map_err(|_| Error::internal())?;
            grants.retain(|_, saved| saved.started.elapsed() < GRANT_LIFETIME);
            if grant.started.elapsed() >= GRANT_LIFETIME {
                return Err(Error::unauthorized());
            }
            if grants.len() >= MAX_GRANTS {
                return Err(Error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Account sign-in is busy. Try again shortly.",
                ));
            }
            grants.insert(input.grant, grant);
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    let hash = Sha256::digest(session.token.as_bytes()).to_vec();
    if let (Some(ai), Some(access)) = (config.ai.as_ref(), grant.access.as_mut()) {
        ai.remember(&mut tx, &hash, access, config.client(grant.platform)?)
            .await?;
    }
    tx.commit().await?;
    if let (Some(ai), Some(access)) = (config.ai.as_ref(), grant.access) {
        ai.bind(hash, access);
    }
    Ok(Json(session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use argon2::password_hash::rand_core::OsRng;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use rsa::{RsaPrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};
    use serde_json::{Value, json};

    #[tokio::test]
    #[ignore = "requires a disposable PostgreSQL database"]
    async fn account_sign_in_recovers_retired_installation_once() -> anyhow::Result<()> {
        let db = sqlx::PgPool::connect(&std::env::var("ZIBBLU_TEST_DATABASE_URL")?).await?;
        sqlx::migrate!().run(&db).await?;
        let config = AccountSignIn {
            ai: None,
            desktop_client: Some("retired-device-fixture".into()),
            desktop_project: None,
            ios_client: None,
            ios_project: None,
            android_client: None,
            android_project: None,
            allow_approved_registration: false,
            allow_public_registration: false,
            http: reqwest::Client::new(),
            pending: Arc::default(),
            upstream: Arc::new(tokio::sync::Semaphore::new(1)),
            grants: Arc::default(),
        };
        let app = App {
            db: db.clone(),
            password_work: Arc::new(tokio::sync::Semaphore::new(1)),
            lan_authority: Arc::new(crate::lan_credentials::Authority::load(&db).await?),
            retention: crate::retention::Retention::default(),
            recovery: None,
            account_sign_in: Some(config.clone()),
        };
        let id = Uuid::new_v4();
        let handle = format!("oidc_{}", &id.simple().to_string()[..12]);
        let user = User { id, handle };
        sqlx::query(
            "INSERT INTO accounts (id, handle, password_hash) VALUES ($1, $2, 'fixture-only')",
        )
        .bind(id)
        .bind(&user.handle)
        .execute(&db)
        .await?;

        let retired = random_value();
        let mut tx = db.begin().await?;
        let previous = accounts::issue_session(
            &mut tx,
            &app,
            user.clone(),
            &devices::credential_hash(&retired)
                .map_err(|e| anyhow::anyhow!("fixture credential: {}", e.0))?,
            "windows",
        )
        .await
        .map_err(|e| anyhow::anyhow!("fixture enrollment: {}", e.0))?;
        sqlx::query("UPDATE m1_devices SET retired_at = clock_timestamp() WHERE id = $1")
            .bind(previous.device_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        let verifier = random_value();
        let grant = random_value();
        config.grants.lock().unwrap().insert(
            grant.clone(),
            Grant {
                access: None,
                user,
                challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
                platform: ClientPlatform::Windows,
                started: Instant::now(),
                retired_retry_used: false,
            },
        );
        let request = |device_key: String| Redeem {
            grant: grant.clone(),
            verifier: verifier.clone(),
            device_key,
        };
        assert!(matches!(
            redeem(State(app.clone()), Json(request(retired))).await,
            Err(Error(StatusCode::GONE, _))
        ));
        let fresh = random_value();
        let Json(session) = redeem(State(app.clone()), Json(request(fresh.clone())))
            .await
            .map_err(|e| anyhow::anyhow!("fresh fixture redemption: {}", e.0))?;
        assert_eq!(session.user.id, id);
        assert_ne!(session.device_id, previous.device_id);
        assert!(matches!(
            redeem(State(app), Json(request(fresh))).await,
            Err(Error(StatusCode::UNAUTHORIZED, _))
        ));
        Ok(())
    }

    #[test]
    fn signed_provider_claims_are_bound_to_issuer_audience_nonce_and_key() {
        let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
        let der = private.to_pkcs1_der().unwrap();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture".into());
        let signer = EncodingKey::from_rsa_der(der.as_bytes());
        let signed = |value: &Value| encode(&header, value, &signer).unwrap();
        let jwk = json!({"n":URL_SAFE_NO_PAD.encode(private.n().to_bytes_be()), "e":URL_SAFE_NO_PAD.encode(private.e().to_bytes_be()),
            "kid":"fixture", "alg":"RS256", "kty":"RSA","use":"sig"});
        let keys = || serde_json::from_value::<KeySet>(json!({"keys":[jwk.clone()]})).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let good = json!({"iss":ISSUER,"sub":"test-user","aud":"zibblu-test","nonce":"expected","iat":now,"exp":now+90,
            "email":"owner@example.test","email_verified":true});
        let accepted = validate_identity(&signed(&good), keys(), "zibblu-test", None, "expected")
            .ok()
            .expect("valid signed fixture");
        assert_eq!(accepted.email_verified, Some(true));
        let mut zitadel = good.clone();
        zitadel["aud"] = json!(["zibblu-test", "dedicated-project"]);
        zitadel["azp"] = json!("zibblu-test");
        let verify_project = |claims: &Value| {
            validate_identity(
                &signed(claims),
                keys(),
                "zibblu-test",
                Some("dedicated-project"),
                "expected",
            )
        };
        assert!(verify_project(&zitadel).is_ok());
        zitadel["aud"] = json!(["dedicated-project", "zibblu-test"]);
        assert!(verify_project(&zitadel).is_ok());
        assert!(
            validate_identity(&signed(&zitadel), keys(), "zibblu-test", None, "expected").is_err()
        );
        assert!(verify_project(&good).is_err());
        let mut extra = zitadel.clone();
        let gateway = |claims: &Value| {
            validate_for_projects(
                &signed(claims),
                keys(),
                "zibblu-test",
                Some("dedicated-project"),
                Some("gateway-project"),
                "expected",
            )
        };
        assert!(gateway(&zitadel).is_ok());
        extra["aud"] = json!(["dedicated-project", "gateway-project", "zibblu-test"]);
        assert!(gateway(&extra).is_ok());
        assert!(verify_project(&extra).is_err());
        for aud in [
            json!(["gateway-project", "zibblu-test"]),
            json!(["dedicated-project", "unrelated", "zibblu-test"]),
            json!(["dedicated-project", "dedicated-project", "zibblu-test"]),
            json!(["gateway-project", "zibblu-test", "gateway-project"]),
            json!([
                "dedicated-project",
                "gateway-project",
                "zibblu-test",
                "other"
            ]),
        ] {
            extra["aud"] = aud;
            assert!(gateway(&extra).is_err());
        }
        extra["aud"] = json!(["gateway-project", "dedicated-project", "zibblu-test"]);
        extra["azp"] = json!("gateway-project");
        assert!(gateway(&extra).is_err());
        let mobile = AccountSignIn {
            ai: None,
            allow_public_registration: false,
            desktop_client: None,
            desktop_project: None,
            ios_client: Some("ios-application".into()),
            ios_project: Some("ios-project".into()),
            android_client: Some("android-application".into()),
            android_project: Some("android-project".into()),
            allow_approved_registration: false,
            http: reqwest::Client::new(),
            pending: Arc::default(),
            upstream: Arc::new(tokio::sync::Semaphore::new(1)),
            grants: Arc::default(),
        };
        for (platform, wrong_platform) in [
            (ClientPlatform::Ios, ClientPlatform::Android),
            (ClientPlatform::Android, ClientPlatform::Ios),
        ] {
            let client = mobile.client(platform).ok().unwrap();
            let project = mobile.project(platform).unwrap();
            let mut claims = good.clone();
            claims["aud"] = json!([project, client]);
            claims["azp"] = json!(client);
            assert!(
                validate_identity(&signed(&claims), keys(), client, Some(project), "expected")
                    .is_ok()
            );
            assert!(
                validate_identity(
                    &signed(&claims),
                    keys(),
                    client,
                    mobile.project(wrong_platform),
                    "expected"
                )
                .is_err()
            );
            claims["aud"] = json!([project, client, mobile.client(wrong_platform).ok().unwrap()]);
            assert!(
                validate_identity(&signed(&claims), keys(), client, Some(project), "expected")
                    .is_err()
            );
        }
        for invalid_audience in [
            json!(["dedicated-project"]),
            json!(["zibblu-test"]),
            json!(["zibblu-test", "wrong-project"]),
            json!(["wrong-client", "dedicated-project"]),
            json!(["zibblu-test", "zibblu-test"]),
            json!(["dedicated-project", "dedicated-project"]),
            json!(["zibblu-test", "dedicated-project", "other-app"]),
        ] {
            let mut invalid = zitadel.clone();
            invalid["aud"] = invalid_audience;
            assert!(verify_project(&invalid).is_err());
        }
        for (field, value) in [
            ("azp", Value::Null),
            ("azp", json!("dedicated-project")),
            ("azp", json!("other-app")),
            ("iss", json!("https://account.openurain.com")),
            ("nonce", json!("another-nonce")),
            ("email_verified", json!("true")),
        ] {
            let mut invalid = zitadel.clone();
            invalid[field] = value;
            assert!(verify_project(&invalid).is_err(), "{field}");
        }
        zitadel.as_object_mut().unwrap().remove("azp");
        assert!(verify_project(&zitadel).is_err());
        for (field, value) in [
            ("iss", json!("https://account.openurain.com")),
            ("aud", json!("different-app")),
            ("nonce", json!("different-nonce")),
            ("exp", json!(now.saturating_sub(31))),
            ("azp", json!("other-client")),
            ("aud", json!(["zibblu-test", "other-client"])),
            ("iat", json!(now + 60)),
            ("email_verified", json!("true")),
        ] {
            let mut altered = good.clone();
            altered[field] = value;
            assert!(
                validate_identity(&signed(&altered), keys(), "zibblu-test", None, "expected")
                    .is_err(),
                "{field}"
            );
        }
        let ambiguous =
            serde_json::from_value::<KeySet>(json!({"keys":[jwk.clone(),jwk.clone()]})).unwrap();
        assert!(
            validate_identity(&signed(&good), ambiguous, "zibblu-test", None, "expected").is_err()
        );
        let mut altered = signed(&good).into_bytes();
        let signature = altered.iter().rposition(|byte| *byte == b'.').unwrap() + 1;
        altered[signature] = if altered[signature] == b'A' {
            b'B'
        } else {
            b'A'
        };
        assert!(
            validate_identity(
                std::str::from_utf8(&altered).unwrap(),
                keys(),
                "zibblu-test",
                None,
                "expected"
            )
            .is_err()
        );
    }
}

#[cfg(all(test, unix))]
#[path = "ai_roundtrip.rs"]
mod ai_roundtrip;
