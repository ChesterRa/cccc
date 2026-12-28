use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, HomeLayout, actors, inbox, ledger, permissions, user_requests};
use serde_json::{Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, string_arg};
use crate::ops::messaging::load;

pub fn summary(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    // A Group-wide view must also reject peers in an empty Group; checking
    // only each returned row would accidentally make that permission vacuous.
    permissions::require_group(&group, &by).map_err(OpError::invalid)?;
    let cutoff = required_arg(request, "cutoff")?;
    let cutoff = chrono::DateTime::parse_from_rfc3339(&cutoff)
        .map_err(|_| OpError::invalid("cutoff must be an RFC3339 timestamp"))?
        .with_timezone(&chrono::Utc);
    if cutoff > chrono::Utc::now() {
        return Err(OpError::invalid("cutoff must not be in the future"));
    }
    let (observed_at, summary) =
        inbox::overdue_summary(home, &group, cutoff).map_err(OpError::io)?;
    if cutoff > observed_at {
        return Err(OpError::invalid("cutoff must not be after observed_at"));
    }
    object(json!({
        "group_id": group.group_id,
        "observed_at": observed_at.to_rfc3339(),
        "cutoff": cutoff.to_rfc3339(),
        "actors": summary,
    }))
}

pub fn peek(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let actor_id = required_arg(request, "actor_id")?;
    require_actor_inbox(&actor_id)?;
    authorize(&group, request, &actor_id)?;
    let messages =
        inbox::list_unread(home, &group, &actor_id, limit(request)?).map_err(OpError::io)?;
    let cursor = peek_cursor_value(home, &group.group_id, &actor_id)?;
    object(json!({"messages":messages,"cursor":cursor}))
}

pub fn read(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let actor_id = required_arg(request, "actor_id")?;
    require_actor_inbox(&actor_id)?;
    authorize(&group, request, &actor_id)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let consumed = inbox::consume_unread(home, &group, &actor_id, &by, limit(request)?)
        .map_err(OpError::io)?;
    object(json!({
        "messages":consumed.messages,
        "cursor":{
            "event_id":consumed.cursor_event_id,
            "ts":consumed.cursor_ts,
            "updated_at":consumed.cursor_updated_at,
        },
        "event":consumed.read_event,
    }))
}

pub fn history(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let actor_id = required_arg(request, "actor_id")?;
    permissions::require_history(
        &group,
        &string_arg(request, "by").unwrap_or_else(|| "user".into()),
        &actor_id,
    )
    .map_err(OpError::invalid)?;
    let with_obligation_status = match request.args.get("with_obligation_status") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(OpError::invalid("with_obligation_status must be a boolean")),
    };
    if request.args.contains_key("event_id") {
        let event_id = required_arg(request, "event_id")?;
        if ["mode", "query", "sender", "before_event_id", "limit"]
            .iter()
            .any(|name| request.args.contains_key(*name))
        {
            return Err(OpError::new(
                "invalid_args",
                "event_id cannot be combined with history filters or pagination",
            ));
        }
        return history_event(
            home,
            &group,
            &actor_id,
            &event_id,
            request,
            with_obligation_status,
        );
    }
    if with_obligation_status {
        return Err(OpError::invalid("with_obligation_status requires event_id"));
    }
    let mode = string_arg(request, "mode")
        .unwrap_or_else(|| "all".into())
        .replace('-', "_");
    if !matches!(mode.as_str(), "all" | "send" | "request_reply" | "mail") {
        return Err(OpError::new(
            "invalid_message_mode",
            "mode must be all, send, request_reply, or mail",
        ));
    }
    let query = string_arg(request, "query")
        .unwrap_or_default()
        .to_lowercase();
    let terms = query.split_whitespace().collect::<Vec<_>>();
    let sender = string_arg(request, "sender").unwrap_or_default();
    let before = string_arg(request, "before_event_id").unwrap_or_default();
    let limit = history_limit(request)?;
    let path = crate::dispatch::store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let result = ledger::inspect_status(&path, |events, _, generations| {
        let generation = if actor_id == "user" {
            0
        } else {
            generations.get(&actor_id).copied().unwrap_or(0)
        };
        let events = &events[generation..];
        let visible = |event: &Event| {
            event.kind == "chat.message"
                && (event.by == actor_id
                    || inbox::is_for_actor(&group, event, &actor_id)
                    || chet_wrote(&group, event, &actor_id))
        };
        // The anchor is the oldest visible message with that ID, as before. The
        // page walks back from it, or from the newest event, and stops one match
        // past the limit instead of first collecting every visible message.
        let end = if before.is_empty() {
            events.len()
        } else {
            events
                .iter()
                .position(|event| event.id == before && visible(event))
                .ok_or_else(|| {
                    OpError::new(
                        "event_not_found",
                        format!("history anchor not found: {before}"),
                    )
                })?
        };
        let mut matches = Vec::new();
        for event in events[..end].iter().rev().filter(|event| visible(event)) {
            let event_mode = event
                .data
                .get("message_mode")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if mode != "all" && event_mode != mode {
                continue;
            }
            if !sender.is_empty() && event.by != sender {
                continue;
            }
            // The same rule readers get everywhere else: every whitespace-separated
            // term must occur in the message's visible text. Quoted originals are not
            // searched: the original is in the same ledger and matches there.
            if !terms.is_empty() {
                let searchable = super::messaging_query::searchable_text(event);
                if !terms.iter().all(|term| searchable.contains(term)) {
                    continue;
                }
            }
            matches.push(event.clone());
            if matches.len() > limit {
                break;
            }
        }
        let has_more = matches.len() > limit;
        matches.truncate(limit);
        Ok::<_, OpError>((matches, has_more))
    })
    .map_err(OpError::io)??;
    object(json!({"messages":result.0,"has_more":result.1}))
}

/// Chet reads as the user but signs as Chet. The user's history also holds what
/// Chet wrote, or it could not look up its own answers. In a copied Group only
/// a recorded answer still counts as Chet's.
fn chet_wrote(group: &GroupDoc, event: &Event, actor_id: &str) -> bool {
    actor_id == "user"
        && (actors::has_current_chet_provenance(group, event)
            || user_requests::is_chet_answer(event))
}

fn history_event(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    event_id: &str,
    request: &DaemonRequest,
    with_obligation_status: bool,
) -> OpResult {
    let path = crate::dispatch::store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let event = ledger::inspect_status(&path, |events, positions, generations| {
        let generation = if actor_id == "user" {
            0
        } else {
            generations.get(actor_id).copied().unwrap_or(0)
        };
        let readable = |event: &Event| {
            super::event_prefix::readable_by(group, event, actor_id)
                || chet_wrote(group, event, actor_id)
        };
        match positions.get(event_id) {
            Some(index) => Ok(events
                .get(*index)
                .filter(|event| *index >= generation && readable(event))
                .cloned()),
            // Only an ID that matches no event exactly is read as the short
            // `(reply:<id>)` hint the delivery header prints.
            None if super::event_prefix::is_prefix(event_id) => {
                super::event_prefix::resolve(events, generation, event_id, readable)
                    .map(|event| event.cloned())
            }
            None => Ok(None),
        }
    })
    .map_err(OpError::io)??
    .ok_or_else(|| {
        OpError::new(
            "event_not_found",
            "Message is unavailable in this Actor's history",
        )
    })?;
    // Render after releasing the ledger reader: Mail context may inspect the
    // same ledger. This is a read, never a delivery claim or Mail consumption.
    let batch = std::slice::from_ref(&event);
    let mut context = inbox::delivery_context(home, group, actor_id, batch).unwrap_or_default();
    let mut result = json!({"messages":[event],"has_more":false});
    if with_obligation_status && event.kind == "chat.message" {
        // The text and explicit status must agree even if a cancellation
        // arrived between the Inbox snapshot and this lookup.
        context.closed_replies.clear();
        let mut statuses = super::messaging_status::for_events(
            home,
            &group.group_id,
            std::slice::from_ref(&event.id),
            false,
        )?;
        if let Some(Value::Object(obligations)) = statuses
            .get_mut(&event.id)
            .and_then(|status| status.get_mut("obligation_status"))
        {
            if event.by != actor_id
                && let Some(status) = obligations.get(actor_id)
                && (status["replied"] == true || status["cancelled"] == true)
            {
                context.closed_replies.insert(&event.id);
            }
            let user = string_arg(request, "by").is_none_or(|by| by == "user");
            if !user {
                if event.by != actor_id {
                    obligations.retain(|id, _| id == actor_id);
                }
                for status in obligations.values_mut() {
                    if let Some(fields) = status.as_object_mut() {
                        fields.remove("delivery_reason");
                        fields.remove("delivery_reason_code");
                    }
                }
            }
            result["obligation_status"] = json!(obligations);
        }
    }
    let mut delivery_text =
        super::actor_delivery_render::render_with_context(group, batch, &context);
    if let Some(actor) = cccc_core::actors::find(group, actor_id)
        .filter(|actor| !actor.external_session_id.is_empty())
        && let Some(text) = delivery_text.as_mut()
    {
        let own_read = request.args.get("by").and_then(Value::as_str) == Some(actor_id);
        if own_read
            && event_id == event.id
            && actor.runtime == cccc_contracts::ActorRuntime::Claude
            && super::team_rules::preference_applies(group, actor, batch)
            && super::team_rules::take_read(home, &group.group_id, actor, &event.id)
            && request
                .args
                .get("_cccc_constraint_actions")
                .and_then(Value::as_bool)
                == Some(true)
        {
            text.push_str("\n\n");
            text.push_str(super::team_rules::RECORD_PREFERENCE);
        }
        let notice = own_read
            .then(|| {
                super::mcp_identity_notice::for_read(
                    home,
                    &group.group_id,
                    actor,
                    request.args.get("_cccc_mcp_identity"),
                )
            })
            .flatten();
        let preamble = super::actor_delivery_preamble::render(home, group, actor);
        let include_preamble = !own_read
            || super::local_sessions::session_marker(home, &actor.external_session_id)
                .map(|session| {
                    let marker = super::actor_delivery_preamble::native_marker(
                        &session,
                        chrono::Utc::now().timestamp(),
                        &preamble,
                    );
                    super::actor_delivery_preamble::NativeStamp::new(home, group, actor, &marker)
                        .include_on_read()
                })
                .unwrap_or(true);
        let header = if include_preamble {
            preamble
        } else {
            super::actor_delivery_preamble::receiving_context(group, actor)
        };
        *text = format!(
            "{}{}\n\n{text}",
            notice.map_or_else(String::new, |notice| format!("{notice}\n\n")),
            header
        );
    }
    result["delivery_text"] = json!(delivery_text);
    object(result)
}

fn limit(request: &DaemonRequest) -> Result<usize, OpError> {
    bounded_limit(request, 200)
}

fn history_limit(request: &DaemonRequest) -> Result<usize, OpError> {
    bounded_limit(request, 100)
}

fn bounded_limit(request: &DaemonRequest, maximum: u64) -> Result<usize, OpError> {
    let Some(value) = request.args.get("limit") else {
        return Ok(50);
    };
    let Some(limit) = value.as_u64() else {
        return Err(OpError::new(
            "invalid_limit",
            format!("limit must be an integer between 1 and {maximum}"),
        ));
    };
    if !(1..=maximum).contains(&limit) {
        return Err(OpError::new(
            "invalid_limit",
            format!("limit must be an integer between 1 and {maximum}"),
        ));
    }
    usize::try_from(limit).map_err(OpError::invalid)
}

fn peek_cursor_value(home: &HomeLayout, group_id: &str, actor_id: &str) -> Result<Value, OpError> {
    let (event_id, ts, _updated_at) =
        inbox::cursor_details(home, group_id, actor_id).map_err(OpError::io)?;
    Ok(json!({"event_id":event_id,"ts":ts}))
}

fn authorize(group: &GroupDoc, request: &DaemonRequest, actor_id: &str) -> Result<(), OpError> {
    permissions::require_inbox(
        group,
        &string_arg(request, "by").unwrap_or_else(|| "user".into()),
        actor_id,
    )
    .map_err(OpError::invalid)
}

fn require_actor_inbox(actor_id: &str) -> Result<(), OpError> {
    if matches!(actor_id.trim(), "user" | "@user") {
        return Err(OpError::new(
            "invalid_inbox_recipient",
            "Inbox is only available for agents",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{history, history_limit, limit};
    use cccc_contracts::{Actor, DaemonRequest, Event, local_session::LocalSessionRuntime};
    use cccc_core::{GroupStore, HomeLayout, actors, inbox, ledger, local_sessions};
    use serde_json::{Map, Value, json};

    fn request(value: Value) -> DaemonRequest {
        DaemonRequest {
            v: 1,
            op: "inbox_read".into(),
            args: json!({"limit":value})
                .as_object()
                .cloned()
                .unwrap_or_else(Map::new),
        }
    }

    #[test]
    fn what_a_member_told_only_the_user_stays_out_of_every_other_agents_history() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("private", "").expect("group");
        for id in ["lead", "member", "other"] {
            actors::add(&mut group, Actor::new(id)).expect("actor");
        }
        store.save(&group).expect("save group");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "member".into();
        event.data = json!({"to":["user"],"text":"private fixture","message_mode":"send"})
            .as_object()
            .expect("data")
            .clone();
        let path = store.ledger_path(&group.group_id).expect("ledger");
        ledger::append(&path, &event).expect("append");
        let read = |by: &str, actor_id: &str| {
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args: json!({"group_id":group.group_id,"actor_id":actor_id,"by":by})
                        .as_object()
                        .expect("args")
                        .clone(),
                },
            )
        };
        let found = |result: Map<String, Value>| result["messages"] != json!([]);
        for by in ["lead", "other"] {
            for target in ["user", "member"] {
                assert!(read(by, target).is_err(), "{by} read {target}");
            }
            assert!(!found(read(by, by).expect("own history")), "{by}");
        }
        assert!(found(
            read("member", "member").expect("the sender's own history")
        ));
        assert!(found(read("user", "user").expect("the user's history")));
        assert!(found(
            read("user", "member").expect("the user reads any member")
        ));

        // The exact read is a separate branch and must agree.
        let exact = |by: &str, actor_id: &str| {
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args: json!({"group_id":group.group_id,"actor_id":actor_id,"by":by,
                        "event_id":event.id,"with_obligation_status":true})
                    .as_object()
                    .expect("args")
                    .clone(),
                },
            )
        };
        for (by, target) in [
            ("lead", "user"),
            ("lead", "member"),
            ("lead", "lead"),
            ("other", "user"),
            ("other", "member"),
        ] {
            assert!(exact(by, target).is_err(), "{by} read {target}");
        }
        exact("member", "member").expect("the sender reads its message");
        exact("user", "user").expect("the user reads the message");

        // The Foreman still reads what was sent to it.
        let mut own = Event::new("chat.message", &group.group_id);
        own.by = "member".into();
        own.data = json!({"to":["lead"],"text":"status","message_mode":"send"})
            .as_object()
            .expect("data")
            .clone();
        ledger::append(&path, &own).expect("append");
        assert!(found(
            read("lead", "lead").expect("the Foreman's own history")
        ));
    }

    #[test]
    fn the_users_history_holds_what_chet_wrote_in_this_group() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("while the user is away", "").expect("group");
        for id in ["lead", "peer"] {
            actors::add(&mut group, Actor::new(id)).expect("actor");
        }
        store.save(&group).expect("save group");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let append = |by: &str, to: &str, generation: &str, for_user: bool| {
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = by.into();
            event.data = json!({"to":[to],"text":"fixture","message_mode":"send"})
                .as_object()
                .expect("data")
                .clone();
            if !generation.is_empty() {
                let field = cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD;
                event.data.insert(field.into(), json!(generation));
            }
            if for_user {
                let field = cccc_core::user_requests::CHET_ANSWER_FOR_FIELD;
                event.data.insert(field.into(), json!("user"));
            }
            ledger::append(&path, &event).expect("append");
            event.id
        };
        let chet = actors::CHET_SERVICE_PRINCIPAL;
        let here = cccc_core::connect_groups::generation(&group);
        let kept = [
            append(chet, "lead", &here, true),
            append(chet, "lead", &here, false),
            append(chet, "lead", "the copied Group", true),
        ];
        // A question for Chet is not one for the user.
        let left_out = [
            append("lead", chet, "", false),
            append(chet, "lead", "the copied Group", false),
            append(chet, "lead", "", false),
        ];
        let read = |by: &str, actor_id: &str, more: Value| {
            let mut args = json!({"group_id":group.group_id,"actor_id":actor_id,"by":by})
                .as_object()
                .expect("args")
                .clone();
            args.extend(more.as_object().expect("more args").clone());
            let request = DaemonRequest {
                v: 1,
                op: "message_history".into(),
                args,
            };
            history(&home, &request).map(|result| {
                let mut ids: Vec<_> = result["messages"]
                    .as_array()
                    .expect("messages")
                    .iter()
                    .map(|event| event["id"].as_str().expect("id").to_owned())
                    .collect();
                ids.reverse();
                ids
            })
        };
        assert_eq!(read("user", "user", json!({})).expect("list"), kept);
        let own = read("user", "user", json!({"sender":chet})).expect("Chet's messages");
        assert_eq!(own, kept);
        // The exact read is a separate branch and must agree.
        for id in &kept {
            let exact = read("user", "user", json!({"event_id":id})).expect("exact read");
            assert_eq!(exact, std::slice::from_ref(id));
        }
        for id in &left_out {
            assert!(read("user", "user", json!({"event_id":id})).is_err());
        }
        // It depends on whose history is read, not on who reads it.
        for by in ["user", "peer"] {
            assert!(read(by, "peer", json!({})).expect("the peer's").is_empty());
            for id in &kept {
                assert!(read(by, "peer", json!({"event_id":id})).is_err(), "{by}");
            }
        }
    }

    #[test]
    fn a_closed_request_loses_only_its_recipients_reply_marker() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("questions", "").expect("group");
        for id in ["sender", "a", "b"] {
            actors::add(&mut group, Actor::new(id)).expect("actor");
        }
        store.save(&group).expect("save");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let append = |kind: &str, by: &str, data: Value| {
            let mut e = Event::new(kind, &group.group_id);
            e.by = by.into();
            e.data = data.as_object().expect("event data").clone();
            ledger::append(&path, &e).expect("append");
            e
        };
        let ask = |body: &str| {
            append(
                "chat.message",
                "sender",
                json!({"to":["a","b"],"text":body,"message_mode":"request_reply"}),
            )
        };
        let first = ask("first");
        let next = ask("next");
        let check = |source: &Event, actor: &str, required: bool| {
            for with_status in [false, true] {
                let result = history(
                    &home,
                    &DaemonRequest {
                        v: 1,
                        op: "message_history".into(),
                        args: json!({"by":actor,"actor_id":actor,"group_id":group.group_id,
                        "event_id":source.id,"with_obligation_status":with_status})
                        .as_object()
                        .expect("history args")
                        .clone(),
                    },
                )
                .expect("read history");
                assert_eq!(
                    result["messages"][0]["data"]["message_mode"],
                    "request_reply"
                );
                let line = result["delivery_text"]
                    .as_str()
                    .expect("delivery text")
                    .lines()
                    .next()
                    .expect("header");
                assert_eq!(
                    line.contains(" reply_required]"),
                    required,
                    "{actor}: {line}"
                );
                assert_eq!(result.get("obligation_status").is_some(), with_status);
                if with_status && actor != "sender" {
                    let status = &result["obligation_status"][actor];
                    assert_eq!(status["reply_requested"], true);
                    assert_eq!(
                        status["replied"] == true || status["cancelled"] == true,
                        !required
                    );
                }
            }
        };
        let question = append(
            "chat.message",
            "sender",
            json!({"to":["user"],"text":"ok?","message_mode":"request_reply"}),
        );
        check(&question, "user", true);
        append(
            "chat.message",
            actors::CHET_SERVICE_PRINCIPAL,
            json!({
                "reply_to":question.id,"to":["sender"],"text":"yes",
                (cccc_core::user_requests::CHET_ANSWER_FOR_FIELD):"user",
                (cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD):"test"
            }),
        );
        check(&question, "user", false);
        check(&first, "a", true);
        append(
            "chat.message",
            "a",
            json!({"to":["sender"],"text":"ok","reply_to":first.id}),
        );
        check(&first, "a", false);
        check(&first, "b", true);
        append(
            "chat.reply_request.cancelled",
            "sender",
            json!({"source_event_id":first.id}),
        );
        check(&first, "b", false);
        check(&first, "sender", true);
        append(
            "chat.message",
            "b",
            json!({"to":["sender"],"text":"late","reply_to":first.id}),
        );
        check(&first, "b", false);
        append(
            "chat.message",
            "sender",
            json!({"to":["b"],"text":"note","message_mode":"mail"}),
        );
        let rendered = super::super::actor_delivery_render::render_batch_with_mail_context(
            &home,
            &group,
            "b",
            &[first, next],
        )
        .expect("mixed batch");
        assert!(rendered.contains("]: first"));
        assert!(!rendered.contains("reply_required]: first"));
        assert!(rendered.contains("reply_required]: next"));
        assert!(rendered.contains("MAIL PENDING: 1 item."));
    }

    #[test]
    fn exact_history_limits_delivery_evidence_to_the_callers_message_direction() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("receipts", "").expect("group");
        for id in ["sender", "terminal", "structured", "outside"] {
            actors::add(&mut group, Actor::new(id)).expect("actor");
        }
        store.save(&group).expect("save");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "sender".into();
        event.data = json!({"to":["terminal","structured"],"text":"hello","message_mode":"send"})
            .as_object()
            .expect("message")
            .clone();
        ledger::append(&path, &event).expect("append");
        for (recipient, evidence) in [
            ("terminal", "terminal_written"),
            ("structured", "channel_accepted"),
        ] {
            let mut receipt = Event::new("runtime.delivery", &group.group_id);
            receipt.by = "system".into();
            receipt.data = json!({
                "actor_id":recipient,"source_event_id":event.id,"state":"accepted",
                "delivery_evidence":evidence,"reason":"fixture diagnostics"
            })
            .as_object()
            .expect("receipt")
            .clone();
            ledger::append(&path, &receipt).expect("append receipt");
        }
        let read = |by: &str, actor_id: &str, include: bool| {
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args: json!({
                        "group_id":group.group_id,"event_id":event.id,
                        "by":by,"actor_id":actor_id,"with_obligation_status":include
                    })
                    .as_object()
                    .expect("request")
                    .clone(),
                },
            )
        };
        let own = read("terminal", "terminal", true).expect("incoming message");
        let recipients = own["obligation_status"].as_object().expect("recipient map");
        assert_eq!(recipients.len(), 1);
        assert_eq!(
            recipients["terminal"]["delivery_evidence"],
            "terminal_written"
        );
        assert!(recipients["terminal"].get("delivery_reason").is_none());

        let outgoing = read("sender", "sender", true).expect("outgoing message");
        assert_eq!(
            outgoing["obligation_status"]["structured"]["delivery_evidence"],
            "channel_accepted"
        );
        assert!(
            outgoing["obligation_status"]["structured"]
                .get("delivery_reason")
                .is_none()
        );

        let user = read("user", "terminal", true).expect("operator view");
        assert_eq!(
            user["obligation_status"]["structured"]["delivery_reason"],
            "fixture diagnostics"
        );
        let mut failed = Event::new("runtime.delivery", &group.group_id);
        failed.by = "system".into();
        failed.data = json!({
            "actor_id":"structured","source_event_id":event.id,"state":"failed",
            "reason":"fixture diagnostics","reason_code":"agent_not_running"
        })
        .as_object()
        .expect("receipt")
        .clone();
        ledger::append(&path, &failed).expect("append receipt");
        for principal in ["sender", "structured"] {
            let agent = read(principal, principal, true).expect("agent view");
            let status = &agent["obligation_status"]["structured"];
            assert_eq!(status["delivery_state"], "failed");
            assert!(status.get("delivery_reason").is_none());
            assert!(status.get("delivery_reason_code").is_none());
        }
        let user = read("user", "structured", true).expect("operator view");
        assert_eq!(
            user["obligation_status"]["structured"]["delivery_reason_code"],
            "agent_not_running"
        );
        assert!(read("outside", "outside", true).is_err());
        assert!(read("terminal", "structured", true).is_err());
        assert!(
            !read("terminal", "terminal", false)
                .expect("normal exact history")
                .contains_key("obligation_status")
        );
    }

    #[test]
    fn limits_reject_non_integer_and_out_of_range_values() {
        for value in [json!(true), json!("2"), json!(1.5), json!(0), json!(201)] {
            assert!(limit(&request(value)).is_err());
        }
        for value in [json!(true), json!("2"), json!(1.5), json!(0), json!(101)] {
            assert!(history_limit(&request(value)).is_err());
        }
        assert_eq!(limit(&request(json!(200))).expect("read limit"), 200);
        assert_eq!(
            history_limit(&request(json!(100))).expect("history limit"),
            100
        );
    }

    #[test]
    fn history_pages_walk_back_from_the_newest_message_or_the_oldest_visible_anchor() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("paging", "").expect("group");
        for id in ["reader", "other"] {
            actors::add(&mut group, Actor::new(id)).expect("actor");
        }
        store.save(&group).expect("save group");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let append = |kind: &str, by: &str, data: Value| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = by.into();
            event.data = data.as_object().expect("data").clone();
            ledger::append(&path, &event).expect("append");
            event
        };
        let chat = |by: &str, to: &str, mode: &str, text: &str| {
            append(
                "chat.message",
                by,
                json!({"to":[to],"text":text,"message_mode":mode}),
            )
        };
        let before_join = chat("user", "reader", "send", "update before joining");
        append("actor.add", "user", json!({"actor":{"id":"reader"}}));
        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        for index in 0..12 {
            let mode = ["send", "mail", "request_reply"][index % 3];
            visible.push(if index % 4 == 0 {
                chat("reader", "other", mode, &format!("note {index}"))
            } else {
                chat("user", "reader", mode, &format!("update {index}"))
            });
            hidden.push(chat("user", "other", mode, &format!("update {index}")));
            append("runtime.delivery", "system", json!({}));
        }
        let read = |args: Value| {
            let mut request = json!({"group_id":group.group_id,"actor_id":"reader","by":"reader"});
            let fields = request.as_object_mut().expect("request");
            fields.extend(args.as_object().expect("args").clone());
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args: fields.clone(),
                },
            )
        };
        let page = |args: Value| {
            let result = read(args).expect("page");
            let ids = result["messages"]
                .as_array()
                .expect("messages")
                .iter()
                .map(|event| event["id"].as_str().expect("id").to_owned())
                .collect::<Vec<_>>();
            (ids, result["has_more"].as_bool().expect("has_more"))
        };
        // A page holds the matching visible messages before the anchor, newest first.
        let expected = |messages: &[Event], filter: &dyn Fn(&Event) -> bool, limit: usize| {
            let matching = messages
                .iter()
                .rev()
                .filter(|event| filter(event))
                .map(|event| event.id.clone())
                .collect::<Vec<_>>();
            let has_more = matching.len() > limit;
            (
                matching.into_iter().take(limit).collect::<Vec<_>>(),
                has_more,
            )
        };
        let text = |event: &Event| event.data["text"].as_str().expect("text").to_owned();
        type Filter<'a> = &'a dyn Fn(&Event) -> bool;
        let filters: [(Value, Filter<'_>); 4] = [
            (json!({}), &|_| true),
            (json!({"mode":"mail"}), &|event| {
                event.data["message_mode"] == "mail"
            }),
            (json!({"sender":"user"}), &|event| event.by == "user"),
            (json!({"query":"UPDATE 1"}), &|event| {
                text(event).contains("update") && text(event).contains('1')
            }),
        ];
        for (args, filter) in &filters {
            for limit in 1..=visible.len() + 1 {
                let mut latest = args.clone();
                latest["limit"] = json!(limit);
                assert_eq!(
                    page(latest.clone()),
                    expected(&visible, filter, limit),
                    "{latest}"
                );
                for (index, anchor) in visible.iter().enumerate() {
                    let mut older = latest.clone();
                    older["before_event_id"] = json!(anchor.id);
                    assert_eq!(
                        page(older.clone()),
                        expected(&visible[..index], filter, limit),
                        "{older}"
                    );
                }
            }
        }

        // An anchor the reader cannot see, one from before it joined, a notice,
        // or a short ID (which only the exact read resolves) is not found.
        let notice = append(
            "system.notify",
            "system",
            json!({"kind":"info","target_actor_id":"reader","text":"notice"}),
        );
        for anchor in [
            hidden[3].id.as_str(),
            before_join.id.as_str(),
            notice.id.as_str(),
            &visible[2].id[..8],
            "missing",
        ] {
            let error = read(json!({"before_event_id":anchor})).expect_err(anchor);
            assert_eq!(error.code, "event_not_found", "{anchor}");
        }

        // A repeated ID anchors at its oldest copy the reader can see.
        ledger::append(&path, &visible[5]).expect("repeat a visible ID");
        let mut shown = hidden[7].clone();
        shown.data.insert("to".into(), json!(["reader"]));
        ledger::append(&path, &shown).expect("repeat a hidden ID for the reader");
        let all_before = |anchor: &str| page(json!({"before_event_id":anchor,"limit":100})).0;
        assert_eq!(
            all_before(&visible[5].id),
            expected(&visible[..5], &|_: &Event| true, 100).0
        );
        let mut seen = visible.clone();
        seen.push(visible[5].clone());
        assert_eq!(
            all_before(&hidden[7].id),
            expected(&seen, &|_: &Event| true, 100).0
        );
    }

    #[test]
    fn query_terms_match_visible_text_like_every_other_reader() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("query-terms", "").expect("group");
        actors::add(&mut group, Actor::new("reader")).expect("actor");
        store.save(&group).expect("save group");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let append = |data: Value| {
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = "user".into();
            event.data = data.as_object().expect("data").clone();
            ledger::append(&path, &event).expect("append");
            event
        };
        let message = |text: &str, extra: Value| {
            let mut data = json!({"to":["reader"],"text":text,"message_mode":"send"});
            data.as_object_mut()
                .expect("message")
                .extend(extra.as_object().expect("extra").clone());
            append(data)
        };
        let plain = message("fix the bug", json!({}));
        let quoted_only = message(
            "look at this",
            json!({"quote_text":"asecretphrase hidden in the quote"}),
        );
        let read = |query: &str| {
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args: json!({"group_id":group.group_id,"actor_id":"reader","by":"reader","query":query})
                        .as_object()
                        .expect("args")
                        .clone(),
                },
            )
            .expect("history")["messages"]
                .as_array()
                .expect("messages")
                .iter()
                .map(|event| event["id"].as_str().expect("id").to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read("bug fix"),
            vec![plain.id.clone()],
            "whitespace-separated terms match in any order, as ledger_search does"
        );
        let no_quote = read("asecretphrase");
        assert!(
            !no_quote.contains(&quoted_only.id),
            "quoted originals are not searched: the original matches in its own message"
        );
    }

    #[test]
    fn native_exact_history_reports_unverified_client_without_consuming_delivery() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("layout");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("history", "").expect("group");
        let mut actor = Actor::new("peer");
        actor.external_session_id = "codex:fixture".into();
        actors::add(&mut group, actor).expect("actor");
        store.save(&group).expect("save group");
        local_sessions::write(
            &home,
            local_sessions::NativeSession {
                source_id: "codex:fixture".into(),
                runtime: LocalSessionRuntime::Codex,
                native_session_id: "fixture".into(),
                host: local_sessions::NativeHost::capture(std::process::id()).expect("host"),
                cwd: temp.path().to_string_lossy().into_owned(),
                title: "Fixture".into(),
                origin: None,
                revision: "revision-one".into(),
                context_epoch: 0,
                codex_home: None,
                codex_can_receive: false,
                codex_program: None,
                claude_config_dir: None,
                pi_agent_dir: None,
                opencode_config_dir: None,
                opencode_server: None,
                retired: None,
            },
        )
        .expect("session");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = json!({"to":["peer"],"text":"fixture message","message_mode":"send"})
            .as_object()
            .expect("data")
            .clone();
        let path = store.ledger_path(&group.group_id).expect("ledger");
        ledger::append(&path, &event).expect("append");
        let before = std::fs::read(&path).expect("ledger before");
        let cursor = inbox::cursor_details(&home, &group.group_id, "peer").expect("cursor");
        let read = |by: &str, identity: Option<Value>| {
            let mut args =
                json!({"group_id":group.group_id,"actor_id":"peer","by":by,"event_id":event.id})
                    .as_object()
                    .expect("args")
                    .clone();
            if let Some(identity) = identity {
                args.insert("_cccc_mcp_identity".into(), identity);
            }
            history(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: "message_history".into(),
                    args,
                },
            )
            .expect("history")
        };
        // Completeness, not equality with the embedding test process, controls
        // this missing-client-identity notice.
        let reported = json!({"version":env!("CARGO_PKG_VERSION"),"source_id":"fixture-source"});
        assert!(
            !read("peer", Some(reported))["delivery_text"]
                .as_str()
                .expect("text")
                .contains("source identity")
        );
        assert!(
            !read("user", None)["delivery_text"]
                .as_str()
                .expect("text")
                .contains("source identity")
        );
        let first = read("peer", None);
        assert!(
            first["delivery_text"]
                .as_str()
                .expect("text")
                .contains("client did not report")
        );
        assert_eq!(first["messages"][0]["id"], event.id);
        assert!(
            !read("peer", None)["delivery_text"]
                .as_str()
                .expect("text")
                .contains("client did not report")
        );
        assert_eq!(std::fs::read(&path).expect("ledger after"), before);
        assert_eq!(
            inbox::cursor_details(&home, &group.group_id, "peer").expect("cursor"),
            cursor
        );
    }
}
