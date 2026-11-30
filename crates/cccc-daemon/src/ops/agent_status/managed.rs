//! Managed agent sessions (CCCC-hosted app-server, ACP or RPC sessions).

use super::{AgentState, AgentStatus, StatusSource};
use cccc_contracts::Actor;

/// The live managed session's own state, or its pending registration.
pub(super) fn live(group_id: &str, actor_id: &str, pty: bool) -> Option<AgentStatus> {
    if let Some(local) = crate::ops::local_headless::status(group_id, actor_id) {
        let reason = local.reason.unwrap_or_else(|| {
            if pty {
                "managed_agent_session".to_owned()
            } else {
                "provider_headless_session".to_owned()
            }
        });
        let mut status = AgentStatus::new(
            AgentState::parse(&local.status),
            &reason,
            StatusSource::ManagedSession,
        );
        status.updated_at = Some(local.updated_at);
        status.active_task_id = local.task_id;
        return Some(status);
    }
    crate::ops::local_headless::running(group_id, actor_id).then(pending)
}

/// An Actor configured for a managed session whose session has not
/// registered yet.
pub(super) fn configured_pending(actor: &Actor) -> Option<AgentStatus> {
    crate::ops::local_headless::uses_managed_session(actor).then(pending)
}

fn pending() -> AgentStatus {
    AgentStatus::new(
        AgentState::Waiting,
        "managed_agent_session_pending",
        StatusSource::ManagedSession,
    )
}
