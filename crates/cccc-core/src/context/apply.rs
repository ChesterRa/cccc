use cccc_contracts::utc_now;
use serde_json::{Map, Value, json};
use std::io;

use super::model::ContextDoc;

pub fn apply_all(
    document: &mut ContextDoc,
    operations: &[Map<String, Value>],
    by: &str,
    mut authorize: impl FnMut(&ContextDoc, &Map<String, Value>) -> io::Result<()>,
) -> io::Result<Vec<Value>> {
    let mut changes = Vec::with_capacity(operations.len());
    for (index, operation) in operations.iter().enumerate() {
        let name = operation.get("op").and_then(Value::as_str).unwrap_or("");
        authorize(document, operation)?;
        if name.starts_with("task.") {
            super::task_revision::check(&document.tasks, operation)?;
        }
        let tasks = name.starts_with("task.").then(|| document.tasks.clone());
        let mut change = json!({"index": index, "op": name, "detail": "applied"});
        if name == "task.create" {
            // The created task's id, or the existing task a replayed
            // `client_request_id` names, so the caller need not search for it.
            let created = super::task_apply::create(document, operation, by)?;
            change["task_id"] = Value::String(created.task_id);
            if created.replayed {
                change["replayed"] = Value::Bool(true);
            }
        } else {
            apply_one(document, name, operation, by)?;
        }
        if let Some(tasks) = tasks {
            if change.get("replayed").is_none()
                && let Some(id) = change
                    .get("task_id")
                    .or_else(|| operation.get("task_id"))
                    .and_then(Value::as_str)
                && let Some(task) = document
                    .tasks
                    .iter_mut()
                    .find(|t| t.get("id").and_then(Value::as_str) == Some(id.trim()))
            {
                super::user_steps::apply(task, operation)?;
            }
            super::task_revision::advance(&tasks, &mut document.tasks)?;
        }
        changes.push(change);
    }
    Ok(changes)
}

fn apply_one(
    document: &mut ContextDoc,
    name: &str,
    operation: &Map<String, Value>,
    by: &str,
) -> io::Result<()> {
    match name {
        "coordination.brief.update"
        | "coordination.constraint.keep"
        | "coordination.constraint.drop" => update_brief(document, operation, by),
        "task.update" => super::task_apply::update(document, operation),
        "task.move" => super::task_apply::move_task(document, operation),
        "task.restore" => super::task_apply::restore(document, operation),
        "task.delete" => super::task_apply::delete(document, operation),
        "agent_state.update" => super::agent_state_apply::update(document, operation),
        "agent_state.clear" => super::agent_state_apply::clear(document, operation),
        "meta.merge" => merge_meta(document, operation),
        _ => Err(io::Error::other(format!("unknown context op: {name}"))),
    }
}

fn update_brief(doc: &mut ContextDoc, op: &Map<String, Value>, by: &str) -> io::Result<()> {
    let now = utc_now();
    let brief = doc.coordination.entry("brief").or_insert_with(|| json!({}));
    let target = brief
        .as_object_mut()
        .ok_or_else(|| io::Error::other("invalid brief"))?;
    if super::is_constraint_write(op) {
        let writer = op
            .get("_constraint_writer")
            .and_then(Value::as_str)
            .unwrap_or(by);
        doc.constraints.apply(target, op, writer, &now)?;
    }
    if !super::is_single_constraint(op) {
        for key in [
            "objective",
            "current_focus",
            "project_brief",
            "project_brief_stale",
        ] {
            if let Some(value) = op.get(key) {
                target.insert(key.into(), value.clone());
            }
        }
    }
    target.insert("updated_by".into(), Value::String(by.into()));
    target.insert("updated_at".into(), Value::String(now));
    Ok(())
}

fn merge_meta(doc: &mut ContextDoc, op: &Map<String, Value>) -> io::Result<()> {
    let data = op
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| io::Error::other("data is required"))?;
    if let Some(value) = data.get("project_status") {
        doc.meta.insert("project_status".into(), value.clone());
    }
    Ok(())
}
