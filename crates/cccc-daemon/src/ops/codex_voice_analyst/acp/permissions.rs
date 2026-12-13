use super::{PermissionPolicy, events::ActiveTurn};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn pending_request(message: &Value, turn_id: &str) -> (String, Value) {
    let mut request = message.clone();
    request["_cccc_turn_id"] = json!(turn_id);
    // Provider RPC ids may repeat. The caller must identify this exact
    // interaction, while the original id stays private for the wire response.
    let token = format!("{turn_id}:{}", uuid::Uuid::new_v4().simple());
    (token, request)
}

/// An ACP client can settle a permission elsewhere. Match its call ID,
/// never the displayed title or the provider's reusable JSON-RPC ID.
pub(super) fn take_finished_request(
    items: &mut BTreeMap<String, Value>,
    turn: &ActiveTurn,
    call_id: &str,
) -> Option<Value> {
    let mut matching = items.iter().filter(|(_, request)| {
        request["_cccc_turn_id"] == turn.turn_id
            && request["params"]["toolCall"]["toolCallId"] == call_id
    });
    let (key, request) = matching.next()?;
    if matching.next().is_some()
        || request
            .pointer("/params/_meta/promptId")
            .and_then(Value::as_str)
            .zip(turn.provider_prompt_id.as_deref())
            .is_some_and(|(asked, active)| asked != active)
    {
        return None;
    }
    let key = key.clone();
    items.remove(&key)
}

pub(super) fn permission_response(message: &Value, policy: PermissionPolicy) -> (Value, bool) {
    if policy == PermissionPolicy::AllowOnce
        && let Some(option_id) = permission_option(
            message,
            &[
                "once",
                "allow-once",
                "allow_once",
                "approve-once",
                "approve_once",
            ],
        )
    {
        return (
            json!({"outcome":{"outcome":"selected","optionId":option_id}}),
            true,
        );
    }
    let option = permission_option(
        message,
        &["reject-once", "reject_once", "deny-once", "deny_once"],
    );
    (
        option.map_or_else(
            || json!({"outcome":{"outcome":"cancelled"}}),
            |option_id| json!({"outcome":{"outcome":"selected","optionId":option_id}}),
        ),
        false,
    )
}

fn permission_option(message: &Value, accepted: &[&str]) -> Option<String> {
    message
        .pointer("/params/options")
        .and_then(Value::as_array)
        .and_then(|options| {
            options.iter().find_map(|option| {
                let id = option.get("optionId").and_then(Value::as_str)?;
                if let Some(kind) = option.get("kind").and_then(Value::as_str) {
                    let expected = if accepted.contains(&"allow_once") {
                        "allow_once"
                    } else {
                        "reject_once"
                    };
                    return (kind == expected).then(|| id.to_owned());
                }
                accepted
                    .contains(&id.to_ascii_lowercase().as_str())
                    .then(|| id.to_owned())
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permission_request() -> Value {
        json!({
            "params": {
                "options": [
                    {"optionId":"reject_once"},
                    {"optionId":"once"},
                    {"optionId":"always"}
                ]
            }
        })
    }

    #[test]
    fn a_finished_call_needs_one_matching_request_in_the_current_turn() {
        let mut turn = ActiveTurn {
            turn_id: "current".into(),
            external: false,
            admitted: true,
            provider_prompt_id: Some("prompt".into()),
            provider_start_sequence: None,
        };
        let mut request = permission_request();
        request["params"]["toolCall"] = json!({"toolCallId":"id"});
        request["params"]["_meta"] = json!({"promptId":"prompt"});
        let mut pending = BTreeMap::from([
            pending_request(&request, "current"),
            pending_request(&request, "current"),
            pending_request(&request, "older"),
        ]);
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        assert_eq!(pending.len(), 3);
        pending.retain(|_, r| r["_cccc_turn_id"] != "current");
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        turn.turn_id = "older".into();
        turn.provider_prompt_id = Some("other".into());
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn allow_once_selects_only_the_narrow_one_time_option() {
        let (response, allowed) =
            permission_response(&permission_request(), PermissionPolicy::AllowOnce);
        assert!(allowed);
        assert_eq!(response["outcome"]["outcome"], "selected");
        assert_eq!(response["outcome"]["optionId"], "once");
    }

    #[test]
    fn reject_policy_prefers_a_one_time_rejection() {
        let (response, allowed) =
            permission_response(&permission_request(), PermissionPolicy::Reject);
        assert!(!allowed);
        assert_eq!(response["outcome"]["outcome"], "selected");
        assert_eq!(response["outcome"]["optionId"], "reject_once");
    }
}
