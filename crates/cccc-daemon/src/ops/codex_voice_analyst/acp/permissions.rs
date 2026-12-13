use super::{PermissionPolicy, events::ActiveTurn};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;

#[derive(Clone)]
pub(super) struct PendingRequest {
    pub(super) turn_id: String,
    pub(super) message: Value,
}

pub(super) type Permissions = BTreeMap<String, PendingRequest>;

pub(super) fn pending_request(message: Value, turn_id: &str) -> (String, PendingRequest) {
    // Provider RPC ids may repeat. The caller must identify this exact
    // interaction, while the original id stays private for the wire response.
    let token = format!("{turn_id}:{}", uuid::Uuid::new_v4().simple());
    (
        token,
        PendingRequest {
            turn_id: turn_id.into(),
            message,
        },
    )
}

fn redact_details(value: &mut Value, private: &[String]) {
    match value {
        Value::String(text) => *text = super::diagnostic::redact(text, private),
        Value::Array(items) => items.iter_mut().for_each(|v| redact_details(v, private)),
        Value::Object(fields) => fields.values_mut().for_each(|v| redact_details(v, private)),
        _ => {}
    }
}

impl PendingRequest {
    // A boolean cannot distinguish several answers or different ways to decline
    // a plan. Both the display and the reply use the same immutable option order.
    fn choices(&self) -> Option<Vec<(&str, &str)>> {
        let options = self.message["params"]["options"].as_array()?;
        let repeated = ["allow_once", "reject_once"].iter().any(|kind| {
            options
                .iter()
                .filter(|o| o["kind"] == *kind)
                .nth(1)
                .is_some()
        });
        repeated.then(|| {
            options
                .iter()
                .filter_map(|option| {
                    if !matches!(option["kind"].as_str(), Some("allow_once" | "reject_once")) {
                        return None;
                    }
                    let id = option["optionId"].as_str()?;
                    let name = option["name"].as_str()?;
                    (!id.trim().is_empty() && !name.trim().is_empty()).then_some((id, name))
                })
                .collect()
        })
    }

    pub(super) fn card(&self, token: &str, private: &[String]) -> Value {
        let call = &self.message["params"]["toolCall"];
        let title = call["title"].as_str().unwrap_or("Permission requested");
        let mut card = json!({"request_id": token, "kind": "permission",
            "title": title, "details": call["rawInput"]});
        if let Some(choices) = self.choices() {
            let question = call["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "content" && part["content"]["type"] == "text")
                .filter_map(|part| part["content"]["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if !question.trim().is_empty() {
                card["title"] = Value::String(question);
            }
            card["choices"] = json!(choices.iter().map(|(_, name)| name).collect::<Vec<_>>());
            redact_details(&mut card["choices"], private);
        }
        redact_details(&mut card["title"], private);
        redact_details(&mut card["details"], private);
        card
    }

    fn unique_id(&self, id: &str) -> bool {
        // A reused ID could also identify a persistent permission.
        self.message["params"]["options"]
            .as_array()
            .is_some_and(|options| options.iter().filter(|o| o["optionId"] == id).count() == 1)
    }

    pub(super) fn answer(&self, reply: &Value) -> io::Result<Value> {
        if let Some(choices) = self.choices() {
            const INVALID_CHOICE: &str = "Choose an option from the current request. Reopen the controls if the options are missing.";
            let (id, _) = reply["choice_index"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|n| choices.get(n))
                .filter(|(id, _)| {
                    reply.as_object().is_some_and(|fields| fields.len() == 1) && self.unique_id(id)
                })
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, INVALID_CHOICE))?;
            return Ok(json!({"outcome":{"outcome":"selected","optionId":id}}));
        }
        let allow = reply["allow"].as_bool().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Tool permission requires boolean allow",
            )
        })?;
        let policy = if allow {
            PermissionPolicy::AllowOnce
        } else {
            PermissionPolicy::Reject
        };
        Ok(permission_response(&self.message, policy).0)
    }
}

/// An ACP client can settle a permission elsewhere. Match its call ID,
/// never the displayed title or the provider's reusable JSON-RPC ID.
pub(super) fn take_finished_request(
    items: &mut Permissions,
    turn: &ActiveTurn,
    call_id: &str,
) -> Option<PendingRequest> {
    let mut matching = items.iter().filter(|(_, request)| {
        request.turn_id == turn.turn_id
            && request.message["params"]["toolCall"]["toolCallId"] == call_id
    });
    let (key, request) = matching.next()?;
    if matching.next().is_some()
        || request
            .message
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
            pending_request(request.clone(), "current"),
            pending_request(request.clone(), "current"),
            pending_request(request, "older"),
        ]);
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        assert_eq!(pending.len(), 3);
        pending.retain(|_, r| r.turn_id != "current");
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        turn.turn_id = "older".into();
        turn.provider_prompt_id = Some("other".into());
        assert!(take_finished_request(&mut pending, &turn, "id").is_none());
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn plan_options_keep_both_ways_to_decline_and_never_offer_standing_permissions() {
        let message = json!({"params":{
            "toolCall":{"title":"Review plan"},
            "options":[
                {"optionId":"accept","kind":"allow_once","name":"Accept"},
                {"optionId":"always","kind":"allow_always","name":"Always"},
                {"optionId":"revise","kind":"reject_once","name":"Revise"},
                {"optionId":"never","kind":"reject_always","name":"Never"},
                {"optionId":"exit","kind":"reject_once","name":"Reject and exit"}
            ]
        }});
        let (token, request) = pending_request(message, "turn");
        let card = request.card(&token, &[]);
        assert_eq!(card["title"], "Review plan");
        assert_eq!(
            card["choices"],
            json!(["Accept", "Revise", "Reject and exit"])
        );
        for (index, id) in ["accept", "revise", "exit"].iter().enumerate() {
            assert_eq!(
                request
                    .answer(&json!({"choice_index":index}))
                    .expect("one-time plan choice"),
                json!({"outcome":{"outcome":"selected","optionId":id}})
            );
        }
        for invalid in [
            json!({"allow":false}),
            json!({"choice_index":1,"allow":false}),
            json!({"choice_index":-1}),
            json!({"choice_index":"1"}),
            json!({"optionId":"always"}),
        ] {
            assert_eq!(
                request.answer(&invalid).expect_err("invalid choice").kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn choice_labels_are_redacted_and_ambiguous_ids_are_not_sent() {
        let message = json!({"params":{
            "toolCall":{"content":[{"type":"content","content":{"type":"text","text":"Use private-value?"}}], "rawInput":{"summary":["Use private-value?",2]}},
            "options":[
                {"optionId":"duplicate","kind":"allow_once","name":"Use private-value"},
                {"optionId":"duplicate","kind":"allow_always","name":"Always"},
                {"optionId":"other","kind":"allow_once","name":"Other"}
            ]
        }});
        let (token, request) = pending_request(message, "turn");
        let card = request.card(&token, &["private-value".to_owned()]);
        assert_eq!(card["title"], "Use [redacted]?");
        assert_eq!(card["details"], json!({"summary":["Use [redacted]?",2]}));
        assert!(!card.to_string().contains("private-value"));
        assert_eq!(card["choices"], json!(["Use [redacted]", "Other"]));
        assert!(!card.to_string().contains("duplicate"));
        assert!(request.answer(&json!({"choice_index":0})).is_err());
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
