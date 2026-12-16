use cccc_contracts::utc_now;
use serde_json::{Map, Value, json};
use std::io;

use super::model::ContextDoc;

pub(super) fn update(doc: &mut ContextDoc, op: &Map<String, Value>) -> io::Result<()> {
    let actor = required_actor(op)?;
    let state = doc.agent_states.entry(actor.into()).or_default();
    let mut execution = false;
    let mut mind_context = false;
    let hot = nested_object(state, "hot")?;
    for key in ["active_task_id", "focus", "next_action", "blockers"] {
        if let Some(value) = op.get(key) {
            hot.insert(key.into(), value.clone());
            execution = true;
        }
    }
    let warm = nested_object(state, "warm")?;
    for (target, aliases) in [
        ("what_changed", &["what_changed"][..]),
        ("open_loops", &["open_loops"][..]),
        ("commitments", &["commitments"][..]),
        (
            "environment_summary",
            &["environment_summary", "environment"][..],
        ),
        ("user_model", &["user_model", "user_profile"][..]),
        ("persona_notes", &["persona_notes", "notes"][..]),
    ] {
        if let Some(value) = aliases.iter().find_map(|key| op.get(*key)) {
            warm.insert(target.into(), value.clone());
            match target {
                "what_changed" => execution = true,
                "environment_summary" | "user_model" | "persona_notes" => mind_context = true,
                _ => {}
            }
        }
    }
    // An explicit write can reconfirm the same value. Memos and commitments
    // touch the record without reconfirming either part of the saved plan.
    let now = Value::String(utc_now());
    if execution || mind_context {
        let times = nested_object(state, "recovery_times")?;
        if execution {
            times.insert("execution".into(), now.clone());
        }
        if mind_context {
            times.insert("mind_context".into(), now.clone());
        }
    }
    state.insert("updated_at".into(), now);
    Ok(())
}

pub(super) fn clear(doc: &mut ContextDoc, op: &Map<String, Value>) -> io::Result<()> {
    doc.agent_states.insert(
        required_actor(op)?.into(),
        Map::from_iter([
            ("hot".into(), json!({})),
            ("warm".into(), json!({})),
            ("updated_at".into(), Value::String(utc_now())),
        ]),
    );
    Ok(())
}

fn required_actor(op: &Map<String, Value>) -> io::Result<&str> {
    // Match load_agents so the state and its recovery times use the same key.
    op.get("actor_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io::Error::other("actor_id is required"))
}

fn nested_object<'a>(
    state: &'a mut Map<String, Value>,
    key: &str,
) -> io::Result<&'a mut Map<String, Value>> {
    state
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| io::Error::other(format!("invalid agent state {key}")))
}
