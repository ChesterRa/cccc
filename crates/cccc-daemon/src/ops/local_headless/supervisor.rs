use super::super::codex_voice_analyst::{
    AnalystSession, PiPromptRejected, is_bare_runtime_program, lifecycle_timing,
    sanitize_multiline_diagnostic,
};
use super::{
    BatchSubmission, HeadlessStatus, Session, managed_reader, poisoned, provider_cli,
    run_managed_launch,
};
use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, ActorRuntime, Event, utc_now};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use tracing::Instrument;

// Reachable from the `output` sibling module's session-level settle test,
// which needs the same fake control socket.
#[cfg(all(test, unix))]
#[path = "control_fixture.rs"]
pub(in crate::ops::local_headless) mod control_fixture;
#[cfg(all(test, unix))]
#[path = "notice_gate_tests.rs"]
mod notice_gate_tests;
#[cfg(all(test, unix))]
#[path = "shutdown_tests.rs"]
mod shutdown_tests;
#[cfg(all(test, unix))]
#[path = "viewer_detach_tests.rs"]
mod viewer_detach_tests;

pub(super) type Key = (String, String);

fn sessions() -> &'static RwLock<HashMap<Key, Arc<Session>>> {
    static SESSIONS: OnceLock<RwLock<HashMap<Key, Arc<Session>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn starts() -> &'static (Mutex<HashSet<Key>>, Condvar) {
    static STARTS: OnceLock<(Mutex<HashSet<Key>>, Condvar)> = OnceLock::new();
    STARTS.get_or_init(|| (Mutex::new(HashSet::new()), Condvar::new()))
}

pub(super) struct StartGuard {
    key: Key,
}

impl StartGuard {
    pub(super) fn acquire(key: &Key) -> io::Result<Self> {
        let (active, changed) = starts();
        let mut active = active.lock().map_err(|_| poisoned())?;
        while active.contains(key) {
            active = changed.wait(active).map_err(|_| poisoned())?;
        }
        active.insert(key.clone());
        Ok(Self { key: key.clone() })
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        let (active, changed) = starts();
        if let Ok(mut active) = active.lock() {
            active.remove(&self.key);
            changed.notify_all();
        }
    }
}

#[must_use]
pub fn supports(actor: &Actor) -> bool {
    uses_managed_session(actor)
}

/// Runtimes whose start can wait on the user in the member's terminal: a
/// Claude confirmation, or Hermes's first setup. When that ends before the
/// member connects, automatic starts pause until the user starts it again.
pub(crate) fn pauses_after_confirmation(runtime: ActorRuntime) -> bool {
    matches!(runtime, ActorRuntime::Claude | ActorRuntime::Hermes)
}

pub(super) fn uses_managed_session(actor: &Actor) -> bool {
    actor.external_session_id.is_empty()
        && (matches!(
            actor.runtime,
            ActorRuntime::Claude
                | ActorRuntime::Codex
                | ActorRuntime::Opencode
                | ActorRuntime::Kilo
                | ActorRuntime::Deepseek
                | ActorRuntime::Pi
                | ActorRuntime::Hermes
        ) || actor.runtime.is_headless_acp(actor.runtime_mode))
}

fn start_managed_agent(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
) -> io::Result<()> {
    let cwd = working_directory(group, actor)?;
    match launch_managed(home, group, actor, &cwd) {
        Ok(app) => attach_managed(home, group, actor, key, cwd, app),
        Err(refusal) if super::workspace_trust::refused(actor, &refusal) => {
            super::workspace_trust::prompt(home, group, actor, key, cwd, refusal)
        }
        Err(refusal) if super::hermes_setup::needed(actor, &refusal) => {
            super::hermes_setup::open(home, group, actor, key, cwd, refusal)
        }
        Err(error) => Err(error),
    }
}

/// What a managed launch prepares before it starts the provider: the adapter's
/// configuration, the values its journal must redact and the program to run.
/// A resume precheck builds the same thing without starting anything.
pub(crate) struct ManagedLaunch {
    pub(crate) config: super::super::codex_voice_analyst::ActorLaunchConfig,
    pub(crate) private_values: Vec<String>,
    pub(crate) preferred_executable: Option<std::path::PathBuf>,
}

pub(super) fn launch_managed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &std::path::Path,
) -> io::Result<AnalystSession> {
    let instruction_snapshot = super::super::instruction_files::Snapshot::read(cwd);
    let inherited = crate::session_owner::launch_environment(&group.group_id, &actor.id);
    let ManagedLaunch {
        config,
        private_values,
        preferred_executable,
    } = managed_launch_config(home, group, actor, cwd, inherited)?;
    // Each launch reads the resume setting its controller sent, not the
    // owner's cleared process environment.
    let resume = super::super::actor_resume_enabled(&group.group_id, &actor.id);
    let launch_home = home.clone();
    let app = run_managed_launch(
        super::super::LAUNCH_RESUME
            .scope(resume, async move {
                AnalystSession::launch_actor_with_diagnostics(
                    &launch_home,
                    config,
                    &private_values,
                    preferred_executable.as_deref(),
                )
                .await
            })
            .instrument(tracing::info_span!(
                "actor_runtime_start", group_id = %group.group_id, actor_id = %actor.id
            )),
    )?;
    if let Some(snapshot) = instruction_snapshot {
        super::super::instruction_files::record(
            home,
            &group.group_id,
            actor,
            &format!("headless:{}", app.generation()),
            snapshot,
        );
    }
    Ok(app)
}

/// Builds a managed launch from the environment the owner holds for this
/// member (`inherited`), or this process's when there is none.
/// The launch configuration as far as it is known before anything is
/// written: what a resume precheck compares. A launch then resolves the
/// program and adds the CCCC program and its PATH entry.
fn launch_config_view(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &std::path::Path,
    inherited: Option<BTreeMap<String, String>>,
) -> (super::super::codex_voice_analyst::ActorLaunchConfig, bool) {
    let (mut env, inherit_process_path) = managed_launch_environment(actor, inherited);
    env.insert(
        "CCCC_HOME".into(),
        home.root().to_string_lossy().into_owned(),
    );
    env.insert("CCCC_GROUP_ID".into(), group.group_id.clone());
    env.insert("CCCC_ACTOR_ID".into(), actor.id.clone());
    let config = super::super::codex_voice_analyst::ActorLaunchConfig {
        // Members inherit the controller's host environment; only what the
        // member's own configuration sets decides whether it may resume.
        member_environment: actor.env.clone(),
        workdir: cwd.to_path_buf(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        runtime: actor.runtime,
        runtime_mode: actor.runtime_mode,
        // Kimi's ACP adapter must distinguish the inherited command from an
        // explicit override when matching an existing conversation.
        command: if actor.runtime == ActorRuntime::Kimi {
            actor.command.clone()
        } else {
            provider_cli::base_command(actor)
        },
        environment: env,
    };
    (config, inherit_process_path)
}

/// The configuration a managed launch of `actor`, as prepared for launch,
/// would compare with its saved conversation, built without writing
/// anything. The controller's host environment stands in for what a session
/// owner would receive with the Start. With it, whether that launch looks up
/// programs in the process `PATH`.
pub(crate) fn precheck_config(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &std::path::Path,
) -> (super::super::codex_voice_analyst::ActorLaunchConfig, bool) {
    let inherited = super::super::actor_runtime::managed_inherited_environment(home, actor);
    launch_config_view(home, group, actor, cwd, inherited)
}

/// The app-server command a managed Codex launch of `actor` runs, built from
/// its precheck configuration without writing anything, for a record saved
/// before the parts were kept. `None` when only the launch can find the
/// program, beside the CCCC executable.
pub(crate) fn legacy_codex_server(
    actor: &Actor,
    config: &super::super::codex_voice_analyst::ActorLaunchConfig,
    inherit_process_path: bool,
) -> Option<Vec<String>> {
    let executable = match find_executable(
        actor,
        &config.environment,
        &config.workdir,
        inherit_process_path,
    ) {
        (None, Some(_)) => return None,
        (executable, _) => executable,
    };
    super::super::codex_voice_analyst::codex_app_server_command(
        &config.command,
        &config.environment,
        executable.as_deref(),
    )
    .ok()
}

/// What a managed launch finds before it configures anything: the program in
/// the launch environment, and a bare program it then looks for beside CCCC
/// when that lookup finds nothing.
fn find_executable(
    actor: &Actor,
    env: &BTreeMap<String, String>,
    cwd: &std::path::Path,
    inherit_process_path: bool,
) -> (Option<std::path::PathBuf>, Option<String>) {
    let base_command = provider_cli::base_command(actor);
    let uses_acp = super::super::actor_runtime::uses_acp_launch(actor);
    let program = base_command.first().map(String::as_str);
    let managed_program = program
        .map(str::trim)
        .filter(|program| !uses_acp && is_bare_runtime_program(program));
    // The configured command and the environment given to the adapter still
    // identify the receipt. Resolve only the actual program before MCP setup.
    let lookup_program = if uses_acp { program } else { managed_program };
    let preferred = lookup_program
        // An absent PATH in a captured controller environment is intentional.
        .filter(|_| inherit_process_path || env.contains_key("PATH"))
        .and_then(|program| {
            cccc_runtime::resolve_launch_executable(actor.runtime, program, env, cwd)
        });
    (preferred, managed_program.map(str::to_owned))
}

pub(crate) fn managed_launch_config(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &std::path::Path,
    inherited: Option<BTreeMap<String, String>>,
) -> io::Result<ManagedLaunch> {
    let host = inherited.clone();
    let (mut config, inherit_process_path) = launch_config_view(home, group, actor, cwd, inherited);
    let env = &mut config.environment;
    let (preferred_executable, managed_program) =
        find_executable(actor, env, cwd, inherit_process_path);
    let cccc = super::super::codex_mcp::configure_actor_cli_with_process_path(
        home,
        env,
        inherit_process_path,
    )?;
    let preferred_executable = match (preferred_executable, managed_program) {
        (None, Some(program)) => Some(
            cccc.and_then(|cccc| {
                if cfg!(target_os = "linux") {
                    return super::super::codex_mcp::resolve_beside_cccc(
                        actor.runtime,
                        &program,
                        &cccc,
                    );
                }
                let beside = cccc.parent()?.join(&program);
                cccc_runtime::resolve_launch_executable(actor.runtime, beside.to_str()?, env, cwd)
            })
            .ok_or_else(|| {
                super::super::not_started::error(
                    cccc_contracts::NotStarted::Command,
                    io::ErrorKind::NotFound,
                    format!(
                        "Could not find {program} when starting this agent. If it isn't installed, \
                         install it on the computer running CCCC. If the agent or its profile sets \
                         PATH, include the command's folder there. Otherwise, check the daemon's \
                         PATH. If you change it, restart CCCC when safe."
                    ),
                )
            })?,
        ),
        (preferred, _) => preferred,
    };
    let private_values = managed_private_values(actor, env, host);
    Ok(ManagedLaunch {
        config,
        private_values,
        preferred_executable,
    })
}

fn managed_launch_environment(
    actor: &Actor,
    inherited: Option<BTreeMap<String, String>>,
) -> (BTreeMap<String, String>, bool) {
    let mut env = actor.env.clone();
    cccc_runtime::normalize_pty_launch_path(&mut env, cfg!(windows));
    let Some(mut inherited) = inherited else {
        return (env, true);
    };
    cccc_runtime::normalize_pty_launch_path(&mut inherited, cfg!(windows));
    if actor.runtime == ActorRuntime::Claude {
        // Agent View merges the rest through its own environment allowlist.
        if let Some(path) = inherited.remove("PATH") {
            env.entry("PATH".into()).or_insert(path);
        }
        (env, false)
    } else {
        cccc_runtime::extend_launch_env(&mut inherited, env);
        (inherited, false)
    }
}

#[cfg(all(test, windows))]
#[test]
fn windows_launch_env_member_path_precedence() {
    let mut actor = Actor::new("member");
    for runtime in [ActorRuntime::Claude, ActorRuntime::Codex] {
        actor.runtime = runtime;
        actor.env.insert("Path".into(), "member".into());
        for inherited in [None, Some(BTreeMap::from([("PATH".into(), "host".into())]))] {
            let (env, _) = managed_launch_environment(&actor, inherited);
            assert_eq!(env, BTreeMap::from([("PATH".into(), "member".into())]));
        }
    }
}

#[cfg(test)]
#[test]
fn claude_uses_the_captured_path_without_importing_other_host_values() {
    let mut actor = Actor::new("claude");
    actor.runtime = ActorRuntime::Claude;
    let inherited = BTreeMap::from([
        ("PATH".into(), "controller-path".into()),
        ("OTHER".into(), "host-only".into()),
    ]);
    let (env, inherit_process_path) = managed_launch_environment(&actor, Some(inherited.clone()));
    assert_eq!(
        env,
        BTreeMap::from([("PATH".into(), "controller-path".into())])
    );
    assert!(!inherit_process_path);
    actor.env.insert("PATH".into(), "member-path".into());
    let (env, inherit_process_path) = managed_launch_environment(&actor, Some(inherited));
    assert_eq!(env, actor.env);
    assert!(!inherit_process_path);
    actor.env.clear();
    let (env, inherit_process_path) = managed_launch_environment(&actor, Some(BTreeMap::new()));
    assert!(env.is_empty());
    assert!(!inherit_process_path);
    assert!(managed_launch_environment(&actor, None).1);
    let host = BTreeMap::from([("ANTHROPIC_AUTH_TOKEN".into(), "host-credential".into())]);
    assert!(
        managed_private_values(&actor, &BTreeMap::new(), Some(host))
            .contains(&"host-credential".to_owned())
    );
}

fn managed_private_values(
    actor: &Actor,
    environment: &BTreeMap<String, String>,
    host: Option<BTreeMap<String, String>>,
) -> Vec<String> {
    // The provider inherits this process's environment besides the one it was
    // given. Claude also takes values straight from its controller's (`host`).
    super::output::journal_private_values(
        &actor.env,
        environment,
        cccc_runtime::unicode_environment().chain(host.into_iter().flatten()),
    )
}

pub(super) fn attach_managed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
    cwd: std::path::PathBuf,
    app: AnalystSession,
) -> io::Result<()> {
    let journal_private = managed_private_values(
        actor,
        &app.tui_environment(),
        crate::session_owner::launch_environment(&group.group_id, &actor.id),
    );
    attach_with_diagnostics(home, group, actor, key, cwd, app, journal_private)
}

/// DeepSeek already carries its complete environment, including the controller's
/// inherited values. Only the member's own secrets and sensitive host values
/// should participate in diagnostic redaction.
pub(crate) fn start_deepseek(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: std::path::PathBuf,
    mut private_values: Vec<String>,
) -> io::Result<()> {
    let key = (group.group_id.clone(), actor.id.clone());
    let _guard = StartGuard::acquire(&key)?;
    stop_locked(&key)?;
    let snapshot = super::super::instruction_files::Snapshot::read(&cwd);
    let generation = uuid::Uuid::new_v4().simple().to_string();
    let (launch, env) =
        super::super::deepseek_runtime::prepare(home, group, actor, &cwd, &generation)?;
    private_values.extend(super::output::journal_private_values(
        &BTreeMap::new(),
        &env,
        cccc_runtime::unicode_environment(),
    ));
    private_values.retain(|value| !value.is_empty());
    private_values.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    private_values.dedup();
    let policy = super::super::deepseek_runtime::Policy {
        home: home.clone(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        created_at: actor.created_at.clone(),
        pinned: cccc_runtime::deepseek_managed_command(&actor.command),
    };
    let app = run_managed_launch(AnalystSession::launch_deepseek(
        launch,
        env,
        generation.clone(),
        policy,
        private_values.clone(),
    ))?;
    if let Some(snapshot) = snapshot {
        super::super::instruction_files::record(
            home,
            &group.group_id,
            actor,
            &format!("headless:{generation}"),
            snapshot,
        );
    }
    attach_with_diagnostics(home, group, actor, key, cwd, app, private_values)
}

fn attach_with_diagnostics(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
    cwd: std::path::PathBuf,
    app: AnalystSession,
    journal_private: Vec<String>,
) -> io::Result<()> {
    let app = Arc::new(app);
    let workspace = super::super::actor_runtime::LaunchWorkspace::capture(group, actor, &cwd);
    let scope = workspace.clone().for_actor(actor);
    let prompt =
        cccc_core::system_prompt::render_session_with_scope(home, group, actor, scope.as_ref());
    let item = Arc::new(Session {
        home: home.clone(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        workspace,
        managed: Arc::clone(&app),
        has_terminal: AtomicBool::new(false),
        viewer: Mutex::new(app.tui_ready().then(|| super::ViewerLaunch {
            command: app.actor_tui_command(),
            env: app.tui_environment(),
            cwd: cwd.clone(),
            submit: actor.submit,
            confirmed_input: None,
        })),
        status: Mutex::new(HeadlessStatus {
            status: "idle".into(),
            task_id: None,
            updated_at: utc_now(),
            pid: app.process_id(),
            reason: None,
        }),
        stopped: AtomicBool::new(false),
        stop_lock: Mutex::new(()),
        startup_prompt: Mutex::new(Some(prompt)),
        active_turn: Mutex::new(None),
        journal_private,
    });
    if let Err(error) = managed_reader::spawn(Arc::clone(&item), app.subscribe()) {
        return Err(cleanup_failed_start(&item, error));
    }
    if app.tui_ready() {
        let terminal =
            match lifecycle_timing::run_sync("runtime.terminal_attach", || item.open_viewer()) {
                Ok(status) => status,
                Err(error) => {
                    return Err(cleanup_failed_start(&item, error));
                }
            };
        item.attach_terminal(terminal.pid);
    }
    if item.managed.runtime() == ActorRuntime::Deepseek
        && let Err(error) = cccc_core::deepseek_restart_gate::record_running_generation(
            home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            item.managed.generation(),
        )
    {
        return Err(cleanup_failed_start(&item, error));
    }
    if let Err(error) = sessions()
        .write()
        .map_err(|_| poisoned())
        .map(|mut items| items.insert(key.clone(), Arc::clone(&item)))
    {
        return Err(cleanup_failed_start(&item, error));
    }
    super::output::emit(&item, "headless.session.started", Map::new());
    super::super::runtime_session::announce_replaced(home, &group.group_id, &actor.id);
    Ok(())
}

fn cleanup_failed_start(item: &Session, primary: io::Error) -> io::Error {
    match item.stop() {
        Ok(_) => primary,
        Err(cleanup) => io::Error::new(
            primary.kind(),
            format!("{primary}; managed-session rollback also failed: {cleanup}"),
        ),
    }
}

pub fn start(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> io::Result<()> {
    actor.runtime.require_active()?;
    start_session(home, group, actor)
}

fn start_session(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> io::Result<()> {
    if !supports(actor) {
        return Ok(());
    }
    let key = (group.group_id.clone(), actor.id.clone());
    let _start = StartGuard::acquire(&key)?;
    if lookup(&key).is_some_and(|item| item.running()) {
        return Ok(());
    }
    if pauses_after_confirmation(actor.runtime) {
        super::confirmation_pause::ensure_allowed(&key)?;
    } else if let Some(reason) = super::confirmation_pause::authentication_pause(&key, actor)?
        .filter(|reason| reason.runtime() == actor.runtime)
    {
        return Err(reason.into_io());
    } else {
        // A prior confirmation does not govern another provider's next launch.
        super::confirmation_pause::retry(&key)?;
    }
    stop_locked(&key)?;

    start_managed_agent(home, group, actor, key)
}

pub fn stop(group_id: &str, actor_id: &str) -> io::Result<()> {
    let key = (group_id.to_owned(), actor_id.to_owned());
    super::workspace_trust_recovery::cancel(&key)?;
    let _start = StartGuard::acquire(&key)?;
    stop_locked(&key)
}

/// A managed Actor's runtime session is only its viewer attachment (for
/// Agent View, `claude attach <job>`), never the provider job itself. A
/// reaped viewer exit must not reap the provider; detach the terminal and
/// let the session keep running. The provider's own exit still arrives
/// through the managed-session reader. Returns `false` when the actor has no
/// tracked managed session — the exit then follows the normal record path.
pub fn detach_after_viewer_exit(group_id: &str, actor_id: &str) -> io::Result<bool> {
    if let Some(result) = crate::session_owner::control(
        group_id,
        actor_id,
        None,
        crate::session_owner::Control::DetachViewer,
    )? {
        return result
            .as_bool()
            .ok_or_else(|| io::Error::other("invalid viewer detach result"));
    }
    let key = (group_id.to_owned(), actor_id.to_owned());
    let _start = StartGuard::acquire(&key)?;
    let Some(item) = lookup(&key) else {
        return Ok(false);
    };
    if item.detach_viewer()? {
        super::output::emit(&item, "headless.session.viewer_detached", Map::new());
    }
    Ok(true)
}

/// Reopen only the native attachment to a registered, healthy provider.
/// Called by write/control paths; status reads must never launch a viewer.
pub fn ensure_viewer(group_id: &str, actor_id: &str) -> io::Result<()> {
    if crate::session_owner::control(
        group_id,
        actor_id,
        None,
        crate::session_owner::Control::EnsureViewer,
    )?
    .is_some()
    {
        return Ok(());
    }
    let key = (group_id.to_owned(), actor_id.to_owned());
    let _start = StartGuard::acquire(&key)?;
    if let Some(item) = lookup(&key)
        && item.running()
    {
        item.reattach_viewer()?;
    }
    Ok(())
}

fn stop_locked(key: &Key) -> io::Result<()> {
    // A prompt may have been registered while stop was waiting for its start.
    super::workspace_trust_recovery::cancel(key)?;
    let Some(item) = lookup(key) else {
        return Ok(());
    };
    item.stop()?;
    let mut items = sessions().write().map_err(|_| poisoned())?;
    if items
        .get(key)
        .is_some_and(|current| Arc::ptr_eq(current, &item))
    {
        items.remove(key);
    }
    Ok(())
}

fn lifecycle_keys() -> io::Result<HashSet<Key>> {
    let mut keys = sessions()
        .read()
        .map_err(|_| poisoned())?
        .keys()
        .cloned()
        .collect::<HashSet<_>>();
    keys.extend(starts().0.lock().map_err(|_| poisoned())?.iter().cloned());
    keys.extend(super::workspace_trust_recovery::keys()?);
    Ok(keys)
}

pub fn stop_group(group_id: &str) -> io::Result<()> {
    let mut actor_ids = lifecycle_keys()?
        .into_iter()
        .filter(|key| key.0 == group_id)
        .map(|key| key.1)
        .collect::<HashSet<_>>();
    // A cancelled watcher may leave its protected terminal alive after launch
    // preparation fails; it still belongs to the Group being paused.
    actor_ids.extend(super::confirmation_terminal::group_actor_ids(group_id)?);
    for actor_id in actor_ids {
        stop(group_id, &actor_id)?;
        // Group pause stops managed owners. A pending confirmation has no
        // managed owner yet, so retire its protected terminal separately.
        super::confirmation_terminal::stop_owned(group_id, &actor_id)?;
    }
    Ok(())
}

/// Stops every managed Actor concurrently. Each stop waits for its provider
/// to confirm (up to ~10s for Agent View), so a serial loop over a busy host
/// outlives the launcher's forced-exit deadline and strands the remainder.
pub fn stop_all() -> io::Result<()> {
    let keys = lifecycle_keys()?;
    for key in &keys {
        super::workspace_trust_recovery::cancel(key)?;
    }
    let failures = std::thread::scope(|scope| {
        let handles = keys
            .iter()
            .map(|(group_id, actor_id)| {
                scope.spawn(move || {
                    stop(group_id, actor_id)
                        .map_err(|error| format!("{group_id}/{actor_id}: {error}"))
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .filter_map(|handle| match handle.join() {
                Ok(Ok(())) => None,
                Ok(Err(failure)) => Some(failure),
                Err(_) => Some("stop worker panicked".into()),
            })
            .collect::<Vec<_>>()
    });
    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "failed to stop managed Actors: {}",
            failures.join("; ")
        )))
    }
}

/// Sends one stop request per managed Actor and returns without waiting for
/// confirmation. Forced launcher exit calls this because Agent View workers are
/// not owned process trees and would otherwise keep running after the exit.
pub async fn kill_all_requests() {
    let items = match sessions().read() {
        Ok(items) => items.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    let mut tasks = tokio::task::JoinSet::new();
    for item in items {
        tasks.spawn(async move {
            if let Err(error) = item.managed.kill_request().await {
                tracing::warn!(
                    %error,
                    group_id = %item.group_id,
                    actor_id = %item.actor_id,
                    "forced exit could not request a managed Actor stop"
                );
            }
        });
    }
    while tasks.join_next().await.is_some() {}
}

#[must_use]
pub fn running(group_id: &str, actor_id: &str) -> bool {
    registered_running(group_id, actor_id).unwrap_or(false)
}

/// A failed managed session still owns its attached terminal until cleanup
/// succeeds. Preserve that distinction from an independent PTY session.
pub(crate) fn registered_running(group_id: &str, actor_id: &str) -> Option<bool> {
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.as_ref().and_then(|owner| {
                matches!(
                    owner.identity,
                    super::super::actor_runtime::OwnerIdentity::Managed { .. }
                        | super::super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                )
                .then_some(owner.state == super::super::actor_runtime::OwnerState::Running)
            });
        }
        Err(_) => return Some(false),
        Ok(None) => {}
    }
    lookup(&(group_id.to_owned(), actor_id.to_owned())).map(|item| item.running())
}

#[cfg(test)]
pub(crate) fn registered_generation(group_id: &str, actor_id: &str) -> Option<(String, bool)> {
    use super::super::actor_runtime::{OwnerIdentity, OwnerState, registered_owner};
    let owner = registered_owner(group_id, actor_id).ok()??;
    match owner.identity {
        OwnerIdentity::Managed {
            generation: Some(generation),
        } => Some((generation, owner.state == OwnerState::Running)),
        _ => None,
    }
}

pub(crate) struct LocalRegistration {
    pub generation: String,
    pub running: bool,
    pub stopped_actor_generation: Option<String>,
}

/// Read one session even if a replacement is registered during the lookup.
/// A disconnected provider alone is not evidence of a confirmed stop.
pub(crate) fn local_registration(
    group_id: &str,
    actor_id: &str,
) -> io::Result<Option<LocalRegistration>> {
    let key = (group_id.to_owned(), actor_id.to_owned());
    let item = sessions()
        .read()
        .map_err(|_| poisoned())?
        .get(&key)
        .cloned();
    Ok(item.map(|item| LocalRegistration {
        generation: item.managed.generation().to_owned(),
        running: item.running(),
        stopped_actor_generation: item
            .stopped
            .load(std::sync::atomic::Ordering::Acquire)
            .then(|| item.workspace.actor_generation.clone()),
    }))
}

/// A managed viewer belongs to the running provider, even if the next launch
/// will be headless. A temporary setup terminal alone is not such a viewer.
pub(crate) fn has_managed_pty(group: &str, actor: &Actor) -> bool {
    if !actor.external_session_id.is_empty() {
        return false;
    }
    let identity = cccc_core::actors::generation_identity(actor);
    match crate::session_owner::snapshot(group, &actor.id) {
        Ok(Some(snapshot)) => {
            snapshot.actor.actor_created_at == actor.created_at
                && snapshot
                    .workspace
                    .is_some_and(|ws| ws.actor_generation == identity)
                && snapshot
                    .structured
                    .is_some_and(|state| state["running"] == true && state["runner"] == "pty")
        }
        Ok(None) => lookup(&(group.to_owned(), actor.id.clone())).is_some_and(|item| {
            item.workspace.actor_generation == identity
                && item.running()
                && item.managed.tui_ready()
        }),
        Err(_) => false,
    }
}

pub(crate) fn registered_workspace(
    group_id: &str,
    actor_id: &str,
) -> Option<(bool, super::super::actor_runtime::LaunchWorkspace)> {
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.and_then(|owner| {
                if matches!(
                    owner.identity,
                    super::super::actor_runtime::OwnerIdentity::Managed { .. }
                        | super::super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                ) {
                    snapshot.workspace.map(|workspace| {
                        (
                            owner.state == super::super::actor_runtime::OwnerState::Running,
                            workspace,
                        )
                    })
                } else {
                    None
                }
            });
        }
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group_id.to_owned(), actor_id.to_owned()))?;
    Some((item.running(), item.workspace.clone()))
}

#[must_use]
pub fn status(group_id: &str, actor_id: &str) -> Option<HeadlessStatus> {
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => return snapshot.managed_status,
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group_id.to_owned(), actor_id.to_owned()))?;
    let running = item.running();
    let state = item.observed_status()?;
    if !running && state.status != "error" {
        return None;
    }
    // A failed teardown retains an owned job whose execution is unverified.
    // Keep its error visible instead of projecting it as successfully stopped.
    Some(state)
}

#[cfg(test)]
pub fn submit_batch(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    cancelled: &AtomicBool,
) -> BatchSubmission {
    submit_batch_marked(
        home,
        group,
        actor,
        source_events,
        cancelled,
        &AtomicBool::new(false),
        None,
    )
}

/// As [`submit_batch`], setting `started` right before input is handed to the
/// managed session or written to its terminal. Input may have arrived even
/// when the submission then reports `Deferred`.
pub(crate) fn submit_batch_marked(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    cancelled: &AtomicBool,
    started: &AtomicBool,
    target: Option<&crate::session_owner::OwnedTarget>,
) -> BatchSubmission {
    if crate::session_owner::enabled(home) {
        let Some(text) = super::super::actor_delivery_render::render_batch_with_mail_context(
            home,
            group,
            &actor.id,
            source_events,
        ) else {
            return BatchSubmission::Deferred;
        };
        return match crate::session_owner::submit(
            home,
            group,
            actor,
            source_events,
            &text,
            cancelled,
            started,
            target,
        ) {
            Ok(result) => {
                let reached_input = result
                    .get("started")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                started.store(reached_input, Ordering::Release);
                let outcome = BatchSubmission::from_owner_result(&result);
                reconcile_owner_submission(outcome, reached_input)
            }
            Err(error)
                if !started.load(Ordering::Acquire)
                    || (error.kind() == io::ErrorKind::Interrupted
                        && crate::session_owner::maintenance_selected(home)) =>
            {
                BatchSubmission::Deferred
            }
            Err(_) => BatchSubmission::Unconfirmed,
        };
    }
    let Some(item) = lookup(&(group.group_id.clone(), actor.id.clone())) else {
        return BatchSubmission::Deferred;
    };
    if !item.running()
        || (item.managed.runtime() == ActorRuntime::Deepseek && source_events.len() != 1)
    {
        return BatchSubmission::Deferred;
    }
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return BatchSubmission::Deferred;
    }
    item.admit_batch(source_events, || {
        submit_admitted(home, group, actor, source_events, cancelled, started, &item)
    })
}

/// True when this managed Actor's Runtime reports no work, so an early Mail
/// notice is admitted. Actors without a managed session report no state and
/// are never idle.
pub fn ready_for_mail_notice(group_id: &str, actor_id: &str) -> bool {
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => return snapshot.ready_for_mail_notice,
        Err(_) => return false,
        Ok(None) => {}
    }
    lookup(&(group_id.to_owned(), actor_id.to_owned()))
        .is_some_and(|item| item.running() && item.ready_for_mail_notice())
}

fn submit_admitted(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    cancelled: &AtomicBool,
    started: &AtomicBool,
    item: &Session,
) -> BatchSubmission {
    let Some(mut delivery) = super::super::actor_delivery_render::render_batch_with_mail_context(
        home,
        group,
        &actor.id,
        source_events,
    ) else {
        return BatchSubmission::Deferred;
    };
    if super::super::team_rules::preference_applies(group, actor, source_events)
        && super::super::team_rules::member_mcp(
            home,
            &group.group_id,
            actor,
            item.managed.generation(),
        )
        .is_some()
    {
        delivery.push_str("\n\n");
        delivery.push_str(super::super::team_rules::RECORD_PREFERENCE);
    }
    submit_prepared_admitted(
        home,
        group,
        actor,
        source_events,
        &delivery,
        cancelled,
        started,
        item,
    )
}

/// The controller renders authorized input. The existing session alone admits
/// it, consumes its startup prompt and owns the actual provider operation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_prepared(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    generation: &str,
    source_events: &[Event],
    delivery: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    let Some(item) = lookup(&(group.group_id.clone(), actor.id.clone())) else {
        return BatchSubmission::Deferred;
    };
    if item.managed.generation() != generation
        || (item.managed.runtime() == ActorRuntime::Deepseek && source_events.len() != 1)
        || !item.running()
        || cancelled.load(Ordering::Acquire)
    {
        return BatchSubmission::Deferred;
    }
    item.admit_batch(source_events, || {
        submit_prepared_admitted(
            home,
            group,
            actor,
            source_events,
            delivery,
            cancelled,
            started,
            &item,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn submit_prepared_admitted(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    delivery: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
    item: &Session,
) -> BatchSubmission {
    if item.managed.runtime() == ActorRuntime::Deepseek
        && super::super::deepseek_runtime::manual_restart_required(home, group, actor)
    {
        // A permanent failure can close admission before the reader has
        // observed the provider exit. This next input has not been offered.
        return BatchSubmission::Deferred;
    }
    let mut delivery = delivery.to_owned();
    let mut instruction_notice = item.workspace.clone().for_actor(actor).and_then(|scope| {
        super::super::instruction_files::check(
            home,
            &group.group_id,
            actor,
            &format!("headless:{}", item.managed.generation()),
            &scope.path,
        )
    });
    if let Some(notice) = &instruction_notice {
        delivery.push_str("\n\n");
        delivery.push_str(&notice.delivery_line());
    }
    // OpenCode V2's terminal is a view of the owned HTTP session. Submit plain
    // input to that session and let OpenCode choose its delivery mode.
    // Writing the terminal can be acknowledged before its composer is ready.
    if item.managed.structured_only()
        || item.managed.runtime() == cccc_contracts::ActorRuntime::Opencode
    {
        let id = format!(
            "actor-delivery:{}",
            source_events
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        let mut outcome = BatchSubmission::Deferred;
        submit_with_startup_prompt(&item.startup_prompt, &delivery, |prepared| {
            if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return false;
            }
            started.store(true, Ordering::Release);
            match super::block_on_managed(async {
                tokio::select! {
                    biased;
                    result = async {
                        if item.managed.runtime() == cccc_contracts::ActorRuntime::Opencode {
                            item.managed.submit_bound_opencode(item.managed.generation(), &id, prepared).await
                        } else {
                            item.managed.start_turn_with_sources(item.managed.generation(), &id, prepared, source_events).await.map(drop)
                        }
                    } => result,
                    _ = async {
                        while !cancelled.load(Ordering::Acquire) {
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                    } => Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "Actor stopped before managed input admission was confirmed",
                    )),
                }
            }) {
                Ok(_) => {
                    outcome = BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted));
                    true
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    // The existing delegation protocol leaves no unresolved
                    // entry for this terminal busy rejection.
                    started.store(false, Ordering::Release);
                    false
                }
                Err(error) => {
                    let diagnostic =
                        sanitize_multiline_diagnostic(&error.to_string(), &item.journal_private);
                    let status = if PiPromptRejected::confirmed(&error) {
                        outcome = BatchSubmission::PiRejected;
                        "failed"
                    } else {
                        outcome = BatchSubmission::Unconfirmed;
                        "unconfirmed"
                    };
                    tracing::warn!(
                        message = %diagnostic,
                        status,
                        group_id = %group.group_id,
                        actor_id = %actor.id,
                        "Managed input was not acknowledged"
                    );
                    if error.kind() != io::ErrorKind::Interrupted {
                        super::output::emit(
                            item,
                            "headless.control.failed",
                            Map::from_iter([
                                ("control_kind".into(), json!("input")),
                                ("status".into(), json!(status)),
                                (
                                    "event_id".into(),
                                    json!(source_events.first().map(|event| event.id.as_str())),
                                ),
                                (
                                    "source_event_ids".into(),
                                    json!(
                                        source_events
                                            .iter()
                                            .map(|event| &event.id)
                                            .collect::<Vec<_>>()
                                    ),
                                ),
                                ("error".into(), json!({"message":diagnostic})),
                            ]),
                        );
                    }
                    false
                }
            }
        });
        if outcome.is_accepted()
            && let Some(notice) = instruction_notice.take()
        {
            notice.delivered();
        }
        return outcome;
    }
    let viewer = match item.delivery_viewer() {
        Ok(viewer) => viewer,
        Err(error) => {
            tracing::warn!(%error, group_id = %group.group_id, actor_id = %actor.id,
                "failed to re-attach managed Actor viewer for delivery");
            return BatchSubmission::Deferred;
        }
    };
    if let Some(viewer) = viewer {
        let launched = item.launched(actor);
        let mut outcome = BatchSubmission::Deferred;
        let accepted = submit_with_startup_prompt(&item.startup_prompt, &delivery, |prepared| {
            if launched.runtime == ActorRuntime::Kilo {
                outcome = submit_kilo_input(item, &viewer, &launched, prepared, cancelled, started);
            } else {
                outcome = submit_managed_viewer(&viewer, &launched, prepared, cancelled, started);
            }
            outcome.is_accepted()
        });
        if accepted && let Some(notice) = instruction_notice.take() {
            notice.delivered();
        }
        return outcome;
    }
    BatchSubmission::Deferred
}

fn submit_with_startup_prompt(
    startup_prompt: &Mutex<Option<String>>,
    delivery: &str,
    submit: impl FnOnce(&str) -> bool,
) -> bool {
    let Ok(mut startup_prompt) = startup_prompt.lock() else {
        return false;
    };
    let prepared = startup_prompt.as_ref().map_or_else(
        || delivery.to_owned(),
        |prompt| format!("{prompt}\n\n{delivery}"),
    );
    // With no receipt the startup instructions accompany the next attempt.
    let accepted = submit(&prepared);
    if accepted {
        *startup_prompt = None;
    }
    accepted
}

/// Reconcile a managed terminal write using exact byte evidence:
/// - `Accepted`: full payload and submit keys written.
/// - `NotWritten`: proven 0 bytes written; resets `started` so neither non-owner
///   nor Unix session-owner treats a pre-write deferral as unconfirmed.
/// - `Uncertain`: at least 1 byte written before failure/cancellation; keeps
///   `started = true` and settles `Unconfirmed` so it is never auto-retried.
pub(super) fn classify_terminal_handoff(
    started: &AtomicBool,
    submit: impl FnOnce() -> cccc_runtime::PtyHandoff,
) -> BatchSubmission {
    started.store(true, Ordering::Release);
    match submit() {
        cccc_runtime::PtyHandoff::Accepted => {
            BatchSubmission::Accepted(Some(DeliveryEvidence::TerminalWritten))
        }
        cccc_runtime::PtyHandoff::NotWritten(reason) => {
            started.store(false, Ordering::Release);
            if matches!(reason, cccc_runtime::PtyHandoffReason::StartupInputPending) {
                BatchSubmission::ViewerHeld
            } else {
                BatchSubmission::Deferred
            }
        }
        cccc_runtime::PtyHandoff::Uncertain(_) => BatchSubmission::Unconfirmed,
    }
}

#[cfg(any(unix, windows, test))]
pub(super) fn reconcile_owner_submission(
    outcome: Option<BatchSubmission>,
    reached_input: bool,
) -> BatchSubmission {
    match outcome {
        Some(BatchSubmission::Deferred) if reached_input => BatchSubmission::Unconfirmed,
        Some(outcome) => outcome,
        None => BatchSubmission::Unconfirmed,
    }
}

#[cfg(test)]
pub(super) fn submit_managed_terminal_input(
    group_id: &str,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    let Ok(viewer) = crate::session_owner::runtime::status(group_id, &actor.id) else {
        return BatchSubmission::Deferred;
    };
    submit_managed_viewer(&viewer, actor, text, cancelled, started)
}

fn submit_managed_viewer(
    viewer: &cccc_runtime::SessionStatus,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    if !viewer.running {
        return BatchSubmission::Deferred;
    }
    if actor.runtime == ActorRuntime::Codex && viewer.startup_input_pending {
        return BatchSubmission::ViewerHeld;
    }
    classify_terminal_handoff(started, || {
        super::super::actor_delivery::submit_terminal_text_for_session(
            viewer, actor, text, cancelled,
        )
    })
}

/// Kilo enables terminal paste before its composer can receive a message.
/// The bound session's user-message event can confirm a write independently
/// of when the provider starts work.
fn submit_kilo_input(
    item: &Session,
    viewer: &cccc_runtime::SessionStatus,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    let Some(pid) = viewer.pid.filter(|_| viewer.running) else {
        return BatchSubmission::Deferred;
    };
    let generation = (pid, viewer.started_at.clone());
    let confirmed = item.viewer.lock().is_ok_and(|launch| {
        launch.as_ref().and_then(|v| v.confirmed_input.as_ref()) == Some(&generation)
    });
    let receipt = if confirmed {
        None
    } else {
        if !cccc_runtime::wait_for_new_kilo_composer(
            viewer,
            std::time::Duration::from_secs(15),
            cancelled,
        )
        .unwrap_or(false)
        {
            return BatchSubmission::Deferred;
        }
        let Ok(receipt) = item.managed.expect_kilo_user_message(text) else {
            return BatchSubmission::Deferred;
        };
        Some(receipt)
    };
    started.store(true, Ordering::Release);
    let write = super::super::actor_delivery::submit_viewer_text(
        viewer,
        receipt.is_some(),
        actor,
        text,
        cancelled,
    );
    if matches!(write, cccc_runtime::PtyHandoff::NotWritten(_)) {
        started.store(false, Ordering::Release);
        return BatchSubmission::Deferred;
    }
    let Some(receipt) = receipt else {
        return match write {
            cccc_runtime::PtyHandoff::Accepted => {
                BatchSubmission::Accepted(Some(DeliveryEvidence::TerminalWritten))
            }
            _ => BatchSubmission::Unconfirmed,
        };
    };
    let received = super::block_on_managed(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), receipt).await
    });
    if !matches!(received, Ok(Ok(()))) {
        return BatchSubmission::Unconfirmed;
    }
    if let Ok(mut launch) = item.viewer.lock()
        && let Some(viewer) = launch.as_mut()
    {
        viewer.confirmed_input = Some(generation);
    }
    BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted))
}

#[cfg(test)]
fn render_turn(event: &Event) -> Option<(String, String)> {
    let group = super::super::actor_delivery_render::test_group();
    super::super::actor_delivery_render::render_batch(&group, std::slice::from_ref(event)).map(
        |text| {
            (
                text,
                if event.kind == "system.notify" {
                    "system_notify".into()
                } else {
                    String::new()
                },
            )
        },
    )
}

fn lookup(key: &Key) -> Option<Arc<Session>> {
    sessions().read().ok()?.get(key).cloned()
}

pub(crate) fn structured_state(group: &str, actor: &str) -> Option<serde_json::Value> {
    match crate::session_owner::snapshot(group, actor) {
        Ok(Some(snapshot)) => return snapshot.structured,
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))?;
    // Working says whether the cancel control had a target when read: a started
    // turn, or an ACP prompt CCCC wrote that the provider has not reported started.
    let working = item.active_turn.lock().is_ok_and(|turn| turn.is_some())
        || item.managed.has_cancellable_prompt();
    Some(serde_json::json!({
        "generation": item.managed.generation(),
        "runtime": item.managed.runtime(),
        "runtime_mode": item.managed.runtime_mode(),
        "runner": if item.managed.tui_ready() { "pty" } else { "headless" },
        "permissions": item.managed.permissions(),
        "running": item.running(),
        "working": working,
    }))
}

pub(crate) fn respond_interaction(
    group: &str,
    actor: &str,
    generation: &str,
    request: &str,
    reply: serde_json::Value,
) -> io::Result<()> {
    if crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::Interaction {
            request_id: request.into(),
            reply: reply.clone(),
        },
    )?
    .is_some()
    {
        return Ok(());
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    super::block_on_managed(item.managed.respond_interaction(generation, request, reply))
}

pub(crate) fn respond_permission(
    group: &str,
    actor: &str,
    generation: &str,
    request: &str,
    allow: bool,
) -> io::Result<()> {
    if crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::Permission {
            request_id: request.into(),
            allow,
        },
    )?
    .is_some()
    {
        return Ok(());
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    super::block_on_managed(item.managed.respond_permission(generation, request, allow))
}

pub(crate) fn cancel_turn(group: &str, actor: &str, generation: &str) -> io::Result<bool> {
    if let Some(result) = crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::CancelTurn,
    )? {
        return result
            .as_bool()
            .ok_or_else(|| io::Error::other("invalid cancellation result"));
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    item.managed.require_generation(generation)?;
    let turn = item
        .active_turn
        .lock()
        .map_err(|_| poisoned())?
        .as_ref()
        .map(|turn| turn.turn_id.clone());
    let Some(turn) = turn else {
        // An ACP prompt can be cancelled from the moment it is written,
        // before the provider reports the turn started.
        return super::block_on_managed(item.managed.cancel_written_prompt(generation));
    };
    super::block_on_managed(item.managed.interrupt(generation, &turn))?;
    Ok(true)
}

fn working_directory(group: &GroupDoc, actor: &Actor) -> io::Result<std::path::PathBuf> {
    super::super::actor_runtime::working_directory(group, actor)
        .map_err(|error| io::Error::new(io::ErrorKind::NotFound, error.message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::{GroupStore, Scope};

    #[test]
    fn missing_managed_command_explains_which_path_to_check() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("test", "")
            .expect("group");
        let mut actor = Actor::new("member");
        actor.runtime = ActorRuntime::Claude;
        actor.command = vec!["missing-claude-cli".into()];
        let Err(error) =
            managed_launch_config(&home, &group, &actor, temp.path(), Some(BTreeMap::new()))
        else {
            panic!("a missing command should fail before launch");
        };

        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            error.to_string(),
            "Could not find missing-claude-cli when starting this agent. If it isn't installed, \
             install it on the computer running CCCC. If the agent or its profile sets PATH, \
             include the command's folder there. Otherwise, check the daemon's PATH. If you \
             change it, restart CCCC when safe."
        );
    }

    #[test]
    fn invalid_scope_directory_is_rejected() {
        let temp = tempfile::tempdir().expect("tempdir");
        let missing = temp.path().join("missing");
        let mut group =
            GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
                .expect("store")
                .create("cwd", "")
                .expect("group");
        group.scopes.push(Scope {
            scope_key: "missing".into(),
            url: missing.to_string_lossy().into_owned(),
            label: "missing".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "missing".into();

        let error = working_directory(&group, &Actor::new("actor")).expect_err("invalid scope");

        assert!(
            error
                .to_string()
                .contains("project root path does not exist")
        );
    }

    #[test]
    fn startup_prompt_is_sent_with_the_first_accepted_delivery_only() {
        let startup_prompt = Mutex::new(Some("startup context".to_owned()));
        let mut attempts = Vec::new();

        assert!(!submit_with_startup_prompt(
            &startup_prompt,
            "first delivery",
            |prepared| {
                attempts.push(prepared.to_owned());
                false
            },
        ));
        assert!(submit_with_startup_prompt(
            &startup_prompt,
            "first delivery",
            |prepared| {
                attempts.push(prepared.to_owned());
                true
            },
        ));
        assert!(submit_with_startup_prompt(
            &startup_prompt,
            "second delivery",
            |prepared| {
                attempts.push(prepared.to_owned());
                true
            },
        ));

        assert_eq!(
            attempts,
            [
                "startup context\n\nfirst delivery",
                "startup context\n\nfirst delivery",
                "second delivery",
            ]
        );
        assert_eq!(*startup_prompt.lock().expect("startup prompt"), None);
    }
    #[cfg(unix)]
    #[test]
    fn an_older_codex_record_is_prechecked_with_the_program_the_launch_finds() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("tempdir");
        let bin = temp.path().join("bin");
        std::fs::create_dir(&bin).expect("bin");
        let program = bin.join("codex");
        std::fs::write(&program, "#!/bin/sh\n").expect("program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Codex;
        actor.command = ["codex", "-m", "gpt-a"].map(str::to_owned).to_vec();
        actor.normalize_runtime_constraints();
        let config = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            member_environment: BTreeMap::new(),
            workdir: temp.path().to_path_buf(),
            group_id: "g_precheck".into(),
            actor_id: actor.id.clone(),
            runtime: ActorRuntime::Codex,
            runtime_mode: actor.runtime_mode,
            command: actor.command.clone(),
            environment: BTreeMap::from([("PATH".into(), bin.display().to_string())]),
        };
        let server = legacy_codex_server(&actor, &config, false).expect("server command");
        assert_eq!(server.first(), Some(&program.display().to_string()));
        assert!(
            server.ends_with(&["app-server", "--listen", "ws://127.0.0.1:0"].map(str::to_owned))
        );
        // Found only beside CCCC, the program is known only to the launch,
        // which then compares the record itself.
        let config = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            environment: BTreeMap::from([(
                "PATH".into(),
                temp.path().join("none").display().to_string(),
            )]),
            ..config
        };
        assert_eq!(legacy_codex_server(&actor, &config, false), None);
    }
}
#[test]
fn headless_turn_uses_complete_envelope_and_control_semantics() {
    let mut message = Event::new("chat.message", "g_demo");
    message.by = "user".into();
    message.data = serde_json::json!({
        "text":"review",
        "to":["architect"],
        "message_mode":"request_reply",
        "reply_to":"source-event",
        "quote_text":"quoted",
        "insight":"challenge the boundary",
        "attachments":[{"path":"state/blobs/abc","title":"spec.md","bytes":12}],
        "refs":[{"kind":"task_ref","task_id":"t_1","title":"Review"}],
    })
    .as_object()
    .cloned()
    .expect("message");
    let (rendered, control) = render_turn(&message).expect("turn");
    assert!(control.is_empty());
    for expected in [
        "reply_required",
        "(reply:source-e)",
        "quoted",
        "spec.md",
        "task_ref: t_1 · Review",
        "challenge the boundary",
    ] {
        assert!(
            rendered.contains(expected),
            "missing {expected}: {rendered}"
        );
    }

    let mut notify = Event::new("system.notify", "g_demo");
    notify.data = serde_json::json!({"kind":"nudge","message":"check status"})
        .as_object()
        .cloned()
        .expect("notify");
    assert_eq!(
        render_turn(&notify).expect("notify turn").1,
        "system_notify"
    );
}
