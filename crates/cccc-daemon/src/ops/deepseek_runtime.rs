//! DeepSeek's installation and restart policy. The managed ACP session owns the process.
mod failure;
mod launch_command;
mod lifecycle;
mod recovery;

use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};
pub(crate) use failure::normalize_turn_error;
pub(crate) use launch_command::Launch;
pub(crate) use lifecycle::{check_replacement, start_actor};
#[cfg(unix)]
pub(crate) use recovery::TurnDelivery;
pub(crate) use recovery::has_completed_event;
use std::path::Path;

pub(crate) struct Policy {
    pub home: HomeLayout,
    pub group_id: String,
    pub actor_id: String,
    pub created_at: String,
    pub pinned: bool,
}

impl Policy {
    pub fn require_restart(&self, generation: &str, reason: &str) {
        match cccc_core::deepseek_restart_gate::require_manual_restart(
            &self.home,
            &self.group_id,
            &self.actor_id,
            &self.created_at,
            generation,
            reason,
        ) {
            Ok(true) => {}
            Ok(false) => tracing::warn!(actor_id=%self.actor_id, "ignored stale DeepSeek failure"),
            Err(error) => {
                tracing::error!(%error, actor_id=%self.actor_id, "failed to persist DeepSeek manual restart gate")
            }
        }
    }
}

#[cfg(test)]
pub fn start(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
) -> std::io::Result<()> {
    start_with_private_values(home, group, actor, cwd, Vec::new())
}

pub(crate) fn start_with_private_values(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
    private_values: Vec<String>,
) -> std::io::Result<()> {
    let cwd = cwd.canonicalize()?;
    super::local_headless::start_deepseek(home, group, actor, cwd, private_values)
}

pub(super) fn prepare(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
    generation: &str,
) -> std::io::Result<(Launch, std::collections::BTreeMap<String, String>)> {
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
    env.insert(
        cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV.into(),
        generation.to_owned(),
    );
    let member_state = home
        .root()
        .join("groups")
        .join(&group.group_id)
        .join("state/deepseek")
        .join(&actor.id);
    let cccc = super::codex_mcp::resolve_cccc_executable();
    let launch = launch_command::prepare(actor, &mut env, &member_state, cwd, cccc.as_deref())?;
    Ok((launch, env))
}

/// Before waking an unowned actor, apply the gate only to the effective
/// next launch. A switch to another provider must not inherit it.
pub(super) fn launch_blocked(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    actor.external_session_id.is_empty()
        && matches!(
            super::actor_profile_runtime::configured_runtime(home, actor),
            Ok(cccc_contracts::ActorRuntime::Deepseek)
        )
        && manual_restart_required(home, group, actor)
}

/// Listing a member must neither take the launch lock nor infer a pause from a failed read.
pub(super) fn manual_restart_observed(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    cccc_core::deepseek_restart_gate::observe_manual_restart(
        home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
    )
    .unwrap_or(false)
}

pub(super) fn manual_restart_required(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    match cccc_core::deepseek_restart_gate::manual_restart_required(
        home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
    ) {
        Ok(required) => required,
        Err(error) => {
            tracing::error!(
                %error,
                group_id = %group.group_id,
                actor_id = %actor.id,
                "failed to read DeepSeek manual restart gate"
            );
            true
        }
    }
}

#[cfg(test)]
#[path = "deepseek_runtime/dedupe_tests.rs"]
mod dedupe_tests;
#[cfg(all(test, unix))]
#[path = "deepseek_runtime/delivery_tests.rs"]
mod delivery_tests;
#[cfg(test)]
#[path = "deepseek_runtime/launch_command_tests.rs"]
mod launch_command_tests;
