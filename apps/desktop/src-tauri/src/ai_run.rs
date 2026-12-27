//! Translate the managed gateway's wire format at the boundary of one Rig run.
//! Rig owns call pairing, history and turn order. Nothing here persists a run.
use super::{MAX_AI_PROMPT_BYTES, MAX_CALLS};
use anyhow::{Context, Result, bail, ensure};
use rig_agent::run::{AgentRun, ExecCall, ModelTurn, ModelTurnOutcome, TurnPolicy};
use rig_core::{
    message::{AssistantContent, Message, ToolName, UserContent},
    tool::{ToolOutput, ToolResult, validate::validate},
};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};
use zibblu_core::assistant::AiAgentTurn;

// The gateway binds its opaque replay key to the *original* argument strings.
// Retain only those wire envelopes. Re-serializing parsed JSON can break replay.
#[derive(Default)]
pub(super) struct GatewayTurns {
    envelopes: Vec<Value>,
    call_ids: HashSet<String>,
}

impl GatewayTurns {
    pub fn accept(
        &mut self,
        run: &mut AgentRun,
        response: AiAgentTurn,
        tools: &[Value],
    ) -> Result<()> {
        let policy = TurnPolicy::new(
            tools
                .iter()
                .filter_map(|t| t["name"].as_str().map(str::to_owned))
                .collect(),
            None,
            None,
        )?;
        let choice = match response {
            AiAgentTurn::Answer(text) => vec![AssistantContent::text(text)],
            AiAgentTurn::Calls { calls, replay } => {
                self.envelopes.extend(replay);
                calls
                    .into_iter()
                    .map(|call| {
                        ensure!(
                            self.call_ids.insert(call.id.clone())
                                && call.arguments.len() <= MAX_AI_PROMPT_BYTES,
                            "Invalid model tool call."
                        );
                        let name = ToolName::new(call.name).context("Invalid model tool name")?;
                        // Non-object or malformed JSON goes through Rig's malformed-call path.
                        let args = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
                        Ok(AssistantContent::tool_call(call.id, name, args))
                    })
                    .collect::<Result<Vec<_>>>()?
            }
        };
        let turn = ModelTurn::new(
            Default::default(),
            choice,
            Default::default(),
            policy,
            Value::Null,
        );
        ensure!(
            matches!(run.model_response(turn)?, ModelTurnOutcome::Continue { .. }),
            "The model requested an unsupported tool."
        );
        Ok(())
    }

    pub fn input(
        &self,
        history: &[Arc<Message>],
        prompt: &Message,
        finalize: bool,
    ) -> Result<Vec<Value>> {
        let mut input = Vec::new();
        if finalize {
            input.push(json!({"role":"system","content":"Retrieval has stopped. Answer now from available evidence only. If incomplete, state what you found and ask for the missing detail. Do not claim that nothing exists."}));
        }
        let mut envelopes = self.envelopes.iter();
        for msg in history.iter().map(AsRef::as_ref).chain([prompt]) {
            match msg {
                Message::System { content } => {
                    input.push(json!({"role":"system","content":content}))
                }
                Message::Assistant(reply)
                    if reply
                        .content
                        .iter()
                        .all(|part| matches!(part, AssistantContent::Text(_))) =>
                {
                    input.push(json!({"role":"assistant","content":reply.text()}))
                }
                Message::Assistant(_) => input.push(
                    envelopes
                        .next()
                        .context("Missing tool interaction.")?
                        .clone(),
                ),
                Message::User { content } => {
                    for part in content {
                        match part {
                            UserContent::Text(text) => {
                                input.push(json!({"role":"user","content":text.text}))
                            }
                            UserContent::ToolResult(result) => {
                                let [part] = result.content.as_slice() else {
                                    bail!("Invalid tool result.")
                                };
                                let output = part.as_text().context("Invalid tool result.")?;
                                input.push(json!({"type":"function_call_output","call_id":result.call.wire(),"output":output}));
                            }
                            _ => bail!("Unexpected retrieval input."),
                        }
                    }
                }
            }
        }
        ensure!(envelopes.next().is_none(), "Incomplete tool interaction.");
        Ok(input)
    }
}

pub(super) fn answer(run: &mut AgentRun, call: ExecCall, output: Value) -> Result<()> {
    run.answer(call.answer(ToolResult::success(ToolOutput::text(output.to_string()))))?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Budget {
    attempts: usize,
    seen: HashSet<(String, String)>,
    pub finalize: bool,
}

impl Budget {
    // Account for all calls including refusals. A mixed batch may still make
    // progress. Every id needs a result, even beyond the execution budget.
    pub fn start_batch(&mut self, count: usize) {
        self.finalize = true;
        self.attempts += count;
    }

    // A call may refer to an item another search in the same batch has yet to
    // return. It spent an attempt but did not read the source.
    pub fn unknown_source(&mut self, name: &str, args: &Value) {
        self.seen.remove(&(name.to_owned(), args.to_string()));
    }

    pub fn admit(
        &mut self,
        remaining_in_batch: usize,
        name: &str,
        args: &Value,
        schema: &Value,
    ) -> Result<(), Value> {
        if self.attempts - remaining_in_batch > MAX_CALLS {
            return Err(json!({"status":"retrieval_limit"}));
        }
        if !self.seen.insert((name.to_owned(), args.to_string())) {
            return Err(json!({"status":"already_requested","hint":"Use the earlier result."}));
        }
        self.finalize = self.attempts >= MAX_CALLS;
        if validate(schema, args).is_err() {
            return Err(json!({"status":"invalid_arguments","hint":"Check the tool parameters."}));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig_agent::run::{AgentRunStep, PendingToolCall};
    use zibblu_core::assistant::AiToolCall;

    #[test]
    fn prior_text_does_not_consume_a_tool_envelope() -> Result<()> {
        let previous = [
            Arc::new(Message::user("photo")),
            Arc::new(Message::assistant("a racing car")),
        ];
        let input =
            GatewayTurns::default().input(&previous, &Message::user("which one?"), false)?;
        assert_eq!(
            input[1],
            json!({"role":"assistant","content":"a racing car"})
        );
        assert_eq!(input[2]["content"], "which one?");
        Ok(())
    }

    #[test]
    fn rig_pairs_an_over_budget_batch_and_keeps_the_gateway_envelope() -> Result<()> {
        let mut run = AgentRun::new("我给dell发的那张图片里面是啥").max_turns(MAX_CALLS + 1);
        let mut gateway = GatewayTurns::default();
        let mut budget = Budget::default();
        let tools = [json!({"name":"search_files","parameters":{"type":"object"}})];
        assert!(matches!(
            run.next_step()?,
            AgentRunStep::CallModel { turn: 1, .. }
        ));
        // Seven calls followed by two in one provider response. The ninth
        // receives a refusal but must still be paired before final synthesis.
        let mut count = 0;
        for batch in [7, 2] {
            let mut calls = vec![];
            let mut wire = vec![];
            for _ in 0..batch {
                count += 1;
                let id = format!("id{count}");
                let arguments = format!(r#"{{ "query": "item {count}" }}"#);
                wire.push(json!({"id":id,"type":"function","function":{"name":"search_files","arguments":arguments}}));
                calls.push(AiToolCall {
                    id,
                    name: "search_files".into(),
                    arguments,
                });
            }
            let envelope = json!({"role":"assistant","tool_calls":wire,"replay_state":"0123456789abcdef0123456789abcdef"});
            gateway.accept(
                &mut run,
                AiAgentTurn::Calls {
                    calls,
                    replay: vec![envelope.clone()],
                },
                &tools,
            )?;
            let AgentRunStep::CallTools { calls } = run.next_step()? else {
                panic!("expected tool calls")
            };
            budget.start_batch(calls.len());
            let mut iter = calls.into_iter();
            while let Some(pending) = iter.next() {
                let PendingToolCall::Execute(call) = pending else {
                    panic!("invalid call")
                };
                let status = budget
                    .admit(
                        iter.len(),
                        call.name().as_str(),
                        &call.arguments(),
                        &tools[0]["parameters"],
                    )
                    .map(|_| json!({"status":"ok"}))
                    .unwrap_or_else(|status| status);
                answer(&mut run, call, status)?;
            }
            let AgentRunStep::CallModel {
                history, prompt, ..
            } = run.next_step()?
            else {
                panic!("expected model")
            };
            let input = gateway.input(&history, &prompt, budget.finalize)?;
            assert!(input.contains(&envelope));
            assert_eq!(
                input
                    .iter()
                    .filter(|v| v["type"] == "function_call_output")
                    .count(),
                count
            );
            assert_eq!(budget.finalize, count > MAX_CALLS);
            if budget.finalize {
                assert_eq!(input.last().unwrap()["call_id"], "id9");
                assert!(
                    input.last().unwrap()["output"]
                        .as_str()
                        .unwrap()
                        .contains("retrieval_limit")
                );
            }
        }
        gateway.accept(
            &mut run,
            AiAgentTurn::Answer("请确认是哪一个会话。".into()),
            &[],
        )?;
        let AgentRunStep::Done(answer) = run.next_step()? else {
            panic!("expected done")
        };
        assert_eq!(answer.output(), "请确认是哪一个会话。");
        Ok(())
    }

    #[test]
    fn unknown_source_can_be_requested_after_search_returns_it() {
        let mut budget = Budget::default();
        let args = json!({"number":1});
        budget.start_batch(2);
        budget.admit(1, "view_image", &args, &json!({})).unwrap();
        budget.unknown_source("view_image", &args);
        budget
            .admit(0, "search_files", &json!({}), &json!({}))
            .unwrap();
        budget.start_batch(1);
        budget.admit(0, "view_image", &args, &json!({})).unwrap();
        assert_eq!(budget.attempts, 3);
    }

    #[test]
    fn duplicate_only_batch_stops_without_another_retrieval() {
        let mut budget = Budget::default();
        let args = json!({"chat":"dell","direction":"sent"});
        budget.start_batch(1);
        budget.admit(0, "search_files", &args, &json!({})).unwrap();
        assert!(!budget.finalize);
        budget.start_batch(1);
        let refused = budget
            .admit(0, "search_files", &args, &json!({}))
            .unwrap_err();
        assert_eq!(refused["status"], "already_requested");
        assert!(budget.finalize);
    }
}
