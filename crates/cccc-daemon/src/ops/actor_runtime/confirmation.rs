//! Confirmation observation and the managed Claude rollback readiness contract.
use crate::dispatch::OpError;
use crate::ops::codex_voice_analyst::AcpAuthenticationRequired;
use crate::ops::{actor_profile_runtime, local_headless};
use cccc_contracts::{Actor, ActorRuntime};
use cccc_core::{GroupDoc, HomeLayout};
use cccc_runtime::SessionStatus;
use std::sync::Once;

pub(in crate::ops) const AUTOMATIC_LIFECYCLE: &str = "_cccc_automatic_lifecycle";

pub(in crate::ops) fn user_confirmation_retry(request: &cccc_contracts::DaemonRequest) -> bool {
    request
        .args
        .get(AUTOMATIC_LIFECYCLE)
        .and_then(serde_json::Value::as_bool)
        != Some(true)
        && request
            .args
            .get("by")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("user")
            == "user"
}

/// A recovery-owned terminal is interactive, but it is not a ready managed session.
pub(in crate::ops) fn confirmation_required(group_id: &str, actor_id: &str) -> bool {
    local_headless::waiting_for_workspace_trust(group_id, actor_id).unwrap_or(false)
        && !local_headless::running(group_id, actor_id)
        && super::status(group_id, actor_id).is_some_and(|status| status.running)
}

/// Hermes's own first setup is open in the member's terminal and not yet connected.
/// A plain Start, a save of only Enabled and a Group start leave it open, so the
/// user's input is kept; Restart and other saved changes still replace it.
pub(in crate::ops) fn hermes_setup_open(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Result<bool, OpError> {
    if !actor.external_session_id.is_empty()
        || local_headless::running(group_id, &actor.id)
        || !local_headless::confirmation_pending_active(group_id, &actor.id).map_err(OpError::io)?
    {
        return Ok(false);
    }
    Ok(actor_profile_runtime::resolve(home, actor)?.runtime == ActorRuntime::Hermes)
}

/// Match the automatic-delivery pause against the Actor's current effective runtime.
pub(in crate::ops) fn confirmation_pause_applies(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Result<bool, OpError> {
    startup_pause_reason(home, group_id, actor).map(|reason| reason.is_some())
}

fn startup_pause_reason(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Result<Option<&'static str>, OpError> {
    if super::startup_input_paused(group_id, &actor.id) {
        return Ok(Some(super::RUNTIME_CONFIRMATION_PAUSED));
    }
    let paused = local_headless::confirmation_paused(group_id, &actor.id).map_err(|error| {
        // A poisoned registry remains unusable until restart. Actor lists may be
        // polled frequently, so report that one persistent failure only once.
        static REGISTRY_WARNING: Once = Once::new();
        REGISTRY_WARNING.call_once(|| {
            tracing::warn!(kind = ?error.kind(), "confirmation pause registry is unavailable");
        });
        OpError::io(error)
    })?;
    let authentication =
        local_headless::authentication_pause(group_id, actor).map_err(OpError::io)?;
    if !paused && authentication.is_none() {
        return Ok(None);
    }
    let effective = actor_profile_runtime::resolve(home, actor)?;
    if let Some(reason) = authentication
        && effective.runtime == reason.runtime()
        && local_headless::uses_managed_session(&effective)
        && !local_headless::running(group_id, &actor.id)
    {
        return Ok(Some(reason.code()));
    }
    Ok((paused
        && local_headless::pauses_after_confirmation(effective.runtime)
        && local_headless::supports(&effective))
    .then_some(super::RUNTIME_CONFIRMATION_PAUSED))
}

pub(in crate::ops) fn actor_response(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> serde_json::Value {
    let mut value = serde_json::json!(actor);
    if !actor.external_session_id.is_empty() {
        value["external_session_kind"] = serde_json::json!(cccc_core::session_nodes::source_kind(
            &actor.external_session_id
        ));
    }
    if super::retirement(home, group_id, actor).is_ok_and(|state| state.is_some()) {
        value["runtime_retired"] = serde_json::Value::Bool(true);
    }
    if actor.external_session_id.is_empty()
        && let Err(error) =
            crate::session_owner::require_available(home, Some(group_id), Some(&actor.id))
    {
        if let Some(object) = value.as_object_mut() {
            object.extend(super::super::working_state::owner_unavailable_fields(error));
        }
        return value;
    }
    value["runtime_confirmation_required"] =
        serde_json::json!(confirmation_required(group_id, &actor.id));
    if let Some(status) = super::status(group_id, &actor.id)
        && status.running
        && status.startup_input_pending
    {
        let mut startup = serde_json::json!({"generation":status.started_at});
        if status
            .launch
            .is_some_and(|launch| launch.runtime == ActorRuntime::Qoder)
        {
            startup["manual_release"] = serde_json::Value::Bool(true);
        }
        value["runtime_startup_input"] = startup;
    }
    match startup_pause_reason(home, group_id, actor) {
        Ok(reason) => {
            let display_reason = reason
                .filter(|reason| AcpAuthenticationRequired::from_code(reason).is_some())
                .map(str::to_owned)
                .or_else(|| {
                    deepseek_listing_restart_reason(home, group_id, actor)
                        .ok()
                        .flatten()
                });
            value["runtime_confirmation_paused"] =
                serde_json::json!(reason.is_some() || display_reason.is_some());
            value["runtime_confirmation_pause_reason"] = serde_json::json!(display_reason);
        }
        Err(error) => tracing::debug!(group_id, actor_id = %actor.id, code = %error.code,
            "could not observe runtime confirmation pause"),
    }
    value
}

fn deepseek_listing_restart_reason(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Result<Option<String>, OpError> {
    let effective = actor_profile_runtime::resolve(home, actor)?;
    if effective.runtime == ActorRuntime::Deepseek
        && !crate::ops::deepseek_runtime::running(group_id, &actor.id)
    {
        return Ok(crate::ops::deepseek_runtime::manual_restart_reason(
            home, group_id, actor,
        ));
    }
    Ok(None)
}

/// Keep an interactive recovery terminal open, while reporting an unfinished rollback honestly.
pub(in crate::ops) fn restore_runtime(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> Result<Option<SessionStatus>, OpError> {
    let stored_actor = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("not_found", format!("actor not found: {actor_id}")))?;
    if !stored_actor.external_session_id.is_empty() {
        return super::apply(home, group, actor_id, "actor.start");
    }
    let actor = actor_profile_runtime::resolve(home, stored_actor)?;
    let status = super::apply_resolved(home, group, &actor, "actor.start")?;
    require_restored_managed_actor(&group.group_id, &actor)?;
    Ok(status)
}

/// A vanished confirmation or setup PTY is not evidence that the previous owner was restored.
pub(in crate::ops) fn require_restored_managed_actor(
    group_id: &str,
    actor: &Actor,
) -> Result<(), OpError> {
    if local_headless::pauses_after_confirmation(actor.runtime)
        && local_headless::uses_managed_session(actor)
        && !local_headless::running(group_id, &actor.id)
    {
        let pending = confirmation_required(group_id, &actor.id);
        let mut error = OpError::new(
            "runtime_restore_incomplete",
            if pending {
                "Previous agent runtime is waiting for confirmation in its terminal"
            } else {
                "Previous managed agent runtime did not attach after restart"
            },
        );
        error.details.insert(
            "runtime_confirmation_required".into(),
            serde_json::json!(pending),
        );
        return Err(error);
    }
    Ok(())
}
