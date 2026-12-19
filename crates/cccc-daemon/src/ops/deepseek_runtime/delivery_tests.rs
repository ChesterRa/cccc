use super::*;
use crate::ops::local_headless::{self as headless, BatchSubmission};
use cccc_contracts::{ActorRuntime, Event, event::DeliveryEvidence};
use cccc_core::{GroupStore, ledger};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn deliver(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
) -> bool {
    matches!(
        headless::submit_batch(home, group, actor, std::slice::from_ref(event), cancelled),
        BatchSubmission::Accepted(_)
    )
}

fn stop(group: &str, actor: &str) {
    headless::stop(group, actor).expect("stop DeepSeek");
}

#[test]
fn changed_instruction_before_first_turn_is_delivered_once() {
    let temp = tempfile::tempdir().expect("isolated fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store
        .create("deepseek instruction notice", "")
        .expect("group");
    let mut group = cccc_core::group_scope::attach(
        &store,
        &group.group_id,
        cccc_core::scope::detect(temp.path()).expect("scope"),
    )
    .expect("attach scope");
    let instruction_file = temp.path().join("AGENTS.md");
    std::fs::write(&instruction_file, "initial instructions").expect("initial instructions");
    let requests = temp.path().join("requests.jsonl");
    let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$CCCC_TEST_REQUESTS"
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "${rid:-3}"
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    actor.env.insert(
        "CCCC_TEST_REQUESTS".into(),
        requests.to_string_lossy().into_owned(),
    );
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    start(&home, &group, &actor, temp.path()).expect("start fake ACP");
    std::fs::write(&instruction_file, "updated instructions").expect("update instructions");

    for text in ["FIRST_MESSAGE", "LATER_MESSAGE"] {
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({"to":["deepseek"],"text":text})
            .as_object()
            .cloned()
            .expect("event data");
        ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &event)
            .expect("append event");
        assert!(deliver(
            &home,
            &group,
            &actor,
            &event,
            &AtomicBool::new(false)
        ));
    }

    let prompts = std::fs::read_to_string(&requests)
        .expect("captured ACP requests")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("request"))
        .filter(|request| request["method"] == "session/prompt")
        .filter_map(|request| {
            request["params"]["prompt"][0]["text"]
                .as_str()
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("INSTRUCTION FILES CHANGED"));
    assert!(prompts[0].contains("AGENTS.md"));
    assert!(prompts[0].contains("[CCCC] You are"));
    assert!(prompts[0].contains("New messages: use mode="));
    assert!(!prompts[1].contains("[CCCC] You are"));
    assert!(!prompts[1].contains("New messages: use mode="));
    assert!(!prompts[1].contains("INSTRUCTION FILES CHANGED"));
    stop(&group.group_id, &actor.id);
}

#[test]
fn a_running_session_takes_messages_whatever_was_saved_since() {
    let temp = tempfile::tempdir().expect("isolated fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("deepseek owner", "").expect("group");
    let mut group = cccc_core::group_scope::attach(
        &store,
        &group.group_id,
        cccc_core::scope::detect(temp.path()).expect("scope"),
    )
    .expect("attach scope");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "${rid:-3}"
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    start(&home, &group, &actor, temp.path()).expect("start fake ACP");
    group.actors[0].runtime = ActorRuntime::Custom;
    store.save(&group).expect("save the next launch");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"for the running session"})
        .as_object()
        .cloned()
        .expect("event data");
    ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &event)
        .expect("append event");
    let saved = group.actors[0].clone();
    assert_eq!(
        crate::ops::actor_delivery::delivery_transport(&home, &group, &saved).expect("owner"),
        "managed_session"
    );
    crate::ops::runtime_delivery::claim(&home, &group, &saved, &event.id, "managed_session", false)
        .expect("claim");
    let job = crate::ops::actor_delivery::DeliveryJob {
        home: home.clone(),
        group: group.clone(),
        actor: saved.clone(),
        event: event.clone(),
        claimed: true,
        transport: "managed_session",
    };

    let outcome = crate::ops::actor_delivery_worker::process_batch(
        &mut vec![job],
        &mut String::new(),
        &AtomicBool::new(false),
    );

    assert_eq!(
        outcome,
        crate::ops::actor_delivery_worker::BatchOutcome::Delivered
    );
    assert_eq!(
        crate::ops::runtime_delivery::latest_state(&home, &group.group_id, &saved.id, &event.id)
            .expect("delivery state"),
        Some(("accepted".to_owned(), "managed_session".to_owned()))
    );
    stop(&group.group_id, &saved.id);
}

#[test]
fn prepared_deepseek_input_does_not_follow_a_replaced_generation() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store
        .create("generation-bound delivery", "")
        .expect("group");
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), r#"while IFS= read -r line; do
case "$line" in
 *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fixture"}}}' ;;
 *'"method":"session/new"'*) printf '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fixture-%s"}}\n' "$$" ;;
 *'"method":"session/prompt"'*)
     printf '%s\n' "$line" >> submitted.jsonl
     rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
     printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid" ;;
esac
done"#.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save group");
    let generation = || {
        headless::registered_generation(&group.group_id, &actor.id)
            .expect("registered DeepSeek holder")
            .0
    };
    start(&home, &group, &actor, temp.path()).expect("start original");
    let old = generation();
    headless::stop(&group.group_id, &actor.id).expect("stop original");
    start(&home, &group, &actor, temp.path()).expect("start replacement");
    let current = generation();
    assert_ne!(old, current);

    let cancelled = AtomicBool::new(false);
    let started = AtomicBool::new(false);
    let event = Event::new("chat.message", &group.group_id);
    let submit = |generation| {
        headless::submit_prepared(
            &home,
            &group,
            &actor,
            generation,
            std::slice::from_ref(&event),
            "GENERATION_BOUND_INPUT",
            &cancelled,
            &started,
        )
    };
    let path = temp.path().join("submitted.jsonl");
    assert_eq!(submit(&old), BatchSubmission::Deferred);
    assert!(!started.load(std::sync::atomic::Ordering::Acquire));
    assert!(!path.exists());

    assert_eq!(
        submit(&current),
        BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted))
    );
    assert_eq!(
        std::fs::read_to_string(path)
            .expect("provider input")
            .matches("GENERATION_BOUND_INPUT")
            .count(),
        1
    );
    headless::stop(&group.group_id, &actor.id).expect("stop replacement");
}

#[test]
fn launch_workspace_projection_tracks_the_deepseek_owner_not_saved_settings() {
    use cccc_contracts::DaemonRequest;
    use serde_json::json;
    let temp = tempfile::tempdir().expect("isolated DeepSeek fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store
        .create("DeepSeek launch workspace", "")
        .expect("group");
    let physical_root = temp.path().canonicalize().expect("physical fixture root");
    let roots = [physical_root.join("A"), physical_root.join("B")];
    for (root, key) in roots.iter().zip(["scope_a", "scope_b"]) {
        std::fs::create_dir(root).expect("scope root");
        std::fs::write(root.join("same.txt"), key).expect("scope bytes");
        group.scopes.push(cccc_core::Scope {
            scope_key: key.into(),
            url: root.to_string_lossy().into_owned(),
            label: key.into(),
            git_remote: String::new(),
        });
    }
    group.active_scope_key = "scope_a".into();
    let mut actor = Actor::new("deepseek-scope");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), r#"pwd > physical-cwd.txt
while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"isolated-fixture"}}}'
else
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fixture-scope"}}'
fi
done"#.into()];
    actor.env = std::collections::BTreeMap::from([
        (
            "HOME".into(),
            temp.path().join("provider").to_string_lossy().into_owned(),
        ),
        (
            "CODEX_HOME".into(),
            temp.path()
                .join("provider/codex")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "CLAUDE_CONFIG_DIR".into(),
            temp.path()
                .join("provider/claude")
                .to_string_lossy()
                .into_owned(),
        ),
    ]);
    group.actors.push(actor.clone());
    store.save(&group).expect("save fixture configuration");
    struct Cleanup(String, String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            stop(&self.0, &self.1);
        }
    }
    let _cleanup = Cleanup(group.group_id.clone(), actor.id.clone());
    start(&home, &group, &actor, &roots[0]).expect("fixture protocol launch");
    actor.default_scope_key = "scope_b".into();
    actor.runtime = ActorRuntime::Custom;
    group.actors[0] = actor.clone();
    store.save(&group).expect("save without restart");
    let show = || {
        crate::handle_request(
            &home,
            &DaemonRequest {
                v: 1,
                op: "group_show".into(),
                args: json!({"group_id":group.group_id,"by":actor.id,"actor_id":"other"})
                    .as_object()
                    .expect("args")
                    .clone(),
            },
        )
    };
    let projection = show();
    assert!(projection.ok, "{:?}", projection.error);
    assert_eq!(
        projection.result["effective_scope"],
        json!({"path":roots[0],"scope_key":"scope_a","source":"runtime_launch"})
    );
    assert_eq!(
        std::fs::read_to_string(roots[0].join("physical-cwd.txt"))
            .expect("physical launch cwd")
            .trim(),
        roots[0].to_string_lossy()
    );
    let prepared =
        crate::ops::messaging::files::read(&group, &actor.id, &[json!("same.txt")], 1024)
            .expect("owner source admission");
    let mut data = serde_json::Map::new();
    prepared
        .apply(&home, &group, &mut data)
        .expect("actual blob placement");
    let blob = cccc_core::blobs::resolve(
        &home,
        &group.group_id,
        data["attachments"][0]["path"].as_str().expect("blob path"),
    )
    .expect("blob");
    assert_eq!(
        std::fs::read_to_string(blob).expect("blob bytes"),
        "scope_a"
    );
    let prompt = crate::ops::actor_runtime::session_prompt(&home, &group, &actor);
    assert!(
        prompt.contains(&format!("workspace: {}\n", roots[0].display())),
        "{prompt}"
    );
    stop(&group.group_id, &actor.id);
    assert_eq!(
        show().result["effective_scope"],
        json!({"path":roots[1],"scope_key":"scope_b","source":"actor_default"})
    );
    actor.runtime = ActorRuntime::Deepseek;
    start(&home, &group, &actor, &roots[1]).expect("next fixture launch");
    assert_eq!(show().result["effective_scope"]["path"], json!(roots[1]));
    assert_eq!(
        std::fs::read_to_string(roots[1].join("physical-cwd.txt"))
            .expect("next physical cwd")
            .trim(),
        roots[1].to_string_lossy()
    );
}

struct Fixture {
    temp: tempfile::TempDir,
    home: HomeLayout,
    group: GroupDoc,
}

impl Fixture {
    fn new(body: &str, ids: &[&str]) -> Self {
        let temp = tempfile::tempdir().expect("isolated member");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home layout");
        let store = GroupStore::new(home.clone()).expect("open group store");
        let group = store
            .create("DeepSeek delivery", "")
            .expect("create delivery group");
        let mut group = cccc_core::group_scope::attach(
            &store,
            &group.group_id,
            cccc_core::scope::detect(temp.path()).expect("detect project"),
        )
        .expect("attach project");
        let script = format!(
            r#"
read -r init
printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentInfo":{{"name":"fixture"}}}}}}'
read -r new
printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"same"}}}}'
while IFS= read -r line; do
    rid=$(printf '%s' "$line"|sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
    printf '%s\n' "$line" >> "$CCCC_ACTOR_ID.requests"
    {body}
done"#
        );
        for id in ids {
            let mut actor = Actor::new(*id);
            actor.runtime = ActorRuntime::Deepseek;
            actor.normalize_runtime_constraints();
            actor.command = vec!["sh".into(), "-c".into(), script.clone()];
            actor
                .env
                .insert("DEEPSEEK_API_KEY".into(), "fixture-private-value".into());
            group.actors.push(actor);
        }
        store.save(&group).expect("save delivery group");
        let fixture = Self { temp, home, group };
        for actor in &fixture.group.actors {
            start(&fixture.home, &fixture.group, actor, fixture.temp.path())
                .expect("start DeepSeek fixture");
        }
        fixture
    }

    fn message(&self, text: &str) -> Event {
        let mut event = Event::new("chat.message", &self.group.group_id);
        event.by = "user".into();
        event.data = json!({
            "message_mode": "send",
            "text": text,
            "to": self.group.actors.iter().map(|actor| &actor.id).collect::<Vec<_>>(),
        })
        .as_object()
        .expect("message data")
        .clone();
        ledger::append(
            &GroupStore::new(self.home.clone())
                .expect("open group store")
                .ledger_path(&self.group.group_id)
                .expect("group ledger path"),
            &event,
        )
        .expect("append message");
        event
    }

    fn submit(&self, index: usize, event: &Event) -> BatchSubmission {
        headless::submit_batch(
            &self.home,
            &self.group,
            &self.group.actors[index],
            std::slice::from_ref(event),
            &AtomicBool::new(false),
        )
    }

    fn wait_for(&self, kind: &str, count: usize) -> Vec<Value> {
        let path = GroupStore::new(self.home.clone())
            .expect("open group store")
            .state_dir(&self.group.group_id)
            .expect("group state directory")
            .join("headless/events.jsonl");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let journal = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(!journal.contains("fixture-private-value"));
            let rows: Vec<Value> = journal
                .lines()
                .filter_map(|s| serde_json::from_str(s).ok())
                .collect();
            if rows.iter().filter(|row| row["type"] == kind).count() >= count {
                return rows;
            }
            assert!(Instant::now() < deadline, "missing {kind}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        headless::stop_group(&self.group.group_id).expect("stop members");
    }
}

#[test]
fn a_second_source_joining_deferred_work_gets_its_own_turn_in_order() {
    use crate::ops::{
        actor_delivery::DeliveryJob,
        actor_delivery_worker::{BatchOutcome, process_batch},
        runtime_delivery,
    };
    let mut f = Fixture::new(
        r#"
        if [ "$rid" = 3 ]; then
            printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"same","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"busy"}}}}'
            i=0; while [ ! -f release ]; do i=$((i+1)); [ "$i" -lt 450 ] || exit 1; sleep 0.02; done
        fi
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid"
        "#,
        &["alpha"],
    );
    // A saved change for the next launch must not combine inputs to the running member.
    f.group.actors[0].runtime = ActorRuntime::Custom;
    f.group.running = true;
    f.group.state = cccc_contracts::GroupState::Active;
    GroupStore::new(f.home.clone())
        .expect("open group store")
        .save(&f.group)
        .expect("save new launch settings");
    let first = f.message("active");
    assert!(matches!(f.submit(0, &first), BatchSubmission::Accepted(_)));
    let claim = |text| {
        let event = f.message(text);
        let actor = f.group.actors[0].clone();
        let transport = "managed_session";
        runtime_delivery::claim(&f.home, &f.group, &actor, &event.id, transport, false)
            .expect("claim waiting message");
        DeliveryJob {
            home: f.home.clone(),
            group: f.group.clone(),
            actor,
            event,
            claimed: true,
            transport,
        }
    };
    let attempt = |jobs: &mut Vec<DeliveryJob>| {
        process_batch(jobs, &mut String::new(), &AtomicBool::new(false))
    };
    let mut jobs = vec![claim("waiting-one")];
    assert_eq!(attempt(&mut jobs), BatchOutcome::Retry);
    jobs.push(claim("waiting-two"));
    let ids = [first.id, jobs[0].event.id.clone(), jobs[1].event.id.clone()];
    assert_eq!(attempt(&mut jobs), BatchOutcome::Retry);
    std::fs::write(f.temp.path().join("release"), "").expect("release first prompt");
    f.wait_for("headless.turn.completed", 1);
    assert_eq!(attempt(&mut jobs), BatchOutcome::Retry);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].event.id, ids[2]);
    f.wait_for("headless.turn.completed", 2);
    assert_eq!(attempt(&mut jobs), BatchOutcome::Delivered);
    let events = f.wait_for("headless.turn.completed", 3);
    let actual = events
        .iter()
        .filter(|e| e["type"] == "headless.turn.started")
        .map(|e| {
            e["data"]["event_id"]
                .as_str()
                .expect("turn source event ID")
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, ids);
    crate::ops::actor_delivery::drain_group(&f.home, &f.group.group_id);
}

#[test]
fn two_recipients_keep_separate_attempts_and_completions_for_one_source() {
    let fixture = Fixture::new(
        r#"
        printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"same","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$CCCC_ACTOR_ID"
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid"
    "#,
        &["alpha", "beta"],
    );
    let event = fixture.message("same source");
    for i in 0..2 {
        assert_eq!(
            fixture.submit(i, &event),
            BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted))
        );
    }
    let rows = fixture.wait_for("headless.turn.completed", 2);
    let mut streams = std::collections::HashSet::new();
    for actor in &fixture.group.actors {
        let events: Vec<_> = rows
            .iter()
            .filter(|e| e["actor_id"] == actor.id && e["data"]["event_id"] == event.id)
            .collect();
        assert_eq!(
            events
                .iter()
                .map(|e| e["type"].as_str().expect("journal event type"))
                .collect::<Vec<_>>(),
            [
                "headless.turn.started",
                "headless.message.delta",
                "headless.message.completed",
                "headless.turn.completed"
            ]
        );
        let stream = &events[0]["data"]["stream_id"];
        assert!(events.iter().all(|e| &e["data"]["stream_id"] == stream));
        assert_eq!(events[1]["data"]["delta"], actor.id);
        assert!(streams.insert(stream.as_str().expect("message stream ID")));
    }
}

#[test]
fn background_text_between_prompts_has_no_source_or_working_turn() {
    let fixture = Fixture::new(
        r#"
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid"
        if [ "$rid" = 3 ]; then
            printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"other","update":{"sessionUpdate":"agent_message_chunk","messageId":"other","content":{"type":"text","text":"foreign"}}}}'
            printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"same","_meta":{"isReplay":true},"update":{"sessionUpdate":"agent_message_chunk","messageId":"replay","content":{"type":"text","text":"past"}}}}'
            printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"same","update":{"sessionUpdate":"agent_message_chunk","messageId":"job1","content":{"type":"text","text":"background"}}}}'
        fi
    "#,
        &["ds"],
    );
    let first = fixture.message("first");
    assert!(matches!(
        fixture.submit(0, &first),
        BatchSubmission::Accepted(_)
    ));
    let rows = fixture.wait_for("headless.message.completed", 2);
    let deltas: Vec<_> = rows
        .iter()
        .filter(|e| e["type"] == "headless.message.delta")
        .collect();
    assert_eq!(deltas.len(), 1);
    let data = &deltas[0]["data"];
    assert_eq!(data["delta"], "background");
    assert!(data.get("event_id").is_none() && data.get("turn_id").is_none());
    assert_eq!(
        headless::status(&fixture.group.group_id, "ds")
            .expect("running member status")
            .status,
        "idle"
    );
    assert_eq!(
        crate::ops::runtime_delivery::latest_state(
            &fixture.home,
            &fixture.group.group_id,
            "ds",
            &first.id
        )
        .expect("read first receipt"),
        None
    );
    let next = fixture.message("next");
    assert!(matches!(
        fixture.submit(0, &next),
        BatchSubmission::Accepted(_)
    ));
    let rows = fixture.wait_for("headless.turn.completed", 2);
    assert_eq!(
        rows.iter()
            .filter(|e| e["type"] == "headless.turn.started")
            .count(),
        2
    );
    assert!(
        rows.iter()
            .any(|e| e["type"] == "headless.turn.completed" && e["data"]["event_id"] == next.id)
    );
    assert!(
        !rows
            .iter()
            .any(|e| e["data"]["event_id"] == next.id && e["data"]["delta"] == "background")
    );
}

#[test]
fn writing_shows_work_before_admission_but_only_a_receipt_starts_the_journal_turn() {
    let f = Fixture::new(
        r#"
        i=0; while [ ! -f release ]; do i=$((i+1)); [ "$i" -lt 450 ] || exit 1; sleep 0.02; done
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid"
        "#,
        &["ds"],
    );
    let message = f.message("working");
    let pending = std::thread::scope(|scope| {
        let input = scope.spawn(|| f.submit(0, &message));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut status = None;
        while Instant::now() < deadline {
            if let Some(state) = headless::status(&f.group.group_id, "ds")
                && state.status == "working"
            {
                status = Some(state);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = f.wait_for("headless.session.started", 1);
        std::fs::write(f.temp.path().join("release"), "").expect("release pending prompt");
        assert!(matches!(
            input.join().expect("join submission"),
            BatchSubmission::Accepted(_)
        ));
        assert!(before.iter().all(|e| e["type"] != "headless.turn.started"));
        status
            .expect("pending work")
            .task_id
            .expect("pending turn id")
    });
    let rows = f.wait_for("headless.turn.completed", 1);
    assert!(rows.iter().any(|e| e["type"] == "headless.turn.started"
        && e["data"]["turn_id"] == pending
        && e["data"]["event_id"] == message.id));
}

#[test]
fn custom_busy_diagnostic_is_unconfirmed_and_a_later_tool_failure_is_accepted() {
    let fixture = Fixture::new(
        r#"
        if [ "$rid" = 4 ]; then
            printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"same","update":{"sessionUpdate":"tool_call","toolCallId":"call","title":"Read","status":"in_progress"}}}'
        fi
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"Internal error: turn failed: Server busy %s","data":{"private":"%s"}}}\n' "$rid" "$DEEPSEEK_API_KEY" "$DEEPSEEK_API_KEY"
    "#,
        &["ds"],
    );
    let first = fixture.message("first");
    assert_eq!(fixture.submit(0, &first), BatchSubmission::Unconfirmed);
    let second = fixture.message("second");
    assert!(matches!(
        fixture.submit(0, &second),
        BatchSubmission::Accepted(_)
    ));
    let rows = fixture.wait_for("headless.turn.failed", 1);
    assert_eq!(
        rows.iter()
            .filter(|e| e["type"] == "headless.turn.started")
            .count(),
        1
    );
    assert!(rows.iter().any(|e| {
        e["type"] == "headless.control.failed"
            && e["data"]["event_id"] == first.id
            && e["data"]["error"]["message"]
                .as_str()
                .expect("diagnostic message")
                .contains("-32603")
    }));
    assert!(
        rows.iter()
            .any(|e| e["type"] == "headless.turn.failed" && e["data"]["event_id"] == second.id)
    );
    assert!(!manual_restart_required(
        &fixture.home,
        &fixture.group,
        &fixture.group.actors[0]
    ));
}

#[test]
fn a_nested_error_sets_the_manual_start_gate_before_the_result_is_published() {
    let fixture = Fixture::new(
        r#"
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"request failed","data":{"detail":"maximum context length exceeded"}}}\n' "$rid"
    "#,
        &["ds"],
    );
    let event = fixture.message("overflow");
    assert_eq!(fixture.submit(0, &event), BatchSubmission::Unconfirmed);
    let actor = &fixture.group.actors[0];
    assert!(manual_restart_required(
        &fixture.home,
        &fixture.group,
        actor
    ));
    let rows = fixture.wait_for("headless.control.failed", 1);
    assert!(rows.iter().any(|e| {
        e["data"]["error"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("exceeded the model context window"))
    }));
    assert!(rows.iter().all(|e| {
        !e["type"]
            .as_str()
            .expect("journal event type")
            .starts_with("headless.turn.")
    }));
    let mut different = actor.clone();
    different.created_at.push_str("-recreated");
    assert!(!manual_restart_required(
        &fixture.home,
        &fixture.group,
        &different
    ));
}
