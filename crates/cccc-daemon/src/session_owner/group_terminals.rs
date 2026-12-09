use super::protocol::{
    Failure, GroupTerminalAction, GroupTerminalRead, GroupTerminalRef, GroupTerminalSnapshot,
    GroupTerminalState,
};
use super::receipt::GroupTerminalIdentity;
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use cccc_runtime::group_terminal::{
    self, GroupTerminalAgent, GroupTerminalAuthority, GroupTerminalControl, GroupTerminalLaunch,
};
use cccc_runtime::{RuntimeError, TerminalAttachment};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{
    Condvar, Mutex, MutexGuard,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

#[derive(Default)]
pub(super) struct GroupTerminals {
    requested_epoch: AtomicU64,
    controller: Mutex<u64>,
    entries: Mutex<BTreeMap<String, Registered>>,
    changed: Condvar,
}

#[derive(Clone)]
struct Registered {
    target: GroupTerminalRef,
    phase: Phase,
    draining: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Live,
    Stopping,
    Unconfirmed,
}

struct TerminalTransition<'a> {
    terminals: &'a GroupTerminals,
    target: &'a GroupTerminalRef,
}

impl Drop for TerminalTransition<'_> {
    fn drop(&mut self) {
        if let Ok(mut entries) = self.terminals.entries.lock()
            && let Some(entry) = entries.get_mut(&self.target.group_id)
            && entry.target == *self.target
            && matches!(entry.phase, Phase::Starting | Phase::Stopping)
        {
            // A task that unwinds must leave a visible and stoppable record.
            entry.phase = Phase::Unconfirmed;
            self.terminals.changed.notify_all();
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct StoppedGroupTerminals {
    pub stopped: Vec<GroupTerminalRef>,
    pub unconfirmed: Vec<GroupTerminalRef>,
}

impl GroupTerminalRef {
    pub(super) fn identity(&self, owner_id: &str) -> GroupTerminalIdentity {
        GroupTerminalIdentity {
            group_id: self.group_id.clone(),
            generation: self.generation.clone(),
            owner_id: owner_id.into(),
        }
    }
}

impl GroupTerminals {
    /// Called under the owner admission lock. Runtime work happens separately.
    pub(super) fn request_epoch(&self, epoch: u64) {
        self.requested_epoch.store(epoch, Ordering::Release);
    }

    pub(super) fn acquire(&self, epoch: u64) -> Result<(), Failure> {
        let mut current = self.controller.lock().map_err(poisoned)?;
        if self.requested_epoch.load(Ordering::Acquire) != epoch {
            return Err(stale_epoch());
        }
        if *current != 0 {
            self.revoke()?;
        }
        *current = epoch;
        Ok(())
    }

    pub(super) fn release(&self, epoch: u64) -> Result<(), Failure> {
        let mut current = self.controller.lock().map_err(poisoned)?;
        if *current == epoch {
            self.revoke()?;
            *current = 0;
        }
        Ok(())
    }

    fn revoke(&self) -> Result<(), Failure> {
        let live = {
            let mut entries = self.entries.lock().map_err(poisoned)?;
            entries
                .values_mut()
                .filter(|entry| entry.phase == Phase::Live)
                .map(|entry| {
                    entry.draining = true;
                    entry.target.clone()
                })
                .collect::<Vec<_>>()
        };
        for target in live {
            let error = group_terminal::revoke_controller(&target.group_id, &target.generation);
            if let Err(error) = error
                && !matches!(
                    error,
                    RuntimeError::NotRunning(..) | RuntimeError::NotFound(..)
                )
            {
                if let Some(entry) = self
                    .entries
                    .lock()
                    .map_err(poisoned)?
                    .get_mut(&target.group_id)
                    .filter(|entry| entry.target == target && entry.phase == Phase::Live)
                {
                    // This shell can only be stopped until its state is confirmed.
                    // The owner can still take control of its other resources.
                    entry.phase = Phase::Unconfirmed;
                }
                tracing::warn!(group_id = %target.group_id, %error, "could not revoke Group terminal access");
            }
        }
        Ok(())
    }

    fn authorize(&self, epoch: u64) -> Result<MutexGuard<'_, u64>, Failure> {
        let current = self.controller.lock().map_err(poisoned)?;
        if epoch == 0 || epoch != *current || epoch != self.requested_epoch.load(Ordering::Acquire)
        {
            return Err(stale_epoch());
        }
        Ok(current)
    }

    pub(super) fn reserve_start(&self, target: &GroupTerminalRef) -> Result<(), Failure> {
        if !super::group_terminal_preservation_supported() {
            return Err(Failure::new(
                "group_terminal_preservation_unsupported",
                "This owner does not hold Group terminals on this platform.",
            ));
        }
        let mut entries = self.entries.lock().map_err(poisoned)?;
        let slot = entries.entry(target.group_id.clone());
        if let std::collections::btree_map::Entry::Vacant(slot) = slot {
            slot.insert(Registered {
                target: target.clone(),
                phase: Phase::Starting,
                draining: false,
            });
            Ok(())
        } else {
            Err(Failure::new(
                "group_terminal_start_pending",
                "This Group already has a terminal registered with the owner.",
            ))
        }
    }

    fn entry(&self, target: &GroupTerminalRef) -> Result<Registered, Failure> {
        let entries = self.entries.lock().map_err(poisoned)?;
        let entry = entries.get(&target.group_id).ok_or_else(|| {
            Failure::new("group_terminal_closed", "The Group terminal is closed.")
        })?;
        if entry.target != *target {
            return Err(changed());
        }
        Ok(entry.clone())
    }

    fn ready(&self, target: &GroupTerminalRef) -> Result<Registered, Failure> {
        let entry = self.entry(target)?;
        match entry.phase {
            Phase::Live => Ok(entry),
            Phase::Starting => Err(Failure::new(
                "group_terminal_start_pending",
                "This Group terminal is still starting. Check its status before trying again.",
            )),
            Phase::Stopping | Phase::Unconfirmed => Err(Failure::new(
                "group_terminal_unconfirmed",
                "The Group terminal's process state cannot yet be confirmed.",
            )),
        }
    }

    fn ready_for_input(&self, target: &GroupTerminalRef) -> Result<(), Failure> {
        let entry = self.ready(target)?;
        if entry.draining {
            if !group_terminal::input_idle(&target.group_id, &target.generation)
                .map_err(runtime_failure)?
            {
                return Err(Failure::new(
                    "group_terminal_input_busy",
                    "The previous terminal input is still finishing. Reconnect after it ends.",
                ));
            }
            if let Some(entry) = self
                .entries
                .lock()
                .map_err(poisoned)?
                .get_mut(&target.group_id)
                .filter(|entry| entry.target == *target)
            {
                entry.draining = false;
            }
        }
        Ok(())
    }

    pub(super) fn attach(
        &self,
        epoch: u64,
        target: &GroupTerminalRef,
        request: &DaemonRequest,
    ) -> Result<TerminalAttachment, Failure> {
        let _controller = self.authorize(epoch)?;
        self.ready(target)?;
        if request.args.get("mode").and_then(Value::as_str) != Some("viewer") {
            self.ready_for_input(target)?;
        }
        crate::ops::group_terminal::attach_local(&target.group_id, &target.generation, request)
            .map_err(|error| Failure {
                code: error.code,
                message: error.message,
            })
    }

    pub(super) fn observe(
        &self,
        target: GroupTerminalRef,
        read: GroupTerminalRead,
    ) -> Result<Value, Failure> {
        let _controller = self.controller.lock().map_err(poisoned)?;
        self.ready(&target)?;
        let group = &target.group_id;
        let generation = &target.generation;
        match read {
            GroupTerminalRead::Status => group_terminal::status(group).map(json_value),
            GroupTerminalRead::CurrentAgent => Ok(json!(group_terminal::current_agent(group).map(
                |mut agent| {
                    agent.authority = None;
                    agent
                }
            ))),
            GroupTerminalRead::Attachment { attachment_id } => {
                group_terminal::attachment_status(group, generation, attachment_id).map(json_value)
            }
        }
        .map_err(runtime_failure)
    }

    pub(super) fn execute(
        &self,
        home: &HomeLayout,
        target: GroupTerminalRef,
        action: GroupTerminalAction,
        epoch: u64,
    ) -> Result<Value, Failure> {
        let group = &target.group_id;
        let generation = &target.generation;
        let current = || self.requested_epoch.load(Ordering::Acquire) == epoch;
        let bind = |mut agent: GroupTerminalAgent| {
            agent.authority = Some(GroupTerminalAuthority {
                generation: generation.clone(),
                epoch,
            });
            agent
        };
        match action {
            GroupTerminalAction::Start { launch } => self.start(home, &target, launch),
            GroupTerminalAction::Stop => self.stop(&target).map(|()| Value::Null),
            action => {
                let controller = self.authorize(epoch)?;
                self.ready(&target)?;
                match action {
                    GroupTerminalAction::Control { control } => {
                        let control = match control {
                            GroupTerminalControl::Invite(agent) => {
                                GroupTerminalControl::Invite(bind(agent))
                            }
                            control => control,
                        };
                        group_terminal::control(group, generation, control).map(json_value)
                    }
                    GroupTerminalAction::Revoke { agent } => {
                        group_terminal::revoke_invitation(group, &bind(agent));
                        Ok(Value::Null)
                    }
                    GroupTerminalAction::Resize {
                        attachment_id,
                        cols,
                        rows,
                    } => group_terminal::resize(group, generation, attachment_id, cols, rows)
                        .map(json_value),
                    GroupTerminalAction::Read {
                        agent,
                        cursor,
                        wait_ms,
                        limit,
                        version,
                    } => {
                        drop(controller);
                        group_terminal::read_guarded(
                            group,
                            &bind(agent),
                            cursor,
                            Duration::from_millis(wait_ms),
                            limit,
                            version,
                            current,
                        )
                        .map(json_value)
                    }
                    GroupTerminalAction::Write {
                        agent,
                        input,
                        version,
                        request_id,
                    } => {
                        self.ready_for_input(&target)?;
                        drop(controller);
                        group_terminal::write_guarded(
                            group,
                            &bind(agent),
                            input,
                            version,
                            request_id,
                            current,
                        )
                        .map(json_value)
                    }
                    GroupTerminalAction::Receipt { agent, request_id } => {
                        group_terminal::receipt(group, &bind(agent), &request_id).map(json_value)
                    }
                    GroupTerminalAction::Lock {
                        agent,
                        request_id,
                        reason,
                        minutes,
                    } => group_terminal::request_lock(
                        group,
                        &bind(agent),
                        request_id,
                        reason,
                        minutes,
                    )
                    .map(json_value),
                    GroupTerminalAction::Release { agent } => {
                        group_terminal::release_lock(group, &bind(agent)).map(json_value)
                    }
                    GroupTerminalAction::Start { .. } | GroupTerminalAction::Stop => unreachable!(),
                }
                .map_err(runtime_failure)
            }
        }
    }

    fn start(
        &self,
        home: &HomeLayout,
        target: &GroupTerminalRef,
        launch: GroupTerminalLaunch,
    ) -> Result<Value, Failure> {
        let _transition = TerminalTransition {
            terminals: self,
            target,
        };
        let result = group_terminal::start_prepared(
            &target.group_id,
            target.generation.clone(),
            home.root().to_path_buf(),
            launch,
        );
        let recovery_pending = result.is_err() && cccc_runtime::owned_process_recovery_pending();
        let mut entries = self.entries.lock().map_err(poisoned)?;
        let entry = entries.get_mut(&target.group_id).ok_or_else(changed)?;
        let result = match result {
            Ok(status)
                if !status.running || status.generation.as_deref() == Some(&target.generation) =>
            {
                // A login shell can exit before the first status read. Keep
                // its registration until a later explicit Start can reap it.
                entry.phase = Phase::Live;
                Ok(json!(status))
            }
            Ok(_) => {
                entry.phase = Phase::Unconfirmed;
                Err(changed())
            }
            Err(error) => {
                // A failed native spawn can still leave process-group evidence.
                if recovery_pending {
                    entry.phase = Phase::Unconfirmed;
                } else {
                    entries.remove(&target.group_id);
                }
                Err(runtime_failure(error))
            }
        };
        self.changed.notify_all();
        result
    }

    fn stop(&self, target: &GroupTerminalRef) -> Result<(), Failure> {
        {
            let _controller = self.controller.lock().map_err(poisoned)?;
            let mut entries = self.entries.lock().map_err(poisoned)?;
            let Some(entry) = entries.get_mut(&target.group_id) else {
                return Ok(());
            };
            if entry.target != *target {
                return Err(changed());
            }
            if matches!(entry.phase, Phase::Starting | Phase::Stopping) {
                return Err(Failure::new(
                    "group_terminal_unconfirmed",
                    "The Group terminal is already starting or stopping.",
                ));
            }
            entry.phase = Phase::Stopping;
        }
        let _transition = TerminalTransition {
            terminals: self,
            target,
        };
        let result = group_terminal::stop(&target.group_id, &target.generation)
            .map(|_| ())
            .map_err(runtime_failure);
        let stopped = result.is_ok() && !cccc_runtime::owned_process_recovery_pending();
        let mut entries = self.entries.lock().map_err(poisoned)?;
        if stopped {
            entries.remove(&target.group_id);
        } else if let Some(entry) = entries.get_mut(&target.group_id) {
            entry.phase = Phase::Unconfirmed;
        }
        self.changed.notify_all();
        result?;
        if entries.contains_key(&target.group_id) {
            return Err(Failure::new(
                "group_terminal_unconfirmed",
                "The owner could not confirm all terminal work stopped.",
            ));
        }
        Ok(())
    }

    pub(super) fn stop_all(&self, timeout: Duration) -> Result<StoppedGroupTerminals, Failure> {
        let entries = self.entries.lock().map_err(poisoned)?;
        let (entries, _) = self
            .changed
            .wait_timeout_while(entries, timeout, |entries| {
                entries
                    .values()
                    .any(|entry| matches!(entry.phase, Phase::Starting | Phase::Stopping))
            })
            .map_err(poisoned)?;
        let targets = entries
            .values()
            .map(|entry| entry.target.clone())
            .collect::<Vec<_>>();
        drop(entries);
        let mut report = StoppedGroupTerminals::default();
        for target in targets {
            if self.stop(&target).is_ok() {
                report.stopped.push(target);
            } else {
                report.unconfirmed.push(target);
            }
        }
        Ok(report)
    }

    pub(super) fn snapshots(&self) -> Result<Vec<GroupTerminalSnapshot>, Failure> {
        let entries = self
            .entries
            .lock()
            .map_err(poisoned)?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        Ok(entries
            .into_iter()
            .map(|entry| {
                let target = entry.target;
                let state = match entry.phase {
                    Phase::Starting => GroupTerminalState::Starting,
                    Phase::Live => match group_terminal::status(&target.group_id) {
                        Ok(status) if status.generation.as_deref() == Some(&target.generation) => {
                            GroupTerminalState::Running
                        }
                        Ok(status) if !status.running => GroupTerminalState::Exited,
                        _ => GroupTerminalState::Unconfirmed,
                    },
                    Phase::Stopping | Phase::Unconfirmed => GroupTerminalState::Unconfirmed,
                };
                GroupTerminalSnapshot { target, state }
            })
            .collect())
    }

    pub(super) fn is_empty(&self) -> Result<bool, Failure> {
        Ok(self.entries.lock().map_err(poisoned)?.is_empty())
    }
}

fn json_value(value: impl serde::Serialize) -> Value {
    json!(value)
}

fn stale_epoch() -> Failure {
    Failure::new("stale_epoch", "The Group terminal controller was replaced.")
}

fn changed() -> Failure {
    Failure::new(
        "group_terminal_changed",
        "The Group terminal was reopened or closed.",
    )
}

fn poisoned<T>(_: std::sync::PoisonError<T>) -> Failure {
    Failure::new(
        "owner_unavailable",
        "The Group terminal registry is unavailable.",
    )
}

fn runtime_failure(error: RuntimeError) -> Failure {
    if matches!(error, RuntimeError::GroupTerminalNotInvited) {
        return Failure::new("not_invited", error.to_string());
    }
    let error = crate::ops::group_terminal::runtime_error(error);
    Failure {
        code: error.code,
        message: error.message,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use cccc_contracts::group_terminal::{GroupTerminalInvitee, GroupTerminalStatus};
    use cccc_runtime::TerminalAttachMode;

    #[test]
    fn a_reserved_terminal_is_visible_and_prevents_retirement() {
        let terminals = GroupTerminals::default();
        let target = GroupTerminalRef {
            group_id: "g_pending".into(),
            generation: "pending".into(),
        };
        terminals
            .reserve_start(&target)
            .expect("reserve first launch");
        let observations = terminals.snapshots().expect("observe pending launch");
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].target, target);
        assert!(observations[0].state == GroupTerminalState::Starting);
        assert!(!terminals.is_empty().expect("owner has work"));
        let stop = terminals
            .stop_all(Duration::ZERO)
            .expect("observe incomplete StopAll");
        assert_eq!(stop.unconfirmed, vec![target]);
        assert!(stop.stopped.is_empty());
    }

    #[test]
    fn takeover_revokes_old_authority_on_the_same_group_terminal() {
        let temp = tempfile::tempdir().expect("isolated fixture directory");
        let home = HomeLayout::from_path(temp.path().to_path_buf()).expect("fixture home");
        let terminals = GroupTerminals::default();
        let target = GroupTerminalRef {
            group_id: "g_controller_epoch".into(),
            generation: "same-shell".into(),
        };
        terminals.request_epoch(1);
        terminals.acquire(1).expect("first controller");
        terminals
            .reserve_start(&target)
            .expect("reserve fixture shell");
        let launch = GroupTerminalLaunch::prepare(temp.path().to_path_buf(), (80, 24))
            .expect("fixture shell launch");
        terminals
            .execute(
                &home,
                target.clone(),
                GroupTerminalAction::Start { launch },
                1,
            )
            .expect("start fixture shell");
        let attachment = group_terminal::attach(
            &target.group_id,
            &target.generation,
            TerminalAttachMode::Control,
            false,
            None,
            false,
            None,
        )
        .expect("old writer");
        let agent = GroupTerminalAgent {
            invitee: GroupTerminalInvitee::Member {
                actor_id: "fixture".into(),
            },
            instance: "same-member".into(),
            authority: None,
        };
        let invite = || GroupTerminalAction::Control {
            control: GroupTerminalControl::Invite(agent.clone()),
        };
        let before: GroupTerminalStatus = serde_json::from_value(
            terminals
                .execute(&home, target.clone(), invite(), 1)
                .expect("old invite"),
        )
        .expect("old status");

        let (sampling, sampled) = std::sync::mpsc::sync_channel(1);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut bound = agent.clone();
                bound.authority = Some(GroupTerminalAuthority {
                    generation: target.generation.clone(),
                    epoch: 1,
                });
                let checks = std::cell::Cell::new(0);
                group_terminal::read_guarded(
                    &target.group_id,
                    &bound,
                    Some(u64::MAX),
                    Duration::from_millis(400),
                    4096,
                    "old-read".into(),
                    || {
                        if checks.replace(checks.get() + 1) == 1 {
                            let _ = sampling.send(());
                        }
                        terminals.requested_epoch.load(Ordering::Acquire) == 1
                    },
                )
            });
            sampled
                .recv_timeout(Duration::from_secs(2))
                .expect("old read started sampling output");
            // Publish the takeover while the old invitation still exists.
            terminals.request_epoch(2);
            assert!(matches!(
                reader.join().expect("old read completed"),
                Err(RuntimeError::GroupTerminalNotInvited)
            ));
        });
        assert!(
            !attachment
                .input()
                .write_guarded(b"old-frame", || {
                    terminals.requested_epoch.load(Ordering::Acquire) == 1
                })
                .expect("old frame stopped before entering the PTY")
        );
        let rejected = terminals
            .execute(&home, target.clone(), invite(), 1)
            .expect_err("old queued operation is fenced");
        assert_eq!(rejected.code, "stale_epoch");
        terminals.acquire(2).expect("take over retained terminal");
        let after: GroupTerminalStatus = serde_json::from_value(
            terminals
                .observe(target.clone(), GroupTerminalRead::Status)
                .expect("observe retained terminal"),
        )
        .expect("new status");
        assert_eq!(before.generation, after.generation);
        let status = after.collaboration.expect("terminal collaboration");
        assert!(status.invited.is_none());
        assert!(status.rev > before.collaboration.expect("old collaboration").rev);
        assert!(
            !attachment
                .input()
                .write(b"old-input")
                .expect("old input is refused")
        );
        terminals
            .execute(&home, target.clone(), invite(), 2)
            .expect("new invitation");
        assert!(terminals.reserve_start(&target).is_err());
        terminals
            .stop(&target)
            .expect("stop retained terminal and its work");
        assert!(terminals.is_empty().expect("owner can retire"));
    }

    #[test]
    fn one_failed_revocation_does_not_prevent_owner_takeover() {
        let temp = tempfile::tempdir().expect("isolated fixture directory");
        let target = GroupTerminalRef {
            group_id: "g_failed_revocation".into(),
            generation: "registered-shell".into(),
        };
        let terminals = GroupTerminals::default();
        terminals.request_epoch(1);
        terminals.acquire(1).expect("first controller");
        terminals
            .reserve_start(&target)
            .expect("reserve registered generation");
        let launch = GroupTerminalLaunch::prepare(temp.path().to_path_buf(), (80, 24))
            .expect("fixture shell launch");
        group_terminal::start_prepared(
            &target.group_id,
            "other-shell".into(),
            temp.path().to_path_buf(),
            launch,
        )
        .expect("start a different terminal generation");
        terminals
            .entries
            .lock()
            .expect("terminal registry")
            .get_mut(&target.group_id)
            .expect("registered generation")
            .phase = Phase::Live;

        terminals.request_epoch(2);
        let takeover = terminals.acquire(2);
        let snapshot = terminals.snapshots().expect("observe failed revocation");
        let stop = terminals
            .stop_all(Duration::ZERO)
            .expect("try ordinary stop");
        group_terminal::stop(&target.group_id, "other-shell").expect("clean fixture shell");

        takeover.expect("the owner still hands over control");
        assert_eq!(snapshot[0].target, target);
        assert!(snapshot[0].state == GroupTerminalState::Unconfirmed);
        assert_eq!(stop.unconfirmed, vec![target]);
        assert!(stop.stopped.is_empty());
    }
}
