use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::{
    Actor, ActorRuntime, FailedActor, NotStarted, RetiredRuntime, RunnerKind, RuntimeMode,
};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use cccc_runtime::{LaunchSpec, SessionStatus};
use std::path::{Path, PathBuf};

use crate::dispatch::OpError;
use crate::ops::actor_profile_runtime;
use crate::ops::not_started;

mod attributed_reap;
mod confirmation;
mod environment;
mod owner;
#[cfg(all(test, unix))]
mod path_selection_tests;
mod persistence;
mod reconcile;
pub(crate) mod terminal_history;
#[cfg(test)]
mod untrusted_workspace_tests;
mod workspace;
pub(crate) use attributed_reap::reap_group;
#[cfg(test)]
pub(super) use confirmation::require_restored_managed_actor;
pub(super) use confirmation::{
    AUTOMATIC_LIFECYCLE, actor_response, confirmation_pause_applies, confirmation_required,
    hermes_setup_open, restore_runtime, user_confirmation_retry,
};
pub(crate) use owner::{
    OwnerIdentity, OwnerState, RegisteredOwner, as_launched, delivery_owner, hold_browser_work,
    hold_group_browser_work, registered_owner,
};
pub use persistence::persist_lifecycle;
pub(super) use persistence::persist_target_stop;
#[cfg(test)]
pub use reconcile::reap_exited;
pub use reconcile::reconcile_exited;
pub(crate) use reconcile::record_process_exit;
pub(crate) use reconcile::{reap_local_exits, reconcile_observed_exits};
pub(crate) use workspace::LaunchWorkspace;
pub(super) use workspace::{caller_scope, displayed_scope, effective_scope, session_prompt};

/// Claude Code refused the Actor's workspace; only the operator can accept its trust prompt.
pub(crate) const CLAUDE_WORKSPACE_UNTRUSTED: &str = "claude_workspace_untrusted";
pub(crate) const CLAUDE_RESUME_FAILED: &str = "claude_resume_failed";
pub(crate) const RUNTIME_RESUME_FAILED: &str = "runtime_resume_failed";
pub(crate) const RUNTIME_CONFIRMATION_PAUSED: &str = "runtime_confirmation_paused";

/// This is a read of next-launch settings and any process the user retained.
/// A missing Profile can still be shown with its last stored runtime.
pub(super) fn retirement(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> std::io::Result<Option<RetiredRuntime>> {
    let configured = actor_profile_runtime::configured_runtime(home, actor)
        .unwrap_or(actor.runtime)
        .require_active()
        .err();
    if configured.is_some() || !actor.external_session_id.is_empty() {
        return Ok(configured);
    }
    Ok(
        owner::retained_runtime(group_id, actor)?
            .and_then(|runtime| runtime.require_active().err()),
    )
}

pub fn apply(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    kind: &str,
) -> Result<Option<SessionStatus>, OpError> {
    apply_with_stop_target(home, group, actor_id, kind, None)
}

pub(super) fn apply_with_stop_target(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    kind: &str,
    target: Option<&crate::session_owner::OwnedTarget>,
) -> Result<Option<SessionStatus>, OpError> {
    let stored_actor = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("not_found", format!("actor not found: {actor_id}")))?;
    if matches!(kind, "actor.stop" | "actor.restart" | "actor.new_session") {
        super::group_terminal::revoke_member(home, &group.group_id, actor_id);
    }
    if !stored_actor.external_session_id.is_empty() {
        return apply_resolved(home, group, stored_actor, kind);
    }
    let next_actor = if kind == "actor.stop" {
        None
    } else {
        let actor = actor_profile_runtime::resolve(home, stored_actor)?;
        actor.runtime.require_active()?;
        Some(actor)
    };
    // Configuration may already name a different backend. Lifecycle ownership
    // comes from the registries, not from the next launch configuration.
    if matches!(kind, "actor.stop" | "actor.restart" | "actor.new_session") {
        super::dots_events::invalidate(home, group, actor_id)?;
        super::grok_webhook::invalidate(home, group, actor_id)?;
    }
    if stored_actor.runtime.is_web_model()
        && stored_actor.runtime != ActorRuntime::ChatgptDots
        && matches!(kind, "actor.stop" | "actor.restart" | "actor.new_session")
    {
        cccc_core::web_model_connectors::interrupt_automatic_pairings(
            home,
            &group.group_id,
            Some(actor_id),
        )
        .map_err(OpError::io)?;
    }
    if let Some(actor) = next_actor {
        apply_resolved(home, group, &actor, kind)
    } else {
        if let Some(target) = target {
            return target.stop().map_err(OpError::io);
        }
        stop_registered(group, actor_id)
    }
}

pub(super) fn require_owner_observation(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Result<(), OpError> {
    if actor.external_session_id.is_empty() && crate::session_owner::enabled(home) {
        crate::session_owner::snapshot(&group.group_id, &actor.id).map_err(OpError::io)?;
    }
    let _ = (home, group, actor);
    Ok(())
}

/// Restore policy and startup must use the same effective Profile snapshot.
pub(super) fn apply_resolved(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    kind: &str,
) -> Result<Option<SessionStatus>, OpError> {
    if kind != "actor.stop" {
        actor.runtime.require_active()?;
    }
    if !actor.external_session_id.is_empty() {
        let result = external_lifecycle(kind)?;
        if matches!(kind, "actor.start" | "actor.restore") {
            super::capabilities::apply_native_foreman_startup_baseline(home, group, actor);
        }
        return Ok(result);
    }
    if matches!(kind, "actor.start" | "actor.restore")
        && let Some(runtime) =
            owner::retained_runtime(&group.group_id, actor).map_err(OpError::io)?
    {
        runtime.require_active()?;
    }
    let actor_id = &actor.id;
    // Recheck at execution in case an owner became unavailable after the caller's preflight.
    require_owner_observation(home, group, actor)?;
    if actor_id == "voice-secretary" || actor.internal_kind.as_deref() == Some("voice_secretary") {
        return Err(OpError::new(
            "global_secretary_owner",
            "This Group's secretary is managed by the global Voice Secretary; it is not an Actor runtime",
        ));
    }
    if kind != "actor.stop" && cccc_core::runtime_switches::has_pending(group, actor_id) {
        // Its handoff is not written yet; the replacement must not run first.
        return Err(OpError::new(
            "actor_switch_pending",
            "This member's last runtime switch has not finished; it starts once the switch completes",
        ));
    }
    if !matches!(kind, "actor.restart" | "actor.new_session") && actor_is_running(group, actor) {
        // Saving config does not restart an existing session. Explicit restart
        // applies it; start remains idempotent across backend changes too.
        super::local_headless::ensure_viewer(&group.group_id, actor_id).map_err(OpError::io)?;
        super::capabilities::apply_actor_startup_baseline(home, group, actor);
        return Ok(
            if super::local_headless::running(&group.group_id, actor_id) {
                None
            } else {
                status(&group.group_id, actor_id).filter(|status| status.running)
            },
        );
    }
    #[cfg(all(test, unix))]
    start_interleaving::run(&group.group_id, actor_id);
    // A closed confirmation PTY can still belong to its watcher until the next poll,
    // and an open one outlives a daemon restart in its session owner. Neither an
    // automatic delivery nor the restart's restore may cancel it and reopen the prompt,
    // nor replace the session it connected since the check above. The watcher connects
    // the member before it releases its recovery, so pending is read first.
    if matches!(kind, "actor.start" | "actor.restore")
        && (super::local_headless::confirmation_pending_active(&group.group_id, actor_id)
            .map_err(OpError::io)?
            || super::local_headless::running(&group.group_id, actor_id))
    {
        return Ok(None);
    }
    validate_start_command(actor, kind)?;
    // Every entry, automatic or not, refuses a change the saved conversation
    // cannot take before anything is stopped, written or started.
    if kind != "actor.new_session"
        && let Some(conflict) = super::runtime_session::precheck_and_note(home, group, actor)
    {
        return Err(conflict.refusal());
    }
    // A confirmation that ends before connecting pauses only this member.
    // Check it before teardown, startup baselines or provider configuration.
    if startup_input_paused(&group.group_id, actor_id) {
        return Err(OpError::new(
            RUNTIME_CONFIRMATION_PAUSED,
            "The terminal exited before startup input was ready; ask the user to start this member again",
        ));
    }
    if super::local_headless::pauses_after_confirmation(actor.runtime)
        && super::local_headless::supports(actor)
    {
        super::local_headless::ensure_confirmation_allowed(&group.group_id, actor_id)
            .map_err(launch_error)?;
    }
    if let Some(reason) = super::local_headless::authentication_pause(&group.group_id, actor)
        .map_err(OpError::io)?
        .filter(|reason| {
            reason.runtime() == actor.runtime && super::local_headless::uses_managed_session(actor)
        })
    {
        return Err(OpError::new(reason.code(), reason.guidance()));
    }
    // Also retire a disconnected registration whose previous cleanup failed.
    stop_registered(group, actor_id)?;
    persistence::adopt_profile_launch(home, group, actor)?;
    if kind == "actor.new_session" {
        // Pending trust recovery holds the start guard until its launch is
        // attached or discarded. Retire its ownership before removing the
        // receipt, so a late old launch cannot undo the explicit reset.
        super::runtime_session::remove(home, &group.group_id, actor_id).map_err(OpError::io)?;
    }
    super::capabilities::apply_actor_startup_baseline(home, group, actor);
    if actor.runtime == ActorRuntime::Deepseek {
        super::deepseek_runtime::start_actor(home, group, actor)?;
        return Ok(None);
    }
    if super::local_headless::supports(actor) {
        start_local_headless(home, group, actor)?;
        return Ok(None);
    }
    if is_structured(actor) {
        super::runtime_state::record_web_instruction_baseline(home, group, actor);
        return Ok(None);
    }
    start(home, group, actor).map(Some)
}

fn external_lifecycle(kind: &str) -> Result<Option<SessionStatus>, OpError> {
    if matches!(kind, "actor.restart" | "actor.new_session") {
        return Err(OpError::new(
            "external_session_owned",
            "Continue or reset this session in its original runtime; CCCC only controls its collaboration access",
        ));
    }
    Ok(None)
}

pub(super) fn uses_acp_launch(actor: &Actor) -> bool {
    actor.runtime.is_headless_acp(actor.runtime_mode) || actor.runtime == ActorRuntime::Hermes
}

/// A managed Kilo member's group input goes through Kilo's own terminal,
/// which picks the model and mode itself; the user changes them there.
pub(crate) const KILO_TERMINAL_OPTIONS: &str = "kilo_terminal_options";
const CLAUDE_MODEL_FLAG: &str = "claude_model_flag";
/// The member's own command limits it in a way CCCC cannot keep.
pub(super) const COMMAND_LIMIT: &str = "command_limit_unsupported";

/// Only commands that require a user correction stop automatic wake and
/// catch-up. Other argument errors keep their existing recovery policy.
pub(super) fn command_pause_reason(error: &OpError) -> Option<&str> {
    let reason = error
        .details
        .get("reason")
        .and_then(serde_json::Value::as_str);
    match (error.code.as_str(), reason) {
        (KILO_TERMINAL_OPTIONS, _) => Some(KILO_TERMINAL_OPTIONS),
        ("invalid_args", Some(CLAUDE_MODEL_FLAG)) => Some(CLAUDE_MODEL_FLAG),
        (COMMAND_LIMIT, _) => Some(COMMAND_LIMIT),
        _ => None,
    }
}

/// Before replacing a live session, check the same OMP sources as its launcher.
pub(super) fn check_omp_configuration(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    stored_private: bool,
) -> Result<(), OpError> {
    if actor.runtime == ActorRuntime::Omp && actor.runtime_mode == RuntimeMode::Default {
        let (mut target, cwd) = inspect_launch_actor(home, group, actor, stored_private)?;
        super::runtime_mcp::omp::check_terminal(&cwd, &target.command, &mut target.env)
            .map_err(OpError::io)?;
    }
    Ok(())
}

pub(super) fn validate_start_command(actor: &Actor, kind: &str) -> Result<(), OpError> {
    if actor.runtime == ActorRuntime::Omp {
        if actor.runtime_mode == RuntimeMode::Acp {
            return super::codex_voice_analyst::validate_omp_acp_command(&actor.command)
                .map_err(|error| OpError::invalid(error.to_string()));
        }
        return super::runtime_mcp::omp::validate_terminal(&actor.command);
    }
    if actor.runtime == ActorRuntime::Kilo && actor.external_session_id.is_empty() {
        return super::codex_voice_analyst::validate_kilo_member_command(&actor.command)
            .map_err(|error| OpError::new(KILO_TERMINAL_OPTIONS, error.to_string()));
    }
    if actor.runtime == ActorRuntime::Claude {
        super::codex_voice_analyst::validate_claude_model_flag(
            actor.command.get(1..).unwrap_or_default(),
        )
        .map_err(|error| {
            let mut refusal = OpError::invalid(error);
            refusal
                .details
                .insert("reason".into(), serde_json::json!(CLAUDE_MODEL_FLAG));
            refusal
        })?;
    }
    check_arguments(actor.runtime, &actor.command)?;
    if actor.runtime != ActorRuntime::Grok
        || actor.runtime_mode != RuntimeMode::Default
        || actor.command.first().is_some_and(|program| {
            !super::runtime_mcp::is_direct_cli_for(program, "grok", cfg!(windows))
        })
    {
        return Ok(());
    }
    if actor
        .command
        .iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| {
            arg == "--cwd"
                || arg.starts_with("--cwd=")
                || arg == "--worktree"
                || arg.starts_with("--worktree=")
                || arg.starts_with("-w")
        })
    {
        return Err(OpError::invalid(
            "Set the Grok member's working directory in CCCC. The native launch command cannot change it with --cwd or --worktree.",
        ));
    }
    if kind == "actor.new_session"
        && super::runtime_session::grok_terminal_selects_session(&actor.command)
    {
        return Err(OpError::invalid(
            "The Grok command already selects a conversation. Remove its session options before starting a new session from CCCC.",
        ));
    }
    Ok(())
}

/// Read the command as its launch will, with the limits it sets.
fn check_arguments(runtime: ActorRuntime, command: &[String]) -> Result<(), OpError> {
    match runtime {
        ActorRuntime::Codex => super::codex_voice_analyst::CodexLimits::of(command).map(drop),
        ActorRuntime::Claude => super::codex_voice_analyst::validate_claude_arguments(
            command.get(1..).unwrap_or_default(),
        ),
        _ => Ok(()),
    }
    .map_err(refused_command)
}

/// Refuse a limit CCCC cannot keep where it is typed, while someone is there
/// to correct it. The start checks every command again.
pub(super) fn refuse_limit(runtime: ActorRuntime, command: &[String]) -> Result<(), OpError> {
    match check_arguments(runtime, command) {
        Err(error) if error.code == COMMAND_LIMIT => Err(error),
        _ => Ok(()),
    }
}

fn refused_command(error: std::io::Error) -> OpError {
    let Some(limit) = super::codex_voice_analyst::UnkeptLimit::from_io(&error) else {
        return OpError::invalid(error);
    };
    let mut refusal = OpError::new(COMMAND_LIMIT, limit.to_string());
    refusal.details = serde_json::Map::from_iter([
        ("reason".into(), limit.reason.into()),
        ("option".into(), limit.option.clone().into()),
    ]);
    refusal
}

/// The member as a managed launch receives it: Profile resolved, launch
/// environment, CCCC CLI and Hermes profile filled in. `inspect` keeps the
/// provider's configuration untouched, for a continue precheck.
pub(super) fn prepare_launch_actor(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Result<(Actor, std::path::PathBuf), OpError> {
    let actor = environment::resolve_launch_actor(home, group, actor, true)?;
    finish_launch_actor(home, group, actor, false)
}

/// The member as its launch would prepare it, without writing anything.
/// Without `stored_private`, the private values stored for a member outside
/// a Profile are left out, as a switch that clears them launches it.
pub(super) fn inspect_launch_actor(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    stored_private: bool,
) -> Result<(Actor, std::path::PathBuf), OpError> {
    let actor = environment::resolve_launch_actor(home, group, actor, stored_private)?;
    finish_launch_actor(home, group, actor, true)
}

fn finish_launch_actor(
    home: &HomeLayout,
    group: &GroupDoc,
    mut actor: Actor,
    inspect: bool,
) -> Result<(Actor, std::path::PathBuf), OpError> {
    let cwd = working_directory(group, &actor)?;
    let mut env = environment::launch_env(home, group, &actor);
    // Keep the provider search path intact until the managed launcher selects
    // a program. The owner still needs the current controller's CCCC executable.
    super::codex_mcp::set_actor_cli(&mut env);
    // Inspection writes nothing; the setup only adds CCCC's own variables.
    if !inspect && super::local_headless::uses_managed_provider_cli(&actor) {
        super::runtime_mcp::prepare(home, actor.runtime, &actor.command, &cwd, &mut env)?;
    }
    if actor.runtime == ActorRuntime::Hermes {
        // Only this launch's copy names the profile; the saved command stays.
        actor.command = if inspect {
            super::hermes_runtime::inspect_session_launch(&actor.command, &cwd, &env)?
        } else {
            super::hermes_runtime::prepare_session_launch(home, &actor.command, &cwd, &env)?
        };
    }
    actor.env = env;
    Ok((actor, cwd))
}

/// The environment the managed launch will inherit: the owner's copy of the
/// controller's, or none when this process launches the member itself.
pub(super) fn managed_inherited_environment(
    home: &HomeLayout,
    actor: &Actor,
) -> Option<std::collections::BTreeMap<String, String>> {
    if crate::session_owner::enabled(home) {
        return Some(crate::session_owner::managed_host_environment(actor));
    }
    let _ = (home, actor);
    None
}

fn start_local_headless(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> Result<(), OpError> {
    let (actor, _) = prepare_launch_actor(home, group, actor)?;
    let _start_permit = crate::runtime_start_gate::permit(home)
        .map_err(|message| OpError::new("runtime_shutting_down", message))?;
    let result = if crate::session_owner::enabled(home) {
        crate::session_owner::launch_managed(home, group, &actor)
    } else {
        super::local_headless::start(home, group, &actor)
    };
    if let Some(reason) = result
        .as_ref()
        .err()
        .and_then(super::codex_voice_analyst::AcpAuthenticationRequired::from_io)
        && !actor_is_running(group, &actor)
    {
        super::local_headless::pause_authentication(home, &group.group_id, &actor, reason)
            .map_err(OpError::io)?;
    }
    result.map_err(|error| {
        super::runtime_session::note_refused_launch(home, group, &actor.id, &error);
        launch_error(error)
    })
}

/// Whether the saved conversation refuses a start of the stored member. Its
/// start is then skipped, and its confirmation state stays for the user.
pub(super) fn start_refused(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    actor_profile_runtime::resolve(home, actor).is_ok_and(|resolved| {
        super::runtime_session::precheck(home, group, &resolved, true).is_some()
    })
}

fn launch_error(error: std::io::Error) -> OpError {
    if let Some(reason) = super::codex_voice_analyst::AcpAuthenticationRequired::from_io(&error) {
        return OpError::new(reason.code(), reason.guidance());
    }
    if super::local_headless::is_confirmation_paused_error(&error) {
        return OpError::new(RUNTIME_CONFIRMATION_PAUSED, error.to_string());
    }
    if let Some(conflict) = super::resume_refused(&error) {
        return conflict.refusal();
    }
    if super::runtime_session::resume_failure::is_blocked(&error) {
        return OpError::new(RUNTIME_RESUME_FAILED, error.to_string());
    }
    if super::runtime_session::is_claude_resume_blocked(&error) {
        return OpError::new(CLAUDE_RESUME_FAILED, error.to_string());
    }
    if super::codex_voice_analyst::UnkeptLimit::from_io(&error).is_some() {
        return refused_command(error).never_started(NotStarted::Process);
    }
    let Some(workspace) = super::codex_voice_analyst::untrusted_claude_workspace(&error) else {
        let reason = not_started::from_io(&error);
        return OpError::io(error).never_started(reason);
    };
    let mut op_error = OpError::new(CLAUDE_WORKSPACE_UNTRUSTED, error.to_string());
    op_error
        .details
        .insert("workspace".into(), serde_json::json!(workspace));
    op_error
}

/// A rollback restart refused for the same untrusted workspace is not a separate failure: the
/// original error already names the workspace to trust, and the Actor simply stays stopped.
pub(super) fn same_untrusted_workspace(original: &OpError, restart: &OpError) -> bool {
    original.code == CLAUDE_WORKSPACE_UNTRUSTED
        && restart.code == original.code
        && restart.details.get("workspace") == original.details.get("workspace")
}

fn start(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> Result<SessionStatus, OpError> {
    let actor = environment::resolve_launch_actor(home, group, actor, true)?;
    let mut command = if actor.command.is_empty() {
        cccc_runtime::default_command(actor.runtime)
    } else {
        actor.command.clone()
    };
    let grok_command = (actor.runtime == ActorRuntime::Grok).then(|| command.clone());
    let cwd = working_directory(group, &actor)?;
    let mut env = environment::launch_env(home, group, &actor);
    let preferred = command.first().and_then(|program| {
        cccc_runtime::resolve_launch_executable(actor.runtime, program, &env, &cwd)
    });
    cccc_runtime::normalize_pty_launch_path(&mut env, cfg!(windows));
    let cccc = super::codex_mcp::configure_actor_cli(home, &mut env).map_err(OpError::io)?;
    if let Some(program) = command.first_mut() {
        let executable = preferred.or_else(|| {
            super::codex_mcp::resolve_launch_fallback(
                actor.runtime,
                program,
                &env,
                &cwd,
                cccc.as_deref(),
            )
        });
        if let Some(executable) = executable {
            *program = executable.to_string_lossy().into_owned();
        } else {
            let path = Path::new(program);
            if path.is_relative() && path.components().count() > 1 {
                // Keep portable-pty from searching PATH again for a missing relative file.
                *program = cwd.join(path).to_string_lossy().into_owned();
            }
        }
    }
    super::runtime_mcp::prepare(home, actor.runtime, &command, &cwd, &mut env)?;
    if let Some(saved_command) = grok_command
        && let Some(program) = command.first()
        && super::runtime_mcp::is_direct_cli_for(program, "grok", cfg!(windows))
    {
        let cccc = cccc.as_deref().ok_or_else(|| {
            OpError::new(
                "runtime_mcp_executable_missing",
                "cannot locate the CCCC executable for Grok MCP setup",
            )
        })?;
        cccc_core::runtime_mcp::ensure_grok(
            cccc_runtime::compatible_path(&cwd),
            &env,
            cccc,
            program,
        )
        .map_err(|error| {
            // Its first step runs the member's own program, before the terminal.
            let missing = error.kind() == std::io::ErrorKind::NotFound
                && cccc_runtime::resolve_launch_executable(actor.runtime, program, &env, &cwd)
                    .is_none();
            OpError::new("runtime_mcp_setup_failed", error.to_string())
                .never_started(missing.then_some(NotStarted::Command))
        })?;
        if !super::runtime_session::grok_terminal_selects_session(&saved_command)
            && !saved_command.iter().any(|arg| arg == "--")
        {
            let grok = super::runtime_session::GrokLaunch {
                home,
                group_id: &group.group_id,
                actor_id: &actor.id,
                cwd: &cwd,
                command: &saved_command,
                environment: &env,
                executable: program,
            };
            if let Some(args) = grok.terminal_arguments().map_err(|error| {
                super::runtime_session::note_refused_launch(home, group, &actor.id, &error);
                launch_error(error)
            })? {
                command.extend(args);
            }
        }
    }
    if actor.runtime == ActorRuntime::Omp {
        if cccc.is_none() {
            return Err(OpError::new(
                "runtime_mcp_executable_missing",
                "Cannot locate the CCCC executable for OMP.",
            ));
        }
        super::runtime_mcp::omp::configure(home, &cwd, &mut command, &mut env, true)
            .map_err(launch_error)?;
        let id = super::runtime_session::omp::terminal_id(
            home,
            &group.group_id,
            &actor,
            &cwd,
            &command[0],
            &env,
        )
        .map_err(|error| {
            super::runtime_session::note_refused_launch(home, group, &actor.id, &error);
            launch_error(error)
        })?;
        command.extend(["--session-id".into(), id]);
    }
    super::runtime_mcp::inject_pty_arguments(actor.runtime, &mut command, &mut env)?;
    // Only the PTY registry reads these host-owned attribution fields. Managed
    // providers capture their workspace directly; changing their environment
    // would invalidate otherwise compatible persisted conversation receipts.
    env.insert(
        "CCCC_SCOPE_KEY".into(),
        cccc_core::group_scope::effective_scope(group, Some(&actor))
            .map(|scope| scope.scope_key.clone())
            .unwrap_or_default(),
    );
    env.insert(
        "CCCC_ACTOR_GENERATION".into(),
        cccc_core::actors::generation_identity(&actor),
    );
    let _start_permit = crate::runtime_start_gate::permit(home)
        .map_err(|message| OpError::new("runtime_shutting_down", message))?;
    let history =
        terminal_history::config(home, &group.group_id, &actor.id).map_err(OpError::io)?;
    // Read before the launch: a change made while the runtime starts is then
    // reported instead of being taken as what it loaded.
    let instructions = super::instruction_files::Snapshot::read(&cwd);
    // Only words the reason of a launch the system refuses; it blocks nothing.
    let found = command.first().is_some_and(|program| {
        cccc_runtime::resolve_launch_executable(actor.runtime, program, &env, &cwd).is_some()
    });
    let refused = |reason: Option<NotStarted>| match reason {
        Some(NotStarted::Process) if !found => Some(NotStarted::Command),
        reason => reason,
    };
    let spec = LaunchSpec {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        runner: RunnerKind::Pty,
        command,
        cwd,
        env,
        cols: 120,
        rows: 40,
    };
    let launch = cccc_runtime::ActorLaunch {
        runtime: actor.runtime,
        submit: actor.submit,
    };
    let status = if crate::session_owner::enabled(home) {
        crate::session_owner::launch_pty(home, group, &actor, spec, history, launch).map_err(
            |error| {
                let reason = refused(not_started::from_io(&error));
                OpError::io(error).never_started(reason)
            },
        )?
    } else {
        cccc_runtime::start_actor_with_history(spec, history, launch).map_err(|error| {
            let reason = refused(not_started::from_runtime(&error));
            runtime_error(error).never_started(reason)
        })?
    };
    if let Some(snapshot) = instructions {
        super::instruction_files::record(
            home,
            &group.group_id,
            &actor,
            &pty_instruction_session(&status),
            snapshot,
        );
    }
    Ok(status)
}

/// The instruction-file session of a PTY launch; the delivery worker uses the
/// same key.
pub(super) fn pty_instruction_session(status: &SessionStatus) -> String {
    format!("pty:{}", status.started_at)
}

pub(super) fn stop(group: &GroupDoc, actor_id: &str) -> Result<Option<SessionStatus>, OpError> {
    if let Some(stopped) =
        crate::session_owner::stop_actor(&group.group_id, actor_id).map_err(OpError::io)?
    {
        return Ok(stopped);
    }
    match cccc_runtime::stop(&group.group_id, actor_id) {
        Ok(status) => Ok(Some(status)),
        Err(cccc_runtime::RuntimeError::NotFound(_, _)) => Ok(None),
        Err(error) => Err(runtime_error(error)),
    }
}

fn stop_registered(group: &GroupDoc, actor_id: &str) -> Result<Option<SessionStatus>, OpError> {
    if let Some(stopped) =
        crate::session_owner::stop_actor(&group.group_id, actor_id).map_err(OpError::io)?
    {
        return Ok(stopped);
    }
    let result = (|| {
        super::local_headless::stop(&group.group_id, actor_id).map_err(OpError::io)?;
        stop(group, actor_id)
    })();
    result.map_err(|mut error: OpError| {
        error
            .details
            .insert("lifecycle_stage".into(), serde_json::json!("stop"));
        error
    })
}

/// Stop every managed owner registered for the Actor, whatever its saved
/// configuration names, and confirm each stopped. Returns whether one was
/// running. Used when the runtime owner is replaced: an owner that cannot be
/// confirmed stopped must keep the Actor.
pub(super) fn stop_owner_confirmed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> Result<bool, OpError> {
    super::group_terminal::revoke_member(home, &group.group_id, actor_id);
    // A Web Model has no process to stop: its authority is what ends. Old
    // credentials stop working here; cloud work already running does not.
    super::dots_events::invalidate(home, group, actor_id)?;
    super::grok_webhook::invalidate(home, group, actor_id)?;
    cccc_core::web_model_connectors::interrupt_automatic_pairings(
        home,
        &group.group_id,
        Some(actor_id),
    )
    .map_err(OpError::io)?;
    if let Some(snapshot) =
        crate::session_owner::snapshot(&group.group_id, actor_id).map_err(OpError::io)?
    {
        let running = snapshot
            .owner
            .is_some_and(|owner| owner.state == OwnerState::Running);
        crate::session_owner::stop_actor(&group.group_id, actor_id).map_err(OpError::io)?;
        return Ok(running);
    }
    let was_running = super::local_headless::running(&group.group_id, actor_id)
        || cccc_runtime::status(&group.group_id, actor_id).is_ok_and(|status| status.running);
    super::local_headless::stop(&group.group_id, actor_id).map_err(OpError::io)?;
    stop(group, actor_id)?;
    Ok(was_running)
}

pub fn status(group_id: &str, actor_id: &str) -> Option<SessionStatus> {
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => return snapshot.terminal,
        Err(_) => return None,
        Ok(None) => {}
    }
    cccc_runtime::status(group_id, actor_id).ok()
}

pub(super) fn startup_input_paused(group_id: &str, actor_id: &str) -> bool {
    status(group_id, actor_id).is_some_and(|status| !status.running && status.startup_input_pending)
}

/// Whether the Actor's own primary PTY is registered, running or kept after it
/// exited. A saved runner of another kind applies only from the next launch.
pub fn has_primary_pty(group_id: &str, actor_id: &str) -> bool {
    status(group_id, actor_id).is_some_and(|status| status.launch.is_some())
}

#[must_use]
pub fn is_structured(actor: &Actor) -> bool {
    !super::local_headless::uses_managed_session(actor)
        && (actor.runner == RunnerKind::Headless || actor.runtime.is_web_model())
}

#[derive(Default)]
pub struct GroupStart {
    pub statuses: Vec<SessionStatus>,
    pub skipped_retired: Vec<String>,
    /// Members left out because their own process certainly never came up.
    pub failed: Vec<FailedActor>,
}

/// Start the Group's enabled members. One that certainly never started is left
/// out and named. Any other failure stops the members this call started and
/// fails the whole start, because that member may have left something running.
pub fn start_group(
    home: &HomeLayout,
    group: &GroupDoc,
    retry_confirmation: bool,
) -> Result<GroupStart, OpError> {
    let mut statuses = Vec::new();
    let (retired, eligible): (Vec<_>, Vec<_>) = crate::session_owner::read_scope(|| {
        group
            .actors
            .iter()
            .filter(|actor| {
                actor.enabled && !cccc_core::runtime_switches::has_pending(group, &actor.id)
            })
            .partition(|actor| {
                retirement(home, &group.group_id, actor).is_ok_and(|state| state.is_some())
            })
    });
    let mut skipped_retired: Vec<_> = retired.into_iter().map(|actor| actor.id.clone()).collect();
    // A launch command that can never start leaves only its member out. Members
    // that will not launch now (running, or waiting on a confirmation) and
    // other start failures keep their usual handling.
    let mut failed: Vec<FailedActor> = Vec::new();
    let mut refusal = None;
    for actor in &eligible {
        if !actor.external_session_id.is_empty()
            || actor_is_running(group, actor)
            || super::local_headless::confirmation_pending_active(&group.group_id, &actor.id)
                .map_err(OpError::io)?
        {
            continue;
        }
        if let Ok(resolved) = actor_profile_runtime::resolve(home, actor)
            && let Err(mut error) = validate_start_command(&resolved, "actor.start")
        {
            // Name the member, so the user knows which command to fix.
            error.message = format!("{}: {}", actor.id, error.message);
            error
                .details
                .insert("actor_id".into(), serde_json::json!(actor.id));
            failed.push(FailedActor {
                actor_id: actor.id.clone(),
                reason: Some(NotStarted::Process),
            });
            refusal.get_or_insert(error);
        }
    }
    let mut eligible = eligible;
    eligible.retain(|actor| failed.iter().all(|left_out| left_out.actor_id != actor.id));
    if retry_confirmation {
        for actor in &eligible {
            if !actor_is_running(group, actor)
                // A confirmation the user can still answer stays open.
                && !super::local_headless::confirmation_pending_active(
                    &group.group_id,
                    &actor.id,
                )
                .map_err(OpError::io)?
                && !hermes_setup_open(home, &group.group_id, actor)?
                && !start_refused(home, group, actor)
            {
                super::local_headless::retry_confirmation(&group.group_id, &actor.id)
                    .map_err(OpError::io)?;
            }
        }
    }
    let mut started_actor_ids = Vec::new();
    let mut anyone = false;
    for actor in eligible {
        let was_running = actor_is_running(group, actor);
        if !was_running && super::deepseek_runtime::launch_blocked(home, group, actor) {
            continue;
        }
        // A native Grok terminal whose saved conversation failed to resume
        // waits for an explicit start, like the members skipped below.
        if !was_running
            && actor_profile_runtime::resolve(home, actor).is_ok_and(|resolved| {
                super::runtime_session::resume_failure::terminal_pause(
                    home,
                    &group.group_id,
                    &resolved,
                )
                .is_some()
            })
        {
            continue;
        }
        anyone |= was_running;
        match apply(home, group, &actor.id, "actor.start") {
            Ok(status) => {
                anyone = true;
                if !was_running && actor_is_running(group, actor) {
                    started_actor_ids.push(actor.id.clone());
                }
                if let Some(status) = status {
                    statuses.push(status);
                }
            }
            Err(error) if error.code == RetiredRuntime::CODE => {
                skipped_retired.push(actor.id.clone());
            }
            // Each of these pauses only this member until the user acts; the
            // daemon's own restore skips them the same way.
            Err(error)
                if error.code == RUNTIME_CONFIRMATION_PAUSED
                    || error.code == RUNTIME_RESUME_FAILED
                    || error.code == CLAUDE_RESUME_FAILED
                    || error.code == super::runtime_session::decision::Conflict::CODE
                    || super::codex_voice_analyst::AcpAuthenticationRequired::from_code(
                        &error.code,
                    )
                    .is_some() =>
            {
                continue;
            }
            // An owner that does not answer reads as "not running": then even
            // this evidence cannot tell that no earlier process is left.
            Err(OpError {
                not_started: Some(reason),
                ..
            }) if require_owner_observation(home, group, actor).is_ok() => {
                // A member already running stays as it is, whatever its next
                // launch would do.
                if was_running || actor_is_running(group, actor) {
                    anyone = true;
                } else {
                    failed.push(FailedActor {
                        actor_id: actor.id.clone(),
                        reason: Some(reason),
                    });
                }
            }
            Err(error) => {
                let mut rollback_failures = Vec::new();
                for actor_id in started_actor_ids.iter().rev() {
                    if let Err(rollback) = apply(home, group, actor_id, "actor.stop") {
                        rollback_failures.push(format!("{actor_id}: {}", rollback.message));
                    }
                }
                return if rollback_failures.is_empty() {
                    Err(error)
                } else {
                    Err(OpError::new(
                        "rollback_failed",
                        format!(
                            "{}; failed to stop newly started Actors: {}",
                            error.message,
                            rollback_failures.join("; ")
                        ),
                    ))
                };
            }
        }
    }
    if !failed.is_empty() && !anyone {
        // With one command to correct, say what is wrong with it.
        return Err(refusal
            .filter(|_| failed.len() == 1)
            .unwrap_or_else(|| not_started::nobody_started(&failed)));
    }
    Ok(GroupStart {
        statuses,
        skipped_retired,
        failed,
    })
}

pub(super) fn actor_is_running(group: &GroupDoc, actor: &Actor) -> bool {
    super::local_headless::registered_running(&group.group_id, &actor.id)
        .unwrap_or_else(|| status(&group.group_id, &actor.id).is_some_and(|status| status.running))
}

/// Launch of a running receiver on this machine, including a native session.
pub(super) fn local_receiver_launch(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Option<String> {
    if !actor.enabled
        || actor.runtime.is_web_model()
        || cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    {
        return None;
    }
    if !actor.external_session_id.is_empty() {
        let session = cccc_core::local_sessions::read(home, &actor.external_session_id).ok()?;
        return session.host_alive().then_some(session.revision);
    }
    let owner = registered_owner(group_id, &actor.id).ok()??;
    if owner.state != OwnerState::Running {
        return None;
    }
    match owner.identity {
        OwnerIdentity::Managed { generation } => generation,
        OwnerIdentity::DeepSeek { generation } => Some(generation),
        OwnerIdentity::Pty { started_at, .. } => Some(started_at),
    }
}

pub(crate) fn stop_all() -> Result<Vec<SessionStatus>, cccc_runtime::RuntimeError> {
    cccc_runtime::stop_all()
}

pub fn stop_group(home: &HomeLayout, group: &GroupDoc) -> Result<Vec<SessionStatus>, OpError> {
    super::group_terminal::revoke_managed_invitation(home, group);
    super::dots_events::invalidate_group(home, group)?;
    super::grok_webhook::invalidate_group(home, group)?;
    super::local_headless::stop_group(&group.group_id).map_err(OpError::io)?;
    let mut stopped = Vec::new();
    for actor in &group.actors {
        if let Some(status) = stop(group, &actor.id)? {
            stopped.push(status);
        }
    }
    Ok(stopped)
}

pub(super) fn working_directory(group: &GroupDoc, actor: &Actor) -> Result<PathBuf, OpError> {
    let wanted = if actor.default_scope_key.trim().is_empty() {
        &group.active_scope_key
    } else {
        &actor.default_scope_key
    };
    if wanted.is_empty() {
        return Err(OpError::new(
            "missing_project_root",
            "missing project root for group (no active scope)",
        ));
    }
    let scope = cccc_core::group_scope::effective_scope(group, Some(actor)).ok_or_else(|| {
        OpError::new(
            "scope_not_attached",
            format!("scope not attached: {wanted}"),
        )
    })?;
    let path = PathBuf::from(&scope.url);
    if !path.is_dir() {
        let own = wanted != &group.active_scope_key;
        return Err(OpError::new(
            "invalid_project_root",
            format!("project root path does not exist: {}", path.display()),
        )
        .never_started(own.then_some(NotStarted::Project)));
    }
    path.canonicalize()
        .map_err(|error| OpError::new("invalid_project_root", error.to_string()))
}

fn runtime_error(error: cccc_runtime::RuntimeError) -> OpError {
    OpError::new("runtime_error", error.to_string())
}

/// Code a test runs once inside one member's start, between its running check
/// and its recovery check, to replay a recovery that connects the member there.
#[cfg(all(test, unix))]
pub(crate) mod start_interleaving {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    type Hook = Box<dyn FnOnce() + Send>;
    static HOOKS: Mutex<BTreeMap<(String, String), Hook>> = Mutex::new(BTreeMap::new());

    pub(crate) fn after_running_check(
        group_id: &str,
        actor_id: &str,
        hook: impl FnOnce() + Send + 'static,
    ) {
        HOOKS
            .lock()
            .expect("start hooks")
            .insert((group_id.to_owned(), actor_id.to_owned()), Box::new(hook));
    }

    pub(super) fn run(group_id: &str, actor_id: &str) {
        let hook = HOOKS
            .lock()
            .expect("start hooks")
            .remove(&(group_id.to_owned(), actor_id.to_owned()));
        if let Some(hook) = hook {
            hook();
        }
    }
}
