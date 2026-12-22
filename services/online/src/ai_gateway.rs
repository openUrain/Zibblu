//! Two fixed AI operations. Only Account logins receive a temporary, session-bound grant.
//! Neither the Zibblu session token nor caller-provided URLs/headers go to the Gateway.
use crate::{App, Auth, Error, Result};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use reqwest::RequestBuilder;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;
use zibblu_core::AiQuota;

pub(crate) const MAX_BODY: usize = 12 * 1024 * 1024;
const MAX_RESPONSE: usize = 512 * 1024;
const MAX_SESSIONS: usize = 1024;
const BASE: &str = "http://gateway/v1";

fn unavailable() -> Error {
    Error(
        StatusCode::SERVICE_UNAVAILABLE,
        "openUrain AI is unavailable.",
    )
}
fn reconnect() -> Error {
    Error(
        StatusCode::FORBIDDEN,
        "Sign in again with openUrain Account to use AI.",
    )
}

pub(crate) struct Access {
    bearer: Zeroizing<String>,
    subject: String,
    user: Uuid,
    expires: Instant,
}

impl Access {
    pub(crate) fn new(token: String, seconds: u64, subject: String, user: Uuid) -> Option<Self> {
        if seconds == 0
            || !(16..=16384).contains(&token.len())
            || !token.bytes().all(|b| b.is_ascii_graphic())
            || subject.is_empty()
        {
            return None;
        }
        Some(Self {
            bearer: Zeroizing::new(token),
            subject,
            user,
            expires: Instant::now() + Duration::from_secs(seconds.min(86400)),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Relay {
    pub(crate) project: String,
    http: reqwest::Client,
    sessions: Arc<Mutex<HashMap<Vec<u8>, Arc<Access>>>>,
}

impl Relay {
    pub(crate) fn from_env(project: Option<&str>) -> anyhow::Result<Option<Self>> {
        let socket = std::env::var_os("ZIBBLU_AI_GATEWAY_SOCKET");
        match (project, socket) {
            (None, None) => Ok(None),
            #[cfg(unix)]
            (Some(project), Some(path)) => {
                let path = std::path::PathBuf::from(path);
                anyhow::ensure!(
                    path.is_absolute(),
                    "AI requires an absolute Unix socket path"
                );
                Ok(Some(Self::new(project, path)?))
            }
            _ => anyhow::bail!("AI requires an Account audience and a private Unix socket"),
        }
    }

    #[cfg(unix)]
    pub(crate) fn new(project: &str, path: std::path::PathBuf) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .unix_socket(path)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(125))
            .build()?;
        Ok(Self {
            project: project.to_owned(),
            http,
            sessions: Arc::default(),
        })
    }

    pub(crate) fn bind(&self, hash: Vec<u8>, grant: Access) {
        if let Ok(mut active) = self.sessions.lock() {
            active.retain(|_, entry| entry.expires > Instant::now());
            if active.len() < MAX_SESSIONS && grant.expires > Instant::now() {
                active.insert(hash, Arc::new(grant));
            }
        }
    }

    pub(crate) fn forget(&self, hash: &[u8]) {
        if let Ok(mut active) = self.sessions.lock() {
            active.remove(hash);
        }
    }

    fn access(&self, auth: &Auth) -> Result<Arc<Access>> {
        let mut active = self.sessions.lock().map_err(|_| unavailable())?;
        active.retain(|_, entry| entry.expires > Instant::now());
        active
            .get(&auth.token_hash)
            .filter(|entry| entry.user == auth.user_id)
            .cloned()
            .ok_or_else(reconnect)
    }

    async fn request<T: DeserializeOwned>(
        &self,
        grant: &Access,
        http: RequestBuilder,
    ) -> Result<T> {
        if grant.expires <= Instant::now() {
            return Err(reconnect());
        }
        let mut response = http
            .bearer_auth(grant.bearer.as_str())
            .send()
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(reconnect()),
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(Error(StatusCode::TOO_MANY_REQUESTS, "AI limit reached."));
            }
            StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => {
                return Err(Error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "This model cannot process that request.",
                ));
            }
            StatusCode::CONFLICT => {
                return Err(Error::conflict("This AI request was already submitted."));
            }
            _ => return Err(unavailable()),
        }
        let mut bytes = Vec::new();
        while let Some(part) = response.chunk().await.map_err(|_| unavailable())? {
            if part.len() > MAX_RESPONSE - bytes.len() {
                return Err(unavailable());
            }
            bytes.extend_from_slice(&part);
        }
        serde_json::from_slice(&bytes).map_err(|_| unavailable())
    }

    async fn verified(&self, auth: &Auth) -> Result<Arc<Access>> {
        let access = self.access(auth)?;
        let session: Value = self
            .request(&access, self.http.get(format!("{BASE}/session")))
            .await?;
        if session["isolated"] != false
            || session["product"] != "zibblu"
            || session["subject"].as_str() != Some(access.subject.as_str())
        {
            return Err(reconnect());
        }
        Ok(access)
    }

    async fn quota(&self, access: &Access) -> Result<AiQuota> {
        self.request(access, self.http.get(format!("{BASE}/me")))
            .await
    }
}

fn relay(app: &App) -> Result<&Relay> {
    app.account_sign_in
        .as_ref()
        .and_then(|c| c.ai.as_ref())
        .ok_or_else(unavailable)
}

pub(crate) async fn quota(State(app): State<App>, auth: Auth) -> Result<Json<AiQuota>> {
    let ai = relay(&app)?;
    let access = ai.verified(&auth).await?;
    ai.quota(&access).await.map(Json)
}

fn prepare(payload: &[u8], quota: &AiQuota) -> Result<Vec<u8>> {
    let invalid = || Error::bad("Unsupported AI request.");
    let mut body: Value = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if quota.paused {
        return Err(unavailable());
    }
    if quota.exhausted {
        return Err(Error(StatusCode::TOO_MANY_REQUESTS, "AI limit reached."));
    }
    if body.as_object().ok_or_else(invalid)?.keys().any(|key| {
        !matches!(
            key.as_str(),
            "messages" | "model" | "max_tokens" | "tools" | "tool_choice"
        )
    }) || body["messages"].as_array().is_none_or(Vec::is_empty)
    {
        return Err(invalid());
    }
    let model = quota
        .models
        .iter()
        .find(|m| Some(m.id.as_str()) == body["model"].as_str())
        .ok_or_else(invalid)?;
    if body.get("tools").is_some() && !model.capabilities.iter().any(|s| s == "tools") {
        return Err(invalid());
    }
    let limit = body["max_tokens"]
        .as_u64()
        .filter(|n| (1..=4096).contains(n))
        .ok_or_else(invalid)?;
    body["max_tokens"] = json!(limit.min(model.max_output as u64));
    let bytes = serde_json::to_vec(&body).map_err(|_| invalid())?;
    if bytes.len() > MAX_BODY {
        return Err(invalid());
    }
    Ok(bytes)
}

pub(crate) async fn complete(
    State(app): State<App>,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Json<Value>> {
    if headers.get_all("idempotency-key").iter().count() != 1 {
        return Err(Error::bad("Missing AI request ID."));
    }
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|k| {
            k.len() == 32
                && k.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        .ok_or_else(|| Error::bad("Missing AI request ID."))?;
    let ai = relay(&app)?;
    let access = ai.verified(&auth).await?;
    let quota = ai.quota(&access).await?;
    let request = prepare(&payload, &quota)?;
    // Do not let a logout or revocation during discovery authorize delivery.
    auth.require(&mut *app.db.acquire().await?).await?;
    if !Arc::ptr_eq(&access, &ai.access(&auth)?) {
        return Err(reconnect());
    }
    let result: Value = ai
        .request(
            &access,
            ai.http
                .post(format!("{BASE}/chat/completions"))
                .header("Content-Type", "application/json")
                .header("Idempotency-Key", key)
                .body(request),
        )
        .await?;
    let choice = &result["choices"][0];
    if choice["message"]["role"] != "assistant" {
        return Err(unavailable());
    }
    Ok(Json(
        json!({"choices":[{"finish_reason":choice["finish_reason"],"message":{
            "role":"assistant","content":choice["message"]["content"],"tool_calls":choice["message"]["tool_calls"]
        }}]}),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn grants_are_bound_to_one_session_and_account() {
        let ai = Relay::new("project", "/test-only/socket".into()).unwrap();
        let mut auth = Auth {
            user_id: Uuid::new_v4(),
            device_id: Uuid::new_v4(),
            token_hash: vec![1; 32],
            expires_at: i64::MAX,
            platform: "linux".into(),
        };
        let key = auth.token_hash.clone();
        let grant = || {
            Access::new(
                "synthetic-session".to_owned(),
                60,
                "subject".into(),
                auth.user_id,
            )
            .unwrap()
        };
        ai.bind(key.clone(), grant());
        assert!(ai.access(&auth).is_ok());
        auth.token_hash = vec![2; 32];
        assert!(ai.access(&auth).is_err());
        auth.token_hash = key.clone();
        ai.forget(&key);
        assert!(ai.access(&auth).is_err());
        let mut expired = grant();
        expired.expires = Instant::now();
        ai.bind(key.clone(), expired);
        assert!(ai.access(&auth).is_err());
        ai.bind(key, grant());
        auth.user_id = Uuid::new_v4();
        assert!(ai.access(&auth).is_err());
    }

    #[test]
    fn bounded_interactive_lane_and_public_quota_only() {
        let quota:AiQuota = serde_json::from_value(json!({
            "used_percent":10.5,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "paused":false,"exhausted":false,"weekly":25,"providers":["private"],
            "models":[{"id":"general","name":"General","family":"gemini","capabilities":[],"max_output":300,"input_rate":1}]
        })).unwrap();
        let encoded = serde_json::to_string(&quota).unwrap();
        for hidden in ["weekly", "private", "input_rate"] {
            assert!(!encoded.contains(hidden));
        }
        let mut payload = json!({"model":"general","max_tokens":4096,"messages":[{"role":"user","content":"ok"}]});
        let request = prepare(payload.to_string().as_bytes(), &quota)
            .ok()
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&request).unwrap()["max_tokens"],
            300
        );
        for extra in [
            json!({"lane":"research"}),
            json!({"stream":true}),
            json!({"model":"disabled"}),
            json!({"messages":[]}),
            json!({"api_base":"no"}),
            json!({"tools":[]}),
        ] {
            let mut modified = payload.clone();
            modified
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(prepare(modified.to_string().as_bytes(), &quota).is_err());
        }
        payload["max_tokens"] = json!(0);
        assert!(prepare(payload.to_string().as_bytes(), &quota).is_err());
    }

    #[tokio::test]
    async fn refuses_incorrect_subject_product_and_isolated_mode() {
        use axum::{Router, routing::get};
        let root = tempfile::tempdir().unwrap();
        for (i, bad) in [
            json!({"subject":"other","product":"zibblu","isolated":false}),
            json!({"subject":"mine","product":"console","isolated":false}),
            json!({"subject":"mine","product":"zibblu","isolated":true}),
        ]
        .into_iter()
        .enumerate()
        {
            let path = root.path().join(i.to_string());
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let server = Router::new().route("/v1/session", get(move || async move { Json(bad) }));
            let task = tokio::spawn(async move {
                axum::serve(listener, server).await.unwrap();
            });
            let ai = Relay::new("project", path).unwrap();
            let auth = Auth {
                user_id: Uuid::new_v4(),
                device_id: Uuid::new_v4(),
                token_hash: vec![1; 32],
                expires_at: i64::MAX,
                platform: "linux".into(),
            };
            ai.bind(
                auth.token_hash.clone(),
                Access::new("synthetic-session".into(), 60, "mine".into(), auth.user_id).unwrap(),
            );
            assert!(matches!(
                ai.verified(&auth).await,
                Err(Error(StatusCode::FORBIDDEN, _))
            ));
            task.abort();
        }
    }
}
