use super::super::acp::sanitize_multiline;
use super::super::{AnalystEvent, MANAGED_AGENT_DELEGATION_ATTACHED_METHOD};
use chrono::{DateTime, FixedOffset};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io;
use tokio::sync::broadcast;

const INTERRUPTION_MARKER: &str = "[Request interrupted by user]";
const TOOL_INTERRUPTION_MARKER: &str = "[Request interrupted by user for tool use]";

pub(super) struct PendingPrompt<'a> {
    pub(super) delegation_id: &'a str,
    pub(super) text: &'a str,
    pub(super) turn_id: &'a str,
}

/// The registered terminal input that this record shows, by its delegation ID.
pub(super) fn matching_native_input<'a>(
    record: &Value,
    pending: &'a std::collections::VecDeque<super::super::native_input::PendingNativeInput>,
) -> Option<&'a str> {
    let (text, queued_at) = if let Some((text, queued_at)) = absorbed_input(record) {
        (text.to_owned(), Some(queued_at))
    } else {
        let content = record.pointer("/message/content")?;
        if record["type"] != "user" || contains_tool_result(content) {
            return None;
        }
        (text_content(content), None)
    };
    let find = |text: &str| {
        pending.iter().find(|input| {
            input.expected_text == text && queued_at.is_none_or(|at| at >= input.registered_at)
        })
    };
    find(&text)
        .or_else(|| find(pasted_text(&text)?))
        .map(|input| input.delegation_id.as_str())
}

/// The text Claude Code took from its queue into the running turn, and when it was queued.
/// Claude writes no user message for it.
fn absorbed_input(record: &Value) -> Option<(&str, DateTime<FixedOffset>)> {
    let input = record.get("attachment")?;
    if input["type"] != "queued_command" {
        return None;
    }
    let queued_at = DateTime::parse_from_rfc3339(input["timestamp"].as_str()?).ok()?;
    Some((input["prompt"].as_str()?, queued_at))
}

/// The text of a message that is one paste and nothing else. Claude Code (seen in
/// 2.1.358) records a text pasted into its terminal between two tags with one ID.
fn pasted_text(text: &str) -> Option<&str> {
    let (id, rest) = text
        .trim_start_matches('\n')
        .strip_prefix("<pasted_content id=\"")?
        .split_once("\">\n")?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    rest.trim_end_matches('\n')
        .strip_suffix(&format!("\n</pasted_content id=\"{id}\">"))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum IngestOutcome {
    None,
    Controlled(String),
    Native(String),
}

#[derive(Debug)]
struct ToolCall {
    name: String,
    input: Value,
}

#[derive(Debug)]
struct ActiveTurn {
    turn_id: String,
    prompt_ids: HashSet<String>,
    text: String,
    error: Option<String>,
    tools: HashMap<String, ToolCall>,
}

pub(super) struct TranscriptState {
    generation: String,
    session_id: String,
    events: broadcast::Sender<AnalystEvent>,
    active: Option<ActiveTurn>,
    /// promptIds of hidden (isMeta) user inputs seen while idle. Claude Code starts its own
    /// turns from such inputs (scheduled prompts, cross-session messages); the turn they start
    /// is attributed to these prompts.
    meta_prompt_ids: Vec<String>,
    /// promptIds of the turn that settled last. An interruption marker under one of them
    /// comes after its turn ended and must not cancel the next one.
    settled_prompt_ids: HashSet<String>,
    /// promptId of the latest command the user ran in Claude Code itself, such as /model.
    /// Claude records it as a hidden caveat followed by the command and its output under the
    /// same promptId, and no model turn follows. The next caveat replaces it.
    local_command_prompt_id: Option<String>,
    /// Never repeated from an API error, which can quote the request.
    private_values: Vec<String>,
}

impl TranscriptState {
    pub(super) fn new(
        generation: String,
        session_id: String,
        events: broadcast::Sender<AnalystEvent>,
    ) -> Self {
        Self {
            generation,
            session_id,
            events,
            active: None,
            meta_prompt_ids: Vec::new(),
            settled_prompt_ids: HashSet::new(),
            local_command_prompt_id: None,
            private_values: Vec::new(),
        }
    }

    pub(super) fn redacting(mut self, private_values: Vec<String>) -> Self {
        self.private_values = private_values;
        self
    }

    pub(super) fn active_turn_id(&self) -> Option<&str> {
        self.active.as_ref().map(|turn| turn.turn_id.as_str())
    }

    /// Claude has received hidden input while idle and may be starting a turn of its own.
    #[cfg(test)]
    pub(super) fn hidden_input_pending(&self) -> bool {
        self.active.is_none() && !self.meta_prompt_ids.is_empty()
    }

    #[cfg(test)]
    pub(super) fn ingest(
        &mut self,
        record: &Value,
        controlled: Option<PendingPrompt<'_>>,
    ) -> io::Result<Option<String>> {
        match self.ingest_with_native(record, controlled, None)? {
            IngestOutcome::Controlled(turn_id) => Ok(Some(turn_id)),
            IngestOutcome::None => Ok(None),
            IngestOutcome::Native(_) => unreachable!("test ingest has no native registration"),
        }
    }

    /// Ingest one complete Claude transcript record. The outcome identifies the exact CCCC input
    /// whose authoritative transcript echo established ownership.
    pub(super) fn ingest_with_native(
        &mut self,
        record: &Value,
        controlled: Option<PendingPrompt<'_>>,
        native: Option<&str>,
    ) -> io::Result<IngestOutcome> {
        if record.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            return Ok(IngestOutcome::None);
        }
        if record.get("isMeta").and_then(Value::as_bool) == Some(true) {
            self.ingest_meta(record);
            return Ok(IngestOutcome::None);
        }
        if let Some(observed) = record
            .get("sessionId")
            .or_else(|| record.get("session_id"))
            .and_then(Value::as_str)
            && observed != self.session_id
        {
            return invalid("Claude transcript record belongs to a different session");
        }
        if super::transcript_ack::is_resume_ack(record) {
            // The acknowledgement answers the hidden resume prompt; nothing else may claim it.
            self.meta_prompt_ids.clear();
            return Ok(IngestOutcome::None);
        }
        match record.get("type").and_then(Value::as_str) {
            Some("user") if self.is_local_command(record) => Ok(IngestOutcome::None),
            Some("user") => self.ingest_user(record, controlled, native),
            Some("attachment") => Ok(self.attach_to_running_turn(native)),
            Some("assistant") => {
                if controlled.is_some() && self.active.is_none() && !self.meta_prompt_ids.is_empty()
                {
                    return invalid(
                        "Claude autonomous output raced a pending CCCC prompt; turn ownership is ambiguous",
                    );
                }
                self.ingest_assistant(record)?;
                Ok(IngestOutcome::None)
            }
            Some("system")
                if record.get("subtype").and_then(Value::as_str) == Some("turn_duration") =>
            {
                self.settle("completed", None);
                Ok(IngestOutcome::None)
            }
            _ => Ok(IngestOutcome::None),
        }
    }

    /// The running turn also answers this registered input.
    fn attach_to_running_turn(&mut self, native: Option<&str>) -> IngestOutcome {
        let (Some(turn_id), Some(delegation_id)) = (self.active_turn_id(), native) else {
            return IngestOutcome::None;
        };
        self.publish(
            json!({
                "method":MANAGED_AGENT_DELEGATION_ATTACHED_METHOD,
                "params":{"threadId":self.session_id,"turnId":turn_id}
            }),
            Some(delegation_id.to_owned()),
        );
        IngestOutcome::Native(delegation_id.to_owned())
    }

    fn ingest_user(
        &mut self,
        record: &Value,
        controlled: Option<PendingPrompt<'_>>,
        native: Option<&str>,
    ) -> io::Result<IngestOutcome> {
        let content = record.pointer("/message/content").unwrap_or(&Value::Null);
        if contains_tool_result(content) {
            self.ingest_tool_results(content);
            return Ok(IngestOutcome::None);
        }
        let text = text_content(content);
        if matches!(text.trim(), INTERRUPTION_MARKER | TOOL_INTERRUPTION_MARKER) {
            let prompt_id = required_prompt_id(record)?;
            // Claude Code writes the marker when it aborts the running request: under the
            // turn's own prompt when the user stops it, and under the next prompt when input
            // queued during the turn interrupts it (that prompt's record follows). A marker
            // for a turn that already ended, or with no turn running, settles nothing.
            if self.active.as_ref().is_some_and(|turn| {
                turn.prompt_ids.contains(prompt_id) || !self.settled_prompt_ids.contains(prompt_id)
            }) {
                self.settle("cancelled", None);
            }
            return Ok(IngestOutcome::None);
        }
        if text.trim().is_empty() {
            return Ok(IngestOutcome::None);
        }
        if let Some(turn) = self.active.as_mut() {
            if let Some(prompt_id) = record
                .get("promptId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                turn.prompt_ids.insert(prompt_id.to_owned());
            }
            // Claude's native terminal accepts follow-up input while a turn is active and owns
            // whether that input steers or queues. An unregistered human correction remains part
            // of the same visible turn and must not invalidate the managed session.
            return Ok(self.attach_to_running_turn(native));
        }
        let prompt_id = required_prompt_id(record)?.to_owned();
        let (turn_id, requested_delegation_id, outcome) = match controlled {
            Some(controlled) if controlled.text == text => (
                controlled.turn_id.to_owned(),
                Some(controlled.delegation_id.to_owned()),
                IngestOutcome::Controlled(controlled.turn_id.to_owned()),
            ),
            Some(_) => {
                return invalid(
                    "terminal input raced a pending CCCC Claude prompt; turn ownership is ambiguous",
                );
            }
            None => match native {
                Some(delegation_id) => (
                    format!("claude-{prompt_id}"),
                    Some(delegation_id.to_owned()),
                    IngestOutcome::Native(delegation_id.to_owned()),
                ),
                None => (format!("claude-{prompt_id}"), None, IngestOutcome::None),
            },
        };
        self.open_turn(turn_id, HashSet::from([prompt_id]), requested_delegation_id);
        Ok(outcome)
    }

    fn ingest_assistant(&mut self, record: &Value) -> io::Result<()> {
        let mut messages = Vec::new();
        if self.active.is_none() {
            // Claude Code answers some hidden inputs (scheduled prompts, messages from other
            // Claude sessions, delivery notices) in a turn of its own. Output that follows such an
            // input belongs to that turn; any other output without a turn is still a desync and
            // fails closed.
            let Some(first) = self.meta_prompt_ids.first().cloned() else {
                return invalid(
                    "Claude emitted assistant output without an active transcript turn",
                );
            };
            let prompt_ids = self.meta_prompt_ids.drain(..).collect();
            self.open_turn(format!("claude-{first}"), prompt_ids, None);
        }
        let active = self.active.as_mut().expect("active turn");
        let content = record.pointer("/message/content").unwrap_or(&Value::Null);
        let api_error = record.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true)
            || record.get("error").is_some_and(|value| !value.is_null());
        for block in content.as_array().into_iter().flatten() {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let text = if api_error {
                        sanitize_multiline(text, &self.private_values).into()
                    } else {
                        std::borrow::Cow::Borrowed(text)
                    };
                    if !text.is_empty() {
                        active.text.push_str(&text);
                        let message = json!({
                            "method":"item/agentMessage/delta",
                            "params":{
                                "threadId":self.session_id,
                                "turnId":active.turn_id,
                                "itemId":format!("{}-message", active.turn_id),
                                "delta":text,
                            }
                        });
                        messages.push(message);
                    }
                }
                Some("tool_use") => {
                    let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if !id.is_empty() && !name.is_empty() {
                        active.tools.insert(
                            id.to_owned(),
                            ToolCall {
                                name: name.to_owned(),
                                input: block.get("input").cloned().unwrap_or(Value::Null),
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        if api_error {
            let code = record
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("provider_error");
            let detail = sanitize_multiline(&text_content(content), &self.private_values);
            active.error = Some(if detail.trim().is_empty() {
                format!("Claude turn failed: {code}")
            } else {
                format!("Claude turn failed ({code}): {}", detail.trim())
            });
        }
        for message in messages {
            self.publish(message, None);
        }
        // Claude Code 2.1.330 ends a turn that an API error stops with this synthetic message
        // alone; no turn_duration follows. Retries that recover, failed auxiliary requests and
        // output-limit continuations write no such message, so it settles the turn.
        if record.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true)
            && record.pointer("/message/model").and_then(Value::as_str) == Some("<synthetic>")
        {
            self.settle("failed", None);
        }
        Ok(())
    }

    /// Hidden user input never starts a CCCC-owned turn and never matches a pending CCCC
    /// prompt, but Claude may answer it in a turn of its own, so remember its promptId.
    fn ingest_meta(&mut self, record: &Value) {
        if record.get("type").and_then(Value::as_str) != Some("user")
            || record
                .get("sessionId")
                .or_else(|| record.get("session_id"))
                .and_then(Value::as_str)
                .is_some_and(|observed| observed != self.session_id)
        {
            return;
        }
        let content = record.pointer("/message/content").unwrap_or(&Value::Null);
        if contains_tool_result(content) {
            return;
        }
        let Some(prompt_id) = record
            .get("promptId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        if text_content(content)
            .trim_start()
            .starts_with(LOCAL_COMMAND_CAVEAT)
        {
            self.local_command_prompt_id = Some(prompt_id.to_owned());
            return;
        }
        match self.active.as_mut() {
            Some(active) => {
                active.prompt_ids.insert(prompt_id.to_owned());
            }
            None => {
                if !self.meta_prompt_ids.iter().any(|id| id == prompt_id) {
                    self.meta_prompt_ids.push(prompt_id.to_owned());
                }
            }
        }
    }

    fn open_turn(
        &mut self,
        turn_id: String,
        prompt_ids: HashSet<String>,
        requested_delegation_id: Option<String>,
    ) {
        self.meta_prompt_ids.clear();
        self.active = Some(ActiveTurn {
            turn_id: turn_id.clone(),
            prompt_ids,
            text: String::new(),
            error: None,
            tools: HashMap::new(),
        });
        self.publish(
            json!({
                "method":"turn/started",
                "params":{"threadId":self.session_id,"turn":{"id":turn_id}}
            }),
            requested_delegation_id,
        );
    }

    fn ingest_tool_results(&mut self, content: &Value) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let mut messages = Vec::new();
        for block in content.as_array().into_iter().flatten() {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let id = block
                .get("tool_use_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some(call) = active.tools.remove(id) else {
                continue;
            };
            let Some((server, tool)) = managed_tool_name(&call.name) else {
                continue;
            };
            if server != "cccc" {
                continue;
            }
            let text = text_content(block.get("content").unwrap_or(&Value::Null));
            let structured = serde_json::from_str::<Value>(&text).ok();
            let mut result = json!({"content":[{"type":"text","text":text}]});
            if let Some(structured) = structured {
                result["structuredContent"] = structured;
            }
            let status = if block.get("is_error").and_then(Value::as_bool) == Some(true) {
                "failed"
            } else {
                "completed"
            };
            messages.push(json!({
                "method":"item/completed",
                "params":{
                    "threadId":self.session_id,
                    "turnId":active.turn_id,
                    "item":{
                        "id":id,
                        "type":"mcpToolCall",
                        "status":status,
                        "server":server,
                        "tool":tool,
                        "title":tool,
                        "arguments":{"tool_arguments":call.input},
                        "result":result,
                    }
                }
            }));
        }
        for message in messages {
            self.publish(message, None);
        }
    }

    fn settle(&mut self, requested_status: &str, requested_error: Option<&str>) {
        self.meta_prompt_ids.clear();
        let Some(mut active) = self.active.take() else {
            return;
        };
        self.settled_prompt_ids = std::mem::take(&mut active.prompt_ids);
        let error = requested_error.map(str::to_owned).or(active.error);
        let status = if error.is_some() {
            "failed"
        } else {
            requested_status
        };
        self.publish(
            json!({
                "method":"item/completed",
                "params":{
                    "threadId":self.session_id,
                    "turnId":active.turn_id,
                    "item":{
                        "id":format!("{}-message", active.turn_id),
                        "type":"agentMessage",
                        "text":active.text,
                    }
                }
            }),
            None,
        );
        self.publish(
            json!({
                "method":"turn/completed",
                "params":{
                    "threadId":self.session_id,
                    "turn":{
                        "id":active.turn_id,
                        "status":status,
                        "error":error,
                    }
                }
            }),
            None,
        );
    }

    fn publish(&self, message: Value, requested_delegation_id: Option<String>) {
        let _ = self.events.send(AnalystEvent {
            generation: self.generation.clone(),
            message,
            requested_delegation_id,
        });
    }
}

fn required_prompt_id(record: &Value) -> io::Result<&str> {
    record
        .get("promptId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude user record omitted promptId",
            )
        })
}

fn contains_tool_result(content: &Value) -> bool {
    content.as_array().is_some_and(|blocks| {
        blocks
            .iter()
            .any(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
    })
}

const LOCAL_COMMAND_CAVEAT: &str = "<local-command-caveat>";
const LOCAL_COMMAND_RECORDS: [&str; 3] = [
    "<command-name>",
    "<local-command-stdout>",
    "<local-command-stderr>",
];

impl TranscriptState {
    /// A record of a command the user ran in Claude Code itself, not input for the model.
    /// Only its caveat's promptId identifies it: input that reaches the model, such as a
    /// skill or pasted text, can carry the same tags.
    fn is_local_command(&self, record: &Value) -> bool {
        let Some(prompt_id) = record.get("promptId").and_then(Value::as_str) else {
            return false;
        };
        if self.local_command_prompt_id.as_deref() != Some(prompt_id.trim()) {
            return false;
        }
        let content = record.pointer("/message/content").unwrap_or(&Value::Null);
        let text = text_content(content);
        let text = text.trim_start();
        LOCAL_COMMAND_RECORDS
            .iter()
            .any(|tag| text.starts_with(tag))
    }
}

fn text_content(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

fn managed_tool_name(value: &str) -> Option<(&str, &str)> {
    value.strip_prefix("mcp__")?.split_once("__")
}

fn invalid<T>(message: impl Into<String>) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn harness() -> (TranscriptState, broadcast::Receiver<AnalystEvent>) {
        let (events, receiver) = broadcast::channel(32);
        (
            TranscriptState::new("generation-1".into(), "session-1".into(), events),
            receiver,
        )
    }

    #[test]
    fn missing_native_echo_does_not_steal_or_block_a_later_claude_result() {
        let (mut state, mut events) = harness();
        let mut pending = std::collections::VecDeque::new();
        for (id, text) in [
            ("missing", "missing input"),
            ("later", "inspect the fixture"),
        ] {
            super::super::super::native_input::register(&mut pending, id.into(), text.into())
                .expect("valid synthetic Claude record");
        }
        let record = json!({
            "type":"user","sessionId":"session-1","promptId":"confirmed-prompt",
            "message":{"content":"inspect the fixture"}
        });
        let matched = matching_native_input(&record, &pending).expect("match the later input");
        assert_eq!(
            state
                .ingest_with_native(&record, None, Some(matched))
                .expect("valid synthetic Claude record"),
            IngestOutcome::Native("later".into())
        );
        super::super::super::native_input::forget(&mut pending, "later");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].delegation_id, "missing");
        let started = events.try_recv().expect("native lifecycle event");
        assert_eq!(started.requested_delegation_id.as_deref(), Some("later"));
        state
            .ingest(
                &json!({"type":"assistant","sessionId":"session-1",
                "message":{"content":[{"type":"text","text":"the synthetic result"}]}}),
                None,
            )
            .expect("valid synthetic Claude record");
        state
            .ingest(
                &json!({"type":"system","sessionId":"session-1","subtype":"turn_duration"}),
                None,
            )
            .expect("valid synthetic Claude record");
        assert_eq!(
            events.try_recv().expect("native lifecycle event").message["params"]["delta"],
            "the synthetic result"
        );
        assert_eq!(
            events.try_recv().expect("native lifecycle event").message["params"]["item"]["text"],
            "the synthetic result"
        );
        assert_eq!(
            events.try_recv().expect("native lifecycle event").message["params"]["turn"]["status"],
            "completed"
        );
    }

    /// The record Claude Code 2.1.358 writes for a text pasted into its terminal.
    fn pasted(text: &str) -> Value {
        json!({
            "type":"user","sessionId":"session-1","promptId":"pasted-prompt","promptSource":"typed",
            "message":{"role":"user","content":
                format!("\n\n<pasted_content id=\"0fe9\">\n{text}\n</pasted_content id=\"0fe9\">\n")}
        })
    }

    #[test]
    fn an_input_pasted_into_the_terminal_is_recognized_inside_claudes_paste_tag() {
        let text = "Ship it?\n\n{\"event_id\":\"1\"}\n";
        for while_busy in [false, true] {
            let (mut state, mut events) = harness();
            if while_busy {
                let turn = json!({"type":"user","sessionId":"session-1","promptId":"earlier",
                    "message":{"content":"typed by the user"}});
                state.ingest(&turn, None).expect("earlier turn");
                events.try_recv().expect("earlier turn started");
            }
            let mut pending = std::collections::VecDeque::new();
            for (id, text) in [("other", "Ship it?"), ("pasted", text)] {
                super::super::super::native_input::register(&mut pending, id.into(), text.into())
                    .expect("registered input");
            }
            let record = pasted(text);
            let matched = matching_native_input(&record, &pending);
            assert_eq!(
                state
                    .ingest_with_native(&record, None, matched)
                    .expect("pasted record"),
                IngestOutcome::Native("pasted".into()),
                "while busy: {while_busy}"
            );
            let event = events.try_recv().expect("the input is attributed");
            assert_eq!(event.requested_delegation_id.as_deref(), Some("pasted"));
        }
    }

    #[test]
    fn an_input_claude_took_into_the_running_turn_belongs_to_that_turn() {
        let long = "Include the latest count.\nOne more detail.";
        let wrapped =
            format!("<pasted_content id=\"cc7a\">\n{long}\n</pasted_content id=\"cc7a\">");
        for (text, recorded) in [
            ("Include the count.", "Include the count."),
            (long, &wrapped),
        ] {
            let (mut state, mut events) = harness();
            let before = chrono::Utc::now();
            let mut pending = std::collections::VecDeque::new();
            super::super::super::native_input::register(&mut pending, "later".into(), text.into())
                .expect("registered input");
            // Claude Code 2.1.358 writes this instead of a user message.
            let record = json!({"type":"attachment","isSidechain":false,"sessionId":"session-1",
                "attachment":{"type":"queued_command","prompt":recorded,"commandMode":"prompt",
                    "origin":{"kind":"human"},"humanTurn":true,"timestamp":chrono::Utc::now()}});

            // With no turn running there is nothing it could belong to.
            let matched = matching_native_input(&record, &pending);
            assert_eq!(matched, Some("later"));
            let outcome = state.ingest_with_native(&record, None, matched);
            assert_eq!(outcome.expect("queue record"), IngestOutcome::None);
            assert!(events.try_recv().is_err());

            let first = json!({"type":"user","sessionId":"session-1","promptId":"first",
                "message":{"content":"Read the file."}});
            state.ingest(&first, None).expect("the running turn");
            events.try_recv().expect("the running turn started");
            for (field, value) in [
                ("type", json!("file")),
                ("prompt", json!("Include the count, please.")),
                // The same words, typed in Claude before CCCC had them.
                (
                    "timestamp",
                    json!(before - chrono::TimeDelta::milliseconds(1)),
                ),
            ] {
                let mut other = record.clone();
                other["attachment"][field] = value;
                assert_eq!(matching_native_input(&other, &pending), None, "{field}");
            }
            let outcome = state.ingest_with_native(&record, None, matched);
            assert_eq!(
                outcome.expect("queue record"),
                IngestOutcome::Native("later".into())
            );
            let event = events.try_recv().expect("the input joins the turn");
            assert_eq!(
                event.message["method"],
                MANAGED_AGENT_DELEGATION_ATTACHED_METHOD
            );
            assert_eq!(event.message["params"]["turnId"], "claude-first");
            assert_eq!(event.requested_delegation_id.as_deref(), Some("later"));
            assert_eq!(state.active_turn_id(), Some("claude-first"));
        }
    }

    #[test]
    fn only_the_exact_text_inside_the_paste_tag_is_taken_for_an_input() {
        let mut pending = std::collections::VecDeque::new();
        super::super::super::native_input::register(&mut pending, "ours".into(), "Ship it?".into())
            .expect("registered input");
        for other in ["Ship it? Yes.", "Ship it?\n", " Ship it?"] {
            assert!(matching_native_input(&pasted(other), &pending).is_none());
        }
        let tagged = |text: &str| json!({"type":"user","sessionId":"session-1","promptId":"p","message":{"content":text}});
        for typed in [
            // The user typed around a paste of their own.
            "Look:\n\n<pasted_content id=\"1\">\nShip it?\n</pasted_content id=\"1\">\n",
            "\n\n<pasted_content id=\"1\">\nShip it?\n</pasted_content id=\"1\">\nYes.",
            "\n\n<pasted_content id=\"1\">\nShip it?\n</pasted_content id=\"2\">\n",
            "\n\n<pasted_content id=\"\">\nShip it?\n</pasted_content id=\"\">\n",
            "\n\n<pasted_content id=\"a\nb\">\nShip it?\n</pasted_content id=\"a\nb\">\n",
        ] {
            assert!(matching_native_input(&tagged(typed), &pending).is_none());
        }
        // Pasted while Claude was answering, it waits in the queue and is recorded as "queued".
        let mut waited = pasted("Ship it?");
        waited["promptSource"] = json!("queued");
        assert_eq!(matching_native_input(&waited, &pending), Some("ours"));
        // An input that itself holds such a tag still matches as it was sent.
        let quoted = "<pasted_content id=\"1\">\nShip it?\n</pasted_content id=\"1\">";
        super::super::super::native_input::register(&mut pending, "quoted".into(), quoted.into())
            .expect("registered input");
        for record in [tagged(quoted), pasted(quoted)] {
            assert_eq!(matching_native_input(&record, &pending), Some("quoted"));
        }
    }

    fn local_model_command(state: &mut TranscriptState, prompt_id: &str) {
        // The three records Claude Code 2.1.327 writes after /model is confirmed.
        for record in [
            json!({"type":"user","sessionId":"session-1","promptId":prompt_id,"isMeta":true,
                "message":{"content":"<local-command-caveat>The command below was run directly in Claude Code, not sent to you as a request, and its output goes straight to the user. It's recorded here as context for later messages.</local-command-caveat>"}}),
            json!({"type":"user","sessionId":"session-1","promptId":prompt_id,
                "message":{"content":"<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>sonnet</command-args>"}}),
            json!({"type":"user","sessionId":"session-1","promptId":prompt_id,
                "message":{"content":"<local-command-stdout>Set model to Sonnet 5.5</local-command-stdout>"}}),
        ] {
            assert_eq!(
                state.ingest(&record, None).expect("local command record"),
                None
            );
        }
    }

    #[test]
    fn a_local_command_opens_no_turn_and_the_next_prompt_runs() {
        let (mut state, mut events) = harness();
        local_model_command(&mut state, "local-1");
        assert_eq!(state.active_turn_id(), None);
        assert!(!state.hidden_input_pending());
        assert!(events.try_recv().is_err(), "a local command starts no turn");

        let turn_id = state
            .ingest(
                &json!({"type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":"inspect this"}}),
                Some(PendingPrompt {
                    delegation_id: "delegation-1",
                    text: "inspect this",
                    turn_id: "claude-controlled-1",
                }),
            )
            .expect("user record")
            .expect("matched prompt");
        assert_eq!(turn_id, "claude-controlled-1");
        state
            .ingest(
                &json!({"type":"assistant","sessionId":"session-1",
                    "message":{"content":[{"type":"text","text":"done"}]}}),
                None,
            )
            .expect("assistant record");
        state
            .ingest(
                &json!({"type":"system","sessionId":"session-1","subtype":"turn_duration"}),
                None,
            )
            .expect("turn end");
        assert_eq!(state.active_turn_id(), None);
        let statuses: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
            .filter_map(|event| {
                event.message["params"]["turn"]["status"]
                    .as_str()
                    .map(str::to_owned)
            })
            .collect();
        assert_eq!(statuses.last().map(String::as_str), Some("completed"));
    }

    #[test]
    fn command_tags_without_a_local_caveat_are_still_input() {
        // Text with the same tags under another promptId, as when it is pasted, reaches the
        // model. (A real skill record starts with <command-message> and has no caveat.)
        let (mut state, _events) = harness();
        local_model_command(&mut state, "local-1");
        state
            .ingest(
                &json!({"type":"user","sessionId":"session-1","promptId":"skill-1",
                    "message":{"content":"<command-name>/review</command-name>"}}),
                None,
            )
            .expect("skill record");
        assert_eq!(state.active_turn_id(), Some("claude-skill-1"));
    }

    #[test]
    fn controlled_prompt_is_correlated_and_completed_once() {
        let (mut state, mut events) = harness();
        let turn_id = state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":"inspect this"}
                }),
                Some(PendingPrompt {
                    delegation_id: "delegation-1",
                    text: "inspect this",
                    turn_id: "claude-controlled-1",
                }),
            )
            .expect("user record")
            .expect("matched prompt");
        assert_eq!(turn_id, "claude-controlled-1");
        let started = events.try_recv().expect("started");
        assert_eq!(
            started.requested_delegation_id.as_deref(),
            Some("delegation-1")
        );

        state
            .ingest(
                &json!({
                    "type":"assistant","sessionId":"session-1",
                    "message":{"content":[{"type":"text","text":"answer"}]}
                }),
                None,
            )
            .expect("assistant");
        state
            .ingest(
                &json!({"type":"system","sessionId":"session-1","subtype":"turn_duration"}),
                None,
            )
            .expect("terminal");
        assert_eq!(
            events.try_recv().expect("delta").message["method"],
            "item/agentMessage/delta"
        );
        let completed_item = events.try_recv().expect("completed item");
        assert_eq!(completed_item.message["params"]["item"]["text"], "answer");
        let completed_turn = events.try_recv().expect("completed turn");
        assert_eq!(
            completed_turn.message["params"]["turn"]["status"],
            "completed"
        );
        assert!(state.active_turn_id().is_none());
    }

    #[test]
    fn terminal_race_is_rejected_instead_of_misattributed() {
        let (mut state, _) = harness();
        let error = state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-terminal",
                    "message":{"content":"terminal input"}
                }),
                Some(PendingPrompt {
                    delegation_id: "delegation-1",
                    text: "controlled input",
                    turn_id: "claude-controlled-1",
                }),
            )
            .expect_err("ambiguous ownership");
        assert!(error.to_string().contains("ownership is ambiguous"));
    }

    #[test]
    fn native_follow_up_is_correlated_without_splitting_or_invalidating_the_turn() {
        let (mut state, mut events) = harness();
        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":"initial investigation"}
                }),
                Some(PendingPrompt {
                    delegation_id: "delegation-1",
                    text: "initial investigation",
                    turn_id: "claude-controlled-1",
                }),
            )
            .expect("controlled start");
        let _ = events.try_recv().expect("started");

        assert_eq!(
            state
                .ingest_with_native(
                    &json!({
                        "type":"user","sessionId":"session-1","promptId":"prompt-2",
                        "message":{"content":"include the new constraint"}
                    }),
                    None,
                    Some("delegation-2"),
                )
                .expect("native follow-up"),
            IngestOutcome::Native("delegation-2".into())
        );
        let associated = events.try_recv().expect("associated");
        assert_eq!(
            associated.message["method"],
            MANAGED_AGENT_DELEGATION_ATTACHED_METHOD
        );
        assert_eq!(
            associated.requested_delegation_id.as_deref(),
            Some("delegation-2")
        );
        assert_eq!(
            associated.message["params"]["turnId"],
            "claude-controlled-1"
        );

        assert_eq!(
            state
                .ingest_with_native(
                    &json!({
                        "type":"user","sessionId":"session-1","promptId":"prompt-manual",
                        "message":{"content":"a human terminal correction"}
                    }),
                    None,
                    None,
                )
                .expect("manual follow-up"),
            IngestOutcome::None
        );
        assert_eq!(state.active_turn_id(), Some("claude-controlled-1"));
    }

    #[test]
    fn resume_meta_prompt_is_ignored_before_the_real_user_prompt() {
        let (mut state, mut events) = harness();
        assert_eq!(
            state
                .ingest(
                    &json!({
                        "type":"user","sessionId":"session-1","promptId":"prompt-1",
                        "isMeta":true,
                        "message":{"content":"Continue from where you left off."}
                    }),
                    Some(PendingPrompt {
                        delegation_id: "delegation-1",
                        text: "inspect this",
                        turn_id: "claude-controlled-1",
                    }),
                )
                .expect("resume metadata"),
            None
        );
        assert!(events.try_recv().is_err());

        assert_eq!(
            state
                .ingest(
                    &json!({
                        "type":"user","sessionId":"session-1","promptId":"prompt-1",
                        "message":{"content":"inspect this"}
                    }),
                    Some(PendingPrompt {
                        delegation_id: "delegation-1",
                        text: "inspect this",
                        turn_id: "claude-controlled-1",
                    }),
                )
                .expect("real user prompt")
                .as_deref(),
            Some("claude-controlled-1")
        );
        let started = events.try_recv().expect("one started event");
        assert_eq!(started.message["method"], "turn/started");
        assert_eq!(
            started.requested_delegation_id.as_deref(),
            Some("delegation-1")
        );
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn interruption_and_provider_error_have_terminal_statuses() {
        let (state, mut events) = harness();
        let mut state = state.redacting(vec!["plain-credential".into()]);
        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":"slow work"}
                }),
                None,
            )
            .expect("external start");
        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":[{"type":"text","text":INTERRUPTION_MARKER}]}
                }),
                None,
            )
            .expect("interrupt");
        let statuses = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| event.message["method"] == "turn/completed")
            .map(|event| event.message["params"]["turn"]["status"].clone())
            .collect::<Vec<_>>();
        assert_eq!(statuses, [json!("cancelled")]);

        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-2",
                    "message":{"content":"next"}
                }),
                None,
            )
            .expect("second start");
        state
            .ingest(
                &json!({
                    "type":"assistant","sessionId":"session-1",
                    "error":"authentication_failed","isApiErrorMessage":true,
                    "message":{"model":"<synthetic>","content":[{"type":"text",
                        "text":"Not logged in: gateway refused plain-credential"}]}
                }),
                None,
            )
            .expect("provider error");
        let published: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        for event in &published {
            assert!(!event.message.to_string().contains("plain-credential"));
        }
        let failed = published
            .iter()
            .find(|event| event.message["method"] == "turn/completed")
            .expect("failed turn");
        assert_eq!(failed.message["params"]["turn"]["status"], "failed");
        assert!(
            failed.message["params"]["turn"]["error"]
                .as_str()
                .is_some_and(|value| value.contains("authentication_failed"))
        );
    }

    #[test]
    fn cccc_tool_result_preserves_structured_tracking_payload() {
        let (mut state, mut events) = harness();
        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1","promptId":"prompt-1",
                    "message":{"content":"delegate"}
                }),
                None,
            )
            .expect("start");
        state
            .ingest(
                &json!({
                    "type":"assistant","sessionId":"session-1",
                    "message":{"content":[{
                        "type":"tool_use","id":"tool-1",
                        "name":"mcp__cccc__cccc_tracked_send",
                        "input":{"group_id":"g1"}
                    }]}
                }),
                None,
            )
            .expect("tool use");
        state
            .ingest(
                &json!({
                    "type":"user","sessionId":"session-1",
                    "message":{"content":[{
                        "type":"tool_result","tool_use_id":"tool-1",
                        "content":[{"type":"text","text":"{\"task_id\":\"task-1\"}"}]
                    }]}
                }),
                None,
            )
            .expect("tool result");
        let tracked = std::iter::from_fn(|| events.try_recv().ok())
            .find(|event| event.message["params"]["item"]["type"] == "mcpToolCall")
            .expect("normalized tool result");
        assert_eq!(tracked.message["params"]["item"]["server"], "cccc");
        assert_eq!(
            tracked.message["params"]["item"]["tool"],
            "cccc_tracked_send"
        );
        assert_eq!(
            tracked.message["params"]["item"]["result"]["structuredContent"]["task_id"],
            "task-1"
        );
    }
}

#[cfg(test)]
#[path = "transcript_resume_ack_tests.rs"]
mod resume_ack_tests;

#[cfg(test)]
#[path = "transcript_interrupt_tests.rs"]
mod interrupt_tests;

#[cfg(test)]
#[path = "transcript_autonomous_tests.rs"]
mod autonomous_tests;

#[cfg(test)]
#[path = "transcript_api_error_tests.rs"]
mod api_error_tests;
