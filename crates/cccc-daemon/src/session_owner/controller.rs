use super::client::{self, Client};
use super::facade::{ExitConfirmation, OwnedProviderExit, OwnedTerminalExit};
use super::protocol::{
    ActorRef, ActorSnapshot, ChetState, ExecutionFact, Failure, GroupTerminalAction,
    GroupTerminalRead, GroupTerminalRef, GroupTerminalState, Mutation, OperationId,
    OperationSource, OperationState, OwnerSnapshot, PreparedLaunch,
};
use super::receipt::{AgentIdentity, ShutdownMode, ShutdownReport};
use super::transport::Paths;
use crate::ops::team_rules;
use cccc_core::HomeLayout;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

type OwnerClients = BTreeMap<String, Arc<Client>>;

struct Controller {
    home: HomeLayout,
    clients: Mutex<OwnerClients>,
    members: Mutex<BTreeMap<(String, String), Arc<MemberRegistration>>>,
    chet: Mutex<Option<Arc<Client>>>,
    group_terminals: Mutex<BTreeMap<String, GroupTerminalRegistration>>,
    construction: Mutex<()>,
    revision: AtomicU64,
    deliveries: Mutex<BTreeMap<OperationSource, OperationId>>,
    recoveries: Mutex<BTreeMap<DeliveryRecoveryKey, (String, bool)>>,
}

type DeliveryRecoveryKey = (String, String, String, String);

// Only the Start caller keeps this alive. A confirmed Stop must not
// let a delayed Start reply put a stopped member back into service.
#[derive(Default)]
struct StartWaiter {
    stopped: AtomicBool,
}

struct MemberRegistration {
    client: Arc<Client>,
    actor: ActorRef,
    // Retain the operation identity across promotion of a pending Start, so
    // a concurrent Stop can remove this registration without removing a new one.
    start: Option<OperationId>,
    start_pending: bool,
    waiter: Weak<StartWaiter>,
    rules_told: AtomicU64,
    terminal_exited: AtomicBool,
    confirmed_exit: ExitConfirmation,
}

#[derive(Clone)]
struct GroupTerminalRegistration {
    client: Arc<Client>,
    target: GroupTerminalRef,
    start: Option<OperationId>,
}

impl MemberRegistration {
    fn pending_start(&self) -> Option<&OperationId> {
        self.start.as_ref().filter(|_| self.start_pending)
    }
}

fn member_key(actor: &ActorRef) -> (String, String) {
    (actor.group_id.clone(), actor.actor_id.clone())
}

impl Controller {
    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    fn registration(
        &self,
        group: &str,
        actor: &str,
    ) -> io::Result<Option<Arc<MemberRegistration>>> {
        Ok(self
            .members
            .lock()
            .map_err(poisoned)?
            .get(&(group.to_owned(), actor.to_owned()))
            .cloned())
    }

    fn remember_start(
        &self,
        client: &Arc<Client>,
        actor: &ActorRef,
        operation: &OperationId,
        waiter: Weak<StartWaiter>,
    ) -> io::Result<Arc<MemberRegistration>> {
        let entry = Arc::new(MemberRegistration {
            client: client.clone(),
            actor: actor.clone(),
            start: Some(operation.clone()),
            start_pending: true,
            rules_told: AtomicU64::new(team_rules::generation(&self.home, &actor.group_id)),
            waiter,
            terminal_exited: AtomicBool::new(false),
            confirmed_exit: Default::default(),
        });
        self.members
            .lock()
            .map_err(poisoned)?
            .insert(member_key(actor), entry.clone());
        self.changed();
        Ok(entry)
    }

    fn confirm_stop(&self, registration: &Arc<MemberRegistration>) -> io::Result<()> {
        let mut members = self.members.lock().map_err(poisoned)?;
        let key = member_key(&registration.actor);
        if let Some(member) = members.get(&key)
            && (Arc::ptr_eq(member, registration)
                || (registration.start.is_some() && member.start == registration.start))
        {
            if let Some(waiter) = member.waiter.upgrade() {
                // Keep the receipt reachable if the caller leaves without reading it.
                waiter.stopped.store(true, Ordering::Release);
            } else if member.pending_start().is_none() {
                members.remove(&key);
            } else {
                return Ok(());
            }
            self.changed();
        }
        Ok(())
    }
}

fn controllers() -> &'static Mutex<BTreeMap<PathBuf, Arc<Controller>>> {
    static CONTROLLERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Controller>>>> = OnceLock::new();
    CONTROLLERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Discovery and takeover under the home lock. Incompatible or unavailable ownership is a
/// startup failure, never an empty registry that permits duplicate restoration.
pub(super) fn initialize(home: &HomeLayout) -> io::Result<super::StartupRetained> {
    let clients = discover(home)?;
    let mut retained = super::StartupRetained::default();
    let mut members: BTreeMap<_, Arc<MemberRegistration>> = BTreeMap::new();
    let mut group_terminals = BTreeMap::new();
    let mut chet = None;
    for client in clients.values() {
        client.take_control()?;
        let observed = client.owner_snapshot()?;
        if matches!(observed.chet, Some(ChetState::Starting | ChetState::Held))
            && chet.replace(client.clone()).is_some()
        {
            return Err(io::Error::other("Chet is registered with multiple holders"));
        }
        retained.work |= holds_work(&observed);
        for terminal in observed.group_terminals.iter().flatten() {
            let target = terminal.target.clone();
            if terminal.state == GroupTerminalState::Running {
                retained
                    .group_terminals
                    .push(target.identity(&client.address.owner_id));
            }
            let registration = GroupTerminalRegistration {
                client: client.clone(),
                target: target.clone(),
                start: None,
            };
            if group_terminals
                .insert(target.group_id.clone(), registration)
                .is_some()
            {
                return Err(io::Error::other(format!(
                    "Group {} has a terminal in multiple session owners",
                    target.group_id
                )));
            }
        }
        for snapshot in &observed.actors {
            let actor = snapshot.actor.clone();
            let key = member_key(&actor);
            if let Some(previous) = members.get(&key) {
                return Err(io::Error::other(format!(
                    "member {}/{} is registered with both session owners {} and {}",
                    actor.group_id,
                    actor.actor_id,
                    previous.client.address.owner_id,
                    client.address.owner_id,
                )));
            }
            members.insert(
                key,
                Arc::new(MemberRegistration {
                    client: client.clone(),
                    rules_told: AtomicU64::new(team_rules::generation(home, &actor.group_id)),
                    actor,
                    start: None,
                    start_pending: false,
                    waiter: Weak::new(),
                    terminal_exited: AtomicBool::new(terminal_exited(snapshot)),
                    confirmed_exit: Default::default(),
                }),
            );
        }
        retained.agents.extend(
            observed
                .actors
                .iter()
                .filter(|snapshot| running(snapshot))
                .map(|snapshot| identity(&snapshot.actor, &client.address.owner_id)),
        );
        // Startup takeover proves resource retention, not that Web has
        // reconnected. Its current-epoch PagesSet supplies that later fact.
        retained.agents.extend(
            observed
                .browsers
                .iter()
                .filter(|browser| {
                    browser.resource.state == super::browser::BrowserResourceState::Ready
                })
                .flat_map(|browser| browser.identities()),
        );
    }
    let controller = Arc::new(Controller {
        home: home.clone(),
        clients: Mutex::new(clients),
        members: Mutex::new(members),
        chet: Mutex::new(chet),
        group_terminals: Mutex::new(group_terminals),
        construction: Mutex::new(()),
        revision: AtomicU64::new(0),
        deliveries: Mutex::new(BTreeMap::new()),
        recoveries: Mutex::new(BTreeMap::new()),
    });
    controllers()
        .lock()
        .map_err(poisoned)?
        .insert(home.root().to_path_buf(), controller.clone());
    retire_unused_factories(&controller);
    Ok(retained)
}

/// An owner that only remembers confirmed exits holds no work.
fn holds_work(observed: &OwnerSnapshot) -> bool {
    matches!(observed.chet, Some(ChetState::Starting | ChetState::Held))
        || observed
            .actors
            .iter()
            .any(|actor| !super::preservation::positively_exited(actor))
        || observed
            .browsers
            .iter()
            .any(|browser| browser.resource.state != super::browser::BrowserResourceState::Exited)
        || observed
            .group_terminals
            .iter()
            .flatten()
            .any(|terminal| terminal.state != GroupTerminalState::Exited)
}

/// Only a positive Retired reply permits forgetting a now non-default owner.
/// The owner checks its resources and unsettled facts under admission fencing.
fn retire_unused_factory(controller: &Controller, client: &Arc<Client>) {
    let default: io::Result<String> = cccc_core::fs::read_json(
        &controller
            .home
            .daemon_dir()
            .join("session-owners/default.json"),
    );
    if !default.is_ok_and(|default| default != client.address.owner_id) {
        return;
    }
    if let Err(error) = client.retire() {
        tracing::debug!(owner_id = %client.address.owner_id, kind = ?error.kind(), "old session factory still retains resources or unconfirmed retirement");
        return;
    }
    if let Ok(mut clients) = controller.clients.lock()
        && clients
            .get(&client.address.owner_id)
            .is_some_and(|stored| Arc::ptr_eq(stored, client))
    {
        clients.remove(&client.address.owner_id);
        if let Ok(mut members) = controller.members.lock() {
            members.retain(|_, member| !Arc::ptr_eq(&member.client, client));
        }
        if let Ok(mut chet) = controller.chet.lock()
            && chet
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, client))
        {
            *chet = None;
        }
        if let Ok(mut terminals) = controller.group_terminals.lock() {
            terminals.retain(|_, terminal| !Arc::ptr_eq(&terminal.client, client));
        }
        controller.changed();
    }
}

fn retire_unused_factories(controller: &Controller) {
    let clients = match controller.clients.lock() {
        Ok(clients) => clients.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    for client in clients {
        retire_unused_factory(controller, &client);
    }
}

/// A completed Stop or final delivery acknowledgement may release an old factory.
fn retire_after_acknowledgement(client: &Arc<Client>) {
    let controllers = match controllers().lock() {
        Ok(controllers) => controllers.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    for controller in controllers {
        let registered = controller.clients.lock().is_ok_and(|clients| {
            clients
                .get(&client.address.owner_id)
                .is_some_and(|stored| Arc::ptr_eq(stored, client))
        });
        if registered {
            retire_unused_factory(&controller, client);
        }
    }
}

pub(super) fn enabled(home: &HomeLayout) -> bool {
    controllers()
        .lock()
        .is_ok_and(|controllers| controllers.contains_key(home.root()))
}

pub(super) fn require_available(
    home: &HomeLayout,
    group: Option<&str>,
    actor: Option<&str>,
) -> io::Result<()> {
    if let Some((group, actor)) = group.zip(actor)
        && super::projection::captured_home().as_deref() == Some(home.root())
    {
        return snapshot(group, actor).map(drop);
    }
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for client in clients {
        for snapshot in client.projected_snapshots()? {
            if group.is_none_or(|group| snapshot.actor.group_id == group)
                && actor.is_none_or(|actor| snapshot.actor.actor_id == actor)
                && let Some(error) = snapshot.observation_error
            {
                return Err(io::Error::other(error));
            }
        }
    }
    Ok(())
}

fn for_home(home: &HomeLayout) -> io::Result<Arc<Controller>> {
    controllers()
        .lock()
        .map_err(poisoned)?
        .get(home.root())
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotConnected,
                "session owner controller is not installed",
            )
        })
}

pub(super) fn clients_for_observation(home: &HomeLayout) -> io::Result<Vec<Arc<Client>>> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect();
    Ok(clients)
}

/// An observation made without the Group write permit. Its captured scope
/// permits local decisions only, even if an owner was added after capture.
#[derive(Default)]
pub(crate) struct OwnerObservations {
    source: ObservationSource,
    snapshots: Arc<super::projection::Snapshots>,
    exited_terminals: Vec<OwnedTerminalExit>,
    provider_exits: Vec<OwnedProviderExit>,
}

#[derive(Default)]
enum ObservationSource {
    #[default]
    Local,
    Captured {
        controller: Arc<Controller>,
        revision: u64,
    },
    Unavailable(PathBuf),
}

impl OwnerObservations {
    pub(crate) fn unavailable(home: &HomeLayout) -> Self {
        Self {
            source: ObservationSource::Unavailable(home.root().to_path_buf()),
            ..Self::default()
        }
    }

    pub(crate) fn is_current(&self) -> bool {
        match &self.source {
            ObservationSource::Local => true,
            ObservationSource::Unavailable(_) => false,
            ObservationSource::Captured {
                controller,
                revision,
            } => {
                controller.revision.load(Ordering::Acquire) == *revision
                    && for_home(&controller.home)
                        .is_ok_and(|current| Arc::ptr_eq(&current, controller))
            }
        }
    }

    pub(crate) fn with_scope<T>(&self, read: impl FnOnce() -> T) -> T {
        let home = match &self.source {
            ObservationSource::Local => return read(),
            ObservationSource::Captured { controller, .. } => controller.home.root(),
            ObservationSource::Unavailable(home) => home.as_path(),
        };
        let snapshots = if self.is_current() {
            self.snapshots.clone()
        } else {
            Arc::default()
        };
        super::projection::captured(home, snapshots, read)
    }

    pub(crate) fn exited_terminals(&self) -> &[OwnedTerminalExit] {
        &self.exited_terminals
    }

    pub(crate) fn provider_exits(&self, group_id: &str) -> Vec<OwnedProviderExit> {
        self.provider_exits
            .iter()
            .filter(|exit| exit.actor.group_id == group_id)
            .cloned()
            .collect()
    }

    pub(crate) fn exit_group_ids(&self) -> Vec<String> {
        self.exited_terminals
            .iter()
            .map(|exit| exit.status.group_id.clone())
            .chain(
                self.provider_exits
                    .iter()
                    .map(|exit| exit.actor.group_id.clone()),
            )
            .collect()
    }
}

pub(super) fn observe_owners_for_maintenance(home: &HomeLayout) -> io::Result<OwnerObservations> {
    let controller = for_home(home)?;
    let revision = controller.revision.load(Ordering::Acquire);
    let mut observed = OwnerObservations {
        source: ObservationSource::Captured {
            controller: controller.clone(),
            revision,
        },
        ..Default::default()
    };
    for client in clients_for_observation(home)? {
        let snapshots = client.owner_snapshot().map(|snapshot| {
            for terminal in snapshot.group_terminals.into_iter().flatten() {
                if terminal.state == GroupTerminalState::Exited
                    && let Ok(Some(held)) =
                        group_terminal_registration(&controller, &terminal.target.group_id)
                    && held.target == terminal.target
                    && Arc::ptr_eq(&held.client, &client)
                    && let Err(error) = change_group_terminal(&controller, &held, GroupTerminalAction::Stop)
                {
                    tracing::debug!(kind = ?error.kind(), "Group terminal exit cleanup remains unconfirmed");
                }
            }
            snapshot.actors
        });
        match &snapshots {
            Ok(members) => {
                let starts = controller
                    .members
                    .lock()
                    .map_err(poisoned)?
                    .values()
                    .filter(|entry| Arc::ptr_eq(&client, &entry.client) && entry.start_pending)
                    .cloned()
                    .collect::<Vec<_>>();
                for start in starts {
                    let _ = settle_start(&controller, &start);
                }
                for snapshot in members
                    .iter()
                    .filter(|member| member.observation_error.is_none())
                {
                    observe_exit(&mut observed, &controller, &client, snapshot)?;
                }
            }
            Err(error) => {
                tracing::debug!(owner_id = %client.address.owner_id, kind = ?error.kind(), "session owner could not be observed for maintenance")
            }
        }
        Arc::make_mut(&mut observed.snapshots).insert(
            client.address.instance.clone(),
            super::projection::capture(snapshots),
        );
    }
    Ok(observed)
}

fn observe_exit(
    observed: &mut OwnerObservations,
    controller: &Controller,
    client: &Arc<Client>,
    snapshot: &ActorSnapshot,
) -> io::Result<()> {
    use crate::ops::actor_runtime::OwnerIdentity;

    let stopped = snapshot.terminal.as_ref().filter(|status| !status.running);
    if stopped.is_none() && !snapshot.provider_exited && !terminal_exited(snapshot) {
        return Ok(());
    }
    let actor = &snapshot.actor;
    let entry = controller
        .registration(&actor.group_id, &actor.actor_id)?
        .filter(|entry| {
            Arc::ptr_eq(client, &entry.client)
                && !entry.start_pending
                && same_member(&entry.actor, actor)
        });
    if terminal_exited(snapshot)
        && let Some(entry) = &entry
        && entry.actor == *actor
    {
        entry.terminal_exited.store(true, Ordering::Release);
    }
    // A setup terminal can acquire a managed generation without another Start.
    // Reconciliation compares the full event ID before sharing a confirmation.
    let confirmed = entry
        .filter(|entry| {
            entry.actor.generation.is_none() || entry.actor.generation == actor.generation
        })
        .map(|entry| Arc::clone(&entry.confirmed_exit));
    if snapshot.provider_exited {
        observed.provider_exits.push(OwnedProviderExit {
            actor: identity(actor, &client.address.owner_id),
            confirmed: confirmed.clone(),
        });
    }
    if let Some(status) = stopped {
        if let Some(managed) = &snapshot.managed_status {
            // Detach at the original holder outside the Group permit.
            if managed.pid.is_some() {
                let detach = Mutation::DetachViewer {
                    actor: actor.clone(),
                };
                if let Err(error) = wait_viewer_detach(client, detach) {
                    tracing::debug!(%error, "managed terminal detachment remains unconfirmed");
                }
            }
        } else if !matches!(
            snapshot.owner.as_ref().map(|owner| &owner.identity),
            Some(OwnerIdentity::Managed {
                generation: Some(_)
            })
        ) {
            // A detached viewer can outlive managed_status. Only the provider
            // reports that generation's exit, even before provider_exited arrives.
            observed.exited_terminals.push(OwnedTerminalExit {
                status: status.clone(),
                actor_created_at: actor.actor_created_at.clone(),
                confirmed,
            });
        }
    }
    Ok(())
}

fn wait_viewer_detach(client: &Client, detach: Mutation) -> io::Result<()> {
    let operation = client.mutate(detach)?;
    let result = client.wait(&operation, Duration::from_secs(5));
    if matches!(
        client.query(&operation),
        Ok(OperationState::Finished { .. })
    ) {
        client.acknowledge(&operation)?;
    }
    result.map(drop)
}

/// Choose a holder only on an explicit Launch. The selection survives an
/// uncertain exchange. A subsequent Launch must first fence the lost stream
/// and see that the original holder has neither a session nor a pending start.
pub(super) fn route_chet(
    home: &HomeLayout,
    command: serde_json::Value,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let query = super::chet::is_query(&command);
    let (client, pending, created) = if super::chet::is_launch(&command) {
        let _permit = super::chet_routing::launch_permit(home)?;
        let _construction = controller.construction.lock().map_err(poisoned)?;
        let previous = controller.chet.lock().map_err(poisoned)?.clone();
        if let Some(previous) = previous {
            previous.take_control()?;
            if previous.owner_snapshot()?.chet != Some(ChetState::Empty) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Chet already has a holder",
                ));
            }
        }
        let (client, created) = current_factory(&controller)?;
        *controller.chet.lock().map_err(poisoned)? = Some(client.clone());
        let pending = client.submit_chet(command)?;
        (client, pending, created)
    } else {
        let client = controller.chet.lock().map_err(poisoned)?.clone();
        let Some(client) = client else {
            return if super::chet::is_discover(&command) {
                Ok(serde_json::Value::Null)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Chet has no holder",
                ))
            };
        };
        let pending = client.submit_chet(command)?;
        (client, pending, false)
    };
    // The provider may still be starting or waiting for its receipt. This
    // wait holds neither the construction mutex nor the control stream.
    let (reply, occupied) = client.receive_chet(pending)?;
    if created {
        retire_unused_factories(&controller);
    } else if !occupied && !query {
        retire_unused_factory(&controller, &client);
    }
    Ok(reply)
}

pub(super) fn drain_chet(home: &HomeLayout) -> io::Result<()> {
    // The daemon has closed the same start gate held through launch
    // admission. No later launch can create or replace this holder.
    let controller = for_home(home)?;
    let Some(client) = controller.chet.lock().map_err(poisoned)?.clone() else {
        return Ok(());
    };
    let pending = client.submit_chet(serde_json::json!({
        "op": super::chet_routing::STOP_ALL_CHET
    }))?;
    let (_, occupied) = client.receive_chet(pending)?;
    if occupied {
        return Err(io::Error::other("Chet shutdown is unconfirmed"));
    }
    Ok(())
}

pub(super) fn browser_resources(
    home: &HomeLayout,
) -> io::Result<Vec<super::browser::BrowserResource>> {
    let mut resources = Vec::new();
    let mut profiles = std::collections::BTreeSet::new();
    for client in clients_for_observation(home)? {
        for resource in client.browsers()? {
            if resource.owner_id != client.address.owner_id
                || resource.instance != client.address.instance
                || !profiles.insert(resource.spec.profile.clone())
            {
                return Err(io::Error::other(
                    "browser resource identity is inconsistent or multiply held",
                ));
            }
            resources.push(resource);
        }
    }
    Ok(resources)
}

pub(super) fn ensure_browser(
    home: &HomeLayout,
    spec: super::browser::BrowserLaunchSpec,
    programs: Option<super::browser::BrowserPrograms>,
) -> io::Result<super::browser::BrowserResource> {
    let controller = for_home(home)?;
    let construction = controller.construction.lock().map_err(poisoned)?;
    if let Some(resource) = browser_resources(home)?
        .into_iter()
        .find(|resource| resource.spec.profile == spec.profile)
    {
        match resource.state {
            super::browser::BrowserResourceState::Ready => {
                return if resource.spec.same_browser(&spec) {
                    Ok(resource)
                } else {
                    Err(io::Error::other(Failure::new(
                        "browser_settings_changed",
                        "the retained browser uses different launch settings; close it explicitly before changing them",
                    )))
                };
            }
            super::browser::BrowserResourceState::Exited => {
                // A confirmed exit is normal. Release the old holder's display
                // and profile lease before choosing the current launch factory.
                mutate_browser(
                    home,
                    &resource.instance,
                    Mutation::BrowserClose {
                        resource_id: resource.resource_id,
                        instance: resource.instance.clone(),
                    },
                )?;
            }
            _ => {
                return Err(io::Error::other(Failure::new(
                    "browser_unconfirmed",
                    resource.error.unwrap_or_else(|| {
                        "the requested browser profile is not yet confirmed".into()
                    }),
                )));
            }
        }
    }
    let (client, created) = current_factory(&controller)?;
    let operation = client.mutate(Mutation::BrowserEnsure { spec, programs })?;
    drop(construction);
    let result = wait_browser_operation(&client, &operation);
    if created {
        retire_unused_factories(&controller);
    }
    serde_json::from_value(result?).map_err(io::Error::other)
}

pub(super) fn mutate_browser(
    home: &HomeLayout,
    instance: &str,
    mutation: Mutation,
) -> io::Result<serde_json::Value> {
    let closing = matches!(mutation, Mutation::BrowserClose { .. });
    let clients = clients_for_observation(home)?;
    // A failed launch remains closeable even when its resource cannot be
    // listed as positively observed. Find its actual owner by instance first.
    let client = clients
        .into_iter()
        .find(|client| client.address.instance == instance)
        .ok_or_else(|| {
            io::Error::other(Failure::new(
                "browser_instance_changed",
                "the browser holder instance is unavailable",
            ))
        })?;
    let operation = client.mutate(mutation)?;
    let result = wait_browser_operation(&client, &operation);
    if closing {
        retire_after_acknowledgement(&client);
    }
    result
}

fn wait_browser_operation(
    client: &Arc<Client>,
    operation: &OperationId,
) -> io::Result<serde_json::Value> {
    let result = client.wait(operation, Duration::from_secs(60));
    if matches!(client.query(operation), Ok(OperationState::Finished { .. })) {
        client.acknowledge(operation)?;
    }
    result
}

fn all_clients() -> io::Result<Vec<Arc<Client>>> {
    if let Some(home) = super::projection::captured_home() {
        let controller = controllers().lock().map_err(poisoned)?.get(&home).cloned();
        return controller.map_or_else(
            || {
                Err(io::Error::other(
                    "captured owner controller is no longer available",
                ))
            },
            |controller| clients_for_observation(&controller.home),
        );
    }
    let controllers = controllers()
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    for controller in controllers {
        result.extend(
            controller
                .clients
                .lock()
                .map_err(poisoned)?
                .values()
                .cloned(),
        );
    }
    Ok(result)
}

#[cfg(test)]
pub(super) fn exited_terminals() -> io::Result<Vec<cccc_runtime::SessionStatus>> {
    let mut result = Vec::new();
    for client in all_clients()? {
        for snapshot in client.snapshots()? {
            if snapshot
                .managed_status
                .as_ref()
                .is_some_and(|status| status.pid.is_none())
            {
                continue;
            }
            if let Some(terminal) = snapshot.terminal.filter(|terminal| !terminal.running) {
                result.push(terminal);
            }
        }
    }
    Ok(result)
}

pub(super) fn snapshot(group: &str, actor: &str) -> io::Result<Option<ActorSnapshot>> {
    if let Some(home) = super::projection::captured_home() {
        let controller = controllers().lock().map_err(poisoned)?.get(&home).cloned();
        if let Some(controller) = controller
            && let Some(member) = controller.registration(group, actor)?
        {
            if member.start_pending {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "member start is unconfirmed",
                ));
            }
            return snapshot_from([member.client.clone()], group, actor);
        }
    }
    snapshot_from(all_clients()?, group, actor)
}

fn member_snapshot<'a>(
    snapshots: &'a [ActorSnapshot],
    group: &str,
    actor: &str,
) -> io::Result<Option<&'a ActorSnapshot>> {
    let mut matches = snapshots
        .iter()
        .filter(|snapshot| snapshot.actor.group_id == group && snapshot.actor.actor_id == actor);
    let Some(snapshot) = matches.next() else {
        return Ok(None);
    };
    if let Some(error) = &snapshot.observation_error {
        return Err(io::Error::other(error.clone()));
    }
    if matches.next().is_some() {
        return Err(io::Error::other(
            "member is registered with multiple session owners",
        ));
    }
    Ok(Some(snapshot))
}

fn snapshot_from(
    clients: impl IntoIterator<Item = Arc<Client>>,
    group: &str,
    actor: &str,
) -> io::Result<Option<ActorSnapshot>> {
    Ok(observe_member(clients, group, actor)?.map(|(_, snapshot)| snapshot))
}

fn observe_member(
    clients: impl IntoIterator<Item = Arc<Client>>,
    group: &str,
    actor: &str,
) -> io::Result<Option<(Arc<Client>, ActorSnapshot)>> {
    let mut found = None;
    for client in clients {
        let snapshots = client.projected_snapshots()?;
        if let Some(snapshot) = member_snapshot(&snapshots, group, actor)? {
            if found.is_some() {
                return Err(io::Error::other(
                    "member is registered with multiple session owners",
                ));
            }
            found = Some((client, snapshot.clone()));
        }
    }
    Ok(found)
}

pub(super) fn client_for(actor: &ActorRef) -> io::Result<Arc<Client>> {
    for client in all_clients()? {
        if client.projected_snapshots()?.iter().any(|snapshot| {
            snapshot.actor.group_id == actor.group_id
                && snapshot.actor.actor_id == actor.actor_id
                && snapshot.actor.actor_created_at == actor.actor_created_at
        }) {
            return Ok(client);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "member has no session owner",
    ))
}

/// The caller holds construction through the first mutation admission.
fn current_factory(controller: &Controller) -> io::Result<(Arc<Client>, bool)> {
    let home = &controller.home;
    let default_path = home.daemon_dir().join("session-owners/default.json");
    let mut owner_id: String = match cccc_core::fs::read_json(&default_path) {
        Ok(id) => id,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            cccc_core::fs::write_json(&default_path, &id)?;
            id
        }
        Err(error) => return Err(error),
    };
    let existing = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .get(&owner_id)
        .cloned();
    let available = match existing {
        Some(client) if client.current_start_factory()? => Some(client),
        Some(_) => {
            // Preserve existing members on their old code; new launches use
            // this execution source. Closed factories also need a replacement.
            owner_id = uuid::Uuid::new_v4().simple().to_string();
            cccc_core::fs::write_json(&default_path, &owner_id)?;
            None
        }
        None => None,
    };
    let created_factory = available.is_none();
    let client = match available {
        Some(client) => client,
        None => {
            let client = Arc::new(client::start(home, &owner_id)?);
            controller
                .clients
                .lock()
                .map_err(poisoned)?
                .insert(owner_id, client.clone());
            controller.changed();
            client
        }
    };
    Ok((client, created_factory))
}

fn group_terminal_registration(
    controller: &Controller,
    group: &str,
) -> io::Result<Option<GroupTerminalRegistration>> {
    Ok(controller
        .group_terminals
        .lock()
        .map_err(poisoned)?
        .get(group)
        .cloned())
}

fn remove_group_terminal(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<()> {
    let mut terminals = controller.group_terminals.lock().map_err(poisoned)?;
    if terminals.get(&held.target.group_id).is_some_and(|current| {
        current.target == held.target && Arc::ptr_eq(&current.client, &held.client)
    }) {
        terminals.remove(&held.target.group_id);
        controller.changed();
    }
    Ok(())
}

fn group_terminal_error(code: &str, message: &str) -> io::Error {
    io::Error::other(Failure::new(code, message))
}

fn group_terminal_status(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<Option<cccc_contracts::group_terminal::GroupTerminalStatus>> {
    match held
        .client
        .group_terminal_read(held.target.clone(), GroupTerminalRead::Status)
    {
        Ok(value) => serde_json::from_value(value)
            .map(Some)
            .map_err(io::Error::other),
        Err(error) if super::runtime::failure_code(&error) == Some("group_terminal_closed") => {
            if let Some(start) = held.start.as_ref() {
                match held.client.query(start)? {
                    OperationState::Pending | OperationState::Unknown => {
                        return Err(group_terminal_error(
                            "group_terminal_start_pending",
                            "The original Group terminal start remains unconfirmed.",
                        ));
                    }
                    OperationState::Finished { .. } | OperationState::NotAdmitted => {}
                }
            } else {
                remove_group_terminal(controller, held)?;
            }
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn read_group_terminal(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    read: GroupTerminalRead,
) -> io::Result<Option<serde_json::Value>> {
    let controller = for_home(home)?;
    let Some(held) = group_terminal_registration(&controller, group)? else {
        return Ok(None);
    };
    check_group_terminal_generation(&held, generation)?;
    if matches!(read, GroupTerminalRead::Status) {
        return group_terminal_status(&controller, &held)
            .map(|value| value.map(|status| serde_json::json!(status)));
    }
    held.client.group_terminal_read(held.target, read).map(Some)
}

fn check_group_terminal_generation(
    held: &GroupTerminalRegistration,
    generation: Option<&str>,
) -> io::Result<()> {
    if generation.is_some_and(|expected| expected != held.target.generation) {
        return Err(group_terminal_error(
            "group_terminal_changed",
            "The Group terminal was reopened.",
        ));
    }
    Ok(())
}

pub(super) fn group_terminal_attachment(
    home: &HomeLayout,
    group: &str,
    generation: &str,
) -> io::Result<(Arc<Client>, GroupTerminalRef)> {
    let controller = for_home(home)?;
    let held = group_terminal_registration(&controller, group)?.ok_or_else(|| {
        group_terminal_error("group_terminal_closed", "The Group terminal is closed.")
    })?;
    check_group_terminal_generation(&held, Some(generation))?;
    Ok((held.client, held.target))
}

pub(crate) fn group_terminal_groups(home: &HomeLayout) -> io::Result<Vec<String>> {
    let controller = for_home(home)?;
    let terminals = controller.group_terminals.lock().map_err(poisoned)?;
    Ok(terminals.keys().cloned().collect())
}

pub(crate) fn start_group_terminal(
    home: &HomeLayout,
    target: GroupTerminalRef,
    launch: cccc_runtime::group_terminal::GroupTerminalLaunch,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let construction = controller.construction.lock().map_err(poisoned)?;
    if let Some(previous) = group_terminal_registration(&controller, &target.group_id)? {
        let status = group_terminal_status(&controller, &previous)?;
        acknowledge_group_terminal_start(&controller, &previous)?;
        if let Some(status) = status {
            if status.running {
                return Ok(serde_json::json!(status));
            }
            change_group_terminal(&controller, &previous, GroupTerminalAction::Stop)?;
        } else {
            remove_group_terminal(&controller, &previous)?;
        }
    }
    let (client, _) = current_factory(&controller)?;
    let mut pending = None;
    let admission = client.mutate_tracked(
        Mutation::GroupTerminal {
            target: target.clone(),
            action: GroupTerminalAction::Start { launch },
        },
        |operation| {
            let held = GroupTerminalRegistration {
                client: client.clone(),
                target: target.clone(),
                start: Some(operation.clone()),
            };
            controller
                .group_terminals
                .lock()
                .map_err(poisoned)?
                .insert(target.group_id.clone(), held.clone());
            pending = Some(held);
            controller.changed();
            Ok(())
        },
    );
    if let Err(error) = &admission
        && super::runtime::failure_code(error).is_some()
        && let Some(held) = pending.as_ref()
    {
        remove_group_terminal(&controller, held)?;
    }
    let operation = admission?;
    drop(construction);
    let result = client.wait(&operation, Duration::from_secs(60))?;
    if let Some(held) = controller
        .group_terminals
        .lock()
        .map_err(poisoned)?
        .get_mut(&target.group_id)
        .filter(|held| held.start.as_ref() == Some(&operation))
    {
        held.start = None;
    }
    let _ = client.acknowledge(&operation);
    retire_unused_factories(&controller);
    Ok(result)
}

fn acknowledge_group_terminal_start(
    controller: &Controller,
    held: &GroupTerminalRegistration,
) -> io::Result<()> {
    if let Some(operation) = held.start.as_ref()
        && matches!(
            held.client.query(operation)?,
            OperationState::Finished { .. }
        )
    {
        held.client.acknowledge(operation)?;
        if let Some(current) = controller
            .group_terminals
            .lock()
            .map_err(poisoned)?
            .get_mut(&held.target.group_id)
            .filter(|current| current.start.as_ref() == Some(operation))
        {
            current.start = None;
        }
    }
    Ok(())
}

pub(crate) fn perform_group_terminal(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    action: GroupTerminalAction,
) -> io::Result<Option<serde_json::Value>> {
    let controller = for_home(home)?;
    let Some(held) = group_terminal_registration(&controller, group)? else {
        return Ok(None);
    };
    check_group_terminal_generation(&held, generation)?;
    change_group_terminal(&controller, &held, action).map(Some)
}

fn change_group_terminal(
    controller: &Controller,
    held: &GroupTerminalRegistration,
    action: GroupTerminalAction,
) -> io::Result<serde_json::Value> {
    let stopping = matches!(action, GroupTerminalAction::Stop);
    let operation = held.client.mutate(Mutation::GroupTerminal {
        target: held.target.clone(),
        action,
    })?;
    let result = held.client.wait(&operation, Duration::from_secs(60));
    if result
        .as_ref()
        .err()
        .is_none_or(|error| super::runtime::failure_code(error).is_some())
    {
        let _ = held.client.acknowledge(&operation);
    }
    if stopping && result.is_ok() {
        acknowledge_group_terminal_start(controller, held)?;
        remove_group_terminal(controller, held)?;
        retire_unused_factory(controller, &held.client);
    }
    result
}

pub(super) fn start(
    home: &HomeLayout,
    actor: ActorRef,
    launch: PreparedLaunch,
) -> io::Result<ActorSnapshot> {
    start_with_wait(home, actor, launch, |client, operation| {
        client.wait(operation, Duration::from_secs(60))
    })
}

fn start_with_wait(
    home: &HomeLayout,
    actor: ActorRef,
    launch: PreparedLaunch,
    wait: impl FnOnce(&Client, &OperationId) -> io::Result<serde_json::Value>,
) -> io::Result<ActorSnapshot> {
    let controller = for_home(home)?;
    let _construction = controller.construction.lock().map_err(poisoned)?;
    resolve_start(&controller, &actor)?;
    // Changing the default owner cannot authorize replacing old resources.
    // Their registration must first be removed by a confirmed native Stop.
    if snapshot_from(
        clients_for_observation(home)?,
        &actor.group_id,
        &actor.actor_id,
    )?
    .is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "member is still registered; confirm its stop before starting it again",
        ));
    }
    let (client, created_factory) = current_factory(&controller)?;
    // Publish and reserve its first Start before another constructor can make
    // this factory non-default and retire it as empty. Only admission is under
    // this lock; provider initialization still waits outside it.
    let mut tracked = None;
    let waiter = Arc::new(StartWaiter::default());
    let admission = client.mutate_tracked(
        Mutation::Start {
            actor: actor.clone(),
            launch: Box::new(launch),
        },
        |operation| {
            tracked = Some(controller.remember_start(
                &client,
                &actor,
                operation,
                Arc::downgrade(&waiter),
            )?);
            Ok(())
        },
    );
    if let Err(error) = &admission
        && error.get_ref().is_some_and(|cause| cause.is::<Failure>())
        && let Some(registration) = &tracked
    {
        replace_start(&controller, registration, None)?;
    }
    let operation = admission?;
    drop(_construction);
    let result = wait(&client, &operation);
    if let Some(registration) = &tracked {
        if let Ok(value) = &result {
            let snapshot: ActorSnapshot =
                serde_json::from_value(value.clone()).map_err(io::Error::other)?;
            if same_member(&snapshot.actor, &actor) {
                replace_start(&controller, registration, Some(snapshot.actor))?;
            }
            client.acknowledge(&operation)?;
        } else {
            // An execution error can leave an occupied reservation. Resolve
            // what the original owner can prove without replaying the Start.
            drop(waiter);
            let _ = settle_start(&controller, registration);
        }
    }
    let mut snapshot: ActorSnapshot = serde_json::from_value(result?).map_err(io::Error::other)?;
    if let Some(terminal) = &mut snapshot.terminal {
        terminal.launch = snapshot.terminal_launch;
    }
    // A new factory is ready. Failure to retire an old one must not undo Start.
    if created_factory {
        retire_unused_factories(&controller);
    } else {
        retire_unused_factory(&controller, &client);
    }
    Ok(snapshot)
}

fn same_member(first: &ActorRef, second: &ActorRef) -> bool {
    first.group_id == second.group_id
        && first.actor_id == second.actor_id
        && first.actor_created_at == second.actor_created_at
}

fn replace_start(
    controller: &Controller,
    previous: &Arc<MemberRegistration>,
    actor: Option<ActorRef>,
) -> io::Result<()> {
    let mut members = controller.members.lock().map_err(poisoned)?;
    let key = member_key(&previous.actor);
    if members
        .get(&key)
        .is_some_and(|current| Arc::ptr_eq(current, previous))
    {
        let stopped = previous
            .waiter
            .upgrade()
            .is_some_and(|w| w.stopped.load(Ordering::Acquire));
        if let Some(actor) = actor.filter(|_| !stopped) {
            members.insert(
                key,
                Arc::new(MemberRegistration {
                    client: previous.client.clone(),
                    rules_told: AtomicU64::new(previous.rules_told.load(Ordering::Acquire)),
                    actor,
                    start: previous.start.clone(),
                    start_pending: false,
                    waiter: Weak::new(),
                    terminal_exited: AtomicBool::new(false),
                    confirmed_exit: Default::default(),
                }),
            );
        } else {
            members.remove(&key);
        }
        controller.changed();
    }
    Ok(())
}

fn resolve_start(controller: &Controller, actor: &ActorRef) -> io::Result<()> {
    if let Some(registration) = controller.registration(&actor.group_id, &actor.actor_id)?
        && registration.start_pending
    {
        if registration.waiter.upgrade().is_some() {
            return Err(unresolved_start());
        }
        registration.client.take_control()?;
        settle_start(controller, &registration)?;
    }
    Ok(())
}

fn unresolved_start() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "previous member start is unconfirmed",
    )
}

fn settle_start(controller: &Controller, registration: &Arc<MemberRegistration>) -> io::Result<()> {
    let Some(operation) = registration.pending_start() else {
        return Ok(());
    };
    let client = &registration.client;
    // Acknowledging a finished operation removes the result from the owner.
    // Recovery can take over only when the original caller has left.
    if registration.waiter.upgrade().is_some() {
        return Err(unresolved_start());
    }
    let (resolved, finished) = match client.query(operation)? {
        OperationState::NotAdmitted => (None, false),
        OperationState::Finished { .. } => {
            let actor = &registration.actor;
            let observed = client.snapshots()?.into_iter().find(|snapshot| {
                snapshot.actor.group_id == actor.group_id
                    && snapshot.actor.actor_id == actor.actor_id
            });
            match observed {
                Some(snapshot) if same_member(&snapshot.actor, actor) => {
                    (Some(snapshot.actor), true)
                }
                None => (None, true),
                _ => return Err(unresolved_start()),
            }
        }
        OperationState::Pending | OperationState::Unknown => return Err(unresolved_start()),
    };
    let released = resolved.is_none();
    replace_start(controller, registration, resolved)?;
    if finished {
        match client.acknowledge(operation) {
            Ok(()) if released => retire_unused_factory(controller, client),
            Ok(()) => {}
            Err(error) => {
                tracing::debug!(%error, "completed member start acknowledgement is pending")
            }
        }
    }
    Ok(())
}

pub(crate) struct OwnedTarget {
    controller: Arc<Controller>,
    registration: Arc<MemberRegistration>,
    snapshot: ActorSnapshot,
    observed: Vec<ActorSnapshot>,
}

impl OwnedTarget {
    pub(crate) fn observe<T>(&self, read: impl FnOnce() -> T) -> T {
        super::projection::captured(
            self.controller.home.root(),
            Arc::new(BTreeMap::from([(
                self.registration.client.address.instance.clone(),
                Ok(vec![self.snapshot.clone()]),
            )])),
            read,
        )
    }

    fn require_registration(&self) -> io::Result<()> {
        let actor = &self.snapshot.actor;
        let registration = self
            .controller
            .registration(&actor.group_id, &actor.actor_id)?;
        if for_home(&self.controller.home)
            .is_ok_and(|current| Arc::ptr_eq(&current, &self.controller))
            && registration.is_some_and(|entry| Arc::ptr_eq(&entry, &self.registration))
        {
            return Ok(());
        }
        Err(io::Error::other(
            "member registration changed before the operation",
        ))
    }

    pub(crate) fn stop(&self) -> io::Result<Option<cccc_runtime::SessionStatus>> {
        let actor = &self.snapshot.actor;
        self.require_registration()?;
        let client = &self.registration.client;
        let operation = client.mutate(Mutation::Stop {
            actor: actor.clone(),
        })?;
        client.wait(&operation, Duration::from_secs(60))?;
        self.controller.confirm_stop(&self.registration)?;
        if let Err(error) = client.acknowledge(&operation) {
            tracing::debug!(kind = ?error.kind(), "confirmed member stop acknowledgement is pending");
        } else {
            retire_unused_factory(&self.controller, client);
        }
        Ok(self.snapshot.terminal.clone().map(|mut status| {
            status.running = false;
            status
        }))
    }

    pub(crate) fn member_running(
        &self,
        group_id: &str,
        actor: &cccc_contracts::Actor,
    ) -> Option<bool> {
        let Some(entry) = self.controller.registration(group_id, &actor.id).ok()? else {
            return Some(false);
        };
        if entry.start_pending || entry.actor.actor_created_at != actor.created_at {
            return None;
        }
        if entry.terminal_exited.load(Ordering::Acquire) {
            return Some(false);
        }
        if !Arc::ptr_eq(&entry.client, &self.registration.client) {
            return None;
        }
        let snapshot = self.observed.iter().find(|observed| {
            same_member(&observed.actor, &entry.actor) && observed.observation_error.is_none()
        })?;
        use crate::ops::actor_runtime::OwnerState;
        match snapshot.owner.as_ref().map(|owner| owner.state) {
            Some(OwnerState::Running) if !snapshot.provider_exited => Some(true),
            Some(OwnerState::Exited) if entry.actor.generation.is_some() => {
                (snapshot.actor == entry.actor).then_some(false)
            }
            None if snapshot
                .terminal
                .as_ref()
                .is_some_and(|terminal| terminal.running) =>
            {
                Some(true)
            }
            _ => None,
        }
    }
}

pub(super) fn running_target(
    home: &HomeLayout,
    group_id: &str,
    actor: &cccc_contracts::Actor,
) -> io::Result<Option<OwnedTarget>> {
    let controller = for_home(home)?;
    let Some(entry) = controller.registration(group_id, &actor.id)? else {
        return Ok(None);
    };
    let replaced = || {
        io::Error::other(Failure::new(
            "actor_replaced",
            "member creation identity changed",
        ))
    };
    if entry.actor.actor_created_at != actor.created_at {
        return Err(replaced());
    }
    if entry.start_pending {
        return Ok(None);
    }
    let observed = entry.client.projected_snapshots()?;
    let Some(snapshot) = member_snapshot(&observed, group_id, &actor.id)?.cloned() else {
        return Ok(None);
    };
    if !same_member(&entry.actor, &snapshot.actor) {
        return Err(replaced());
    }
    if snapshot.actor.generation.is_none()
        || !running(&snapshot)
        || snapshot.owner.as_ref().is_none_or(|owner| {
            owner.state != crate::ops::actor_runtime::OwnerState::Running
                || !entry.client.supports_target(owner)
        })
    {
        return Ok(None);
    }
    Ok(Some(OwnedTarget {
        controller,
        registration: entry,
        snapshot,
        observed,
    }))
}

pub(super) fn perform(actor: &ActorRef, mutation: Mutation) -> io::Result<serde_json::Value> {
    let stopping = matches!(&mutation, Mutation::Stop { .. });
    let client = client_for(actor)?;
    let stopping_registration = if stopping {
        let controllers = controllers().lock().map_err(poisoned)?;
        let mut target = None;
        for controller in controllers.values() {
            if let Some(entry) = controller.registration(&actor.group_id, &actor.actor_id)?
                && Arc::ptr_eq(&entry.client, &client)
                && same_member(&entry.actor, actor)
            {
                target = Some((controller.clone(), entry));
                break;
            }
        }
        target
    } else {
        None
    };
    let operation = client.mutate(mutation)?;
    let result = client.wait(&operation, Duration::from_secs(60));
    if result.is_ok()
        && let Some((controller, entry)) = stopping_registration
    {
        // Stop waits for an admitted launch to leave the backend. Its execution
        // receipt may still be publishing, so keep an unresolved entry for maintenance.
        let _ = settle_start(&controller, &entry);
        controller.confirm_stop(&entry)?;
    }
    if matches!(
        client.query(&operation),
        Ok(OperationState::Finished { .. })
    ) {
        client.acknowledge(&operation)?;
        if stopping {
            retire_after_acknowledgement(&client);
        }
    }
    result
}

fn pty_snapshot_matches(
    snapshot: &ActorSnapshot,
    actor_created_at: &str,
    expected: &cccc_runtime::SessionStatus,
) -> bool {
    expected.running
        && snapshot.actor.group_id == expected.group_id
        && snapshot.actor.actor_id == expected.actor_id
        && snapshot.actor.actor_created_at == actor_created_at
        && snapshot.actor.generation.as_deref() == Some(expected.started_at.as_str())
        && snapshot.terminal.as_ref().is_some_and(|terminal| {
            terminal.running
                && terminal.pid == expected.pid
                && terminal.started_at == expected.started_at
        })
}

/// What a host is given to deliver to its member. After an update the host may
/// still be an earlier version. It reads the whole request or none of it, so a
/// runtime it does not know would lose the delivery: leave out the other
/// members, which it does not use, and name the runtime this member runs, not
/// one saved since for its next start.
fn readable_by_host(
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
    structured: Option<&serde_json::Value>,
) -> (cccc_core::GroupDoc, cccc_contracts::Actor) {
    let mut group = group.clone();
    group.actors.clear();
    let mut actor = actor.clone();
    if let Some(runtime) =
        structured.and_then(|state| serde_json::from_value(state.get("runtime")?.clone()).ok())
    {
        actor.runtime = runtime;
    }
    (group, actor)
}

// Only the daemon sees committed brief changes. Include the pointer in the
// existing input and digest, so a retained, older owner can carry it too.
fn try_delivery_line(mutation: &mut Mutation, line: &str, limit: usize) -> bool {
    let Mutation::Submit { text, .. } = mutation else {
        return false;
    };
    let original = text.len();
    text.push_str("\n\n");
    text.push_str(line);
    // Reserve the JSON envelope (op, two u64s and mutation) and final newline.
    // The digest is fixed-width. Only a pending change pays this size check.
    let fits = serde_json::to_vec(&*mutation).is_ok_and(|frame| frame.len() + 128 <= limit);
    if let Mutation::Submit { text, source, .. } = mutation {
        if fits {
            source.input_sha256 = format!("{:x}", Sha256::digest(text.as_bytes()));
        } else {
            text.truncate(original);
        }
    }
    fits
}

/// Admission may have added a changed-rules pointer, the preference
/// reminder or both (always in that order). Retrying any such handoff
/// must find the original submission, even if the tool process changed.
fn same_delivery_text(old: &OperationSource, source: &OperationSource, text: &str) -> bool {
    if old.actor != source.actor || old.event_ids != source.event_ids {
        return false;
    }
    if old.input_sha256 == source.input_sha256 {
        return true;
    }
    let changed = team_rules::delivery_line(&source.actor.group_id);
    let preference = team_rules::RECORD_PREFERENCE;
    [
        changed.as_str(),
        preference,
        &format!("{changed}\n\n{preference}"),
    ]
    .iter()
    .any(|suffix| {
        old.input_sha256
            == format!(
                "{:x}",
                Sha256::digest(format!("{text}\n\n{suffix}").as_bytes())
            )
    })
}

fn rules_accepted(result: &serde_json::Value) -> bool {
    use crate::ops::local_headless::BatchSubmission;
    match result["backend"].as_str() {
        Some("pty") => result["outcome"] == "accepted",
        Some("managed" | "deepseek") => matches!(
            BatchSubmission::from_owner_result(result),
            Some(BatchSubmission::Accepted(_))
        ),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn submit(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
    events: &[cccc_contracts::Event],
    text: &str,
    cancelled: &std::sync::atomic::AtomicBool,
    started: &std::sync::atomic::AtomicBool,
    target: Option<&OwnedTarget>,
    expected_pty: Option<&cccc_runtime::SessionStatus>,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let (client, snapshot) = match target {
        Some(target) => {
            if !Arc::ptr_eq(&controller, &target.controller)
                || target.snapshot.actor.group_id != group.group_id
                || target.snapshot.actor.actor_id != actor.id
                || target.snapshot.actor.actor_created_at != actor.created_at
            {
                return Err(io::Error::other(
                    "delivery target no longer matches the member",
                ));
            }
            target.require_registration()?;
            (target.registration.client.clone(), target.snapshot.clone())
        }
        None => observe_member(clients_for_observation(home)?, &group.group_id, &actor.id)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "member has no owner"))?,
    };
    if let Some(expected) = expected_pty
        && !pty_snapshot_matches(&snapshot, &actor.created_at, expected)
    {
        return Ok(serde_json::json!({
            "backend": "pty",
            "outcome": "not_written",
            "reason": cccc_runtime::PtyHandoffReason::SessionChanged.to_string(),
        }));
    }
    let source = OperationSource {
        actor: snapshot.actor.clone(),
        event_ids: events.iter().map(|event| event.id.clone()).collect(),
        input_sha256: format!("{:x}", Sha256::digest(text.as_bytes())),
    };
    let member = controller
        .registration(&group.group_id, &actor.id)?
        .filter(|entry| {
            // A setup terminal can acquire a managed generation without another Start.
            Arc::ptr_eq(&entry.client, &client)
                && same_member(&entry.actor, &snapshot.actor)
                && (entry.actor.generation.is_none()
                    || entry.actor.generation == snapshot.actor.generation)
        });
    let same_input = |old: &OperationSource| same_delivery_text(old, &source, text);
    let mut source_key = source.clone();
    let known = {
        let deliveries = controller.deliveries.lock().map_err(poisoned)?;
        let known = deliveries
            .iter()
            .find(|(key, _)| same_input(key))
            .map(|(key, operation)| {
                source_key.clone_from(key);
                operation.clone()
            });
        if target.is_some()
            && ((known
                .as_ref()
                .is_some_and(|operation| operation.instance != client.address.instance))
                || deliveries.keys().any(|previous| {
                    previous != &source_key
                        && same_member(&previous.actor, &source.actor)
                        && previous
                            .event_ids
                            .iter()
                            .any(|id| source.event_ids.contains(id))
                }))
        {
            started.store(true, Ordering::Release);
            return Err(io::Error::other(
                "an earlier delivery attempt still owns this source",
            ));
        }
        known
    };
    let mut sent_rules = None;
    let operation = match known {
        Some(operation) => {
            started.store(true, Ordering::Release);
            operation
        }
        None => {
            let existing = if member.as_ref().is_some_and(|entry| entry.start.is_none())
                && let Some(first) = source.event_ids.first()
            {
                // After takeover only the owner still knows the exact input.
                client
                    .find_event(&group.group_id, &actor.id, &actor.created_at, first)?
                    .into_iter()
                    .filter(|fact| same_input(&fact.source))
                    .map(|fact| {
                        source_key = fact.source;
                        fact.operation
                    })
                    .collect()
            } else {
                client.find(&source)?
            };
            if existing.len() > 1 {
                return Err(io::Error::other(
                    "multiple executions match the same delivery",
                ));
            }
            if let Some(operation) = existing.into_iter().next() {
                started.store(true, Ordering::Release);
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .insert(source_key.clone(), operation.clone());
                operation
            } else {
                if snapshot
                    .terminal
                    .as_ref()
                    // Managed viewers report a zero-input result through their
                    // own submission, including its durable acknowledgement.
                    .is_some_and(|terminal| {
                        terminal.launch.is_some()
                            && terminal.running
                            && terminal.startup_input_pending
                    })
                {
                    return Ok(
                        serde_json::json!({"backend":"pty","outcome":"not_written","reason":"waiting for terminal startup input"}),
                    );
                }
                if cancelled.load(Ordering::Acquire) {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "controller is stopping before submission",
                    ));
                }
                let remind = team_rules::preference_applies(group, actor, events)
                    && snapshot
                        .actor
                        .generation
                        .as_deref()
                        .and_then(|launch| {
                            team_rules::member_mcp(home, &group.group_id, actor, launch)
                        })
                        .is_some_and(|pid| {
                            snapshot
                                .mcp
                                .as_ref()
                                .is_none_or(|mcp| match mcp.processes.as_slice() {
                                    [] => true,
                                    [process] => {
                                        process.observable
                                            && process.native.pid == pid
                                            && process.report.launch_id == mcp.binding.launch_id
                                    }
                                    _ => false,
                                })
                        });
                let (group, actor) = readable_by_host(group, actor, snapshot.structured.as_ref());
                let mut mutation = Mutation::Submit {
                    source,
                    group: Box::new(group),
                    actor: Box::new(actor),
                    events: events.to_vec(),
                    text: text.into(),
                };
                if let Some(member) = &member {
                    let generation = team_rules::generation(home, &member.actor.group_id);
                    if generation > member.rules_told.load(Ordering::Acquire)
                        && try_delivery_line(
                            &mut mutation,
                            &team_rules::delivery_line(&member.actor.group_id),
                            super::protocol::MAX_FRAME_BYTES,
                        )
                    {
                        source_key.clone_from(mutation.source().expect("delivery source"));
                        sent_rules = Some((&member.rules_told, generation));
                    }
                }
                if remind
                    && try_delivery_line(
                        &mut mutation,
                        team_rules::RECORD_PREFERENCE,
                        super::protocol::MAX_FRAME_BYTES,
                    )
                {
                    source_key.clone_from(mutation.source().expect("delivery source"));
                }
                let admitted = client.mutate_tracked(mutation, |operation| {
                    let mut deliveries = controller.deliveries.lock().map_err(poisoned)?;
                    if deliveries.len() >= 4096 {
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "controller delivery fact capacity is full",
                        ));
                    }
                    deliveries.insert(source_key.clone(), operation.clone());
                    started.store(true, Ordering::Release);
                    Ok(())
                });
                match admitted {
                    Ok(operation) => operation,
                    Err(error) => {
                        // A framed admission rejection is definitive; a broken
                        // exchange is not. Retain its pre-write operation ID.
                        if error.get_ref().is_some_and(|cause| cause.is::<Failure>()) {
                            controller
                                .deliveries
                                .lock()
                                .map_err(poisoned)?
                                .remove(&source_key);
                            started.store(false, Ordering::Release);
                        }
                        return Err(error);
                    }
                }
            }
        }
    };
    // If an earlier exchange broke, fence its old buffered stream before asking
    // whether its known sequence was ever admitted. Never submit a replacement.
    client.take_control()?;
    loop {
        match client.query(&operation)? {
            OperationState::Finished { result } => {
                let result = result.map_err(io::Error::other)?;
                if let Some((told, generation)) = sent_rules
                    && rules_accepted(&result)
                {
                    told.fetch_max(generation, Ordering::AcqRel);
                }
                let not_started = result.get("started").and_then(serde_json::Value::as_bool)
                    == Some(false)
                    && matches!(
                        result.get("outcome").and_then(serde_json::Value::as_str),
                        Some("Deferred" | "Incomplete")
                    );
                let not_written = result.get("backend").and_then(serde_json::Value::as_str)
                    == Some("pty")
                    && result.get("outcome").and_then(serde_json::Value::as_str)
                        == Some("not_written");
                if not_started || not_written {
                    for event in events {
                        use crate::ops::runtime_delivery::{
                            DeliveryOutcome, OwnerAcknowledgement, append_state_with_owner,
                        };
                        append_state_with_owner(
                            home,
                            &group.group_id,
                            &actor.id,
                            &actor.created_at,
                            &event.id,
                            match result.get("backend").and_then(serde_json::Value::as_str) {
                                Some("deepseek") => "deepseek",
                                Some("managed") => "managed_session",
                                _ => "pty",
                            },
                            DeliveryOutcome::Unsubmitted(
                                "owner operation ended before native input was written",
                            ),
                            OwnerAcknowledgement::KnownAttempt,
                        )
                        .map_err(|error| io::Error::other(error.message))?;
                    }
                }
                return Ok(result);
            }
            OperationState::NotAdmitted => {
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .remove(&source_key);
                started.store(false, Ordering::Release);
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "prior operation was terminally not admitted",
                ));
            }
            OperationState::Unknown => {
                return Err(io::Error::other(
                    "delivery outcome is unknown; input was not replayed",
                ));
            }
            OperationState::Pending => {}
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "controller stopped observing retained execution",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn find_event(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
) -> io::Result<Vec<(Arc<Client>, ExecutionFact)>> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut facts = Vec::new();
    for client in clients {
        facts.extend(
            client
                .find_event(group, actor, created, event)?
                .into_iter()
                .map(|fact| (client.clone(), fact)),
        );
    }
    Ok(facts)
}

pub(super) fn event_facts(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    allow_lookup: bool,
) -> io::Result<Vec<(Arc<Client>, ExecutionFact)>> {
    let controller = for_home(home)?;
    let known = controller
        .deliveries
        .lock()
        .map_err(poisoned)?
        .iter()
        .filter(|(source, _)| {
            source.actor.group_id == group
                && source.actor.actor_id == actor
                && source.actor.actor_created_at == created
                && source.event_ids.iter().any(|id| id == event)
        })
        .map(|(source, operation)| (source.clone(), operation.clone()))
        .collect::<Vec<_>>();
    if known.is_empty() {
        return if allow_lookup {
            find_event(home, group, actor, created, event)
        } else {
            Ok(Vec::new())
        };
    }
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    known
        .into_iter()
        .map(|(source, operation)| {
            let client = clients
                .iter()
                .find(|client| client.address.instance == operation.instance)
                .cloned()
                .ok_or_else(|| io::Error::other("known execution owner is unavailable"))?;
            let state = client.query(&operation)?;
            Ok((
                client,
                ExecutionFact {
                    source,
                    operation,
                    state,
                },
            ))
        })
        .collect()
}

pub(super) enum DeliveryLookup {
    AllOwners,
    KnownAttempt,
    RetryableSource,
}

pub(super) fn acknowledge_event(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    lookup: DeliveryLookup,
) -> io::Result<()> {
    let document = cccc_core::GroupStore::new(home.clone())?.load(group)?;
    if !document
        .actors
        .iter()
        .any(|candidate| candidate.id == actor && candidate.created_at == created)
    {
        return Ok(());
    }
    let mut facts = event_facts(
        home,
        group,
        actor,
        created,
        event,
        matches!(lookup, DeliveryLookup::AllOwners),
    )?;
    if facts.is_empty() && matches!(lookup, DeliveryLookup::RetryableSource) {
        // The durable receipt already proves no native input. Reclaim a retained
        // fact on the next target in case it would otherwise match this retry.
        // A different owner cannot match the new target's execution source.
        let controller = for_home(home)?;
        if let Some(entry) = controller.registration(group, actor)?
            && !entry.start_pending
            && entry.actor.actor_created_at == created
        {
            let client = &entry.client;
            facts.extend(
                client
                    .find_event(group, actor, created, event)?
                    .into_iter()
                    .map(|fact| (client.clone(), fact)),
            );
        } else {
            facts = find_event(home, group, actor, created, event)?;
        }
    }
    for (client, fact) in facts {
        if matches!(fact.state, OperationState::Pending) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "the original delivery attempt is still executing",
            ));
        }
        if !matches!(fact.state, OperationState::Finished { .. }) {
            continue;
        }
        let settled = fact.source.event_ids.iter().all(|id| {
            cccc_core::inbox::delivery_states(home, &document, &[actor.into()], id).is_ok_and(
                |states| {
                    states.get(actor).is_some_and(|(state, _)| {
                        matches!(
                            state.as_str(),
                            "accepted" | "failed" | "withdrawn" | "ambiguous"
                        )
                    })
                },
            )
        });
        if settled {
            client.acknowledge(&fact.operation)?;
            for controller in controllers().lock().map_err(poisoned)?.values() {
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .retain(|_, operation| operation != &fact.operation);
            }
            retire_after_acknowledgement(&client);
        }
    }
    Ok(())
}

pub(super) fn finish(
    home: &HomeLayout,
    mode: ShutdownMode,
    request_id: String,
) -> io::Result<ShutdownReport> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut held = BTreeSet::new();
    let mut report = finish_clients(clients, mode, request_id, &mut held)?;
    if mode == ShutdownMode::PreserveAgents {
        let remote = super::remote::read(
            home,
            std::time::Instant::now() + Duration::from_secs(5),
            &held,
        )?;
        if !remote.refusals.is_empty() {
            return Err(io::Error::other(
                "saved remote member resources could not be confirmed",
            ));
        }
        report.unconfirmed.extend(remote.active);
    }
    // Do not remove on failure before collecting the report; a failed Stop
    // still owns resources and must remain discoverable to an offline Stop.
    controllers().lock().map_err(poisoned)?.remove(home.root());
    Ok(report)
}

struct RetirementCheck {
    client: Arc<Client>,
    before: io::Result<OwnerSnapshot>,
    error: io::Error,
    stop_admitted: bool,
}

fn finish_clients(
    clients: Vec<Arc<Client>>,
    mode: ShutdownMode,
    request_id: String,
    held: &mut BTreeSet<super::remote::MemberKey>,
) -> io::Result<ShutdownReport> {
    let mut report = ShutdownReport::new(std::process::id(), request_id, mode);
    // Allow up to one owner's StopAll cleanup window for these checks together.
    // The ordinary stop and query paths keep their existing waits.
    let retirement_deadline = Instant::now() + Duration::from_secs(10);
    let mut retirements = Vec::new();
    let mut first_error = None;
    for client in clients {
        let result = (|| -> io::Result<()> {
            match mode {
                ShutdownMode::PreserveAgents => {
                    client.release()?;
                    // Verify after releasing control; the returned identities are
                    // observation at this point, not a promise of future liveness.
                    let observed = client.owner_snapshot()?;
                    for snapshot in observed.actors {
                        // A local launch overrides its next-start Runtime settings.
                        // Collect only typed member processes: a leftover browser
                        // page cannot hide the member's current remote work.
                        held.insert((
                            snapshot.actor.group_id.clone(),
                            snapshot.actor.actor_id.clone(),
                            snapshot.actor.actor_created_at.clone(),
                        ));
                        if super::preservation::positively_exited(&snapshot) {
                            continue;
                        }
                        if running(&snapshot) {
                            report
                                .retained
                                .push(identity(&snapshot.actor, &client.address.owner_id));
                        } else {
                            report
                                .unconfirmed
                                .push(identity(&snapshot.actor, &client.address.owner_id));
                        }
                    }
                    for browser in observed.browsers {
                        match browser.resource.state {
                            super::browser::BrowserResourceState::Ready => {
                                report.retained.extend(browser.identities())
                            }
                            super::browser::BrowserResourceState::Exited => {}
                            _ => report.unconfirmed.extend(browser.identities()),
                        }
                    }
                    for terminal in observed.group_terminals.into_iter().flatten() {
                        let identity = terminal.target.identity(&client.address.owner_id);
                        match terminal.state {
                            GroupTerminalState::Running => {
                                report.retained_group_terminals.push(identity)
                            }
                            GroupTerminalState::Exited => {}
                            GroupTerminalState::Starting | GroupTerminalState::Unconfirmed => {
                                report.unconfirmed_group_terminals.push(identity);
                            }
                        }
                    }
                }
                ShutdownMode::Stop => {
                    // A failed observation must not prevent the explicit stop.
                    let before = client.owner_snapshot();
                    let operation = match client.mutate(Mutation::StopAll) {
                        Ok(operation) => operation,
                        Err(error) if client.can_check_retirement(&error) => {
                            retirements.push(RetirementCheck {
                                client: client.clone(),
                                before,
                                error,
                                stop_admitted: false,
                            });
                            return Ok(());
                        }
                        Err(error) => return Err(error),
                    };
                    match client.wait(&operation, Duration::from_secs(60)) {
                        Ok(result) => {
                            let stopped: Vec<ActorRef> = serde_json::from_value(
                                result
                                    .get("stopped")
                                    .cloned()
                                    .ok_or_else(|| io::Error::other("missing stopped set"))?,
                            )
                            .map_err(io::Error::other)?;
                            let unconfirmed: Vec<ActorRef> = serde_json::from_value(
                                result
                                    .get("unconfirmed")
                                    .cloned()
                                    .ok_or_else(|| io::Error::other("missing unconfirmed set"))?,
                            )
                            .map_err(io::Error::other)?;
                            report.confirmed_stopped.extend(
                                stopped
                                    .iter()
                                    .map(|actor| identity(actor, &client.address.owner_id)),
                            );
                            report.unconfirmed.extend(
                                unconfirmed
                                    .iter()
                                    .map(|actor| identity(actor, &client.address.owner_id)),
                            );
                            if result
                                .get("browsers_stopped")
                                .and_then(serde_json::Value::as_bool)
                                == Some(false)
                            {
                                return Err(io::Error::other(
                                    "browser resources remain unconfirmed; the owner retains their handles",
                                ));
                            }
                            if client.address.contract >= 3
                                && result
                                    .get("chet_stopped")
                                    .and_then(serde_json::Value::as_bool)
                                    != Some(true)
                            {
                                return Err(io::Error::other("Chet shutdown is unconfirmed"));
                            }
                            if client.address.contract >= 2 {
                                let terminals: super::group_terminals::StoppedGroupTerminals =
                                    serde_json::from_value(
                                        result.get("group_terminals").cloned().ok_or_else(
                                            || {
                                                io::Error::other(
                                                    "missing Group terminal stop result",
                                                )
                                            },
                                        )?,
                                    )
                                    .map_err(io::Error::other)?;
                                report.stopped_group_terminals.extend(
                                    terminals
                                        .stopped
                                        .iter()
                                        .map(|target| target.identity(&client.address.owner_id)),
                                );
                                report.unconfirmed_group_terminals.extend(
                                    terminals
                                        .unconfirmed
                                        .iter()
                                        .map(|target| target.identity(&client.address.owner_id)),
                                );
                            }
                            if let Err(error) = client.acknowledge(&operation) {
                                tracing::debug!(pid = client.address.pid, kind = ?error.kind(), "stopped owner result acknowledgement is pending");
                            }
                            if unconfirmed.is_empty()
                                && !report
                                    .unconfirmed_group_terminals
                                    .iter()
                                    .any(|target| target.owner_id == client.address.owner_id)
                                && let Err(error) = client.retire()
                            {
                                tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "members stopped; empty owner retirement is pending");
                            }
                        }
                        Err(error) if client.can_check_retirement(&error) => {
                            retirements.push(RetirementCheck {
                                client: client.clone(),
                                before,
                                error,
                                stop_admitted: true,
                            });
                        }
                        Err(error) => record_unconfirmed_stop(&mut report, &client, before, error)?,
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "owner cleanup incomplete; continuing with other owners");
            first_error.get_or_insert(error);
        }
    }
    // Try each owner's normal stop before waiting on another stop to retire it.
    for RetirementCheck {
        client,
        before,
        error,
        stop_admitted,
    } in retirements
    {
        if client.confirm_retirement(retirement_deadline) {
            record_retired_owner(&mut report, &client, before);
            continue;
        }
        let result = if stop_admitted {
            record_unconfirmed_stop(&mut report, &client, before, error)
        } else {
            Err(error)
        };
        if let Err(error) = result {
            tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "owner cleanup remains unconfirmed after checking retirement");
            first_error.get_or_insert(error);
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(report)
}

fn record_unconfirmed_stop(
    report: &mut ShutdownReport,
    client: &Client,
    before: io::Result<OwnerSnapshot>,
    error: io::Error,
) -> io::Result<()> {
    let Ok(before) = before else {
        return Err(error);
    };
    // An empty result cannot describe a failed stop of a login-only browser.
    if matches!(before.chet, Some(ChetState::Starting | ChetState::Held))
        || (before.actors.is_empty()
            && before.browsers.is_empty()
            && before.group_terminals.as_ref().is_none_or(Vec::is_empty))
        || before.browsers.iter().any(|browser| {
            browser.resource.state != super::browser::BrowserResourceState::Exited
                && browser.identities().next().is_none()
        })
    {
        return Err(error);
    }
    report.unconfirmed.extend(observed_members(&before, client));
    report
        .unconfirmed_group_terminals
        .extend(observed_group_terminals(&before, client));
    Ok(())
}

fn record_retired_owner(
    report: &mut ShutdownReport,
    client: &Client,
    before: io::Result<OwnerSnapshot>,
) {
    tracing::info!(
        pid = client.address.pid,
        member_snapshot_available = before.is_ok(),
        "session owner retired during stop"
    );
    if let Ok(before) = before {
        report
            .confirmed_stopped
            .extend(observed_members(&before, client));
        report
            .stopped_group_terminals
            .extend(observed_group_terminals(&before, client));
    }
}

fn observed_group_terminals<'a>(
    snapshot: &'a OwnerSnapshot,
    client: &'a Client,
) -> impl Iterator<Item = super::GroupTerminalIdentity> + 'a {
    snapshot
        .group_terminals
        .iter()
        .flatten()
        .map(|terminal| terminal.target.identity(&client.address.owner_id))
}

fn observed_members<'a>(
    snapshot: &'a OwnerSnapshot,
    client: &'a Client,
) -> impl Iterator<Item = AgentIdentity> + 'a {
    snapshot
        .actors
        .iter()
        .map(|member| identity(&member.actor, &client.address.owner_id))
        .chain(
            snapshot
                .browsers
                .iter()
                .flat_map(|browser| browser.identities()),
        )
}

pub(super) fn stop_offline(home: &HomeLayout) -> anyhow::Result<Option<ShutdownReport>> {
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "daemon still owns its home; cannot stop retained agents offline",
            )
        })?;
    // An ordinary stop withdraws an earlier Keep even when it fails, so that
    // receipt no longer hands its agents to an update.
    super::receipt::clear_shutdown_report(home)?;
    let (clients, discovery_error) = discover_all(home)?;
    // A holder can own a login window with no member in the shutdown report.
    if clients.is_empty() && discovery_error.is_none() {
        return Ok(None);
    }
    let stopped = finish_clients(
        clients.into_values().collect(),
        ShutdownMode::Stop,
        uuid::Uuid::new_v4().simple().to_string(),
        &mut BTreeSet::new(),
    );
    if let Some(error) = discovery_error {
        return Err(error.into());
    }
    let report = stopped?;
    super::receipt::write_shutdown_report(home, &report)?;
    Ok(Some(report))
}

fn discover(home: &HomeLayout) -> io::Result<BTreeMap<String, Arc<Client>>> {
    let (clients, error) = discover_all(home)?;
    match error {
        Some(error) => Err(error),
        None => Ok(clients),
    }
}

// Discovery failures do not erase verified clients: an explicit offline Stop
// still reclaims every owner it can contact before returning an unknown result.
fn discover_all(home: &HomeLayout) -> io::Result<(OwnerClients, Option<io::Error>)> {
    let directory = home.daemon_dir().join("session-owners");
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((BTreeMap::new(), None));
        }
        Err(error) => return Err(error),
    };
    let mut clients = BTreeMap::new();
    let mut first_error = None;
    for entry in entries {
        let result = (|| -> io::Result<Option<(String, Arc<Client>)>> {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                return Ok(None);
            }
            let owner_id = entry.file_name().to_string_lossy().into_owned();
            let paths = Paths::new(home, &owner_id)?;
            // A free instance lock proves only that this owner is dead. Its guard
            // ledger is retained for the next authorized construction/recovery.
            let lock = cccc_core::fs::try_exclusive_lock(&paths.lock)?;
            if lock.is_some() {
                if paths.address.exists() {
                    let reconciled = super::recovery::reconcile(&paths);
                    if matches!(reconciled, Ok(true)) {
                        return Ok(None);
                    }
                    let pid = client::load(home, &owner_id)
                        .ok()
                        .map(|address| address.pid.to_string())
                        .unwrap_or_else(|| "unknown".into());
                    return Err(io::Error::other(format!(
                        "session owner {owner_id} (last PID {pid}) has unconfirmed old work; no members were automatically restarted; run `cccc daemon process-recovery --owner session --owner-id {owner_id} list` to review, then retry verified cleanup or explicitly accept remaining risk; address {}, ownership evidence {}",
                        paths.address.display(),
                        paths.directory.join("owned-process-groups.json").display(),
                    )));
                }
                return Ok(None);
            }
            let address = client::load(home, &owner_id)?;
            Ok(Some((owner_id, Arc::new(Client::connect(address)?))))
        })();
        match result {
            Ok(Some((id, client))) => {
                clients.insert(id, client);
            }
            Ok(None) => {}
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    Ok((clients, first_error))
}

pub(super) fn identity(actor: &ActorRef, owner_id: &str) -> AgentIdentity {
    AgentIdentity {
        group_id: actor.group_id.clone(),
        actor_id: actor.actor_id.clone(),
        actor_created_at: actor.actor_created_at.clone(),
        generation: actor.generation.clone(),
        owner_id: Some(owner_id.into()),
    }
}
pub(super) fn running(snapshot: &ActorSnapshot) -> bool {
    snapshot.observation_error.is_none()
        && !snapshot.provider_exited
        && snapshot
            .owner
            .as_ref()
            .is_some_and(|owner| owner.state == crate::ops::actor_runtime::OwnerState::Running)
}

fn terminal_exited(snapshot: &ActorSnapshot) -> bool {
    use crate::ops::actor_runtime::{OwnerIdentity, OwnerState};
    snapshot.observation_error.is_none()
        && snapshot.owner.as_ref().is_some_and(|owner| {
            matches!(owner.identity, OwnerIdentity::Pty { .. }) && owner.state == OwnerState::Exited
        })
}

pub(super) fn track_recovery(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    transport: &str,
    known_only: bool,
) -> io::Result<()> {
    let controller = for_home(home)?;
    if known_only
        && !controller
            .deliveries
            .lock()
            .map_err(poisoned)?
            .keys()
            .any(|source| {
                source.actor.group_id == group
                    && source.actor.actor_id == actor
                    && source.actor.actor_created_at == created
                    && source.event_ids.iter().any(|id| id == event)
            })
    {
        return Ok(());
    }
    let mut recoveries = controller.recoveries.lock().map_err(poisoned)?;
    if recoveries.len() >= 4096 {
        return Err(io::Error::other(
            "retained delivery recovery capacity is full",
        ));
    }
    recoveries.insert(
        (group.into(), actor.into(), created.into(), event.into()),
        (transport.into(), known_only),
    );
    Ok(())
}

pub(super) fn recovery_groups() -> Vec<String> {
    let mut groups = std::collections::BTreeSet::new();
    if let Ok(controllers) = controllers().lock() {
        for controller in controllers.values() {
            if let Ok(recoveries) = controller.recoveries.lock() {
                groups.extend(recoveries.keys().map(|(group, _, _, _)| group.clone()));
            }
        }
    }
    groups.into_iter().collect()
}

/// Whether any session owner has a delivery recovery pending for `group_id`.
/// `None` when a recovery registry cannot be read.
pub(super) fn recovery_pending(group_id: &str) -> Option<bool> {
    let controllers = controllers().lock().ok()?;
    let mut pending = false;
    for controller in controllers.values() {
        let recoveries = controller.recoveries.lock().ok()?;
        pending |= recoveries.keys().any(|(group, _, _, _)| group == group_id);
    }
    Some(pending)
}

pub(super) fn recoveries(
    home: &HomeLayout,
    group: &str,
) -> io::Result<Vec<super::DeliveryRecovery>> {
    let controller = for_home(home)?;
    Ok(controller
        .recoveries
        .lock()
        .map_err(poisoned)?
        .iter()
        .filter(|((group_id, _, _, _), _)| group_id == group)
        .map(|((_, actor, created, event), (transport, known_only))| {
            (
                actor.clone(),
                created.clone(),
                event.clone(),
                transport.clone(),
                *known_only,
            )
        })
        .collect())
}

pub(super) fn forget_recovery(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
) -> io::Result<()> {
    for_home(home)?
        .recoveries
        .lock()
        .map_err(poisoned)?
        .remove(&(group.into(), actor.into(), created.into(), event.into()));
    Ok(())
}
fn poisoned<T>(_: std::sync::PoisonError<T>) -> io::Error {
    io::Error::other("session owner controller lock poisoned")
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;

    fn test_pty(path: &std::path::Path, actor: &ActorRef) -> PreparedLaunch {
        PreparedLaunch::Pty {
            spec: cccc_runtime::LaunchSpec {
                group_id: actor.group_id.clone(),
                actor_id: actor.actor_id.clone(),
                runner: cccc_contracts::RunnerKind::Pty,
                command: crate::session_owner::idle_command(60),
                cwd: path.into(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            history: cccc_runtime::HistoryConfig {
                path: path.join("history"),
                max_bytes: 4096,
                hot_bytes: 4096,
                persist: false,
            },
            launch: cccc_runtime::ActorLaunch {
                runtime: cccc_contracts::ActorRuntime::Custom,
                submit: cccc_contracts::Actor::new(&actor.actor_id).submit,
            },
            preamble: String::new(),
        }
    }

    #[test]
    fn a_delivery_names_no_runtime_its_host_may_not_know() {
        use cccc_contracts::{Actor, ActorRuntime};

        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut group = cccc_core::GroupStore::new(home)
            .expect("store")
            .create("Kept", "topic")
            .expect("group");
        let mut kept = Actor::new("kept");
        // Saved for its next start; the running session is still Kimi.
        kept.runtime = ActorRuntime::Omp;
        let mut other = Actor::new("other");
        other.runtime = ActorRuntime::Omp;
        group.actors = vec![kept.clone(), other];
        let running = serde_json::json!({"runtime": "kimi", "running": true});

        let (sent, recipient) = readable_by_host(&group, &kept, Some(&running));
        assert_eq!(recipient.runtime, ActorRuntime::Kimi);
        assert_eq!(recipient.id, kept.id);
        assert_eq!(recipient.created_at, kept.created_at);
        assert_eq!(
            (&sent.group_id, &sent.topic),
            (&group.group_id, &group.topic)
        );
        let wire = serde_json::to_string(&(sent, recipient)).expect("wire");
        assert!(!wire.contains("omp"), "{wire}");

        // A terminal's launched runtime is already in the member it is given.
        let (_, terminal) = readable_by_host(&group, &kept, None);
        assert_eq!(terminal.runtime, kept.runtime);
    }

    #[test]
    fn a_rules_notice_needs_room_in_the_owner_request_and_a_positive_receipt() {
        use crate::ops::local_headless::BatchSubmission;
        use serde_json::json;
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = cccc_core::GroupStore::new(home)
            .expect("store")
            .create("Team", "")
            .expect("group");
        let actor = cccc_contracts::Actor::new("test");
        let mut request = Mutation::Submit {
            source: OperationSource {
                actor: ActorRef {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    actor_created_at: actor.created_at.clone(),
                    generation: Some("session".into()),
                },
                event_ids: vec!["event".into()],
                input_sha256: format!("{:x}", Sha256::digest(b"original")),
            },
            group: Box::new(group),
            actor: Box::new(actor),
            events: vec![],
            text: "original".into(),
        };
        let before = serde_json::to_vec(&request).expect("original");
        let initial = request.source().expect("source").clone();
        let line = team_rules::delivery_line(&initial.actor.group_id);
        assert!(!try_delivery_line(&mut request, &line, before.len() + 128));
        assert_eq!(serde_json::to_vec(&request).expect("unchanged"), before);
        assert!(try_delivery_line(
            &mut request,
            &line,
            super::super::protocol::MAX_FRAME_BYTES
        ));
        assert!(same_delivery_text(
            request.source().expect("source"),
            &initial,
            "original"
        ));
        assert!(try_delivery_line(
            &mut request,
            team_rules::RECORD_PREFERENCE,
            super::super::protocol::MAX_FRAME_BYTES
        ));
        assert!(same_delivery_text(
            request.source().expect("source"),
            &initial,
            "original"
        ));
        assert!(!same_delivery_text(
            request.source().expect("source"),
            &initial,
            "other"
        ));
        for outcome in [
            BatchSubmission::Deferred,
            BatchSubmission::Withheld,
            BatchSubmission::Unconfirmed,
        ] {
            assert!(!rules_accepted(&outcome.owner_result(false)));
        }
        assert!(rules_accepted(
            &BatchSubmission::Accepted(None).owner_result(true)
        ));
        assert!(rules_accepted(
            &json!({"backend":"deepseek","outcome":"Completed"})
        ));
        for outcome in ["not_written", "uncertain", "withheld"] {
            assert!(!rules_accepted(&json!({"backend":"pty","outcome":outcome})));
        }
    }

    #[test]
    fn chet_alone_is_held_work_and_an_empty_owner_is_not() {
        let observed = |chet| OwnerSnapshot {
            chet,
            actors: Vec::new(),
            browsers: Vec::new(),
            group_terminals: None,
        };
        assert!(!holds_work(&observed(None)));
        assert!(!holds_work(&observed(Some(ChetState::Empty))));
        assert!(holds_work(&observed(Some(ChetState::Starting))));
        assert!(holds_work(&observed(Some(ChetState::Held))));
    }

    #[test]
    fn a_setup_exit_and_a_later_managed_exit_share_only_the_registration() {
        use crate::ops::actor_runtime::{OwnerIdentity, OwnerState, RegisteredOwner};

        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("lock")
            .expect("fixture home exclusive");
        initialize(&home).expect("controller");
        let controller = for_home(&home).expect("fixture controller");
        let client = Arc::new(Client::disconnected(super::super::transport::Address {
            owner_id: "owner".into(),
            instance: "fixture".into(),
            contract: super::super::protocol::CONTRACT,
            pid: std::process::id(),
            socket: temp.path().join("unused.sock"),
        }));
        let mut owner: OwnerSnapshot =
            serde_json::from_str(include_str!("fixtures/contract1/snapshot.json"))
                .expect("snapshot");
        let mut snapshot = owner.actors.remove(0);
        let generation = snapshot
            .actor
            .generation
            .take()
            .expect("managed generation");
        snapshot.owner = Some(RegisteredOwner {
            identity: OwnerIdentity::Managed { generation: None },
            state: OwnerState::Holding,
        });
        snapshot.managed_status = None;
        let terminal = snapshot.terminal.as_mut().expect("terminal");
        terminal.running = false;
        terminal.exit_code = Some(0);
        let operation = OperationId {
            instance: client.address.instance.clone(),
            epoch: 1,
            sequence: 1,
        };
        let observe = |snapshot: &ActorSnapshot| {
            let mut observed = OwnerObservations::default();
            observe_exit(&mut observed, &controller, &client, snapshot).expect("observe");
            observed
        };
        let pending = controller
            .remember_start(&client, &snapshot.actor, &operation, Weak::new())
            .expect("pending setup");
        assert!(observe(&snapshot).exited_terminals[0].confirmed.is_none());
        replace_start(&controller, &pending, Some(snapshot.actor.clone())).expect("register setup");
        let setup = observe(&snapshot);
        let slot = setup.exited_terminals[0]
            .confirmed
            .as_ref()
            .expect("registered setup");
        assert!(setup.provider_exits.is_empty());

        // A detached viewer can remain after the managed status disappears,
        // including the interval before the reader confirms a provider exit.
        snapshot.actor.generation = Some(generation.clone());
        let viewer = snapshot.terminal.as_mut().expect("viewer");
        viewer.started_at = "2026-11-19T01:04:00Z".into();
        viewer.exit_code = Some(1);
        snapshot.owner.as_mut().expect("owner").identity = OwnerIdentity::Managed {
            generation: Some(generation),
        };
        assert!(observe(&snapshot).exit_group_ids().is_empty());
        snapshot.provider_exited = true;
        let exited = observe(&snapshot);
        assert!(exited.exited_terminals.is_empty());
        assert_eq!(exited.provider_exits.len(), 1);
        assert!(Arc::ptr_eq(
            slot,
            exited.provider_exits[0]
                .confirmed
                .as_ref()
                .expect("provider")
        ));
        snapshot.actor.actor_created_at.push_str("-replacement");
        assert!(observe(&snapshot).provider_exits[0].confirmed.is_none());
        controller
            .confirm_stop(&pending)
            .expect("release registration");
        finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
    }

    #[test]
    fn maintenance_leaves_a_completed_start_to_the_waiting_caller() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("lock")
            .expect("fixture home exclusive");
        initialize(&home).expect("controller");
        let controller = for_home(&home).expect("fixture controller");
        enum Reply {
            Read,
            Lost,
            Invalid,
        }
        for (index, stop, reply) in [
            (0, false, Reply::Read),
            (1, true, Reply::Read),
            (2, true, Reply::Lost),
            (3, true, Reply::Invalid),
        ] {
            let actor = ActorRef {
                group_id: format!("g_waiting_{index}"),
                actor_id: "peer".into(),
                actor_created_at: "created".into(),
                generation: None,
            };
            let route = || {
                controller
                    .registration(&actor.group_id, &actor.actor_id)
                    .expect("route")
            };
            let mut observed = None;
            let result = start_with_wait(
                &home,
                actor.clone(),
                test_pty(temp.path(), &actor),
                |client, id| {
                    let finished = client.wait(id, Duration::from_secs(10))?;
                    let live: ActorSnapshot =
                        serde_json::from_value(finished).expect("finished Start");
                    let pending = route().expect("pending registration");
                    assert_eq!(pending.pending_start(), Some(id));
                    observe_owners_for_maintenance(&home)?;
                    assert!(route().is_some_and(|r| Arc::ptr_eq(&r, &pending)));
                    assert_eq!(
                        resolve_start(&controller, &actor)
                            .expect_err("the original caller is waiting")
                            .kind(),
                        io::ErrorKind::WouldBlock
                    );
                    if stop {
                        perform(
                            &live.actor,
                            Mutation::Stop {
                                actor: live.actor.clone(),
                            },
                        )?;
                        assert!(route().is_some_and(|r| Arc::ptr_eq(&r, &pending)));
                        assert!(snapshot(&actor.group_id, &actor.actor_id)?.is_none());
                    }
                    observed = Some((pending.client.clone(), id.clone()));
                    match reply {
                        Reply::Read => client.wait(id, Duration::from_secs(1)),
                        Reply::Lost => Err(io::Error::other("fixture lost Start reply")),
                        Reply::Invalid => Ok(serde_json::json!({})),
                    }
                },
            );
            let (client, id) = observed.expect("observed Start");
            match reply {
                Reply::Read => {
                    result.expect("the original caller receives its reply");
                }
                Reply::Lost => assert!(
                    matches!(result, Err(ref error) if error.to_string() == "fixture lost Start reply")
                ),
                Reply::Invalid => {
                    // Decoding a malformed result exits before the caller can settle it.
                    assert!(result.is_err());
                    assert!(route().is_some_and(|entry| entry.pending_start() == Some(&id)));
                    assert!(matches!(
                        client.query(&id).expect("unread result"),
                        OperationState::Finished { result: Ok(_) }
                    ));
                    observe_owners_for_maintenance(&home).expect("recover abandoned Start");
                }
            }
            assert_eq!(
                client.query(&id).expect("receipt after settlement"),
                OperationState::Unknown
            );
            if stop {
                assert!(route().is_none());
            } else {
                let registered = route().expect("registered member");
                assert!(!registered.start_pending && registered.actor.generation.is_some());
                perform(
                    &registered.actor,
                    Mutation::Stop {
                        actor: registered.actor.clone(),
                    },
                )
                .expect("stop fixture");
            }
        }
        finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
    }

    #[test]
    fn uncertain_start_is_released_only_by_fenced_non_admission_or_retained_registration() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("lock")
            .expect("fixture home exclusive");
        initialize(&home).expect("controller");
        let controller = for_home(&home).expect("fixture controller");
        let (client, _) = current_factory(&controller).expect("fault fixture owner");
        let actor = ActorRef {
            group_id: "g_uncertain_start".into(),
            actor_id: "peer".into(),
            actor_created_at: "created".into(),
            generation: None,
        };
        let mutation = || Mutation::Start {
            actor: actor.clone(),
            launch: Box::new(test_pty(temp.path(), &actor)),
        };
        let route = || {
            controller
                .registration(&actor.group_id, &actor.actor_id)
                .expect("route")
        };

        let blocked = client.mutate_tracked(mutation(), |operation| {
            controller.remember_start(&client, &actor, operation, Weak::new())?;
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "fixture before writing the frame",
            ))
        });
        assert!(blocked.is_err());
        assert!(resolve_start(&controller, &actor).is_err());
        assert!(route().expect("unconfirmed reservation").start.is_some());
        client.release().expect("close first control stream");
        resolve_start(&controller, &actor).expect("prove not admitted after fencing");
        assert!(route().is_none());

        let first = client
            .mutate_tracked(mutation(), |operation| {
                controller.remember_start(&client, &actor, operation, Weak::new())?;
                Ok(())
            })
            .expect("admit Start");
        client
            .wait(&first, Duration::from_secs(10))
            .expect("owner finished despite lost controller receipt");
        let pending = route().expect("in-flight reservation");
        assert_eq!(pending.pending_start(), Some(&first));
        client
            .release()
            .expect("close control stream after admission");
        observe_owners_for_maintenance(&home)
            .expect("recover the original owner registration without another Start");
        let current = route().expect("registered member");
        assert!(current.pending_start().is_none() && current.actor.generation.is_some());
        assert_eq!(
            client.query(&first).expect("acknowledged operation"),
            OperationState::Unknown
        );
        assert!(Arc::ptr_eq(&current.client, &client));
        let Err(duplicate) = start(&home, actor.clone(), test_pty(temp.path(), &actor)) else {
            panic!("member was started twice");
        };
        assert_eq!(duplicate.kind(), io::ErrorKind::AlreadyExists);
        finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
    }

    #[test]
    fn captured_owner_observation_keeps_equal_member_keys_in_their_own_homes() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let actor = ActorRef {
            group_id: "g_shared_fixture".into(),
            actor_id: "peer".into(),
            actor_created_at: "created".into(),
            generation: None,
        };
        let run = |name| {
            let home = HomeLayout::from_path(temp.path().join(name)).expect("isolated home");
            home.initialize().expect("initialize");
            let lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
                .expect("lock")
                .expect("fixture home exclusive");
            initialize(&home).expect("controller");
            let observed =
                start(&home, actor.clone(), test_pty(home.root(), &actor)).expect("start member");
            let pid = observed.terminal.expect("PTY").pid.expect("running PID");
            (home, lock, pid)
        };
        let (first, _first_lock, first_pid) = run("first");
        let (second, _second_lock, second_pid) = run("second");
        assert_ne!(first_pid, second_pid);
        for (home, pid) in [(&first, first_pid), (&second, second_pid)] {
            let observed = observe_owners_for_maintenance(home).expect("owner observations");
            let terminal = observed.with_scope(|| {
                snapshot(&actor.group_id, &actor.actor_id)
                    .expect("member observation")
                    .expect("member")
                    .terminal
                    .expect("terminal")
            });
            assert_eq!(terminal.pid, Some(pid));
            let mut replaced = cccc_contracts::Actor::new(&actor.actor_id);
            replaced.created_at = "a-different-creation".into();
            assert!(running_target(home, &actor.group_id, &replaced).is_err());
            finish(home, ShutdownMode::Stop, "fixture-shutdown".into())
                .expect("clean fixture owner");
        }
    }

    fn with_unreachable_owner(home: &HomeLayout, check: impl FnOnce(&str)) {
        home.initialize().expect("initialize fixture home");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("check fixture lock")
            .expect("isolated home lock");
        let id = uuid::Uuid::new_v4().simple().to_string();
        let client = Arc::new(client::start(home, &id).expect("start fixture owner"));
        client.retire().expect("retire empty owner");
        let paths = Paths::new(home, &id).expect("fixture owner paths");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        // The owner removes its address before its guard releases the lock.
        while paths.address.exists()
            || cccc_core::fs::try_exclusive_lock(&paths.lock)
                .expect("check retired fixture owner lock")
                .is_none()
        {
            assert!(
                std::time::Instant::now() < deadline,
                "fixture owner must remove its address and release its lock"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        initialize(home).expect("install fixture controller");
        struct RemoveController(PathBuf);
        impl Drop for RemoveController {
            fn drop(&mut self) {
                controllers().lock().expect("registry lock").remove(&self.0);
            }
        }
        let _cleanup = RemoveController(home.root().into());
        for_home(home)
            .expect("get fixture controller")
            .clients
            .lock()
            .expect("owner registry")
            .insert(id.clone(), client);
        check(&id);
    }

    #[test]
    fn member_stop_preserves_the_group_intent_when_a_peer_is_unobservable() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("isolated home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("fixture group store");
        let mut group = store
            .create("stop with unavailable peer", "")
            .expect("group");
        group.running = true;
        group.state = cccc_contracts::GroupState::Active;
        group.actors = ["stopped", "peer"]
            .map(|id| {
                let mut actor = cccc_contracts::Actor::new(id);
                actor.runtime = cccc_contracts::ActorRuntime::Custom;
                actor.normalize_runtime_constraints();
                actor
            })
            .into();
        store
            .save(&group)
            .expect("save Group with both members enabled");

        with_unreachable_owner(&home, |_| {
            use crate::ops::actor_runtime::persist_lifecycle;
            persist_lifecycle(&home, &group, "stopped", false, None).expect("save confirmed Stop");
            let after = store.load(&group.group_id).expect("reload saved intent");
            assert!(!after.actors[0].enabled);
            assert!(after.actors[1].enabled);
            assert!(
                after.running,
                "unavailable owner is not proof that the peer stopped"
            );
            assert_eq!(after.state, group.state);
            persist_lifecycle(&home, &after, "peer", false, None).expect("save last member Stop");
            assert!(
                !store
                    .load(&group.group_id)
                    .expect("reload final intent")
                    .running
            );
        });
    }

    #[test]
    fn lifecycle_refusals_preserve_resume_state_and_pending_deliveries() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("isolated home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("fixture group store");
        let mut group = store
            .create("unavailable lifecycle preflight", "")
            .expect("group");
        group.state = cccc_contracts::GroupState::Active;
        group.running = true;
        let mut actor = cccc_contracts::Actor::new("peer");
        actor.runtime = cccc_contracts::ActorRuntime::Codex;
        actor.normalize_runtime_constraints();
        group.actors.push(actor);
        store.save(&group).expect("save Group");
        let receipts = store
            .state_dir(&group.group_id)
            .expect("group state")
            .join("runtime_sessions");
        std::fs::create_dir_all(&receipts).expect("fixture receipt directory");
        let receipt = receipts.join("peer.json");
        let original = serde_json::json!({"runtime":"codex","transport":"codex_app_server",
                                           "status":"resume_failed","resume_eligible":false});
        cccc_core::fs::write_json(&receipt, &original).expect("record resume failure");

        with_unreachable_owner(&home, |owner_id| {
            let request = |op: &str, args: serde_json::Value| {
                let request =
                    serde_json::from_value(serde_json::json!({"v":1,"op":op,"args":args}))
                        .expect("lifecycle fixture request");
                crate::dispatch::dispatch(&home, &request)
            };
            let delivery = request(
                "send",
                serde_json::json!({
                    "group_id":group.group_id,"by":"user","text":"waiting on the owner",
                    "to":["peer"],"message_mode":"send",
                }),
            );
            assert!(
                delivery.ok,
                "ledger send must succeed during the outage: {delivery:?}"
            );
            let pending = || {
                crate::ops::automation_runtime::pending_delivery_group_ids()
                    .contains(&group.group_id)
            };
            struct ClearDeliveries(String);
            impl Drop for ClearDeliveries {
                fn drop(&mut self) {
                    crate::ops::actor_delivery::shutdown_group(&self.0);
                }
            }
            let _clear_deliveries = ClearDeliveries(group.group_id.clone());
            assert!(pending(), "unavailable owner left a delivery gap");
            for op in ["actor_restart", "actor_stop", "actor_update"] {
                let mut args = serde_json::json!({
                    "group_id":group.group_id,"by":"user","actor_id":"peer"
                });
                if op == "actor_update" {
                    args["patch"] = serde_json::json!({"enabled":false});
                }
                let response = request(op, args);
                let error = response.error.expect("refused by unavailable owner");
                assert_eq!(error.code, "io_error");
                assert!(error.message.contains(owner_id));
                assert!(
                    pending(),
                    "a rejected {op} must leave pending delivery alone"
                );
                let saved: serde_json::Value =
                    cccc_core::fs::read_json(&receipt).expect("reload resume state");
                assert_eq!(
                    saved, original,
                    "a rejected {op} cannot change resume eligibility"
                );
                let persisted = store.load(&group.group_id).expect("reload Group");
                assert!(persisted.running && persisted.actors[0].enabled);
            }
        });
    }

    #[test]
    fn a_closed_empty_factory_retires_after_a_new_factory_starts() {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve isolated home");
        home.initialize().expect("initialize fixture state");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("check fixture lock")
            .expect("home lock is available");
        let old_id = uuid::Uuid::new_v4().simple().to_string();
        let old = client::start(&home, &old_id).expect("start session owner");
        let stopping = old
            .mutate(Mutation::StopAll)
            .expect("submit owner mutation");
        old.wait(&stopping, Duration::from_secs(5))
            .expect("wait for owner operation");
        assert!(
            !old.current_start_factory()
                .expect("read owner start admission")
        );
        let default_path = home.daemon_dir().join("session-owners/default.json");
        cccc_core::fs::write_json(&default_path, &old_id).expect("write recovery fixture");
        initialize(&home).expect("initialize fixture state");
        let actor = ActorRef {
            group_id: "g_fresh_owner".into(),
            actor_id: "peer".into(),
            actor_created_at: "created".into(),
            generation: None,
        };
        let result = start(&home, actor.clone(), test_pty(temp.path(), &actor));
        let new_id: String =
            cccc_core::fs::read_json(&default_path).expect("read saved owner identity");
        assert_ne!(new_id, old_id);
        let old_address = Paths::new(&home, &old_id)
            .expect("resolve old owner")
            .address;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while old_address.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !old_address.exists(),
            "a confirmed empty old factory retires"
        );
        let stopped = finish(&home, ShutdownMode::Stop, "stop-all".into())
            .expect("finish confirmed shutdown");
        assert!(
            result
                .expect("start member on fresh owner")
                .terminal
                .expect("PTY snapshot after Start")
                .running
        );
        assert_eq!(stopped.confirmed_stopped.len(), 1);
        assert!(stopped.unconfirmed.is_empty());
    }

    #[test]
    fn an_unavailable_owner_does_not_prevent_stopping_the_other_owners() {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve isolated home");
        home.initialize().expect("initialize fixture state");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("check fixture lock")
            .expect("home lock is available");
        let first = Arc::new(
            client::start(&home, &uuid::Uuid::new_v4().simple().to_string())
                .expect("start session owner"),
        );
        let second = Arc::new(
            client::start(&home, &uuid::Uuid::new_v4().simple().to_string())
                .expect("start session owner"),
        );
        first.retire().expect("retire empty owner");
        let first_path = Paths::new(&home, &first.address.owner_id).expect("resolve owner paths");
        // Discovery still treats a locked owner as live after it removes its address.
        assert!(
            first.confirm_retirement(Instant::now() + Duration::from_secs(5)),
            "the first fixture owner must finish retiring before discovery"
        );
        initialize(&home).expect("initialize fixture state");
        let controller = for_home(&home).expect("registered home controller");
        controller
            .clients
            .lock()
            .expect("fixture registry lock")
            .insert(first.address.owner_id.clone(), first.clone());
        let target = controller
            .clients
            .lock()
            .expect("fixture registry lock")
            .get(&second.address.owner_id)
            .expect("registered fixture entry")
            .clone();
        let store = cccc_core::GroupStore::new(home.clone()).expect("open isolated group store");
        let mut group = store
            .create("claim isolation", "")
            .expect("create fixture group");
        let managed = cccc_contracts::Actor::new("managed");
        let mut external = cccc_contracts::Actor::new("external");
        external.external_session_id = "user-owned-native-session".into();
        group.actors.extend([managed.clone(), external.clone()]);
        store.save(&group).expect("save fixture group");
        use crate::ops::runtime_delivery::{ClaimResult, DeliveryOutcome, append_state, claim};
        assert_eq!(
            claim(&home, &group, &managed, "new-input", "deepseek", false).expect("claim delivery"),
            ClaimResult::Claimed
        );
        // Use a completed lifecycle operation as an inert routing fixture. The
        // assertion is which owner gets queried/acknowledged, not native input.
        let completed = target
            .mutate(Mutation::StopAll)
            .expect("submit owner mutation");
        target
            .wait(&completed, Duration::from_secs(5))
            .expect("wait for owner operation");
        controller
            .deliveries
            .lock()
            .expect("fixture registry lock")
            .insert(
                OperationSource {
                    actor: ActorRef {
                        group_id: group.group_id.clone(),
                        actor_id: managed.id.clone(),
                        actor_created_at: managed.created_at.clone(),
                        generation: None,
                    },
                    event_ids: vec!["new-input".into()],
                    input_sha256: "routing-fixture".into(),
                },
                completed.clone(),
            );
        append_state(
            &home,
            &group.group_id,
            &managed.id,
            &managed.created_at,
            "new-input",
            "deepseek",
            DeliveryOutcome::Failed("definitive fixture failure"),
        )
        .expect("append delivery state");
        assert!(
            controller
                .deliveries
                .lock()
                .expect("fixture registry lock")
                .is_empty(),
            "the unrelated stale owner must not block the known owner's Ack"
        );
        assert!(matches!(
            target.query(&completed).expect("query admitted operation"),
            OperationState::Unknown
        ));
        assert_eq!(
            claim(
                &home,
                &group,
                &external,
                "native-input",
                "local_session",
                false
            )
            .expect("claim delivery"),
            ClaimResult::Claimed
        );
        append_state(
            &home,
            &group.group_id,
            &external.id,
            &external.created_at,
            "native-input",
            "local_session",
            DeliveryOutcome::Unsubmitted("native channel unavailable"),
        )
        .expect("append delivery state");
        assert_eq!(
            claim(
                &home,
                &group,
                &external,
                "native-input",
                "local_session",
                false
            )
            .expect("claim delivery"),
            ClaimResult::Claimed
        );
        controllers()
            .lock()
            .expect("fixture registry lock")
            .remove(home.root());
        // A cleanly retired owner is not a failure; restore its record so this
        // fixture stays an owner that vanished with its record intact.
        cccc_core::fs::write_json(&first_path.address, &first.address)
            .expect("restore the vanished owner's record");
        let first_lock = cccc_core::fs::try_exclusive_lock(&first_path.lock)
            .expect("check free instance lock")
            .expect("the first owner released its lock");
        let second_path = Paths::new(&home, &second.address.owner_id).expect("resolve owner paths");
        std::thread::scope(|scope| {
            let release_first = scope.spawn(move || {
                // Hold the first lock until the later owner has had its chance to stop.
                // The timeout only releases the fixture if it would otherwise hang.
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while second_path.address.exists() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let later_owner_stopped = !second_path.address.exists();
                drop(first_lock);
                later_owner_stopped
            });
            assert!(
                finish_clients(
                    vec![first, second],
                    ShutdownMode::Stop,
                    "stop-all".into(),
                    &mut BTreeSet::new(),
                )
                .is_err(),
                "the first owner's record remains unconfirmed"
            );
            assert!(
                release_first.join().expect("lock fixture"),
                "the first owner's lock held up the later stop"
            );
        });
    }

    #[test]
    fn stop_counts_an_owner_that_retired_itself_and_keeps_a_surviving_record_an_error() {
        let temp = tempfile::tempdir().expect("isolated owner directory");
        std::fs::File::create(temp.path().join("owner.lock")).expect("create original owner lock");
        let client = Arc::new(Client::disconnected(super::super::transport::Address {
            owner_id: "fixture".into(),
            instance: "fixture".into(),
            contract: super::super::protocol::CONTRACT,
            pid: std::process::id(),
            socket: temp.path().join("control.sock"),
        }));
        std::fs::write(temp.path().join("owned-process-groups.json"), b"[]")
            .expect("write empty ledger");
        let stop = |client: &Arc<Client>| {
            finish_clients(
                vec![client.clone()],
                ShutdownMode::Stop,
                "request".into(),
                &mut BTreeSet::new(),
            )
        };

        // The owner is gone and removed its own record: a confirmed stop.
        let report = stop(&client).expect("a self-retired owner is not a failure");
        assert!(report.unconfirmed.is_empty());
        assert!(
            finish_clients(
                vec![client.clone()],
                ShutdownMode::PreserveAgents,
                "preserve".into(),
                &mut BTreeSet::new(),
            )
            .is_err(),
            "retirement is not a successful handover"
        );

        // The owner is gone but left its record: unconfirmed work stays an error.
        std::fs::write(temp.path().join("address.json"), b"{}").expect("write record");
        stop(&client).expect_err("a surviving record is not a confirmed stop");
    }

    #[test]
    fn an_unreadable_retirement_lock_does_not_prevent_preservation() {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve fixture home");
        home.initialize().expect("initialize fixture state");
        let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("check fixture lock")
            .expect("home lock is available");
        let owner_id = uuid::Uuid::new_v4().simple().to_string();
        let owner = client::start(&home, &owner_id).expect("start fixture owner");
        let path = Paths::new(&home, &owner_id).expect("fixture paths").lock;
        let hidden = path.with_extension("held");
        std::fs::rename(&path, &hidden).expect("hide the owner's held lock for the connection");
        let connected = Client::connect(owner.address.clone());
        std::fs::rename(&hidden, &path).expect("restore the held lock");

        let preserved = connected.and_then(|client| {
            assert!(!client.can_check_retirement(&io::Error::from(io::ErrorKind::BrokenPipe)));
            finish_clients(
                vec![Arc::new(client)],
                ShutdownMode::PreserveAgents,
                "preserve".into(),
                &mut BTreeSet::new(),
            )
        });
        let still_live = owner.owner_snapshot();
        owner.retire().expect("clean up the live fixture owner");
        let report = preserved.expect("preservation does not need retirement evidence");
        assert_eq!(report.mode, ShutdownMode::PreserveAgents);
        assert!(report.unconfirmed.is_empty());
        still_live.expect("preservation left the fixture owner responding");
    }

    #[test]
    fn a_clean_retirement_counts_observed_browser_members_but_not_login_pages() {
        use super::super::browser::{
            BrowserActorIdentity, BrowserLaunchSpec, BrowserMode, BrowserPage, BrowserResource,
            BrowserResourceState,
        };
        use super::super::protocol::BrowserSnapshot;

        let temp = tempfile::tempdir().expect("isolated owner directory");
        let client = Client::disconnected(super::super::transport::Address {
            owner_id: "fixture".into(),
            instance: "instance".into(),
            contract: super::super::protocol::CONTRACT,
            pid: std::process::id(),
            socket: temp.path().join("control.sock"),
        });
        let before = OwnerSnapshot {
            actors: Vec::new(),
            browsers: vec![BrowserSnapshot {
                resource: BrowserResource {
                    resource_id: "resource".into(),
                    owner_id: client.address.owner_id.clone(),
                    instance: client.address.instance.clone(),
                    spec: BrowserLaunchSpec {
                        profile: temp.path().join("profile"),
                        mode: BrowserMode::Headless,
                        width: 800,
                        height: 600,
                        proxy: None,
                    },
                    connection: None,
                    state: BrowserResourceState::Ready,
                    error: None,
                    sessions: vec![
                        BrowserPage {
                            key: "member".into(),
                            actor: Some(BrowserActorIdentity {
                                group_id: "group".into(),
                                actor_id: "browser-member".into(),
                                actor_created_at: "member-created".into(),
                            }),
                            target_id: "target".into(),
                            state: serde_json::Value::Null,
                        },
                        BrowserPage {
                            key: "login".into(),
                            actor: None,
                            target_id: "login-target".into(),
                            state: serde_json::Value::Null,
                        },
                    ],
                },
                reattached: false,
            }],
            group_terminals: None,
            chet: None,
        };
        let mut report =
            ShutdownReport::new(std::process::id(), "request".into(), ShutdownMode::Stop);
        record_retired_owner(&mut report, &client, Ok(before));
        assert_eq!(
            report.confirmed_stopped,
            [AgentIdentity {
                group_id: "group".into(),
                actor_id: "browser-member".into(),
                actor_created_at: "member-created".into(),
                generation: Some("browser:resource:target".into()),
                owner_id: Some("fixture".into()),
            }]
        );
    }
}
