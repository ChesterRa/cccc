//! Rust-side DeepSeek process lifecycle registry.
mod delivery;
mod delivery_projection;
mod launch_command;
mod lifecycle;
mod recovery;
mod turn_failure;
mod turn_observation;
mod turn_timeout;

pub(crate) use delivery::TurnDelivery;
#[cfg(test)]
pub use delivery::deliver;
pub(crate) use delivery::deliver_marked;
pub(crate) use delivery::deliver_prepared;
pub use lifecycle::apply;
pub(crate) use lifecycle::check_replacement;
#[cfg(unix)]
pub(crate) use turn_observation::owned_turn;
pub(super) use turn_observation::running_turn;

use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};
use cccc_runtime::deepseek_supervisor::DeepSeekSupervisor;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

type Key = (String, String);

pub(super) struct RuntimeEntry {
    pub(super) supervisor: Mutex<DeepSeekSupervisor>,
    pub(super) running: AtomicBool,
    pub(super) manual_restart_required: AtomicBool,
    pub(super) generation: String,
    actor_created_at: String,
    // A status read must never wait for the supervisor's turn-long lock.
    turn: Mutex<Option<super::local_headless::HeadlessStatus>>,
    // Values passed to this particular child, held only by its runtime entry.
    pub(super) private_values: Vec<String>,
    workspace: super::actor_runtime::LaunchWorkspace,
}

pub(super) fn sessions() -> &'static RwLock<HashMap<Key, Arc<RuntimeEntry>>> {
    static SESSIONS: OnceLock<RwLock<HashMap<Key, Arc<RuntimeEntry>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn cancel_flags() -> &'static RwLock<HashMap<Key, Arc<AtomicBool>>> {
    static FLAGS: OnceLock<RwLock<HashMap<Key, Arc<AtomicBool>>>> = OnceLock::new();
    FLAGS.get_or_init(|| RwLock::new(HashMap::new()))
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
    mut private_values: Vec<String>,
) -> std::io::Result<()> {
    let cwd = cwd.canonicalize()?;
    let instruction_snapshot = super::instruction_files::Snapshot::read(&cwd);
    let key = (group.group_id.clone(), actor.id.clone());
    stop(&group.group_id, &actor.id);
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let generation = uuid::Uuid::new_v4().simple().to_string();
    let mut supervisor = DeepSeekSupervisor::default();
    let mut env = actor.env.clone();
    env.insert(
        "CCCC_HOME".into(),
        home.root().to_string_lossy().into_owned(),
    );
    env.insert("CCCC_GROUP_ID".into(), group.group_id.clone());
    env.insert("CCCC_ACTOR_ID".into(), actor.id.clone());
    env.insert(
        cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV.into(),
        generation.clone(),
    );
    let member_state = home
        .root()
        .join("groups")
        .join(&group.group_id)
        .join("state/deepseek")
        .join(&actor.id);
    if let Some(key) = env.get("DEEPSEEK_API_KEY") {
        private_values.push(key.clone());
    }
    private_values.retain(|value| !value.is_empty());
    private_values.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    private_values.dedup();
    let cccc = super::codex_mcp::resolve_cccc_executable();
    let launch = launch_command::prepare(actor, &mut env, &member_state, &cwd, cccc.as_deref())?;
    let env = env.into_iter().collect::<Vec<_>>();
    supervisor
        .start(&launch.command, &launch.cwd, &env)
        .map_err(std::io::Error::other)?;
    // The official profile can spend five seconds fetching its model catalog during initialize.
    let handshake_timeout = Duration::from_secs(if launch.mcp_servers.is_empty() { 5 } else { 30 });
    if let Err(error) =
        supervisor.handshake(&launch.session_cwd, &launch.mcp_servers, handshake_timeout)
    {
        let _ = supervisor.stop();
        return Err(std::io::Error::other(format!(
            "deepseek ACP handshake failed: {error}"
        )));
    }
    if let Some(snapshot) = instruction_snapshot {
        super::instruction_files::record(
            home,
            &group.group_id,
            actor,
            &format!("deepseek:{generation}"),
            snapshot,
        );
    }
    sessions()
        .write()
        .map_err(|_| std::io::Error::other("deepseek session lock poisoned"))?
        .insert(
            key,
            Arc::new(RuntimeEntry {
                supervisor: Mutex::new(supervisor),
                running: AtomicBool::new(true),
                manual_restart_required: AtomicBool::new(false),
                generation: generation.clone(),
                actor_created_at: actor.created_at.clone(),
                turn: Mutex::new(None),
                private_values,
                workspace: super::actor_runtime::LaunchWorkspace::capture(group, actor, &cwd),
            }),
        );
    cancel_flags()
        .write()
        .map_err(|_| std::io::Error::other("deepseek cancel lock poisoned"))?
        .insert((group.group_id.clone(), actor.id.clone()), cancel_flag);
    if let Err(error) = cccc_core::deepseek_restart_gate::record_running_generation(
        home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
        &generation,
    ) {
        stop(&group.group_id, &actor.id);
        return Err(error);
    }
    Ok(())
}

pub fn stop(group_id: &str, actor_id: &str) {
    let key = (group_id.to_owned(), actor_id.to_owned());
    if let Ok(flags) = cancel_flags().read()
        && let Some(flag) = flags.get(&key)
    {
        flag.store(true, Ordering::Release);
    }
    if let Some(holder) = sessions().write().ok().and_then(|mut map| map.remove(&key)) {
        holder.running.store(false, Ordering::Release);
        if let Ok(mut supervisor) = holder.supervisor.lock() {
            let _ = supervisor.stop();
        }
    }
    if let Ok(mut flags) = cancel_flags().write() {
        flags.remove(&key);
    }
}

/// Stop the Actor's DeepSeek session and report whether it stopped. A session
/// that fails to stop stays registered, so it is never mistaken for gone; its
/// deliveries remain cancelled until an explicit Stop releases it.
pub fn stop_confirmed(group_id: &str, actor_id: &str) -> std::io::Result<()> {
    let key = (group_id.to_owned(), actor_id.to_owned());
    let holder = sessions()
        .read()
        .map_err(|_| std::io::Error::other("deepseek session lock poisoned"))?
        .get(&key)
        .cloned();
    let Some(holder) = holder else {
        return Ok(());
    };
    if let Ok(flags) = cancel_flags().read()
        && let Some(flag) = flags.get(&key)
    {
        flag.store(true, Ordering::Release);
    }
    holder
        .supervisor
        .lock()
        .map_err(|_| std::io::Error::other("deepseek supervisor lock poisoned"))?
        .stop()
        .map_err(|error| {
            std::io::Error::other(format!("DeepSeek session did not stop: {error}"))
        })?;
    holder.running.store(false, Ordering::Release);
    if let Ok(mut map) = sessions().write()
        && map
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, &holder))
    {
        map.remove(&key);
    }
    if let Ok(mut flags) = cancel_flags().write() {
        flags.remove(&key);
    }
    Ok(())
}

pub fn stop_group(group_id: &str) {
    let actor_ids = sessions()
        .read()
        .map(|map| {
            map.keys()
                .filter(|(candidate, _)| candidate == group_id)
                .map(|(_, actor_id)| actor_id.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for actor_id in actor_ids {
        stop(group_id, &actor_id);
    }
}

pub fn stop_all() {
    let keys = sessions()
        .read()
        .map(|map| map.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    for (group_id, actor_id) in keys {
        stop(&group_id, &actor_id);
    }
}

pub(super) fn cancellation_requested(group_id: &str, actor_id: &str) -> bool {
    let key = (group_id.to_owned(), actor_id.to_owned());
    cancel_flags()
        .read()
        .ok()
        .and_then(|flags| flags.get(&key).cloned())
        .is_some_and(|flag| flag.load(Ordering::Acquire))
}

pub fn running(group_id: &str, actor_id: &str) -> bool {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.is_some_and(|owner| {
                matches!(
                    owner.identity,
                    super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                ) && owner.state == super::actor_runtime::OwnerState::Running
            });
        }
        Err(_) => return false,
        Ok(None) => {}
    }
    let key = (group_id.to_owned(), actor_id.to_owned());
    sessions()
        .read()
        .ok()
        .and_then(|map| map.get(&key).cloned())
        .is_some_and(|holder| entry_running(&holder))
}

pub(crate) fn registered_workspace(
    group_id: &str,
    actor_id: &str,
) -> Option<(bool, super::actor_runtime::LaunchWorkspace)> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.and_then(|owner| {
                if matches!(
                    owner.identity,
                    super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                ) {
                    snapshot.workspace.map(|workspace| {
                        (
                            owner.state == super::actor_runtime::OwnerState::Running,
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
    let holder = sessions()
        .read()
        .ok()?
        .get(&(group_id.to_owned(), actor_id.to_owned()))
        .cloned()?;
    Some((entry_running(&holder), holder.workspace.clone()))
}

/// The registered session's generation, and whether it is running.
pub(crate) fn registered_generation(group_id: &str, actor_id: &str) -> Option<(String, bool)> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.and_then(|owner| match owner.identity {
                super::actor_runtime::OwnerIdentity::DeepSeek { generation } => Some((
                    generation,
                    owner.state == super::actor_runtime::OwnerState::Running,
                )),
                _ => None,
            });
        }
        Err(_) => return None,
        Ok(None) => {}
    }
    let holder = sessions()
        .read()
        .ok()?
        .get(&(group_id.to_owned(), actor_id.to_owned()))
        .cloned()?;
    Some((holder.generation.clone(), entry_running(&holder)))
}

fn entry_running(holder: &RuntimeEntry) -> bool {
    if !holder.running.load(Ordering::Acquire) {
        return false;
    }
    match holder.supervisor.try_lock() {
        Ok(mut supervisor) => {
            let running = supervisor.is_running();
            holder.running.store(running, Ordering::Release);
            running
        }
        Err(std::sync::TryLockError::WouldBlock) => true,
        Err(std::sync::TryLockError::Poisoned(_)) => false,
    }
}

pub(super) fn manual_restart_required(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    let key = (group.group_id.clone(), actor.id.clone());
    if sessions()
        .read()
        .ok()
        .and_then(|map| map.get(&key).cloned())
        .is_some_and(|holder| holder.manual_restart_required.load(Ordering::Acquire))
    {
        return true;
    }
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

pub(super) fn manual_restart_reason(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
) -> Option<String> {
    let key = (group_id.to_owned(), actor.id.clone());
    let in_memory = sessions()
        .read()
        .ok()
        .and_then(|map| map.get(&key).cloned())
        .is_some_and(|holder| holder.manual_restart_required.load(Ordering::Acquire));
    match cccc_core::deepseek_restart_gate::manual_restart_reason(
        home,
        group_id,
        &actor.id,
        &actor.created_at,
    ) {
        Ok(Some(reason)) => Some(reason),
        Ok(None) => in_memory.then(|| "manual_restart_required".to_owned()),
        Err(error) => {
            tracing::error!(
                %error,
                group_id = %group_id,
                actor_id = %actor.id,
                "failed to read DeepSeek manual restart gate"
            );
            Some("manual_restart_required".to_owned())
        }
    }
}

#[cfg(test)]
#[path = "deepseek_runtime/dedupe_tests.rs"]
mod dedupe_tests;
#[cfg(test)]
#[path = "deepseek_runtime/delivery_tests.rs"]
mod delivery_tests;
#[cfg(test)]
#[path = "deepseek_runtime/launch_command_tests.rs"]
mod launch_command_tests;
#[cfg(test)]
#[path = "deepseek_runtime/timeout_tests.rs"]
mod timeout_tests;
