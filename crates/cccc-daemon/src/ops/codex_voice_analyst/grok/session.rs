use super::super::launch::ANALYST_INSTRUCTIONS;
use super::{AcpClient, SessionPurpose};
use serde_json::{Value, json};
use std::io;
use std::path::Path;
use std::time::Duration;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// Grok ACP does not apply CLI model defaults to every new session, and load
/// restores the saved effort. Apply explicit launch choices before any prompt.
/// Unspecified choices remain owned by the runtime/session.
pub(super) async fn apply_preferences(
    protocol: &AcpClient,
    session_id: &str,
    model: Option<&str>,
    reasoning_effort: Option<&str>,
    verify_model: bool,
) -> io::Result<()> {
    for (config_id, value) in [("model", model), ("reasoning_effort", reasoning_effort)] {
        if let Some(value) = value {
            let reply = protocol
                .request(
                    "session/set_config_option",
                    json!({"sessionId":session_id,"configId":config_id,"value":value}),
                    HANDSHAKE_TIMEOUT,
                )
                .await?;
            if verify_model && config_id == "model" {
                super::super::native_acp::confirm_acp_model(&reply, value)?;
            }
        }
    }
    Ok(())
}

pub(super) async fn initialize(
    protocol: &AcpClient,
    cwd: &Path,
    purpose: SessionPurpose,
    configured_rules: &str,
    resume_session_id: Option<&str>,
) -> io::Result<(String, bool)> {
    let rules = match purpose {
        SessionPurpose::VoiceAnalyst if configured_rules.trim().is_empty() => {
            ANALYST_INSTRUCTIONS.to_owned()
        }
        SessionPurpose::VoiceAnalyst => {
            format!("{ANALYST_INSTRUCTIONS}\n\n{configured_rules}")
        }
        SessionPurpose::Actor => configured_rules.to_owned(),
        SessionPurpose::VoiceSecretary => super::super::launch_secretary::INSTRUCTIONS.to_owned(),
    };
    let cwd = cwd.to_string_lossy().into_owned();
    let session_params = |method: &str, session_id: Option<&str>| {
        let mut params = json!({
            "cwd":cwd,
            // The verified native Grok registry supplies CCCC's MCP server.
            "mcpServers":[],
            // Grok's leader multiplexes clients behind a shared initialize.
            // Bind the same live-echo capability to both new and loaded sessions.
            "_meta":{"yoloMode":true,"clientUserMessageEcho":true},
        });
        if !rules.trim().is_empty() {
            params["_meta"]["rules"] = json!(rules);
        }
        if method == "session/load"
            && let Some(session_id) = session_id
        {
            params["sessionId"] = json!(session_id);
        }
        params
    };
    if let Some(session_id) = resume_session_id.map(str::trim).filter(|id| !id.is_empty()) {
        match protocol
            .request(
                "session/load",
                session_params("session/load", Some(session_id)),
                HANDSHAKE_TIMEOUT,
            )
            .await
        {
            Ok(result) if result.get("sessionId").is_some_and(|id| id != session_id) => {
                return Err(io::Error::other(
                    crate::ops::runtime_session::decision::UNCONFIRMED,
                ));
            }
            Ok(_) => return Ok((session_id.to_owned(), true)),
            Err(error) => return Err(error),
        }
    }
    let result = protocol
        .request(
            "session/new",
            session_params("session/new", None),
            HANDSHAKE_TIMEOUT,
        )
        .await?;
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io::Error::other("Grok ACP returned an empty session id"))?;
    Ok((session_id.to_owned(), false))
}
