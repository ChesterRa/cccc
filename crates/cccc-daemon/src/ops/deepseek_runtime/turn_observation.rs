use super::{RuntimeEntry, entry_running, sessions};
use crate::ops::local_headless::HeadlessStatus;
use cccc_contracts::Actor;
use std::sync::Arc;

fn entry(group_id: &str, actor_id: &str) -> Option<Arc<RuntimeEntry>> {
    sessions()
        .read()
        .ok()?
        .get(&(group_id.to_owned(), actor_id.to_owned()))
        .cloned()
}

impl RuntimeEntry {
    pub(super) fn observe_turn_start(&self, turn_id: &str, updated_at: String) {
        if let Ok(mut turn) = self.turn.lock() {
            *turn = Some(HeadlessStatus {
                status: "working".into(),
                task_id: Some(turn_id.to_owned()),
                updated_at,
                pid: None,
                reason: None,
            });
        }
    }

    /// The prompt write could have reached the provider before the start could
    /// be recorded. Any earlier idle or failure is no longer authoritative.
    pub(super) fn clear_turn_observation(&self) {
        if let Ok(mut turn) = self.turn.lock() {
            *turn = None;
        }
    }

    pub(super) fn settle_turn_observation(&self, turn_id: &str, status: Option<HeadlessStatus>) {
        if let Ok(mut turn) = self.turn.lock()
            && turn.as_ref().and_then(|current| current.task_id.as_deref()) == Some(turn_id)
        {
            *turn = status;
        }
    }

    fn observed_turn(&self) -> Option<HeadlessStatus> {
        self.turn.lock().ok()?.clone()
    }
}

/// Only the holder of the specified, still-running launch may publish its turn.
#[cfg(unix)]
pub(crate) fn owned_turn(
    group_id: &str,
    actor_id: &str,
    actor_created_at: &str,
    generation: &str,
) -> Option<HeadlessStatus> {
    let holder = entry(group_id, actor_id)?;
    if holder.actor_created_at != actor_created_at
        || holder.generation != generation
        || !entry_running(&holder)
    {
        return None;
    }
    holder.observed_turn()
}

/// The outer option identifies an actual running DeepSeek session. Its inner
/// observation can be absent, for example when an older owner is retained.
pub(crate) fn running_turn(group_id: &str, actor: &Actor) -> Option<Option<HeadlessStatus>> {
    if !actor.external_session_id.is_empty() {
        return None;
    }
    #[cfg(unix)]
    if let Some(snapshot) = crate::session_owner::snapshot(group_id, &actor.id).ok()? {
        use crate::ops::actor_runtime::{OwnerIdentity, OwnerState};
        let owner = snapshot.owner?;
        let OwnerIdentity::DeepSeek { generation } = owner.identity else {
            return None;
        };
        if owner.state != OwnerState::Running {
            return None;
        }
        if snapshot.actor.actor_created_at != actor.created_at
            || snapshot.actor.generation.as_deref() != Some(generation.as_str())
        {
            return Some(None);
        }
        return Some(snapshot.deepseek_turn);
    }
    let holder = entry(group_id, &actor.id)?;
    if !entry_running(&holder) {
        return None;
    }
    if holder.actor_created_at != actor.created_at {
        return Some(None);
    }
    Some(holder.observed_turn())
}
