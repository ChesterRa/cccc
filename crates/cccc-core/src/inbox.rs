use cccc_contracts::{ActorRole, Event};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::ops::ControlFlow;
use std::path::PathBuf;

use crate::actors::{effective_role, find};
use crate::fs::{read_json, with_exclusive_lock, write_json};
use crate::ledger;
use crate::{GroupDoc, GroupStore, HomeLayout};

mod deliveries;
pub use deliveries::delivery_retryable;
mod foreman;
mod notices;
pub(crate) mod projection;

pub use foreman::ForemanTenures;
pub use projection::{DeliveryContext, delivery_context};

const MAIL_CURSOR_SCHEMA: u64 = 1;
const PENDING_READ_SCHEMA: u64 = 1;

#[cfg(test)]
thread_local! {
    static TEST_PENDING_FACT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Debug, Clone, Default)]
struct InboxState {
    cursors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct PendingCursor {
    #[serde(default)]
    event_id: String,
    #[serde(default)]
    ts: String,
    #[serde(default)]
    updated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct PendingRead {
    schema: u64,
    group_id: String,
    actor_id: String,
    expected: PendingCursor,
    target: PendingCursor,
}

#[derive(Debug, Clone)]
pub struct ConsumedInbox {
    pub messages: Vec<Event>,
    pub cursor_event_id: String,
    pub cursor_ts: String,
    pub cursor_updated_at: String,
    pub read_event: Option<Event>,
}

/// Pending pushed/pulled runtime deliveries, without materializing history.
pub fn pending_deliveries(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    limit: usize,
) -> io::Result<Vec<Event>> {
    projection::pending_deliveries(
        home,
        group,
        actor,
        limit,
        deliveries::PendingFilter::AllPending,
        None,
    )
}

/// Sources with no delivery record, or whose latest current-generation delivery
/// ended with a confirmed pre-submission failure (`failed` with `retryable: true`),
/// in ledger order. Accepted, claimed, ambiguous, withdrawn, retry-exhausted,
/// and legacy unflagged failed records are all excluded.
pub fn unclaimed_or_unsubmitted_deliveries(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    range: Option<(&str, &str)>,
    limit: usize,
) -> io::Result<Vec<Event>> {
    projection::pending_deliveries(
        home,
        group,
        actor,
        limit,
        deliveries::PendingFilter::UnclaimedOrUnsubmitted,
        range,
    )
}

/// Whether the actor's delivery of this source failed after using up its
/// automatic retries (`retryable: false`): only an explicit request retries it.
pub fn delivery_retry_closed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    source: &str,
) -> io::Result<bool> {
    projection::delivery_retry_closed(home, group, actor, source)
}

/// Whether the actor's latest current-generation delivery of this source ended
/// before submission (`failed` with `retryable: true`).
pub fn delivery_is_unsubmitted(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    source: &str,
) -> io::Result<bool> {
    projection::delivery_is_unsubmitted(home, group, actor, source)
}

/// Latest delivery state and transport, preserving legacy claim semantics.
pub fn delivery_states(
    home: &HomeLayout,
    group: &GroupDoc,
    actors: &[String],
    source: &str,
) -> io::Result<HashMap<String, (String, String)>> {
    projection::delivery_states(home, group, actors, source)
}

/// Whether a Foreman-only source was closed by another member before this
/// recipient began its own delivery.
pub fn foreman_delivery_closed_elsewhere(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    source: &Event,
) -> io::Result<bool> {
    if !is_foreman_only_delivery(source) {
        return Ok(false);
    }
    projection::foreman_delivery_closed_elsewhere(home, group, actor, &source.id)
}

/// The exact last receipt used to revalidate a delivery after an external read.
pub fn latest_delivery_receipt(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &str,
    source: &str,
) -> io::Result<Option<Event>> {
    projection::latest_delivery_receipt(home, group, actor, source)
}

pub fn list_unread(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    limit: usize,
) -> io::Result<Vec<Event>> {
    let mut unread = list_unread_many(home, group, &[actor_id.to_owned()], limit)?;
    Ok(unread.remove(actor_id).unwrap_or_default())
}

pub fn list_unread_many(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_ids: &[String],
    limit: usize,
) -> io::Result<BTreeMap<String, Vec<Event>>> {
    if actor_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let state = load(home, &group.group_id)?;
    projection::pages(home, group, actor_ids, &state, limit.min(1000))
}

/// Capped actor-list counts without decoding the returned Mail bodies.
pub fn unread_counts(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_ids: &[String],
    limit: usize,
) -> io::Result<BTreeMap<String, usize>> {
    if actor_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    projection::counts(home, group, actor_ids, limit)
}

pub fn consume_unread(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    by: &str,
    limit: usize,
) -> io::Result<ConsumedInbox> {
    let store = GroupStore::new(home.clone())?;
    let cursor_path = path(home, &group.group_id)?;
    let lock_path = cursor_path.with_file_name("read_cursors.json.lock");
    with_exclusive_lock(&lock_path, || {
        recover_pending_locked(home, &group.group_id)?;
        let mut state = load_raw(home, &group.group_id)?;
        let messages =
            projection::pages(home, group, &[actor_id.to_owned()], &state, limit.min(200))?
                .remove(actor_id)
                .unwrap_or_default();

        let Some(boundary) = messages.last() else {
            let (cursor_event_id, cursor_ts, cursor_updated_at) =
                cursor_details(home, &group.group_id, actor_id)?;
            return Ok(ConsumedInbox {
                messages,
                cursor_event_id,
                cursor_ts,
                cursor_updated_at,
                read_event: None,
            });
        };

        let mut read_event = Event::new("mail.read", &group.group_id);
        read_event.by = by.to_owned();
        read_event.data = json!({"actor_id":actor_id,"event_id":boundary.id})
            .as_object()
            .cloned()
            .expect("mail.read data is an object");
        let pending = PendingRead {
            schema: PENDING_READ_SCHEMA,
            group_id: group.group_id.clone(),
            actor_id: actor_id.to_owned(),
            expected: stored_cursor_record(home, &group.group_id, actor_id)?,
            target: PendingCursor {
                event_id: boundary.id.clone(),
                ts: boundary.ts.clone(),
                updated_at: cccc_contracts::utc_now(),
            },
        };
        write_json(&pending_path(home, &group.group_id)?, &pending)?;
        if let Err(append_error) = ledger::append(&store.ledger_path(&group.group_id)?, &read_event)
        {
            return match clear_pending(home, &group.group_id) {
                Ok(()) => Err(append_error),
                Err(cleanup_error) => Err(io::Error::other(format!(
                    "{append_error}; pending Mail read cleanup failed: {cleanup_error}"
                ))),
            };
        }
        state
            .cursors
            .insert(actor_id.to_owned(), boundary.id.clone());
        save(home, &group.group_id, &state, actor_id, &boundary.ts)?;
        let _ = clear_pending(home, &group.group_id);

        let (cursor_event_id, cursor_ts, cursor_updated_at) =
            cursor_details(home, &group.group_id, actor_id)?;
        Ok(ConsumedInbox {
            messages,
            cursor_event_id,
            cursor_ts,
            cursor_updated_at,
            read_event: Some(read_event),
        })
    })
}

/// Payload-free current awaiting state filtered by an inclusive original-Mail
/// timestamp cutoff. This is not historical Inbox reconstruction.
#[derive(Debug, Serialize)]
pub struct OverdueMailSummary {
    pub actor_id: String,
    pub awaiting_count: usize,
    pub overdue_count: usize,
    pub oldest_awaiting_at: Option<String>,
    pub oldest_age_seconds: Option<i64>,
}

impl OverdueMailSummary {
    fn from_timestamps<'a>(
        actor_id: &str,
        timestamps: impl Iterator<Item = &'a str>,
        cutoff: DateTime<Utc>,
        observed_at: DateTime<Utc>,
    ) -> Self {
        let mut result = Self {
            actor_id: actor_id.to_owned(),
            awaiting_count: 0,
            overdue_count: 0,
            oldest_awaiting_at: None,
            oldest_age_seconds: None,
        };
        let mut oldest: Option<DateTime<Utc>> = None;
        let mut unknown_age = false;
        for timestamp in timestamps {
            result.awaiting_count += 1;
            let Ok(created) = DateTime::parse_from_rfc3339(timestamp) else {
                unknown_age = true;
                continue;
            };
            let created = created.with_timezone(&Utc);
            if created > observed_at {
                unknown_age = true;
                continue;
            }
            if created <= cutoff {
                result.overdue_count += 1;
            }
            oldest = Some(oldest.map_or(created, |oldest| oldest.min(created)));
        }
        if !unknown_age && let Some(oldest) = oldest {
            result.oldest_awaiting_at = Some(oldest.to_rfc3339());
            result.oldest_age_seconds = Some((observed_at - oldest).num_seconds());
        }
        result
    }
}

pub fn overdue_summary(
    home: &HomeLayout,
    group: &GroupDoc,
    cutoff: DateTime<Utc>,
) -> io::Result<(DateTime<Utc>, Vec<OverdueMailSummary>)> {
    projection::overdue_summary(home, group, cutoff)
}

pub fn mail_pending_summary(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> io::Result<Option<Value>> {
    pending_summary(home, group, actor_id, projection::Detail::Full)
}

/// A tool only displays unread Mail. It need not reconstruct the daemon's
/// reminder and delivery history to count it.
pub fn tool_mail_pending_summary(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> io::Result<Option<Value>> {
    pending_summary(home, group, actor_id, projection::Detail::Mailboxes)
}

fn pending_summary(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    detail: projection::Detail,
) -> io::Result<Option<Value>> {
    let state = load(home, &group.group_id)?;
    let Some((count, oldest_ts)) = projection::pending(home, group, actor_id, &state, detail)?
    else {
        return Ok(None);
    };
    let oldest_age_seconds = DateTime::parse_from_rfc3339(&oldest_ts)
        .map(|created| {
            Utc::now()
                .signed_duration_since(created.with_timezone(&Utc))
                .num_seconds()
                .max(0)
        })
        .unwrap_or(0);
    Ok(Some(json!({
        "count":count,
        "oldest_age_seconds":oldest_age_seconds,
        "action":"cccc_inbox_read()",
    })))
}

pub fn cursor(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<Option<String>> {
    Ok(load_effective(home, group_id)?
        .cursors
        .get(actor_id)
        .cloned())
}

pub fn cursor_details(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> io::Result<(String, String, String)> {
    let event_id = load_effective(home, group_id)?
        .cursors
        .get(actor_id)
        .cloned()
        .unwrap_or_default();
    let stored = stored_cursor_record(home, group_id, actor_id)?;
    if stored.event_id == event_id {
        return Ok((event_id, stored.ts, stored.updated_at));
    }
    if let Some(pending) = load_pending(home, group_id)?
        && pending.actor_id == actor_id
        && pending.target.event_id == event_id
        && pending_has_fact(home, group_id, &pending)?
    {
        return Ok((event_id, pending.target.ts, pending.target.updated_at));
    }
    Ok((event_id, String::new(), String::new()))
}

pub fn cursors(home: &HomeLayout, group_id: &str) -> io::Result<BTreeMap<String, String>> {
    Ok(load_effective(home, group_id)?.cursors)
}

pub fn is_mail_for_actor(group: &GroupDoc, event: &Event, actor_id: &str) -> bool {
    event.kind == "chat.message"
        && event.data.get("message_mode").and_then(Value::as_str) == Some("mail")
        && is_for_actor(group, event, actor_id)
}

/// Only system-authored reminders have special targeting and claim semantics.
pub fn targeted_prompt_kind(event: &Event) -> Option<&str> {
    if event.kind != "system.notify" || event.by != "system" {
        return None;
    }
    event
        .data
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| {
            matches!(
                *kind,
                "mail_notice" | "reply_notice" | crate::automation::reply_sender_notice::KIND
            )
        })
}

/// Internal prompts are delivered and read by their explicit target only.
pub fn is_targeted_prompt(event: &Event) -> bool {
    targeted_prompt_kind(event).is_some()
}

fn direct_notification_target(event: &Event) -> Option<&str> {
    ["target_actor_id", "actor_id"].iter().find_map(|key| {
        event
            .data
            .get(*key)
            .and_then(Value::as_str)
            .filter(|target| !target.is_empty())
    })
}

fn role_delivery_source(event: &Event) -> bool {
    match event.kind.as_str() {
        "chat.message" => event.data.get("message_mode").and_then(Value::as_str) == Some("send"),
        "system.notify" => {
            !is_targeted_prompt(event) && direct_notification_target(event).is_none()
        }
        _ => false,
    }
}

/// Identifies deliveries addressed only to the Foreman role. Explicit
/// notification targets take precedence over the role selectors.
pub fn is_foreman_only_delivery(event: &Event) -> bool {
    role_delivery_source(event)
        && event
            .data
            .get("to")
            .and_then(Value::as_array)
            .is_some_and(|to| {
                !to.is_empty()
                    && to
                        .iter()
                        .all(|recipient| recipient.as_str() == Some("@foreman"))
            })
}

/// A current Peer reached only by the Peer selector would not have been
/// addressed during its Foreman tenure. Mixed role broadcasts cover both roles.
pub fn is_peer_only_delivery(event: &Event, actor: &str) -> bool {
    role_delivery_source(event)
        && event
            .data
            .get("to")
            .and_then(Value::as_array)
            .is_some_and(|to| {
                let mut peers = false;
                for recipient in to.iter().filter_map(Value::as_str) {
                    match recipient {
                        "@peers" => peers = true,
                        "@foreman" | "@all" => return false,
                        id if id == actor => return false,
                        _ => {}
                    }
                }
                peers
            })
}

/// A previous Foreman's outcome that closes automatic delivery for the role.
pub fn foreman_delivery_closed(state: &str, retryable: Option<bool>) -> bool {
    matches!(state, "accepted" | "ambiguous" | "withdrawn")
        || (state == "failed" && retryable == Some(false))
}

pub fn is_for_actor(group: &GroupDoc, event: &Event, actor_id: &str) -> bool {
    if event.by == actor_id
        || !matches!(event.kind.as_str(), "chat.message" | "system.notify")
        || is_targeted_prompt(event)
    {
        return false;
    }
    let to: Vec<_> = event
        .data
        .get("to")
        .and_then(|value| value.as_array())
        .map(|items| items.iter().filter_map(|item| item.as_str()).collect())
        .unwrap_or_default();
    let internal = find(group, actor_id).is_some_and(|actor| actor.internal_kind.is_some());
    if event.kind == "system.notify" {
        if let Some(target) = direct_notification_target(event) {
            return target == actor_id;
        }
        if internal {
            return to.contains(&actor_id);
        }
        if to.is_empty() {
            return true;
        }
    } else if internal {
        return to.contains(&actor_id);
    }
    to.is_empty()
        || to.contains(&actor_id)
        || to.contains(&"@all")
        || (to.contains(&"@peers") && effective_role(group, actor_id) == Some(ActorRole::Peer))
        || (to.contains(&"@foreman") && effective_role(group, actor_id) == Some(ActorRole::Foreman))
}

pub fn actor_generation_positions(events: &[Event]) -> HashMap<String, usize> {
    let mut positions = HashMap::new();
    for (index, event) in events.iter().enumerate() {
        if let Some(actor_id) = actor_add_id(event) {
            positions.insert(actor_id.to_owned(), index);
        }
    }
    positions
}

fn actor_add_id(event: &Event) -> Option<&str> {
    if event.kind != "actor.add" {
        return None;
    }
    event
        .data
        .get("actor")
        .and_then(Value::as_object)
        .and_then(|actor| actor.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|actor_id| !actor_id.is_empty())
}

pub fn actor_generation_contains(
    generations: &HashMap<String, usize>,
    event_positions: &HashMap<String, usize>,
    actor_id: &str,
    event: &Event,
) -> Option<bool> {
    let generation = generations.get(actor_id)?;
    let event_position = event_positions.get(&event.id)?;
    Some(event_position >= generation)
}

fn load_raw(home: &HomeLayout, group_id: &str) -> io::Result<InboxState> {
    let path = path(home, group_id)?;
    let doc = if path.exists() {
        read_json::<Value>(&path)?
    } else {
        Value::Object(Map::new())
    };
    let object = doc
        .as_object()
        .ok_or_else(|| io::Error::other("read cursor document must be an object"))?;
    if object.get("schema").and_then(Value::as_u64) != Some(MAIL_CURSOR_SCHEMA) {
        return Ok(InboxState::default());
    }
    let cursors = object
        .get("cursors")
        .and_then(Value::as_object)
        .ok_or_else(|| io::Error::other("Mail cursor document is missing cursors"))?
        .iter()
        .filter_map(|(actor_id, cursor)| {
            cursor
                .get("event_id")
                .and_then(Value::as_str)
                .filter(|event_id| !event_id.is_empty())
                .map(|event_id| (actor_id.clone(), event_id.to_owned()))
        })
        .collect();
    Ok(InboxState { cursors })
}

fn load(home: &HomeLayout, group_id: &str) -> io::Result<InboxState> {
    let mut state = load_raw(home, group_id)?;
    if let Some(pending) = load_pending(home, group_id)?
        && pending_has_fact(home, group_id, &pending)?
    {
        let current = state
            .cursors
            .get(&pending.actor_id)
            .map(String::as_str)
            .unwrap_or_default();
        if !cursor_covers(home, group_id, current, &pending.target.event_id)? {
            state
                .cursors
                .insert(pending.actor_id, pending.target.event_id);
        }
    }
    Ok(state)
}

fn load_pending(home: &HomeLayout, group_id: &str) -> io::Result<Option<PendingRead>> {
    let path = pending_path(home, group_id)?;
    if !path.exists() {
        return Ok(None);
    }
    let pending = read_json::<PendingRead>(&path)?;
    if pending.schema != PENDING_READ_SCHEMA
        || pending.group_id != group_id
        || pending.actor_id.trim().is_empty()
        || pending.target.event_id.trim().is_empty()
    {
        return Err(io::Error::other("pending Mail read document is invalid"));
    }
    Ok(Some(pending))
}

fn pending_has_fact(home: &HomeLayout, group_id: &str, pending: &PendingRead) -> io::Result<bool> {
    #[cfg(test)]
    TEST_PENDING_FACT_CHECKS.with(|count| count.set(count.get().saturating_add(1)));
    let ledger_path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    let mut found = false;
    ledger::visit_newest_first(&ledger_path, |event| {
        found = event.kind == "mail.read"
            && event.data.get("actor_id").and_then(Value::as_str)
                == Some(pending.actor_id.as_str())
            && event.data.get("event_id").and_then(Value::as_str)
                == Some(pending.target.event_id.as_str());
        if found {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    Ok(found)
}

fn cursor_covers(
    home: &HomeLayout,
    group_id: &str,
    current_event_id: &str,
    target_event_id: &str,
) -> io::Result<bool> {
    if current_event_id == target_event_id {
        return Ok(true);
    }
    if current_event_id.is_empty() {
        return Ok(false);
    }
    let ledger_path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    // Newest-first, the current cursor covers the target only when it is seen
    // before the target is reached.
    let mut seen_current = false;
    let mut covers = false;
    ledger::visit_newest_first(&ledger_path, |event| {
        if event.id == current_event_id {
            seen_current = true;
        }
        if event.id == target_event_id {
            covers = seen_current;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    })?;
    Ok(covers)
}

fn stored_cursor_record(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> io::Result<PendingCursor> {
    let cursor_path = path(home, group_id)?;
    if !cursor_path.exists() {
        return Ok(PendingCursor::default());
    }
    let doc = read_json::<Value>(&cursor_path)?;
    let record = doc
        .get("cursors")
        .and_then(Value::as_object)
        .and_then(|cursors| cursors.get(actor_id))
        .and_then(Value::as_object);
    Ok(PendingCursor {
        event_id: record
            .and_then(|value| value.get("event_id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        ts: record
            .and_then(|value| value.get("ts"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        updated_at: record
            .and_then(|value| value.get("updated_at"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

fn recover_pending_locked(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    let Some(pending) = load_pending(home, group_id)? else {
        return Ok(());
    };
    if !pending_has_fact(home, group_id, &pending)? {
        return clear_pending(home, group_id);
    }
    let mut state = load_raw(home, group_id)?;
    let current = stored_cursor_record(home, group_id, &pending.actor_id)?;
    if cursor_covers(home, group_id, &current.event_id, &pending.target.event_id)? {
        return clear_pending(home, group_id);
    }
    if current.event_id != pending.expected.event_id || current.ts != pending.expected.ts {
        return Err(io::Error::other(
            "pending Mail read cursor changed concurrently",
        ));
    }
    state
        .cursors
        .insert(pending.actor_id.clone(), pending.target.event_id.clone());
    save(
        home,
        group_id,
        &state,
        &pending.actor_id,
        &pending.target.ts,
    )?;
    clear_pending(home, group_id)
}

fn clear_pending(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    match fs::remove_file(pending_path(home, group_id)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn save(
    home: &HomeLayout,
    group_id: &str,
    state: &InboxState,
    updated_actor_id: &str,
    updated_ts: &str,
) -> io::Result<()> {
    let path = path(home, group_id)?;
    let previous = if path.exists() {
        read_json::<Value>(&path)?
            .as_object()
            .cloned()
            .ok_or_else(|| io::Error::other("read cursor document must be an object"))?
            .get("cursors")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    } else {
        Map::new()
    };
    let mut output = Map::new();
    for (actor_id, event_id) in &state.cursors {
        let ts = if actor_id == updated_actor_id {
            updated_ts
        } else {
            previous
                .get(actor_id)
                .and_then(|cursor| cursor.get("ts"))
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        output.insert(
            actor_id.clone(),
            json!({
                "event_id":event_id,
                "ts":ts,
                "updated_at":if actor_id == updated_actor_id {
                    cccc_contracts::utc_now()
                } else {
                    previous
                        .get(actor_id)
                        .and_then(|cursor| cursor.get("updated_at"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                },
            }),
        );
    }
    let ledger_path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    write_json(
        &path,
        &json!({"schema":MAIL_CURSOR_SCHEMA,"cursors":output}),
    )?;
    projection::note_cursor(&ledger_path);
    Ok(())
}

fn load_effective(home: &HomeLayout, group_id: &str) -> io::Result<InboxState> {
    load(home, group_id)
}

fn path(home: &HomeLayout, group_id: &str) -> io::Result<PathBuf> {
    Ok(GroupStore::new(home.clone())?
        .state_dir(group_id)?
        .join("read_cursors.json"))
}

fn pending_path(home: &HomeLayout, group_id: &str) -> io::Result<PathBuf> {
    Ok(path(home, group_id)?.with_file_name("read_cursors.pending.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::Actor;
    use std::sync::{Arc, Barrier};

    #[test]
    fn overdue_summary_keeps_pending_recovery_out_of_warm_polls() {
        // Synthetic recovery controls, separate from the real-daemon IPC tests.
        for committed in [false, true] {
            let temp = tempfile::tempdir().expect("temporary recovery directory");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("recovery home");
            let store = GroupStore::new(home.clone()).expect("recovery group store");
            let mut group = store
                .create("summary recovery", "")
                .expect("recovery group");
            group.actors.push(Actor::new("reader"));
            store.save(&group).expect("save recovery group");
            let ledger_path = store
                .ledger_path(&group.group_id)
                .expect("recovery ledger path");
            let mails = ["01", "02", "03"].map(|second| {
                let mut mail = Event::new("chat.message", &group.group_id);
                mail.ts = format!("2000-01-01T00:00:{second}Z");
                mail.by = "user".into();
                mail.data = json!({"to":["reader"],"message_mode":"mail"})
                    .as_object()
                    .cloned()
                    .expect("recovery Mail data");
                ledger::append(&ledger_path, &mail).expect("append recovery Mail");
                mail
            });
            let cursor_path = path(&home, &group.group_id).expect("durable cursor path");
            write_json(
                &cursor_path,
                &json!({"schema":MAIL_CURSOR_SCHEMA,"cursors":{
                    "reader":{"event_id":mails[0].id,"ts":mails[0].ts,"updated_at":mails[0].ts}
                }}),
            )
            .expect("write stale durable cursor");
            if committed {
                let mut read = Event::new("mail.read", &group.group_id);
                read.by = "reader".into();
                read.data = json!({"actor_id":"reader","event_id":mails[1].id})
                    .as_object()
                    .cloned()
                    .expect("committed read data");
                ledger::append(&ledger_path, &read).expect("append committed read");
            }
            let pending = PendingRead {
                schema: PENDING_READ_SCHEMA,
                group_id: group.group_id.clone(),
                actor_id: "reader".into(),
                expected: PendingCursor {
                    event_id: mails[0].id.clone(),
                    ..PendingCursor::default()
                },
                target: PendingCursor {
                    event_id: mails[1].id.clone(),
                    ts: mails[1].ts.clone(),
                    updated_at: mails[1].ts.clone(),
                },
            };
            let marker_path = pending_path(&home, &group.group_id).expect("pending marker path");
            write_json(&marker_path, &pending).expect("write persistent marker");
            let cursor_bytes = fs::read(&cursor_path).expect("saved cursor bytes");
            let marker_bytes = fs::read(&marker_path).expect("saved marker bytes");

            let hint = tool_mail_pending_summary(&home, &group, "reader")
                .expect("tool summary")
                .expect("remaining Mail");
            assert_eq!(hint["count"], if committed { 1 } else { 2 });

            // Upgrade from mailbox-only to full under the same effective cursor.
            list_unread(&home, &group, "reader", 10).expect("warm actor inbox");
            for _ in 0..3 {
                let scans = TEST_PENDING_FACT_CHECKS.with(std::cell::Cell::get);
                let rebuilds = projection::TEST_REBUILDS.with(std::cell::Cell::get);
                let (_, summary) =
                    overdue_summary(&home, &group, Utc::now()).expect("warm summary");
                assert_eq!(summary[0].awaiting_count, if committed { 1 } else { 2 });
                let oldest_at = chrono::DateTime::parse_from_rfc3339(
                    summary[0]
                        .oldest_awaiting_at
                        .as_deref()
                        .expect("oldest awaiting Mail timestamp"),
                )
                .expect("valid summary timestamp");
                let expected_at =
                    chrono::DateTime::parse_from_rfc3339(&mails[if committed { 2 } else { 1 }].ts)
                        .expect("valid Mail fixture timestamp");
                assert_eq!(oldest_at, expected_at);
                assert_eq!(TEST_PENDING_FACT_CHECKS.with(std::cell::Cell::get), scans);
                assert_eq!(
                    projection::TEST_REBUILDS.with(std::cell::Cell::get),
                    rebuilds
                );
                assert_eq!(
                    fs::read(&cursor_path).expect("unchanged cursor"),
                    cursor_bytes
                );
                assert_eq!(
                    fs::read(&marker_path).expect("unchanged marker"),
                    marker_bytes
                );
                // Legacy readers retain recovery semantics without forcing the
                // next summary to rewind and rebuild the shared cache.
                list_unread(&home, &group, "reader", 10).expect("interleaved actor inbox");
                assert_eq!(
                    projection::TEST_REBUILDS.with(std::cell::Cell::get),
                    rebuilds
                );
            }
        }
    }

    #[test]
    fn overdue_timestamp_boundary_and_unknown_ages() {
        // Pure timestamp unit controls, not captured or daemon-produced Mail.
        let cutoff = DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
            .expect("valid timestamp boundary fixture")
            .with_timezone(&Utc);
        let observed = cutoff + chrono::Duration::seconds(60);
        let known = OverdueMailSummary::from_timestamps(
            "reader",
            [
                "2026-01-01T11:59:59.999999Z",
                "2026-01-01T12:00:00Z",
                "2026-01-01T12:00:00.000001Z",
            ]
            .into_iter(),
            cutoff,
            observed,
        );
        assert_eq!(known.awaiting_count, 3);
        assert_eq!(known.overdue_count, 2);
        assert_eq!(known.oldest_age_seconds, Some(60));
        for unknown in ["invalid", "2026-01-01T12:01:00.000001Z"] {
            let summary = OverdueMailSummary::from_timestamps(
                "reader",
                ["2026-01-01T12:00:00Z", unknown].into_iter(),
                cutoff,
                observed,
            );
            assert_eq!(summary.awaiting_count, 2);
            assert_eq!(summary.overdue_count, 1);
            assert!(summary.oldest_awaiting_at.is_none());
            assert!(summary.oldest_age_seconds.is_none());
        }
    }

    #[test]
    fn concurrent_consumers_return_each_message_once() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("inbox consume", "").expect("group");
        group.actors.push(Actor::new("peer1"));
        store.save(&group).expect("save group");

        let mut message = Event::new("chat.message", &group.group_id);
        message.by = "user".into();
        message.data = json!({
            "text":"only once",
            "to":["peer1"],
            "message_mode":"mail",
        })
        .as_object()
        .cloned()
        .expect("message data");
        ledger::append(
            &store.ledger_path(&group.group_id).expect("ledger path"),
            &message,
        )
        .expect("append message");

        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            let home = home.clone();
            let group = group.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                consume_unread(&home, &group, "peer1", "peer1", 50).expect("consume")
            }));
        }
        barrier.wait();
        let results = handles
            .into_iter()
            .map(|handle| handle.join().expect("consumer"))
            .collect::<Vec<_>>();

        assert_eq!(
            results
                .iter()
                .map(|result| result.messages.len())
                .sum::<usize>(),
            1
        );
        assert_eq!(
            results
                .iter()
                .filter(|result| result.read_event.is_some())
                .count(),
            1
        );
        let read_count = ledger::inspect(
            &store.ledger_path(&group.group_id).expect("ledger"),
            |events, _| {
                events
                    .iter()
                    .filter(|event| event.kind == "mail.read")
                    .count()
            },
        )
        .expect("read ledger");
        assert_eq!(read_count, 1);
    }

    #[test]
    fn ledger_committed_pending_read_recovers_without_replaying_mail() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("inbox recovery", "").expect("group");
        group.actors.push(Actor::new("peer1"));
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");

        let mut message = Event::new("chat.message", &group.group_id);
        message.by = "user".into();
        message.data = json!({
            "text":"commit once",
            "to":["peer1"],
            "message_mode":"mail",
        })
        .as_object()
        .cloned()
        .expect("message data");
        ledger::append(&ledger_path, &message).expect("append message");

        let mut read_event = Event::new("mail.read", &group.group_id);
        read_event.by = "peer1".into();
        read_event.data = json!({"actor_id":"peer1","event_id":message.id})
            .as_object()
            .cloned()
            .expect("read data");
        ledger::append(&ledger_path, &read_event).expect("append read");
        let pending = PendingRead {
            schema: PENDING_READ_SCHEMA,
            group_id: group.group_id.clone(),
            actor_id: "peer1".into(),
            expected: PendingCursor::default(),
            target: PendingCursor {
                event_id: message.id.clone(),
                ts: message.ts.clone(),
                updated_at: "2026-08-22T00:00:00Z".into(),
            },
        };
        write_json(
            &pending_path(&home, &group.group_id).expect("pending path"),
            &pending,
        )
        .expect("pending marker");

        assert!(
            list_unread(&home, &group, "peer1", 10)
                .expect("effective unread")
                .is_empty()
        );
        assert_eq!(
            cursor_details(&home, &group.group_id, "peer1").expect("effective cursor"),
            (
                message.id.clone(),
                message.ts.clone(),
                "2026-08-22T00:00:00Z".into()
            )
        );

        let recovered =
            consume_unread(&home, &group, "peer1", "peer1", 10).expect("recover pending read");
        assert!(recovered.messages.is_empty());
        assert!(recovered.read_event.is_none());
        assert_eq!(recovered.cursor_event_id, message.id);
        assert!(
            !pending_path(&home, &group.group_id)
                .expect("pending path")
                .exists()
        );
        let read_count = ledger::inspect(&ledger_path, |events, _| {
            events
                .iter()
                .filter(|event| event.kind == "mail.read")
                .count()
        })
        .expect("read ledger");
        assert_eq!(read_count, 1);
    }

    #[test]
    fn pending_summary_does_not_retain_ledger_index() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("pending summary memory", "").expect("group");
        group.actors.push(Actor::new("peer1"));
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = json!({"text":"later","to":["peer1"],"message_mode":"mail"})
            .as_object()
            .cloned()
            .expect("mail data");
        ledger::append(&ledger_path, &mail).expect("append mail");
        crate::ledger_index::invalidate_path(&ledger_path);

        // Neither the tool hint nor the delivery prompt needs the full ledger index.
        for summary in [tool_mail_pending_summary, mail_pending_summary] {
            let pending = summary(&home, &group, "peer1")
                .expect("pending summary")
                .expect("one unread Mail");
            assert_eq!(pending["count"], 1);
            assert!(!crate::ledger_index::is_cached(&ledger_path));
        }
        let mut ask = Event::new("chat.message", &group.group_id);
        ask.by = "user".into();
        ask.data = json!({"text":"ready?","to":["peer1"],"message_mode":"request_reply"})
            .as_object()
            .expect("question data")
            .clone();
        ledger::append(&ledger_path, &ask).expect("append question");
        let batch = std::slice::from_ref(&ask);
        let context =
            || delivery_context(&home, &group, "peer1", batch).expect("recipient context");
        let builds = projection::TEST_REBUILDS.get();
        assert!(context().closed_replies.is_empty());
        let mut cancel = Event::new("chat.reply_request.cancelled", &group.group_id);
        cancel.by = "user".into();
        cancel.data.insert("source_event_id".into(), json!(ask.id));
        ledger::append(&ledger_path, &cancel).expect("append cancellation");
        let after = context();
        assert!(after.closed_replies.contains(ask.id.as_str()));
        assert_eq!(after.pending_mail, 1);
        assert_eq!(projection::TEST_REBUILDS.get(), builds);
        assert!(!crate::ledger_index::is_cached(&ledger_path));
    }

    #[test]
    fn pending_summary_resolves_lingering_read_marker_without_retaining_ledger_index() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("pending marker memory", "").expect("group");
        group.actors.push(Actor::new("peer1"));
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let append = |kind: &str, by: &str, data: Value| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = by.into();
            event.data = data.as_object().cloned().expect("event data");
            ledger::append(&ledger_path, &event).expect("append");
            event
        };
        let mails = ["one", "two", "three"].map(|text| {
            append(
                "chat.message",
                "user",
                json!({"text":text,"to":["peer1"],"message_mode":"mail"}),
            )
        });
        consume_unread(&home, &group, "peer1", "peer1", 2).expect("consume two");
        // A crash after the ledger fact but before the cursor save leaves the
        // marker behind; every reader resolves it on load.
        let linger = |target: &Event| {
            let pending = PendingRead {
                schema: PENDING_READ_SCHEMA,
                group_id: group.group_id.clone(),
                actor_id: "peer1".into(),
                expected: PendingCursor::default(),
                target: PendingCursor {
                    event_id: target.id.clone(),
                    ts: target.ts.clone(),
                    updated_at: target.ts.clone(),
                },
            };
            write_json(
                &pending_path(&home, &group.group_id).expect("pending path"),
                &pending,
            )
            .expect("pending marker");
        };
        let read_fact = |target: &Event| {
            append(
                "mail.read",
                "peer1",
                json!({"actor_id":"peer1","event_id":target.id}),
            );
        };
        let summary = || {
            crate::ledger_index::invalidate_path(&ledger_path);
            let pending = mail_pending_summary(&home, &group, "peer1").expect("pending summary");
            assert!(!crate::ledger_index::is_cached(&ledger_path));
            pending.map(|pending| pending["count"].clone())
        };

        // A marker behind the stored cursor must not rewind it.
        linger(&mails[0]);
        read_fact(&mails[0]);
        assert_eq!(summary(), Some(json!(1)));

        // A marker without its committed fact is ignored.
        linger(&mails[2]);
        assert_eq!(summary(), Some(json!(1)));

        // A committed marker ahead of the stored cursor advances it.
        read_fact(&mails[2]);
        assert_eq!(summary(), None);
    }

    #[test]
    fn pending_summary_counts_from_later_of_cursor_and_generation_across_segments() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("pending summary bounds", "").expect("group");
        group.actors.push(Actor::new("peer1"));
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let append = |kind: &str, data: Value, ts: Option<&str>| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = "user".into();
            if let Some(ts) = ts {
                event.ts = ts.into();
            }
            event.data = data.as_object().cloned().expect("event data");
            ledger::append(&ledger_path, &event).expect("append");
            event
        };
        let mail = |text: &str| json!({"text":text,"to":["peer1"],"message_mode":"mail"});
        let generation = || json!({"actor":{"id":"peer1"}});
        let summary = || mail_pending_summary(&home, &group, "peer1").expect("pending summary");

        append("chat.message", mail("previous generation"), None);
        append("actor.add", generation(), None);
        append("chat.message", mail("first"), Some("2020-01-01T00:00:00Z"));
        crate::ledger_archive::compact(&home, &group.group_id, "test").expect("compact");
        append("chat.message", mail("second"), None);
        append(
            "chat.message",
            json!({"text":"not mail","to":["peer1"],"message_mode":"send"}),
            None,
        );

        // Generation boundary without a cursor, spanning a rotated segment:
        // the oldest pending item is the one before the rotation.
        let pending = summary().expect("two unread Mail");
        assert_eq!(pending["count"], 2);
        assert!(pending["oldest_age_seconds"].as_i64().expect("age") > 86_400 * 365);

        // Cursor after the generation boundary wins.
        let consumed = consume_unread(&home, &group, "peer1", "peer1", 1).expect("consume");
        assert_eq!(consumed.messages.len(), 1);
        let pending = summary().expect("one unread Mail");
        assert_eq!(pending["count"], 1);
        assert!(pending["oldest_age_seconds"].as_i64().expect("age") < 3_600);

        // A later generation boundary wins over an older cursor.
        append("actor.add", generation(), None);
        assert!(summary().is_none());
        append("chat.message", mail("third"), None);
        assert_eq!(summary().expect("new generation Mail")["count"], 1);
    }

    #[test]
    fn natural_pending_summary_tracks_unread_mail_after_reply_and_push() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("pending summary", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");

        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = json!({
            "text":"read this later",
            "to":["peer1"],
            "message_mode":"mail",
        })
        .as_object()
        .cloned()
        .expect("mail data");
        ledger::append(&ledger_path, &mail).expect("append mail");

        let mut reply = Event::new("chat.message", &group.group_id);
        reply.by = actor.id.clone();
        reply.data = json!({
            "text":"I handled the urgent part",
            "to":["user"],
            "reply_to":mail.id.as_str(),
            "message_mode":"send",
        })
        .as_object()
        .cloned()
        .expect("reply data");
        ledger::append(&ledger_path, &reply).expect("append reply");

        let mut delivery = Event::new("runtime.delivery", &group.group_id);
        delivery.by = "system".into();
        delivery.data = json!({
            "actor_id":"peer1",
            "source_event_id":mail.id.as_str(),
            "delivery_id":"delivery-1",
            "state":"accepted",
            "transport":"test",
        })
        .as_object()
        .cloned()
        .expect("delivery data");
        ledger::append(&ledger_path, &delivery).expect("append delivery");

        let pending = mail_pending_summary(&home, &group, "peer1")
            .expect("pending summary")
            .expect("one unread Mail");
        assert_eq!(pending["count"], 1);

        let consumed = consume_unread(&home, &group, "peer1", "peer1", 10).expect("consume");
        assert_eq!(consumed.messages.len(), 1);
        assert!(
            mail_pending_summary(&home, &group, "peer1")
                .expect("empty summary")
                .is_none()
        );
    }

    #[test]
    fn unclaimed_or_unsubmitted_deliveries_includes_only_unclaimed_and_retryable_failed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("gap delivery filter", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");

        let append = |kind: &str, by: &str, data: Value| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = by.into();
            event.data = data.as_object().cloned().expect("event data");
            ledger::append(&ledger_path, &event).expect("append");
            event
        };
        let send = |text: &str, mode: &str| {
            append(
                "chat.message",
                "user",
                json!({"text":text,"to":["peer1"],"message_mode":mode}),
            )
        };
        let receipt = |source: &str, state: &str, retryable: Option<bool>| {
            let mut data = json!({
                "actor_id":"peer1",
                "source_event_id":source,
                "delivery_id":format!("delivery-{source}"),
                "state":state,
                "transport":"pty",
            });
            if let Some(flag) = retryable {
                data["retryable"] = json!(flag);
            }
            append("runtime.delivery", "system", data);
        };

        // Pre-generation unsubmitted message must be excluded after actor.add.
        let pre_readd = send("before readd", "send");
        receipt(&pre_readd.id, "claimed", None);
        receipt(&pre_readd.id, "failed", Some(true));
        append("actor.add", "user", json!({"actor":{"id":"peer1"}}));

        let unclaimed_send = send("unclaimed", "send");
        let unsubmitted_send = send("unsubmitted", "send");
        receipt(&unsubmitted_send.id, "claimed", None);
        receipt(&unsubmitted_send.id, "failed", Some(true));

        let unclaimed_mail = send("untouched mail", "mail");
        let unsubmitted_mail = send("pushed unsubmitted mail", "mail");
        receipt(&unsubmitted_mail.id, "claimed", None);
        receipt(&unsubmitted_mail.id, "failed", Some(true));

        let accepted = send("accepted", "send");
        receipt(&accepted.id, "claimed", None);
        receipt(&accepted.id, "accepted", None);

        let claimed = send("claimed", "send");
        receipt(&claimed.id, "claimed", None);

        let ambiguous = send("ambiguous", "send");
        receipt(&ambiguous.id, "claimed", None);
        receipt(&ambiguous.id, "ambiguous", None);

        let withdrawn = append(
            "system.notify",
            "system",
            json!({"kind":"mail_notice","target_actor_id":"peer1","title":"mail"}),
        );
        receipt(&withdrawn.id, "claimed", None);
        receipt(&withdrawn.id, "withdrawn", None);

        let exhausted = send("exhausted", "send");
        receipt(&exhausted.id, "claimed", None);
        receipt(&exhausted.id, "failed", Some(false));

        let legacy_failed = send("legacy failed", "send");
        receipt(&legacy_failed.id, "claimed", None);
        receipt(&legacy_failed.id, "failed", None);

        let superseded = send("superseded", "send");
        receipt(&superseded.id, "claimed", None);
        receipt(&superseded.id, "failed", Some(true));
        receipt(&superseded.id, "claimed", None);
        receipt(&superseded.id, "accepted", None);

        let eligible = unclaimed_or_unsubmitted_deliveries(&home, &group, "peer1", None, 20)
            .expect("gap deliveries");
        assert_eq!(
            eligible
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                unclaimed_send.id.as_str(),
                unsubmitted_send.id.as_str(),
                unsubmitted_mail.id.as_str(),
            ]
        );

        for (id, expected) in [
            (&pre_readd.id, false),
            (&unclaimed_send.id, false),
            (&unsubmitted_send.id, true),
            (&unclaimed_mail.id, false),
            (&unsubmitted_mail.id, true),
            (&accepted.id, false),
            (&claimed.id, false),
            (&ambiguous.id, false),
            (&withdrawn.id, false),
            (&exhausted.id, false),
            (&legacy_failed.id, false),
            (&superseded.id, false),
        ] {
            assert_eq!(
                delivery_is_unsubmitted(&home, &group, "peer1", id).expect("is_unsubmitted"),
                expected,
                "source {id}"
            );
        }
    }
}
