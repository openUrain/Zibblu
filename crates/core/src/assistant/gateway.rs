//! Chat Completions mapping for the official, authenticated Zibblu route.
//! The renderer cannot choose the destination or supply a platform credential.
use super::{
    AiAgentTurn, AiInputPart, AiProvider, AiToolCall, Generation, INSTRUCTIONS, provider_client, response_body,
};
use crate::{AiQuota, PlatformModel};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Request, Url};
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

const BODY_LIMIT: usize = 12 * 1024 * 1024;

pub(crate) fn validate(base: &Url, key: &str) -> Result<()> {
    ensure!(
        base.as_str() == AiProvider::MANAGED_BASE,
        "Unexpected openUrain AI destination"
    );
    ensure!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "Sign in with openUrain Account to use AI."
    );
    Ok(())
}

impl AiQuota {
    pub async fn load(key: &str) -> Result<Self> {
        quota(&Url::parse(AiProvider::MANAGED_BASE)?, key).await
    }

    pub fn model_for(self, provider: AiProvider, model: &str) -> Result<PlatformModel> {
        self.models
            .into_iter()
            .find(|m| {
                m.id == model && m.max_output > 0 && provider.family() == Some(m.family.as_str())
            })
            .context("This model is no longer available. Refresh the model list.")
    }

    pub fn available_model(self, provider: AiProvider, model: &str) -> Result<PlatformModel> {
        ensure!(self.ai_allowed != Some(false), "Platform AI is not authorized.");
        ensure!(!self.paused, "openUrain AI is paused.");
        ensure!(!self.exhausted, "The weekly AI limit has been reached.");
        self.model_for(provider, model)
    }
}

impl PlatformModel {
    pub fn check_effort(&self, effort: Option<&str>) -> Result<()> {
        if let Some(level) = effort {
            ensure!(valid_effort(level) && self.reasoning_efforts.iter().any(|item| item == level),
                "Thinking effort unavailable. Select the model again.");
        }
        Ok(())
    }

    pub fn generation<'a>(&self, effort: Option<&'a str>, mode: Option<&'a str>) -> Result<Generation<'a>> {
        self.check_effort(effort)?;
        if let Some(value) = mode {
            ensure!(valid_effort(value) && self.reasoning_modes.iter().any(|s| s == value)
                && !(value == "disabled" && effort.is_some()), "Thinking mode unavailable. Select the model again.");
        }
        Ok(Generation {effort, mode, stream: self.capabilities.iter().any(|s| s == "stream")})
    }

    pub fn require_tools(&self) -> Result<()> {
        ensure!(
            self.capabilities.iter().any(|s| s == "tools"),
            "Select a model with retrieval support for this task."
        );
        Ok(())
    }

    pub fn check_chunks(&self, chunks: &[Vec<AiInputPart>]) -> Result<()> {
        for request in chunks {
            ensure!(request.len() <= 24 && serde_json::to_vec(request)?.len() + 2048 <= BODY_LIMIT,
                "The selection exceeds the openUrain AI request limit. Select fewer attachments.");
        }
        for part in chunks.iter().flatten() {
            let needed = match part {
                AiInputPart::InputText { .. } => continue,
                AiInputPart::InputImage { .. } => "image",
                AiInputPart::InputAudio { .. } => "audio",
                AiInputPart::InputFile { .. } => "document",
            };
            ensure!(
                self.capabilities.iter().any(|s| s == needed),
                "Select a model that supports the attached files."
            );
        }
        Ok(())
    }
}

pub(super) fn status_error(status: u16) -> &'static str {
    match status {
        401 | 403 => "Sign in again with openUrain Account to use AI.",
        413 => "The selection exceeds the openUrain AI request limit. Select fewer attachments.",
        429 => "AI is busy. Try again later.",
        _ => "openUrain AI is unavailable.",
    }
}

pub(super) async fn quota(base: &Url, key: &str) -> Result<AiQuota> {
    validate(base, key)?;
    let response = provider_client(Duration::from_secs(120))?
        .get(base.join("me")?)
        .timeout(Duration::from_secs(15))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Could not reach openUrain AI"))?;
    let mut quota: AiQuota = serde_json::from_slice(&response_body(response).await?)
        .context("Invalid openUrain AI model list")?;
    // Older Online versions advertised the upstream capability but only relayed JSON.
    if !quota.relay_stream {
        for model in &mut quota.models { model.capabilities.retain(|s| s != "stream"); }
    }
    Ok(quota)
}

fn valid_effort(level: &str) -> bool {
    (1..=32).contains(&level.len()) && level.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_'|b'-'))
}

fn build(http: &Client, base: &Url, key: &str, mut body: Value, generation: Generation<'_>) -> Result<Request> {
    validate(base, key)?;
    if generation.stream { body["stream"] = json!(true); }
    if let Some(mode) = generation.mode {
        ensure!(valid_effort(mode), "Unsupported thinking mode.");
        body["reasoning_mode"] = json!(mode);
    }
    if let Some(level) = generation.effort {
        ensure!(valid_effort(level), "Unsupported thinking effort.");
        body["reasoning_effort"] = json!(level);
    }
    let payload = serde_json::to_vec(&body)?;
    ensure!(
        payload.len() <= BODY_LIMIT,
        "The selection exceeds the openUrain AI request limit. Select fewer attachments."
    );
    http.post(base.join("chat/completions")?)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", Uuid::new_v4().simple().to_string())
        .body(payload)
        .build()
        .context("Could not build openUrain AI request")
}

pub(super) fn selection(
    http: &Client,
    base: &Url,
    key: &str,
    model: &str,
    parts: &[AiInputPart],
    generation: Generation<'_>,
) -> Result<Request> {
    let content: Vec<_> = parts
        .iter()
        .map(|part| match part {
            AiInputPart::InputText { text } => json!({"type":"text","text":text}),
            AiInputPart::InputImage { image_url } => {
                json!({"type":"image_url","image_url":{"url":image_url}})
            }
            AiInputPart::InputAudio { format, data } => {
                json!({"type":"input_audio","input_audio":{"format":format,"data":data}})
            }
            AiInputPart::InputFile { file_data, .. } => {
                json!({"type":"file","file":{"filename":"document.pdf","file_data":file_data}})
            }
        })
        .collect();
    build(
        http,
        base,
        key,
        json!({"model":model,"max_tokens":4096,"messages":[
            {"role":"system","content":INSTRUCTIONS},{"role":"user","content":content}
        ]}),
        generation,
    )
}

pub(super) fn agent_request(
    http: &Client,
    base: &Url,
    key: &str,
    model: &str,
    input: &[Value],
    tools: &[Value],
    require_tool: bool,
    generation: Generation<'_>,
) -> Result<Request> {
    let mut messages = Vec::new();
    for item in input {
        if item["type"] == "function_call_output" {
            messages.push(
                json!({"role":"tool","tool_call_id":item["call_id"],"content":item["output"]}),
            );
        } else {
            ensure!(
                matches!(item["role"].as_str(), Some("user" | "system" | "assistant")),
                "Unexpected AI conversation item"
            );
            messages.push(item.clone());
        }
    }
    let mut body = json!({"model":model, "max_tokens":4096,"messages":messages});
    if !tools.is_empty() {
        let mut defs = Vec::new();
        for tool in tools {
            ensure!(
                tool["type"] == "function",
                "Only local retrieval tools are supported"
            );
            defs.push(json!({"type":"function","function":{
                "name":tool["name"],"description":tool["description"],
                "parameters":tool["parameters"],"strict":false
            }}));
        }
        body["tools"] = json!(defs);
        body["tool_choice"] = json!(if require_tool { "required" } else { "auto" });
    } else {
        ensure!(!require_tool, "This request has no available tools.");
    }
    build(http, base, key, body, generation)
}

fn choice(bytes: &[u8]) -> Result<Value> {
    let response: Value = serde_json::from_slice(bytes).context("Invalid openUrain AI response")?;
    let items = response["choices"]
        .as_array()
        .context("No AI answer returned")?;
    ensure!(
        items.len() == 1 && items[0]["message"]["role"] == "assistant",
        "Invalid AI answer"
    );
    Ok(items[0].clone())
}

fn text(reply: &Value) -> Result<String> {
    match reply["finish_reason"].as_str() {
        Some("length") => return Err(super::IncompleteReply::Length.into()),
        Some("content_filter") => return Err(super::IncompleteReply::ContentFilter.into()),
        _ => {}
    }
    ensure!(
        reply["finish_reason"] == "stop"
            && (reply["message"]["tool_calls"].is_null()
                || reply["message"]["tool_calls"].as_array().is_some_and(Vec::is_empty)),
        "The model did not complete the requested response."
    );
    reply["message"]["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .context("The model did not return a text answer.")
}

pub(super) fn answer(bytes: &[u8]) -> Result<String> {
    text(&choice(bytes)?)
}

pub(super) fn turn(bytes: &[u8], tools: &[Value], require_tool: bool) -> Result<AiAgentTurn> {
    let reply = choice(bytes)?;
    if reply["finish_reason"] != "tool_calls" {
        let answer = text(&reply)?;
        ensure!(
            !require_tool,
            "The selected model did not perform autonomous retrieval."
        );
        return Ok(AiAgentTurn::Answer(answer));
    }
    let raw = reply["message"]["tool_calls"]
        .as_array()
        .context("Missing model tool calls")?;
    ensure!(
        !raw.is_empty() && raw.len() <= 32,
        "Invalid number of model tool calls"
    );
    let mut calls = Vec::new();
    let mut replay = Vec::new();
    for action in raw {
        let name = action["function"]["name"]
            .as_str()
            .context("Invalid model tool name")?;
        ensure!(
            action["type"] == "function" && tools.iter().any(|t| t["name"] == name),
            "The requested tool is not available for this task."
        );
        let id = action["id"].as_str().context("Invalid model tool id")?;
        let arguments = action["function"]["arguments"]
            .as_str()
            .context("Invalid model arguments")?;
        ensure!(
            !id.is_empty() && id.len() <= 180 && !calls.iter().any(|v: &AiToolCall| v.id == id),
            "Invalid model tool id"
        );
        replay.push(
            json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments}}),
        );
        calls.push(AiToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments: arguments.to_owned(),
        });
    }
    let mut assistant = json!({"role":"assistant","tool_calls":replay});
    if let Some(content) = reply["message"]["content"].as_str() {
        assistant["content"] = json!(content);
    }
    if let Some(token) = reply["message"].get("replay_state").filter(|v| !v.is_null()) {
        ensure!(token.as_str().is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())),
            "AI tool interaction failed. Ask again.");
        assistant["replay_state"] = token.clone();
    }
    Ok(AiAgentTurn::Calls {calls, replay:vec![assistant]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_failures_do_not_ask_for_personal_credentials() {
        assert!(status_error(401).starts_with("Sign in again"));
        assert_eq!(status_error(401), status_error(403));
        assert!(status_error(429).contains("Try again"));
        assert!(status_error(413).contains("attachments"));
        assert_eq!(status_error(500), "openUrain AI is unavailable.");
    }

    #[test]
    fn finish_reasons_distinguish_incomplete_replies_from_empty_call_lists() -> Result<()> {
        use crate::assistant::IncompleteReply;
        let reply = |reason| serde_json::to_vec(&json!({"choices":[{
            "finish_reason":reason,"message":{"role":"assistant","content":"text","tool_calls":[]}
        }]}));
        assert_eq!(answer(&reply("stop")?)?, "text");
        assert!(matches!(answer(&reply("length")?).unwrap_err().downcast_ref::<IncompleteReply>(),
            Some(IncompleteReply::Length)));
        let error = turn(&reply("content_filter")?, &[], false).err().unwrap();
        assert!(matches!(error.downcast_ref::<IncompleteReply>(), Some(IncompleteReply::ContentFilter)));
        assert!(answer(&reply("unknown")?).is_err());
        Ok(())
    }

    fn body(request: &Request) -> Value {
        serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap()
    }

    #[test]
    fn fixed_endpoint_and_reviewed_parts() -> Result<()> {
        let provider = AiProvider::ManagedGemini;
        assert_eq!(serde_json::to_value(provider)?, provider.as_str());
        assert!(validate(&Url::parse("https://example.test/")?, &"a".repeat(64)).is_err());
        let http = provider_client(Duration::from_secs(1))?;
        let key = "a".repeat(64);
        let base = provider.gateway_url()?;
        let parts = vec![
            AiInputPart::InputText {
                text: "reviewed".into(),
            },
            AiInputPart::InputImage {
                image_url: "data:image/png;base64,iVBORw0KGgo=".into(),
            },
            AiInputPart::InputFile {
                filename: "private-path.pdf".into(),
                file_data: "data:application/pdf;base64,JVBERi0=".into(),
            },
            AiInputPart::InputAudio {
                format: "wav".into(),
                data: "UklGRgAAAABXQVZF".into(),
            },
        ];
        let request = provider.request_parts(&http, &base, "general", &key, &parts, None)?;
        assert_eq!(
            request.url().as_str(),
            "https://zibblu-api.openurain.com/v2/ai/chat/completions"
        );
        assert!(request.headers()["authorization"].is_sensitive());
        assert_eq!(request.headers()["idempotency-key"].to_str()?.len(), 32);
        let payload = body(&request);
        assert!(payload.get("reasoning_effort").is_none());
        let adjusted = provider.request_parts(&http, &base, "general", &key, &parts, Some("medium"))?;
        assert_eq!(body(&adjusted)["reasoning_effort"], "medium");
        for unsupported in ["BAD", "max?", ""] {
            assert!(provider.request_parts(&http, &base, "general", &key, &parts, Some(unsupported)).is_err());
        }
        assert!(!payload.to_string().contains(&key));
        assert!(!payload.to_string().contains("private-path"));
        assert_eq!(
            payload["messages"][1]["content"][3]["input_audio"]["format"],
            "wav"
        );
        assert!(
            selection(
                &http,
                &Url::parse("https://example.test/")?,
                &key,
                "general",
                &parts,
                Generation::default()
            )
            .is_err()
        );
        assert!(selection(&http, &base, "not-a-session", "general", &parts, Generation::default()).is_err());
        assert!(
            AiProvider::OpenAi
                .request_parts(&http, &base, "general", &key, &parts, None)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn preflight_all_chunks_before_sending_any_content() -> Result<()> {
        let mut quota = json!({
            "used_percent":7,"reserved_percent":0,"reset_at":"2026-12-21T00:00:00+08:00",
            "paused":false,"exhausted":false,
            "models":[{"id":"basic","name":"Basic","family":"deepseek","capabilities":[],"max_output":256},
                      {"id":"full","name":"Full","family":"gemini","capabilities":["image","audio","document","tools"],"max_output":512}]
        });
        let live = |v: &Value| serde_json::from_value::<AiQuota>(v.clone()).unwrap();
        let chunks = vec![
            vec![AiInputPart::InputText {
                text: "local".into(),
            }],
            vec![AiInputPart::InputAudio {
                format: "wav".into(),
                data: "sample".into(),
            }],
        ];
        let basic = live(&quota).available_model(AiProvider::ManagedDeepseek, "basic")?;
        basic.check_effort(None)?;
        assert!(basic.check_effort(Some("high")).is_err());
        quota["models"][0]["reasoning_efforts"] = json!(["high", "low", "max"]);
        let adjustable = live(&quota).available_model(AiProvider::ManagedDeepseek, "basic")?;
        adjustable.check_effort(Some("high"))?;
        assert!(adjustable.check_effort(Some("medium")).is_err());
        adjustable.check_effort(Some("max"))?;
        assert!(basic.check_chunks(&chunks[..1]).is_ok());
        assert!(basic.check_chunks(&chunks).is_err());
        assert!(basic.require_tools().is_err());
        let full = live(&quota).available_model(AiProvider::ManagedGemini, "full")?;
        assert!(
            live(&quota)
                .available_model(AiProvider::ManagedGrok, "full")
                .is_err()
        );
        assert!(
            live(&quota)
                .available_model(AiProvider::Grok, "full")
                .is_err()
        );
        full.check_chunks(&chunks)?;
        full.require_tools()?;
        assert!(
            live(&quota)
                .available_model(AiProvider::ManagedGemini, "missing")
                .is_err()
        );
        for field in ["paused", "exhausted"] {
            quota[field] = json!(true);
            assert!(
                live(&quota)
                    .available_model(AiProvider::ManagedGemini, "full")
                    .is_err()
            );
            quota[field] = json!(false);
        }
        Ok(())
    }

    #[test]
    fn all_managed_families_use_the_fixed_route_and_distinct_history_ids() -> Result<()> {
        for (provider, family) in [
            (AiProvider::ManagedDeepseek, "deepseek"),
            (AiProvider::ManagedGrok, "grok"),
            (AiProvider::ManagedGemini, "gemini"),
            (AiProvider::ManagedOpenai, "openai"),
        ] {
            assert_eq!(provider.family(), Some(family));
            assert_eq!(provider.as_str(), format!("managed_{family}"));
            assert_eq!(serde_json::to_value(provider)?, provider.as_str());
            assert_eq!(provider.gateway_url()?.as_str(), AiProvider::MANAGED_BASE);
        }
        for local in [AiProvider::OpenAi, AiProvider::DeepSeek, AiProvider::Grok] {
            assert!(!local.is_managed());
            assert!(local.gateway_url().is_err());
        }
        Ok(())
    }

    #[test]
    fn replay_only_requested_local_tools() -> Result<()> {
        let provider = AiProvider::ManagedGemini;
        let http = provider_client(Duration::from_secs(1))?;
        let base = provider.gateway_url()?;
        let tools = [
            json!({"type":"function","name":"search_files","description":"Search an approved chat","parameters":{"type":"object"}}),
        ];
        let model = json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","replay_state":"0123456789abcdef0123456789abcdef","tool_calls":[
            {"id":"tc1","type":"function","index":0,"function":{"name":"search_files","arguments":"{}"}}
        ]}}]});
        let encoded = serde_json::to_vec(&model)?;
        assert!(turn(&encoded, &[], false).is_err());
        assert!(answer(&encoded).is_err());
        let AiAgentTurn::Calls { calls, mut replay } = turn(&encoded, &tools, true)? else {
            panic!("calls expected")
        };
        assert_eq!(calls[0].name, "search_files");
        replay.push(json!({"type":"function_call_output","call_id":"tc1","output":"read only"}));
        let request = agent_request(
            &http,
            &base,
            &"a".repeat(64),
            "general",
            &replay,
            &tools,
            false,
            Generation {effort:Some("high"), mode:Some("standard"), stream:true},
        )?;
        let payload = body(&request);
        assert_eq!(payload["reasoning_effort"], "high");
        assert_eq!(payload["reasoning_mode"], "standard");
        assert_eq!(payload["stream"], true);
        assert_eq!(payload["messages"][0]["replay_state"], "0123456789abcdef0123456789abcdef");
        assert_eq!(
            payload["messages"][0]["tool_calls"][0]["function"]["name"],
            "search_files"
        );
        assert!(
            payload["messages"][0]["tool_calls"][0]
                .get("index")
                .is_none()
        );
        assert_eq!(
            payload["messages"][1],
            json!({"role":"tool","content":"read only","tool_call_id":"tc1"})
        );
        assert_eq!(payload["tool_choice"], "auto");
        let final_answer=br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]}"#;
        assert_eq!(answer(final_answer)?, "done");
        assert!(turn(final_answer, &tools, true).is_err());
        assert!(answer(br#"{"choices":[{"finish_reason":"length","message":{"role":"assistant","content":"partial"}}]}"#).is_err());
        Ok(())
    }
}
