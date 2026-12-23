//! Fixed AI operations. Only verified Account logins can bind a session.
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

#[path = "ai_renewal.rs"]
mod renewal;

pub(crate) struct Access {
    pub(crate) renewal: Option<Zeroizing<String>>,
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
            renewal: None,
            subject,
            user,
            expires: Instant::now() + Duration::from_secs(seconds.min(86400)),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Relay {
    pub(crate) project: String,
    vault: Option<Arc<renewal::Vault>>,
    rotations: Arc<tokio::sync::Semaphore>,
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
                let mut relay = Self::new(project, path)?;
                relay.vault = renewal::Vault::from_env()?;
                Ok(Some(relay))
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
            vault: None,
            rotations: Arc::new(tokio::sync::Semaphore::new(2)),
            http,
            sessions: Arc::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn enable_test_rotation(&mut self) {
        self.vault = Some(Arc::new(renewal::Vault::new(&[41; 32]).unwrap()));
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
        let mut quota = self.request(access, self.http.get(format!("{BASE}/me"))).await?;
        project_efforts(&mut quota);
        Ok(quota)
    }
}

// Gateway IDs are opaque. Only advertise the intersection of documented
// provider levels and Gateway's chat contract for exact catalog names.
fn project_efforts(quota: &mut AiQuota) {
    const STANDARD: &[&str] = &["low", "medium", "high"];
    const OPTIONAL: &[&str] = &["none", "low", "medium", "high"];
    const TWO: &[&str] = &["low", "high"];
    for model in &mut quota.models {
        let levels: &[&str] = match (model.family.as_str(), model.name.as_str()) {
            ("openai", "gpt-5.6" | "gpt-5.6-sol" | "gpt-5.5" | "gpt-5.5-2026-04-23"
                | "gpt-5.4" | "gpt-5.4-2026-03-05" | "gpt-5.4-mini" | "gpt-5.4-mini-2026-03-17"
                | "gpt-5.4-nano" | "gpt-5.4-nano-2026-03-17"
                | "gpt-5.2" | "gpt-5.2-2025-12-11" | "gpt-5.1" | "gpt-5.1-2025-11-13") => OPTIONAL,
            ("openai", "gpt-5" | "gpt-5-mini" | "gpt-5-nano" | "o3") => STANDARD,
            ("deepseek", "deepseek-flash" | "deepseek-v4-pro") => TWO,
            ("gemini", "gemini-3-pro-preview") => TWO,
            ("gemini", "gemini-3-flash-preview" | "gemini-3.1-pro-preview" | "gemini-3.1-flash-lite"
                | "gemini-2.5-flash-lite") => STANDARD,
            ("grok", "grok-4.7" | "grok-4.6" | "grok-4.5") => STANDARD,
            ("grok", "grok-4.3") => &["none", "low", "medium"],
            _ => &[],
        };
        model.reasoning_efforts = levels.iter().map(|level| (*level).to_owned()).collect();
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
    ai.ensure_access(&app, &auth).await?;
    let access = ai.verified(&auth).await?;
    ai.quota(&access).await.map(Json)
}

fn prepare(payload: &[u8], quota: &AiQuota) -> Result<Vec<u8>> {
    let invalid = || Error::bad("Unsupported AI request.");
    let mut body: Value = serde_json::from_slice(payload).map_err(|_| invalid())?;
    require_quota(quota)?;
    if body.as_object().ok_or_else(invalid)?.keys().any(|key| {
        !matches!(
            key.as_str(),
            "messages" | "model" | "max_tokens" | "tools" | "tool_choice" | "reasoning_effort"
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
    if let Some(level) = body.get("reasoning_effort") {
        if !model.reasoning_efforts.iter().any(|item| Some(item.as_str()) == level.as_str()) {
            return Err(invalid());
        }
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
fn require_quota(quota: &AiQuota) -> Result<()> {
    if quota.ai_allowed == Some(false) {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "Platform AI is not authorized.",
        ));
    }
    if quota.paused {
        return Err(unavailable());
    }
    if quota.exhausted {
        return Err(Error(StatusCode::TOO_MANY_REQUESTS, "AI limit reached."));
    }
    Ok(())
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Question {
    model: String,
    prompt: String,
}

fn prepare_search(payload: &[u8], quota: &AiQuota) -> Result<Vec<u8>> {
    let invalid = || Error::bad("Invalid search question.");
    require_quota(quota)?;
    if payload.len() > 64 * 1024 {
        return Err(invalid());
    }
    let question: Question = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if question.prompt.trim().is_empty()
        || question.prompt.contains('\0')
        || question.prompt.len() > zibblu_core::MAX_AI_PROMPT_BYTES
        || !quota
            .models
            .iter()
            .any(|m| m.id == question.model && m.capabilities.iter().any(|s| s == "web_search"))
    {
        return Err(invalid());
    }
    serde_json::to_vec(&question).map_err(|_| invalid())
}

// Keep the projection as narrow as chat. Never relay queries, billing, raw
// tool results, reasoning, or additional upstream fields to the renderer.
fn public_search(reply: &Value) -> Result<Value> {
    let items = reply["output"].as_array().ok_or_else(unavailable)?;
    if reply["status"] != "completed"
        || items.len() != 2
        || items[0]["type"] != "web_search_call"
        || items[0]["status"] != "completed"
        || !items[0]["error"].is_null()
        || items[0]["action"]["type"] != "search"
        || items[1]["type"] != "message"
        || items[1]["role"] != "assistant"
    {
        return Err(unavailable());
    }
    let mut blocks = Vec::new();
    let mut has_source = false;
    for item in items[1]["content"].as_array().ok_or_else(unavailable)? {
        let text = item["text"].as_str().ok_or_else(unavailable)?;
        if item["type"] != "output_text" || text.trim().is_empty() {
            return Err(unavailable());
        }
        let mut links = Vec::new();
        for link in item["annotations"].as_array().ok_or_else(unavailable)? {
            let Some(url) = link["url"].as_str() else {
                continue;
            };
            if link["type"] != "url_citation"
                || url.len() > 4096
                || !reqwest::Url::parse(url).is_ok_and(|v| {
                    matches!(v.scheme(), "https" | "http")
                        && v.has_host()
                        && v.username().is_empty()
                        && v.password().is_none()
                })
            {
                continue;
            }
            links.push(
                json!({"type":"url_citation","url":url,"title":link["title"].as_str(),
                "start_index":link["start_index"].as_u64(),"end_index":link["end_index"].as_u64()}),
            );
            has_source = true;
        }
        blocks.push(json!({"type":"output_text","text":text,"annotations":links}));
    }
    if !has_source {
        return Err(unavailable());
    }
    Ok(json!({"status":"completed","output":[
        {"type":"web_search_call","status":"completed","action":{"type":"search"}},
        {"type":"message","role":"assistant","content":blocks}
    ]}))
}

enum Operation {
    Chat,
    Search,
}

pub(crate) async fn search(
    State(app): State<App>,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Json<Value>> {
    dispatch(app, auth, headers, payload, Operation::Search).await
}

pub(crate) async fn complete(
    State(app): State<App>,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Json<Value>> {
    dispatch(app, auth, headers, payload, Operation::Chat).await
}

async fn dispatch(
    app: App,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
    op: Operation,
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
    ai.ensure_access(&app, &auth).await?;
    let access = ai.verified(&auth).await?;
    let quota = ai.quota(&access).await?;
    let (path, request) = match op {
        Operation::Chat => ("chat/completions", prepare(&payload, &quota)?),
        Operation::Search => ("web-search", prepare_search(&payload, &quota)?),
    };
    // Do not let a logout or revocation during discovery authorize delivery.
    auth.require(&mut *app.db.acquire().await?).await?;
    if !Arc::ptr_eq(&access, &ai.access(&auth)?) {
        return Err(reconnect());
    }
    let result: Value = ai
        .request(
            &access,
            ai.http
                .post(format!("{BASE}/{path}"))
                .header("Content-Type", "application/json")
                .header("Idempotency-Key", key)
                .body(request),
        )
        .await?;
    if matches!(op, Operation::Search) {
        return public_search(&result).map(Json);
    }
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

#[cfg(test)]
mod effort_tests {
    use super::*;

    #[test]
    fn relay_binds_adjustable_effort_to_the_live_model_and_rejects_unknown_levels() {
        let mut quota: AiQuota = serde_json::from_value(json!({
            "used_percent":1,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "paused":false,"exhausted":false,"ai_allowed":true,
            "models":[
                {"id":"opaque","name":"gpt-5.4-mini-2026-03-17","family":"openai","capabilities":[],"max_output":512},
                {"id":"gpt-5.4-mini","name":"Custom","family":"openai","capabilities":[],"max_output":256},
                {"id":"third","name":"gpt-5.4-mini","family":"gemini","capabilities":[],"max_output":512},
                {"id":"fourth","name":"deepseek-v4-pro","family":"deepseek","capabilities":[],"max_output":512}
            ]
        })).unwrap();
        let make = |id: &str, level: Value| json!({
            "model":id, "messages":[{"role":"user","content":"synthetic"}],
            "max_tokens":4096, "reasoning_effort":level
        }).to_string();
        project_efforts(&mut quota);
        let projected = &mut quota;
        assert_eq!(projected.models[0].reasoning_efforts, ["none","low","medium","high"]);
        assert!(projected.models[1].reasoning_efforts.is_empty());
        assert!(projected.models[2].reasoning_efforts.is_empty());
        assert_eq!(projected.models[3].reasoning_efforts, ["low","high"]);
        let body = prepare(make("opaque", json!("medium")).as_bytes(), projected).ok().unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["reasoning_effort"], "medium");
        assert_eq!(body["max_tokens"], 512);
        for id in ["gpt-5.4-mini","third","fourth","not-in-catalog"] {
            assert!(prepare(make(id, json!("medium")).as_bytes(), projected).is_err());
        }
        for invalid in [json!(null), json!("max"), json!("auto"), json!({"level": "high"})] {
            assert!(prepare(make("opaque", invalid).as_bytes(), projected).is_err());
        }
        projected.ai_allowed = Some(false);
        assert!(prepare(make("opaque", json!("high")).as_bytes(), projected).is_err());
    }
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
    fn web_search_only_for_approved_models_and_single_question() {
        let mut q:AiQuota=serde_json::from_value(json!({
            "used_percent":0,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "paused":false,"exhausted":false,"ai_allowed":true,
            "models":[{"id":"general","name":"General","family":"openai","capabilities":[],"max_output":300}]
        })).unwrap();
        let prompt = json!({"model":"general","prompt":"offline"});
        let payload = prompt.to_string();
        assert!(prepare_search(payload.as_bytes(), &q).is_err());
        q.models[0].capabilities.push("web_search".into());
        let request = prepare_search(payload.as_bytes(), &q).ok().unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&request).unwrap(), prompt);
        for other in [
            json!({"model":"disabled"}),
            json!({"prompt":" "}),
            json!({"prompt":"测".repeat(2800)}),
            json!({"messages":[]}),
            json!({"tools":[]}),
            json!({"attachments":[]}),
            json!({"url":"https://example.org"}),
        ] {
            let mut changed = prompt.clone();
            changed
                .as_object_mut()
                .unwrap()
                .extend(other.as_object().unwrap().clone());
            assert!(prepare_search(changed.to_string().as_bytes(), &q).is_err());
        }
        q.ai_allowed = Some(false);
        assert!(prepare_search(payload.as_bytes(), &q).is_err());
        let reply = json!({"status":"completed","usage":{"private":true},"output":[
            {"type":"web_search_call","status":"completed","action":{"type":"search","query":"private"}},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok","annotations":[
            {"type":"url_citation","url":"https://example.org","title":"example","encrypted":"private"}]}]}]});
        let result = public_search(&reply).ok().unwrap().to_string();
        assert!(result.contains("https://example.org") && !result.contains("private"));
        assert!(public_search(&json!({"status":"completed","output":[]})).is_err());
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
