use super::super::user_steps;
use cccc_contracts::{ActorRole, DaemonRequest, Event};
use cccc_core::context::{ContextDoc, ContextStore};
use cccc_core::{HomeLayout, actors};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, first_non_blank_arg, object, required_arg, string_arg};

pub(super) fn handle(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    send_tracked(home, request, super::send_local_session)
}

fn send_tracked(
    home: &HomeLayout,
    request: &DaemonRequest,
    send: impl FnOnce(&HomeLayout, &DaemonRequest) -> OpResult,
) -> OpResult {
    super::reject_host_provenance(&request.args)?;
    let group_id = required_arg(request, "group_id")?.trim().to_owned();
    let by = first_non_blank_arg(request, &["by"]).unwrap_or_else(|| "user".into());
    let text = string_arg(request, "text")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let title = first_non_blank_arg(request, &["title"]).unwrap_or_else(|| compact(&text, 120));
    if title.is_empty() {
        return Err(OpError::new(
            "missing_title",
            "tracked_send requires a title or non-empty text",
        ));
    }
    if text.trim().is_empty() {
        return Err(OpError::new(
            "empty_message",
            "tracked_send message text cannot be empty",
        ));
    }
    if ["priority", "message_priority", "reply_required"]
        .iter()
        .any(|field| request.args.contains_key(*field))
    {
        return Err(OpError::new(
            "unsupported_message_fields",
            "tracked_send uses fixed message_mode=send; use task_priority for the task and omit priority/message_priority/reply_required",
        ));
    }

    let mut normalized_request = request.clone();
    normalized_request
        .args
        .insert("group_id".into(), json!(group_id));
    normalized_request.args.insert("by".into(), json!(by));
    normalized_request.args.insert("text".into(), json!(text));
    normalized_request.args.insert(
        "to".into(),
        Value::Array(normalize_to(request.args.get("to"))),
    );
    normalized_request.args.insert(
        "refs".into(),
        Value::Array(normalize_refs(request.args.get("refs"))),
    );
    let request = &normalized_request;
    let group = super::load(home, request)?;
    let message_by = super::effective_message_author(home, request, &by)?;
    let key =
        first_non_blank_arg(request, &["idempotency_key", "client_request_id"]).unwrap_or_default();
    let client_id = if key.is_empty() {
        String::new()
    } else {
        super::super::message_idempotency::tracked_client_id(&group_id, &by, &key)
    };
    if !client_id.is_empty()
        && let Some(event) = super::super::message_idempotency::find(
            home,
            &group_id,
            "chat.message",
            &message_by,
            &Map::from_iter([("client_id".into(), json!(client_id))]),
        )
        .map_err(super::super::message_idempotency::not_checked)?
    {
        return replayed(event);
    }
    // Match the ordinary send gate before creating a durable task. This keeps
    // recipient, scope, attachment, and peer-insight failures side-effect free.
    let preflight = message_request(request, &client_id);
    let mut data: Map<String, Value> = preflight
        .args
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "group_id" | "by"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    super::message_validation::normalize(home, &group, Some(&by), &mut data)?;
    super::super::messaging_recipients::normalize_chat_data(&group, &message_by, &mut data, false)?;
    let task_assignee = assignee(request, &data, &group);
    authorize_task_create(&group, &by, &task_assignee)?;

    let contexts = ContextStore::new(home.clone()).map_err(OpError::io)?;
    let document = contexts.load(&group_id).map_err(OpError::io)?;
    let existing = (!client_id.is_empty())
        .then(|| find_task(&document, &client_id))
        .flatten()
        .cloned();
    let (task, context_result, task_created) = if let Some(task) = existing {
        (task, Value::Null, false)
    } else {
        let operation = task_operation(request, &title, &text, &client_id, &task_assignee);
        // Validated here rather than before the existing-task lookup above: a replayed
        // request writes nothing and must stay valid even after its original holder retired.
        let holder_ids: std::collections::BTreeSet<String> = group
            .actors
            .iter()
            .map(|actor| actor.id.clone())
            .chain(["user".to_owned()])
            .collect();
        super::super::context::validate_task_holders(&document, &operation, &holder_ids, &by)?;
        let result = contexts
            .sync(&group_id, &[operation], None, &by, false)
            .map_err(OpError::invalid)?;
        super::super::context::append_sync(home, &group_id, &by, &result)?;
        let task = if client_id.is_empty() {
            result.context.tasks.last()
        } else {
            find_task(&result.context, &client_id)
        }
        .cloned()
        .ok_or_else(|| {
            OpError::new(
                "tracked_send_task_missing",
                "task.create succeeded but did not return a task_id",
            )
        })?;
        let context_result = json!({
            "task": task,
            "version": result.version,
            "changes": result.changes,
            "dry_run": result.dry_run,
            "review_due": null,
        });
        (task, context_result, true)
    };
    let task_id = task
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let task_ref = task_reference(&task);
    let mut forwarded = message_request(request, &client_id);
    let mut refs = forwarded
        .args
        .remove("refs")
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    refs.push(task_ref.clone());
    forwarded.args.insert("refs".into(), Value::Array(refs));

    let mut result = match send(home, &forwarded) {
        Ok(mut sent) => {
            let event = sent.remove("event").unwrap_or(Value::Null);
            let mut result = object(json!({
                "task_id":task_id,
                "task_ref":task_ref,
                "context_result":context_result,
                "event_id":event.get("id").and_then(Value::as_str).unwrap_or_default(),
                "event":event,
                "message_mode":"send",
                "task_created":task_created,
                "message_sent":true,
                "partial_failure":false,
                "replayed":false,
                "recovered_from_partial_failure":!task_created,
            }))?;
            for key in ["send_recipient_advisories", "send_advisory"] {
                if let Some(value) = sent.remove(key) {
                    result.insert(key.into(), value);
                }
            }
            Ok(result)
        }
        Err(error) => object(json!({
            "task_id":task_id,
            "task_ref":task_ref,
            "context_result":context_result,
            "task_created":task_created,
            "message_sent":false,
            "partial_failure":true,
            "message_error":{"code":error.code,"message":error.message,"details":error.details},
            "recovered_from_partial_failure":false,
        })),
    }?;
    if user_steps::missing(&task) {
        // The event ID does not exist when we create the task. A delivered
        // message stays delivered if a concurrent edit wins the second write.
        let sent = result
            .get("event")
            .and_then(|v| serde_json::from_value::<Event>(v.clone()).ok());
        if let Some(event) =
            sent.filter(|e| user_steps::ordinary(e) && recipients(e.data.get("to")).len() == 1)
        {
            let op = object(json!({"op":"task.update","task_id":task_id,
                "if_task_rev":task.get("rev"),"user_instructions":[event.id]}))?;
            match contexts.sync(&group_id, &[op], None, &by, false) {
                Ok(attached) => {
                    let updated = attached
                        .context
                        .tasks
                        .iter()
                        .find(|t| t.get("id").and_then(Value::as_str) == Some(&task_id));
                    result.insert("instructions_attached".into(), json!(true));
                    if let Some(Value::Object(info)) = result.get_mut("context_result") {
                        info.insert("task".into(), json!(updated));
                        info.insert("version".into(), json!(&attached.version));
                    }
                    if let Err(err) =
                        super::super::context::append_sync(home, &group_id, &by, &attached)
                    {
                        result.insert("context_event_error".into(), json!(err.code));
                    }
                }
                Err(_) => {
                    result.insert("instructions_attached".into(), json!(false));
                }
            }
        } else if task_created {
            result.insert(
                "task_warnings".into(),
                json!([user_steps::warning(&task_id)]),
            );
        }
    }
    Ok(result)
}

fn task_operation(
    request: &DaemonRequest,
    title: &str,
    text: &str,
    client_id: &str,
    assignee: &str,
) -> Map<String, Value> {
    let mut task = Map::from_iter([
        ("op".into(), json!("task.create")),
        ("title".into(), json!(title)),
        (
            "outcome".into(),
            json!(
                first_non_blank_arg(request, &["outcome", "goal"]).unwrap_or_else(|| text.into())
            ),
        ),
        (
            "status".into(),
            json!(first_non_blank_arg(request, &["status"]).unwrap_or_else(|| "planned".into())),
        ),
        (
            "priority".into(),
            json!(
                first_non_blank_arg(request, &["task_priority"]).unwrap_or_else(|| "normal".into())
            ),
        ),
        (
            "waiting_on".into(),
            json!(
                first_non_blank_arg(request, &["waiting_on"]).unwrap_or_else(|| {
                    if assignee.is_empty() {
                        "none".into()
                    } else {
                        "actor".into()
                    }
                })
            ),
        ),
        (
            "task_type".into(),
            json!(
                first_non_blank_arg(request, &["task_type"]).unwrap_or_else(|| "standard".into())
            ),
        ),
    ]);
    if !client_id.is_empty() {
        task.insert("client_request_id".into(), json!(client_id));
    }
    for key in ["notes", "handoff_to"] {
        if let Some(value) = first_non_blank_arg(request, &[key]) {
            task.insert(key.into(), json!(value));
        }
    }
    if let Some(value) = request
        .args
        .get("blocked_by")
        .filter(|value| !value.is_null())
    {
        task.insert("blocked_by".into(), value.clone());
    }
    if let Some(checklist) = normalize_checklist(request.args.get("checklist")) {
        task.insert("checklist".into(), checklist);
    }
    if !assignee.is_empty() {
        task.insert("assignee".into(), json!(assignee));
    }
    task
}

/// The explicit assignee, or else the one recipient named without `@`, taken as resolved so a
/// member addressed by its title holds the task under its actor ID. `@` tokens (selectors and
/// mentions) and the user leave the task unassigned.
fn assignee(
    request: &DaemonRequest,
    resolved: &Map<String, Value>,
    group: &cccc_core::GroupDoc,
) -> String {
    if let Some(value) = first_non_blank_arg(request, &["assignee"]) {
        return value;
    }
    match (
        recipients(request.args.get("to")).as_slice(),
        recipients(resolved.get("to")).as_slice(),
    ) {
        ([named], [only])
            if !named.starts_with('@') && group.actors.iter().any(|actor| actor.id == *only) =>
        {
            (*only).into()
        }
        _ => String::new(),
    }
}

fn recipients(to: Option<&Value>) -> Vec<&str> {
    to.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect()
}

fn message_request(request: &DaemonRequest, client_id: &str) -> DaemonRequest {
    let mut args = Map::new();
    for key in [
        "group_id",
        "by",
        "text",
        "to",
        "path",
        "format",
        "refs",
        "attachments",
        "insight",
        "require_peer_insight",
        "suggested_user_message",
        cccc_core::voice_notifications::ORIGIN_ARG,
        cccc_core::actors::CHET_WEB_ADMISSION_ARG,
    ] {
        if let Some(value) = request.args.get(key) {
            args.insert(key.into(), value.clone());
        }
    }
    args.insert("message_mode".into(), json!("send"));
    if !client_id.is_empty() {
        args.insert("client_id".into(), json!(client_id));
    }
    DaemonRequest {
        v: request.v,
        op: "send".into(),
        args,
    }
}

fn normalize_to(raw: Option<&Value>) -> Vec<Value> {
    match raw {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| json!(value))
            .collect(),
        Some(Value::String(value)) if !value.trim().is_empty() => vec![json!(value.trim())],
        _ => Vec::new(),
    }
}

fn normalize_refs(raw: Option<&Value>) -> Vec<Value> {
    raw.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.is_object())
        .cloned()
        .collect()
}

fn authorize_task_create(
    group: &cccc_core::GroupDoc,
    by: &str,
    assignee: &str,
) -> Result<(), OpError> {
    if matches!(by, "user" | "system")
        || actors::effective_role(group, by) == Some(ActorRole::Foreman)
        || assignee.is_empty()
        || assignee == by
    {
        return Ok(());
    }
    Err(OpError::new(
        "context_sync_error",
        format!("Permission denied: peer cannot create task assigned to {assignee}"),
    ))
}

fn normalize_checklist(raw: Option<&Value>) -> Option<Value> {
    match raw? {
        Value::Array(items) => Some(Value::Array(
            items
                .iter()
                .filter_map(|item| match item {
                    Value::Object(object) => {
                        let text = object.get("text")?.as_str()?.trim();
                        if text.is_empty() {
                            None
                        } else {
                            let mut normalized = object.clone();
                            normalized.insert("text".into(), json!(text));
                            Some(Value::Object(normalized))
                        }
                    }
                    other => {
                        let text = value_text(other);
                        (!text.is_empty()).then(|| json!({"text":text}))
                    }
                })
                .collect(),
        )),
        other => {
            let text = value_text(other);
            let items = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| json!({"text":line}))
                .collect::<Vec<_>>();
            (!items.is_empty()).then_some(Value::Array(items))
        }
    }
}

fn value_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| match value {
            Value::Null => String::new(),
            _ => value.to_string(),
        })
        .trim()
        .to_owned()
}

fn find_task<'a>(document: &'a ContextDoc, client_id: &str) -> Option<&'a Map<String, Value>> {
    document
        .tasks
        .iter()
        .rev()
        .find(|task| task.get("client_request_id").and_then(Value::as_str) == Some(client_id))
}

fn task_reference(task: &Map<String, Value>) -> Value {
    json!({
        "kind":"task_ref",
        "task_id":task.get("id").and_then(Value::as_str).unwrap_or_default(),
        "title":task.get("title").and_then(Value::as_str).unwrap_or_default(),
        "status":task.get("status").and_then(Value::as_str).unwrap_or("planned"),
        "waiting_on":task.get("waiting_on").and_then(Value::as_str).unwrap_or("none"),
        "handoff_to":task.get("handoff_to").and_then(Value::as_str).unwrap_or_default(),
    })
}

fn replayed(event: Event) -> OpResult {
    // Tracked send appends its task after any caller-supplied references.
    let task_ref = event
        .data
        .get("refs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rfind(|item| item.get("kind").and_then(Value::as_str) == Some("task_ref"))
        .cloned()
        .unwrap_or(Value::Null);
    object(json!({
        "task_id":task_ref.get("task_id").and_then(Value::as_str).unwrap_or_default(),
        "task_ref":task_ref,
        "event_id":event.id,
        "event":event,
        "task_created":false,
        "message_sent":true,
        "partial_failure":false,
        "replayed":true,
    }))
}

fn compact(text: &str, limit: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

#[test]
fn user_steps_a_concurrent_edit_wins_without_making_the_send_fail() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let groups = cccc_core::GroupStore::new(home.clone()).expect("groups");
    let mut group = groups.create("instructions", "").expect("group");
    group.actors.push(cccc_contracts::Actor::new("foreman-1"));
    groups.save(&group).expect("save group");
    let id = &group.group_id;
    let contexts = ContextStore::new(home.clone()).expect("context");
    let request = DaemonRequest {
        v: 1,
        op: "tracked_send".into(),
        args: object(json!({"group_id":id, "by":"foreman-1", "to":["user"],
            "text":"Install", "waiting_on":"user"}))
        .expect("tracked send arguments"),
    };
    let mut replacement = message_request(&request, "");
    replacement
        .args
        .insert("text".into(), json!("Updated instructions"));
    let edit = super::send_local_session(&home, &replacement).expect("send replacement");
    let instructions = json!([edit["event"]["id"]]);
    let result = send_tracked(&home, &request, |home, forwarded| {
        let sent = super::send_local_session(home, forwarded)?;
        // After delivery, but before the attempted automatic attachment.
        let op = object(json!({"op":"task.update","task_id":"T001","if_task_rev":1,
            "user_instructions":instructions}))?;
        contexts
            .sync(id, &[op], None, "foreman-1", false)
            .expect("intervening task edit");
        Ok(sent)
    })
    .expect("tracked send");
    assert_eq!(result["message_sent"], true);
    assert_eq!(result["instructions_attached"], false);
    let doc = contexts.load(id).expect("read edited task");
    assert_ne!(instructions[0], result["event_id"]);
    assert_eq!(doc.tasks[0]["user_instructions"], instructions);
    assert_eq!(doc.tasks[0]["rev"], 2);
}
