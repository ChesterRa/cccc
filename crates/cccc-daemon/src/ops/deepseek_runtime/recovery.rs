use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};

// One source can have multiple recipients. The same member keeps its
// completion across process restarts, but a replacement with its name does not.
pub(super) fn completion_key(group: &GroupDoc, actor: &Actor, event_id: &str) -> String {
    let delivery = crate::ops::runtime_delivery::delivery_id(
        &group.group_id,
        &actor.id,
        &actor.created_at,
        event_id,
    );
    format!("deepseek.completed:{delivery}")
}

pub(super) fn has_completed_event(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event_id: &str,
) -> bool {
    crate::ops::local_headless::contains_event_dedupe(
        home,
        &group.group_id,
        &completion_key(group, actor, event_id),
    )
    .unwrap_or(false)
}
