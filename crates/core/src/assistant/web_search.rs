use super::{AiProvider, provider_client, read_message_text, response_body};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Request, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

const UNSUPPORTED: &str = "Web search is unavailable for this model.";
const NO_SEARCH: &str = "The provider did not run a web search.";
const NO_SOURCES: &str = "No verifiable web sources were returned.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiWebSource {
    pub title: String,
    pub url: String,
    // Offsets count Unicode characters in the untouched local answer, end exclusive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<(u32, u32)>,
}

#[derive(Debug)]
pub struct AiWebAnswer {
    pub text: String,
    pub sources: Vec<AiWebSource>,
}

impl AiProvider {
    // Model discovery only supplies names. Never infer hosted-tool support from
    // a custom endpoint, a substring in a model name, or a model's own answer.
    pub fn supports_web_search(self, model: &str, base: Option<&str>) -> bool {
        if !self
            .base_url(base)
            .is_ok_and(|url| url.as_str() == self.default_base())
        {
            return false;
        }
        match self {
            Self::ManagedDeepseek | Self::ManagedGpt | Self::ManagedGrok | Self::ManagedGemini => false,
            Self::DeepSeek => model == "deepseek-v4-pro",
            Self::Grok => matches!(model, "grok-4.7" | "grok-4.7-latest"),
            Self::OpenAi => matches!(
                model,
                "gpt-5.4"
                    | "gpt-5.4-2026-03-05"
                    | "gpt-5.4-pro"
                    | "gpt-5.4-pro-2026-03-05"
                    | "gpt-5.4-mini"
                    | "gpt-5.4-mini-2026-03-17"
                    | "gpt-5.4-nano"
                    | "gpt-5.4-nano-2026-03-17"
                    | "gpt-5.5"
                    | "gpt-5.5-2026-04-23"
                    | "gpt-5.5-pro"
                    | "gpt-5.5-pro-2026-04-23"
                    | "gpt-5.6"
                    | "gpt-5.6-sol"
                    | "gpt-6.2-astra"
                    | "gpt-6.2-sol"
                    | "gpt-6.3-astra"
            ),
        }
    }

    // This is a single, isolated Responses request. Its input cannot accept
    // transcripts, files, retrieval definitions, previous IDs or replay items.
    pub async fn web_search(
        self,
        base: Option<&str>,
        model: &str,
        key: &str,
        prompt: &str,
        effort: Option<&str>,
    ) -> Result<AiWebAnswer> {
        let http = provider_client(Duration::from_secs(120))?;
        let request = self.web_request(&http, base, model, key, prompt, effort)?;
        let response = http
            .execute(request)
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach the AI provider"))?;
        self.web_answer(&response_body(response).await?)
    }

    fn web_request(
        self,
        http: &Client,
        base: Option<&str>,
        model: &str,
        key: &str,
        prompt: &str,
        effort: Option<&str>,
    ) -> Result<Request> {
        ensure!(self.supports_web_search(model, base), UNSUPPORTED);
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= crate::MAX_AI_PROMPT_BYTES,
            "Enter a question within the AI prompt size limit."
        );
        let mut body = json!({
            "model": model,
            "input": prompt,
            "tools": [{"type":"web_search"}],
            "tool_choice": "required",
            "max_output_tokens": 4096,
        });
        if let Some(effort) = effort {
            body["reasoning"] = json!({ "effort": effort });
        }
        match self {
            Self::OpenAi => {
                body["store"] = json!(false);
                body["max_tool_calls"] = json!(1);
            }
            Self::Grok => {
                body["store"] = json!(false);
                body["parallel_tool_calls"] = json!(false);
                // A provider turn may contain more than one server-side query.
                body["max_turns"] = json!(1);
            }
            // DeepSeek Responses always has store=false and ignores max_tool_calls.
            Self::ManagedDeepseek | Self::ManagedGpt | Self::ManagedGrok | Self::ManagedGemini => anyhow::bail!(UNSUPPORTED),
            Self::DeepSeek => {}
        }
        let url = self.base_url(base)?.join("responses")?;
        Ok(http.post(url).bearer_auth(key).json(&body).build()?)
    }

    fn web_answer(self, body: &[u8]) -> Result<AiWebAnswer> {
        let mut response: Value =
            serde_json::from_slice(body).context("Invalid AI provider response")?;
        ensure!(
            response["status"] == "completed",
            "The model did not complete the requested response."
        );
        let usage = match self {
            Self::DeepSeek => response["usage"]["server_tool_use"]["tool_search"].as_u64(),
            Self::Grok => {
                response["usage"]["server_side_tool_usage_details"]["web_search_calls"].as_u64()
            }
            Self::ManagedDeepseek | Self::ManagedGpt | Self::ManagedGrok | Self::ManagedGemini => anyhow::bail!(UNSUPPORTED),
            Self::OpenAi => None,
        };
        let output = response["output"]
            .as_array_mut()
            .context("The AI provider returned no answer")?;
        let mut searched = false;
        let mut cited = Vec::new();
        let mut offset = 0u32;
        let mut results = Vec::new();
        // Only a successful hosted web search can authorize showing a web reply.
        // A reported usage count alone or a link in model text is not proof.
        for item in output.iter() {
            if item["type"] == "web_search_call" {
                let action = &item["action"];
                // Grok can identify the hosted tool on the item itself.
                // Never infer success from usage counters without this event.
                let search_action =
                    action["type"] == "search" || (self == Self::Grok && action["type"].is_null());
                if item["status"] != "completed" || !item["error"].is_null() || !search_action {
                    continue;
                }
                searched = true;
                if self == Self::DeepSeek {
                    // Responses web_search can report results on the action
                    // without emitting citation annotations on the final text.
                    for source in action["sources"].as_array().into_iter().flatten() {
                        collect_source(&mut results, source, None);
                    }
                }
            } else if item["type"] == "message" && item["role"] == "assistant" {
                ensure!(
                    item["status"].is_null() || item["status"] == "completed",
                    "The model did not complete the requested response."
                );
                for part in item["content"].as_array().into_iter().flatten() {
                    // read_message_text joins both kinds of part with a single newline.
                    let field = if part["type"] == "refusal" {
                        "refusal"
                    } else {
                        "text"
                    };
                    let length = part[field].as_str().unwrap_or_default().chars().count() as u32;
                    let base = offset;
                    offset += length + 1;
                    if part["type"] != "output_text" {
                        continue;
                    }
                    for annotation in part["annotations"].as_array().into_iter().flatten() {
                        if annotation["type"] == "url_citation" {
                            let mark = annotation["start_index"]
                                .as_u64()
                                .zip(annotation["end_index"].as_u64())
                                .filter(|&(start, end)| start < end && end <= u64::from(length))
                                .map(|(start, end)| (base + start as u32, base + end as u32));
                            collect_source(&mut cited, annotation, mark);
                        }
                    }
                }
            }
        }
        ensure!(searched, NO_SEARCH);
        // The ordinary parser still rejects function calls and every other
        // executable item. No web result gets replayed in a local tool loop.
        output.retain(|item| item["type"] != "web_search_call");
        let text = read_message_text(output)?;
        let sources = if cited.is_empty() { results } else { cited };
        // Missing optional usage is not a zero count. An explicit zero,
        // however, contradicts the presence of usable search results.
        ensure!(!sources.is_empty() && usage != Some(0), NO_SOURCES);
        Ok(AiWebAnswer { text, sources })
    }
}

fn collect_source(sources: &mut Vec<AiWebSource>, record: &Value, mark: Option<(u32, u32)>) {
    let Some(raw) = record["url"].as_str() else {
        return;
    };
    let Some((scheme, authority)) = raw.split_once("://") else {
        return;
    };
    if raw.len() > 4096
        || !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.starts_with('/')
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return;
    }
    let Ok(url) = Url::parse(raw) else {
        return;
    };
    let Some(host) = url.host_str() else {
        return;
    };
    if !url.username().is_empty() || url.password().is_some() || url.as_str().len() > 4096 {
        return;
    }
    let mark = mark.filter(|_| sources.iter().map(|s| s.marks.len()).sum::<usize>() < 64);
    if let Some(entry) = sources.iter_mut().find(|entry| entry.url == url.as_str()) {
        if let Some(mark) = mark.filter(|mark| !entry.marks.contains(mark)) {
            entry.marks.push(mark);
        }
        return;
    }
    if sources.len() >= 32 {
        return;
    }
    let title: String = record["title"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(200)
        .collect();
    // Grok uses the numeric inline marker as title. Show the host instead.
    let title = title.trim();
    let title = if title.is_empty() || title.chars().all(|c| c.is_ascii_digit()) {
        host
    } else {
        title
    };
    sources.push(AiWebSource {
        title: title.to_owned(),
        url: url.into(),
        marks: mark.into_iter().collect(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply() -> Value {
        json!({
            "status":"completed",
            "output":[
                {"type":"web_search_call", "status":"completed", "action":{"type":"search"}},
                {"type":"message","status":"completed","role":"assistant","content":[{
                    "type":"output_text","text":"Result [link](https://example.org/)",
                    "annotations":[{"type":"url_citation","url":"https://example.org/","title":"Source"}]
                }]}
            ]
        })
    }

    #[test]
    fn web_search_is_one_hosted_tool_with_only_the_current_input() -> Result<()> {
        let http = provider_client(Duration::from_secs(1))?;
        for (provider, model) in [
            (AiProvider::OpenAi, "gpt-5.4-mini"),
            (AiProvider::DeepSeek, "deepseek-v4-pro"),
            (AiProvider::Grok, "grok-4.7"),
        ] {
            let prompt = "Test: \"tools\": [\"search_messages\"]";
            let req = provider.web_request(&http, None, model, "", prompt, Some("high"))?;
            assert_eq!(
                req.url().as_str(),
                format!("{}responses", provider.default_base())
            );
            let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())?;
            let mut expected = json!({
                "model":model, "input":prompt, "tools":[{"type":"web_search"}],
                "tool_choice":"required", "reasoning":{"effort":"high"}, "max_output_tokens":4096
            });
            match provider {
                AiProvider::ManagedDeepseek | AiProvider::ManagedGpt | AiProvider::ManagedGrok | AiProvider::ManagedGemini => unreachable!(),
                AiProvider::DeepSeek => {}
                AiProvider::OpenAi => {
                    expected["store"] = json!(false);
                    expected["max_tool_calls"] = json!(1);
                }
                AiProvider::Grok => {
                    expected["store"] = json!(false);
                    expected["parallel_tool_calls"] = json!(false);
                    expected["max_turns"] = json!(1);
                }
            }
            assert_eq!(body, expected);
            assert!(
                provider
                    .web_request(
                        &http,
                        Some("https://example.org/v1/"),
                        model,
                        "",
                        prompt,
                        None
                    )
                    .is_err()
            );
            assert!(
                provider
                    .web_request(&http, None, model, "", " ", None)
                    .is_err()
            );
            assert!(
                provider
                    .web_request(
                        &http,
                        None,
                        model,
                        "",
                        &"x".repeat(crate::MAX_AI_PROMPT_BYTES + 1),
                        None
                    )
                    .is_err()
            );
        }
        for (provider, model) in [
            (AiProvider::DeepSeek, "deepseek-flash"),
            (AiProvider::DeepSeek, "deepseek-v4-pro-custom"),
            (AiProvider::OpenAi, "gpt-5.4-mini-fake"),
            (AiProvider::Grok, "grok-4.5"),
            (AiProvider::Grok, "grok-4.6"),
            (AiProvider::Grok, "gpt-5.4-mini"),
        ] {
            assert!(!provider.supports_web_search(model, None));
            assert!(
                provider
                    .web_request(&http, None, model, "", "Test", None)
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn web_search_uses_structured_provider_sources_and_never_executes_local_tools() -> Result<()> {
        let mut answer = reply();
        let annotations = answer["output"][1]["content"][0]["annotations"]
            .as_array_mut()
            .unwrap();
        for url in [
            "javascript:alert(1)",
            "file:///z.txt",
            "https:///not-a-valid-host",
            "https://example.net\\x",
            "https://example.net/My page",
            "https://a@example.org",
            "https://example.org",
        ] {
            annotations.push(json!({"type":"url_citation","url":url}));
        }
        annotations
            .push(json!({"type":"url_citation","url":"https://example.com/page","title":"2"}));
        let encoded = serde_json::to_vec(&answer)?;
        assert!(super::super::read_reply(&encoded).is_err());
        let result = AiProvider::OpenAi.web_answer(&encoded)?;
        assert_eq!(result.text, "Result [link](https://example.org/)");
        assert_eq!(result.sources.len(), 2);
        assert_eq!(result.sources[0].title, "Source");
        assert_eq!(result.sources[1].title, "example.com");
        let mut grok = answer.clone();
        grok["usage"] = json!({"server_side_tool_usage_details":{"web_search_calls":1}});
        grok["output"][0]["action"] = Value::Null;
        assert_eq!(
            AiProvider::Grok
                .web_answer(&serde_json::to_vec(&grok)?)?
                .sources,
            result.sources
        );
        answer["output"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"function_call","name":"search_messages"}));
        assert!(
            AiProvider::OpenAi
                .web_answer(&serde_json::to_vec(&answer)?)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn web_search_completed_with_citations_does_not_depend_on_optional_usage() -> Result<()> {
        for provider in [AiProvider::OpenAi, AiProvider::DeepSeek, AiProvider::Grok] {
            let mut sample = reply();
            if provider == AiProvider::Grok {
                sample["output"][0]["action"] = Value::Null;
            }
            assert_eq!(
                provider
                    .web_answer(&serde_json::to_vec(&sample)?)?
                    .sources
                    .len(),
                1
            );
            sample["output"].as_array_mut().unwrap().remove(0);
            sample["usage"] = json!({
                "server_tool_use":{"tool_search":1},
                "server_side_tool_usage_details":{"web_search_calls":1}
            });
            assert_eq!(
                provider
                    .web_answer(&serde_json::to_vec(&sample)?)
                    .unwrap_err()
                    .to_string(),
                NO_SEARCH
            );
        }
        Ok(())
    }

    #[test]
    fn web_citations_use_character_positions_in_the_joined_answer() -> Result<()> {
        let mut sample = reply();
        let mark = json!({"type":"url_citation", "url":"https://example.org/",
                          "start_index":2, "end_index":5});
        sample["output"][1]["content"] = json!([
            {"type":"output_text","text":"山🌅[1]","annotations":[mark,mark]},
            {"type":"refusal","refusal":"短句"},
            {"type":"output_text","text":"补充[2]","annotations":[mark,
                {"type":"url_citation","url":"https://example.org/","start_index":8,"end_index":10}]}
        ]);
        let reply = AiProvider::OpenAi.web_answer(&serde_json::to_vec(&sample)?)?;
        assert_eq!(reply.text, "山🌅[1]\n短句\n补充[2]");
        assert_eq!(reply.sources.len(), 1);
        assert_eq!(reply.sources[0].marks, [(2, 5), (11, 14)]);
        let old: AiWebSource =
            serde_json::from_value(json!({"title":"Source","url":"https://example.org/"}))?;
        assert!(old.marks.is_empty());
        assert!(serde_json::to_value(old)?.get("marks").is_none());
        Ok(())
    }

    #[test]
    fn web_search_distinguishes_no_search_no_sources_and_incomplete_answers() -> Result<()> {
        let parse =
            |response: &Value| AiProvider::OpenAi.web_answer(&response.to_string().into_bytes());
        let mut answer = reply();
        answer["output"].as_array_mut().unwrap().remove(0);
        assert_eq!(parse(&answer).unwrap_err().to_string(), NO_SEARCH);
        let mut answer = reply();
        answer["output"][0]["status"] = json!("failed");
        assert_eq!(parse(&answer).unwrap_err().to_string(), NO_SEARCH);
        answer = reply();
        answer["output"][0]["action"]["type"] = json!("open_page");
        assert_eq!(parse(&answer).unwrap_err().to_string(), NO_SEARCH);
        answer = reply();
        answer["status"] = json!("incomplete");
        assert!(parse(&answer).is_err());
        answer = reply();
        answer["output"][1]["content"][0]["annotations"] = json!([]);
        assert_eq!(parse(&answer).unwrap_err().to_string(), NO_SOURCES);
        answer["output"][0]["action"]["sources"] =
            json!([{"title":"", "url":"https://example.org/"}]);
        answer["usage"] = json!({"server_tool_use":{"tool_search":1}});
        let result = AiProvider::DeepSeek.web_answer(&serde_json::to_vec(&answer)?)?;
        assert_eq!(
            result.sources,
            vec![AiWebSource {
                title: "example.org".into(),
                url: "https://example.org/".into(),
                marks: Vec::new(),
            }]
        );
        answer["usage"]["server_tool_use"]["tool_search"] = json!(0);
        assert_eq!(
            AiProvider::DeepSeek
                .web_answer(&serde_json::to_vec(&answer)?)
                .unwrap_err()
                .to_string(),
            NO_SOURCES
        );
        Ok(())
    }
}
