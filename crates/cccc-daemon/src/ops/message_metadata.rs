use cccc_contracts::Event;
use cccc_core::{GroupDoc, actors};
use serde_json::{Map, Value};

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
