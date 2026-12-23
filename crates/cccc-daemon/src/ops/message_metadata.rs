use std::collections::HashSet;

use cccc_contracts::Event;
use cccc_core::{GroupDoc, HomeLayout, actors, ledger};
use serde_json::{Map, Value};

use super::{actor_delivery, event_prefix};
use crate::dispatch::OpError;

const QUOTE_PREVIEW_CHARS: usize = 100;

pub(super) fn is_inbound_copy(event: &Event) -> bool {
    event.by.starts_with("group_bridge:")
        || ["src_group_id", "src_instance_id"].iter().any(|key| {
            event
                .data
                .get(*key)
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty())
        })
}

pub fn add_sender_snapshot(group: &GroupDoc, by: &str, data: &mut Map<String, Value>) {
    let Some(actor) = actors::find(group, by) else {
        return;
    };
    insert_snapshot(data, "sender_title", actor.title.clone());
    insert_snapshot(
        data,
        "sender_runtime",
        serde_json::to_value(actor.runtime)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
    );
    insert_snapshot(data, "sender_avatar_path", actor.avatar_asset_path.clone());
    match actor
        .avatar_badge
        .as_ref()
        .and_then(|badge| serde_json::to_value(badge).ok())
    {
        Some(badge) => {
            data.insert("sender_avatar_badge".into(), badge);
        }
        None => {
            data.remove("sender_avatar_badge");
        }
    }
}

pub fn add_sender_title_snapshot(group: &GroupDoc, by: &str, data: &mut Map<String, Value>) {
    let Some(actor) = actors::find(group, by) else {
        return;
    };
    insert_snapshot(data, "sender_title", actor.title.clone());
}

pub fn add_reply_snapshot(target: &Event, data: &mut Map<String, Value>) {
    let Some(text) = target.data.get("text").and_then(Value::as_str) else {
        return;
    };
    add_quote_snapshot(text, data);
}

/// A local cross-Group reply quotes its parent's text, or the title of the
/// parent's first titled attachment when it has no text, so both copies show
/// what it answers.
pub fn add_cross_group_reply_snapshot(target: &Event, data: &mut Map<String, Value>) {
    let text = target
        .data
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let title = || {
        target
            .data
            .get("attachments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|attachment| attachment.get("title").and_then(Value::as_str))
            .map(str::trim)
            .find(|title| !title.is_empty())
    };
    if let Some(quote) = text.or_else(title) {
        add_quote_snapshot(quote, data);
    }
}

/// The members who can read `parent_id` with `message_history`: it was sent by
/// or to them after they joined.
fn quote_readers(
    home: &HomeLayout,
    group: &GroupDoc,
    parent_id: &str,
) -> Result<HashSet<String>, OpError> {
    let path = crate::dispatch::store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    ledger::inspect_status(&path, |events, positions, generations| {
        let Some((index, parent)) = positions
            .get(parent_id)
            .and_then(|index| Some((*index, events.get(*index)?)))
        else {
            return HashSet::new();
        };
        group
            .actors
            .iter()
            .map(|actor| actor.id.as_str())
            .filter(|id| {
                index >= generations.get(*id).copied().unwrap_or(0)
                    && event_prefix::readable_by(group, parent, id)
            })
            .map(str::to_owned)
            .collect()
    })
    .map_err(OpError::io)
}

/// Whether `by` may quote `parent_id`. Chet has the user's authority, and both
/// can read the whole Group.
pub(super) fn can_quote(
    home: &HomeLayout,
    group: &GroupDoc,
    by: &str,
    parent_id: &str,
) -> Result<bool, OpError> {
    Ok(matches!(by, "user" | actors::CHET_SERVICE_PRINCIPAL)
        || quote_readers(home, group, parent_id)?.contains(by))
}

/// Drop the quote from a reply unless its author and every member it reaches
/// can read the parent. The user's own reply keeps it. Any member may hold a
/// role later and read the reply then, so a role counts as every member.
/// `relayed` marks a copy from another Group, where its author was checked.
pub(super) fn keep_readable_quote(
    home: &HomeLayout,
    group: &GroupDoc,
    by: &str,
    relayed: bool,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    let Some(parent_id) = data
        .get("reply_to")
        .and_then(Value::as_str)
        .filter(|_| by != "user" && data.contains_key("quote_text"))
    else {
        return Ok(());
    };
    let readers = quote_readers(home, group, parent_id)?;
    let mut reply = Event::new("chat.message", &group.group_id);
    reply.by = by.to_owned();
    reply.data = data.clone();
    let to_role = data
        .get("to")
        .and_then(Value::as_array)
        .is_some_and(|to| to.iter().any(|id| id == "@foreman" || id == "@peers"));
    let author_reads = relayed || by == actors::CHET_SERVICE_PRINCIPAL || readers.contains(by);
    let reached_read = group.actors.iter().all(|actor| {
        readers.contains(&actor.id)
            || !((to_role && actor.internal_kind.is_none())
                || actor_delivery::event_targets_actor(group, &reply, &actor.id))
    });
    if !author_reads || !reached_read {
        data.remove("quote_text");
    }
    Ok(())
}

/// Quote `text` as what the reply answers.
pub fn add_quote_snapshot(text: &str, data: &mut Map<String, Value>) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let mut chars = text.chars();
    let preview = chars.by_ref().take(QUOTE_PREVIEW_CHARS).collect::<String>();
    let preview = if chars.next().is_some() {
        format!("{preview}...")
    } else {
        preview
    };
    data.insert("quote_text".into(), Value::String(preview));
}

fn insert_snapshot(data: &mut Map<String, Value>, key: &str, value: String) {
    if value.trim().is_empty() {
        data.remove(key);
    } else {
        data.insert(key.into(), Value::String(value));
    }
}
