use cccc_contracts::{Actor, Event};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    state: String,
    runner: String,
    terminal_report: Option<(String, u64)>,
}

#[derive(Default)]
pub struct Publisher {
    previous: BTreeMap<String, BTreeMap<String, Fingerprint>>,
}

impl Publisher {
    pub fn tick(&mut self, home: &HomeLayout) -> io::Result<()> {
        let store = GroupStore::new(home.clone())?;
        let groups = store.list()?;
        let known = groups
            .iter()
            .map(|group| group.group_id.clone())
            .collect::<BTreeSet<_>>();
        self.previous.retain(|group_id, _| known.contains(group_id));
        // One session-owner snapshot serves every Group in this round. Each
        // Group would otherwise ask every owner again, once a second. A failed
        // owner read is shared by this round only; the next round reads again.
        crate::session_owner::read_scope(|| {
            for meta in groups {
                let Ok(group) = store.load(&meta.group_id) else {
                    continue;
                };
                self.publish_group_snapshot(&store, &group);
            }
        });
        Ok(())
    }

    fn publish_group_snapshot(&mut self, store: &GroupStore, group: &GroupDoc) {
        let mut payloads = Vec::new();
        let mut snapshot = BTreeMap::new();
        for actor in &group.actors {
            if let Some(payload) = activity_payload(store.home(), group, actor) {
                let runner = text(&payload, "runner_effective", "pty");
                let state = text(&payload, "effective_working_state", "waiting");
                let terminal_report = payload.get("terminal_program_status").and_then(|status| {
                    Some((
                        status["session_started_at"].as_str()?.to_owned(),
                        status["revision"].as_u64()?,
                    ))
                });
                snapshot.insert(
                    actor.id.clone(),
                    Fingerprint {
                        state,
                        runner,
                        terminal_report,
                    },
                );
                payloads.push(Value::Object(payload));
            }
        }
        let previous = self
            .previous
            .get(&group.group_id)
            .cloned()
            .unwrap_or_default();
        if previous == snapshot {
            return;
        }
        let terminal_program_only = previous.len() == snapshot.len()
            && snapshot.iter().all(|(actor_id, current)| {
                previous
                    .get(actor_id)
                    .is_some_and(|old| old.state == current.state && old.runner == current.runner)
            });
        for (actor_id, fingerprint) in &previous {
            if !snapshot.contains_key(actor_id) {
                payloads.push(json!({
                    "id":actor_id,
                    "running":false,
                    "runner_effective":fingerprint.runner,
                    "idle_seconds":null,
                    "effective_working_state":"stopped",
                    "effective_working_reason":"runner_not_running",
                    "effective_working_updated_at":cccc_contracts::utc_now(),
                    "effective_active_task_id":null,
                }));
            }
        }
        let mut event = Event::new("actor.activity", &group.group_id);
        event.by = "system".into();
        event.data = json!({"actors":payloads})
            .as_object()
            .cloned()
            .unwrap_or_default();
        if terminal_program_only {
            event
                .data
                .insert("terminal_program_only".into(), Value::Bool(true));
        }
        let result = store
            .ledger_path(&group.group_id)
            .and_then(|path| ledger::append(&path, &event));
        match result {
            Ok(()) => {
                // Only committed events advance the publication cursor. A
                // failed append is retried by the next ordinary status tick.
                self.previous.insert(group.group_id.clone(), snapshot);
            }
            Err(error) => tracing::warn!(
                %error,
                group_id = %group.group_id,
                "failed to append actor.activity"
            ),
        }
    }
}

pub(super) fn activity_payload(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Option<Map<String, Value>> {
    let status = super::actor_runtime_status::resolve(home, group, actor);
    if !status.available {
        let mut payload =
            super::working_state::runtime_actor_fields(home, actor, &group.group_id, false);
        payload.insert("id".into(), json!(actor.id));
        return Some(payload);
    }
    let running = status.running;
    // Native callbacks and receiver leases can change outside Actor controls,
    // before a connected tick has ever been published. Include unavailable
    // native members too, so clients can replace a hydrated connected snapshot.
    if !running && actor.external_session_id.is_empty() {
        return None;
    }
    let mut payload =
        super::working_state::runtime_actor_fields(home, actor, &group.group_id, running);
    payload.insert("id".into(), json!(actor.id));
    payload.insert("running".into(), Value::Bool(running));
    Some(payload)
}

fn text(payload: &Map<String, Value>, key: &str, default: &str) -> String {
    payload
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(default)
        .to_owned()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use cccc_contracts::{Actor, RunnerKind};
    use cccc_core::actors;
    use cccc_runtime::LaunchSpec;
    use std::collections::BTreeMap;

    #[test]
    fn retries_failed_publication_without_repeating_committed_state() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("activity retry", "").expect("group");
        let mut publisher = Publisher::default();
        publisher.previous.insert(
            group.group_id.clone(),
            BTreeMap::from([(
                "peer".into(),
                Fingerprint {
                    state: "working".into(),
                    runner: "pty".into(),
                    terminal_report: None,
                },
            )]),
        );
        // A stopped Actor still needs its transition published after a transient
        // storage error. Obstruct only this fixture's ledger writer lock.
        let lock = store
            .group_dir(&group.group_id)
            .expect("group path")
            .join("state/ledger/ledger.lock");
        std::fs::create_dir_all(&lock).expect("obstruct writer");
        publisher
            .tick(&home)
            .expect("failed publication is isolated");
        std::fs::remove_dir(&lock).expect("restore writer");
        publisher.tick(&home).expect("recovery tick");
        publisher.tick(&home).expect("stable tick");

        let events = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "actor.activity")
            .collect::<Vec<_>>();
        assert_eq!(
            events.len(),
            1,
            "retry must publish the lost transition once"
        );
        assert_eq!(events[0].data["actors"][0]["id"], "peer");
        assert_eq!(events[0].data["actors"][0]["running"], false);
    }

    #[test]
    fn publishes_initial_and_stopped_runtime_snapshots_once() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("activity", "").expect("group");
        store
            .mutate(&group.group_id, |doc| {
                let mut actor = Actor::new("peer");
                actor.runner = RunnerKind::Pty;
                actors::add(doc, actor)
            })
            .expect("actor");
        cccc_runtime::start(LaunchSpec {
            group_id: group.group_id.clone(),
            actor_id: "peer".into(),
            runner: RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), "sleep 5".into()],
            cwd: temp.path().into(),
            env: BTreeMap::new(),
            cols: 80,
            rows: 24,
        })
        .expect("runtime");
        let mut publisher = Publisher::default();
        publisher.tick(&home).expect("initial tick");
        publisher.tick(&home).expect("stable tick");
        cccc_runtime::stop(&group.group_id, "peer").expect("stop");
        publisher.tick(&home).expect("stopped tick");

        let events = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger path"))
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "actor.activity")
            .collect::<Vec<_>>();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data["actors"][0]["running"], true);
        assert_eq!(
            events[1].data["actors"][0]["effective_working_state"],
            "stopped"
        );
    }
}
