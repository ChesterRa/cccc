use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::{Actor, RunnerKind};
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};

/// When a live terminal session last wrote output, for display only. Output
/// does not establish whether the process is working: a model can compute
/// silently, and a spinner or a waiting prompt can keep printing. The working
/// state therefore never reads these values.
fn pty_output_observation(group_id: &str, actor_id: &str) -> (Value, Value) {
    let Ok(Some(observed)) = cccc_runtime::last_output(group_id, actor_id) else {
        return (Value::Null, Value::Null);
    };
    let last_output_at = chrono::DateTime::<chrono::Utc>::from(observed.last_output_at)
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    let quiet_seconds = observed.quiet_for.as_secs();
    (Value::String(last_output_at), json!(quiet_seconds))
}

/// True when a running Actor positively reports that its turn ended,
/// admitting early Mail notices without interrupting active work.
pub(crate) fn ready_for_mail_notice(home: &HomeLayout, group_id: &str, actor_id: &str) -> bool {
    super::agent_status::ready_for_mail_notice(home, group_id, actor_id)
}

pub fn runtime_actor_fields(
    home: &HomeLayout,
    actor: &Actor,
    group_id: &str,
    running: bool,
) -> Map<String, Value> {
    crate::session_owner::read_scope(|| runtime_actor_snapshot(home, actor, group_id, running))
}

fn runtime_actor_snapshot(
    home: &HomeLayout,
    actor: &Actor,
    group_id: &str,
    running: bool,
) -> Map<String, Value> {
    if actor.external_session_id.is_empty()
        && let Err(error) =
            crate::session_owner::require_available(home, Some(group_id), Some(&actor.id))
    {
        return json!({
            "effective_working_state":"unknown",
            "effective_working_reason":"runtime_owner_unavailable",
            "effective_working_updated_at":null,
            "effective_active_task_id":null,
            "effective_status_source":"none",
            "effective_blocked_kind":null,
            "effective_status_message":null,
            "effective_progress":null,
            "runtime_observation_error":error.to_string()
        })
        .as_object()
        .cloned()
        .expect("working state projection");
    }
    let actual = super::local_headless::structured_state(group_id, &actor.id);
    let retained_pty = cccc_runtime::status(group_id, &actor.id).is_ok_and(|status| status.running);
    let runner_effective = if !actor.external_session_id.is_empty() {
        "headless"
    } else if let Some(actual) = actual.as_ref() {
        actual["runner"].as_str().unwrap_or("pty")
    } else if retained_pty {
        "pty"
    } else {
        match actor.runtime.runner_for(actor.runtime_mode) {
            RunnerKind::Headless => "headless",
            RunnerKind::Pty => "pty",
        }
    };
    fields(home, actor, group_id, running, runner_effective)
}

pub(super) fn fields(
    home: &HomeLayout,
    actor: &Actor,
    group_id: &str,
    running: bool,
    runner_effective: &str,
) -> Map<String, Value> {
    let status = super::agent_status::resolve(&super::agent_status::StatusQuery {
        home,
        actor,
        group_id,
        running,
        runner_effective,
    });
    let (pty_last_output_at, pty_quiet_seconds) = if running && runner_effective == "pty" {
        pty_output_observation(group_id, &actor.id)
    } else {
        (Value::Null, Value::Null)
    };
    let mut fields = Map::from_iter([
        ("idle_seconds".into(), Value::Null),
        ("runner_effective".into(), json!(runner_effective)),
        ("pty_last_output_at".into(), pty_last_output_at),
        ("pty_quiet_seconds".into(), pty_quiet_seconds),
    ]);
    fields.extend(status.fields());
    fields
}
