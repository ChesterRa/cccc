//! Daemon side of follow-up sequences: validation on send, release of due
//! parts after appends and on the automation tick, wake suppression for
//! intermediate replies, and one stall notice per overdue part.
//!
//! Unreleased parts are not events: they live in part 1's `follow_ups` data
//! and are appended as ordinary chat messages only when released. See
//! `cccc_core::follow_ups` for the ledger projection that decides release.

use std::collections::HashSet;

use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, HomeLayout};
use chrono::Utc;
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, store};
use crate::ops::actor_delivery;

/// Host-written marker on an intermediate reply: the actor not to wake for it.
/// Always stripped from caller data before the daemon decides it applies.
const SUPPRESS_WAKE_FOR: &str = "_cccc_follow_up_suppress_wake_for";

fn recipients_of(data: &Map<String, Value>) -> Vec<String> {
    data.get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Validate and normalize a send's follow-up parts, after recipients have
/// been resolved to concrete actor ids. Only part 1 carries `follow_ups`;
/// caller-supplied release markers are dropped, since releases are appended
/// by the daemon alone.
pub(super) fn prepare(data: &mut Map<String, Value>) -> Result<(), OpError> {
    data.remove(SUPPRESS_WAKE_FOR);
    data.remove("follow_up_of");
    data.remove("part");
    let Some(raw) = data.get("follow_ups").filter(|value| !value.is_null()) else {
        data.remove("follow_up_final_mode");
        return Ok(());
    };
    let parts = cccc_contracts::follow_ups::parse(Some(raw))
        .map_err(|error| OpError::new("invalid_follow_ups", error))?;
    let to = recipients_of(data);
    let dst = data.get("dst_group_id").and_then(Value::as_str);
    cccc_contracts::follow_ups::check_recipients(&to, dst)
        .map_err(|error| OpError::new("invalid_follow_ups", error))?;
    let normalized = serde_json::to_value(&parts)
        .map_err(|error| OpError::new("invalid_follow_ups", error.to_string()))?;
    data.insert("follow_ups".into(), normalized);
    // The reply obligation belongs to the final part only: part 1 travels as
    // an ordinary send, and a mail sequence's final part stays mail.
    match data.get("message_mode").and_then(Value::as_str) {
        Some("request_reply") => {
            data.insert("follow_up_final_mode".into(), json!("request_reply"));
            data.insert("message_mode".into(), json!("send"));
        }
        Some("mail") => {
            data.insert("follow_up_final_mode".into(), json!("mail"));
        }
        _ => {
            data.remove("follow_up_final_mode");
        }
    }
    Ok(())
}

fn is_part(event: &Event) -> bool {
    event.kind == "chat.message"
        && (event.data.get("follow_ups").is_some_and(Value::is_array)
            || event.data.contains_key("follow_up_of"))
}

fn read_events(home: &HomeLayout, group_id: &str) -> Option<Vec<Event>> {
    let path = store(home).ok()?.ledger_path(group_id).ok()?;
    cccc_core::ledger::read_all(&path).ok()
}

/// Messages the recipient has demonstrably received: a reply to a part proves
/// its delivery, and the inbox delivery records cover replies made out of
/// band (read receipts without a threaded reply).
fn delivered_ids(home: &HomeLayout, group: &GroupDoc, events: &[Event]) -> HashSet<String> {
    let mut delivered = HashSet::new();
    for event in events {
        if event.kind == "chat.message"
            && let Some(parent) = event.data.get("reply_to").and_then(Value::as_str)
        {
            delivered.insert(parent.to_owned());
        }
    }
    for event in events.iter().filter(|event| is_part(event)) {
        let Some(recipient) = recipients_of(&event.data).into_iter().next() else {
            continue;
        };
        let named = std::slice::from_ref(&recipient);
        let Ok(states) = cccc_core::inbox::delivery_states(home, group, named, &event.id) else {
            continue;
        };
        if states
            .get(&recipient)
            .is_some_and(|(state, _)| matches!(state.as_str(), "accepted" | "claimed"))
        {
            delivered.insert(event.id.clone());
        }
    }
    delivered
}

fn contains(reply: &str, needle: &str) -> bool {
    reply.to_lowercase().contains(&needle.to_lowercase())
}

/// The sequence sender whose wake a reply suppresses, if the reply answers a
/// non-final part without stopping the sequence. Replies to the final part,
/// replies matching the next part's `stop_if`, and replies by anyone but the
/// sequence recipient wake normally.
fn intermediate_sender(
    events: &[Event],
    parent_id: &str,
    by: &str,
    reply_text: &str,
) -> Option<String> {
    let parent = events
        .iter()
        .find(|event| event.id == parent_id && is_part(event))?;
    let (sequence_id, part) = match parent.data.get("follow_up_of").and_then(Value::as_str) {
        Some(sequence) => (
            sequence.to_owned(),
            parent.data.get("part").and_then(Value::as_u64)?,
        ),
        None => (parent.id.clone(), 1),
    };
    let start = events.iter().find(|event| event.id == sequence_id)?;
    if recipients_of(&start.data).first().map(String::as_str) != Some(by) {
        return None;
    }
    let later = start.data.get("follow_ups")?.as_array()?;
    let total = u64::try_from(later.len()).ok()? + 1;
    if part >= total {
        return None;
    }
    let part_ids: HashSet<&str> = events
        .iter()
        .filter(|event| {
            event.id == sequence_id
                || event.data.get("follow_up_of").and_then(Value::as_str)
                    == Some(sequence_id.as_str())
        })
        .map(|event| event.id.as_str())
        .collect();
    if events.iter().any(|event| {
        event.kind == "chat.reply_request.cancelled"
            && event
                .data
                .get("source_event_id")
                .and_then(Value::as_str)
                .is_some_and(|id| part_ids.contains(id))
    }) {
        return None;
    }
    let next = later.get(usize::try_from(part - 1).ok()?)?;
    let next: cccc_contracts::follow_ups::FollowUpPart =
        serde_json::from_value(next.clone()).ok()?;
    if next
        .stop_if
        .as_deref()
        .is_some_and(|needle| contains(reply_text, needle))
    {
        return None;
    }
    Some(start.by.clone())
}

/// Stamp an intermediate reply before it is appended, so every delivery
/// path (live dispatch and the unread refill alike) skips exactly one wake:
/// the sequence sender's. The reply stays visible in history and Inbox.
pub(super) fn mark_intermediate_reply(
    home: &HomeLayout,
    group_id: &str,
    by: &str,
    data: &mut Map<String, Value>,
) {
    let Some(parent) = data
        .get("reply_to")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    // Cheap gate through the ledger index: most replies name no part at all.
    let Ok(path) = store(home).and_then(|store| store.ledger_path(group_id).map_err(OpError::io))
    else {
        return;
    };
    if !cccc_core::ledger::find_event(&path, &parent)
        .ok()
        .flatten()
        .is_some_and(|event| is_part(&event))
    {
        return;
    }
    let Some(events) = read_events(home, group_id) else {
        return;
    };
    let text = data.get("text").and_then(Value::as_str).unwrap_or("");
    if let Some(sender) = intermediate_sender(&events, &parent, by, text)
        && sender != by
    {
        data.insert(SUPPRESS_WAKE_FOR.into(), json!(sender));
    }
}

/// Whether automatic delivery of this event must not wake `actor_id`.
pub(crate) fn suppresses_wake_for(event: &Event, actor_id: &str) -> bool {
    event.data.get(SUPPRESS_WAKE_FOR).and_then(Value::as_str) == Some(actor_id)
}

/// Whether the wake of at least one addressed recipient is suppressed, for
/// fan-out paths that notify every recipient at once (idle Mail notices).
pub(super) fn suppresses_recipient_wake(event: &Event) -> bool {
    recipients_of(&event.data)
        .iter()
        .any(|recipient| suppresses_wake_for(event, recipient))
}

fn append_release(
    home: &HomeLayout,
    group: &GroupDoc,
    release: &cccc_core::follow_ups::Release,
    scope_key: String,
) -> Result<(), OpError> {
    let client_id = format!("follow-up:{}:{}", release.sequence_id, release.part);
    let mut probe = Map::new();
    probe.insert("client_id".into(), json!(client_id));
    if super::super::message_idempotency::find(
        home,
        &group.group_id,
        "chat.message",
        &release.by,
        &probe,
    )
    .is_some()
    {
        return Ok(());
    }
    let mode = serde_json::to_value(release.message_mode).unwrap_or_else(|_| json!("send"));
    let mut data = Map::new();
    data.insert("text".into(), json!(release.text));
    data.insert("to".into(), json!([release.to]));
    data.insert("message_mode".into(), mode.clone());
    data.insert("format".into(), json!("plain"));
    data.insert("follow_up_of".into(), json!(release.sequence_id));
    data.insert("part".into(), json!(release.part));
    data.insert("client_id".into(), json!(client_id));
    super::super::message_metadata::add_sender_snapshot(group, &release.by, &mut data);
    let event = super::append_in_scope(
        home,
        &group.group_id,
        "chat.message",
        &release.by,
        data,
        scope_key,
        false,
    )?;
    if mode.as_str() == Some("mail") {
        super::super::automation_runtime::notify_idle_mail_recipients(home, group, &event);
    } else {
        let _ = actor_delivery::dispatch(home, group, &event);
    }
    Ok(())
}

/// Append every part the projection says is due. Called after chat appends
/// and on the automation tick, so a restart releases at most once: released
/// parts are ledger events the next projection already accounts for, and
/// each release carries a deterministic idempotency key as a second fence.
pub(crate) fn release_due(home: &HomeLayout, group: &GroupDoc) {
    let Some(events) = read_events(home, &group.group_id) else {
        return;
    };
    if !events.iter().any(is_part) {
        return;
    }
    let projection = cccc_core::follow_ups::FollowUps::from_events(&events);
    let delivered = delivered_ids(home, group, &events);
    for release in projection.next_release(&delivered) {
        // Released parts stay in part 1's scope, like any later message the
        // sender would have sent in this Group.
        let scope_key = events
            .iter()
            .find(|event| event.id == release.sequence_id)
            .map(|start| start.scope_key.clone())
            .unwrap_or_default();
        if let Err(error) = append_release(home, group, &release, scope_key) {
            tracing::warn!(
                message = %error.message,
                sequence_id = %release.sequence_id,
                part = release.part,
                "follow-up release failed"
            );
        }
    }
}

fn wake_stalled(home: &HomeLayout, group: &GroupDoc, events: &[Event]) {
    let projection = cccc_core::follow_ups::FollowUps::from_events(events);
    for stall in projection.stalled(Utc::now()) {
        let key = format!("{}:{}", stall.sequence_id, stall.waiting_on_part);
        if events.iter().any(|event| {
            event.kind == "system.notify"
                && event.data.get("follow_up_stall").and_then(Value::as_str) == Some(key.as_str())
        }) {
            continue;
        }
        let total = events
            .iter()
            .find(|event| event.id == stall.sequence_id)
            .and_then(|start| start.data.get("follow_ups"))
            .and_then(Value::as_array)
            .map(|later| later.len() + 1)
            .unwrap_or(stall.waiting_on_part as usize);
        let mut args = Map::new();
        args.insert("group_id".into(), json!(group.group_id));
        args.insert("by".into(), json!("system"));
        args.insert("kind".into(), json!("follow_up_stalled"));
        args.insert("title".into(), json!("Follow-up sequence stalled"));
        args.insert(
            "text".into(),
            json!(format!(
                "Follow-up sequence stalled at part {}/{total}: no reply within its timeout.",
                stall.waiting_on_part
            )),
        );
        args.insert("target_actor_id".into(), json!(stall.sender));
        args.insert("related_event_id".into(), json!(stall.sequence_id));
        args.insert("follow_up_stall".into(), json!(key));
        let request = DaemonRequest {
            v: 1,
            op: "system_notify".into(),
            args,
        };
        if let Err(error) = super::send(home, &request, "system.notify") {
            tracing::warn!(
                message = %error.message,
                sequence_id = %stall.sequence_id,
                "follow-up stall notice failed"
            );
        }
    }
}

/// One automation pass for a Group: release what became due while its
/// recipients were away, and wake each sender once per overdue part.
pub(crate) fn tick(home: &HomeLayout, group_id: &str) {
    let Some(events) = read_events(home, group_id) else {
        return;
    };
    if !events.iter().any(is_part) {
        return;
    }
    let Ok(group) = store(home)
        .map_err(|_| ())
        .and_then(|store| store.load(group_id).map_err(|_| ()))
    else {
        return;
    };
    release_due(home, &group);
    // Re-read: a release just appended ends the stall it answered.
    if let Some(events) = read_events(home, group_id) {
        wake_stalled(home, &group, &events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(value: Value) -> Map<String, Value> {
        value.as_object().cloned().expect("object")
    }

    fn event(id: &str, by: &str, value: Value) -> Event {
        let mut event = Event::new("chat.message", "g_test");
        event.id = id.into();
        event.by = by.into();
        event.data = data(value);
        event
    }

    fn sequence() -> Vec<Event> {
        vec![
            event(
                "p1",
                "alice",
                json!({"text":"one","to":["bob"],"message_mode":"send",
                       "follow_ups":[{"text":"two","stop_if":"abort"},{"text":"three"}]}),
            ),
            event(
                "p2",
                "alice",
                json!({"text":"two","to":["bob"],"message_mode":"send",
                       "follow_up_of":"p1","part":2}),
            ),
        ]
    }

    #[test]
    fn prepare_normalizes_parts_and_moves_the_obligation_to_the_final_part() {
        let mut send = data(json!({"to":["bob"],"message_mode":"request",
            "follow_ups":["two",{"text":"three","only_if":"ok"}]}));
        send.insert("message_mode".into(), json!("request_reply"));
        prepare(&mut send).expect("prepare");
        assert_eq!(send["message_mode"], json!("send"));
        assert_eq!(send["follow_up_final_mode"], json!("request_reply"));
        assert_eq!(send["follow_ups"][0], json!({"text":"two"}));
        assert_eq!(send["follow_ups"][1]["only_if"], json!("ok"));
    }

    #[test]
    fn prepare_rejects_multi_recipient_and_cross_group_sequences() {
        for value in [
            json!({"to":["bob","carol"],"message_mode":"send","follow_ups":["two"]}),
            json!({"to":["user"],"message_mode":"send","follow_ups":["two"]}),
            json!({"to":["bob"],"message_mode":"send","follow_ups":["two"],
                   "dst_group_id":"g_other"}),
            json!({"to":["bob"],"message_mode":"send","follow_ups":[]}),
        ] {
            assert!(prepare(&mut data(value)).is_err());
        }
    }

    #[test]
    fn prepare_strips_caller_release_markers() {
        let mut send = data(json!({"to":["bob"],"message_mode":"send",
            "follow_up_of":"p1","part":2,"_cccc_follow_up_suppress_wake_for":"alice"}));
        prepare(&mut send).expect("prepare");
        assert!(!send.contains_key("follow_up_of"));
        assert!(!send.contains_key("part"));
        assert!(!send.contains_key(SUPPRESS_WAKE_FOR));
    }

    #[test]
    fn only_non_stopping_replies_to_non_final_parts_suppress_the_sender_wake() {
        let events = sequence();
        // Part 1 of 3, ordinary answer: suppressed for alice.
        assert_eq!(
            intermediate_sender(&events, "p1", "bob", "done").as_deref(),
            Some("alice")
        );
        // stop_if of part 2 matches: alice wakes.
        assert_eq!(
            intermediate_sender(&events, "p1", "bob", "please ABORT"),
            None
        );
        // Part 2 of 3 is still intermediate once released.
        assert_eq!(
            intermediate_sender(&events, "p2", "bob", "done").as_deref(),
            Some("alice")
        );
        // Anyone but the recipient never suppresses.
        assert_eq!(intermediate_sender(&events, "p1", "carol", "done"), None);
        // A reply to the final part wakes normally.
        let mut done = sequence();
        done.push(event(
            "p3",
            "alice",
            json!({"text":"three","to":["bob"],"follow_up_of":"p1","part":3}),
        ));
        assert_eq!(intermediate_sender(&done, "p3", "bob", "done"), None);
    }

    #[test]
    fn a_cancelled_sequence_wakes_normally() {
        let mut events = sequence();
        let mut cancel = Event::new("chat.reply_request.cancelled", "g_test");
        cancel.data = data(json!({"source_event_id":"p2"}));
        events.push(cancel);
        assert_eq!(intermediate_sender(&events, "p1", "bob", "done"), None);
    }

    #[test]
    fn suppression_is_scoped_to_the_sequence_sender() {
        let marked = event(
            "r1",
            "bob",
            json!({"text":"done","to":["alice"],"reply_to":"p1",
                   "_cccc_follow_up_suppress_wake_for":"alice"}),
        );
        assert!(suppresses_wake_for(&marked, "alice"));
        assert!(!suppresses_wake_for(&marked, "bob"));
    }
}
