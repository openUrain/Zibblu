//! The relay emits ordinary text deltas and *complete* tool calls at finish.
//! Keep one validator for both streamed and non-streamed replies.
use super::{MAX_RESPONSE_BYTES, response_body};
use anyhow::{Result, bail, ensure};
use eventsource_stream::Eventsource;
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};

const INTERRUPTED: &str = "AI reply was interrupted. Usage may be pending.";

pub(super) async fn receive(
    response: reqwest::Response,
    on_text: impl FnMut(&str),
) -> Result<Vec<u8>> {
    if !response.status().is_success()
        || !response.headers().get("content-type").and_then(|s| s.to_str().ok())
            .is_some_and(|s| s.split(';').next() == Some("text/event-stream"))
    {
        return response_body(response).await;
    }
    assemble(response.bytes_stream(), on_text).await
}

async fn assemble<S, B, E>(stream: S, mut on_text: impl FnMut(&str)) -> Result<Vec<u8>>
where
    S: Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
{
    let mut remaining: usize = 4 * 1024 * 1024;
    let events = stream.map(move |chunk| {
        let bytes = chunk.map_err(|_| ())?;
        remaining = remaining.checked_sub(bytes.as_ref().len()).ok_or(())?;
        Ok::<B, ()>(bytes)
    }).eventsource();
    tokio::pin!(events);
    let mut text = String::new();
    let mut message = json!({"role":"assistant"});
    let mut finish = None;
    while let Some(event) = events.next().await {
        let event = event.map_err(|_| anyhow::anyhow!(INTERRUPTED))?;
        ensure!(event.event != "error", INTERRUPTED);
        if event.data == "[DONE]" {
            let reason = finish.ok_or_else(|| anyhow::anyhow!(INTERRUPTED))?;
            if !text.is_empty() {
                message["content"] = Value::String(text);
            }
            let body = serde_json::to_vec(&json!({"choices":[{"message":message,"finish_reason":reason}]}))?;
            ensure!(body.len() <= MAX_RESPONSE_BYTES, "The AI provider response was too large");
            return Ok(body);
        }
        let frame: Value = serde_json::from_str(&event.data).map_err(|_| anyhow::anyhow!(INTERRUPTED))?;
        let choices = frame["choices"].as_array().ok_or_else(|| anyhow::anyhow!(INTERRUPTED))?;
        if choices.is_empty() { continue; }
        ensure!(choices.len() == 1 && finish.is_none(), INTERRUPTED);
        let choice = &choices[0];
        let delta = &choice["delta"];
        ensure!(delta.is_object() && (delta["role"].is_null() || delta["role"] == "assistant"), INTERRUPTED);
        if let Some(value) = delta["content"].as_str().filter(|s| !s.is_empty()) {
            ensure!(value.len() <= MAX_RESPONSE_BYTES - text.len(), "The AI provider response was too large");
            text.push_str(value);
            on_text(&text);
        }
        if !delta["tool_calls"].is_null()
            && !delta["tool_calls"].as_array().is_some_and(Vec::is_empty) {
            ensure!(choice["finish_reason"] == "tool_calls", "AI tool interaction failed. Ask again.");
            message["tool_calls"] = delta["tool_calls"].clone();
            if !delta["replay_state"].is_null() {
                message["replay_state"] = delta["replay_state"].clone();
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            finish = Some(reason.to_owned());
        }
    }
    bail!(INTERRUPTED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{AiAgentTurn, gateway};
    use futures_util::stream;

    #[tokio::test]
    async fn split_unicode_and_finish_require_settlement() -> Result<()> {
        let prefix = "data: {\"choices\":[{\"delta\":{\"content\":\"中\"}}]}\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"文\"},\"finish_reason\":\"stop\"}]}\n\n";
        let mut seen = Vec::new();
        let data = format!("{prefix}data: [DONE]\n\n");
        let body = assemble(stream::iter(data.as_bytes().chunks(1).map(Ok::<_, ()>)),
            |s| seen.push(s.to_owned())).await?;
        assert_eq!(seen, ["中","中文"]);
        assert_eq!(gateway::answer(&body)?, "中文");
        for end in ["", "event: error\ndata: {}\n\n", "data: malformed\n\n"] {
            assert!(assemble(stream::iter([Ok::<_, ()>(prefix),Ok(end)]), |_| {}).await.is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn empty_call_list_does_not_mask_text_or_output_limit() -> Result<()> {
        for reason in ["stop", "length"] {
            let frame = json!({"choices":[{"delta":{"content":"text","tool_calls":[]},"finish_reason":reason}]});
            let data = format!("data: {frame}\n\ndata: [DONE]\n\n");
            let body = assemble(stream::iter([Ok::<_, ()>(data)]), |_| {}).await?;
            let result = gateway::answer(&body);
            if reason == "stop" {
                assert_eq!(result?, "text");
            } else {
                assert!(matches!(result.unwrap_err().downcast_ref::<crate::assistant::IncompleteReply>(),
                    Some(crate::assistant::IncompleteReply::Length)));
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn complete_tool_batch_keeps_only_opaque_state() -> Result<()> {
        let delta = json!({"reasoning_content":"never display", "replay_state":"0123456789abcdef0123456789abcdef",
            "tool_calls":[{"index":0,"type":"function","id":"call_1","function":{"name":"search","arguments":"{}"}}]});
        let data = format!("data: {}\n\ndata: [DONE]\n\n",json!({"choices":[{"delta":delta,"finish_reason":"tool_calls"}]}));
        let body = assemble(stream::iter([Ok::<_, ()>(data)]), |_| panic!("not visible")).await?;
        let AiAgentTurn::Calls{replay,..} = gateway::turn(&body,&[json!({"name":"search"})],false)? else {panic!("calls expected")};
        assert_eq!(replay[0]["replay_state"], delta["replay_state"]);
        assert!(replay[0].get("reasoning_content").is_none());
        Ok(())
    }
}
