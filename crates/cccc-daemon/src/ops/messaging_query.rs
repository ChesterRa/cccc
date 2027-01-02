use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{HomeLayout, context::ContextStore, ledger};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};

pub fn tail(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let kind = kind(request, "all");
    if matches!(kind, Kind::Messages) {
        return Err(OpError::new(
            "invalid_args",
            "kind=messages is supported by ledger_search and ledger_window only",
        ));
    }
    let limit = integer(request, "limit", 50).min(1000);
    if limit == 0 {
        return object(json!({"events":[],"has_more":false,"count":0}));
    }
    let path = ledger_path(home, request)?;
    let (events, has_more) =
        ledger::tail_filtered(&path, limit, kind.filter()).map_err(OpError::io)?;
    result(home, request, Page { events, has_more })
}

pub fn search(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let path = ledger_path(home, request)?;
    let include_task_replies = boolean_filter(request, "include_task_replies")?;
    let mut query = Query {
        kind: kind(request, "all"),
        text: string_arg(request, "q").unwrap_or_default(),
        task_id: task_filter(request)?,
        by: string_arg(request, "by").unwrap_or_default(),
        by_any: sender_ids(request)?,
        has_attachments: boolean_filter(request, "has_attachments")?,
        task_replies: None,
        recipient: recipient(request)?,
        since: timestamp(request, "since_ts")?,
        until: timestamp(request, "until_ts")?,
        before: nonempty(request, "before"),
        after: nonempty(request, "after"),
        limit: integer(request, "limit", 50).clamp(1, 200),
    };
    if include_task_replies
        && (!matches!(query.kind, Kind::Chat)
            || query.task_id.is_none()
            || !query.text.trim().is_empty()
            || !query.by.is_empty()
            || !query.by_any.is_empty()
            || query.has_attachments
            || query.recipient.is_some()
            || query.since.is_some()
            || query.until.is_some())
    {
        return Err(OpError::invalid(
            "include_task_replies requires kind=chat and task_id without other filters",
        ));
    }
    if matches!((query.since, query.until), (Some(since), Some(until)) if since > until) {
        return Err(OpError::new(
            "invalid_args",
            "since_ts must not be later than until_ts",
        ));
    }
    if include_task_replies && let Some(id) = &query.task_id {
        // Release the context lock before inspecting the ledger.
        let group_id = required_arg(request, "group_id")?;
        let instructions = ContextStore::new(home.clone())
            .and_then(|store| store.task_instruction_ids(&group_id, id))
            .map_err(OpError::io)?;
        query.task_replies = Some(TaskReplies {
            group_id,
            instructions,
        });
    }
    let page = ledger::inspect(&path, |events, positions| page(events, positions, query))
        .map_err(OpError::io)??;
    let mut response = result(home, request, page)?;
    if include_task_replies {
        response.insert("include_task_replies".into(), Value::Bool(true));
    }
    Ok(response)
}

pub fn window(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let center_id = required_arg(request, "center")?;
    let path = ledger_path(home, request)?;
    let kind = kind(request, "chat");
    let before_limit = integer(request, "before", 30).min(200);
    let after_limit = integer(request, "after", 30).min(200);
    let (combined, center_index, has_more_before, has_more_after) =
        ledger::inspect(&path, |events, positions| -> Result<_, OpError> {
            let center = positions
                .get(&center_id)
                .and_then(|position| events.get(*position))
                .cloned()
                .ok_or_else(|| {
                    OpError::new("event_not_found", format!("event not found: {center_id}"))
                })?;
            if !matches_kind(&center, kind) {
                return Err(OpError::new(
                    "invalid_center_kind",
                    format!("center event kind must match kind={}", kind.name()),
                ));
            }
            let before = page(
                events,
                positions,
                Query {
                    kind,
                    before: Some(center_id.clone()),
                    limit: before_limit,
                    ..Query::default()
                },
            )?;
            let after = page(
                events,
                positions,
                Query {
                    kind,
                    after: Some(center_id.clone()),
                    limit: after_limit,
                    ..Query::default()
                },
            )?;
            let center_index = before.events.len();
            let mut combined = before.events;
            combined.push(center);
            combined.extend(after.events);
            Ok((combined, center_index, before.has_more, after.has_more))
        })
        .map_err(OpError::io)??;
    let count = combined.len();
    let events = super::messaging_query_status::decorate(home, request, combined)?;
    object(json!({
        "center_id":center_id,
        "center_index":center_index,
        "events":events,
        "has_more_before":has_more_before,
        "has_more_after":has_more_after,
        "count":count,
    }))
}

#[derive(Clone, Copy, Default)]
enum Kind {
    #[default]
    All,
    Chat,
    Notify,
    /// Chat messages and notifications: the events a reader sees in the timeline.
    Messages,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Chat => "chat",
            Self::Notify => "notify",
            Self::Messages => "messages",
        }
    }

    const fn filter(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Chat => Some("chat"),
            Self::Notify => Some("system.notify"),
            // Rejected by `tail` before this is reached.
            Self::Messages => None,
        }
    }
}

struct TaskReplies {
    group_id: String,
    instructions: Vec<String>,
}

#[derive(Default)]
struct Query {
    kind: Kind,
    text: String,
    task_id: Option<String>,
    task_replies: Option<TaskReplies>,
    by: String,
    by_any: HashSet<String>,
    has_attachments: bool,
    recipient: Option<String>,
    since: Option<chrono::DateTime<chrono::FixedOffset>>,
    until: Option<chrono::DateTime<chrono::FixedOffset>>,
    before: Option<String>,
    after: Option<String>,
    limit: usize,
}

struct Page {
    events: Vec<Event>,
    has_more: bool,
}

fn page(
    events: &[Event],
    positions: &HashMap<String, usize>,
    query: Query,
) -> Result<Page, OpError> {
    let start = cursor(events, positions, query.after.as_deref())?
        .map_or(0, |index| index.saturating_add(1));
    let end = cursor(events, positions, query.before.as_deref())?.unwrap_or(events.len());
    let range = start.min(end)..end;
    let mut membership = if let Some(task) = &query.task_replies {
        // Instructions can predate the task number. Seed its visible roots
        // even before 'after', where replies on this page can still reach them.
        let mut known = vec![None; end];
        for id in &task.instructions {
            if let Some(&index) = positions.get(id)
                && index < end
                && events[index].group_id == task.group_id
                && visible_in_conversation(&events[index])
                && super::user_steps::ordinary(&events[index])
            {
                known[index] = Some(true);
            }
        }
        known
    } else {
        Vec::new()
    };
    let mut path = Vec::new();
    let terms = query
        .text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let matches_query = |&index: &usize| {
        let event = &events[index];
        matches_kind(event, query.kind)
            && (query.by.is_empty() || event.by == query.by)
            && (query.by_any.is_empty() || query.by_any.contains(&event.by))
            && (!query.has_attachments || has_attachments(event))
            && query.recipient.as_ref().is_none_or(|recipient| {
                event
                    .data
                    .get("to")
                    .and_then(Value::as_array)
                    .is_some_and(|to| {
                        to.iter()
                            .any(|value| value.as_str() == Some(recipient.as_str()))
                    })
            })
            && matches_time(event, query.since, query.until)
            && query.task_id.as_deref().is_none_or(|task_id| {
                if query.task_replies.is_some() {
                    in_task_conversation(
                        events,
                        positions,
                        task_id,
                        index,
                        &mut membership,
                        &mut path,
                    )
                } else {
                    matches_task(event, task_id)
                }
            })
            && (terms.is_empty() || {
                let searchable = searchable_text(event);
                terms.iter().all(|term| searchable.contains(term.as_str()))
            })
    };
    let take_limit = query.limit.saturating_add(1);
    if query.after.is_some() {
        let mut matches = range
            .filter(matches_query)
            .take(take_limit)
            .map(|index| events[index].clone())
            .collect::<Vec<_>>();
        let has_more = matches.len() > query.limit;
        if has_more {
            matches.truncate(query.limit);
        }
        return Ok(Page {
            events: matches,
            has_more,
        });
    }
    let mut matches = range
        .rev()
        .filter(matches_query)
        .take(take_limit)
        .map(|index| events[index].clone())
        .collect::<Vec<_>>();
    let has_more = matches.len() > query.limit;
    if has_more {
        matches.truncate(query.limit);
    }
    matches.reverse();
    Ok(Page {
        events: matches,
        has_more,
    })
}

fn task_filter(request: &DaemonRequest) -> Result<Option<String>, OpError> {
    request
        .args
        .get("task_id")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_str()
                .map(str::trim)
                .filter(|id| cccc_core::context::is_task_id(id))
                .map(str::to_owned)
                .ok_or_else(|| OpError::invalid("task_id must be a task ID in T<number> format"))
        })
        .transpose()
}

/// The text a reader sees for an event, lowercased; keyword terms must all occur in it.
/// Fields are joined by newlines so a term cannot span two of them.
pub(super) fn searchable_text(event: &Event) -> String {
    let field = |key: &str| event.data.get(key).and_then(Value::as_str);
    let mut parts: Vec<&str> = Vec::new();
    match event.kind.as_str() {
        "chat.message" => {
            parts.extend(field("text"));
            parts.extend(field("insight"));
            for attachment in event
                .data
                .get("attachments")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let title = attachment
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|title| !title.trim().is_empty());
                let name = title.or_else(|| {
                    attachment
                        .get("path")
                        .and_then(Value::as_str)
                        .and_then(|path| path.rsplit(['/', '\\']).next())
                });
                parts.extend(name);
            }
            for reference in event
                .data
                .get("refs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|reference| {
                    reference.get("kind").and_then(Value::as_str).map(str::trim) == Some("task_ref")
                })
            {
                parts.extend(reference.get("task_id").and_then(Value::as_str));
                parts.extend(reference.get("title").and_then(Value::as_str));
            }
        }
        "system.notify" => {
            for key in ["kind", "target_actor_id", "title", "message"] {
                parts.extend(field(key));
            }
        }
        _ => {}
    }
    parts.join("\n").to_lowercase()
}

fn matches_task(event: &Event, task_id: &str) -> bool {
    if event.kind != "chat.message" || super::message_metadata::is_inbound_copy(event) {
        return false;
    }
    if event
        .data
        .get("refs")
        .and_then(Value::as_array)
        .is_some_and(|refs| {
            refs.iter().any(|reference| {
                reference.get("kind").and_then(Value::as_str).map(str::trim) == Some("task_ref")
                    && reference
                        .get("task_id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        == Some(task_id)
            })
        })
    {
        return true;
    }
    event
        .data
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| {
            text.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .any(|word| word.eq_ignore_ascii_case(task_id))
        })
}

/// Follow only earlier, visible parents in this ledger, including parents outside
/// the requested page. Cache both hits and misses for the duration of this query.
fn in_task_conversation(
    events: &[Event],
    positions: &HashMap<String, usize>,
    task_id: &str,
    mut index: usize,
    membership: &mut [Option<bool>],
    path: &mut Vec<usize>,
) -> bool {
    let included = loop {
        if let Some(known) = membership[index] {
            break known;
        }
        path.push(index);
        let event = &events[index];
        if !visible_in_conversation(event) {
            break false;
        }
        if matches_task(event, task_id) {
            break true;
        }
        let Some(&parent) = event
            .data
            .get("reply_to")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .and_then(|id| positions.get(id))
        else {
            break false;
        };
        if parent >= index || events[parent].group_id != event.group_id {
            break false;
        }
        index = parent;
    };
    for visited in path.drain(..) {
        membership[visited] = Some(included);
    }
    included
}

/// Keep in sync with the Web's shouldShowInConversation. A hidden message
/// cannot supply the link between a task and an otherwise unrelated reply.
fn visible_in_conversation(event: &Event) -> bool {
    if event.kind != "chat.message" {
        return false;
    }
    if event.data.get("hidden").and_then(Value::as_bool) == Some(true)
        && !event
            .data
            .get("refs")
            .and_then(Value::as_array)
            .is_some_and(|refs| refs.iter().any(is_slash_skill_dispatch))
    {
        return false;
    }
    let field = |key: &str| {
        event
            .data
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    };
    field("dst_group_id").is_empty()
        || !field("src_group_id").is_empty()
        || !field("text").contains("[cccc-delegation:v1]")
}

fn is_slash_skill_dispatch(reference: &Value) -> bool {
    reference.get("hidden").and_then(Value::as_bool) == Some(true)
        && ["control_kind", "title"].iter().any(|key| {
            reference.get(*key).and_then(Value::as_str).map(str::trim)
                == Some("slash_skill_dispatch")
        })
}

fn cursor(
    events: &[Event],
    positions: &HashMap<String, usize>,
    id: Option<&str>,
) -> Result<Option<usize>, OpError> {
    let Some(id) = id else { return Ok(None) };
    positions
        .get(id)
        .copied()
        .filter(|&index| index < events.len())
        .or_else(|| events.iter().position(|event| event.id == id))
        .map(Some)
        .ok_or_else(|| OpError::new("event_not_found", format!("event not found: {id}")))
}

fn recipient(request: &DaemonRequest) -> Result<Option<String>, OpError> {
    request
        .args
        .get("to")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| {
                    OpError::new("invalid_args", "to must be a nonempty recipient identity")
                })
        })
        .transpose()
}

fn timestamp(
    request: &DaemonRequest,
    name: &str,
) -> Result<Option<chrono::DateTime<chrono::FixedOffset>>, OpError> {
    request
        .args
        .get(name)
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .ok_or_else(|| {
                    OpError::new(
                        "invalid_args",
                        format!("{name} must be an RFC3339 timestamp"),
                    )
                })
        })
        .transpose()
}

fn matches_time(
    event: &Event,
    since: Option<chrono::DateTime<chrono::FixedOffset>>,
    until: Option<chrono::DateTime<chrono::FixedOffset>>,
) -> bool {
    if since.is_none() && until.is_none() {
        return true;
    }
    chrono::DateTime::parse_from_rfc3339(&event.ts).is_ok_and(|at| {
        since.is_none_or(|since| at >= since) && until.is_none_or(|until| at <= until)
    })
}

fn sender_ids(request: &DaemonRequest) -> Result<HashSet<String>, OpError> {
    let Some(value) = request.args.get("by_any").filter(|value| !value.is_null()) else {
        return Ok(HashSet::new());
    };
    let invalid = || {
        OpError::new(
            "invalid_args",
            "by_any must be an array of nonempty sender identities",
        )
    };
    value
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|value| {
            value
                .as_str()
                .filter(|id| !id.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(invalid)
        })
        .collect()
}

fn boolean_filter(request: &DaemonRequest, name: &str) -> Result<bool, OpError> {
    match request.args.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(OpError::invalid(format!("{name} must be a boolean"))),
    }
}

/// A chat message that carries at least one attachment.
fn has_attachments(event: &Event) -> bool {
    event.kind == "chat.message"
        && event
            .data
            .get("attachments")
            .and_then(Value::as_array)
            .is_some_and(|attachments| !attachments.is_empty())
}

fn matches_kind(event: &Event, kind: Kind) -> bool {
    match kind {
        Kind::All => true,
        Kind::Chat => event.kind == "chat.message",
        Kind::Notify => event.kind == "system.notify",
        Kind::Messages => matches!(event.kind.as_str(), "chat.message" | "system.notify"),
    }
}

fn ledger_path(home: &HomeLayout, request: &DaemonRequest) -> Result<std::path::PathBuf, OpError> {
    let group = super::messaging::load(home, request)?;
    store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)
}

fn result(home: &HomeLayout, request: &DaemonRequest, page: Page) -> OpResult {
    let count = page.events.len();
    let events = super::messaging_query_status::decorate(home, request, page.events)?;
    object(json!({"count":count,"events":events,"has_more":page.has_more}))
}

fn kind(request: &DaemonRequest, default: &str) -> Kind {
    match string_arg(request, "kind")
        .unwrap_or_else(|| default.into())
        .to_lowercase()
        .as_str()
    {
        "chat" => Kind::Chat,
        "notify" => Kind::Notify,
        "messages" => Kind::Messages,
        _ => Kind::All,
    }
}

fn nonempty(request: &DaemonRequest, name: &str) -> Option<String> {
    string_arg(request, name).filter(|value| !value.trim().is_empty())
}

fn integer(request: &DaemonRequest, name: &str, default: usize) -> usize {
    request
        .args
        .get(name)
        .and_then(|value| match value {
            Value::Number(number) => number.as_u64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        })
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(default)
}
