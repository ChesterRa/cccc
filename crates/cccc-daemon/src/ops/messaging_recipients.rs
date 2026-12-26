use cccc_contracts::Event;
use cccc_core::{GroupDoc, actors, inbox};
use serde_json::{Map, Value, json};

use crate::dispatch::OpError;

mod request_reply;

pub(super) fn normalize_chat_data(
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
    allow_sender_only_audience: bool,
) -> Result<(), OpError> {
    normalize_chat_data_for_service_reply(group, by, data, allow_sender_only_audience, false)
}

pub(super) fn normalize_chat_data_for_service_reply(
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
    allow_sender_only_audience: bool,
    service_reply: bool,
) -> Result<(), OpError> {
    let text = data
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let has_files = data
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|files| !files.is_empty());
    if text.is_empty() && !has_files {
        return Err(OpError::new(
            "invalid_args",
            "text or attachments is required",
        ));
    }

    normalize_chat_preflight_for_service_reply(
        group,
        by,
        data,
        allow_sender_only_audience,
        service_reply,
    )
}

pub(super) fn normalize_chat_preflight(
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
    allow_sender_only_audience: bool,
) -> Result<(), OpError> {
    normalize_chat_preflight_for_service_reply(group, by, data, allow_sender_only_audience, false)
}

pub(super) fn normalize_chat_preflight_for_service_reply(
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
    allow_sender_only_audience: bool,
    service_reply: bool,
) -> Result<(), OpError> {
    let web_admission = data.remove(actors::CHET_WEB_ADMISSION_ARG);
    let message_mode = normalize_chat_contract_fields(data)?;
    validate_destination_audience(data)?;
    let raw = data
        .get("to")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let raw = request_reply::normalize_targets(group, &message_mode, raw)?;
    if raw.iter().any(|token| {
        token
            .trim()
            .trim_start_matches('@')
            .eq_ignore_ascii_case(actors::CHET_SERVICE_PRINCIPAL)
    }) {
        return Err(OpError::new(
            "invalid_recipient",
            "Use @chet for Chet, or the member's ID if a title matches the service identity",
        ));
    }
    let mut service_selectors = 0;
    for token in &raw {
        if actors::is_chet_selector(group, token)
            .map_err(|error| OpError::new("invalid_recipient", error.to_string()))?
        {
            service_selectors += 1;
        }
    }
    let service_target = service_reply || service_selectors > 0;
    let mut recipients = if service_target {
        if web_admission.is_some_and(|value| value != Value::Bool(true)) {
            return Err(OpError::new(
                "permission_denied",
                "Only an administrator can address Chet from a Group",
            ));
        }
        if service_reply && !raw.is_empty() {
            return Err(OpError::new(
                "invalid_recipient",
                "service reply must use its default recipient",
            ));
        }
        if raw.iter().filter(|token| !token.trim().is_empty()).count() != service_selectors {
            return Err(OpError::new(
                "mixed_recipient_kinds",
                "Chet must be addressed separately from users and Group members",
            ));
        }
        if data.get("transport").and_then(Value::as_str) == Some("im") {
            return Err(OpError::new(
                "chet_im_unsupported",
                "Chet is not available through IM; use the Chet panel",
            ));
        }
        if by.contains("::") || by.starts_with("connect:") {
            return Err(OpError::new(
                "chet_cross_group_unsupported",
                "Address Chet from the current Group, not through a cross-group route",
            ));
        }
        vec![actors::CHET_SERVICE_PRINCIPAL.into()]
    } else {
        actors::resolve_recipients(group, &raw)
            .map_err(|error| OpError::new("invalid_recipient", error.to_string()))?
    };
    if recipients.is_empty() && raw.is_empty() {
        recipients.push(default_recipient(group).into());
    }
    if service_target {
        if message_mode == "mail" {
            return Err(OpError::new(
                "chet_mail_unsupported",
                "Chet does not support Mail; use Send",
            ));
        }
        if by == actors::CHET_SERVICE_PRINCIPAL {
            return Err(OpError::new(
                "invalid_recipient",
                "Chet cannot send to itself",
            ));
        }
    } else {
        validate_message_audience(&recipients, &message_mode)?;
        if !allow_sender_only_audience {
            reject_sender_only_audience(group, by, &recipients)?;
        }
    }
    data.insert("to".into(), json!(recipients));
    normalize_peer_insight(group, by, data)?;
    data.entry("format")
        .or_insert_with(|| Value::String("plain".into()));
    super::message_metadata::add_sender_snapshot(group, by, data);
    Ok(())
}

fn validate_destination_audience(data: &Map<String, Value>) -> Result<(), OpError> {
    let has_destination = data
        .get("dst_group_id")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty());
    if !has_destination {
        return Ok(());
    }
    let Some(message_mode) = data
        .get("dst_message_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    if !matches!(message_mode, "send" | "request_reply" | "mail") {
        return Err(OpError::new(
            "invalid_message_mode",
            "dst_message_mode must be send, request_reply, or mail",
        ));
    }
    let recipients = data
        .get("dst_to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    validate_message_audience(&recipients, message_mode)
}

pub(super) fn normalize_chat_contract_fields(
    data: &mut Map<String, Value>,
) -> Result<String, OpError> {
    if ["priority", "reply_required", "requires_ack"]
        .iter()
        .any(|key| data.contains_key(*key))
    {
        return Err(OpError::new(
            "unsupported_message_field",
            "chat messages use message_mode; priority, reply_required, and requires_ack are not supported",
        ));
    }
    let message_mode = data
        .get("message_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| matches!(*value, "send" | "request_reply" | "mail"))
        .ok_or_else(|| {
            OpError::new(
                "invalid_message_mode",
                "message_mode is required and must be send, request_reply, or mail",
            )
        })?
        .to_owned();
    data.insert("message_mode".into(), Value::String(message_mode.clone()));
    Ok(message_mode)
}

pub(super) fn apply_cross_group_recipient(
    group: &GroupDoc,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    if !data.contains_key("to") {
        data.insert(
            "to".into(),
            json!([cccc_core::actors::CROSS_GROUP_FOREMAN_RECIPIENT]),
        );
    }
    let Some(items) = data.get("to").and_then(Value::as_array) else {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group to must be a non-empty string array",
        ));
    };
    if items.is_empty()
        || items
            .iter()
            .any(|item| item.as_str().is_none_or(|value| value.trim().is_empty()))
    {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group to must be a non-empty string array",
        ));
    }
    let requested = items.len() == 1
        && items[0].as_str() == Some(cccc_core::actors::CROSS_GROUP_FOREMAN_RECIPIENT);
    if !requested {
        return Ok(());
    }
    let actor =
        cccc_core::actors::unique_available_foreman(group).map_err(|error| match error {
            cccc_core::actors::UniqueForemanError::NotFound => {
                OpError::new("foreman_not_found", "target group has no available foreman")
            }
            cccc_core::actors::UniqueForemanError::NotUnique => OpError::new(
                "foreman_not_unique",
                "target group has more than one available foreman",
            ),
        })?;
    data.insert("to".into(), json!([actor.id]));
    Ok(())
}

fn reject_sender_only_audience(
    group: &GroupDoc,
    by: &str,
    recipients: &[String],
) -> Result<(), OpError> {
    let local_sender = by == "user" || actors::visible(group).any(|actor| actor.id == by);
    if !local_sender {
        return Ok(());
    }
    if !recipients
        .iter()
        .any(|recipient| !matches!(recipient.as_str(), "user" | "@user"))
    {
        return Ok(());
    }

    let mut event = Event::new("chat.message", &group.group_id);
    event.data.insert("to".into(), json!(recipients));
    if actors::visible(group)
        .filter(|actor| actor.id != by)
        .any(|actor| inbox::is_for_actor(group, &event, &actor.id))
    {
        return Ok(());
    }

    Err(no_enabled_recipients(recipients))
}

fn no_enabled_recipients(recipients: &[String]) -> OpError {
    let mut error = OpError::new(
        "no_enabled_recipients",
        "No recipients remain after excluding the sender; reply to the original sender or another recipient.",
    );
    error.details.insert("to".into(), json!(recipients));
    error
}

pub(super) fn normalize_remote_chat_data(data: &mut Map<String, Value>) -> Result<(), OpError> {
    let message_mode = normalize_chat_contract_fields(data)?;
    let recipients = data
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    validate_message_audience(&recipients, &message_mode)?;
    let required = data
        .remove("require_peer_insight")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    normalize_insight(data)?;
    let peer_facing = data
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|recipient| !matches!(recipient.trim(), "" | "user" | "@user"));
    require_peer_insight(required, peer_facing, data)
}

pub(crate) fn validate_message_audience(
    recipients: &[String],
    message_mode: &str,
) -> Result<(), OpError> {
    let has_user = recipients
        .iter()
        .any(|recipient| matches!(recipient.trim(), "user" | "@user"));
    let has_agent = recipients
        .iter()
        .any(|recipient| !matches!(recipient.trim(), "" | "user" | "@user"));
    if has_user && has_agent {
        let mut error = OpError::new(
            "mixed_recipient_kinds",
            "one message cannot address user and agents together; send separate messages",
        );
        error.details.insert("to".into(), json!(recipients));
        return Err(error);
    }
    if has_user && message_mode == "mail" {
        let mut error = OpError::new(
            "mail_requires_actor_recipient",
            "Mail is only available for agent Inbox recipients; use Send or Send + Reply for user",
        );
        error.details.insert("to".into(), json!(recipients));
        return Err(error);
    }
    Ok(())
}

fn normalize_peer_insight(
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    let required = data
        .remove("require_peer_insight")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    normalize_insight(data)?;
    require_peer_insight(required, peer_facing(group, by, data), data)
}

fn normalize_insight(data: &mut Map<String, Value>) -> Result<(), OpError> {
    let insight = cccc_core::peer_insight::normalize(data.get("insight"))
        .map_err(|message| OpError::new("invalid_insight", message))?;
    match insight {
        Some(insight) => {
            data.insert("insight".into(), Value::String(insight));
        }
        None => {
            data.remove("insight");
        }
    }
    Ok(())
}

/// Checks for a message addressed to native sessions that need no Group, so
/// they can refuse before one is created for it. `sender` is empty for the user.
pub(super) fn validate_source_directed(
    args: &Map<String, Value>,
    sender: &str,
    source_ids: &[String],
) -> Result<(), OpError> {
    if source_ids.iter().all(|source_id| source_id == sender) {
        return Err(no_enabled_recipients(&[]));
    }
    let mut data = Map::new();
    if let Some(insight) = args.get("insight") {
        data.insert("insight".into(), insight.clone());
    }
    normalize_insight(&mut data)?;
    let required = args
        .get("require_peer_insight")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    require_peer_insight(required, true, &data)
}

fn require_peer_insight(
    required: bool,
    peer_facing: bool,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    if required && peer_facing && !data.contains_key("insight") {
        let mut error = OpError::new(
            "peer_insight_required",
            "Not sent: this peer-facing message is missing `insight`.",
        );
        error
            .details
            .insert("delivery_state".into(), Value::String("not_sent".into()));
        error
            .details
            .insert("new_side_effects".into(), Value::Bool(false));
        error.details.insert(
            "recommended_action".into(),
            Value::String(cccc_core::peer_insight::PEER_INSIGHT_REQUIRED_ACTION.into()),
        );
        return Err(error);
    }
    Ok(())
}

fn peer_facing(group: &GroupDoc, by: &str, data: &Map<String, Value>) -> bool {
    let recipients = data
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    recipients.into_iter().any(|recipient| match recipient {
        "user" | "@user" => false,
        actors::CHET_SERVICE_PRINCIPAL => by != "user" && by != actors::CHET_SERVICE_PRINCIPAL,
        "@all" | "@peers" => group
            .actors
            .iter()
            .any(|actor| actor.internal_kind.is_none() && actor.id != by),
        "@foreman" => cccc_core::actors::visible(group)
            .next()
            .is_some_and(|actor| actor.id != by),
        actor_id => group
            .actors
            .iter()
            .any(|actor| actor.internal_kind.is_none() && actor.id == actor_id && actor.id != by),
    })
}

pub(super) fn default_recipient(group: &GroupDoc) -> &'static str {
    let configured = group
        .extra
        .get("messaging")
        .and_then(Value::as_object)
        .and_then(|settings| settings.get("default_send_to"))
        .or_else(|| {
            group
                .extra
                .get("settings")
                .and_then(Value::as_object)
                .and_then(|settings| settings.get("default_send_to"))
        })
        .and_then(Value::as_str);
    if configured == Some("broadcast") {
        "@all"
    } else {
        "@foreman"
    }
}
