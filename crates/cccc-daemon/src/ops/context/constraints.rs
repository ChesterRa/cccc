//! Validate source provenance before entering the Context write. The daemon
//! holds the Group write permit. The list and its retirements are checked
//! separately on each operation's in-memory snapshot under the Context lock.
use super::*;
use cccc_core::context::{is_direct_user_message, is_single_constraint};

fn unavailable() -> OpError {
    OpError::new(
        "event_not_found",
        "Message is unavailable in this Actor's history",
    )
}

pub(super) fn resolve(
    home: &HomeLayout,
    group: &GroupDoc,
    request: &DaemonRequest,
    role: Option<ActorRole>,
    operations: &mut [Map<String, Value>],
) -> Result<(), OpError> {
    let by = request.args.get("by").and_then(Value::as_str);
    let service = request
        .args
        .contains_key(cccc_core::voice_notifications::ORIGIN_ARG);
    let Some(single) = operations.iter().find(|op| is_single_constraint(op)) else {
        // Existing delegated whole-list edits retain their authority, but
        // their recorded writer is the service, not a personal withdrawal.
        let writer = service
            .then(|| {
                super::super::messaging::effective_message_author(
                    home,
                    request,
                    by.unwrap_or("user"),
                )
            })
            .transpose()?;
        for op in operations
            .iter_mut()
            .filter(|op| cccc_core::context::is_constraint_write(op))
        {
            op.remove("_constraint_writer");
            if let Some(writer) = &writer {
                op.insert("_constraint_writer".into(), json!(writer));
            }
        }
        return Ok(());
    };
    if service || (by != Some("user") && role != Some(ActorRole::Foreman)) {
        let name = single["op"].as_str().expect("single operation");
        return Err(OpError::new(
            "permission_denied",
            format!("{name} requires foreman or user"),
        ));
    }
    let by = by.ok_or_else(unavailable)?;
    let mut sourced = Vec::new();
    for op in operations {
        op.remove("_constraint_writer");
        if !is_single_constraint(op) {
            continue;
        }
        op.remove("_source_at");
        if by == "user" && !op.contains_key("event_id") {
            continue;
        }
        if !op.contains_key("event_id") {
            return Err(OpError::new("invalid_args", "event_id is required"));
        }
        sourced.push(op);
    }
    if sourced.is_empty() {
        return Ok(());
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    ledger::inspect_status(&path, |events, positions, generations| {
        // A reset or an import can start with members already present and
        // no actor.add. History copied before that boundary is never a source.
        let initial = events.iter().rposition(|event| {
            event.kind == "group.create"
                && (event.data.get("imported") == Some(&Value::Bool(true))
                    || event.data.get("reset_from").is_some_and(Value::is_string))
        });
        let foreman = if by == "user" {
            None
        } else {
            let current = actors::find(group, by)
                .filter(|actor| actor.enabled)
                .ok_or_else(unavailable)?;
            let generation = actors::generation_identity(current);
            if request
                .args
                .get("_cccc_constraint_generation")
                .is_some_and(|id| id.as_str() != Some(&generation))
            {
                return Err(unavailable());
            }
            // Match exact history. Some old Groups have no actor.add at all.
            // Older enum values unrelated to identity must remain readable.
            let start = generations.get(by).copied().max(initial);
            if let Some(pos) = start.filter(|at| Some(*at) != initial) {
                let registered = &events[pos].data["actor"];
                let recorded = registered["generation"].as_str().filter(|v| !v.is_empty());
                if recorded.is_some_and(|id| id != generation)
                    || (recorded.is_none()
                        && registered["created_at"]
                            .as_str()
                            .is_some_and(|time| time != current.created_at))
                {
                    return Err(unavailable());
                }
            }
            start
        };
        for op in sourced {
            let id = op
                .get("event_id")
                .and_then(Value::as_str)
                .ok_or_else(unavailable)?;
            let pos = *positions.get(id).ok_or_else(unavailable)?;
            let event = &events[pos];
            if event.group_id != group.group_id
                || !is_direct_user_message(event)
                || initial.is_some_and(|boundary| pos <= boundary)
                || foreman.is_some_and(|start| pos <= start)
                || (by != "user" && !super::super::event_prefix::readable_by(group, event, by))
            {
                return Err(unavailable());
            }
            op.insert("_source_at".into(), event.ts.clone().into());
        }
        Ok(())
    })
    .map_err(OpError::io)?
}

pub(super) fn check_retired(
    document: &ContextDoc,
    op: &Map<String, Value>,
    by: &str,
) -> Result<(), OpError> {
    if by != "user"
        && op.get("op").and_then(Value::as_str) == Some("coordination.constraint.keep")
        && op
            .get("event_id")
            .and_then(Value::as_str)
            .is_some_and(|id| document.constraints.retired(id))
    {
        return Err(unavailable());
    }
    Ok(())
}
