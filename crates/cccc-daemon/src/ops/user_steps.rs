//! User steps are ordinary tasks. Only an explicit user action records a notice.
use super::{actor_delivery, context, event_prefix, messaging};
use crate::dispatch::{OpError, OpResult, object, required_arg, store};
use cccc_contracts::{Actor, DaemonRequest, Event};
use cccc_core::{
    GroupDoc, HomeLayout, actors,
    context::{ContextDoc, ContextStore, awaits_user, project_task_dependencies, ready_for_user},
    ledger, user_requests,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub(super) fn require_user(request: &DaemonRequest) -> Result<(), OpError> {
    if request.args.get("by").and_then(Value::as_str) != Some("user")
        || request.args.keys().any(|k| k.starts_with("_cccc_"))
        || request.args.contains_key("actor_id")
    {
        return Err(OpError::new("permission_denied", "user authority required"));
    }
    Ok(())
}

pub(super) fn ordinary(event: &Event) -> bool {
    user_requests::targets_user(event)
        && event.data.get("message_mode").and_then(Value::as_str) == Some("send")
        && event.data.get("question").is_none_or(Value::is_null)
        && !["src_group_id", "src_event_id"]
            .iter()
            .any(|key| event.data.get(*key).is_some_and(|v| !v.is_null()))
}

fn invalid(id: &str) -> OpError {
    let mut error = OpError::invalid(format!(
        "user_instructions must list ordinary messages sent to the user in this Group, not questions; {id} is not one."
    ));
    error
        .details
        .insert("field".into(), json!("user_instructions"));
    error.details.insert("event_id".into(), json!(id));
    error
}

// Resolve the immutable message facts before taking the context lock. The
// caller defers errors until authorization and the create replay check.
pub(super) fn resolve(
    home: &HomeLayout,
    group: &GroupDoc,
    by: &str,
    op: &mut Map<String, Value>,
) -> Result<(), OpError> {
    let Some(raw) = op.get("user_instructions") else {
        return Ok(());
    };
    if !matches!(
        op.get("op").and_then(Value::as_str),
        Some("task.create" | "task.update")
    ) {
        return Err(OpError::invalid("user_instructions"));
    }
    let ids = raw
        .as_array()
        .ok_or_else(|| OpError::invalid("user_instructions"))?;
    if ids.is_empty() {
        return Ok(());
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let resolved = ledger::inspect_status(&path, |events, positions, generations| {
        let from = generations.get(by).copied().unwrap_or(0);
        let readable = |e: &Event| by == "user" || event_prefix::readable_by(group, e, by);
        let mut seen = HashSet::new();
        let mut resolved = Vec::new();
        for raw in ids {
            let id = raw
                .as_str()
                .ok_or_else(|| OpError::invalid("user_instructions"))?
                .trim();
            let event = match positions.get(id).copied() {
                Some(at) if at >= from => events.get(at).filter(|e| readable(e)),
                None if event_prefix::is_prefix(id) => Some(
                    event_prefix::resolve(events, from, id, readable)?.ok_or_else(|| {
                        OpError::new("event_not_found", format!("event not found: {id}"))
                    })?,
                ),
                _ => None,
            }
            .filter(|e| e.group_id == group.group_id && ordinary(e))
            .ok_or_else(|| invalid(id))?;
            if seen.insert(&event.id) {
                resolved.push(json!(event.id));
            }
        }
        Ok::<_, OpError>(resolved)
    })
    .map_err(OpError::io)??;
    op.insert("user_instructions".into(), Value::Array(resolved));
    Ok(())
}

pub(super) fn warning(id: &str) -> Value {
    json!({"task_id":id,"code":"user_instructions_missing","message":"Not under Waiting for you: no user_instructions. Send the user the steps, then add their message IDs."})
}

pub(super) fn missing(task: &Map<String, Value>) -> bool {
    awaits_user(task) && !task.contains_key("user_instructions")
}

pub(super) fn replay(doc: &ContextDoc, op: &Map<String, Value>, by: &str) -> bool {
    op.get("op").and_then(Value::as_str) == Some("task.create")
        && op
            .get("client_request_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .is_some_and(|id| {
                doc.tasks.iter().any(|task| {
                    task.get("client_request_id").and_then(Value::as_str) == Some(id)
                        && task.get("created_by").and_then(Value::as_str) == Some(by)
                })
            })
}

// Track transitions, not ordinary saves of a task that was already waiting.
pub(super) fn should_warn(doc: &ContextDoc, op: &Map<String, Value>) -> bool {
    match op.get("op").and_then(Value::as_str) {
        Some("task.create") => true,
        Some("task.update") => {
            let Some(id) = op.get("task_id").and_then(Value::as_str) else {
                return false;
            };
            doc.tasks
                .iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(id.trim()))
                .is_some_and(|task| {
                    (op.get("waiting_on").and_then(Value::as_str).map(str::trim) == Some("user")
                        && task.get("waiting_on").and_then(Value::as_str) != Some("user"))
                        || (op
                            .get("user_instructions")
                            .and_then(Value::as_array)
                            .is_some_and(Vec::is_empty)
                            && task.contains_key("user_instructions"))
                })
        }
        _ => false,
    }
}

pub(super) fn done(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    confirm(home, request, notify)
}

pub(super) fn confirm(
    home: &HomeLayout,
    request: &DaemonRequest,
    record: impl FnOnce(&HomeLayout, &GroupDoc, &Map<String, Value>, &str, u64) -> bool,
) -> OpResult {
    require_user(request)?;
    if request
        .args
        .keys()
        .any(|k| !matches!(k.as_str(), "by" | "group_id" | "task_id" | "if_task_rev"))
    {
        return Err(OpError::invalid("user_task_step_done"));
    }
    let group_id = required_arg(request, "group_id")?;
    let id = required_arg(request, "task_id")?;
    let expected = request
        .args
        .get("if_task_rev")
        .and_then(Value::as_u64)
        .ok_or_else(|| OpError::invalid("if_task_rev must be an unsigned integer"))?;
    let group = context::load_group(home, &group_id)?;
    let contexts = ContextStore::new(home.clone()).map_err(OpError::io)?;
    let op = object(
        json!({"op":"task.update","task_id":id,"if_task_rev":expected,"waiting_on":"none"}),
    )?;
    let mut denied = None;
    let result = contexts
        .sync_checked(&group_id, &[op], None, "user", false, |doc, _| {
            // Dependencies may have reopened without changing the task revision.
            let mut tasks = doc.tasks.clone();
            project_task_dependencies(&mut tasks);
            match tasks
                .iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(&id))
            {
                None => {
                    denied = Some(OpError::new(
                        "task_not_found",
                        format!("task not found: {id}"),
                    ))
                }
                Some(task) if task.get("rev").and_then(Value::as_u64) != Some(expected) => {
                    return Ok(());
                } // core checks the revision next
                Some(task) if ready_for_user(task) => return Ok(()),
                Some(_) => {
                    let mut e =
                        OpError::new("user_task_step_conflict", "This step is no longer ready.");
                    e.details = object(json!({"task_id":id,"reason":"not_ready"})).expect("object");
                    denied = Some(e);
                }
            }
            Err(std::io::Error::other("user_task_step_conflict"))
        })
        .map_err(|e| denied.unwrap_or_else(|| context::sync_error(e)))?;
    let task = result
        .context
        .tasks
        .iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(&id))
        .expect("update retains task");
    context::append_sync(home, &group_id, "user", &result)?;
    let recorded = record(home, &group, task, &id, expected);
    object(
        json!({"task_id":id,"rev":task.get("rev"),"notification":if recorded{"recorded"}else{"failed"}}),
    )
}

/// Messages about a step and the notice after it share one concrete recipient.
/// A disabled assignee still owns the task. Only a fallback foreman must be enabled.
pub(super) fn reply_target<'a>(group: &'a GroupDoc, owner: &str) -> Option<&'a Actor> {
    actors::find(group, owner)
        .filter(|a| a.internal_kind.is_none() && !a.id.trim().is_empty())
        .or_else(|| actors::unique_available_foreman(group).ok())
        .filter(|a| !a.id.trim().is_empty())
}

fn notify(
    home: &HomeLayout,
    group: &GroupDoc,
    task: &Map<String, Value>,
    id: &str,
    expected: u64,
) -> bool {
    let owner = task.get("assignee").and_then(Value::as_str).unwrap_or("");
    let Some(target) = reply_target(group, owner) else {
        return false;
    };
    let title = task
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let title = cccc_core::context::preview_text(&title, 120);
    let mut message = format!(
        "The user marked the step on {id} \"{title}\" done (task rev {expected}). Check what you can, then continue the task."
    );
    if target.id != owner && owner != "user" {
        message.push_str(" It has no assignee in the Group; take it or reassign it.");
    }
    let data=object(json!({"kind":"info","target_actor_id":target.id,"im_visibility":"internal","message":message})).expect("object");
    let Ok(event) = messaging::append(home, &group.group_id, "system.notify", "system", data)
    else {
        return false;
    };
    let _ = actor_delivery::dispatch(home, group, &event);
    true
}
