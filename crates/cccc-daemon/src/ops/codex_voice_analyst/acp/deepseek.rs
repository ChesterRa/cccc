//! Evidence specific to DeepSeek Harness. Prompt ownership, cancellation
//! and publication stay in the single ACP protocol loop.
use crate::ops::deepseek_runtime::{Policy, normalize_turn_error};
use serde_json::{Value, json};
use std::{io, time::Duration};
use tokio::time::Instant;

const SILENCE: Duration = Duration::from_secs(cccc_contracts::DEEPSEEK_TURN_TIMEOUT_SECONDS);
pub(super) const TIMEOUT: &str = "DeepSeek ACP turn timed out";

#[derive(Default)]
pub(super) struct Silence {
    deadline: Option<Instant>,
    pub timed_out: bool,
}

impl Silence {
    pub fn progress(&mut self, now: Instant) {
        if !self.timed_out {
            self.deadline = Some(now + SILENCE);
        }
    }
    pub fn cancel(&mut self, now: Instant) {
        self.timed_out = true;
        self.deadline = Some(now + super::STOP_TIMEOUT);
    }
    pub async fn wait(&self) {
        match self.deadline {
            Some(deadline) => tokio::time::sleep_until(deadline).await,
            None => std::future::pending().await,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Admission {
    Accepted,
    Busy,
    Unknown,
}

fn classify(error: &Value, pinned: bool) -> Admission {
    if !pinned {
        return Admission::Unknown;
    }
    match (
        error["code"].as_i64(),
        error["message"].as_str().unwrap_or_default(),
    ) {
        (Some(-32603), text) if text.starts_with("Internal error: turn failed: ") => {
            Admission::Accepted
        }
        (Some(-32602), "Invalid params: a prompt is already in flight for this session") => {
            Admission::Busy
        }
        _ => Admission::Unknown,
    }
}

pub(super) struct Failure {
    pub admission: Admission,
    rpc_code: Option<i64>,
    pub detail: Value,
    pub stop: bool,
}

impl Failure {
    pub fn record(policy: &Policy, generation: &str, error: &Value, private: &[String]) -> Self {
        // Classify the complete frame before any truncation, and durably
        // block future launches before notifying either reader of this turn.
        let admission = classify(error, policy.pinned);
        let (detail, stop) = normalize_turn_error(error, private);
        if stop {
            policy.require_restart(
                generation,
                detail["code"].as_str().expect("classified error"),
            );
        }
        Self {
            admission,
            rpc_code: error["code"].as_i64(),
            detail,
            stop,
        }
    }
    pub fn error(&self) -> io::Error {
        let kind = match self.admission {
            Admission::Busy => io::ErrorKind::WouldBlock,
            _ => io::ErrorKind::Other,
        };
        let message = self.detail["message"]
            .as_str()
            .unwrap_or("DeepSeek ACP turn failed");
        let diagnostic = match self.rpc_code {
            Some(code) => format!("ACP session/prompt failed (code {code}): {message}"),
            None => message.to_owned(),
        };
        io::Error::new(kind, diagnostic)
    }
}

pub(super) fn timeout_detail() -> Value {
    json!({"code":"timeout","message":TIMEOUT})
}

/// A response to a prompt still awaiting admission. Once activity has
/// acknowledged a prompt, no later response can undo that receipt.
pub(super) fn pending_rejection(
    response: &Value,
    failure: Option<&Failure>,
    cancelling: bool,
    timeout: bool,
) -> Option<io::Error> {
    if let Some(failure) = failure {
        if failure.admission == Admission::Accepted {
            return None;
        }
        if failure.stop {
            return Some(failure.error());
        }
    }
    if timeout {
        return Some(io::Error::new(io::ErrorKind::TimedOut, TIMEOUT));
    }
    let reported = response
        .pointer("/result/stopReason")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if cancelling || matches!(reported.as_str(), "cancelled" | "canceled" | "interrupted") {
        return Some(io::Error::new(
            io::ErrorKind::Interrupted,
            "ACP pending input was cancelled",
        ));
    }
    if let Some(failure) = failure {
        return Some(failure.error());
    }
    if matches!(reported.as_str(), "" | "unknown_execution") {
        return Some(io::Error::other("ACP input was not confirmed"));
    }
    None
}

pub(super) fn idle_text(update: &Value) -> Option<(&str, &str)> {
    if update["sessionUpdate"] != "agent_message_chunk" || update["content"]["type"] != "text" {
        return None;
    }
    Some((
        update["messageId"]
            .as_str()
            .filter(|id| !id.trim().is_empty())?,
        update["content"]["text"]
            .as_str()
            .filter(|text| !text.is_empty())?,
    ))
}

pub(super) fn progress(update: &Value) -> bool {
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk" | "agent_thought_chunk") => update["content"]["text"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        Some("tool_call" | "tool_call_update") => {
            update["toolCallId"].as_str().is_some_and(|s| !s.is_empty())
        }
        Some("plan") => update["entries"].is_array(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pinned_harness_supplies_admission_evidence_in_the_error_prefix() {
        let examples = [
            (
                -32603,
                "Internal error: turn failed: Server busy; already processing",
                Admission::Accepted,
            ),
            (
                -32603,
                "Internal error: prompt was not queued: busy",
                Admission::Unknown,
            ),
            (
                -32602,
                "Invalid params: a prompt is already in flight for this session",
                Admission::Busy,
            ),
            (
                -32603,
                "Invalid params: a prompt is already in flight for this session",
                Admission::Unknown,
            ),
            (
                -32602,
                "Internal error: turn failed: busy",
                Admission::Unknown,
            ),
            (
                -32603,
                "custom: Internal error: turn failed: busy",
                Admission::Unknown,
            ),
        ];
        for (code, message, expect) in examples {
            let error = json!({"code":code,"message":message});
            assert_eq!(classify(&error, true), expect);
            assert_eq!(classify(&error, false), Admission::Unknown);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn silence_is_measured_from_the_last_progress_and_cancellation_has_a_separate_limit() {
        assert!(!progress(&json!({"sessionUpdate":"usage_update"})));
        assert!(!progress(
            &json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":""}})
        ));
        assert!(progress(
            &json!({"sessionUpdate":"tool_call_update","toolCallId":"a"})
        ));
        assert!(progress(
            &json!({"sessionUpdate":"agent_thought_chunk","content":{"text":"working"}})
        ));
        let mut timer = Silence::default();
        timer.progress(Instant::now());
        tokio::time::advance(Duration::from_secs(330)).await;
        let renewed = Instant::now();
        timer.progress(renewed);
        timer.wait().await;
        assert_eq!(renewed.elapsed(), Duration::from_secs(3600));
        let when = Instant::now();
        timer.cancel(when);
        tokio::time::advance(Duration::from_secs(1)).await;
        timer.progress(Instant::now());
        timer.wait().await;
        assert_eq!(when.elapsed(), Duration::from_secs(2));
    }
}

#[cfg(all(test, unix))]
mod wire_tests {
    use super::*;
    use crate::ops::codex_voice_analyst::{AcpClient, process};
    use std::sync::Arc;
    use tokio::time::timeout;

    async fn run(body: &str, cancel: bool) -> io::Result<String> {
        let temp = tempfile::tempdir()?;
        let home =
            cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("fixture home");
        let script = format!(
            r#"read -r new
printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"sessionId":"ds"}}}}'
read -r prompt
{body}
cat >/dev/null"#
        );
        let (owner, stdin, stdout) = process::spawn_piped_quiet(
            &["sh".into(), "-c".into(), script],
            temp.path(),
            &Default::default(),
        )?;
        let policy = Policy {
            home,
            group_id: "group".into(),
            actor_id: "ds".into(),
            created_at: "created".into(),
            pinned: true,
        };
        let client = Arc::new(AcpClient::deepseek(
            stdin,
            stdout,
            "generation".to_string(),
            policy,
            vec![],
        )?);
        let mut events = client.subscribe();
        let limit = Duration::from_secs(5);
        client.request("session/new", json!({}), limit).await?;
        let worker = Arc::clone(&client);
        let prompt = tokio::spawn(async move {
            worker
                .start_prompt("ds", "actor-delivery:one", "first")
                .await
        });
        let first = timeout(limit, events.recv())
            .await
            .expect("prompt write timeout")
            .expect("pending input event");
        assert_eq!(first.message["method"], "cccc/pendingInput");
        assert!(first.message["params"]["turnId"].is_string());
        if cancel {
            assert!(!prompt.is_finished());
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(3601)).await;
            tokio::time::resume();
        }
        let result = timeout(limit, prompt)
            .await
            .expect("prompt response timeout")
            .expect("prompt task");
        let next = timeout(limit, events.recv())
            .await
            .expect("pending transition timeout")
            .expect("pending transition event")
            .message;
        if result.is_ok() {
            assert_eq!(next["method"], "turn/started");
            assert_eq!(
                next["params"]["turn"]["id"],
                first.message["params"]["turnId"]
            );
            let end = timeout(limit, async {
                loop {
                    let msg = events.recv().await.expect("turn event").message;
                    if msg["method"] == "turn/completed" {
                        break msg;
                    }
                }
            })
            .await
            .expect("completion timeout");
            assert_eq!(end["params"]["turn"]["status"], "failed");
        } else {
            assert_eq!(next["method"], "cccc/pendingInput");
            assert!(next["params"]["turnId"].is_null());
            assert!(events.is_empty());
        }
        client.close().await;
        owner.stop()?;
        result
    }

    #[tokio::test]
    async fn an_admitted_turn_failure_is_not_a_temporary_busy_rejection() {
        let request = r#"printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"Internal error: turn failed: Server busy"}}'"#;
        assert!(run(request, false).await.is_ok());
        let request = r#"printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":"Invalid params: a prompt is already in flight for this session"}}'"#;
        assert_eq!(
            run(request, false)
                .await
                .expect_err("explicit busy rejection")
                .kind(),
            io::ErrorKind::WouldBlock
        );
        let request = r#"printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"Internal error: prompt was not queued: busy"}}'"#;
        assert_eq!(
            run(request, false)
                .await
                .expect_err("ambiguous prompt rejection")
                .kind(),
            io::ErrorKind::Other
        );
    }

    #[tokio::test]
    async fn late_permission_during_timeout_cannot_confirm_a_pending_prompt() {
        let request = r#"read -r cancel
case "$cancel" in *session/cancel*) ;; *) exit 7;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":"late","method":"session/request_permission","params":{"sessionId":"ds","options":[{"kind":"allow_once","optionId":"allow"}]}}'
read -r reply
case "$reply" in *cancelled*) ;; *) exit 8;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"cancelled"}}'"#;
        assert_eq!(
            run(request, true)
                .await
                .expect_err("silence timeout")
                .kind(),
            io::ErrorKind::TimedOut
        );
    }
}
