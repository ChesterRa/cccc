//! Same-user native sessions, using ordinary Groups, Actors and delivery receipts.
use super::operation::{
    Operation,
    Policy::{GlobalWrite, Read, ResourceOwned, Write},
};
use crate::dispatch::{OpError, OpResult, object, required_arg, string_arg};
use cccc_contracts::local_session::{
    LocalSessionRecovery, LocalSessionRecoveryState, LocalSessionRuntime, LocalSessionShell,
    SessionSourceKind,
};
use cccc_contracts::session_node::{
    DEVICE_SESSION_RUNTIMES, DeviceSessionSource, SESSION_NODE_PROTOCOL, SESSION_NODE_RELAY_TICKET,
};
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, GroupState};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::AtomicBool;

mod codex;
mod conversations;
mod diagnostics;
mod node_delivery;
mod resume;
mod source_control;
mod store;
mod transport;

#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "local_session_list" => Operation::new(Read, list),
        "local_session_control" => Operation::new(GlobalWrite, source_control::control),
        "local_session_recheck" => Operation::new(ResourceOwned, diagnostics::recheck),
        "session_node_incoming" => Operation::new(ResourceOwned, node_delivery::receive),
        "session_node_source_list" => Operation::new(Read, device_source_list),
        "session_node_capabilities" => Operation::new(Read, |_, request| {
            local(request)?;
            object(json!({
                "protocol": SESSION_NODE_PROTOCOL,
                "relay_ticket_version": SESSION_NODE_RELAY_TICKET,
                "runtimes": DEVICE_SESSION_RUNTIMES,
            }))
        }),
        "local_session_recovery" => Operation::new(Read, recovery),
        "local_session_refresh" => Operation::new(ResourceOwned, refresh),
        "local_session_receiver_attach" => Operation::new(GlobalWrite, attach),
        "local_session_receiver_heartbeat" => Operation::new(ResourceOwned, heartbeat),
        "local_session_receiver_next" => Operation::new(ResourceOwned, next),
        "local_session_receiver_ack" => Operation::new(ResourceOwned, acknowledge),
        "local_session_receiver_detach" => Operation::new(ResourceOwned, detach),
        "local_session_conversation" => Operation::new(GlobalWrite, conversations::create),
        "local_session_join" => Operation::new(Write, conversations::join),
        "local_session_send" => Operation::new(Write, |home, request| {
            // Before the send can create or reuse a conversation.
            super::messaging::accept_arguments(
                request,
                cccc_contracts::message_args::MessageWrite::LocalSessionSend,
            )?;
            conversations::send(home, request)
        }),
        "local_session_leave" => Operation::new(Write, conversations::leave),
        _ => return None,
    })
}

fn local(request: &DaemonRequest) -> Result<(), OpError> {
    if request.args.contains_key("_cccc_web_binding") {
        return Err(OpError::new(
            "permission_denied",
            "Local session access is unavailable to cloud connectors",
        ));
    }
    Ok(())
}

fn native_id(request: &DaemonRequest, name: &str) -> Result<String, OpError> {
    let value = required_arg(request, name)?;
    if value.len() > 256
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
    {
        return Err(OpError::new(
            "invalid_args",
            format!("{name} must be a native session identifier"),
        ));
    }
    Ok(value)
}

fn list(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    let include_offline = request
        .args
        .get("include_offline")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut result = object(
        json!({"sources":store::local_sources(home)?.into_iter().filter(|s| include_offline || s.connected).collect::<Vec<_>>()}),
    )?;
    source_control::project(home, &mut result)?;
    if let Some(source_id) = string_arg(request, "source_id") {
        let groups = GroupStore::new(home.clone()).map_err(OpError::io)?;
        let mut memberships = Vec::new();
        for meta in groups.list().map_err(OpError::io)? {
            let group = match groups.load(&meta.group_id) {
                Ok(group) => group,
                Err(error) => {
                    tracing::warn!(group_id = %meta.group_id, %error, "Skipping unavailable Group during native membership discovery");
                    continue;
                }
            };
            for actor in group
                .actors
                .iter()
                .filter(|actor| actor.external_session_id == source_id)
            {
                memberships.push(json!({
                    "group_id":group.group_id,
                    "group_title":group.title,
                    "actor_id":actor.id,
                    "role":cccc_core::actors::effective_role(&group, &actor.id),
                    "enabled":actor.enabled,
                    "group_state":group.state,
                    "group_running":group.running,
                }));
            }
        }
        result.insert("self_memberships".into(), json!(memberships));
    }
    Ok(result)
}

fn device_source_list(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    source_control::administrator(request)?;
    let include_offline = match request.args.get("include_offline") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| OpError::new("invalid_args", "include_offline must be a boolean"))?,
    };
    let sources = store::device_sources(home, include_offline)?
        .into_iter()
        .map(|remote| DeviceSessionSource {
            source_id: remote.source.source_id,
            source_revision: remote.session_revision,
            source_kind: SessionSourceKind::Device,
            runtime: remote.source.runtime,
            node_id: remote.node_id,
            node_name: remote.node_name,
            title: remote.source.title,
            cwd: remote.source.cwd,
            connected: remote.source.connected,
        })
        .collect::<Vec<_>>();
    object(json!({"sources": sources}))
}

fn recovery_actor(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<(Actor, LocalSessionRuntime), OpError> {
    local(request)?;
    if request.args.contains_key("source_id")
        || request.args.get("by").is_some_and(|by| by != "user")
    {
        return Err(OpError::new(
            "permission_denied",
            "Local recovery instructions are available only to the user",
        ));
    }
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let group = GroupStore::new(home.clone())
        .and_then(|store| store.load(&group_id))
        .map_err(OpError::not_found)?;
    let actor = cccc_core::actors::find(&group, &actor_id)
        .filter(|actor| !actor.external_session_id.is_empty())
        .cloned()
        .ok_or_else(|| OpError::new("actor_not_found", "Native Actor not found"))?;
    let runtime = match actor.runtime {
        ActorRuntime::Codex => LocalSessionRuntime::Codex,
        ActorRuntime::Claude => LocalSessionRuntime::Claude,
        ActorRuntime::Omp => LocalSessionRuntime::Omp,
        ActorRuntime::Pi => LocalSessionRuntime::Pi,
        ActorRuntime::Opencode => LocalSessionRuntime::Opencode,
        _ => {
            return Err(OpError::new(
                "invalid_actor",
                "Actor is not a native source",
            ));
        }
    };
    Ok((actor, runtime))
}

fn recovery(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (actor, runtime) = recovery_actor(home, request)?;
    recovery_for_actor(home, request, actor, runtime)
}

fn recovery_for_actor(
    home: &HomeLayout,
    request: &DaemonRequest,
    actor: Actor,
    runtime: LocalSessionRuntime,
) -> OpResult {
    use LocalSessionRecoveryState as State;
    use cccc_core::local_sessions::{self as native, NativeHost, RetireReason};

    if cccc_core::session_nodes::is_remote_source(&actor.external_session_id) {
        let state =
            if cccc_core::session_nodes::device_access_ended(home, &actor.external_session_id)
                .unwrap_or(false)
            {
                State::DeviceAccessEnded
            } else if connected(home, &actor.external_session_id) {
                State::Connected
            } else {
                State::Disconnected
            };
        return object(
            json!({"group_id":required_arg(request,"group_id")?,"actor_id":actor.id,"source_id":actor.external_session_id,"recovery": LocalSessionRecovery {
            state,
            cwd: cccc_core::session_nodes::source(home, &actor.external_session_id).ok().map(|source| source.source.cwd),
            shell: LocalSessionShell::Posix,
            command: String::new(),
        }, "remote": true}),
        );
    }

    let disabled = native::integration_disabled(home, runtime).map_err(|_| {
        OpError::new(
            "local_session_recovery_unavailable",
            "Native integration status is unreadable; repair it before recovering this session",
        )
    })?;
    let session = match native::read_record(home, &actor.external_session_id) {
        Ok(session) if session.runtime == runtime => Some(session),
        _ if disabled => None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        _ => {
            return Err(OpError::new(
                "local_session_recovery_unavailable",
                "Native recovery metadata is unreadable; reload the original integration to register it again",
            ));
        }
    };
    let state = if disabled {
        // The durable fence is authoritative even when source cleanup failed
        // or the lifecycle record is absent/unreadable.
        State::IntegrationDisabled
    } else {
        session.as_ref().map_or(State::Unknown, |session| {
            match session.retired {
                Some(RetireReason::SessionEnd) => return State::SessionEnded,
                Some(RetireReason::IntegrationDisabled) => return State::IntegrationDisabled,
                None => {}
            }
            let host = NativeHost::capture(session.host.pid);
            if matches!(&host, Ok(current) if current != &session.host)
                || matches!(&host, Err(error) if error.kind() == std::io::ErrorKind::NotFound)
            {
                return State::HostExited;
            }
            if host.is_err() {
                State::Unknown
            } else if connected(home, &actor.external_session_id) {
                State::Connected
            } else {
                State::Disconnected
            }
        })
    };
    let cwd = session
        .as_ref()
        .map(|session| session.cwd.clone())
        .filter(|cwd| !cwd.is_empty());
    let shell = if cfg!(windows) {
        LocalSessionShell::PowerShell
    } else {
        LocalSessionShell::Posix
    };
    let quote = |value: &str| match shell {
        LocalSessionShell::Posix => shell_words::quote(value).into_owned(),
        LocalSessionShell::PowerShell => native::powershell_quote(value),
    };
    let mut command = match shell {
        LocalSessionShell::Posix => cwd
            .as_ref()
            .map(|cwd| format!("cd -- {} &&\n", quote(cwd)))
            .unwrap_or_default(),
        LocalSessionShell::PowerShell => format!(
            "& {{\n{}",
            cwd.as_ref()
                .map(|cwd| format!(
                    "Set-Location -LiteralPath {} -ErrorAction Stop\n",
                    quote(cwd)
                ))
                .unwrap_or_default()
        ),
    };
    let mut environment = vec![("CCCC_HOME", home.root())];
    if let Some(provider_home) = session.as_ref().and_then(|session| match runtime {
        LocalSessionRuntime::Codex => session.codex_home.as_ref(),
        LocalSessionRuntime::Claude => session.claude_config_dir.as_ref(),
        LocalSessionRuntime::Omp | LocalSessionRuntime::Pi => session.pi_agent_dir.as_ref(),
        LocalSessionRuntime::Opencode => session.opencode_config_dir.as_ref(),
    }) {
        environment.push((
            if runtime == LocalSessionRuntime::Codex {
                "CODEX_HOME"
            } else if runtime == LocalSessionRuntime::Claude {
                "CLAUDE_CONFIG_DIR"
            } else if runtime == LocalSessionRuntime::Opencode {
                "XDG_CONFIG_HOME"
            } else {
                "PI_CODING_AGENT_DIR"
            },
            if runtime == LocalSessionRuntime::Opencode {
                provider_home.parent().unwrap_or(provider_home)
            } else {
                provider_home.as_path()
            },
        ));
    }
    // A named OMP profile ignores PI_CODING_AGENT_DIR, and one set in the
    // terminal where the command runs would win over the default profile.
    if runtime == LocalSessionRuntime::Omp
        && let Some((name, path)) = environment.last_mut()
        && *name == "PI_CODING_AGENT_DIR"
    {
        if let Some(profile) = omp_profile(path) {
            (*name, *path) = ("OMP_PROFILE", profile);
        } else {
            environment.push(("OMP_PROFILE", Path::new("default")));
        }
    }
    for (name, path) in environment {
        let value = quote(&path.to_string_lossy());
        command.push_str(&match shell {
            LocalSessionShell::Posix => format!("{name}={value} "),
            LocalSessionShell::PowerShell => format!("$env:{name} = {value}\n"),
        });
    }
    command.push_str(match runtime {
        LocalSessionRuntime::Codex => "codex resume",
        LocalSessionRuntime::Claude => "claude --resume",
        LocalSessionRuntime::Omp => "omp --resume",
        LocalSessionRuntime::Pi => "pi --session",
        LocalSessionRuntime::Opencode => "opencode --session",
    });
    let native_id = session
        .as_ref()
        .map(|session| session.native_session_id.as_str())
        .or_else(|| {
            (runtime == LocalSessionRuntime::Codex)
                .then(|| actor.external_session_id.strip_prefix("codex:"))
                .flatten()
        })
        .filter(|id| !id.is_empty());
    if let Some(id) = native_id {
        command.push(' ');
        command.push_str(&quote(id));
    }
    if shell == LocalSessionShell::PowerShell {
        command.push_str("\n}");
    }
    object(json!({
        "group_id":required_arg(request,"group_id")?,"actor_id":actor.id,"source_id":actor.external_session_id,
        "recovery":LocalSessionRecovery{state,cwd,shell,command}
    }))
}

/// The name in `<config root>/profiles/<name>/agent`, the folder of a named OMP profile.
fn omp_profile(agent_dir: &Path) -> Option<&Path> {
    let profile = agent_dir.parent()?;
    (agent_dir.ends_with("agent") && profile.parent()?.ends_with("profiles"))
        .then(|| profile.file_name().map(Path::new))
        .flatten()
}

fn refresh(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    use cccc_contracts::local_session::LocalSessionRefreshStatus as Status;
    let (actor, runtime) = recovery_actor(home, request)?;
    let mut status = Status::NotChecked;
    let mut unloaded = None;
    if runtime == LocalSessionRuntime::Codex
        && !cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    {
        match cccc_core::local_sessions::read(home, &actor.external_session_id) {
            Ok(mut session) if session.runtime == runtime && session.host.alive() => {
                match codex::refresh(home, &session) {
                    Ok(Some(check)) => {
                        status = Status::Checked;
                        if check == cccc_runtime::NativeCodexReadiness::ThreadNotLoaded {
                            session.codex_can_receive = false;
                            unloaded = Some(session);
                        }
                    }
                    Ok(None) => status = Status::NotChecked,
                    Err(_) => status = Status::Unavailable,
                }
            }
            // Projection below handles ended, exited or missing metadata. A
            // qualification query must never revive those lifecycle records.
            _ => {}
        }
    }
    // Qualification runs outside the Group permit. Never project a replacement
    // member's private recovery details under the original selection.
    let (current, current_runtime) = recovery_actor(home, request)?;
    if current.external_session_id != actor.external_session_id
        || cccc_core::actors::generation_identity(&current)
            != cccc_core::actors::generation_identity(&actor)
        || current_runtime != runtime
    {
        return Err(OpError::new(
            "local_session_changed",
            "The native member changed; reopen it before refreshing",
        ));
    }
    let mut result = recovery_for_actor(home, request, current, current_runtime)?;
    // The same actor can re-register its thread on another endpoint during
    // the check. Only explain a disconnection of the exact source we probed.
    if let Some(expected) = unloaded
        && result["recovery"]["state"] == "disconnected"
        && cccc_core::local_sessions::read(home, &expected.source_id)
            .is_ok_and(|session| session == expected && session.host.alive())
    {
        result.insert(
            "receive_state".into(),
            json!(cccc_contracts::source_control::ReceiveState::ThreadNotLoaded),
        );
    }
    result.insert("refresh_status".into(), json!(status));
    Ok(result)
}

fn attach(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    let receiver = store::attach(
        home,
        &required_arg(request, "source_id")?,
        &native_id(request, "connection_id")?,
    )?;
    if receiver.kind == SessionSourceKind::Local
        && let Err(error) = resume::restore_memberships(home, &receiver)
    {
        // Recovery is an additional lifecycle action, not the receive lease.
        // An unavailable registry must not disconnect already joined Groups.
        cccc_runtime::diagnostic(format_args!(
            "Could not inspect native conversation recovery: source_id={} error_code={}",
            receiver.source_id, error.code
        ));
    }
    // Attach is a lifecycle event, unlike the frequent receive heartbeats.
    // Establish a baseline for already joined Groups without making an
    // unavailable instruction file or registry a failure of the receive lease.
    if let Ok(groups) = GroupStore::new(home.clone())
        && let Ok(entries) = groups.list()
    {
        for entry in entries {
            if let Ok(group) = groups.load(&entry.group_id) {
                for actor in group
                    .actors
                    .iter()
                    .filter(|actor| actor.external_session_id == receiver.source_id)
                {
                    record_notice_baselines(home, &group, actor);
                }
            }
        }
    }
    object(json!({"source":receiver.source()}))
}

fn heartbeat(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    let receiver = store::heartbeat(
        home,
        &required_arg(request, "source_id")?,
        &required_arg(request, "connection_id")?,
    )?;
    object(json!({"source":receiver.source()}))
}

fn next(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    let receiver = store::receiver(
        home,
        &required_arg(request, "source_id")?,
        &required_arg(request, "connection_id")?,
    )?;
    let handoff = transport::next(home, &receiver)?.map(|handoff| {
        let mut offer = json!(handoff);
        if receiver.kind == SessionSourceKind::Device {
            offer["source_revision"] = json!(receiver.revision);
        }
        offer
    });
    object(json!({"source":receiver.source(),"handoff":handoff}))
}

fn acknowledge(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    let receiver = store::receiver(
        home,
        &required_arg(request, "source_id")?,
        &required_arg(request, "connection_id")?,
    )?;
    let reason = string_arg(request, "reason").unwrap_or_default();
    let outcome = match required_arg(request, "state")?.as_str() {
        "accepted" => transport::Outcome::Accepted,
        "failed" => transport::Outcome::Rejected(reason),
        "ambiguous" => transport::Outcome::Ambiguous(reason),
        "unavailable" if receiver.kind == SessionSourceKind::Device => {
            transport::Outcome::Unavailable
        }
        _ => {
            return Err(OpError::new(
                "invalid_args",
                "state must be accepted, failed or ambiguous",
            ));
        }
    };
    transport::acknowledge(
        home,
        &receiver,
        &required_arg(request, "handoff_id")?,
        outcome,
    )?;
    object(json!({"recorded":true}))
}

/// A connected source chosen as a member's new runtime.
pub(super) fn switch_source(
    home: &HomeLayout,
    source_id: &str,
) -> Result<cccc_contracts::local_session::LocalSessionSource, OpError> {
    conversations::connected_source(home, source_id)
}

/// The same receive readiness that lets an administrator select a device row.
pub(super) fn switch_device_source(
    home: &HomeLayout,
    source_id: &str,
) -> Result<cccc_contracts::session_node::RemoteSessionSource, OpError> {
    store::device_sources(home, false)?
        .into_iter()
        .find(|source| source.source.source_id == source_id)
        .ok_or_else(|| {
            OpError::new(
                "local_session_offline",
                "The selected session on the paired device is no longer available",
            )
        })
}

/// The working directory a switched member takes from its new source.
pub(super) fn switch_scope(
    source: &cccc_contracts::local_session::LocalSessionSource,
    attached: &[cccc_core::Scope],
) -> Result<cccc_core::Scope, OpError> {
    conversations::source_scope(source, attached)
}

pub(super) fn provider(runtime: LocalSessionRuntime) -> ActorRuntime {
    actor_runtime(runtime)
}

/// The title a native source reports for its conversation, if known.
pub(super) fn source_title(home: &HomeLayout, source_id: &str) -> Option<String> {
    if cccc_core::session_nodes::is_remote_source(source_id) {
        return cccc_core::session_nodes::device_source_title(home, source_id);
    }
    cccc_core::local_sessions::read_record(home, source_id)
        .ok()
        .map(|record| record.title)
}

pub(super) fn connected(home: &HomeLayout, source_id: &str) -> bool {
    store::connected(home, source_id)
}

/// Why this computer's registration of a native Codex session cannot take a
/// message now, as read from it when asked.
pub(super) enum CodexUnreachable {
    /// The active registration's recorded host process has positively exited.
    /// A Codex registration can still say it receives after its shared
    /// background server is gone, so `connected` cannot tell this apart.
    HostExited,
    /// The last registration ended with its session (SessionEnd), so no
    /// delivery is attempted until the same conversation registers again. It
    /// says nothing about whether a Codex window shows that conversation now.
    SessionEnded,
}

/// Unreadable metadata, device sources, other runtimes, inconclusive process
/// checks, removed access, a disabled integration and any other end of a
/// registration are unknown.
pub(super) fn codex_unreachable(home: &HomeLayout, source_id: &str) -> Option<CodexUnreachable> {
    use cccc_core::local_sessions::{self as native, RetireReason};
    if source_id.is_empty() || cccc_core::session_nodes::is_remote_source(source_id) {
        return None;
    }
    match native::read(home, source_id) {
        Ok(session) => (session.runtime == LocalSessionRuntime::Codex && session.host.has_exited())
            .then_some(CodexUnreachable::HostExited),
        // `read` refuses an ended registration and a disabled integration
        // alike; count only a SessionEnd while the integration is enabled
        // and access is allowed.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let session = native::read_record(home, source_id).ok()?;
            (session.runtime == LocalSessionRuntime::Codex
                && session.retired == Some(RetireReason::SessionEnd)
                && native::integration_disabled(home, LocalSessionRuntime::Codex).ok()
                    == Some(false)
                && native::source_control::blocked(home, source_id).ok() == Some(false))
            .then_some(CodexUnreachable::SessionEnded)
        }
        Err(_) => None,
    }
}

fn detach(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    local(request)?;
    store::detach(
        home,
        &required_arg(request, "source_id")?,
        &required_arg(request, "connection_id")?,
    )?;
    object(json!({"detached":true}))
}

pub(super) fn session_marker(home: &HomeLayout, source_id: &str) -> Option<String> {
    if cccc_core::session_nodes::is_remote_source(source_id) {
        return cccc_core::session_nodes::source(home, source_id)
            .ok()
            .map(|source| source.session_revision);
    }
    cccc_core::local_sessions::read(home, source_id)
        .ok()
        .filter(cccc_core::local_sessions::NativeSession::host_alive)
        .map(|session| format!("{}:{}", session.revision, session.context_epoch))
}

/// The local native registration a notice is recorded for: its source and
/// registration revision.
fn native_notice_session(session: &cccc_core::local_sessions::NativeSession) -> String {
    format!("native:{}:{}", session.source_id, session.revision)
}

/// Native instructions are associated with the working directory reported by
/// the runtime, not the Group's next-launch workspace selection. The session is
/// the registration, the same in every directory, so a notice accepted in one
/// directory also advances its records in the others.
pub(super) fn instruction_session(
    home: &HomeLayout,
    actor: &Actor,
) -> Option<(String, std::path::PathBuf)> {
    let session = cccc_core::local_sessions::read(home, &actor.external_session_id).ok()?;
    if !session.host_alive() {
        return None;
    }
    let root = std::path::Path::new(&session.cwd).canonicalize().ok()?;
    if !root.is_dir() {
        return None;
    }
    Some((native_notice_session(&session), root))
}

/// The local native registration a team-rules notice is recorded for. Rules
/// belong to the Group, not to the working directory, so their record does not
/// depend on the directory; instruction files are still recorded per directory,
/// under the same session.
pub(super) fn rules_session(home: &HomeLayout, actor: &Actor) -> Option<String> {
    let session = cccc_core::local_sessions::read(home, &actor.external_session_id).ok()?;
    session
        .host_alive()
        .then(|| native_notice_session(&session))
}

/// Records what a native session starts with, for the notices a later delivery
/// may carry: the Group's team rules, and the instruction files in its working
/// directory. The rules are recorded even when the files cannot be read.
pub(super) fn record_notice_baselines(home: &HomeLayout, group: &GroupDoc, actor: &Actor) {
    if let Some(session) = rules_session(home, actor) {
        super::team_rules::record(home, &group.group_id, actor, &session);
    }
    let Some((session, root)) = instruction_session(home, actor) else {
        return;
    };
    let Some(snapshot) = super::instruction_files::Snapshot::read(&root) else {
        return;
    };
    super::instruction_files::record(home, &group.group_id, actor, &session, snapshot);
}

fn record_group_notice_baselines(home: &HomeLayout, group: &GroupDoc) {
    for actor in group
        .actors
        .iter()
        .filter(|actor| !actor.external_session_id.is_empty())
    {
        record_notice_baselines(home, group, actor);
    }
}

pub(super) enum PreflightError {
    Unavailable,
    Rejected(String),
}

pub(super) use node_delivery::preflight_event;

/// Validate the fully rendered native payload without crossing a handoff or
/// recording a claim. Claude's receiver transport has no argv message limit.
pub(super) fn preflight(
    home: &HomeLayout,
    actor: &Actor,
    text: &str,
) -> Result<(), PreflightError> {
    if actor.runtime == ActorRuntime::Codex
        && !cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    {
        codex::preflight(home, &actor.external_session_id, text)?;
    }
    Ok(())
}

pub(super) fn submit(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    events: &[cccc_contracts::Event],
    text: String,
    cancelled: &AtomicBool,
) -> transport::Outcome {
    if !actor.enabled || matches!(group.state, GroupState::Paused | GroupState::Stopped) {
        return transport::Outcome::Unavailable;
    }
    // Compare the revision with the actual receiver at admission. A session
    // may have changed since preflight. Claude uses its exact read instead.
    let reminder = if actor.runtime != ActorRuntime::Claude
        && super::team_rules::preference_applies(group, actor, events)
    {
        super::team_rules::native_revision(home, &group.group_id, actor)
    } else {
        None
    };
    if actor.runtime == ActorRuntime::Codex
        && !cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    {
        return codex::submit(
            home,
            &actor.external_session_id,
            &text,
            cancelled,
            reminder.as_deref(),
        );
    }
    transport::submit_with_reminder(
        home,
        transport::Handoff {
            handoff_id: String::new(),
            source_id: actor.external_session_id.clone(),
            native_session_id: String::new(),
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
            actor_generation: cccc_core::actors::generation_identity(actor),
            remote_membership: None,
            event_ids: events.iter().map(|e| e.id.clone()).collect(),
            text,
        },
        cancelled,
        reminder.as_deref(),
    )
}

pub(super) use transport::Outcome as DeliveryOutcome;

fn actor_runtime(runtime: LocalSessionRuntime) -> ActorRuntime {
    match runtime {
        LocalSessionRuntime::Codex => ActorRuntime::Codex,
        LocalSessionRuntime::Claude => ActorRuntime::Claude,
        LocalSessionRuntime::Omp => ActorRuntime::Omp,
        LocalSessionRuntime::Pi => ActorRuntime::Pi,
        LocalSessionRuntime::Opencode => ActorRuntime::Opencode,
    }
}
