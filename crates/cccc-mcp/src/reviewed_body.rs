use cccc_client::DaemonClient;
use cccc_contracts::message_args::{self, MessageWrite};
use cccc_core::HomeLayout;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::ToolCallError;

pub(crate) async fn prepare(
    home: &HomeLayout,
    client: &DaemonClient,
    arguments: &mut Map<String, Value>,
) -> Result<(), ToolCallError> {
    let source = arguments
        .remove("reviewed_body")
        .ok_or("invalid_args: reviewed_body is required")?;
    if arguments.keys().any(|key| {
        !matches!(
            key.as_str(),
            "group_id"
                | "actor_id"
                | "by"
                | "to"
                | "mode"
                | "insight"
                | "idempotency_key"
                | "_cccc_web_binding"
                | "_cccc_native_binding"
        )
    }) || arguments.get("mode").and_then(Value::as_str) != Some("send")
        || !addresses_only_user(arguments.get("to"))
    {
        return Err("invalid_args: reviewed_body takes the place of text on a new local Send to user in this Group. Use to=user and mode=send; only insight and idempotency_key may accompany it, so send a question as a separate message.".into());
    }
    if arguments
        .get("by")
        .and_then(Value::as_str)
        .is_none_or(|by| by != by.trim() || matches!(by, "" | "user" | "system"))
    {
        return Err("invalid_args: reviewed_body requires a local Group member".into());
    }
    if let Some(key) = arguments.get_mut("idempotency_key") {
        let value = key
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("invalid_args: idempotency_key must be a non-empty string")?;
        *key = Value::String(value.to_owned());
    }
    let fields = source
        .as_object()
        .filter(|fields| fields.len() == 2)
        .ok_or("invalid_args: reviewed_body requires path and sha256")?;
    let path = fields
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .ok_or("invalid_args: reviewed_body.path must be a non-empty path")?;
    let expected = fields
        .get("sha256")
        .and_then(Value::as_str)
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("invalid_args: reviewed_body.sha256 must contain 64 hexadecimal digits")?;

    let mut read = Map::new();
    for key in [
        "group_id",
        "by",
        "_cccc_web_binding",
        "_cccc_native_binding",
    ] {
        if let Some(value) = arguments.get(key) {
            read.insert(key.into(), value.clone());
        }
    }
    read.insert("path".into(), Value::String(path.into()));
    let result = crate::local_tools::call(home, client, "cccc_file", read).await?;
    let content = &result["structuredContent"];
    let text = content["content"]
        .as_str()
        .filter(|text| content["truncated"] == false && !text.trim().is_empty())
        .ok_or("invalid_args: reviewed_body requires a complete non-empty UTF-8 text file")?;
    if !format!("{:x}", Sha256::digest(text.as_bytes())).eq_ignore_ascii_case(expected) {
        return Err("reviewed_body_mismatch: The file differs from the reviewed SHA256. Open the approved file or get approval for the revised text.".into());
    }

    arguments.insert("text".into(), Value::String(text.to_owned()));
    Ok(())
}

/// Inspect the actual Send result before the MCP port projects out the body.
pub(crate) fn verify_receipt(
    arguments: &Map<String, Value>,
    result: &Map<String, Value>,
) -> Result<(), ToolCallError> {
    let event = result.get("event").unwrap_or(&Value::Null);
    let event_id = event["id"].as_str().filter(|id| !id.is_empty());
    let data = event["data"].as_object();
    if event_id.is_some()
        && event["kind"] == "chat.message"
        && event["group_id"].as_str()
            == arguments
                .get("group_id")
                .and_then(Value::as_str)
                .map(str::trim)
        && event["by"].as_str() == arguments.get("by").and_then(Value::as_str)
        && data.is_some_and(|data| same_send_shape(arguments, data))
    {
        return Ok(());
    }

    let details = event_id
        .map(|id| Map::from_iter([("event_id".into(), Value::String(id.into()))]))
        .unwrap_or_default();
    if result.get("duplicate").and_then(Value::as_bool) == Some(true) {
        Err(ToolCallError::new(
            "idempotency_conflict",
            "This key already belongs to a different message.",
            details,
        ))
    } else {
        Err(ToolCallError::new(
            "reviewed_body_unconfirmed",
            "The Send receipt did not confirm the reviewed message. Check the recorded event before retrying.",
            details,
        ))
    }
}

/// Whether the recorded message is the Send this request makes, also when a key
/// replays an earlier event. Every field a caller can set on a Send must be one
/// this request sets, with the value the daemon stores for it, except the
/// optional insight: a replay keeps the first event's, as only the body is
/// reviewed. Fields the daemon adds itself are not compared. `refs` must be
/// exactly what the daemon derives from this text, since a reviewed Send
/// supplies none.
fn same_send_shape(arguments: &Map<String, Value>, data: &Map<String, Value>) -> bool {
    let derived_refs = arguments
        .get("text")
        .and_then(Value::as_str)
        .and_then(cccc_core::install_command::derived_ref)
        .map(|item| Value::Array(vec![item]));
    data.get("text").is_some()
        && data.get("message_mode").is_some()
        && data.get("to").is_some()
        && (derived_refs.is_none() || data.contains_key("refs"))
        && data.iter().all(|(key, value)| {
            // Connect records of another operation, refused as before.
            if matches!(key.as_str(), "dst_instance_id" | "connect_message") {
                return false;
            }
            if !message_args::unknown(MessageWrite::Send, [key]).is_empty() {
                return true; // Added by the daemon, never by a caller.
            }
            match key.as_str() {
                "text" => Some(value) == arguments.get("text"),
                "message_mode" => value.as_str() == Some("send"),
                "to" => addresses_only_user(Some(value)),
                "format" => value.as_str() == Some("plain"),
                "insight" => true,
                "client_id" => arguments
                    .get("idempotency_key")
                    .is_none_or(|key| key == value),
                "actor_id" => arguments.get("actor_id").is_none_or(|actor| actor == value),
                "refs" => match &derived_refs {
                    Some(expected) => value == expected,
                    None => value.as_array().is_some_and(Vec::is_empty),
                },
                _ => false,
            }
        })
}

fn addresses_only_user(to: Option<&Value>) -> bool {
    let recipient = match to {
        Some(Value::String(recipient)) => Some(recipient.as_str()),
        Some(Value::Array(recipients)) if recipients.len() == 1 => recipients[0].as_str(),
        _ => None,
    };
    matches!(recipient.map(str::trim), Some("user" | "@user"))
}
