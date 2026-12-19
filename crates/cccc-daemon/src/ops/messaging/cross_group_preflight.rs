use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};

/// Mirrors send_cross_group's checks so uploads are refused before any file
/// is stored. Attachment bytes are verified again when the message is sent.
pub(super) fn upload(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    check(home, request, true)
}

/// The same checks for a reply already routed to its origin Group, whose
/// `reply_to` names the origin's parent and is not resolved again.
pub(super) fn upload_routed_reply(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    check(home, request, false)
}

fn check(home: &HomeLayout, request: &DaemonRequest, direct: bool) -> OpResult {
    let source = super::load(home, request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    cccc_core::permissions::require_group_member(&source, &by)
        .map_err(|error| OpError::new("permission_denied", error.to_string()))?;
    let destination_id = required_arg(request, "dst_group_id")?;
    if let Some(event) = crate::ops::message_idempotency::find(
        home,
        &source.group_id,
        "chat.message",
        &by,
        &request.args,
    )
    .map_err(crate::ops::message_idempotency::not_checked)?
    {
        super::reject_other_destination(&event, &destination_id)?;
        if direct {
            super::reject_changed_parent(home, &event, request)?;
        }
        // A delivered message replays its result. One interrupted after the
        // source entry is ready, so the commit completes the destination copy.
        if let Some(delivered) =
            crate::ops::message_idempotency::find_relay(home, &destination_id, &event.id)
                .map_err(crate::ops::message_idempotency::copy_unconfirmed)?
        {
            return object(json!({
                "ready":false,
                "duplicate":true,
                "result":{
                    "source_event":event,"event":delivered,"src_event":event,
                    "dst_event":delivered,"transport":"local","duplicate":true
                }
            }));
        }
        super::reject_chet_cross_group(home, request, &by)?;
        return pending_relay(home, &source.group_id, &event, &destination_id);
    }
    super::reject_chet_cross_group(home, request, &by)?;
    let destination = store(home)?
        .load(&destination_id)
        .map_err(OpError::not_found)?;
    let mut data = super::upload_preflight_data(request);
    data.remove("dst_group_id");
    // The send's own step: a reply to this Group's own outbound record is
    // checked against the destination's delivered copy it will reference.
    if direct {
        super::map_own_relay_reply(
            home,
            request,
            &source.group_id,
            &destination.group_id,
            &mut data,
        )?;
    }
    super::message_validation::normalize_cross_group(
        home,
        &source.group_id,
        &destination,
        &mut data,
    )?;
    crate::ops::messaging_recipients::apply_cross_group_recipient(&destination, &mut data)?;
    crate::ops::messaging_recipients::normalize_chat_preflight(
        &destination,
        &format!("{}::{}", source.group_id, by),
        &mut data,
        false,
    )?;
    super::message_validation::check_reply_registrations(
        home,
        &destination,
        data.get("reply_to"),
        data.get("to"),
    )?;
    super::validate_upload_content(request, &data)?;
    object(json!({"ready":true}))
}

/// `send_files` to another Group: admit the scope files, check the route before
/// storing anything, then send through the one cross-group path.
pub(super) fn send_files(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    paths: &[Value],
) -> OpResult {
    let mut forwarded = request.clone();
    forwarded.args.remove("paths");
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    cccc_core::permissions::require_group_member(group, &by)
        .map_err(|error| OpError::new("permission_denied", error.to_string()))?;
    if crate::ops::message_idempotency::find(
        home,
        &group.group_id,
        "chat.message",
        &by,
        &request.args,
    )
    .map_err(crate::ops::message_idempotency::not_checked)?
    .is_some()
    {
        // An accepted send replays, or completes a partial relay, from its
        // record; the scope files are not read again.
        return super::send_cross_group(home, &forwarded);
    }
    let mut check = forwarded.clone();
    // File paths belong to the source scope, not the receiving message scope.
    check.args.remove("path");
    check.args.insert("has_attachments".into(), json!(true));
    upload(home, &check)?;
    let files = super::files::read(group, &by, paths, super::cross_group_attachments::MAX_BYTES)?;
    files.apply(home, group, &mut forwarded.args)?;
    // The source scope root means nothing in the destination Group.
    forwarded.args.remove("path");
    super::send_cross_group(home, &forwarded)
}

/// Preflight for a client_id already accepted as a local cross-group reply,
/// matching the reply op: a changed parent conflicts, a delivered reply replays
/// its result, and one missing its far copy is left for the commit to complete.
pub(super) fn accepted_reply(
    home: &HomeLayout,
    group_id: &str,
    event: &Event,
    reply_to: &str,
) -> Option<OpResult> {
    if event.data.contains_key("connect_message") {
        return None;
    }
    let destination = event.data.get("dst_group_id").and_then(Value::as_str)?;
    if event.data.get("reply_to").and_then(Value::as_str) != Some(reply_to) {
        return Some(Err(OpError::new(
            "idempotency_conflict",
            "client_id was already accepted for a different reply target",
        )));
    }
    Some(
        match crate::ops::message_idempotency::find_relay(home, destination, &event.id) {
            Err(error) => Err(crate::ops::message_idempotency::copy_unconfirmed(error)),
            Ok(Some(delivered)) => object(json!({
                "ready":false,
                "duplicate":true,
                "result":{
                    "event":event,"message_mode":event.data.get("dst_message_mode"),
                    "source_event":event,"src_event":event,"dst_event":delivered,
                    "transport":"local","duplicate":true
                }
            })),
            Ok(None) => pending_relay(home, group_id, event, destination),
        },
    )
}

fn pending_relay(
    home: &HomeLayout,
    source_group_id: &str,
    event: &Event,
    destination: &str,
) -> OpResult {
    let group = store(home)?.load(destination).map_err(OpError::not_found)?;
    super::message_validation::check_pending_relay(home, source_group_id, &group, event)?;
    // The commit resolves these stored IDs again; an accepted relay names them.
    super::message_validation::check_reply_registrations(
        home,
        &group,
        event.data.get("dst_reply_to"),
        event.data.get("dst_to"),
    )?;
    object(json!({"ready":true}))
}
