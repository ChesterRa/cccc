use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::{Actor, ActorRuntime, RunnerKind};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};

use super::actor_runtime::{
    OwnerIdentity, OwnerState, RegisteredOwner, delivery_owner, registered_owner,
};

fn live_primary_terminal(group_id: &str, actor_id: &str) -> bool {
    matches!(
        registered_owner(group_id, actor_id),
        Ok(Some(RegisteredOwner {
            identity: OwnerIdentity::Pty { .. },
            state: OwnerState::Running,
        }))
    )
}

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

fn live_antigravity_terminal(
    group_id: &str,
    actor_id: &str,
) -> Option<cccc_runtime::SessionStatus> {
    let status = cccc_runtime::status(group_id, actor_id).ok()?;
    if !status.running {
        return None;
    }
    let launched_runtime = crate::session_owner::snapshot(group_id, actor_id)
        .ok()
        .flatten()
        .and_then(|snapshot| snapshot.terminal_launch)
        .or(status.launch)
        .map(|launch| launch.runtime);
    if launched_runtime.is_some_and(|runtime| runtime != ActorRuntime::Antigravity) {
        return None;
    }
    Some(status)
}

pub(crate) fn antigravity_hook_idle_for_status(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    status: &cccc_runtime::SessionStatus,
) -> bool {
    status.running
        && cccc_core::antigravity_hook::read_live_state(
            home,
            group_id,
            actor_id,
            status.pid,
            &status.started_at,
        )
        .is_some_and(|state| state.status == "idle")
}

/// True when a running Actor reports idle state through either a managed
/// session or Antigravity's native lifecycle hooks, admitting early Mail
/// notices without interrupting active work.
pub(crate) fn ready_for_mail_notice(home: &HomeLayout, group_id: &str, actor_id: &str) -> bool {
    if super::local_headless::ready_for_mail_notice(group_id, actor_id) {
        return true;
    }
    live_antigravity_terminal(group_id, actor_id)
        .is_some_and(|status| antigravity_hook_idle_for_status(home, group_id, actor_id, &status))
}

fn live_antigravity_hook_state(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    configured_runtime: ActorRuntime,
) -> Option<cccc_core::antigravity_hook::HookState> {
    let status = live_antigravity_terminal(group_id, actor_id)?;
    let launched_runtime = crate::session_owner::snapshot(group_id, actor_id)
        .ok()
        .flatten()
        .and_then(|snapshot| snapshot.terminal_launch)
        .or(status.launch)
        .map(|launch| launch.runtime);
    if configured_runtime != ActorRuntime::Antigravity
        && launched_runtime != Some(ActorRuntime::Antigravity)
    {
        return None;
    }
    cccc_core::antigravity_hook::read_live_state(
        home,
        group_id,
        actor_id,
        status.pid,
        &status.started_at,
    )
}

pub fn runtime_actor_fields(
    home: &HomeLayout,
    actor: &Actor,
    group: &GroupDoc,
    running: bool,
) -> Map<String, Value> {
    crate::session_owner::read_scope(|| runtime_actor_snapshot(home, actor, group, running, true))
}

/// Whether a running member currently reports a failed turn or program. Group
/// lists ask this of every running member, so it reads the state alone and never
/// the terminal's last output, which is a separate request to its owner.
pub(super) fn member_reports_error(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    can_report_error(actor)
        && crate::session_owner::read_scope(|| {
            let fields = runtime_actor_snapshot(home, actor, group, true, false);
            reports_error(&group.group_id, actor, &fields)
        })
}

/// Sessions CCCC does not host, and Web Models, report no such state. A disabled
/// member may still be stopping; Groups no longer count it as running.
fn can_report_error(actor: &Actor) -> bool {
    actor.enabled
        && actor.external_session_id.is_empty()
        && actor.internal_kind.is_none()
        && !actor.runtime.is_web_model()
}

/// The same answer from fields already read, as the Web marks it on a message.
pub(super) fn reports_error(group_id: &str, actor: &Actor, fields: &Map<String, Value>) -> bool {
    let error = |value: Option<&Value>| value.and_then(Value::as_str) == Some("error");
    can_report_error(actor)
        && (error(fields.get("effective_working_state"))
            || error(
                fields
                    .get("terminal_program_status")
                    .and_then(|report| report.get("state")),
            ))
        && !super::actor_runtime::confirmation_required(group_id, &actor.id)
}

/// What an Actor reports while its session owner cannot be read.
pub(super) fn owner_unavailable_fields(error: impl std::fmt::Display) -> Map<String, Value> {
    json!({
        "effective_working_state":"unknown",
        "effective_working_reason":"runtime_owner_unavailable",
        "effective_working_updated_at":null,
        "effective_active_task_id":null,
        "runtime_observation_error":error.to_string()
    })
    .as_object()
    .cloned()
    .expect("working state projection")
}

fn terminal_program_observation(group_id: &str, actor: &Actor) -> Option<Value> {
    let report_if_current =
        |terminal: cccc_runtime::SessionStatus,
         observation: cccc_runtime::TerminalProgramObservation| {
            if !terminal.running
                || terminal.actor_generation != cccc_core::actors::generation_identity(actor)
                || observation.revision == 0
            {
                return None;
            }
            let report = observation.report;
            Some(json!({
                "session_started_at": terminal.started_at,
                "revision": observation.revision,
                "state": report.map(|report| report.state),
                "waiting_for": report.and_then(|report| report.waiting_for),
            }))
        };
    if let Some(snapshot) = crate::session_owner::snapshot(group_id, &actor.id).ok()? {
        let terminal = snapshot.terminal?;
        if snapshot.actor.actor_created_at != actor.created_at
            || snapshot.actor.generation.as_deref() != Some(terminal.started_at.as_str())
            || snapshot.terminal_launch.is_none()
        {
            return None;
        }
        return report_if_current(terminal, snapshot.terminal_program_status?);
    }
    let (terminal, observation) =
        cccc_runtime::status_with_program_report(group_id, &actor.id).ok()?;
    terminal.launch?;
    report_if_current(terminal, observation)
}

fn runtime_actor_snapshot(
    home: &HomeLayout,
    actor: &Actor,
    group: &GroupDoc,
    running: bool,
    last_output: bool,
) -> Map<String, Value> {
    let group_id = group.group_id.as_str();
    if actor.external_session_id.is_empty()
        && let Err(error) =
            crate::session_owner::require_available(home, Some(group_id), Some(&actor.id))
    {
        return owner_unavailable_fields(error);
    }
    let actual = super::local_headless::structured_state(group_id, &actor.id);
    let terminal = cccc_runtime::status(group_id, &actor.id)
        .ok()
        .filter(|s| s.running);
    let runner_effective = if !actor.external_session_id.is_empty() {
        "headless"
    } else if let Some(actual) = actual.as_ref() {
        actual["runner"].as_str().unwrap_or("pty")
    } else if terminal.is_some() {
        "pty"
    } else {
        match actor.runtime.runner_for(actor.runtime_mode) {
            RunnerKind::Headless => "headless",
            RunnerKind::Pty => "pty",
        }
    };
    let mut result = if last_output {
        fields(home, actor, group, running, runner_effective)
    } else {
        state_fields(home, actor, group, running, runner_effective)
    };
    // This is the member's displayed readiness, not a turn or an admission signal.
    if result["effective_working_state"] == "idle"
        && actual
            .as_ref()
            .is_some_and(|state| state["runtime"] == "codex")
        && terminal.is_some_and(|t| t.launch.is_none() && t.startup_input_pending)
    {
        result.insert("effective_working_state".into(), json!("waiting"));
        result.insert(
            "effective_working_reason".into(),
            json!("managed_agent_session_pending"),
        );
        result.insert("effective_working_updated_at".into(), Value::Null);
    }
    result
}

/// A Web Model member's CCCC turn, from the canonical active turn that a claim
/// sets and completion clears. A browser keeps its claimed turn until
/// completion, including while it submits. Grok and Dots executions can be
/// retired while the turn stays open for the user to resolve; that turn is
/// interrupted, not working. Without a claimed turn the member is idle, and
/// whether its connection is ready is shown by its own panel. Idle carries no
/// timestamp: idle polls and browser heartbeats rewrite the stored record.
fn web_model_turn_state(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> (String, String, Option<String>, Option<String>) {
    let dots = actor.runtime == ActorRuntime::ChatgptDots;
    let reason =
        |dots_reason: &str, other: &str| (if dots { dots_reason } else { other }).to_owned();
    let unavailable = || {
        (
            "unknown".to_owned(),
            reason("dots_state_unavailable", "web_model_turn_state_unavailable"),
            None,
            None,
        )
    };
    let runtime = super::runtime_state::group_actor_state(group, &actor.id);
    let Some(turn_id) = runtime["active_turn_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
    else {
        return (
            "idle".to_owned(),
            reason("dots_event_turn", "web_model_turn"),
            None,
            None,
        );
    };
    let execution = match actor.runtime {
        ActorRuntime::ChatgptDots => {
            super::dots_events::active_turn_execution(home, group, actor, &runtime)
        }
        ActorRuntime::GrokWebModel => {
            super::grok_webhook::active_turn_execution(home, group, actor, &runtime)
        }
        _ => {
            return (
                "working".to_owned(),
                "web_model_turn".to_owned(),
                None,
                Some(turn_id),
            );
        }
    };
    match execution {
        Ok(Some(execution)) => (
            "working".to_owned(),
            reason("dots_event_turn", "web_model_turn"),
            execution["claimed_at"].as_str().map(str::to_owned),
            Some(turn_id),
        ),
        Ok(None) => (
            "waiting".to_owned(),
            reason("dots_execution_interrupted", "web_model_turn_interrupted"),
            None,
            None,
        ),
        Err(_) => unavailable(),
    }
}

fn unknown_headless_turn() -> (String, String, Option<String>, Option<String>) {
    (
        "unknown".to_owned(),
        "headless_running_state_unknown".to_owned(),
        None,
        None,
    )
}

// A session owner that survived an update can still report the old observation.
pub(super) fn retained_deepseek_turn(
    group_id: &str,
    actor: &Actor,
) -> Option<Option<super::local_headless::HeadlessStatus>> {
    {
        if actor.external_session_id.is_empty()
            && let Some(snapshot) = crate::session_owner::snapshot(group_id, &actor.id).ok()?
        {
            use crate::ops::actor_runtime::{OwnerIdentity, OwnerState};
            let owner = snapshot.owner?;
            let OwnerIdentity::DeepSeek { generation } = owner.identity else {
                return None;
            };
            if owner.state != OwnerState::Running {
                return None;
            }
            if snapshot.actor.actor_created_at != actor.created_at {
                return None;
            }
            if snapshot.actor.generation.as_deref() != Some(generation.as_str()) {
                return Some(None);
            }
            return Some(snapshot.deepseek_turn);
        }
    }
    None
}

pub(super) fn fields(
    home: &HomeLayout,
    actor: &Actor,
    group: &GroupDoc,
    running: bool,
    runner_effective: &str,
) -> Map<String, Value> {
    let mut fields = state_fields(home, actor, group, running, runner_effective);
    let (last_output_at, quiet_seconds) = if running && fields["runner_effective"] == "pty" {
        pty_output_observation(&group.group_id, &actor.id)
    } else {
        (Value::Null, Value::Null)
    };
    fields.insert("pty_last_output_at".into(), last_output_at);
    fields.insert("pty_quiet_seconds".into(), quiet_seconds);
    fields
}

fn state_fields(
    home: &HomeLayout,
    actor: &Actor,
    group: &GroupDoc,
    running: bool,
    runner_effective: &str,
) -> Map<String, Value> {
    let group_id = group.group_id.as_str();
    let deepseek = running
        .then(|| retained_deepseek_turn(group_id, actor))
        .flatten();
    let runner_effective = if deepseek.is_some() {
        "headless"
    } else {
        runner_effective
    };
    let live_managed = super::local_headless::running(group_id, &actor.id);
    let configured_managed = super::local_headless::uses_managed_session(actor);
    let local_state = running
        .then(|| super::local_headless::status(group_id, &actor.id))
        .flatten();
    let (state, reason, updated_at, active_task_id) = if !running {
        (
            "stopped".to_owned(),
            "runner_not_running".to_owned(),
            None,
            None,
        )
    } else if let Some(deepseek) = deepseek {
        if let Some(turn) = deepseek {
            let reason = turn.reason.unwrap_or_else(|| {
                match turn.status.as_str() {
                    "working" => "headless_turn_active",
                    "idle" => "headless_turn_idle",
                    _ => "headless_turn_failed",
                }
                .to_owned()
            });
            (turn.status, reason, Some(turn.updated_at), turn.task_id)
        } else {
            unknown_headless_turn()
        }
    } else if let Some(local_state) = local_state {
        (
            local_state.status,
            local_state.reason.unwrap_or_else(|| {
                if runner_effective == "pty" {
                    "managed_agent_session".to_owned()
                } else {
                    "provider_headless_session".to_owned()
                }
            }),
            Some(local_state.updated_at),
            local_state.task_id,
        )
    } else if live_managed {
        (
            "waiting".to_owned(),
            "managed_agent_session_pending".to_owned(),
            None,
            None,
        )
    } else if runner_effective == "pty"
        && let Some(hook) = live_antigravity_hook_state(home, group_id, &actor.id, actor.runtime)
    {
        (
            hook.status,
            "antigravity_hook".to_owned(),
            Some(hook.updated_at),
            None,
        )
    } else if configured_managed
        && (runner_effective != "pty" || !live_primary_terminal(group_id, &actor.id))
    {
        (
            "waiting".to_owned(),
            "managed_agent_session_pending".to_owned(),
            None,
            None,
        )
    } else if runner_effective == "headless"
        && actor.runtime.is_web_model()
        // A push session started before the Actor was saved as a Web Model
        // keeps serving it, and its turns are not CCCC's to report.
        && delivery_owner(group_id, actor).is_ok_and(|owner| owner.is_none())
    {
        web_model_turn_state(home, group, actor)
    } else if runner_effective == "headless" {
        // A running process alone proves neither an idle turn nor its age.
        unknown_headless_turn()
    } else {
        (
            "waiting".to_owned(),
            "pty_running_state_unknown".to_owned(),
            None,
            None,
        )
    };
    let terminal_program_status = if reason == "pty_running_state_unknown" {
        terminal_program_observation(group_id, actor)
    } else {
        None
    };
    let mut fields = Map::from_iter([
        ("idle_seconds".into(), Value::Null),
        ("runner_effective".into(), json!(runner_effective)),
        ("effective_working_state".into(), json!(state)),
        ("effective_working_reason".into(), json!(reason)),
        ("effective_working_updated_at".into(), json!(updated_at)),
        ("effective_active_task_id".into(), json!(active_task_id)),
    ]);
    if let Some(observation) = terminal_program_status {
        fields.insert("terminal_program_status".into(), observation);
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_reports_an_error_from_its_own_session_or_terminal_program_only() {
        let fields = |state: &str, report: Value| {
            Map::from_iter([
                ("effective_working_state".into(), json!(state)),
                ("terminal_program_status".into(), report),
            ])
        };
        let failed = fields("error", Value::Null);
        let mut actor = Actor::new("peer");
        assert!(reports_error("g_none", &actor, &failed));
        assert!(reports_error(
            "g_none",
            &actor,
            &fields("waiting", json!({"state":"error"}))
        ));
        for quiet in [
            fields("working", Value::Null),
            fields("idle", Value::Null),
            fields("unknown", Value::Null),
            fields("waiting", json!({"state":null})),
            fields("waiting", json!({"state":"blocked"})),
        ] {
            assert!(!reports_error("g_none", &actor, &quiet), "{quiet:?}");
        }
        actor.enabled = false;
        assert!(!reports_error("g_none", &actor, &failed));
        actor.enabled = true;
        actor.external_session_id = "native".into();
        assert!(!reports_error("g_none", &actor, &failed));
        actor.external_session_id.clear();
        actor.runtime = cccc_contracts::ActorRuntime::WebModel;
        assert!(!reports_error("g_none", &actor, &failed));
    }
}
