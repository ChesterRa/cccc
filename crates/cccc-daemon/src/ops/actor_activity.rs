use cccc_contracts::{Actor, Event};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, actors, ledger, web_model_connectors};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    state: String,
    runner: String,
    terminal_report: Option<(String, u64)>,
    web_model_delivery: Option<String>,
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
        let mut errors = 0_usize;
        for actor in &group.actors {
            if let Some(payload) = activity_payload(store.home(), group, actor) {
                if payload.get("running").and_then(Value::as_bool) == Some(true)
                    && super::working_state::reports_error(&group.group_id, actor, &payload)
                {
                    errors += 1;
                }
                let runner = text(&payload, "runner_effective", "pty");
                let state = text(&payload, "effective_working_state", "waiting");
                let terminal_report = payload.get("terminal_program_status").and_then(|status| {
                    Some((
                        status["session_started_at"].as_str()?.to_owned(),
                        status["revision"].as_u64()?,
                    ))
                });
                let web_model_delivery = payload
                    .get("web_model_delivery_attention")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                snapshot.insert(
                    actor.id.clone(),
                    Fingerprint {
                        state,
                        runner,
                        terminal_report,
                        web_model_delivery,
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
        // Clients apply only the terminal reports from a terminal-only event, so
        // any other changed field makes this an ordinary activity event.
        let terminal_program_only = previous.len() == snapshot.len()
            && snapshot.iter().all(|(actor_id, current)| {
                previous.get(actor_id).is_some_and(|old| {
                    old.state == current.state
                        && old.runner == current.runner
                        && old.web_model_delivery == current.web_model_delivery
                })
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
        event.data = json!({"actors":payloads,"error_actor_count":errors})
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
        let mut payload = super::working_state::runtime_actor_fields(home, actor, group, false);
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
    let mut payload = super::working_state::runtime_actor_fields(home, actor, group, running);
    payload.insert("id".into(), json!(actor.id));
    payload.insert("running".into(), Value::Bool(running));
    if actor.runtime.is_browser_web_model() {
        payload.insert(
            "web_model_delivery_attention".into(),
            web_model_delivery_attention(home, group, actor).map_or(Value::Null, Value::from),
        );
    }
    Some(payload)
}

/// What a ChatGPT Web Model member's browser delivery needs from the user:
/// `ambiguous` (a batch may be unsent in the conversation), `blocked` (an unsent
/// draft holds the queue) or `failed`. Only a target written for the member's
/// current conversation binding counts, so a rebound member never shows an
/// earlier conversation's outcome; without a binding nothing is delivered.
pub(super) fn web_model_delivery_attention(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Option<&'static str> {
    if !actor.runtime.is_browser_web_model() {
        return None;
    }
    let target = actors::web_model_browser_target(group, &actor.id)?;
    let state = actors::web_model_browser_delivery_state(
        target["last_delivery_status"].as_str().unwrap_or(""),
    );
    if !matches!(state, "ambiguous" | "blocked" | "failed") {
        return None;
    }
    // The connector store is read only while a target needs the user.
    let connectors = web_model_connectors::snapshot(home).ok()?;
    let (_, binding) = web_model_connectors::actor_binding(&connectors, &group.group_id, actor)?;
    actors::web_model_target_matches_binding(target, &binding).then_some(state)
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
                    web_model_delivery: None,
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

    fn web_model_fixture(temp: &std::path::Path) -> (HomeLayout, GroupStore, String) {
        let home = HomeLayout::from_path(temp.join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group_id = store.create("web model", "").expect("group").group_id;
        store
            .mutate(&group_id, |doc| {
                doc.running = true;
                doc.state = cccc_contracts::GroupState::Active;
                let mut actor = Actor::new("chatgpt");
                actor.runtime = cccc_contracts::ActorRuntime::WebModel;
                actor.normalize_runtime_constraints();
                actors::add(doc, actor)
            })
            .expect("actor");
        let doc = store.load(&group_id).expect("load");
        let actor = doc
            .actors
            .iter()
            .find(|a| a.id == "chatgpt")
            .expect("member");
        let connector = web_model_connectors::create_provider_if_absent(&home, "chatgpt_web")
            .expect("connector")
            .expect("new connector");
        let binding = json!({
            "group_id":group_id,"actor_id":"chatgpt",
            "generation":actors::generation_identity(actor),
            "pairing_id":"pairing-1","revision":"rev-1","session_key":"session-1",
            "url":"https://chatgpt.com/c/current","state":"bound",
            "updated_at":"2026-12-06T05:00:00Z"
        });
        let key = json!([group_id, "chatgpt"]).to_string();
        web_model_connectors::update_connector(
            &home,
            connector["connector"]["connector_id"].as_str().expect("id"),
            |c| c["bindings"][&key] = binding,
        )
        .expect("bind");
        (home, store, group_id)
    }

    fn set_target(store: &GroupStore, group_id: &str, target: Value) {
        store
            .mutate(group_id, |doc| {
                doc.extra.insert(
                    actors::WEB_MODEL_BROWSER_TARGETS_KEY.into(),
                    json!({"chatgpt":target}),
                );
                Ok(())
            })
            .expect("target");
    }

    #[test]
    fn web_model_delivery_attention_counts_only_the_current_binding() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (home, store, group_id) = web_model_fixture(temp.path());
        let attention = || {
            let doc = store.load(&group_id).expect("load");
            let actor = doc.actors[0].clone();
            web_model_delivery_attention(&home, &doc, &actor)
        };
        let current = |status: &str| {
            json!({"last_delivery_status":status,"binding_revision":"rev-1",
                   "url":"https://chatgpt.com/c/current"})
        };
        for (status, expected) in [
            ("submission_ambiguous", Some("ambiguous")),
            ("deferred", None),
            ("draft_blocked", Some("blocked")),
            ("failed", Some("failed")),
            ("resolved", None),
            ("submitted", None),
        ] {
            set_target(&store, &group_id, current(status));
            assert_eq!(attention(), expected, "{status}");
        }
        // Written for an earlier binding: both its revision and URL differ.
        set_target(
            &store,
            &group_id,
            json!({"last_delivery_status":"failed","binding_revision":"rev-0",
                   "url":"https://chatgpt.com/c/earlier"}),
        );
        assert_eq!(attention(), None);
        // The same conversation under a new binding revision is still this one.
        set_target(
            &store,
            &group_id,
            json!({"last_delivery_status":"draft_blocked","binding_revision":"rev-0",
                   "url":"https://chatgpt.com/c/current"}),
        );
        assert_eq!(attention(), Some("blocked"));
    }

    #[test]
    fn web_model_delivery_attention_publishes_ordinary_activity() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (home, store, group_id) = web_model_fixture(temp.path());
        let current = |status: &str| {
            json!({"last_delivery_status":status,"binding_revision":"rev-1",
                   "url":"https://chatgpt.com/c/current"})
        };
        let mut publisher = Publisher::default();
        set_target(&store, &group_id, current("submitted"));
        publisher.tick(&home).expect("initial tick");
        set_target(&store, &group_id, current("submission_ambiguous"));
        publisher.tick(&home).expect("attention tick");
        publisher.tick(&home).expect("stable tick");
        set_target(&store, &group_id, current("resolved"));
        publisher.tick(&home).expect("cleared tick");

        let events = ledger::read_all(&store.ledger_path(&group_id).expect("ledger"))
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "actor.activity")
            .collect::<Vec<_>>();
        let reported = events
            .iter()
            .map(|event| event.data["actors"][0]["web_model_delivery_attention"].clone())
            .collect::<Vec<_>>();
        assert_eq!(reported, [Value::Null, json!("ambiguous"), Value::Null]);
        // Clients apply only terminal reports from a terminal-only event.
        assert!(
            events
                .iter()
                .all(|event| !event.data.contains_key("terminal_program_only"))
        );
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
