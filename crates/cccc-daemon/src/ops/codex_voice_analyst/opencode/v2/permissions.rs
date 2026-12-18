use super::{Inner, SessionPurpose, Value, json};
use crate::ops::runtime_session::valid_opencode_session_id;
use reqwest::Method;
use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(super) fn enabled(auto: bool, purpose: SessionPurpose) -> bool {
    auto && matches!(
        purpose,
        SessionPurpose::Actor | SessionPurpose::VoiceAnalyst
    )
}

// The event feed includes independent chats opened in the same TUI. Only
// follow parent links attested by this server, never a path or a title.
async fn belongs_to_owner(inner: &Inner, session: &str) -> io::Result<bool> {
    let mut current = session.to_owned();
    let mut seen = Vec::new();
    while current != inner.session_id {
        if seen.len() >= 8 || seen.contains(&current) {
            return Ok(false);
        }
        let response = inner
            .json(Method::GET, &format!("/api/session/{current}"), None)
            .await?;
        let info = &response["data"];
        if info["id"] != current {
            return Ok(false);
        }
        let Some(parent) = info["parentID"]
            .as_str()
            .filter(|id| valid_opencode_session_id(id))
        else {
            return Ok(false);
        };
        seen.push(current);
        current = parent.to_owned();
    }
    Ok(true)
}

pub(super) async fn reply(inner: &Inner, data: &Value) {
    let Some(session) = data["sessionID"]
        .as_str()
        .filter(|id| valid_opencode_session_id(id))
    else {
        return;
    };
    let Some(id) = data["id"].as_str().filter(|id| {
        id.starts_with("per_")
            && (5..=128).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }) else {
        return;
    };
    // Use one deadline for the full chain. A manual reply may have won the
    // race. Never retry a decision or tear down a healthy session on a miss.
    let decision = async {
        if belongs_to_owner(inner, session).await? && inner.running.load(Ordering::Acquire) {
            inner
                .json(
                    Method::POST,
                    &format!("/api/session/{session}/permission/{id}/reply"),
                    Some(&json!({"decision":"once"})),
                )
                .await?;
        }
        Ok::<_, io::Error>(())
    };
    if !matches!(
        tokio::time::timeout(Duration::from_secs(3), decision).await,
        Ok(Ok(()))
    ) {
        tracing::warn!("OpenCode permission reply could not be confirmed");
    }
}
