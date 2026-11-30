//! ChatGPT Dots event turns.

use super::{AgentState, AgentStatus, StatusSource};
use cccc_contracts::{Actor, ActorRuntime};
use cccc_core::HomeLayout;

pub(super) fn status(home: &HomeLayout, group_id: &str, actor: &Actor) -> Option<AgentStatus> {
    if actor.runtime != ActorRuntime::ChatgptDots {
        return None;
    }
    let Ok(runtime) = crate::ops::runtime_state::actor_state(home, group_id, &actor.id) else {
        return Some(AgentStatus::new(
            AgentState::Waiting,
            "dots_state_unavailable",
            StatusSource::Dots,
        ));
    };
    let active_turn = runtime["active_turn_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let mut status = AgentStatus::new(
        if active_turn.is_some() {
            AgentState::Working
        } else {
            AgentState::Waiting
        },
        "dots_event_turn",
        StatusSource::Dots,
    );
    status.updated_at = runtime["updated_at"].as_str().map(str::to_owned);
    status.active_task_id = active_turn;
    Some(status)
}
