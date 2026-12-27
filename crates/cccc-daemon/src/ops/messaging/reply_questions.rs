//! The send side of structured questions to the user. The question becomes
//! the stored structure and generates the message text; the caller's text is
//! kept as its context.

use cccc_contracts::Event;
use cccc_contracts::reply_question::{FieldError, Question};
use cccc_core::{HomeLayout, ledger, user_requests, voice_notifications};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, store};

pub(super) fn reject_question(args: &Map<String, Value>, path: &str) -> Result<(), OpError> {
    if args.get("question").is_some_and(|value| !value.is_null()) {
        return Err(OpError::new(
            "invalid_question",
            format!(
                "{path} cannot carry a question; send a new request_reply message to user instead"
            ),
        ));
    }
    Ok(())
}

/// Paths that do not write structured questions or answers reject those fields.
pub(crate) fn reject_fields(args: &Map<String, Value>, path: &str) -> Result<(), OpError> {
    reject_question(args, path)?;
    if args.get("answer").is_some_and(|value| !value.is_null()) {
        return Err(OpError::new(
            "invalid_args",
            "use reply_request_answer or an authenticated unattended Chet reply to answer",
        ));
    }
    Ok(())
}

/// Replace a `question` argument with the stored question and its generated
/// text. Run before any check that requires message text.
pub(super) fn prepare(data: &mut Map<String, Value>) -> Result<bool, OpError> {
    let Some(input) = data.remove("question").filter(|value| !value.is_null()) else {
        return Ok(false);
    };
    let context = match data.get("text") {
        None | Some(Value::Null) => "",
        Some(Value::String(text)) => text.as_str(),
        Some(_) => return Err(OpError::new("invalid_args", "text must be a string")),
    };
    let question = Question::from_request(&input, context).map_err(invalid)?;
    data.insert("text".into(), json!(question.text()));
    data.insert(
        "question".into(),
        serde_json::to_value(&question).map_err(OpError::invalid)?,
    );
    // `replay` looks the key up as it is stored, so both use the trimmed value.
    match data.get("client_id") {
        None => {}
        Some(Value::Null) => {
            data.remove("client_id");
        }
        Some(Value::String(key)) if !key.trim().is_empty() => {
            let key = key.trim().to_owned();
            data.insert("client_id".into(), json!(key));
        }
        Some(_) => {
            return Err(OpError::new(
                "invalid_args",
                "client_id must be a non-empty string",
            ));
        }
    }
    Ok(true)
}

/// What a stored message records about its sender's current state rather
/// than about the request; a retry after the sender's title changed is still
/// the same request.
const SENDER_SNAPSHOT: [&str; 4] = [
    "sender_title",
    "sender_runtime",
    "sender_avatar_path",
    "sender_avatar_badge",
];

/// A question is created once per client_id: a retry of the same normalized
/// request returns the first one, anything else under that client_id
/// conflicts, and a lookup that cannot complete refuses the send rather than
/// create a second.
pub(super) fn replay(
    home: &HomeLayout,
    group_id: &str,
    by: &str,
    data: &Map<String, Value>,
    from_files: bool,
) -> Result<Option<Event>, OpError> {
    let Some(client_id) = data.get("client_id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let unavailable = |error: std::io::Error| {
        OpError::new(
            "idempotency_unavailable",
            format!("cannot check client_id: {error}"),
        )
    };
    // The lookup skips damaged records, and one could be the first send.
    user_requests::summary(home, group_id).map_err(unavailable)?;
    let path = store(home)?.ledger_path(group_id).map_err(OpError::io)?;
    match ledger::find_idempotent(&path, "chat.message", by, client_id).map_err(unavailable)? {
        None => Ok(None),
        Some(existing) if same_request(&existing.data, data, from_files) => Ok(Some(existing)),
        Some(_) => Err(OpError::new(
            "idempotency_conflict",
            "client_id was already used for a different message",
        )),
    }
}

fn same_request(stored: &Map<String, Value>, data: &Map<String, Value>, from_files: bool) -> bool {
    let request = |data: &Map<String, Value>| {
        data.iter()
            .filter(|(key, _)| {
                !SENDER_SNAPSHOT.contains(&key.as_str())
                    && key.as_str() != voice_notifications::ORIGIN_ARG
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Map<_, _>>()
    };
    let mut expected = request(data);
    if from_files {
        // send_files retries keep the first upload, even after source deletion.
        // A question without files must never count as an accepted upload.
        let Some(Value::Array(files)) = stored.get("attachments") else {
            return false;
        };
        if files.is_empty() {
            return false;
        }
        expected.insert("attachments".into(), Value::Array(files.clone()));
    }
    request(stored) == expected
}

pub(super) fn require_local_member(
    group: &cccc_core::GroupDoc,
    by: &str,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let local = cccc_core::actors::find(group, by).is_some_and(|actor| {
        !cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    });
    if !local
        || !data
            .get("to")
            .and_then(Value::as_array)
            .is_some_and(|to| to.iter().all(Value::is_string))
    {
        return Err(invalid_audience());
    }
    Ok(())
}

/// After recipient normalization: a question asks the user alone and waits
/// for an answer, and is one the user's open requests would list.
pub(super) fn require_user_request(by: &str, data: &Map<String, Value>) -> Result<(), OpError> {
    let requested = data.get("message_mode").and_then(Value::as_str) == Some("request_reply");
    let user_only = data
        .get("to")
        .and_then(Value::as_array)
        .is_some_and(|to| to.len() == 1 && matches!(to[0].as_str(), Some("user" | "@user")));
    if requested && user_only && user_requests::addresses_user(by, data) {
        return Ok(());
    }
    Err(invalid_audience())
}

fn invalid_audience() -> OpError {
    OpError::new(
        "invalid_question",
        "A question must go to the user alone from another sender in this Group. Set to=[\"user\"] and use mode=\"request_reply\" in MCP or message_mode=\"request_reply\" in daemon IPC.",
    )
}

pub(crate) fn invalid(error: FieldError) -> OpError {
    let mut result = OpError::new("invalid_question", error.to_string());
    result.details.insert("field".into(), json!(error.field));
    if let Some(limit) = error.limit {
        result.details.insert("limit".into(), json!(limit));
    }
    if let Some(actual) = error.actual {
        result.details.insert("actual".into(), json!(actual));
    }
    result
}
