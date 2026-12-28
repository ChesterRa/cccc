use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::{ActorRole, DaemonRequest, Event};
use cccc_core::context::{ContextDoc, ContextStore, ContextSyncResult, SyncMode};
use cccc_core::ledger;
use cccc_core::{GroupDoc, HomeLayout, SELF_EVOLUTION_CAPABILITY_ID, actors};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, bool_arg, object, required_arg, store, string_arg};

mod constraints;

const TEAM_REVIEW_EVERY_FINISHED_TASKS: u64 = 10;

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "context_get" => Operation::new(Read, get),
        "context_sync" => Operation::new(Write, sync),
        "task_list" => Operation::new(Read, super::task_list::run),
        _ => return None,
    })
}

fn get(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let group = load_group(home, &group_id)?;
    let contexts = ContextStore::new(home.clone()).map_err(OpError::io)?;
    let detail = string_arg(request, "detail").unwrap_or_else(|| "full".into());
    if !matches!(detail.as_str(), "overview" | "summary" | "full") {
        return Err(OpError::new(
            "invalid_detail",
            "detail must be 'overview', 'summary', or 'full'",
        ));
    }
    let mut document = if detail == "overview" {
        contexts.load_overview(&group_id)
    } else {
        contexts.load(&group_id)
    }
    .map_err(OpError::io)?;
    let version = contexts.version(&document).map_err(OpError::io)?;
    // Removal clears the stored state but can leave an empty entry. Membership
    // controls what is shown; the version still identifies the stored document.
    document
        .agent_states
        .retain(|id, _| group.actors.iter().any(|actor| actor.id == *id));
    match page(request)? {
        Some(page) if detail == "overview" => {
            let value =
                super::context_projection::project(document, version, &detail, &request.args);
            let size = serde_json::to_vec_pretty(&value).map_or(usize::MAX, |bytes| bytes.len());
            if page.max_bytes.is_some_and(|limit| size > limit) {
                return Err(page_too_small(size));
            }
            object(value)
        }
        Some(page) => object(
            super::context_projection::project_page(document, version, &detail, &page)
                .map_err(page_too_small)?,
        ),
        None => object(super::context_projection::project(
            document,
            version,
            &detail,
            &request.args,
        )),
    }
}

/// A page always takes precedence over a tool-specific projection.
fn page(request: &DaemonRequest) -> Result<Option<super::context_projection::Page>, OpError> {
    let args = &request.args;
    if !["limit", "cursor", "max_bytes"]
        .iter()
        .any(|key| args.contains_key(*key))
    {
        return Ok(None);
    }
    let number = |key: &str| match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .map(Some)
            .ok_or_else(|| OpError::new("invalid_args", format!("{key} must be an integer"))),
    };
    let limit = number("limit")?.unwrap_or(100);
    if !(1..=500).contains(&limit) {
        return Err(OpError::new(
            "invalid_args",
            "limit must be between 1 and 500",
        ));
    }
    let max_bytes = number("max_bytes")?;
    if max_bytes.is_some_and(|bytes| bytes < 4096) {
        return Err(OpError::new(
            "invalid_args",
            "max_bytes must be at least 4096",
        ));
    }
    let after = match args.get("cursor") {
        None | Some(Value::Null) => 0,
        Some(cursor) => cursor
            .as_str()
            .and_then(|id| id.trim().strip_prefix('T'))
            .and_then(|number| number.parse().ok())
            .ok_or_else(|| OpError::new("invalid_args", "cursor must be a task id such as T042"))?,
    };
    Ok(Some(super::context_projection::Page {
        limit,
        after,
        max_bytes,
        include_archived: bool_arg(request, "include_archived", true),
    }))
}

/// Not even one task (its text clipped) fits next to the brief and the Actor
/// states, so no page can honour `max_bytes`.
fn page_too_small(smallest: usize) -> OpError {
    OpError::new(
        "invalid_args",
        format!("max_bytes is smaller than the smallest page of this context ({smallest} bytes)"),
    )
}

pub(super) fn sync(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let group = load_group(home, &group_id)?;
    let mut operations = parse_operations(request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let contexts = ContextStore::new(home.clone()).map_err(OpError::io)?;
    let role = if by.is_empty() || matches!(by.as_str(), "user" | "system") {
        None
    } else {
        Some(actors::effective_role(&group, &by).ok_or_else(|| {
            OpError::new(
                "permission_denied",
                format!("context changes require a known actor: {by}"),
            )
        })?)
    };
    let dry_run = bool_arg(request, "dry_run", false);
    let review_every =
        (!dry_run && role == Some(ActorRole::Foreman) && operations.iter().any(is_task_operation))
            .then_some(TEAM_REVIEW_EVERY_FINISHED_TASKS);
    let writes_rules = operations
        .iter()
        .any(cccc_core::context::is_constraint_write);
    if writes_rules {
        constraints::resolve(home, &group, request, role, &mut operations)?;
    }
    let track_rules = !dry_run && writes_rules;
    let mut rules_before = None;
    let mut denied = None;
    let mut finished_sources = std::collections::BTreeSet::new();
    let holder_ids: std::collections::BTreeSet<String> = group
        .actors
        .iter()
        .map(|actor| actor.id.clone())
        .chain(["user".to_owned()])
        .collect();
    let result = contexts
        .sync_checked(
            &group_id,
            &operations,
            string_arg(request, "if_version").as_deref(),
            &by,
            SyncMode {
                dry_run,
                review_every,
            },
            |document, operation| {
                if track_rules {
                    rules_before.get_or_insert_with(|| team_constraints(document).cloned());
                }
                let name = operation.get("op").and_then(Value::as_str).unwrap_or_default();
                if name == "task.move"
                    && operation.get("status").and_then(Value::as_str).map(str::trim) == Some("done")
                    && let Some(task) = document.tasks.iter().find(|task| task.get("id").and_then(Value::as_str) == operation.get("task_id").and_then(Value::as_str).map(str::trim))
                    && !cccc_core::context::task_is_completed(task)
                {
                    finished_sources.insert(task.get("id").and_then(Value::as_str).unwrap_or_default().to_owned());
                }
                authorize(role, document, operation, &by)
                    .and_then(|()| constraints::check_retired(document, operation, &by))
                    .and_then(|()| validate_task_holders(document, operation, &holder_ids, &by))
                    .map_err(|error| {
                        denied = Some(error);
                        std::io::Error::other("context authorization rejected")
                    })
            },
        )
        .map_err(|error| {
            if let Some(error) = denied.take() {
                error
            } else if let Some(conflict) = error.get_ref().and_then(|cause| cause.downcast_ref::<cccc_core::context::TaskConflict>()) {
                let mut failure = OpError::new("task_conflict", conflict.to_string());
                failure.details = json!({"task_id":conflict.task_id,"expected":conflict.expected,"actual":conflict.actual}).as_object().cloned().unwrap_or_default();
                failure
            } else if error.to_string() == "version_conflict" {
                OpError::new("version_conflict", "context version conflict")
            } else if error.kind() == std::io::ErrorKind::InvalidInput {
                OpError::invalid(error)
            } else {
                OpError::io(error)
            }
        })?;
    if let Some(before) = rules_before
        && before.as_ref() != team_constraints(&result.context)
    {
        // The rules are already committed even if appending the event fails.
        super::team_rules::changed(home, &group_id);
    }
    if !result.dry_run && !result.changes.is_empty() {
        let mut event = Event::new("context.sync", &group_id);
        event.by = by.clone();
        event.data = json!({"version": &result.version, "changes": &result.changes})
            .as_object()
            .cloned()
            .unwrap_or_default();
        ledger::append(
            &store(home)?.ledger_path(&group_id).map_err(OpError::io)?,
            &event,
        )
        .map_err(OpError::io)?;
    }
    let mut response = json!({
        "success": true,
        "dry_run": result.dry_run,
        "changes": result.changes,
        "version": result.version,
    });
    if !result.dry_run {
        if writes_rules {
            response["constraints_rev"] = result.context.constraints.revision().into();
        }
        let task_revisions = committed_task_revisions(&operations, &result);
        if !task_revisions.is_empty() {
            response["task_revisions"] = Value::Object(task_revisions);
        }
        let include_open = role.is_some()
            && finished_sources.len() == 1
            && bool_arg(request, "include_still_open", false);
        let mut followup = Vec::new();
        for id in finished_sources {
            let Some(task) = result.context.tasks.iter().find(|task| {
                task.get("id").and_then(Value::as_str) == Some(id.as_str())
                    && task.get("status").and_then(Value::as_str) == Some("done")
            }) else {
                continue;
            };
            if include_open && let Some(open) = still_open(&result.context, task, &by) {
                response["still_open"] = open;
            }
            if let Some(source) = task.get("source").filter(|source| source.is_object()) {
                followup.push(json!({"task_id":id,"source":source,"note":"If this result changes the backlog entry this task came from, update it with the relevant outcome; close the entry only if its topic is finished. Otherwise no backlog action is needed."}));
            }
        }
        if !followup.is_empty() {
            response["backlog_followup"] = json!(followup);
        }
    }
    if let Some(finished) = result.review_due
        && team_review_offered(home, &group_id, &by)
    {
        response["review_reminder"] = Value::String(team_review_reminder(finished));
    }
    object(response)
}

/// Give the writer context from this commit, without a second read or a new
/// notification. Active work can still depend on an approval or another task.
fn still_open(document: &ContextDoc, finished: &Map<String, Value>, by: &str) -> Option<Value> {
    let parent_id = finished.get("parent_id").and_then(Value::as_str);
    let mut parent = Value::Null;
    let mut mine = Vec::new();
    for task in document.tasks.iter().rev() {
        let Some(id) = task.get("id").and_then(Value::as_str) else {
            continue;
        };
        let status = task.get("status").and_then(Value::as_str);
        let assignee = task
            .get("assignee")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let wait = task
            .get("waiting_on")
            .and_then(Value::as_str)
            .unwrap_or("none");
        if Some(id) == parent_id && matches!(status, Some("active" | "planned")) {
            parent = json!({"id":id, "assignee":assignee, "waiting_on":wait});
        } else if status == Some("active") && assignee == Some(by) && mine.len() < 3 {
            mine.push(json!({"id":id, "waiting_on":wait}));
        }
        if mine.len() == 3 && (parent_id.is_none() || !parent.is_null()) {
            break;
        }
    }
    if parent.is_null() && mine.is_empty() {
        return None;
    }
    Some(json!({
        "parent": parent,
        "my_active_sample": mine,
        "note": "Read the task and check its owner and holds first. What is still missing from the user's point of view? Take the most valuable authorized step now."
    }))
}

fn team_constraints(document: &ContextDoc) -> Option<&Value> {
    document
        .coordination
        .get("brief")?
        .get("constraints")
        .filter(|constraints| !constraints.as_array().is_some_and(Vec::is_empty))
}

fn committed_task_revisions(
    operations: &[Map<String, Value>],
    result: &ContextSyncResult,
) -> Map<String, Value> {
    let targets = operations
        .iter()
        .zip(&result.changes)
        .filter(|(operation, _)| is_task_operation(operation))
        .filter_map(|(operation, change)| {
            change
                .get("task_id")
                .or_else(|| operation.get("task_id"))
                .and_then(Value::as_str)
                .map(str::trim)
        })
        .collect::<std::collections::BTreeSet<_>>();
    if targets.is_empty() {
        return Map::new();
    }
    result
        .context
        .tasks
        .iter()
        .filter_map(|task| {
            let id = task.get("id").and_then(Value::as_str)?;
            if !targets.contains(id) {
                return None;
            }
            let rev = task.get("rev").and_then(Value::as_u64).unwrap_or(0);
            Some((id.to_owned(), json!(rev)))
        })
        .collect()
}

fn is_task_operation(operation: &Map<String, Value>) -> bool {
    operation
        .get("op")
        .and_then(Value::as_str)
        .is_some_and(|name| name.starts_with("task."))
}

/// The reminder offers the skill, so it follows the user's choice: a skill that
/// is blocked, removed, switched off or hidden from this foreman is not offered.
/// A failed read must not fail the task write, and only costs this reminder.
fn team_review_offered(home: &HomeLayout, group_id: &str, foreman: &str) -> bool {
    let request = DaemonRequest {
        v: 1,
        op: "capability_state".into(),
        args: Map::from_iter([
            ("group_id".into(), Value::from(group_id)),
            ("actor_id".into(), Value::from(foreman)),
            ("by".into(), Value::from(foreman)),
        ]),
    };
    super::capabilities::state(home, &request).is_ok_and(|state| {
        state["active_capsule_skills"]
            .as_array()
            .is_some_and(|skills| {
                skills
                    .iter()
                    .any(|skill| skill["capability_id"] == SELF_EVOLUTION_CAPABILITY_ID)
            })
    })
}

fn team_review_reminder(finished: u64) -> String {
    format!(
        "{finished} top-level tasks have been finished since the last reminder. If the team has \
         not looked at how it works lately, cccc_capability_use(capability_id=\
         \"{SELF_EVOLUTION_CAPABILITY_ID}\") returns the rules for a short review. This is a \
         reminder only."
    )
}

pub(super) fn load_group(home: &HomeLayout, group_id: &str) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

fn parse_operations(request: &DaemonRequest) -> Result<Vec<Map<String, Value>>, OpError> {
    request
        .args
        .get("ops")
        .and_then(Value::as_array)
        .ok_or_else(|| OpError::new("invalid_args", "ops must be an array"))?
        .iter()
        .map(|value| {
            value
                .as_object()
                .cloned()
                .ok_or_else(|| OpError::new("invalid_args", "each context op must be an object"))
        })
        .collect()
}

/// task.create/task.update may only name current group members or "user" as assignee or
/// handoff target. Validation applies solely to values the operation actually writes:
/// a create replayed under an existing client_request_id writes nothing, and an update
/// that carries the stored value unchanged (the Web editor round-trips full forms) writes
/// nothing new either. Values are compared exactly; trimming here would validate one
/// string and store another.
pub(super) fn validate_task_holders(
    document: &ContextDoc,
    operation: &Map<String, Value>,
    holder_ids: &std::collections::BTreeSet<String>,
    by: &str,
) -> Result<(), OpError> {
    let name = operation.get("op").and_then(Value::as_str).unwrap_or("");
    let stored = match name {
        "task.create" => {
            // The core trims the request id before matching; the replay check must
            // follow the same normalization or a retry of `" req-1 "` would be treated
            // as a new write and rejected after the original holder retired.
            let replayed = operation
                .get("client_request_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|request_id| !request_id.is_empty())
                .is_some_and(|request_id| {
                    document.tasks.iter().any(|task| {
                        task.get("client_request_id").and_then(Value::as_str) == Some(request_id)
                            && task.get("created_by").and_then(Value::as_str) == Some(by)
                    })
                });
            if replayed {
                return Ok(());
            }
            None
        }
        "task.update" => {
            let task_id = operation
                .get("task_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let Some(task) = document
                .tasks
                .iter()
                .find(|task| task.get("id").and_then(Value::as_str) == Some(task_id))
            else {
                // The core reports the missing task itself; a holder error here would
                // only mask that more fundamental failure.
                return Ok(());
            };
            Some(task)
        }
        _ => return Ok(()),
    };
    for field in ["assignee", "handoff_to"] {
        let Some(value) = operation.get(field) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        // A field carried back unchanged writes nothing new, whatever its type:
        // legacy stores may hold even non-string values, and resubmitting them
        // verbatim must not block unrelated edits.
        if let Some(task) = stored
            && task.get(field) == Some(value)
        {
            continue;
        }
        let valid = || {
            holder_ids
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let Some(text) = value.as_str() else {
            return Err(OpError::new(
                "invalid_args",
                format!("{field} must be a string or null (valid: {})", valid()),
            ));
        };
        if text.is_empty() {
            continue;
        }
        if !holder_ids.contains(text) {
            return Err(OpError::new(
                "invalid_args",
                format!(
                    "{field} must be a group member or \"user\" (valid: {})",
                    valid()
                ),
            ));
        }
    }
    Ok(())
}

fn authorize(
    role: Option<ActorRole>,
    document: &ContextDoc,
    operation: &Map<String, Value>,
    by: &str,
) -> Result<(), OpError> {
    let Some(role) = role else {
        return Ok(());
    };
    let name = operation.get("op").and_then(Value::as_str).unwrap_or("");
    match name {
        "coordination.brief.update"
        | "coordination.constraint.keep"
        | "coordination.constraint.drop"
        | "meta.merge"
            if role != ActorRole::Foreman =>
        {
            return Err(OpError::new(
                "permission_denied",
                format!("{name} requires foreman or user"),
            ));
        }
        "agent_state.update" | "agent_state.clear" => {
            if operation
                .get("actor_id")
                .and_then(Value::as_str)
                .is_some_and(|actor_id| actor_id != by)
            {
                return Err(OpError::new(
                    "permission_denied",
                    "actors may only update their own state",
                ));
            }
        }
        "task.create" if role == ActorRole::Peer => {
            if operation
                .get("assignee")
                .and_then(Value::as_str)
                .is_some_and(|assignee| !assignee.trim().is_empty() && assignee != by)
            {
                return Err(OpError::new(
                    "permission_denied",
                    "peers may not create tasks assigned to another actor",
                ));
            }
        }
        "task.update" | "task.move" | "task.restore" | "task.delete" if role == ActorRole::Peer => {
            let Some(task_id) = operation
                .get("task_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|task_id| !task_id.is_empty())
            else {
                return Ok(());
            };
            if !document
                .tasks
                .iter()
                .any(|task| task.get("id").and_then(Value::as_str) == Some(task_id))
            {
                return Ok(());
            }
            let affected_ids = if name == "task.delete" {
                document.task_subtree_ids(task_id)
            } else {
                vec![task_id.to_owned()]
            };
            let owns_tasks = document
                .tasks
                .iter()
                .filter(|task| {
                    task.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| affected_ids.iter().any(|affected| affected == id))
                })
                .all(|task| {
                    ["assignee", "handoff_to"]
                        .iter()
                        .any(|field| task.get(*field).and_then(Value::as_str) == Some(by))
                });
            // Open work nobody holds can be taken up by a peer, for itself only.
            // History stays with those who held it.
            let claims_unowned = name == "task.update"
                && operation.get("assignee").and_then(Value::as_str) == Some(by)
                && document
                    .tasks
                    .iter()
                    .filter(|task| task.get("id").and_then(Value::as_str) == Some(task_id))
                    .all(|task| {
                        matches!(
                            task.get("status").and_then(Value::as_str),
                            Some("planned" | "active")
                        ) && ["assignee", "handoff_to"].iter().all(|field| {
                            task.get(*field)
                                .and_then(Value::as_str)
                                .is_none_or(|value| value.trim().is_empty())
                        })
                    });
            if !owns_tasks && !claims_unowned {
                return Err(OpError::new(
                    "permission_denied",
                    format!("{name} requires the assignee, handoff target, foreman, or user"),
                ));
            }
            if name == "task.update"
                && operation
                    .get("assignee")
                    .and_then(Value::as_str)
                    .is_some_and(|assignee| !assignee.trim().is_empty() && assignee != by)
            {
                return Err(OpError::new(
                    "permission_denied",
                    "peers may not reassign tasks to another actor",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}
