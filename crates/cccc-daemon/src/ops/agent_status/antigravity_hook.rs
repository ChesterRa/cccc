//! Antigravity native lifecycle hooks bound to one PTY launch.

use super::{AgentState, AgentStatus, StatusSource};
use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::ActorRuntime;
use cccc_core::HomeLayout;
use cccc_core::antigravity_hook::HookState;

fn launched_runtime(
    group_id: &str,
    actor_id: &str,
    session: &cccc_runtime::SessionStatus,
) -> Option<ActorRuntime> {
    #[cfg(unix)]
    let launch = crate::session_owner::snapshot(group_id, actor_id)
        .ok()
        .flatten()
        .and_then(|snapshot| snapshot.terminal_launch)
        .or(session.launch);
    #[cfg(not(unix))]
    let launch = {
        let _ = (group_id, actor_id);
        session.launch
    };
    launch.map(|launch| launch.runtime)
}

fn live_state(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    session: &cccc_runtime::SessionStatus,
) -> Option<HookState> {
    cccc_core::antigravity_hook::read_live_state(
        home,
        group_id,
        actor_id,
        session.pid,
        &session.started_at,
    )
}

/// The hook state of a running Antigravity PTY. With a configured runtime,
/// either that configuration or the actual launch must be Antigravity.
pub(super) fn status(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    configured_runtime: Option<ActorRuntime>,
) -> Option<AgentStatus> {
    let session = cccc_runtime::status(group_id, actor_id).ok()?;
    if !session.running {
        return None;
    }
    let launched = launched_runtime(group_id, actor_id, &session);
    if launched.is_some_and(|runtime| runtime != ActorRuntime::Antigravity) {
        return None;
    }
    if let Some(configured) = configured_runtime
        && configured != ActorRuntime::Antigravity
        && launched != Some(ActorRuntime::Antigravity)
    {
        return None;
    }
    let hook = live_state(home, group_id, actor_id, &session)?;
    let mut status = AgentStatus::new(
        AgentState::parse(&hook.status),
        "antigravity_hook",
        StatusSource::AntigravityHook,
    );
    status.turn_ended = hook.status == "idle";
    status.updated_at = Some(hook.updated_at);
    Some(status)
}

/// Whether that launch's hooks report idle; `None` without a hook binding.
pub(super) fn turn_ended_for_session(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    session: &cccc_runtime::SessionStatus,
) -> Option<bool> {
    live_state(home, group_id, actor_id, session).map(|hook| hook.status == "idle")
}
