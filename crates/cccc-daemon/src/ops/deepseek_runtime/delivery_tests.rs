use super::*;
use cccc_contracts::{ActorRuntime, Event};
use cccc_core::{GroupStore, ledger};
use std::sync::atomic::AtomicBool;

/// These tests ask only whether the turn completed.
fn deliver(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
) -> bool {
    super::deliver(home, group, actor, event, cancelled) == TurnDelivery::Completed
}

#[cfg(unix)]
fn observed_actor(home: &HomeLayout, group: &GroupDoc, actor_id: &str) -> serde_json::Value {
    let response = crate::handle_request(
        home,
        &cccc_contracts::DaemonRequest {
            v: 1,
            op: "actor_list".into(),
            args: serde_json::Map::from_iter([(
                "group_id".into(),
                serde_json::json!(group.group_id),
            )]),
        },
    );
    assert!(response.ok, "{:?}", response.error);
    response.result["actors"]
        .as_array()
        .expect("actors")
        .iter()
        .find(|actor| actor["id"] == actor_id)
        .expect("fixture Actor")
        .clone()
}

#[cfg(unix)]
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
    assert!(!prompts[1].contains("INSTRUCTION FILES CHANGED"));
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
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
        "deepseek"
    );
    crate::ops::runtime_delivery::claim(&home, &group, &saved, &event.id, "deepseek", false)
        .expect("claim");
    let job = crate::ops::actor_delivery::DeliveryJob {
        home: home.clone(),
        group: group.clone(),
        actor: saved.clone(),
        event: event.clone(),
        claimed: true,
        transport: "deepseek",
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
        Some(("accepted".to_owned(), "deepseek".to_owned()))
    );
    stop(&group.group_id, &saved.id);
}

#[cfg(unix)]
#[test]
fn fake_acp_delivery_persists_update_and_terminal_before_success() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("deepseek delivery", "").expect("group");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","updateOrdinal":0,"update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"thinking"}}}}'
  printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","updateOrdinal":1,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}'
  printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","updateOrdinal":2,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}'
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "${rid:-3}"
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save group");
    start(&home, &group, &actor, temp.path()).expect("start");
    let fresh = observed_actor(&home, &group, &actor.id);
    assert_eq!(fresh["effective_working_state"], "unknown");
    assert_eq!(
        fresh["effective_working_reason"],
        "headless_running_state_unknown"
    );
    assert!(fresh["effective_working_updated_at"].is_null());
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");
    ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &event)
        .expect("append event");
    let cancelled = AtomicBool::new(false);
    assert!(deliver(&home, &group, &actor, &event, &cancelled));
    let settled = observed_actor(&home, &group, &actor.id);
    assert!(deliver(&home, &group, &actor, &event, &cancelled));
    let path = store
        .state_dir(&group.group_id)
        .expect("state")
        .join("headless/events.jsonl");
    let text = std::fs::read_to_string(path).expect("headless events");
    assert_eq!(text.matches("headless.message.delta").count(), 2);
    assert!(text.contains("headless.message.completed"));
    assert!(text.contains("headless.turn.completed"));
    let events = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("event json"))
        .collect::<Vec<_>>();
    let finished = events.last().expect("recorded completion");
    assert_eq!(finished["type"], "headless.turn.completed");
    let stream = finished["data"]["stream_id"]
        .as_str()
        .expect("terminal stream");
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "headless.activity.updated"
                && event["data"]["stream_id"] == stream)
    );
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "headless.message.delta"
                && event["data"]["stream_id"] == stream)
    );
    assert_eq!(settled["effective_working_state"], "idle");
    assert_eq!(settled["effective_working_reason"], "headless_turn_idle");
    assert_eq!(settled["effective_working_updated_at"], finished["ts"]);
    let duplicate = observed_actor(&home, &group, &actor.id);
    assert_eq!(duplicate["effective_working_updated_at"], finished["ts"]);
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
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
        registered_generation(&group.group_id, &actor.id)
            .expect("registered DeepSeek holder")
            .0
    };
    start(&home, &group, &actor, temp.path()).expect("start original");
    let old = generation();
    stop_confirmed(&group.group_id, &actor.id).expect("stop original");
    start(&home, &group, &actor, temp.path()).expect("start replacement");
    let current = generation();
    assert_ne!(old, current);

    let cancelled = AtomicBool::new(false);
    let started = AtomicBool::new(false);
    let event = Event::new("chat.message", &group.group_id);
    let submit = |generation| {
        deliver_prepared(
            &home,
            &group,
            &actor,
            generation,
            &event,
            "GENERATION_BOUND_INPUT",
            &cancelled,
            &started,
        )
    };
    let path = temp.path().join("submitted.jsonl");
    assert_eq!(submit(&old), TurnDelivery::Incomplete);
    assert!(!started.load(std::sync::atomic::Ordering::Acquire));
    assert!(!path.exists());

    assert_eq!(submit(&current), TurnDelivery::Completed);
    assert_eq!(
        std::fs::read_to_string(path)
            .expect("provider input")
            .matches("GENERATION_BOUND_INPUT")
            .count(),
        1
    );
    stop_confirmed(&group.group_id, &actor.id).expect("stop replacement");
}

#[cfg(unix)]
#[test]
fn two_recipients_keep_separate_attempts_and_completions_for_one_source() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("deepseek retry output", "").expect("group");
    let script = r#"attempt=0
while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  attempt=$((attempt + 1))
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  if [ "$attempt" -eq 1 ]; then
    printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"partial"}}}}'
    printf '{"jsonrpc":"2.0","id":%s,"error":{"message":"temporary"}}\n' "$rid"
  else
    printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"complete"}}}}'
    printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$rid"
  fi
fi
done"#;
    // Both providers report fake-session and number their requests from 3.
    for id in ["alpha", "beta"] {
        let mut actor = Actor::new(id);
        actor.runtime = ActorRuntime::Deepseek;
        actor.command = vec!["sh".into(), "-c".into(), script.into()];
        group.actors.push(actor);
    }
    store.save(&group).expect("save");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["alpha","beta"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");
    let cancelled = AtomicBool::new(false);
    for actor in &group.actors {
        start(&home, &group, actor, temp.path()).expect("start");
        assert!(matches!(
            super::deliver(&home, &group, actor, &event, &cancelled),
            TurnDelivery::Failed(_)
        ));
        assert!(deliver(&home, &group, actor, &event, &cancelled));
        assert!(deliver(&home, &group, actor, &event, &cancelled));
        stop(&group.group_id, &actor.id);
    }

    let events = std::fs::read_to_string(
        store
            .state_dir(&group.group_id)
            .expect("state")
            .join("headless/events.jsonl"),
    )
    .expect("headless events")
    .lines()
    .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("event json"))
    .collect::<Vec<_>>();
    let mut keys = std::collections::HashSet::new();
    for actor in &group.actors {
        let mut deltas = Vec::new();
        let mut completed = Vec::new();
        let mut requests = Vec::new();
        let mut terminals = Vec::new();
        for row in events.iter().filter(|row| row["actor_id"] == actor.id) {
            let data = &row["data"];
            match row["type"].as_str().expect("event kind") {
                "headless.turn.started" => {
                    assert_eq!(data["session_id"], "fake-session");
                    requests.push(data["request_id"].as_u64().expect("request number"));
                }
                "headless.message.delta" => deltas.push(data["delta"].as_str().expect("delta")),
                "headless.message.completed" => {
                    completed.push(data["text"].as_str().expect("text"))
                }
                "headless.turn.failed" | "headless.turn.completed" => {
                    terminals.push(data["status"].as_str().expect("status"));
                }
                _ => continue,
            }
            assert_eq!(data["event_id"], event.id);
            assert!(keys.insert(row["dedupe_key"].as_str().expect("dedupe key")));
        }
        assert_eq!(requests, [3, 4]);
        assert_eq!(terminals, ["failed", "completed"]);
        assert_eq!(deltas, ["partial", "complete"]);
        assert_eq!(completed, ["partial", "complete"]);
    }
}

#[cfg(unix)]
#[test]
fn credential_failure_is_structured_secret_free_and_stops_runtime() {
    for (message, code, expected) in [
        (
            "no API key for DEEPSEEK_API_KEY",
            "credential_unavailable",
            "DeepSeek API credential is not configured",
        ),
        (
            "Internal error: turn failed: Invalid token",
            "credential_rejected",
            "DeepSeek API credential was rejected",
        ),
        (
            "Incorrect API key provided for DEEPSEEK_API_KEY",
            "credential_rejected",
            "DeepSeek API credential was rejected",
        ),
        (
            "Internal error: turn failed: Authentication Fails, Your api key: fixture-key is invalid",
            "credential_rejected",
            "DeepSeek API credential was rejected",
        ),
        (
            "Internal error: turn failed: Unauthorized",
            "credential_rejected",
            "DeepSeek API credential was rejected",
        ),
        (
            r#"Internal error: turn failed: 401: {"message":"Unauthorized"}"#,
            "credential_rejected",
            "DeepSeek API credential was rejected",
        ),
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("deepseek credential", "").expect("group");
        let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":%s,"data":"diagnostic=should-not-leak"}}\n' "${rid:-3}" "$TEST_FAILURE_JSON"
fi
done"#;
        let mut actor = Actor::new("deepseek");
        actor.runtime = ActorRuntime::Deepseek;
        actor.command = vec!["sh".into(), "-c".into(), script.into()];
        actor.env.insert(
            "TEST_FAILURE_JSON".into(),
            serde_json::json!(message).to_string(),
        );
        group.actors.push(actor.clone());
        store.save(&group).expect("save");
        start(&home, &group, &actor, temp.path()).expect("start");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
            .as_object()
            .cloned()
            .expect("event data");

        let TurnDelivery::Failed(reason) =
            super::deliver(&home, &group, &actor, &event, &AtomicBool::new(false))
        else {
            panic!("expected typed credential failure");
        };
        assert_eq!(reason.code.as_deref(), Some(code));
        assert!(reason.text.contains(expected));
        assert!(!running(&group.group_id, &actor.id));
        assert_eq!(
            crate::ops::group_runtime::status(&home, &group)["running_actor_count"],
            0
        );
        let stopped = observed_actor(&home, &group, &actor.id);
        assert_eq!(stopped["running"], false);
        assert_eq!(stopped["effective_working_state"], "stopped");
        assert!(stopped["effective_working_updated_at"].is_null());
        assert!(stopped["effective_active_task_id"].is_null());
        assert!(manual_restart_required(&home, &group, &actor));
        let events = std::fs::read_to_string(
            store
                .state_dir(&group.group_id)
                .expect("state")
                .join("headless/events.jsonl"),
        )
        .expect("headless events");
        assert!(events.contains(code));
        assert!(events.contains("environment"));
        assert!(events.contains(expected));
        assert!(!events.contains("should-not-leak"));
        assert!(!events.contains("fixture-key"));
        stop(&group.group_id, &actor.id);
    }
}

#[cfg(unix)]
#[test]
fn unknown_provider_error_keeps_diagnostic_but_redacts_launch_secrets() {
    let temp = tempfile::tempdir().expect("isolated fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("deepseek diagnostic", "").expect("group");
    let script = r#"attempt=0
while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  attempt=$((attempt + 1))
  if [ "$attempt" -eq 1 ]; then
    printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"HTTP 404 model fixture_private_model was not found; key fixture_old_key","data":{"nested":["fixture_private_model", "fixture_old_key"]}}}\n' "${rid:-3}"
  else
    printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"max_tokens","detail":"fixture_old_key"}}\n' "${rid:-3}"
  fi
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    actor
        .env
        .insert("DEEPSEEK_API_KEY".into(), "fixture_old_key".into());
    actor
        .env
        .insert("DEEPSEEK_MODEL".into(), "fixture_private_model".into());
    group.actors.push(actor.clone());
    store.save(&group).expect("save");
    start_with_private_values(
        &home,
        &group,
        &actor,
        temp.path(),
        vec!["fixture_private_model".into()],
    )
    .expect("start fake ACP");
    crate::ops::actor_secrets::replace(
        &home,
        &group.group_id,
        &actor.id,
        [("DEEPSEEK_API_KEY".into(), "fixture_new_key".into())].into(),
    )
    .expect("change saved key while actor runs");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");
    let reason = match super::deliver(&home, &group, &actor, &event, &AtomicBool::new(false)) {
        TurnDelivery::Failed(reason) => reason,
        other => panic!("expected provider failure, got {other:?}"),
    };
    assert!(reason.text.contains("HTTP 404 model"));
    assert!(reason.text.contains("was not found"));
    assert!(reason.text.contains("[redacted]"));
    assert_eq!(reason.code, None);
    assert!(!manual_restart_required(&home, &group, &actor));
    assert!(running(&group.group_id, &actor.id));
    let failure = observed_actor(&home, &group, &actor.id);
    assert_eq!(failure["effective_working_state"], "error");
    assert_eq!(failure["effective_working_reason"], reason.text);
    assert!(failure["effective_active_task_id"].is_null());
    crate::ops::runtime_delivery::append_state(
        &home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
        &event.id,
        "deepseek",
        crate::ops::runtime_delivery::DeliveryOutcome::Failed(&reason.text),
    )
    .expect("write delivery reason");
    assert!(matches!(
        super::deliver(&home, &group, &actor, &event, &AtomicBool::new(false)),
        TurnDelivery::Failed(_)
    ));
    let journal = std::fs::read_to_string(
        store
            .state_dir(&group.group_id)
            .expect("state")
            .join("headless/events.jsonl"),
    )
    .expect("headless events");
    assert!(journal.contains("max_tokens"));
    let events = journal
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("journal entry"))
        .filter(|event| event["type"] == "headless.turn.failed")
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(failure["effective_working_updated_at"], events[0]["ts"]);
    assert_eq!(
        failure["effective_working_reason"],
        events[0]["data"]["error"]["message"]
    );
    let no_diagnostic = observed_actor(&home, &group, &actor.id);
    assert_eq!(
        no_diagnostic["effective_working_reason"],
        "headless_turn_failed"
    );
    assert_eq!(
        no_diagnostic["effective_working_updated_at"],
        events[1]["ts"]
    );
    for path in [
        store
            .state_dir(&group.group_id)
            .expect("state")
            .join("headless/events.jsonl"),
        store.ledger_path(&group.group_id).expect("ledger"),
    ] {
        let contents = std::fs::read_to_string(path).expect("persisted events");
        assert!(contents.contains("HTTP 404 model"));
        assert!(!contents.contains("fixture_old_key"));
        assert!(!contents.contains("fixture_private_model"));
    }
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
#[test]
fn context_overflow_is_structured_and_requires_manual_restart() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store
        .create("deepseek context overflow", "")
        .expect("group");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
else
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"This model request failed","data":"maximum context length is 1048576 tokens; diagnostic=should-not-leak"}}\n' "${rid:-3}"
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save");
    start(&home, &group, &actor, temp.path()).expect("start");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");

    assert!(!deliver(
        &home,
        &group,
        &actor,
        &event,
        &AtomicBool::new(false),
    ));
    assert!(!running(&group.group_id, &actor.id));
    assert!(manual_restart_required(&home, &group, &actor));
    let events = std::fs::read_to_string(
        store
            .state_dir(&group.group_id)
            .expect("state")
            .join("headless/events.jsonl"),
    )
    .expect("headless events");
    assert!(events.contains("context_window_exceeded"));
    assert!(events.contains("context"));
    assert!(events.contains("restart the actor to create a fresh session"));
    assert!(!events.contains("should-not-leak"));
    stop(&group.group_id, &actor.id);
    assert!(manual_restart_required(&home, &group, &actor));
    start(&home, &group, &actor, temp.path()).expect("explicit restart");
    assert!(!manual_restart_required(&home, &group, &actor));
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
#[test]
fn fake_acp_output_append_failure_does_not_report_delivery_success() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("deepseek append failure", "").expect("group");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
elif printf '%s' "$line" | grep -q '"method":"session/cancel"'; then
  :
else
  printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fake-session","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}'
  rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "${rid:-3}"
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save");
    start(&home, &group, &actor, temp.path()).expect("start");
    let state = store.state_dir(&group.group_id).expect("state");
    std::fs::create_dir_all(&state).expect("state dir");
    std::fs::write(state.join("headless"), b"not a directory").expect("failure fixture");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");
    let cancelled = AtomicBool::new(false);
    assert!(!deliver(&home, &group, &actor, &event, &cancelled));
    assert!(running(&group.group_id, &actor.id));
    std::fs::remove_file(state.join("headless")).expect("remove failure fixture");
    assert!(deliver(&home, &group, &actor, &event, &cancelled));
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
#[test]
fn unconfirmed_cancel_stops_supervisor_after_durable_write_failure() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("deepseek cancel failure", "").expect("group");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
elif printf '%s' "$line" | grep -q '"method":"session/new"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save");
    start(&home, &group, &actor, temp.path()).expect("start");
    let state = store.state_dir(&group.group_id).expect("state");
    std::fs::create_dir_all(&state).expect("state dir");
    std::fs::write(state.join("headless"), b"not a directory").expect("failure fixture");
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "user".into();
    event.data = serde_json::json!({"to":["deepseek"],"text":"hello"})
        .as_object()
        .cloned()
        .expect("event data");
    assert!(!deliver(
        &home,
        &group,
        &actor,
        &event,
        &AtomicBool::new(false),
    ));
    assert!(!running(&group.group_id, &actor.id));
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
#[test]
fn cancelled_terminal_is_not_completed_or_delivered() {
    let temp = tempfile::tempdir().expect("isolated fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("DeepSeek cancelled turn", "").expect("group");
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.command = vec!["sh".into(), "-c".into(), r#"
while IFS= read -r line; do
case "$line" in
 *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fixture"}}}' ;;
 *'"method":"session/new"'*) printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}' ;;
 *'"method":"session/prompt"'*)
    rid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
    printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"cancelled"}}\n' "$rid"
    exec 0<&-
    touch fixture-input-closed
    exec sleep 60 ;;
esac
done
"#.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    start(&home, &group, &actor, temp.path()).expect("start fixture");
    let message = || {
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event
            .data
            .insert("to".into(), serde_json::json!([actor.id]));
        event
            .data
            .insert("text".into(), serde_json::json!("fixture"));
        event
    };
    let event = message();
    let cancelled = AtomicBool::new(false);
    assert_eq!(
        super::deliver(&home, &group, &actor, &event, &cancelled),
        TurnDelivery::Incomplete
    );
    let state = observed_actor(&home, &group, &actor.id);
    let path = store
        .state_dir(&group.group_id)
        .expect("state")
        .join("headless/events.jsonl");
    let journal = std::fs::read_to_string(&path).expect("journal");
    let terminal: serde_json::Value =
        serde_json::from_str(journal.lines().last().expect("terminal")).expect("event");
    assert_eq!(terminal["type"], "headless.turn.cancelled");
    assert_eq!(terminal["data"]["status"], "cancelled");
    assert!(terminal["data"]["error"].is_null());
    assert_eq!(state["effective_working_state"], "idle");
    assert_eq!(state["effective_working_updated_at"], terminal["ts"]);

    let next = message();
    cancelled.store(true, Ordering::Release);
    assert_eq!(
        super::deliver(&home, &group, &actor, &next, &cancelled),
        TurnDelivery::Incomplete
    );
    let before_write = observed_actor(&home, &group, &actor.id);
    assert_eq!(before_write["effective_working_updated_at"], terminal["ts"]);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !temp.path().join("fixture-input-closed").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "fixture never closed its input"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    cancelled.store(false, Ordering::Release);
    assert_eq!(
        super::deliver(&home, &group, &actor, &next, &cancelled),
        TurnDelivery::Incomplete
    );
    let after_failed_write = observed_actor(&home, &group, &actor.id);
    assert_eq!(after_failed_write["running"], true);
    assert_eq!(after_failed_write["effective_working_state"], "unknown");
    assert!(after_failed_write["effective_working_updated_at"].is_null());
    assert_eq!(std::fs::read_to_string(path).expect("journal"), journal);
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
fn start_standby_deepseek(title: &str) -> (tempfile::TempDir, HomeLayout, GroupDoc, Actor) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create(title, "").expect("group");
    let script = r#"while IFS= read -r line; do
if printf '%s' "$line" | grep -q '"method":"initialize"'; then
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}'
else
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake-session"}}'
fi
done"#;
    let mut actor = Actor::new("deepseek");
    actor.runtime = ActorRuntime::Deepseek;
    actor.runner = cccc_contracts::RunnerKind::Headless;
    actor.command = vec!["sh".into(), "-c".into(), script.into()];
    group.actors.push(actor.clone());
    store.save(&group).expect("save");
    start(&home, &group, &actor, temp.path()).expect("start");
    (temp, home, group, actor)
}

#[cfg(unix)]
#[test]
fn self_reported_status_does_not_substitute_for_a_deepseek_turn() {
    let (_temp, home, group, actor) = start_standby_deepseek("self-reported DeepSeek status");
    let written = crate::handle_request(
        &home,
        &cccc_contracts::DaemonRequest {
            v: 1,
            op: "headless_set_status".into(),
            args: serde_json::json!({
                "group_id": group.group_id, "actor_id": actor.id, "by": actor.id,
                "status": "idle", "task_id": "self-reported-task"
            })
            .as_object()
            .expect("arguments")
            .clone(),
        },
    );
    let listed = observed_actor(&home, &group, &actor.id);
    stop(&group.group_id, &actor.id);

    assert!(written.ok, "{:?}", written.error);
    assert_eq!(written.result["state"]["status"], "idle");
    assert_eq!(written.result["state"]["task_id"], "self-reported-task");
    assert_eq!(listed["running"], true);
    assert_eq!(listed["effective_working_state"], "unknown");
    assert_eq!(
        listed["effective_working_reason"],
        "headless_running_state_unknown"
    );
    assert!(listed["effective_working_updated_at"].is_null());
    assert!(listed["effective_active_task_id"].is_null());
}

#[cfg(unix)]
#[test]
fn running_query_does_not_wait_for_the_supervisor_turn_lock() {
    let (_temp, _home, group, actor) = start_standby_deepseek("deepseek nonblocking status");
    let key = (group.group_id.clone(), actor.id.clone());
    let holder = sessions()
        .read()
        .expect("sessions")
        .get(&key)
        .cloned()
        .expect("holder");
    let guard = holder.supervisor.lock().expect("turn lock");
    holder.observe_turn_start("nonblocking:turn", "one".into());
    let started = std::time::Instant::now();
    assert!(running(&group.group_id, &actor.id));
    let observed = running_turn(&group.group_id, &actor)
        .flatten()
        .expect("turn");
    assert_eq!(observed.task_id.as_deref(), Some("nonblocking:turn"));
    assert_eq!(observed.updated_at, "one");
    assert!(started.elapsed() < std::time::Duration::from_millis(50));
    let owner_view = owned_turn(
        &group.group_id,
        &actor.id,
        &actor.created_at,
        &holder.generation,
    )
    .expect("observed owner generation");
    assert_eq!(owner_view.task_id, observed.task_id);
    assert!(
        owned_turn(
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "old-generation"
        )
        .is_none()
    );
    let recreated = Actor {
        created_at: "different-member-creation".into(),
        ..actor.clone()
    };
    assert!(matches!(
        running_turn(&group.group_id, &recreated),
        Some(None)
    ));
    assert!(
        owned_turn(
            &group.group_id,
            &actor.id,
            &recreated.created_at,
            &holder.generation
        )
        .is_none()
    );
    drop(guard);
    stop(&group.group_id, &actor.id);
}

#[cfg(unix)]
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
    // A busy protocol lock must not make a read projection wait or switch roots.
    let holder = sessions()
        .read()
        .expect("sessions")
        .get(&(group.group_id.clone(), actor.id.clone()))
        .cloned()
        .expect("owner");
    let turn = holder.supervisor.lock().expect("active turn");
    assert_eq!(show().result["effective_scope"]["path"], json!(roots[0]));
    drop(turn);
    stop(&group.group_id, &actor.id);
    assert_eq!(
        show().result["effective_scope"],
        json!({"path":roots[1],"scope_key":"scope_b","source":"actor_default"})
    );
    start(&home, &group, &actor, &roots[1]).expect("next fixture launch");
    assert_eq!(show().result["effective_scope"]["path"], json!(roots[1]));
    assert_eq!(
        std::fs::read_to_string(roots[1].join("physical-cwd.txt"))
            .expect("next physical cwd")
            .trim(),
        roots[1].to_string_lossy()
    );
}
