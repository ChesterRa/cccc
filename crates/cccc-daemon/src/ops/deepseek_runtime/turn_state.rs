use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value};

/// Append a turn event and update the small per-actor record the working-state
/// projection reads. State is observational: a failure to write it must not
/// abort a turn whose event was already journaled.
pub(in crate::ops) fn append(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    kind: &str,
    data: Map<String, Value>,
    dedupe_key: Option<&str>,
) -> std::io::Result<()> {
    let transition = match kind {
        "headless.turn.started" => Some("working"),
        "headless.turn.completed" | "headless.turn.failed" => Some("idle"),
        _ => None,
    };
    let turn_id = data
        .get("turn_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let event_id = data
        .get("event_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let error = data.get("error").filter(|value| !value.is_null()).cloned();

    crate::ops::local_headless::append_event_with_dedupe(
        home,
        &group.group_id,
        &actor.id,
        kind,
        data,
        dedupe_key,
    )?;

    if let Some(status) = transition
        && let Err(error) = crate::ops::runtime_state::record_headless_turn(
            home,
            group,
            &actor.id,
            status,
            &turn_id,
            &event_id,
            error.as_ref(),
        )
    {
        tracing::warn!(
            code = %error.code,
            message = %error.message,
            group_id = %group.group_id,
            actor_id = %actor.id,
            "failed to record the DeepSeek turn state"
        );
    }
    Ok(())
}
