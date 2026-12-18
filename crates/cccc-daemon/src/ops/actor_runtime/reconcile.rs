use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::Event;
use cccc_core::ledger;
use cccc_core::{GroupStore, HomeLayout};
use cccc_runtime::SessionStatus;

use super::runtime_error;
use crate::dispatch::OpError;
use crate::session_owner::{ExitConfirmation, OwnedProviderExit};

#[cfg(test)]
pub fn reap_exited() -> Result<Vec<SessionStatus>, OpError> {
    let mut exited = cccc_runtime::reap().map_err(runtime_error)?;
    exited.extend(crate::session_owner::exited_terminals().map_err(OpError::io)?);
    Ok(reconciliable_exits(exited))
}

pub(crate) fn reap_local_exits() -> Result<Vec<SessionStatus>, OpError> {
    ::cccc_runtime::reap().map_err(runtime_error)
}

#[cfg(test)]
fn reconciliable_exits(exited: Vec<SessionStatus>) -> Vec<SessionStatus> {
    exited
        .into_iter()
        .filter(|status| !has_running_replacement(status))
        .collect()
}

fn has_running_replacement(status: &SessionStatus) -> bool {
    cccc_runtime::status(&status.group_id, &status.actor_id).is_ok_and(|current| current.running)
}

pub fn reconcile_exited(home: &HomeLayout, exited: Vec<SessionStatus>) -> Result<(), OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    for status in exited {
        reconcile_one(&store, status)?;
    }
    Ok(())
}

pub(crate) fn reconcile_observed_exits(
    home: &HomeLayout,
    group_id: &str,
    observed: &crate::session_owner::OwnerObservations,
) -> Result<(), OpError> {
    if !observed.is_current() {
        return Ok(());
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let owned = observed
        .exited_terminals()
        .iter()
        .filter(|exit| exit.status.group_id == group_id);
    let provider = observed.provider_exits(group_id);
    if owned.clone().next().is_some() {
        let group = store.load(group_id).map_err(OpError::io)?;
        for exit in owned {
            let status = &exit.status;
            if group.actors.iter().any(|actor| {
                actor.id == status.actor_id && actor.created_at == exit.actor_created_at
            }) {
                append_exit_event(
                    &store,
                    group_id,
                    &status.actor_id,
                    status.exit_code,
                    status.exit_detail.as_deref(),
                    "runtime",
                    Some(ExitSession::terminal(status, exit.confirmed.as_ref())),
                )?;
            }
        }
    }
    reconcile_provider_observations(&store, group_id, provider)
}

fn reconcile_provider_observations(
    store: &GroupStore,
    group_id: &str,
    exits: Vec<OwnedProviderExit>,
) -> Result<(), OpError> {
    if exits.is_empty() {
        return Ok(());
    }
    let group = store.load(group_id).map_err(OpError::io)?;
    for exit in exits {
        let actor = exit.actor;
        if actor.group_id != group_id
            || !group.actors.iter().any(|current| {
                current.id == actor.actor_id && current.created_at == actor.actor_created_at
            })
        {
            continue;
        }
        let Some(generation) = actor.generation else {
            continue;
        };
        append_exit_event(
            store,
            group_id,
            &actor.actor_id,
            None,
            None,
            "managed_reader",
            Some(ExitSession {
                key: format!("managed:{}:{generation}", actor.actor_created_at),
                confirmed: exit.confirmed.as_ref(),
            }),
        )?;
    }
    Ok(())
}

fn reconcile_one(store: &GroupStore, status: SessionStatus) -> Result<(), OpError> {
    if has_running_replacement(&status) {
        return Ok(());
    }
    let Ok(group) = store.load(&status.group_id) else {
        return Ok(());
    };
    if !group.actors.iter().any(|actor| actor.id == status.actor_id) {
        return Ok(());
    }
    if super::super::local_headless::detach_after_viewer_exit(&status.group_id, &status.actor_id)
        .map_err(OpError::io)?
    {
        // A managed-session Actor's runtime session is its viewer attachment
        // (`claude attach <job>`), not the provider job — a reaped attach must
        // only drop the terminal, never stop the worker or report its exit.
        return Ok(());
    }
    // Preserve desired lifecycle after a provider exit. A later user-directed
    // message follows the same wake path whether the process exited or was stopped.
    let remote_session = crate::session_owner::enabled(store.home());
    append_exit_event(
        store,
        &status.group_id,
        &status.actor_id,
        status.exit_code,
        status.exit_detail.as_deref(),
        "runtime",
        remote_session.then(|| ExitSession::terminal(&status, None)),
    )
}

pub(crate) fn record_process_exit(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    exit_code: Option<u32>,
) -> Result<(), OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let Ok(group) = store.load(group_id) else {
        return Ok(());
    };
    if !group.actors.iter().any(|actor| actor.id == actor_id) {
        return Ok(());
    }
    // Only the managed reader records exits this way; name it so a reader
    // teardown is not mistaken for an unexplained process exit.
    append_exit_event(
        &store,
        group_id,
        actor_id,
        exit_code,
        None,
        "managed_reader",
        None,
    )
}

struct ExitSession<'a> {
    key: String,
    confirmed: Option<&'a ExitConfirmation>,
}

impl<'a> ExitSession<'a> {
    fn terminal(status: &SessionStatus, confirmed: Option<&'a ExitConfirmation>) -> Self {
        Self {
            key: format!("{}:{}", status.actor_generation, status.started_at),
            confirmed,
        }
    }

    fn recorded(&self, id: &str) -> bool {
        self.confirmed
            .is_some_and(|last| last.lock().is_ok_and(|last| last.as_deref() == Some(id)))
    }

    fn confirm(&self, id: String) {
        if let Some(last) = self.confirmed
            && let Ok(mut last) = last.lock()
        {
            *last = Some(id);
        }
    }
}

fn append_exit_event(
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    exit_code: Option<u32>,
    exit_detail: Option<&str>,
    source: &str,
    session: Option<ExitSession<'_>>,
) -> Result<(), OpError> {
    let mut event = Event::new("actor.stop", group_id);
    let path = store.ledger_path(group_id).map_err(OpError::io)?;
    if let Some(session) = &session {
        use sha2::{Digest, Sha256};
        let seed = ["owned-pty-exit", group_id, actor_id, &session.key].join("\0");
        event.id = format!("{:x}", Sha256::digest(seed.as_bytes()))[..32].to_owned();
        // Group maintenance serializes these writes. A replacement controller
        // starts without a confirmation and checks the ledger again.
        if session.recorded(&event.id) {
            return Ok(());
        }
        #[cfg(test)]
        tests::LOOKUPS.set(tests::LOOKUPS.get() + 1);
        if ledger::find_event(&path, &event.id)
            .map_err(OpError::io)?
            .is_some()
        {
            session.confirm(event.id);
            return Ok(());
        }
    }
    event.by = "system".into();
    let mut data = serde_json::json!({
        "actor_id": actor_id,
        "reason": "process_exit",
        "exit_code": exit_code,
        "source": source,
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    if let Some(detail) = exit_detail {
        data.insert("exit_detail".into(), detail.into());
    }
    event.data = data;
    ledger::append(&path, &event).map_err(OpError::io)?;
    if let Some(session) = session {
        session.confirm(event.id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    thread_local! {
        pub(super) static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn exit_confirmation_requires_a_successful_ledger_check_for_each_new_id() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("exits", "").expect("group").group_id;
        let path = store.ledger_path(&group).expect("ledger");
        let segments = store
            .state_dir(&group)
            .expect("state")
            .join("ledger/segments");
        std::fs::create_dir_all(&segments).expect("segments");
        let damaged = segments.join("broken.jsonl.gz");
        let confirmed = crate::session_owner::ExitConfirmation::default();
        let record = |key: &str, confirmed: Option<&crate::session_owner::ExitConfirmation>| {
            super::append_exit_event(
                &store,
                &group,
                "member",
                Some(17),
                None,
                "runtime",
                Some(super::ExitSession {
                    key: key.into(),
                    confirmed,
                }),
            )
        };
        let before = LOOKUPS.get();
        std::fs::write(&damaged, b"not gzip").expect("unreadable archive");
        assert!(record("first", Some(&confirmed)).is_err());
        assert!(confirmed.lock().expect("confirmation").is_none());
        std::fs::remove_file(damaged).expect("restore readable history");
        record("first", Some(&confirmed)).expect("retry");
        record("first", Some(&confirmed)).expect("repeat");
        assert_eq!(LOOKUPS.get() - before, 2);
        // A fresh controller must find the existing event even after rotation.
        cccc_core::ledger_archive::compact(&home, &group, "test")
            .expect("rotate")
            .expect("segment");
        let fresh = crate::session_owner::ExitConfirmation::default();
        record("first", Some(&fresh)).expect("recover confirmation");
        record("first", Some(&fresh)).expect("already recovered");
        assert_eq!(LOOKUPS.get() - before, 3);
        record("next", Some(&fresh)).expect("new identity");
        record("next", Some(&fresh)).expect("new identity repeated");
        assert_eq!(LOOKUPS.get() - before, 4);
        let events = ledger::read_all(&path).expect("events");
        let exits: Vec<_> = events
            .iter()
            .filter(|event| event.kind == "actor.stop")
            .collect();
        assert_eq!(exits.len(), 2);
        assert_ne!(exits[0].id, exits[1].id);
    }

    #[test]
    fn retained_provider_exit_is_recorded_once_and_cannot_stop_a_recreated_actor() {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home"))
            .expect("resolve isolated home");
        let store = cccc_core::GroupStore::new(home).expect("open isolated group store");
        let group = store
            .create("provider exit", "")
            .expect("create fixture group");
        let actor = cccc_contracts::Actor::new("peer");
        store
            .mutate(&group.group_id, |group| {
                group.actors.push(actor.clone());
                Ok(())
            })
            .expect("submit owner mutation");
        let exit = crate::session_owner::AgentIdentity {
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
            actor_created_at: actor.created_at.clone(),
            generation: Some("managed-generation".into()),
            owner_id: None,
        };
        let confirmed = crate::session_owner::ExitConfirmation::default();
        let observation = |actor| super::OwnedProviderExit {
            actor,
            confirmed: Some(confirmed.clone()),
        };
        let before = LOOKUPS.get();
        super::reconcile_provider_observations(
            &store,
            &group.group_id,
            vec![observation(exit.clone())],
        )
        .expect("reconcile provider exit observations");
        super::reconcile_provider_observations(
            &store,
            &group.group_id,
            vec![observation(exit.clone())],
        )
        .expect("reconcile provider exit observations");
        assert_eq!(LOOKUPS.get() - before, 1);
        let path = store
            .ledger_path(&group.group_id)
            .expect("resolve group ledger");
        let events = cccc_core::ledger::read_all(&path).expect("read resulting ledger");
        let stops = events
            .iter()
            .filter(|event| event.kind == "actor.stop")
            .collect::<Vec<_>>();
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].data["source"], "managed_reader");
        store
            .mutate(&group.group_id, |group| {
                group.actors[0].created_at = "replacement".into();
                Ok(())
            })
            .expect("submit owner mutation");
        super::reconcile_provider_observations(
            &store,
            &group.group_id,
            vec![observation(crate::session_owner::AgentIdentity {
                generation: Some("another-old-generation".into()),
                ..exit
            })],
        )
        .expect("reconcile provider exit observations");
        assert_eq!(LOOKUPS.get() - before, 1, "ignore the earlier member");
        assert_eq!(
            cccc_core::ledger::read_all(&path)
                .expect("read resulting ledger")
                .iter()
                .filter(|event| event.kind == "actor.stop")
                .count(),
            1
        );
    }
    use cccc_contracts::{Actor, RunnerKind, RuntimeStateSource};
    use cccc_core::{GroupStore, HomeLayout, ledger};
    use cccc_runtime::{LaunchSpec, SessionStatus};
    use std::collections::BTreeMap;

    use super::reconcile_exited;

    #[test]
    fn app_server_exit_is_recorded_without_disabling_actor() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("test", "").expect("group");
        store
            .mutate(&group.group_id, |doc| {
                let mut actor = Actor::new("peer1");
                actor.runtime_state_source = RuntimeStateSource::ManagedSession;
                doc.actors.push(actor);
                doc.running = true;
                Ok(())
            })
            .expect("add actor");

        let result = reconcile_exited(
            &home,
            vec![SessionStatus {
                group_id: group.group_id.clone(),
                actor_id: "peer1".into(),
                runner: RunnerKind::Pty,
                running: false,
                pid: Some(42),
                cwd: temp.path().to_path_buf(),
                scope_key: String::new(),
                actor_generation: String::new(),
                started_at: "2026-07-27T00:00:00Z".into(),
                exit_code: Some(1),
                exit_detail: Some("Terminated by Killed".into()),
                launch: None,
                startup_input_pending: false,
            }],
        );
        assert!(result.is_ok());

        let reloaded = store.load(&group.group_id).expect("reload group");
        assert!(reloaded.actors[0].enabled);
        let events = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger path"))
            .expect("read ledger");
        let event = events.last().expect("exit event");
        assert_eq!(event.kind, "actor.stop");
        assert_eq!(event.data["actor_id"], "peer1");
        assert_eq!(event.data["exit_code"], 1);
        // A signal death also reports exit code 1-style codes; the detail and
        // the source are what make the exit attributable afterwards.
        assert_eq!(event.data["exit_detail"], "Terminated by Killed");
        assert_eq!(event.data["source"], "runtime");
    }

    #[test]
    fn terminal_exit_preserves_desired_lifecycle_for_message_auto_wake() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("recoverable terminal", "").expect("group");
        store
            .mutate(&group.group_id, |doc| {
                doc.actors.push(Actor::new("peer1"));
                doc.running = true;
                Ok(())
            })
            .expect("add actor");

        reconcile_exited(
            &home,
            vec![SessionStatus {
                group_id: group.group_id.clone(),
                actor_id: "peer1".into(),
                runner: RunnerKind::Pty,
                running: false,
                pid: Some(42),
                cwd: temp.path().to_path_buf(),
                scope_key: String::new(),
                actor_generation: String::new(),
                started_at: "2026-08-25T00:00:00Z".into(),
                exit_code: Some(1),
                exit_detail: None,
                launch: None,
                startup_input_pending: false,
            }],
        )
        .expect("reconcile terminal exit");

        let reloaded = store.load(&group.group_id).expect("reload group");
        assert!(reloaded.running);
        assert!(reloaded.actors[0].enabled);
        let events = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger path"))
            .expect("read ledger");
        let event = events.last().expect("exit event");
        assert_eq!(event.kind, "actor.stop");
        assert_eq!(event.by, "system");
        assert_eq!(event.data["reason"], "process_exit");
    }

    #[test]
    fn stale_exit_does_not_disable_a_running_replacement() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("replacement", "").expect("group");
        store
            .mutate(&group.group_id, |doc| {
                doc.actors.push(Actor::new("peer1"));
                doc.running = true;
                Ok(())
            })
            .expect("add actor");
        let current = cccc_runtime::start(LaunchSpec {
            group_id: group.group_id.clone(),
            actor_id: "peer1".into(),
            runner: RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            cwd: temp.path().to_path_buf(),
            env: BTreeMap::new(),
            cols: 120,
            rows: 40,
        })
        .expect("replacement runtime");

        reconcile_exited(
            &home,
            vec![SessionStatus {
                group_id: group.group_id.clone(),
                actor_id: "peer1".into(),
                runner: RunnerKind::Pty,
                running: false,
                pid: Some(41),
                cwd: temp.path().to_path_buf(),
                scope_key: String::new(),
                actor_generation: String::new(),
                started_at: "older-session".into(),
                exit_code: Some(1),
                exit_detail: None,
                launch: None,
                startup_input_pending: false,
            }],
        )
        .expect("reconcile stale exit");

        let reloaded = store.load(&group.group_id).expect("reload group");
        assert!(reloaded.running);
        assert!(reloaded.actors[0].enabled);
        assert_eq!(
            cccc_runtime::status(&group.group_id, "peer1")
                .expect("current runtime")
                .started_at,
            current.started_at
        );
        cccc_runtime::stop(&group.group_id, "peer1").expect("cleanup");
    }
}
