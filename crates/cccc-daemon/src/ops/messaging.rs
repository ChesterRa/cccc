use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::message_args::{self, MessageWrite};
use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};
use crate::ops::{actor_delivery, messaging_inbox};

mod cancellation;
pub(crate) mod cross_group_attachments;
mod cross_group_preflight;
pub(super) mod files;
pub(crate) mod install_command;
mod message_validation;
mod message_wake;
pub(crate) mod reply_questions;
mod slash_skill;
mod stream;
mod tracked_send;
mod voice_relay;

pub(super) fn send_local_session(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    send(home, request, "chat.message")
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "send" | "message_send" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::Send)?;
            send(home, request, "chat.message")
        }),
        "send_files" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SendFiles)?;
            send_files(home, request)
        }),
        "send_cross_group" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SendCrossGroup)?;
            send_cross_group(home, request)
        }),
        "tracked_send" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::TrackedSend)?;
            tracked_send::handle(home, request)
        }),
        "slash_skill_dispatch" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SlashSkillDispatch)?;
            slash_skill_dispatch(home, request)
        }),
        "reply" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::Reply)?;
            reply(home, request)
        }),
        "message_upload_preflight" => Operation::new(Read, |home, request| {
            accept_upload_arguments(request)?;
            message_upload_preflight(home, request)
        }),
        "reply_request_cancel" => Operation::new(Write, reply_request_cancel),
        "reply_request_answer" => Operation::new(Write, super::reply_requests::answer),
        "user_reply_requests" => Operation::new(Read, super::reply_requests::page),
        "user_reply_requests_summary" => Operation::new(Read, super::reply_requests::summary),
        "user_snooze_set" => Operation::new(Write, super::user_snoozes::set),
        "user_message_seen" => Operation::new(Write, super::user_messages::seen),
        "message_deliver" => Operation::new(Write, message_deliver),
        "stream_emit" => Operation::new(Write, stream::emit),
        "system_notify" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SystemNotify)?;
            send(home, request, "system.notify")
        }),
        "ledger_tail" => Operation::new(Read, super::messaging_query::tail),
        "ledger_search" => Operation::new(Read, super::messaging_query::search),
        "ledger_window" => Operation::new(Read, super::messaging_query::window),
        "ledger_statuses" => Operation::new(Read, super::messaging_status::statuses),
        "message_read_status" => Operation::new(Read, super::messaging_status::read_status),
        "inbox_peek" => Operation::new(Write, messaging_inbox::peek),
        "inbox_read" => Operation::new(Write, messaging_inbox::read),
        "inbox_summary" => Operation::new(Read, messaging_inbox::summary),
        "message_history" => Operation::new(Read, messaging_inbox::history),
        "voice_relay_group" => Operation::new(Read, voice_relay::group),
        "voice_relay_targets" => Operation::new(Read, |home, _request| voice_relay::roster(home)),
        "voice_relay_record" => Operation::new(Write, voice_relay::record),
        _ => return None,
    })
}

fn send_files(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    let paths = request
        .args
        .get("paths")
        .and_then(Value::as_array)
        .filter(|paths| !paths.is_empty())
        .ok_or_else(|| OpError::new("invalid_paths", "paths must be a non-empty array"))?;
    if request
        .args
        .get("attachments")
        .is_some_and(|attachments| !attachments.is_null())
    {
        return Err(OpError::new(
            "invalid_attachments",
            "send_files owns attachments; do not provide attachment records",
        ));
    }
    // A file question needs the same audience and replay checks as a plain
    // question, before the ordinary file send's key-only lookup or any upload.
    if request.args.get("question").is_some_and(|q| !q.is_null()) {
        return send_with_origin(
            home,
            request,
            "chat.message",
            SendOrigin::QuestionFiles(paths),
            None,
            false,
        );
    }
    let group = load(home, request)?;
    reply_questions::reject_fields(&request.args, "send_files")?;
    if string_arg(request, "dst_group_id").is_some_and(|value| !value.trim().is_empty()) {
        return cross_group_preflight::send_files(home, request, &group, paths);
    }
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) =
        super::message_idempotency::find(home, &group.group_id, "chat.message", &by, &request.args)
            .map_err(super::message_idempotency::not_checked)?
    {
        return duplicate_send(event);
    }

    let mut preflight: Map<String, Value> = request
        .args
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "group_id" | "by" | "paths"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    message_validation::normalize_destination(&mut preflight)?;
    super::messaging_recipients::normalize_chat_preflight(&group, &by, &mut preflight, false)?;

    let files = files::read(&group, &authority_by, paths, u64::MAX)?;
    let mut forwarded = request.clone();
    files.apply(home, &group, &mut forwarded.args)?;
    send(home, &forwarded, "chat.message")
}

fn send_cross_group(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    send_cross_group_with_reply(home, request, None)
}

/// The parent a direct cross-group send names in its own Group, a short ID
/// resolved to the full one. An ID this Group does not hold is kept as given,
/// with its existing meaning; an ambiguous prefix or a read failure is an error.
pub(super) fn direct_send_parent(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<Option<String>, OpError> {
    let given = string_arg(request, "reply_to")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    match super::event_prefix::full_reply_target(home, request) {
        Ok(resolved) => Ok(resolved.or(given)),
        Err(error) if error.code == "event_not_found" => Ok(given),
        Err(error) => Err(error),
    }
}

/// An accepted direct cross-group send keeps the parent it was accepted with,
/// named as given or by its resolved full ID. A retry naming it as accepted
/// replays without resolving anything again.
pub(super) fn reject_changed_parent(
    home: &HomeLayout,
    accepted: &Event,
    request: &DaemonRequest,
) -> Result<(), OpError> {
    let parent = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let accepted_parent = parent(accepted.data.get("reply_to"));
    if accepted_parent == parent(request.args.get("reply_to"))
        || accepted_parent == direct_send_parent(home, request)?
    {
        return Ok(());
    }
    Err(reply_target_conflict())
}

fn reply_target_conflict() -> OpError {
    OpError::new(
        "idempotency_conflict",
        "client_id was already accepted for a different reply target",
    )
}

/// An accepted cross-group send may complete only toward the local destination
/// it was accepted for; a Connect record with the same client ID is another.
pub(super) fn reject_other_destination(
    accepted: &Event,
    destination_id: &str,
) -> Result<(), OpError> {
    if accepted.data.get("dst_group_id").and_then(Value::as_str) == Some(destination_id)
        && !accepted.data.contains_key("connect_message")
        && !accepted.data.contains_key("dst_instance_id")
    {
        return Ok(());
    }
    Err(OpError::new(
        "idempotency_conflict",
        "client_id was already accepted for a different destination",
    ))
}

/// A new direct send replying to this Group's own record of a message it sent
/// to the same destination continues that destination's thread, whose parent
/// there is the copy the transport delivered. Writes that parent and the quote
/// into the outgoing `data` and returns the local parent; any other parent
/// keeps its existing meaning. Upload preflight and the send share this step.
pub(super) fn map_own_relay_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    source_id: &str,
    destination_id: &str,
    data: &mut Map<String, Value>,
) -> Result<Option<String>, OpError> {
    let Some(local_parent) = direct_send_parent(home, request)? else {
        return Ok(None);
    };
    let parent = match find_event(home, source_id, &local_parent) {
        Ok(parent) => parent,
        Err(error) if error.code == "event_not_found" => return Ok(None),
        Err(error) => return Err(error),
    };
    if parent.kind != "chat.message"
        || parent.data.contains_key("connect_message")
        || parent.data.contains_key("dst_instance_id")
        || parent.data.get("dst_group_id").and_then(Value::as_str) != Some(destination_id)
    {
        return Ok(None);
    }
    // It is a reply in that thread, so it takes a reply's modes.
    if !string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .is_none_or(|mode| mode.is_empty() || matches!(mode.as_str(), "send" | "mail"))
    {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send or mail",
        ));
    }
    // The destination's own ledger must show this delivery: from this Group,
    // by the same author, to the recipients the source record names.
    let recipients = |value: Option<&Value>| -> std::collections::BTreeSet<String> {
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    // Records from before `dst_to` kept the destination recipients in `to`.
    // A bare `user` there may be this Group's audit audience, so it proves none.
    let sent_to = match parent.data.get("dst_to") {
        Some(recipients) => Some(recipients),
        None => parent.data.get("to").filter(|recipients| {
            !recipients
                .as_array()
                .into_iter()
                .flatten()
                .any(|id| matches!(id.as_str(), Some("user" | "@user")))
        }),
    };
    let prefix = format!("{source_id}::");
    let copy = super::message_idempotency::find_relay(home, destination_id, &parent.id)
        .map_err(super::message_idempotency::relation_unconfirmed)?
        .filter(|copy| {
            copy.data.get("src_group_id").and_then(Value::as_str) == Some(source_id)
                && copy.by.strip_prefix(&prefix).unwrap_or(&copy.by) == parent.by
                && sent_to.is_some_and(|sent_to| {
                    recipients(copy.data.get("to")) == recipients(Some(sent_to))
                })
        })
        .ok_or_else(|| {
            OpError::new(
                "reply_target_unavailable",
                "the replied-to message has no delivered copy in the destination group; nothing was sent",
            )
        })?;
    data.insert("reply_to".into(), json!(copy.id));
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if super::message_metadata::can_quote(home, &load(home, request)?, by.trim(), &parent.id)? {
        super::message_metadata::add_cross_group_reply_snapshot(&parent, data);
    }
    Ok(Some(parent.id))
}

fn send_cross_group_with_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    source_reply_to: Option<&str>,
) -> OpResult {
    reject_host_provenance(&request.args)?;
    reply_questions::reject_fields(&request.args, "a cross-group message")?;
    let source = load(home, request)?;
    let destination_id = required_arg(request, "dst_group_id")?;
    let by = string_arg(request, "by")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "user".into());
    cccc_core::permissions::require_group_member(&source, &by)
        .map_err(|error| OpError::new("permission_denied", error.to_string()))?;
    let text = string_arg(request, "text").unwrap_or_default();
    let attachments = request
        .args
        .get("attachments")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let existing_source = super::message_idempotency::find(
        home,
        &source.group_id,
        "chat.message",
        &by,
        &request.args,
    )
    .map_err(super::message_idempotency::not_checked)?;
    // An accepted message replays from its record, so only new content is checked.
    if existing_source.is_none()
        && text.trim().is_empty()
        && attachments
            .as_array()
            .is_none_or(|attachments| attachments.is_empty())
    {
        return Err(OpError::new(
            "invalid_args",
            "text or attachments is required",
        ));
    }
    if let Some(event) = &existing_source {
        reject_other_destination(event, &destination_id)?;
        // A routed reply arrives with both parents resolved and its
        // conflicts checked; a direct send keeps the parent it was accepted with.
        if source_reply_to.is_none() {
            reject_changed_parent(home, event, request)?;
        }
    }
    let destination = store(home)?
        .load(&destination_id)
        .map_err(OpError::not_found)?;
    if let Some(source_event) = existing_source.as_ref()
        && let Some(event) =
            super::message_idempotency::find_relay(home, &destination.group_id, &source_event.id)
                .map_err(super::message_idempotency::copy_unconfirmed)?
    {
        return object(json!({
            "source_event":source_event,
            "event":event,
            "src_event":source_event,
            "dst_event":event,
            "transport":"local",
            "duplicate":true
        }));
    }
    reject_chet_cross_group(home, request, &by)?;

    let destination_by = format!("{}::{}", source.group_id, by);
    let mut delivery_data: Map<String, Value> = existing_source.as_ref().map_or_else(
        || {
            request
                .args
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "group_id" | "by" | "dst_group_id" | "dst_reply_to"
                    )
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        },
        |event| event.data.clone(),
    );
    let mut mapped_parent = None;
    if existing_source.is_none() {
        super::message_metadata::add_sender_snapshot(&source, &by, &mut delivery_data);
        if source_reply_to.is_none() {
            mapped_parent = map_own_relay_reply(
                home,
                request,
                &source.group_id,
                &destination.group_id,
                &mut delivery_data,
            )?;
        }
    }
    let source_reply_to = source_reply_to.or(mapped_parent.as_deref());
    if let Some(record) = &existing_source {
        // The accepted source event is authoritative on a relay retry.
        message_validation::check_pending_relay(home, &source.group_id, &destination, record)?;
        delivery_data.remove("require_peer_insight");
        if let Some(destination_recipients) = delivery_data.remove("dst_to") {
            delivery_data.insert("to".into(), destination_recipients);
        }
        if let Some(destination_message_mode) = delivery_data.remove("dst_message_mode") {
            delivery_data.insert("message_mode".into(), destination_message_mode);
        }
        if let Some(destination_reply_to) = delivery_data.remove("dst_reply_to") {
            delivery_data.insert("reply_to".into(), destination_reply_to);
        }
    }
    delivery_data.remove("transport");
    // Captured port authority was checked before dispatch; it is never stored
    // with the source record or the copy.
    delivery_data.remove("_cccc_native_binding");
    delivery_data.remove("_cccc_web_binding");
    // A source event copied for relay is not an attestation about the
    // destination Group, even when the source was authored by Chet.
    delivery_data.remove(cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD);
    if let Some(origin) = request.args.get(cccc_core::voice_notifications::ORIGIN_ARG) {
        delivery_data.insert(
            cccc_core::voice_notifications::ORIGIN_ARG.into(),
            origin.clone(),
        );
    }
    delivery_data.remove("dst_group_id");
    delivery_data.remove("to_group_id");
    // The destination's normal send must not reject its scope after the source
    // audit has already been recorded. Blob references are placed below.
    message_validation::normalize_cross_group(
        home,
        &source.group_id,
        &destination,
        &mut delivery_data,
    )?;
    // A relay retry re-verifies from the accepted source event's records.
    let attachments = cross_group_attachments::verify(home, &source.group_id, &mut delivery_data)?;
    super::messaging_recipients::apply_cross_group_recipient(&destination, &mut delivery_data)?;
    super::messaging_recipients::normalize_chat_data(
        &destination,
        &destination_by,
        &mut delivery_data,
        false,
    )?;
    message_validation::check_reply_registrations(
        home,
        &destination,
        delivery_data.get("reply_to"),
        delivery_data.get("to"),
    )?;

    // Files are placed before either entry so the destination copy never
    // references a blob its Group cannot read.
    attachments.place(home, &destination.group_id)?;
    let source_event = if let Some(existing) = existing_source {
        existing
    } else {
        let mut source_data = delivery_data.clone();
        let destination_recipients = source_data.get("to").cloned().unwrap_or_else(|| json!([]));
        let destination_message_mode = source_data
            .get("message_mode")
            .cloned()
            .unwrap_or_else(|| json!("send"));
        source_data.insert("to".into(), json!(["user"]));
        source_data.insert("message_mode".into(), json!("send"));
        source_data.insert("dst_to".into(), destination_recipients);
        source_data.insert("dst_message_mode".into(), destination_message_mode);
        source_data.insert("dst_group_id".into(), json!(destination.group_id));
        if let Some(local_parent) = source_reply_to
            && let Some(remote_parent) = source_data.insert("reply_to".into(), json!(local_parent))
        {
            source_data.insert("dst_reply_to".into(), remote_parent);
        }
        append(home, &source.group_id, "chat.message", &by, source_data)?
    };

    let mut forwarded = request.clone();
    forwarded.args = delivery_data;
    forwarded
        .args
        .insert("group_id".into(), json!(destination.group_id));
    forwarded.args.insert("by".into(), json!(destination_by));
    forwarded
        .args
        .insert("src_group_id".into(), json!(source.group_id));
    forwarded
        .args
        .insert("src_event_id".into(), json!(source_event.id));
    // The source is recorded by now, so an unchecked destination key means the
    // copy is unconfirmed rather than that nothing was written.
    let destination_response = send_with_origin(
        home,
        &forwarded,
        "chat.message",
        SendOrigin::CrossGroup,
        None,
        false,
    )
    .map_err(super::message_idempotency::copy_unconfirmed_after_source)?;
    object(json!({
        "source_event":source_event,
        "event":destination_response.get("event"),
        "src_event":source_event,
        "dst_event":destination_response.get("event"),
        "transport":"local"
    }))
}

pub(super) fn send(home: &HomeLayout, request: &DaemonRequest, kind: &str) -> OpResult {
    send_with_origin(home, request, kind, SendOrigin::Local, None, false)
}

/// Derive the on-ledger author before idempotency checks or wake-up. The
/// caller's existing user authority still governs scopes and target wake-up.
pub(super) fn effective_message_author(
    home: &HomeLayout,
    request: &DaemonRequest,
    authority_by: &str,
) -> Result<String, OpError> {
    let Some(origin) = request.args.get(cccc_core::voice_notifications::ORIGIN_ARG) else {
        return if authority_by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
            Err(OpError::new("permission_denied", "Chet origin is required"))
        } else {
            Ok(authority_by.into())
        };
    };
    let token = origin
        .as_str()
        .ok_or_else(|| OpError::new("invalid_voice_origin", "invalid Voice origin"))?;
    cccc_core::voice_notifications::require_active_origin(home, token).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidInput {
            OpError::new("invalid_voice_origin", "Voice origin is no longer active")
        } else {
            OpError::io(error)
        }
    })?;
    if authority_by == "user" {
        return Ok(cccc_core::actors::CHET_SERVICE_PRINCIPAL.into());
    }
    Err(OpError::new(
        "invalid_voice_origin",
        "Voice origin requires a user caller",
    ))
}

fn reject_chet_cross_group(
    home: &HomeLayout,
    request: &DaemonRequest,
    authority_by: &str,
) -> Result<(), OpError> {
    if request
        .args
        .contains_key(cccc_core::voice_notifications::ORIGIN_ARG)
        && effective_message_author(home, request, authority_by)?
            == cccc_core::actors::CHET_SERVICE_PRINCIPAL
    {
        return Err(OpError::new(
            "chet_cross_group_unsupported",
            "Chet cannot relay across Groups; send to the target Group directly with its group_id",
        ));
    }
    Ok(())
}

/// Chet may address other members while discussing a message, but it must not
/// deliver an automatic reply to a different registration of the source
/// sender merely because that registration reused the same Actor ID.
fn verify_chet_reply_recipient(
    home: &HomeLayout,
    group: &GroupDoc,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let Some(reply_to) = data
        .get("reply_to")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    let target = find_event(home, &group.group_id, reply_to)?;
    let sender = target.by.as_str();
    if target.kind != "chat.message"
        || matches!(
            sender,
            "user" | "system" | cccc_core::actors::CHET_SERVICE_PRINCIPAL
        )
        || sender.contains("::")
        || sender.starts_with("connect:")
    {
        return Ok(());
    }
    let reaches_sender = recipient_tokens(data)
        .iter()
        .any(|recipient| match recipient.as_str() {
            "@all" => true,
            "@peers" => {
                cccc_core::actors::effective_role(group, sender)
                    == Some(cccc_contracts::ActorRole::Peer)
            }
            "@foreman" => {
                cccc_core::actors::effective_role(group, sender)
                    == Some(cccc_contracts::ActorRole::Foreman)
            }
            value => value == sender,
        });
    if !reaches_sender {
        return Ok(());
    }
    match super::messaging_status::requester_for_event(home, &group.group_id, &target)? {
        super::messaging_status::Requester::Available => Ok(()),
        super::messaging_status::Requester::Unavailable => Err(OpError::new(
            "requester_unavailable",
            "The member that sent this message was removed or replaced; ask the user to relay your reply in the Group.",
        )),
        super::messaging_status::Requester::Unknown
        | super::messaging_status::Requester::Unsupported => Err(OpError::new(
            "requester_unknown",
            "Cannot confirm the original member's identity; ask the user to relay your reply in the Group.",
        )),
    }
}

/// The user's in-place answer, as `reply_request_answer` checked it.
pub(super) enum InPlace {
    /// The user's own words to a request without a readable question.
    Text,
    /// A structured answer, which travels outside the arguments so no other
    /// caller can supply one.
    Structured(Value),
}

/// Unlike an ordinary message to an Actor, an answer leaves the Group's state
/// and its Actors' enabled flags as they are: answering never resumes a paused
/// or stopped Group, or re-enables an Actor. The answer is delivered as any
/// message is, once the user does that.
pub(super) fn send_answer(
    home: &HomeLayout,
    request: &DaemonRequest,
    answer: InPlace,
    service_reply: bool,
) -> OpResult {
    send_with_origin(
        home,
        request,
        "chat.message",
        SendOrigin::Local,
        Some(answer),
        service_reply,
    )
}

enum SendOrigin<'a> {
    Local,
    QuestionFiles(&'a [Value]),
    CrossGroup,
}

fn send_with_origin(
    home: &HomeLayout,
    request: &DaemonRequest,
    kind: &str,
    origin: SendOrigin<'_>,
    in_place: Option<InPlace>,
    service_reply: bool,
) -> OpResult {
    reject_host_provenance(&request.args)?;
    let mut group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    // A question checks its client_id against the whole normalized request,
    // below; the key-only lookup would replay an unrelated message.
    let asks_question = kind == "chat.message"
        && request
            .args
            .get("question")
            .is_some_and(|value| !value.is_null());
    if !asks_question
        && let Some(event) =
            super::message_idempotency::find(home, &group.group_id, kind, &by, &request.args)
                .map_err(super::message_idempotency::not_checked)?
    {
        return duplicate_send(event);
    }
    // Captured port authority is checked before dispatch and is never event
    // content, for notifications as for chat.
    let mut data: Map<String, Value> = request
        .args
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key.as_str(),
                "group_id" | "by" | "_cccc_native_binding" | "_cccc_web_binding"
            )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    match data.remove("answer") {
        None | Some(Value::Null) => {}
        Some(_) => {
            return Err(OpError::new(
                "invalid_args",
                "answers are written only by reply_request_answer",
            ));
        }
    }
    if kind == "chat.message" {
        let asks = reply_questions::prepare(&mut data)?;
        // Scope is part of the message being compared. Capture the root now
        // and use it for the file read only if this is a new question.
        let upload = if let SendOrigin::QuestionFiles(paths) = origin {
            reply_questions::require_local_member(&group, &by, &data)?;
            let root = files::root(&group, &authority_by)?;
            data.remove("paths");
            data.remove("attachments");
            data.insert("path".into(), json!(root.to_string_lossy()));
            Some((root, paths))
        } else {
            None
        };
        // A relay's author belongs to the source Group. Recheck the path
        // against the destination without looking up a local launch workspace.
        let local_caller = match origin {
            SendOrigin::Local | SendOrigin::QuestionFiles(_) => Some(authority_by.as_str()),
            SendOrigin::CrossGroup => None,
        };
        message_validation::normalize(home, &group, local_caller, &mut data)?;
        super::messaging_recipients::normalize_chat_data_for_service_reply(
            &group,
            &by,
            &mut data,
            false,
            service_reply,
        )?;
        // Recipients are final here, for a local reply and a relayed copy. A
        // question's replay below compares what is stored.
        super::message_metadata::keep_readable_quote(
            home,
            &group,
            &by,
            local_caller.is_none(),
            &mut data,
        )?;
        if asks {
            reply_questions::require_user_request(&by, &data)?;
            if let Some(event) =
                reply_questions::replay(home, &group.group_id, &by, &data, upload.is_some())?
            {
                return duplicate_send(event);
            }
        }
        if let Some(InPlace::Structured(answer)) = &in_place {
            data.insert("answer".into(), answer.clone());
        }
        if by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
            verify_chet_reply_recipient(home, &group, &data)?;
        }
        if let Some((root, paths)) = upload {
            files::read_under(root, paths, u64::MAX)?.apply(home, &group, &mut data)?;
            message_validation::normalize_attachments(home, &group, &data)?;
        }
        if in_place.is_none() && data.get("message_mode").and_then(Value::as_str) != Some("mail") {
            group = message_wake::wake_message_targets(home, group, &authority_by, &data)?;
        }
    } else if data.get("question").is_some_and(|value| !value.is_null()) {
        return Err(OpError::new(
            "invalid_question",
            "only chat messages can carry a question",
        ));
    }
    if kind == "system.notify" {
        if data.contains_key("requires_ack") {
            return Err(OpError::new(
                "unsupported_notify_field",
                "system notifications do not support generic acknowledgement",
            ));
        }
        // Routing ignores a target or recipient list it cannot read, and a
        // notification without either is a broadcast; refuse those instead.
        for key in ["target_actor_id", "actor_id"] {
            if !matches!(data.get(key), None | Some(Value::Null | Value::String(_))) {
                return Err(OpError::new(
                    "invalid_args",
                    format!("{key} must be an Actor ID"),
                ));
            }
        }
        match data.get("to") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.iter().all(Value::is_string) => {}
            Some(_) => {
                return Err(OpError::new(
                    "invalid_args",
                    "to must be a list of Actor IDs or selectors",
                ));
            }
        }
        match data.get("im_visibility") {
            None | Some(Value::Null) => {
                data.insert("im_visibility".into(), json!("internal"));
            }
            Some(Value::String(value)) if matches!(value.as_str(), "internal" | "public") => {}
            Some(_) => {
                return Err(OpError::new(
                    "invalid_im_visibility",
                    "im_visibility must be internal or public",
                ));
            }
        }
    }
    let scope_key = message_scope(kind, &data);
    let chet_answer = in_place.is_some() && by == cccc_core::actors::CHET_SERVICE_PRINCIPAL;
    let event = append_in_scope(
        home,
        &group.group_id,
        kind,
        &by,
        data,
        scope_key,
        chet_answer,
    )?;
    let mut advisories = Vec::new();
    let mut send_advisories = Vec::new();
    if kind == "chat.message"
        && event.data.get("message_mode").and_then(Value::as_str) == Some("mail")
    {
        super::automation_runtime::notify_idle_mail_recipients(home, &group, &event);
        advisories = super::mail_advisory::advisories(home, &group, &event);
    } else {
        let _ = actor_delivery::dispatch(home, &group, &event);
        if kind == "chat.message" && authority_by != "user" {
            send_advisories = super::mail_advisory::send_advisories(home, &group, &event);
        }
    }
    if kind == "chat.message" {
        let message_mode = event
            .data
            .get("message_mode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut result = json!({"event": event, "message_mode": message_mode});
        if !advisories.is_empty() {
            result["mail_recipient_advisories"] = json!(advisories);
            result["mail_advisory"] = json!(super::mail_advisory::NOTE);
        }
        if !send_advisories.is_empty() {
            result["send_recipient_advisories"] = json!(send_advisories);
            result["send_advisory"] = json!(super::mail_advisory::send_note(&send_advisories));
        }
        object(result)
    } else {
        object(json!({"event": event}))
    }
}

fn duplicate_send(event: Event) -> OpResult {
    let message_mode = event
        .data
        .get("message_mode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    object(json!({"event":event,"message_mode":message_mode,"duplicate":true}))
}

fn message_upload_preflight(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    match required_arg(request, "operation")?.as_str() {
        "send" => preflight_upload_send(home, request),
        "reply" => preflight_upload_reply(home, request),
        "send_cross_group" => cross_group_preflight::upload(home, request),
        "answer" => preflight_upload_answer(home, request),
        _ => Err(OpError::new(
            "invalid_args",
            "operation must be send, reply, send_cross_group, or answer",
        )),
    }
}

/// A staged answer upload: the answer's own checks up to its write, then the
/// recipient checks an ordinary reply's preflight makes. The staged files are
/// not stored yet, so the reply is checked without them.
fn preflight_upload_answer(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (forwarded, service_reply) = match super::reply_requests::prepare_upload(home, request)? {
        super::reply_requests::Prepared::Duplicate(event) => return preflight_duplicate(event),
        super::reply_requests::Prepared::Ready {
            forwarded,
            service_reply,
            ..
        } => (forwarded, service_reply),
    };
    let group = load(home, &forwarded)?;
    let authority_by = string_arg(&forwarded, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, &forwarded, &authority_by)?;
    let mut data = upload_preflight_data(&forwarded);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    super::messaging_recipients::normalize_chat_preflight_for_service_reply(
        &group,
        &by,
        &mut data,
        false,
        service_reply,
    )?;
    object(json!({"ready":true}))
}

fn preflight_upload_send(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) =
        super::message_idempotency::find(home, &group.group_id, "chat.message", &by, &request.args)
            .map_err(super::message_idempotency::not_checked)?
    {
        return preflight_duplicate(event);
    }
    let mut data = upload_preflight_data(request);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    super::messaging_recipients::normalize_chat_preflight(&group, &by, &mut data, false)?;
    validate_upload_content(request, &data)?;
    object(json!({"ready":true}))
}

/// Both reply paths resolve short IDs before checking the recorded parent.
fn find_reply_retry(
    home: &HomeLayout,
    group_id: &str,
    by: &str,
    request: &DaemonRequest,
    reply_to: &str,
) -> Result<Option<Event>, OpError> {
    let accepted =
        super::message_idempotency::find(home, group_id, "chat.message", by, &request.args)
            .map_err(super::message_idempotency::not_checked)?;
    if let Some(event) = &accepted
        && !event.data.contains_key("connect_message")
        && event.data.get("reply_to").and_then(Value::as_str) != Some(reply_to)
    {
        // A local relay already checks for conflicts before routing a pending
        // copy. For other messages, a missing parent keeps its lookup error.
        if !event.data.contains_key("dst_group_id") {
            find_event(home, group_id, reply_to)?;
        }
        return Err(reply_target_conflict());
    }
    Ok(accepted)
}

fn preflight_upload_reply(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if ["priority", "reply_required", "requires_ack"]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "unsupported_message_fields",
            "reply accepts message_mode=send or mail; legacy delivery fields are not supported",
        ));
    }
    let message_mode = string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| !mode.is_empty())
        .unwrap_or_else(|| "send".into());
    if !matches!(message_mode.as_str(), "send" | "mail") {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send or mail",
        ));
    }
    let resolved = super::event_prefix::with_full_reply_target(home, request)?;
    let request = resolved.as_ref().unwrap_or(request);
    let reply_to = required_arg(request, "reply_to")?;
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) = find_reply_retry(home, &group.group_id, &by, request, &reply_to)? {
        if let Some(outcome) = cross_group_preflight::accepted_reply(home, &group.group_id, &event)
        {
            return outcome;
        }
        return preflight_duplicate(event);
    }
    let target = find_event(home, &group.group_id, &reply_to)?;
    if target.data.contains_key("connect_message") {
        reject_remote_reply_route(request)?;
        return super::connect_outbound::reply(home, request, &group, &target, &message_mode, true);
    }
    reject_retired_reply(home, &target)?;
    let service_reply = is_default_service_reply(home, request, &group, &by, &target)?;
    let mut forwarded = request.clone();
    forwarded
        .args
        .insert("message_mode".into(), Value::String(message_mode));
    forwarded
        .args
        .insert("reply_to".into(), Value::String(reply_to));
    // A reply is new outbound traffic: drop the inbound echo markers a caller
    // may have forwarded from the source event so the result still relays to
    // IM subscribers (`transport="im"` and friends suppress outbound delivery).
    for key in [
        "transport",
        "im_platform",
        "im_chat_id",
        "im_thread_id",
        "source_platform",
        "source_user_id",
        "source_message_id",
    ] {
        forwarded.args.remove(key);
    }
    super::message_metadata::add_reply_snapshot(&target, &mut forwarded.args);
    if recipient_tokens(&forwarded.args).is_empty() && !service_reply {
        forwarded.args.insert(
            "to".into(),
            json!(default_reply_recipients(&group, &by, &target)),
        );
    }
    let routed = routed_reply_recipients(&forwarded.args);
    if !routed.is_empty() {
        reject_remote_reply_route(request)?;
        let cross_group = cross_group_reply_request(home, &forwarded, &target, &routed)?;
        return cross_group_preflight::upload_routed_reply(home, &cross_group);
    }
    let mut data = upload_preflight_data(&forwarded);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    super::messaging_recipients::normalize_chat_preflight_for_service_reply(
        &group,
        &by,
        &mut data,
        false,
        service_reply,
    )?;
    validate_upload_content(request, &data)?;
    object(json!({"ready":true}))
}

fn upload_preflight_data(request: &DaemonRequest) -> Map<String, Value> {
    request
        .args
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key.as_str(),
                "group_id" | "by" | "operation" | "has_attachments"
            )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub(super) fn validate_upload_content(
    request: &DaemonRequest,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let has_text = data
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty());
    let has_attachments = request
        .args
        .get("has_attachments")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if has_text || has_attachments {
        Ok(())
    } else {
        Err(OpError::new(
            "invalid_args",
            "text or attachments is required",
        ))
    }
}

fn preflight_duplicate(event: Event) -> OpResult {
    let result = duplicate_send(event)?;
    object(json!({"ready":false,"duplicate":true,"result":result}))
}

fn slash_skill_dispatch(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let dispatch = slash_skill::prepare(home, request)?;
    let response = send(home, &dispatch.request, "chat.message")?;
    slash_skill::response(&dispatch, &response)
}

fn reply(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    if ["priority", "reply_required", "requires_ack"]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "unsupported_message_fields",
            "reply accepts message_mode=send or mail; legacy delivery fields are not supported",
        ));
    }
    let message_mode = string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| !mode.is_empty())
        .unwrap_or_else(|| "send".into());
    if !matches!(message_mode.as_str(), "send" | "mail") {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send or mail",
        ));
    }
    // Idempotency, routing and both ledgers compare and record full IDs only.
    let resolved = super::event_prefix::with_full_reply_target(home, request)?;
    let request = resolved.as_ref().unwrap_or(request);
    reply_questions::reject_question(&request.args, "a reply")?;
    if request
        .args
        .get("answer")
        .is_some_and(|answer| !answer.is_null())
    {
        if message_mode != "send" {
            return Err(OpError::new("invalid_message_mode", "an answer uses send"));
        }
        return super::reply_requests::answer_as_chet(home, request);
    }
    let reply_to = required_arg(request, "reply_to")?;
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    find_reply_retry(home, &group.group_id, &by, request, &reply_to)?;
    let target = find_event(home, &group.group_id, &reply_to)?;
    if target.data.contains_key("connect_message") {
        reject_remote_reply_route(request)?;
        return super::connect_outbound::reply(
            home,
            request,
            &group,
            &target,
            &message_mode,
            false,
        );
    }
    reject_retired_reply(home, &target)?;
    let service_reply = is_default_service_reply(home, request, &group, &by, &target)?;
    let mut forwarded = request.clone();
    forwarded
        .args
        .insert("message_mode".into(), Value::String(message_mode));
    forwarded
        .args
        .insert("reply_to".into(), Value::String(reply_to));
    // A reply is new outbound traffic: drop the inbound echo markers a caller
    // may have forwarded from the source event so the result still relays to
    // IM subscribers (`transport="im"` and friends suppress outbound delivery).
    for key in [
        "transport",
        "im_platform",
        "im_chat_id",
        "im_thread_id",
        "source_platform",
        "source_user_id",
        "source_message_id",
    ] {
        forwarded.args.remove(key);
    }
    super::message_metadata::add_reply_snapshot(&target, &mut forwarded.args);
    if recipient_tokens(&forwarded.args).is_empty() && !service_reply {
        forwarded.args.insert(
            "to".into(),
            json!(default_reply_recipients(&group, &by, &target)),
        );
    }
    // A reply aimed at a `src_group::actor` token (the default recipients of a
    // locally relayed cross-group message) routes back through
    // send_cross_group instead of failing recipient resolution.
    let routed = routed_reply_recipients(&forwarded.args);
    if !routed.is_empty() {
        reject_remote_reply_route(request)?;
        return reply_cross_group(home, &forwarded, &target, &routed);
    }
    send_with_origin(
        home,
        &forwarded,
        "chat.message",
        SendOrigin::Local,
        None,
        service_reply,
    )
}

fn is_default_service_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    by: &str,
    target: &Event,
) -> Result<bool, OpError> {
    let recipients = recipient_tokens(&request.args);
    let im = request.args.get("transport").and_then(Value::as_str) == Some("im");
    if im && recipients.iter().any(|to| to.eq_ignore_ascii_case("@chet")) {
        return Err(OpError::new(
            "chet_im_unsupported",
            "Chet is not available through IM; use the Chet panel",
        ));
    }
    if !recipients.is_empty()
        || target.by != cccc_core::actors::CHET_SERVICE_PRINCIPAL
        || by == cccc_core::actors::CHET_SERVICE_PRINCIPAL
    {
        return Ok(false);
    }
    let uses_request_thread = follows_chet_answer(group, by, target);
    if im && !uses_request_thread {
        return Err(OpError::new(
            "chet_im_unsupported",
            "Chet is not available through IM; use the Chet panel",
        ));
    }
    if !cccc_core::actors::is_chet_message(home, group, target).map_err(OpError::io)? {
        return Err(OpError::new(
            "invalid_recipient",
            "Cannot verify this Chet message's origin in this Group; use @chet to start a new message",
        ));
    }
    Ok(!uses_request_thread)
}

/// A session on another computer is admitted to one Group: a reply that would
/// leave it, back to a Connect peer or to the local Group a message came from,
/// is refused. The binding is set by the MCP router, never by the caller.
fn reject_remote_reply_route(request: &DaemonRequest) -> Result<(), OpError> {
    let remote = request
        .args
        .get("_cccc_native_binding")
        .and_then(|binding| binding.get("source_id"))
        .and_then(Value::as_str)
        .is_some_and(cccc_core::session_nodes::is_remote_source);
    if remote {
        return Err(OpError::new(
            "permission_denied",
            "A session on another computer replies only within the Group it was added to",
        ));
    }
    Ok(())
}

fn routed_reply_recipients(args: &Map<String, Value>) -> Vec<(String, String)> {
    recipient_tokens(args)
        .iter()
        .filter_map(|token| {
            token
                .split_once("::")
                .map(|(group, actor)| (group.to_owned(), actor.to_owned()))
        })
        .filter(|(group, actor)| !group.is_empty() && !actor.is_empty())
        .collect()
}

/// Check the reply route under the source Group permit. A cross-Group reply
/// reacquires global ownership before the handler revalidates the route.
pub(crate) fn reply_crosses_groups(home: &HomeLayout, request: &DaemonRequest) -> bool {
    let Some(group_id) = request.args.get("group_id").and_then(Value::as_str) else {
        return false;
    };
    let Some(reply_to) = request.args.get("reply_to").and_then(Value::as_str) else {
        return false;
    };
    // Choose the permit from the same parent the handler will resolve.
    let full = super::event_prefix::full_reply_target(home, request)
        .ok()
        .flatten();
    let Ok(event) = find_event(home, group_id, full.as_deref().unwrap_or(reply_to)) else {
        return false;
    };
    if event.data.contains_key("connect_message") {
        return false;
    }
    if !recipient_tokens(&request.args).is_empty() {
        return !routed_reply_recipients(&request.args).is_empty();
    }
    event.data.contains_key("src_group_id")
}

/// The one origin Group a routed reply may go back to.
fn cross_group_reply_request(
    home: &HomeLayout,
    forwarded: &DaemonRequest,
    target: &Event,
    routed: &[(String, String)],
) -> Result<DaemonRequest, OpError> {
    if routed.len() != recipient_tokens(&forwarded.args).len() {
        return Err(OpError::new(
            "invalid_recipient",
            "replies cannot mix local and cross-group recipients",
        ));
    }
    let mut destinations = routed
        .iter()
        .map(|(group_id, _)| group_id.clone())
        .collect::<Vec<_>>();
    destinations.sort();
    destinations.dedup();
    if destinations.len() != 1 {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group replies target one origin group",
        ));
    }
    if target.data.get("src_group_id").and_then(Value::as_str) != Some(&destinations[0]) {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group replies must address the original source group",
        ));
    }
    // Provenance fields are caller-supplied message data and grant nothing
    // alone. Only the origin Group's ledger proves it sent this message here;
    // callers of the replying Group cannot write that record.
    let source_event_id = target
        .data
        .get("src_event_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // The parent must also be the copy the transport delivered here: a manual
    // forward naming the same source is this Group's own message. A link that
    // is read and absent is refused below; a read error proves neither way.
    let delivered = super::message_idempotency::find_event(home, &destinations[0], source_event_id)
        .map_err(super::message_idempotency::relation_unconfirmed)?
        .is_some_and(|source| {
            source.data.get("dst_group_id").and_then(Value::as_str) == Some(&target.group_id)
        })
        && super::message_idempotency::find_relay(home, &target.group_id, source_event_id)
            .map_err(super::message_idempotency::relation_unconfirmed)?
            .is_some_and(|copy| copy.id == target.id);
    if !delivered {
        return Err(OpError::new(
            "invalid_recipient",
            "the reply target is not a delivery from that group",
        ));
    }
    // Preflight and delivery must both validate the IDs against the same
    // parent in the origin Group before resolving any display names.
    let mut request = forwarded.clone();
    request
        .args
        .insert("dst_group_id".into(), json!(destinations.remove(0)));
    request.args.insert(
        "to".into(),
        json!(routed.iter().map(|(_, actor)| actor).collect::<Vec<_>>()),
    );
    request
        .args
        .insert("reply_to".into(), json!(source_event_id));
    request.args.remove("quote_text");
    let by = string_arg(forwarded, "by").unwrap_or_else(|| "user".into());
    if super::message_metadata::can_quote(home, &load(home, forwarded)?, by.trim(), &target.id)? {
        super::message_metadata::add_cross_group_reply_snapshot(target, &mut request.args);
    }
    Ok(request)
}

fn reply_cross_group(
    home: &HomeLayout,
    forwarded: &DaemonRequest,
    target: &Event,
    routed: &[(String, String)],
) -> OpResult {
    let request = cross_group_reply_request(home, forwarded, target, routed)?;
    let mut result = send_cross_group_with_reply(home, &request, Some(&target.id))?;
    // reply returns the caller's local event, as it does for local and Connect replies.
    if let Some(event) = result.get("source_event").cloned() {
        result.insert(
            "message_mode".into(),
            event["data"]["dst_message_mode"].clone(),
        );
        result.insert("event".into(), event);
    }
    Ok(result)
}

pub(super) fn reject_retired_reply(home: &HomeLayout, target: &Event) -> Result<(), OpError> {
    use cccc_core::group_bridge_retirement::{is_retired_message, is_retired_receipt};
    let path = store(home)?
        .ledger_path(&target.group_id)
        .map_err(OpError::io)?;
    let retired = is_retired_message(target)
        || cccc_core::ledger::inspect(&path, |events, _| {
            events.iter().any(|event| {
                is_retired_receipt(event)
                    && event.data.get("source_event_id").and_then(Value::as_str) == Some(&target.id)
            })
        })
        .map_err(OpError::io)?;
    if retired {
        return Err(OpError::new(
            "group_bridge_retired",
            "This historical message used manual Group Bridge. Start a new conversation through CCCC Connect.",
        ));
    }
    Ok(())
}

pub(super) const REQUESTER_REMOVED_REASON: &str = "requester_removed";

fn reply_request_cancel(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let source_event_id = required_arg(request, "source_event_id")?;
    let source = find_event(home, &group.group_id, &source_event_id)?;
    let source_message_mode = source
        .data
        .get("dst_message_mode")
        .or_else(|| source.data.get("message_mode"))
        .and_then(Value::as_str);
    if source.kind != "chat.message" || source_message_mode != Some("request_reply") {
        return Err(OpError::new(
            "invalid_source_event",
            "source_event_id must identify a request_reply message",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if by != "user" && by != source.by {
        return Err(OpError::new(
            "permission_denied",
            "only the source sender or user may cancel a reply request",
        ));
    }
    if source.data.contains_key("connect_message") {
        return super::connect_cancellation::accept(home, request, &group, &source, &by);
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    if let Some(existing) = super::message_idempotency::find_cancellation(&path, &source_event_id)
        .map_err(OpError::io)?
    {
        return object(json!({
            "event":existing,"duplicate":true,"propagation":cancellation::propagate(home, &source, &existing)
        }));
    }
    let event =
        append_local_reply_request_cancel(home, &group.group_id, &source_event_id, &by, None)?;
    object(json!({"event":event,"propagation":cancellation::propagate(home, &source, &event)}))
}

/// Append a local cancellation once the caller has checked authority and duplicates.
pub(super) fn append_local_reply_request_cancel(
    home: &HomeLayout,
    group_id: &str,
    source_event_id: &str,
    by: &str,
    removed_actor_id: Option<&str>,
) -> Result<Event, OpError> {
    let mut data = Map::new();
    data.insert("source_event_id".into(), json!(source_event_id));
    if let Some(actor_id) = removed_actor_id {
        data.insert("reason".into(), json!(REQUESTER_REMOVED_REASON));
        data.insert("actor_id".into(), json!(actor_id));
    }
    append(home, group_id, "chat.reply_request.cancelled", by, data)
}

fn message_deliver(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let mut group = load(home, request)?;
    let source_event_id = required_arg(request, "source_event_id")?;
    let source = find_event(home, &group.group_id, &source_event_id)?;
    if source.kind != "chat.message" {
        return Err(OpError::new(
            "invalid_source_event",
            "source_event_id must identify a chat.message",
        ));
    }
    if !matches!(
        source.data.get("message_mode").and_then(Value::as_str),
        Some("send" | "request_reply" | "mail")
    ) {
        return Err(OpError::new(
            "legacy_message",
            "historical messages without message_mode cannot be delivered",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if by != "user" && by != source.by {
        return Err(OpError::new(
            "permission_denied",
            "only the source sender or user may request delivery",
        ));
    }
    let actor_ids = request
        .args
        .get("actor_ids")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| OpError::new("invalid_actor_ids", "actor_ids must be a non-empty array"))?;
    let force_ambiguous = request
        .args
        .get("force_ambiguous")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ledger_path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let (source_position, generations) =
        cccc_core::ledger::inspect_status(&ledger_path, |_events, positions, generations| {
            positions
                .get(&source.id)
                .copied()
                .map(|pos| (pos, generations.clone()))
        })
        .map_err(OpError::io)?
        .ok_or_else(|| OpError::new("event_not_found", "source event is not in the ledger"))?;
    let mut requested = Vec::new();
    for value in actor_ids {
        let actor_id = value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| OpError::new("invalid_actor_ids", "actor_ids must contain strings"))?;
        if requested
            .iter()
            .any(|existing: &cccc_contracts::Actor| existing.id == actor_id)
        {
            continue;
        }
        let actor = group
            .actors
            .iter()
            .find(|actor| actor.id == actor_id)
            .ok_or_else(|| OpError::new("unknown_actor", format!("unknown actor: {actor_id}")))?;
        if let Some(retired) =
            super::actor_runtime::retirement(home, &group.group_id, actor).map_err(OpError::io)?
        {
            let mut error = OpError::from(retired);
            error.details.insert("actor_id".into(), json!(actor_id));
            return Err(error);
        }
        if !actor.enabled {
            let mut error =
                OpError::new("delivery_blocked", format!("actor is stopped: {actor_id}"));
            error.details.insert("actor_id".into(), json!(actor_id));
            error
                .details
                .insert("reason".into(), json!("actor_disabled"));
            return Err(error);
        }
        if generations
            .get(actor_id)
            .is_some_and(|generation| *generation > source_position)
            || !cccc_core::inbox::is_for_actor(&group, &source, actor_id)
        {
            return Err(OpError::new(
                "event_not_for_actor",
                format!("event is not addressed to actor: {actor_id}"),
            ));
        }
        requested.push(actor.clone());
    }
    let actor_ids = requested
        .iter()
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    let delivery_claims = requested
        .iter()
        .map(|actor| {
            actor_delivery::delivery_transport(home, &group, actor)
                .map(|transport| (actor, transport))
                .map_err(OpError::io)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let targets = actor_delivery::reserve_explicit_deliveries(&group, &source, &delivery_claims)?;
    let (claimed, states) = crate::ops::runtime_delivery::claim_deliveries(
        home,
        &group,
        &delivery_claims,
        &source_event_id,
        force_ambiguous,
    )?;
    if !claimed {
        let (actor_id, state) = actor_ids
            .iter()
            .find_map(|actor_id| {
                let state = states.get(actor_id)?;
                (matches!(state.as_str(), "claimed" | "accepted")
                    || (state == "ambiguous" && !force_ambiguous))
                    .then_some((actor_id.as_str(), state.as_str()))
            })
            .unwrap_or((&actor_ids[0], "claimed"));
        let mut error = match state {
            "accepted" => OpError::new(
                "already_delivered",
                format!("message was already accepted for actor: {actor_id}"),
            ),
            "ambiguous" => OpError::new(
                "delivery_ambiguous",
                format!("delivery may already have occurred for actor: {actor_id}"),
            ),
            _ => OpError::new(
                "delivery_in_progress",
                format!("delivery is already in progress for actor: {actor_id}"),
            ),
        };
        error.details.insert("actor_id".into(), json!(actor_id));
        if state == "ambiguous" {
            error
                .details
                .insert("force_ambiguous_required".into(), json!(true));
        }
        return Err(error);
    }
    group = match message_wake::activate_message_targets(home, group, &actor_ids) {
        Ok(group) => group,
        Err(error) => {
            let reason = format!("group resume failed: {}", error.message);
            let mut settlement_error = None;
            for (actor, transport) in &delivery_claims {
                if let Err(settle_error) = crate::ops::runtime_delivery::append_state(
                    home,
                    &source.group_id,
                    &actor.id,
                    &actor.created_at,
                    &source_event_id,
                    transport,
                    crate::ops::runtime_delivery::DeliveryOutcome::Failed(&reason),
                ) {
                    settlement_error.get_or_insert(settle_error);
                }
            }
            return Err(settlement_error.unwrap_or(error));
        }
    };
    actor_delivery::dispatch_preclaimed(home, &group, &source, targets);
    object(json!({
        "event": source,
        "actor_ids": actor_ids,
        "delivery_state": "claimed",
    }))
}

fn recipient_tokens(args: &Map<String, Value>) -> Vec<String> {
    args.get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn default_reply_recipients(group: &GroupDoc, by: &str, target: &Event) -> Vec<String> {
    if follows_chet_answer(group, by, target) {
        return if by == "user" {
            recipient_tokens(&target.data)
        } else {
            vec!["user".into()]
        };
    }
    let original_by = target.by.trim();
    if !original_by.is_empty() && original_by != by {
        return vec![if original_by == "@user" {
            "user".into()
        } else {
            original_by.into()
        }];
    }
    let original_to = recipient_tokens(&target.data);
    if !original_to.is_empty() {
        return original_to;
    }
    vec![super::messaging_recipients::default_recipient(group).into()]
}

fn follows_chet_answer(group: &GroupDoc, by: &str, target: &Event) -> bool {
    cccc_core::user_requests::is_chet_answer(target)
        && (by == "user" || cccc_core::actors::find(group, by).is_some())
}

/// The scope `message_validation` verified for a message, if any.
fn message_scope(kind: &str, data: &Map<String, Value>) -> String {
    data.get("scope_key")
        .and_then(Value::as_str)
        .filter(|_| kind == "chat.message")
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn append(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    data: Map<String, Value>,
) -> Result<Event, OpError> {
    append_in_scope(home, group_id, kind, by, data, String::new(), false)
}

fn append_in_scope(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    mut data: Map<String, Value>,
    scope_key: String,
    chet_answer: bool,
) -> Result<Event, OpError> {
    let origin = data.remove(cccc_core::voice_notifications::ORIGIN_ARG);
    reject_host_provenance(&data)?;
    if kind == "chat.message" && by == cccc_core::actors::CHET_SERVICE_PRINCIPAL && origin.is_none()
    {
        return Err(OpError::new("permission_denied", "Chet origin is required"));
    }
    let mut event = Event::new(kind, group_id);
    event.by = by.into();
    event.scope_key = scope_key;
    event.data = data;
    if let Some(origin) = origin {
        let token = origin
            .as_str()
            .ok_or_else(|| OpError::new("invalid_voice_origin", "invalid Voice origin"))?;
        // Source copies never establish a second request or notification.
        if !event.data.contains_key("dst_group_id") {
            if event.by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
                cccc_core::voice_notifications::require_active_origin(home, token)
                    .map_err(OpError::io)?;
                let group = store(home)?.load(group_id).map_err(OpError::io)?;
                let generation = cccc_core::connect_groups::generation(&group);
                if generation == "legacy:" {
                    return Err(OpError::new(
                        "invalid_group",
                        "Cannot determine this Group's generation",
                    ));
                }
                event.data.insert(
                    cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD.into(),
                    json!(generation),
                );
                if chet_answer {
                    event.data.insert(
                        cccc_core::user_requests::CHET_ANSWER_FOR_FIELD.into(),
                        json!("user"),
                    );
                } else {
                    // The recording lease approximates call-time handoffs.
                    // Only ordinary replies may register Voice work here.
                    let voice_active = match cccc_core::voice_recording_lease::current(home) {
                        Ok(lease) => {
                            lease["capture_mode"] == "codex_voice"
                                && lease["dispatch_target"] == "codex_voice"
                        }
                        Err(error) => {
                            tracing::warn!(
                                code = error.code,
                                "Voice handoff tracking is unavailable"
                            );
                            false
                        }
                    };
                    if voice_active {
                        cccc_core::voice_notifications::register_request(home, token, &event)
                            .map_err(OpError::io)?;
                    }
                }
            } else {
                cccc_core::voice_notifications::register_request(home, token, &event)
                    .map_err(OpError::io)?;
            }
        }
    }
    cccc_core::ledger::append(
        &store(home)?.ledger_path(group_id).map_err(OpError::io)?,
        &event,
    )
    .map_err(OpError::io)?;
    Ok(event)
}

/// Fails a message write whose request carries a top-level key its operation
/// does not accept. It runs before the handler, so the request has no effect.
/// Internal producers call the handlers directly and are not checked.
pub(super) fn accept_arguments(
    request: &DaemonRequest,
    operation: MessageWrite,
) -> Result<(), OpError> {
    reject_unknown(message_args::unknown(operation, request.args.keys()))
}

/// A preflight that names no operation, or an unknown one, is reported by the
/// preflight itself.
fn accept_upload_arguments(request: &DaemonRequest) -> Result<(), OpError> {
    match request
        .args
        .get("operation")
        .and_then(Value::as_str)
        .and_then(MessageWrite::for_upload)
    {
        Some(operation) => reject_unknown(message_args::unknown_for_upload(
            operation,
            request.args.keys(),
        )),
        None => Ok(()),
    }
}

fn reject_unknown(unknown: Vec<&str>) -> Result<(), OpError> {
    if unknown.is_empty() {
        return Ok(());
    }
    let mut error = OpError::new(
        message_args::UNKNOWN_ARGUMENTS,
        format!(
            "unknown argument(s): {}; this attempt made no new changes",
            unknown.join(", ")
        ),
    );
    error.details.insert("unknown".into(), json!(unknown));
    error
        .details
        .insert("new_side_effects".into(), Value::Bool(false));
    Err(error)
}

/// Only a host-owned writer may add provenance attestations.
pub(super) fn reject_host_provenance(data: &Map<String, Value>) -> Result<(), OpError> {
    if data.contains_key(cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD)
        || data.contains_key(cccc_core::user_requests::CHET_ANSWER_FOR_FIELD)
    {
        return Err(OpError::new(
            "invalid_args",
            "Chet author provenance is host-owned",
        ));
    }
    if data.contains_key(cccc_contracts::codex_voice::relay::ORIGIN_FIELD) {
        return Err(OpError::new("invalid_args", "Message origin is host-owned"));
    }
    Ok(())
}

pub(super) fn load(home: &HomeLayout, request: &DaemonRequest) -> Result<GroupDoc, OpError> {
    let group_id = required_arg(request, "group_id")?;
    store(home)?
        .load(&group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

pub(super) fn find_event(
    home: &HomeLayout,
    group_id: &str,
    event_id: &str,
) -> Result<Event, OpError> {
    cccc_core::ledger::find_event(
        &store(home)?.ledger_path(group_id).map_err(OpError::io)?,
        event_id,
    )
    .map_err(OpError::io)?
    .ok_or_else(|| OpError::new("event_not_found", format!("event not found: {event_id}")))
}
