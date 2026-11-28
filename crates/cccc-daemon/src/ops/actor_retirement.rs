//! Clear open task references and working state after an Actor's removal commits.

use cccc_contracts::Event;
use cccc_core::context::ContextStore;
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};

pub(super) fn settle(home: &HomeLayout, group_id: &str, actor_id: &str, by: &str) {
    if let Err(error) = retire_actor_context(home, group_id, actor_id, by) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit Actor context cleanup failed");
    }
}

/// Retire open task references and working state belonging to a removed Actor.
/// One `context.sync` event records the cleanup.
fn retire_actor_context(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    by: &str,
) -> std::io::Result<()> {
    let contexts = ContextStore::new(home.clone())?;
    // The version check retries when the board changes between read and write.
    for _ in 0..3 {
        let document = contexts.load(group_id)?;
        let mut operations = document
            .tasks
            .iter()
            .filter(|task| {
                ["assignee", "handoff_to"]
                    .iter()
                    .any(|field| task.get(*field).and_then(Value::as_str) == Some(actor_id))
                    && matches!(
                        task.get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("planned"),
                        "planned" | "active"
                    )
            })
            .filter_map(|task| {
                let task_id = task.get("id").and_then(Value::as_str)?;
                let mut operation = Map::from_iter([
                    ("op".into(), json!("task.update")),
                    ("task_id".into(), json!(task_id)),
                ]);
                for field in ["assignee", "handoff_to"] {
                    if task.get(field).and_then(Value::as_str) == Some(actor_id) {
                        operation.insert(field.into(), Value::Null);
                    }
                }
                Some(operation)
            })
            .collect::<Vec<_>>();
        if document.agent_states.contains_key(actor_id) {
            operations.push(Map::from_iter([
                ("op".into(), json!("agent_state.clear")),
                ("actor_id".into(), json!(actor_id)),
            ]));
        }
        if operations.is_empty() {
            return Ok(());
        }
        let version = contexts.version(&document)?;
        let result = match contexts.sync(group_id, &operations, Some(&version), by, false) {
            Ok(result) => result,
            Err(error) if error.to_string() == "version_conflict" => continue,
            Err(error) => return Err(error),
        };
        let mut event = Event::new("context.sync", group_id);
        event.by = by.to_owned();
        event.data = Map::from_iter([
            ("version".into(), json!(result.version)),
            ("changes".into(), json!(result.changes)),
        ]);
        return ledger::append(
            &GroupStore::new(home.clone())?.ledger_path(group_id)?,
            &event,
        );
    }
    Err(std::io::Error::other(
        "context kept changing during Actor retirement",
    ))
}
