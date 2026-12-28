//! Fixed AI operations. Only verified Account logins can bind a session.
//! Neither the Zibblu session token nor caller-provided URLs/headers go to the Gateway.
use crate::{App, Auth, Error, Result};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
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
use zibblu_core::{AiQuota, PlatformModel};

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
    verified: tokio::sync::OnceCell<()>,
    catalog: Mutex<Option<(Instant, Vec<PlatformModel>)>>,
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
            verified: Default::default(),
            catalog: Default::default(),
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

    async fn send(&self, grant: &Access, http: RequestBuilder) -> Result<reqwest::Response> {
        if grant.expires <= Instant::now() {
            return Err(reconnect());
        }
        let mut response = http
            .header("X-Zibblu-Subject", &grant.subject)
            .bearer_auth(grant.bearer.as_str())
            .send()
            .await
            .map_err(|_| unavailable())?;
        let status = response.status();
        if status == StatusCode::OK {
            return Ok(response);
        }
        let mut detail = Vec::new();
        while let Ok(Some(part)) = response.chunk().await {
            if part.len() > 2048 - detail.len() {
                return Err(unavailable());
            }
            detail.extend_from_slice(&part);
        }
        let info = serde_json::from_slice::<Value>(&detail).unwrap_or(Value::Null);
        let message = match info["error"].as_str().unwrap_or("") {
            "ai_not_authorized" => "Platform AI is not authorized.",
            "tool_protocol" | "tool_state_unavailable" => "AI tool interaction failed. Ask again.",
            "unsupported_capability" | "unsupported_reasoning" | "output_too_large" => {
                "This model cannot process that request."
            }
            "document_protected" => "This document is protected.",
            "document_needs_vision" => "This document requires a vision model.",
            "document_incomplete" => "This document contains unsupported content.",
            "document_empty" => "No readable content was found in the document.",
            "document_limit" => "The document exceeds the processing limits.",
            "invalid_document" => "This document cannot be opened.",
            "platform_exhausted" | "product_exhausted" | "quota_exhausted" => {
                "The weekly AI limit has been reached."
            }
            "service_paused" => "openUrain AI is paused.",
            "search_unavailable" => "Web search is unavailable for this model.",
            "search_no_sources" => "No verifiable web sources were returned.",
            "search_not_run" => "The provider did not run a web search.",
            "vision_access_denied" => "Image search access was denied. Usage may be pending.",
            "vision_quota_exhausted" => "Image search provider quota reached. Usage may be pending.",
            "vision_network_error" => "Image search connection failed. Usage may be pending.",
            "upstream_unconfirmed" => "AI reply was interrupted. Usage may be pending.",
            _ => match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(reconnect()),
                StatusCode::TOO_MANY_REQUESTS => "AI is busy. Try again later.",
                StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => {
                    "This model cannot process that request."
                }
                StatusCode::CONFLICT => "This AI request was already submitted.",
                StatusCode::NOT_FOUND => {
                    "This model is no longer available. Refresh the model list."
                }
                _ => return Err(unavailable()),
            },
        };
        Err(Error(status, message))
    }

    async fn request<T: DeserializeOwned>(
        &self,
        grant: &Access,
        http: RequestBuilder,
    ) -> Result<T> {
        Self::decode(self.send(grant, http).await?, MAX_RESPONSE).await
    }

    async fn decode<T: DeserializeOwned>(
        mut response: reqwest::Response,
        limit: usize,
    ) -> Result<T> {
        let mut bytes = Vec::new();
        while let Some(part) = response.chunk().await.map_err(|_| unavailable())? {
            if part.len() > limit - bytes.len() {
                return Err(unavailable());
            }
            bytes.extend_from_slice(&part);
        }
        serde_json::from_slice(&bytes).map_err(|_| unavailable())
    }

    async fn verified(&self, auth: &Auth) -> Result<Arc<Access>> {
        let access = self.access(auth)?;
        // Only the immutable binding is memoized. The Gateway revalidates the
        // bearer, subject, product and revocation on every request.
        access
            .verified
            .get_or_try_init(|| async {
                let session: Value = self
                    .request(&access, self.http.get(format!("{BASE}/session")))
                    .await?;
                if session["isolated"] != false
                    || session["product"] != "zibblu"
                    || session["subject"].as_str() != Some(access.subject.as_str())
                {
                    return Err(reconnect());
                }
                Ok(())
            })
            .await?;
        Ok(access)
    }

    async fn quota(&self, access: &Access) -> Result<AiQuota> {
        let mut quota: AiQuota = self
            .request(access, self.http.get(format!("{BASE}/me")))
            .await?;
        quota.relay_stream = true;
        *access.catalog.lock().map_err(|_| unavailable())? =
            Some((Instant::now(), quota.models.clone()));
        Ok(quota)
    }

    async fn models(&self, access: &Access) -> Result<Vec<PlatformModel>> {
        if let Some((at, models)) = access.catalog.lock().map_err(|_| unavailable())?.as_ref()
            && at.elapsed() < Duration::from_secs(60)
            && !models.is_empty()
        {
            return Ok(models.clone());
        }
        let quota = self.quota(access).await?;
        require_quota(&quota)?;
        Ok(quota.models)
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

fn prepare(payload: &[u8], models: &[PlatformModel]) -> Result<Vec<u8>> {
    let invalid = || Error::bad("Unsupported AI request.");
    let mut body: Value = serde_json::from_slice(payload).map_err(|_| invalid())?;
    if body.as_object().ok_or_else(invalid)?.keys().any(|key| {
        !matches!(
            key.as_str(),
            "messages"
                | "model"
                | "max_tokens"
                | "tools"
                | "tool_choice"
                | "reasoning_effort"
                | "reasoning_mode"
                | "stream"
        )
    }) || body["messages"].as_array().is_none_or(Vec::is_empty)
    {
        return Err(invalid());
    }
    let model = models
        .iter()
        .find(|m| Some(m.id.as_str()) == body["model"].as_str())
        .ok_or_else(invalid)?;
    if body.get("tools").is_some() && !model.capabilities.iter().any(|s| s == "tools") {
        return Err(invalid());
    }
    if body.get("stream").is_some_and(|v| {
        v.as_bool().is_none() || v == true && !model.capabilities.iter().any(|s| s == "stream")
    }) {
        return Err(invalid());
    }
    if let Some(mode) = body.get("reasoning_mode")
        && (!model
            .reasoning_modes
            .iter()
            .any(|m| Some(m.as_str()) == mode.as_str())
            || mode == "disabled" && body.get("reasoning_effort").is_some())
    {
        return Err(invalid());
    }
    if let Some(level) = body.get("reasoning_effort") {
        if !model
            .reasoning_efforts
            .iter()
            .any(|item| Some(item.as_str()) == level.as_str())
        {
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
#[serde(untagged)]
enum Question {
    Text {model:String,prompt:String},
    Image {model:String,image_jpeg:String},
}
pub(crate) const MAX_SEARCH:usize=3*1024*1024;

fn prepare_search(payload: &[u8], quota: &AiQuota) -> Result<Vec<u8>> {
    let invalid = || Error::bad("Invalid search question.");
    require_quota(quota)?;
    if payload.len() > MAX_SEARCH {
        return Err(invalid());
    }
    let question: Question = serde_json::from_slice(payload).map_err(|_| invalid())?;
    let (model,capability) = match &question {
        Question::Text{model,prompt} if payload.len()<=64*1024 && !prompt.trim().is_empty()
            && !prompt.contains('\0') && prompt.len()<=zibblu_core::MAX_AI_PROMPT_BYTES => (model,"web_search"),
        Question::Image{model,image_jpeg} if image_jpeg.starts_with("/9j/") && image_jpeg.len()<=2_800_000
            => (model,"image_search"),
        _ => return Err(invalid()),
    };
    if !quota.models.iter().any(|m| &m.id == model && m.capabilities.iter().any(|s| s == capability)) {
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

pub(crate) async fn search(
    State(app): State<App>,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Response> {
    dispatch(app, auth, headers, payload, true).await
}

pub(crate) async fn complete(
    State(app): State<App>,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Response> {
    dispatch(app, auth, headers, payload, false).await
}

async fn still_current(ai: &Relay, app: &App, auth: &Auth, access: &Arc<Access>) -> Result<()> {
    auth.require(&mut *app.db.acquire().await?).await?;
    if !Arc::ptr_eq(access, &ai.access(auth)?) {
        return Err(reconnect());
    }
    Ok(())
}

pub(crate) async fn document(
    State(app): State<App>,
    auth: Auth,
    axum::extract::Path((kind, model)): axum::extract::Path<(String, String)>,
    headers: HeaderMap,
    payload: Bytes,
) -> Result<Response> {
    if !matches!(kind.as_str(), "pdf" | "docx" | "xlsx" | "pptx")
        || payload.is_empty()
        || headers.get("content-type").and_then(|h| h.to_str().ok())
            != Some("application/octet-stream")
        || model.is_empty()
        || model.len() > 48
        || !model
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
    {
        return Err(Error::bad("Invalid AI document."));
    }
    let ai = relay(&app)?;
    ai.ensure_access(&app, &auth).await?;
    let access = ai.verified(&auth).await?;
    if !ai.models(&access).await?.iter().any(|m| m.id == model) {
        return Err(Error::bad(
            "This model is no longer available. Refresh the model list.",
        ));
    }
    still_current(ai, &app, &auth, &access).await?;
    let coverage = headers.get("x-zibblu-coverage").is_some_and(|v| v == "1");
    let reply = ai
        .send(
            &access,
            ai.http
                .post(format!("{BASE}/documents/{kind}/{model}"))
                .header("X-Zibblu-Coverage", if coverage { "1" } else { "0" })
                .header("Content-Type", "application/octet-stream")
                .body(payload),
        )
        .await?;
    let content: Value = Relay::decode(reply, 8 * 1024 * 1024).await?;
    still_current(ai, &app, &auth, &access).await?;
    let warnings = content["warnings"].as_array().cloned().unwrap_or_default();
    if !coverage && !warnings.is_empty() {
        return Err(Error::bad("This document contains unsupported content."));
    }
    Ok(Json(json!({"sections":content["sections"],"images":content["images"],"warnings":warnings})).into_response())
}

async fn dispatch(
    app: App,
    auth: Auth,
    headers: HeaderMap,
    payload: Bytes,
    search: bool,
) -> Result<Response> {
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|k| {
            headers.get_all("idempotency-key").iter().count() == 1
                && k.len() == 32
                && k.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        .ok_or_else(|| Error::bad("Missing AI request ID."))?;
    let ai = relay(&app)?;
    ai.ensure_access(&app, &auth).await?;
    let access = ai.verified(&auth).await?;
    let (path, request) = if search {
        (
            "web-search",
            prepare_search(&payload, &ai.quota(&access).await?)?,
        )
    } else {
        (
            "chat/completions",
            prepare(&payload, &ai.models(&access).await?)?,
        )
    };
    still_current(ai, &app, &auth, &access).await?;
    let reply = ai
        .send(
            &access,
            ai.http
                .post(format!("{BASE}/{path}"))
                .header("Content-Type", "application/json")
                .header("Idempotency-Key", key)
                .body(request),
        )
        .await?;
    if !search
        && reply
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some("text/event-stream"))
    {
        // The private Gateway has already projected SDK data. Forward its
        // bounded SSE body with backpressure, dropping the upstream on cancel.
        let events =
            futures_util::stream::try_unfold((reply, 0usize), |(mut reply, size)| async move {
                let Some(bytes) = reply.chunk().await.map_err(std::io::Error::other)? else {
                    return Ok::<_, std::io::Error>(None);
                };
                let total = size + bytes.len();
                if total > 4 * 1024 * 1024 {
                    return Err(std::io::Error::other("AI stream limit"));
                }
                Ok(Some((bytes, (reply, total))))
            });
        return Ok((
            [
                ("content-type", "text/event-stream"),
                ("x-accel-buffering", "no"),
            ],
            Body::from_stream(events),
        )
            .into_response());
    }
    let result: Value = Relay::decode(reply, MAX_RESPONSE).await?;
    if search {
        return Ok(Json(public_search(&result)?).into_response());
    }
    let choice = &result["choices"][0];
    if choice["message"]["role"] != "assistant" {
        return Err(unavailable());
    }
    let msg = &choice["message"];
    Ok(Json(json!({"choices":[{"finish_reason":choice["finish_reason"],"message":{
        "role":"assistant","content":msg["content"],"tool_calls":msg["tool_calls"],"replay_state":msg["replay_state"]
    }}]})).into_response())
}

#[cfg(test)]
mod effort_tests {
    use super::*;

    #[test]
    fn only_the_catalog_can_enable_streams_modes_or_effort() {
        let model: PlatformModel = serde_json::from_value(json!({
            "id":"opaque","name":"Custom","family":"openai","capabilities":["stream"],"max_output":512,
            "reasoning_efforts":["medium","xhigh"],"reasoning_modes":["standard","pro"]
        })).unwrap();
        let mut body = json!({"model":"opaque","messages":[{"role":"user","content":"synthetic"}],
            "max_tokens":4096,"reasoning_effort":"xhigh","reasoning_mode":"standard","stream":true});
        let prepare_one =
            |v: &Value| prepare(v.to_string().as_bytes(), std::slice::from_ref(&model));
        let request: Value = serde_json::from_slice(&prepare_one(&body).ok().unwrap()).unwrap();
        assert_eq!(request["max_tokens"], 512);
        assert_eq!(request["stream"], true);
        for (k, v) in [
            ("stream", json!("true")),
            ("reasoning_effort", json!("max")),
            ("reasoning_mode", json!("disabled")),
            ("lane", json!("research")),
            ("model", json!("unknown")),
        ] {
            let mut invalid = body.clone();
            invalid[k] = v;
            assert!(prepare_one(&invalid).is_err());
        }
        body["reasoning_effort"] = Value::Null;
        assert!(prepare_one(&body).is_err());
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
        let image=json!({"model":"general","image_jpeg":"/9j/AAAA/9k="});
        assert!(prepare_search(image.to_string().as_bytes(), &q).is_err());
        q.models[0].capabilities.push("image_search".into());
        assert!(prepare_search(image.to_string().as_bytes(), &q).is_ok());
        assert!(prepare_search(br#"{"model":"general","image_jpeg":"/9j/AAAA/9k=","prompt":"private"}"#, &q).is_err());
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
        let request = prepare(payload.to_string().as_bytes(), &quota.models)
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
            assert!(prepare(modified.to_string().as_bytes(), &quota.models).is_err());
        }
        payload["max_tokens"] = json!(0);
        assert!(prepare(payload.to_string().as_bytes(), &quota.models).is_err());
    }

    #[tokio::test]
    async fn image_search_errors_are_distinct_and_sanitized() {
        use axum::{Router, routing::get};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("gateway.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let server = Router::new().route("/v1/{code}", get(
            |axum::extract::Path(code): axum::extract::Path<String>| async move {
                (StatusCode::BAD_GATEWAY, Json(json!({"error": code, "detail": "private"})))
            },
        ));
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let relay = Relay::new("project", path).unwrap();
        let grant = Access::new("synthetic-session".into(), 60, "mine".into(), Uuid::new_v4()).unwrap();
        for (code, expected) in [
            ("vision_access_denied", "access was denied"),
            ("vision_quota_exhausted", "provider quota reached"),
            ("vision_network_error", "connection failed"),
            ("search_no_sources", "No verifiable web sources"),
            ("upstream_unconfirmed", "AI reply was interrupted"),
        ] {
            let result = relay.send(&grant, relay.http.get(format!("{BASE}/{code}"))).await;
            let Err(Error(StatusCode::BAD_GATEWAY, message)) = result else { panic!("{code}") };
            assert!(message.contains(expected) && !message.contains("private"));
        }
        task.abort();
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
