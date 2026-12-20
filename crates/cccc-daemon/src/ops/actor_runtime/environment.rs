use crate::dispatch::OpError;
use crate::ops::{actor_profile_runtime, actor_secrets};
use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};
use std::collections::BTreeMap;

/// The member with its Profile and private values applied. Without
/// `stored_private`, a member outside a Profile leaves out the private values
/// stored for it, as it launches after a switch that clears them.
pub(super) fn resolve_launch_actor(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    stored_private: bool,
) -> Result<Actor, OpError> {
    let mut actor = actor_profile_runtime::resolve(home, actor)?;
    actor.env = if stored_private || !actor.profile_id.is_empty() {
        actor_secrets::effective_values(home, &group.group_id, &actor)?
    } else {
        actor_secrets::merge_private_values(&actor, BTreeMap::new())
    };
    Ok(actor)
}

pub(super) fn launch_env(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> BTreeMap<String, String> {
    let mut env = actor.env.clone();
    env.insert(
        "CCCC_HOME".into(),
        home.root().to_string_lossy().into_owned(),
    );
    if let Some(runtime_dir) = home.runtime_dir() {
        env.insert(
            "CCCC_RUNTIME_DIR".into(),
            runtime_dir.to_string_lossy().into_owned(),
        );
    }
    env.insert("CCCC_GROUP_ID".into(), group.group_id.clone());
    env.insert("CCCC_ACTOR_ID".into(), actor.id.clone());
    env
}
