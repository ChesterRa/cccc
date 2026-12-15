use cccc_contracts::{
    Event,
    codex_voice::relay::{ORIGIN_FIELD, VOICE_RELAY_ORIGIN, with_source_note},
};
use cccc_core::{GroupDoc, HomeLayout, inbox};
use serde_json::Value;

mod native_notice;
mod references;
mod reply_guidance;
pub(super) use native_notice::claude_notice_with_rules;
#[cfg(test)]
#[path = "actor_delivery_render/reply_guidance_tests.rs"]
mod reply_guidance_tests;

#[cfg(test)]
pub(crate) fn test_group() -> GroupDoc {
    serde_json::from_value(serde_json::json!({
        "v": 1, "group_id": "g_test", "generation": "generation-1", "title": "test",
        "created_at": "2026-11-02T00:00:00Z", "updated_at": "2026-11-02T00:00:00Z"
    }))
    .expect("test group")
}
mod system_notify;

fn render_message(group: &GroupDoc, event: &Event, reply_closed: bool) -> Option<String> {
    if event.kind == "system.notify" {
        return render_system(group, event);
    }
    let mut body = super::messaging::install_command::delivery_text(event).unwrap_or_else(|| {
        event
            .data
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    });
    let mut protocol = protocol_lines(group, event);
    protocol.extend(references::lines(event));
    protocol.extend(attachment_lines(event));
    if !protocol.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&protocol.join("\n"));
    }
    body = cccc_core::peer_insight::append_to_delivery(&body, event.data.get("insight"));
    if body.is_empty() {
        return None;
    }
    // Source-side audit copies name recipients in another Group. Their IDs
    // need not represent the same actors locally.
    let reply_closed = reply_closed && text(event, "dst_group_id").trim().is_empty();
    Some(format_envelope(group, event, &body, reply_closed))
}

#[cfg(test)]
pub fn render_batch(group: &GroupDoc, events: &[Event]) -> Option<String> {
    render_with_context(group, events, &inbox::DeliveryContext::default())
}

pub fn render_batch_with_mail_context(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    events: &[Event],
) -> Option<String> {
    let context = inbox::delivery_context(home, group, actor_id, events).unwrap_or_default();
    render_with_context(group, events, &context)
}

pub(super) fn render_with_context(
    group: &GroupDoc,
    events: &[Event],
    context: &inbox::DeliveryContext<'_>,
) -> Option<String> {
    let messages = events
        .iter()
        .map(|event| {
            render_message(
                group,
                event,
                context.closed_replies.contains(event.id.as_str()),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    let rendered = match messages.as_slice() {
        [] => None,
        [message] => Some(message.clone()),
        _ => Some(format!(
            "[cccc] {} new messages:\n\n{}",
            messages.len(),
            messages.join("\n\n")
        )),
    }?;
    let mut output = reply_guidance::append(events, rendered);
    let count = context.pending_mail;
    if count > 0 {
        let noun = if count == 1 { "item" } else { "items" };
        output.push_str(&format!(
            "\n\n[cccc] MAIL PENDING: {count} {noun}. Call cccc_inbox_read when appropriate."
        ));
    }
    Some(output)
}

fn protocol_lines(group: &GroupDoc, event: &Event) -> Vec<String> {
    let mut lines = Vec::new();
    if cccc_core::actors::has_current_chet_provenance(group, event) {
        lines.push(
            "[cccc] Chet is the user's global assistant. To reply to Chet, omit to in cccc_message_reply and use Send, not Mail."
                .into(),
        );
    }
    let source_group = text(event, "src_group_id");
    let source_event = text(event, "src_event_id");
    if is_connect_message(event) {
        lines.push(format!(
            "[cccc] CONNECT SOURCE: instance_id={}, group_id={}, actor_id={}",
            text(event, "src_instance_id"),
            source_group,
            text(event, "source_user_id")
        ));
        lines.push(format!(
            "[cccc] Reply with cccc_message_reply(event_id={}, text=..., insight=...); omit to to return to the original remote participants.",
            serde_json::to_string(&event.id).unwrap_or_default()
        ));
    } else if !source_group.is_empty() && !source_event.is_empty() {
        lines.push(format!(
            "[cccc] RELAYED FROM (group_id={source_group}, event_id={source_event}):"
        ));
    }
    let remote_reply_to = strings(event, "remote_reply_to");
    if !remote_reply_to.is_empty() {
        lines.push(format!(
            "[cccc] REMOTE REPLY DEFAULT: omit to in cccc_message_reply to reply to remote {}.",
            remote_reply_to.join(", ")
        ));
    }
    lines
}

/// Covers what senders can send in one message: ten files, or sixteen over Connect.
const MAX_LISTED_ATTACHMENTS: usize = 16;

fn attachment_lines(event: &Event) -> Vec<String> {
    let attachments = event
        .data
        .get("attachments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if attachments.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![format!(
        "[cccc] Attachments: use cccc_file(action=\"read\", group_id=\"{}\", rel_path=...) for text, PNG/JPEG/WebP images, PDF and PPTX; use action=\"info\" for other file metadata.",
        event.group_id
    )];
    for item in attachments.iter().take(MAX_LISTED_ATTACHMENTS) {
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(path);
        let bytes = item.get("bytes").and_then(Value::as_u64).unwrap_or(0);
        lines.push(format!(
            "- {} ({bytes} bytes) [{path}]",
            compact(title, 120)
        ));
    }
    if attachments.len() > MAX_LISTED_ATTACHMENTS {
        lines.push(format!(
            "- {} more: cccc_message_history(event_id=\"{}\") lists all in message.data.attachments",
            attachments.len() - MAX_LISTED_ATTACHMENTS,
            event.id
        ));
    }
    lines
}

fn is_connect_message(event: &Event) -> bool {
    let instance = text(event, "src_instance_id");
    !instance.is_empty() && event.by == format!("connect:{instance}")
}

fn format_envelope(group: &GroupDoc, event: &Event, body: &str, reply_closed: bool) -> String {
    let voice_relay = event.kind == "chat.message"
        && event.by == "user"
        && event.data.get(ORIGIN_FIELD).and_then(Value::as_str) == Some(VOICE_RELAY_ORIGIN);
    let source = ["source_platform", "source_user_name", "source_user_id"]
        .into_iter()
        .map(|key| text(event, key))
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    let sender = if is_connect_message(event) {
        let label = |name: &str, fallback: &str| {
            let value = text(event, name);
            compact(if value.is_empty() { fallback } else { &value }, 120)
        };
        format!(
            "{} [{} / {}]",
            label("source_user_name", &text(event, "source_user_id")),
            label("src_instance_name", &text(event, "src_instance_id")),
            label("src_group_title", &text(event, "src_group_id"))
        )
    } else if cccc_core::actors::has_current_chet_provenance(group, event) {
        "Chet".to_owned()
    } else if voice_relay {
        "user [delivered by voice relay]".to_owned()
    } else if source.is_empty() {
        event.by.clone()
    } else {
        format!("{}[{}]", event.by, source.join(" / "))
    };
    let targets = strings(event, "to");
    let targets = if targets.is_empty() {
        "@all".to_owned()
    } else {
        targets.join(", ")
    };
    let reply_to = text(event, "reply_to");
    let reply = if reply_to.is_empty() {
        String::new()
    } else {
        format!(" (reply:{})", reply_to.chars().take(8).collect::<String>())
    };
    let quote = compact(&text(event, "quote_text").replace(['\r', '\n'], " "), 80);
    let quote = if quote.is_empty() {
        String::new()
    } else {
        format!("\n> \"{quote}\"")
    };
    let metadata = if event.id.trim().is_empty() {
        String::new()
    } else {
        let reply_required = if !reply_closed && text(event, "message_mode") == "request_reply" {
            " reply_required"
        } else {
            ""
        };
        let sent = sent_at(event)
            .map(|sent| format!(" sent={sent}"))
            .unwrap_or_default();
        format!(" [event_id={}{sent}{reply_required}]", event.id)
    };
    if voice_relay {
        return format!(
            "[cccc] {sender} → {targets}{reply}{metadata}{quote}:\n{}",
            with_source_note(body)
        );
    }
    if body.contains(['\r', '\n']) {
        format!("[cccc] {sender} → {targets}{reply}{metadata}{quote}:\n{body}")
    } else {
        format!("[cccc] {sender} → {targets}{reply}{metadata}{quote}: {body}")
    }
}

fn render_system(group: &GroupDoc, event: &Event) -> Option<String> {
    let kind = text(event, "kind");
    let sender_notice = cccc_core::automation::reply_sender_notice::is_notice(event);
    let body = if sender_notice {
        system_notify::sender_reply_body(group, event)
    } else {
        system_notify::body(event)
    };
    (!body.is_empty()).then(|| {
        let sent = sent_at(event)
            .map(|sent| format!(" [sent={sent}]"))
            .unwrap_or_default();
        let id = if sender_notice {
            format!(" [event_id={}]", event.id)
        } else {
            String::new()
        };
        format!(
            "[cccc] SYSTEM ({}){id}{sent}: {body}",
            if kind.is_empty() { "info" } else { &kind }
        )
    })
}

/// The event's original timestamp as recorded in the ledger, to the second. A
/// runtime may present a delivery long after handoff (native queues hold input
/// until the current turn ends), so the envelope carries when the event was
/// created, not when it is handed over or shown.
fn sent_at(event: &Event) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(&event.ts)
        .ok()
        .map(|time| {
            time.with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
}

fn text(event: &Event, key: &str) -> String {
    event
        .data
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn strings(event: &Event, key: &str) -> Vec<String> {
    event
        .data
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn compact(value: &str, limit: usize) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= limit {
        return normalized;
    }
    format!(
        "{}...",
        normalized
            .chars()
            .take(limit.saturating_sub(3))
            .collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn connect_delivery_names_the_source_and_replies_with_the_local_event_id() {
        let mut event = Event::new("chat.message", "g_local");
        event.id = "received-local-id".into();
        event.by = "connect:i_remote".into();
        event.data = json!({
            "text":"hello", "to":["lead"], "source_platform":"cccc_connect",
            "source_user_name":"Remote worker", "source_user_id":"worker",
            "src_instance_name":"Mac", "src_instance_id":"i_remote",
            "src_group_title":"temp_task", "src_group_id":"g_remote",
            "src_event_id":"original-remote-event"
        })
        .as_object()
        .expect("data")
        .clone();
        let rendered = render_batch(&test_group(), &[event]).expect("message");
        assert!(rendered.contains("Remote worker [Mac / temp_task]"));
        assert!(rendered.contains("instance_id=i_remote, group_id=g_remote, actor_id=worker"));
        assert!(rendered.contains("cccc_message_reply(event_id=\"received-local-id\""));
        assert!(!rendered.contains("original-remote-event"));
    }

    #[test]
    fn attachments_are_all_listed_up_to_the_largest_message_a_sender_can_send() {
        let event = |count: usize| {
            let mut event = Event::new("chat.message", "g_test");
            event.id = "event-123".into();
            event.data = json!({
                "attachments":(0..count)
                    .map(|index| json!({"path":format!("state/blobs/{index}"),"title":"f","bytes":1}))
                    .collect::<Vec<_>>(),
            })
            .as_object()
            .cloned()
            .expect("object");
            event
        };

        let listed = attachment_lines(&event(MAX_LISTED_ATTACHMENTS));
        assert_eq!(listed.len(), MAX_LISTED_ATTACHMENTS + 1);
        assert!(listed.last().expect("last").contains("state/blobs/15"));

        let over = attachment_lines(&event(MAX_LISTED_ATTACHMENTS + 2));
        assert_eq!(over.len(), MAX_LISTED_ATTACHMENTS + 2);
        let note = over.last().expect("note");
        assert!(note.starts_with("- 2 more: "));
        assert!(note.contains("cccc_message_history(event_id=\"event-123\")"));
    }

    #[test]
    fn renders_complete_delivery_contract() {
        let mut event = Event::new("chat.message", "g_test");
        event.id = "event-123".into();
        event.by = "user".into();
        event.data = json!({
            "to":["peer1"], "text":"inspect",
            "insight":"The dependency boundary matters more than the local patch.",
            "message_mode":"request_reply",
            "refs":[{"kind":"task_ref","task_id":"task-1","title":"Fix send"}],
            "attachments":[{"path":"state/blobs/abc","title":"screen.png","bytes":42}]
        })
        .as_object()
        .cloned()
        .expect("object");
        event.ts = "2026-10-28T01:45:03.676332Z".into();
        let rendered = render_batch(&test_group(), &[event]).expect("render");
        assert!(rendered.starts_with(
            "[cccc] user → peer1 [event_id=event-123 sent=2026-10-28T01:45:03Z reply_required]:\n"
        ));
        assert!(!rendered.contains("REPLY REQUIRED (event_id="));
        assert!(rendered.contains("task_ref: task-1 · Fix send"));
        assert!(rendered.contains("cccc_file(action=\"read\", group_id=\"g_test\""));
        assert!(rendered.contains("screen.png (42 bytes) [state/blobs/abc]"));
        assert!(rendered.contains(cccc_core::peer_insight::PEER_PERSPECTIVE_AGENT_LABEL));
        assert!(rendered.contains("dependency boundary matters"));
    }

    #[test]
    fn an_answer_lists_its_files_like_any_message() {
        let mut event = Event::new("chat.message", "g_test");
        event.id = "answer-1".into();
        event.by = "user".into();
        event.data = json!({
            "to":["peer1"], "reply_to":"request-1", "message_mode":"send",
            "text":"Selected A: Alpha\n\nNote: see the screenshot",
            "answer":{"v":2,"option_id":"A","note":"see the screenshot"},
            "attachments":[{"kind":"file","path":"state/blobs/abc","title":"screen.png","bytes":42}]
        })
        .as_object()
        .cloned()
        .expect("object");
        let rendered = render_batch(&test_group(), &[event]).expect("render");
        assert!(rendered.contains("Selected A: Alpha"));
        assert!(rendered.contains("cccc_file(action=\"read\", group_id=\"g_test\""));
        assert!(rendered.contains("screen.png (42 bytes) [state/blobs/abc]"));
    }

    #[test]
    fn direct_delivery_adds_mail_count_without_consuming_mail() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("mail context", "").expect("group");
        group.actors.push(cccc_contracts::Actor::new("peer1"));
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");

        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = json!({
            "to":["peer1"],
            "text":"read later",
            "message_mode":"mail",
        })
        .as_object()
        .cloned()
        .expect("mail data");
        cccc_core::ledger::append(&ledger_path, &mail).expect("append mail");

        let mut direct = Event::new("chat.message", &group.group_id);
        direct.by = "user".into();
        direct.data = json!({
            "to":["peer1"],
            "text":"look now",
            "message_mode":"send",
        })
        .as_object()
        .cloned()
        .expect("direct data");

        let rendered = render_batch_with_mail_context(&home, &group, "peer1", &[direct])
            .expect("render direct");
        assert!(rendered.contains("MAIL PENDING: 1 item"));
        assert_eq!(
            cccc_core::inbox::list_unread(&home, &group, "peer1", 10)
                .expect("unread")
                .len(),
            1
        );

        let rendered_mail =
            render_batch_with_mail_context(&home, &group, "peer1", &[mail]).expect("render mail");
        assert!(!rendered_mail.contains("MAIL PENDING"));
    }

    #[test]
    fn renders_remote_reply_default_with_reply_tool() {
        let mut event = Event::new("chat.message", "g_test");
        event.by = "remote-peer".into();
        event.data = json!({
            "to":["lead"],
            "text":"remote message",
            "remote_reply_to":["group-a/actor-1", "group-b/actor-2"]
        })
        .as_object()
        .cloned()
        .expect("event data");

        let rendered = render_batch(&test_group(), &[event]).expect("rendered");
        assert!(rendered.contains(
            "REMOTE REPLY DEFAULT: omit to in cccc_message_reply to reply to remote group-a/actor-1, group-b/actor-2."
        ));
        assert!(!rendered.contains("omit to in cccc_message_send"));
    }

    #[test]
    fn delivers_hidden_slash_skill_control_text_without_exposing_its_ref() {
        let mut event = Event::new("chat.message", "g_test");
        event.by = "user".into();
        event.data = json!({
            "to":["architect"],
            "text":"[CCCC] INTERNAL CONTROL: CCCC capability skill dispatch\n\nskill_command: /using-superpowers\n\ncapability_id: skill:test:using-superpowers\n\nUser task:\n开始执行",
            "refs":[{
                "kind":"text",
                "title":"slash_skill_dispatch",
                "hidden":true,
                "control_kind":"slash_skill_dispatch",
                "command":"/using-superpowers",
                "capability_id":"skill:test:using-superpowers",
                "task_text":"开始执行"
            }]
        })
        .as_object()
        .cloned()
        .expect("event data");

        let rendered = render_batch(&test_group(), &[event]).expect("rendered");
        assert!(rendered.contains("[CCCC] INTERNAL CONTROL"));
        assert!(rendered.contains("skill_command: /using-superpowers"));
        assert!(rendered.contains("capability_id: skill:test:using-superpowers"));
        assert!(rendered.contains("User task:\n开始执行"));
        assert!(!rendered.contains("[cccc] References:"));
    }

    #[test]
    fn delivers_install_as_capability_control_while_ledger_text_stays_user_facing() {
        let mut event = Event::new("chat.message", "g_test");
        event.by = "user".into();
        event.data = json!({
            "to":["architect"],
            "text":"/install owner/repo",
            "refs":[{
                "kind":"text",
                "title":"slash_command",
                "command":"/install",
                "capability_id":"skill:cccc:install",
                "args_text":"owner/repo",
                "target":"owner/repo",
                "target_kind":"repo_slug"
            }]
        })
        .as_object()
        .cloned()
        .expect("event data");

        let rendered = render_batch(&test_group(), &[event]).expect("rendered");
        assert!(rendered.contains("[cccc] Slash command: /install"));
        assert!(!rendered.contains("skill:cccc:install"));
        assert!(rendered.contains("cccc_capability_install"));
        assert!(rendered.contains("owner/repo"));
        assert!(!rendered.contains("]: /install owner/repo"));
    }

    #[test]
    fn renders_voice_secretary_action_request_envelope() {
        let mut event = Event::new("system.notify", "g_test");
        event.data = json!({
            "context": {
                "kind": "voice_secretary_action_request",
                "request": {
                    "request_id": "request-9",
                    "document_path": "voice/meeting.md",
                    "request_text": "生成行动项并发给项目组",
                    "priority": "high"
                }
            }
        })
        .as_object()
        .cloned()
        .expect("object");

        let rendered = render_batch(&test_group(), &[event]).expect("rendered");
        assert!(rendered.contains("kind=voice_secretary_action_request"));
        assert!(rendered.contains("request_id=request-9"));
        assert!(rendered.contains("document_path=voice/meeting.md"));
        assert!(rendered.contains("生成行动项并发给项目组"));
        assert!(rendered.contains("\"priority\": \"high\""));
    }

    #[test]
    fn voice_secretary_action_request_skips_empty_request_text_alias() {
        let mut event = Event::new("system.notify", "g_test");
        event.data = json!({
            "text": "event fallback",
            "context": {
                "kind": "voice_secretary_action_request",
                "request": {"request_text": "", "text": "legacy request text"}
            }
        })
        .as_object()
        .cloned()
        .expect("object");

        let rendered = render_batch(&test_group(), &[event]).expect("rendered");
        assert!(rendered.contains("legacy request text"));
        assert!(!rendered.contains("Request:\nevent fallback"));
    }
}
