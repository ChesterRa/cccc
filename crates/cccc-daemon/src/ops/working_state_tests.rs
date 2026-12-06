use super::working_state::fields;
use cccc_contracts::{
    Actor, ActorRuntime, DaemonRequest, RunnerKind, RuntimeMode, RuntimeStateSource,
};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use serde_json::{Map, Value, json};

#[test]
fn stopped_actor_listing_uses_the_configured_surface_without_starting_work() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path()).expect("fixture home");
    home.initialize().expect("initialize fixture home");
    let store = GroupStore::new(home.clone()).expect("fixture store");
    let mut group = store.create("Stopped surfaces", "").expect("fixture group");
    let cases = [
        (ActorRuntime::Pi, RuntimeMode::Default, "headless"),
        (ActorRuntime::Antigravity, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Auggie, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Copilot, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Cursor, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Devin, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Kimi, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Kiro, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Hermes, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Droid, RuntimeMode::Acp, "headless"),
        (ActorRuntime::Kiro, RuntimeMode::Default, "pty"),
        (ActorRuntime::Hermes, RuntimeMode::Default, "pty"),
        (ActorRuntime::Droid, RuntimeMode::Default, "pty"),
        (ActorRuntime::Kimi, RuntimeMode::Default, "pty"),
        (ActorRuntime::Auggie, RuntimeMode::Default, "pty"),
        (ActorRuntime::Claude, RuntimeMode::Default, "pty"),
        (ActorRuntime::Codex, RuntimeMode::Default, "pty"),
        (ActorRuntime::Deepseek, RuntimeMode::Default, "headless"),
        (ActorRuntime::WebModel, RuntimeMode::Default, "headless"),
    ];
    for (index, (runtime, mode, _)) in cases.iter().enumerate() {
        let mut actor = Actor::new(format!("stopped-{index}"));
        actor.runtime = *runtime;
        actor.runtime_mode = *mode;
        group.actors.push(actor);
    }
    store.save(&group).expect("save stopped actors");
    let request = DaemonRequest {
        v: 1,
        op: "actor_list".into(),
        args: Map::new(),
    };
    let values = super::actor_listing::list(&home, &group, &request)
        .expect("list configured stopped surfaces");
    assert_eq!(values.len(), cases.len());
    for (value, (_, _, runner)) in values.iter().zip(cases) {
        assert_eq!(value["runner"], runner, "{}", value["id"]);
        assert_eq!(value["runner_effective"], runner, "{}", value["id"]);
        assert_eq!(value["running"], false);
        assert_eq!(value["pid"], serde_json::Value::Null);
        assert_eq!(value["effective_working_state"], "stopped");
        assert!(value["pty_last_output_at"].is_null());
        assert!(value["pty_quiet_seconds"].is_null());
        assert!(
            super::local_headless::structured_state(
                &group.group_id,
                value["id"].as_str().expect("actor ID")
            )
            .is_none()
        );
    }
}

#[test]
fn claude_state_comes_only_from_its_managed_session() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let group_id = "g_claude_projection";
    let mut actor = Actor::new("peer1");
    actor.runtime = ActorRuntime::Claude;
    actor.runtime_state_source = RuntimeStateSource::ManagedSession;

    let state = fields(&home, &actor, group_id, true, "pty");
    assert_eq!(state["effective_working_state"], "waiting");
    assert_eq!(
        state["effective_working_reason"],
        "managed_agent_session_pending"
    );
}

#[test]
fn pending_managed_session_and_structured_runtime_have_distinct_states() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let mut claude = Actor::new("peer1");
    claude.runtime = ActorRuntime::Claude;
    let state = fields(&home, &claude, "g_test", true, "pty");
    assert_eq!(state["effective_working_state"], "waiting");
    assert_eq!(
        state["effective_working_reason"],
        "managed_agent_session_pending"
    );

    let mut custom = Actor::new("peer1");
    custom.runtime = ActorRuntime::Custom;
    custom.runner = RunnerKind::Headless;
    let state = fields(&home, &custom, "g_test", true, "headless");
    assert_eq!(state["effective_working_state"], "unknown");
    assert_eq!(
        state["effective_working_reason"],
        "headless_running_state_unknown"
    );
    assert!(state["effective_working_updated_at"].is_null());
    assert!(state["effective_active_task_id"].is_null());
    assert!(state["pty_last_output_at"].is_null());
    assert!(state["pty_quiet_seconds"].is_null());
}

fn deepseek_turn_fixture() -> (tempfile::TempDir, HomeLayout, GroupDoc, Actor) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("DeepSeek turns", "").expect("group");
    let mut actor = Actor::new("deepseek-actor");
    actor.runtime = ActorRuntime::Deepseek;
    group.actors.push(actor.clone());
    store.save(&group).expect("save group");
    (temp, home, group, actor)
}

fn append_deepseek_turn(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    kind: &str,
    data: Value,
) {
    let turn_id = data["turn_id"].as_str().unwrap_or_default();
    super::deepseek_runtime::append_turn_event(
        home,
        group,
        actor,
        kind,
        data.as_object().cloned().expect("event data"),
        Some(&format!("test:{kind}:{turn_id}")),
    )
    .expect("append turn event");
}

fn turn_started(turn_id: &str) -> Value {
    json!({
        "event_id": "event-1",
        "turn_id": turn_id,
        "session_id": "session-1",
        "request_id": 1,
        "status": "started"
    })
}

#[test]
fn deepseek_without_turn_events_reports_unknown() {
    let (_temp, home, group, actor) = deepseek_turn_fixture();

    let state = fields(&home, &actor, &group.group_id, true, "headless");
    assert_eq!(state["effective_working_state"], "unknown");
    assert_eq!(
        state["effective_working_reason"],
        "headless_running_state_unknown"
    );
    assert!(state["effective_working_updated_at"].is_null());
    assert!(state["effective_active_task_id"].is_null());
}

#[test]
fn deepseek_turn_started_reports_working() {
    let (_temp, home, group, actor) = deepseek_turn_fixture();
    append_deepseek_turn(
        &home,
        &group,
        &actor,
        "headless.turn.started",
        turn_started("turn-1"),
    );

    let state = fields(&home, &actor, &group.group_id, true, "headless");
    assert_eq!(state["effective_working_state"], "working");
    assert_eq!(state["effective_working_reason"], "headless_turn_active");
    assert!(state["effective_working_updated_at"].is_string());
    assert!(state["effective_active_task_id"].is_null());
}

#[test]
fn deepseek_turn_completed_reports_idle() {
    let (_temp, home, group, actor) = deepseek_turn_fixture();
    append_deepseek_turn(
        &home,
        &group,
        &actor,
        "headless.turn.started",
        turn_started("turn-1"),
    );
    append_deepseek_turn(
        &home,
        &group,
        &actor,
        "headless.turn.completed",
        json!({
            "event_id": "event-1",
            "turn_id": "turn-1",
            "session_id": "session-1",
            "request_id": 1,
            "result": {"stopReason": "end_turn"},
            "error": null,
            "status": "completed"
        }),
    );

    let state = fields(&home, &actor, &group.group_id, true, "headless");
    let record = super::runtime_state::actor_state(&home, &group.group_id, &actor.id)
        .expect("runtime record");
    assert_eq!(state["effective_working_state"], "idle");
    assert_eq!(state["effective_working_reason"], "headless_turn_idle");
    assert_eq!(
        state["effective_working_updated_at"],
        record["last_turn_end"]
    );
    assert!(record["last_turn_end"].is_string());
    assert!(record["last_turn_error"].is_null());
    assert!(state["effective_active_task_id"].is_null());
}

#[test]
fn deepseek_turn_failed_reports_idle_with_error() {
    let (_temp, home, group, actor) = deepseek_turn_fixture();
    append_deepseek_turn(
        &home,
        &group,
        &actor,
        "headless.turn.started",
        turn_started("turn-1"),
    );
    append_deepseek_turn(
        &home,
        &group,
        &actor,
        "headless.turn.failed",
        json!({
            "event_id": "event-1",
            "turn_id": "turn-1",
            "session_id": "session-1",
            "request_id": 1,
            "result": null,
            "error": {"code": "provider_error", "message": "provider refused"},
            "status": "failed"
        }),
    );

    let state = fields(&home, &actor, &group.group_id, true, "headless");
    let record = super::runtime_state::actor_state(&home, &group.group_id, &actor.id)
        .expect("runtime record");
    assert_eq!(state["effective_working_state"], "idle");
    assert_eq!(state["effective_working_reason"], "provider refused");
    assert_eq!(
        state["effective_working_updated_at"],
        record["last_turn_end"]
    );
    assert_eq!(record["last_turn_error"]["message"], "provider refused");
    assert!(state["effective_active_task_id"].is_null());
}

#[test]
fn deepseek_statuses_without_a_turn_event_report_unknown() {
    for status in ["waiting", "stopped"] {
        let (_temp, home, group, actor) = deepseek_turn_fixture();
        super::runtime_state::record_headless_turn(&home, &group, &actor.id, status, "", "", None)
            .expect("runtime status");
        let state = fields(&home, &actor, &group.group_id, true, "headless");
        assert_eq!(state["effective_working_state"], "unknown");
        assert_eq!(
            state["effective_working_reason"],
            "headless_running_state_unknown"
        );
    }
}

/// Terminal output is an observation for display. It never decides the working
/// state, because output does not establish whether a process is working.
#[cfg(unix)]
mod terminal_output {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const ACTOR_ID: &str = "peer1";
    /// Prints once, then computes without writing anything.
    const QUIET_WORK: &str = "printf 'computing\\n'; while :; do :; done";
    /// A prompt that keeps redrawing while it waits for an answer.
    const NOISY_PROMPT: &str = "while :; do printf 'Continue? [y/N] \\r'; sleep 0.2; done";
    const PRINT_THEN_SLEEP: &str = "printf 'done\\n'; exec sleep 30";

    struct StopOnDrop(String);

    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            let _ = cccc_runtime::stop(&self.0, ACTOR_ID);
        }
    }

    fn start_terminal(group_id: &str, cwd: &Path, script: &str) -> StopOnDrop {
        cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: group_id.into(),
            actor_id: ACTOR_ID.into(),
            runner: RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), script.into()],
            cwd: cwd.into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        })
        .expect("start terminal process");
        StopOnDrop(group_id.into())
    }

    fn custom_actor() -> Actor {
        let mut actor = Actor::new(ACTOR_ID);
        actor.runtime = ActorRuntime::Custom;
        actor
    }

    fn still_running(group_id: &str) -> bool {
        cccc_runtime::status(group_id, ACTOR_ID).is_ok_and(|status| status.running)
    }

    fn quiet_seconds(state: &Map<String, Value>) -> u64 {
        state["pty_quiet_seconds"].as_u64().unwrap_or(0)
    }

    /// Polls until the daemon has seen terminal output, or until the working
    /// state leaves "unknown" so that the caller's assertion reports it.
    fn observe_output(home: &HomeLayout, actor: &Actor, group_id: &str) -> Map<String, Value> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = fields(home, actor, group_id, true, "pty");
            let last_output = state.get("pty_last_output_at");
            if last_output.is_some_and(Value::is_string)
                || state["effective_working_reason"] != "pty_running_state_unknown"
                || Instant::now() >= deadline
            {
                return state;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn assert_unknown_state(state: &Map<String, Value>) {
        assert_eq!(state["effective_working_state"], "waiting", "{state:?}");
        assert_eq!(
            state["effective_working_reason"], "pty_running_state_unknown",
            "{state:?}"
        );
        assert!(state["effective_working_updated_at"].is_null());
        assert!(state["idle_seconds"].is_null());
    }

    #[test]
    fn actor_list_observations_follow_only_the_current_terminal_session() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("Output observations", "").expect("group");
        group.actors.push(custom_actor());
        store.save(&group).expect("save actor");
        let request = DaemonRequest {
            v: 1,
            op: "actor_list".into(),
            args: serde_json::json!({"group_id":group.group_id,"by":"user"})
                .as_object()
                .expect("args")
                .clone(),
        };
        let list = || {
            let response = crate::handle_request(&home, &request);
            assert!(response.ok, "{:?}", response.error);
            response.result["actors"][0].clone()
        };
        let stopped = list();
        assert_eq!(stopped["running"], false);
        assert!(stopped["pty_last_output_at"].is_null());
        assert!(stopped["pty_quiet_seconds"].is_null());
        assert!(!still_running(&group.group_id));

        let terminal = start_terminal(&group.group_id, temp.path(), PRINT_THEN_SLEEP);
        let deadline = Instant::now() + Duration::from_secs(10);
        let observed = loop {
            let value = list();
            if value["pty_last_output_at"].is_string() || Instant::now() >= deadline {
                break value;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        chrono::DateTime::parse_from_rfc3339(
            observed["pty_last_output_at"]
                .as_str()
                .expect("last output"),
        )
        .expect("RFC 3339 timestamp");
        assert!(observed["pty_quiet_seconds"].is_u64());
        assert_unknown_state(observed.as_object().expect("actor"));

        drop(terminal);
        let stopped = list();
        assert_eq!(stopped["running"], false);
        assert!(stopped["pty_last_output_at"].is_null());
        assert!(stopped["pty_quiet_seconds"].is_null());

        let _silent = start_terminal(&group.group_id, temp.path(), "exec sleep 30");
        let fresh = list();
        assert_eq!(fresh["running"], true);
        assert!(fresh["pty_last_output_at"].is_null());
        assert!(fresh["pty_quiet_seconds"].is_null());
        assert_unknown_state(fresh.as_object().expect("actor"));
    }

    #[test]
    fn quiet_ongoing_work_keeps_the_working_state_unknown() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_pty_quiet_work";
        let _stop = start_terminal(group_id, temp.path(), QUIET_WORK);
        let actor = custom_actor();

        let observed = observe_output(&home, &actor, group_id);
        assert_unknown_state(&observed);
        assert!(observed["pty_last_output_at"].is_string(), "{observed:?}");

        // The process keeps computing but writes nothing more.
        let deadline = Instant::now() + Duration::from_secs(10);
        let quiet = loop {
            let state = fields(&home, &actor, group_id, true, "pty");
            assert_unknown_state(&state);
            if quiet_seconds(&state) >= 1 || Instant::now() >= deadline {
                break state;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(quiet_seconds(&quiet) >= 1, "{quiet:?}");
        assert!(still_running(group_id));
    }

    #[test]
    fn noisy_input_waiting_keeps_the_working_state_unknown() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_pty_noisy_prompt";
        let _stop = start_terminal(group_id, temp.path(), NOISY_PROMPT);
        let actor = custom_actor();

        let observed = observe_output(&home, &actor, group_id);
        assert_unknown_state(&observed);
        let first_output = observed["pty_last_output_at"].clone();
        assert!(first_output.is_string(), "{observed:?}");

        // The prompt keeps printing while it waits; the state stays unknown.
        let deadline = Instant::now() + Duration::from_secs(10);
        let later = loop {
            let state = fields(&home, &actor, group_id, true, "pty");
            assert_unknown_state(&state);
            if state["pty_last_output_at"] != first_output || Instant::now() >= deadline {
                break state;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_ne!(later["pty_last_output_at"], first_output, "{later:?}");
        assert!(still_running(group_id));
    }

    #[test]
    fn print_then_sleep_reports_observations_only() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_pty_print_then_sleep";
        let _stop = start_terminal(group_id, temp.path(), PRINT_THEN_SLEEP);
        let actor = custom_actor();

        let observed = observe_output(&home, &actor, group_id);
        assert_unknown_state(&observed);
        let last_output_at = observed["pty_last_output_at"].clone();
        assert!(last_output_at.is_string(), "{observed:?}");
        assert!(observed["pty_quiet_seconds"].is_u64(), "{observed:?}");

        let deadline = Instant::now() + Duration::from_secs(10);
        let quiet = loop {
            let state = fields(&home, &actor, group_id, true, "pty");
            if quiet_seconds(&state) >= 1 || Instant::now() >= deadline {
                break state;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_unknown_state(&quiet);
        assert!(quiet_seconds(&quiet) >= 1, "{quiet:?}");
        assert_eq!(quiet["pty_last_output_at"], last_output_at);
        assert!(still_running(group_id));
    }

    #[test]
    fn a_new_terminal_session_starts_without_observations() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_pty_session_reset";
        let actor = custom_actor();
        let first = start_terminal(group_id, temp.path(), PRINT_THEN_SLEEP);
        let observed = observe_output(&home, &actor, group_id);
        assert_unknown_state(&observed);
        assert!(observed["pty_last_output_at"].is_string(), "{observed:?}");
        drop(first);

        let _stop = start_terminal(group_id, temp.path(), "exec sleep 30");
        let fresh = fields(&home, &actor, group_id, true, "pty");
        assert_unknown_state(&fresh);
        assert!(fresh["pty_last_output_at"].is_null(), "{fresh:?}");
        assert!(fresh["pty_quiet_seconds"].is_null(), "{fresh:?}");
    }

    #[test]
    fn a_managed_session_keeps_precedence_over_terminal_output() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_pty_managed_session";
        let mut actor = Actor::new(ACTOR_ID);
        actor.runtime = ActorRuntime::Claude;
        actor.runtime_state_source = RuntimeStateSource::ManagedSession;
        let _stop = start_terminal(group_id, temp.path(), PRINT_THEN_SLEEP);

        let deadline = Instant::now() + Duration::from_secs(10);
        let state = loop {
            let state = fields(&home, &actor, group_id, true, "pty");
            let last_output = state.get("pty_last_output_at");
            if last_output.is_some_and(Value::is_string) || Instant::now() >= deadline {
                break state;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(state["effective_working_state"], "waiting", "{state:?}");
        assert_eq!(
            state["effective_working_reason"],
            "managed_agent_session_pending"
        );
        assert!(state["pty_last_output_at"].is_string(), "{state:?}");
    }

    #[test]
    fn antigravity_pty_projects_hook_working_and_idle_state_for_mail_notices() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let group_id = "g_agy_hook_working_state";
        let mut actor = Actor::new(ACTOR_ID);
        actor.runtime = ActorRuntime::Antigravity;
        actor.runner = RunnerKind::Pty;
        let _stop = start_terminal(group_id, temp.path(), "exec sleep 30");
        let status = cccc_runtime::status(group_id, ACTOR_ID).expect("terminal status");

        // Before hooks report anything, Antigravity PTY stays conservative.
        let before = fields(&home, &actor, group_id, true, "pty");
        assert_unknown_state(&before);
        assert!(!super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        let launch_id = "agy-launch-1";
        let state_file =
            cccc_core::antigravity_hook::state_file_path(&home, group_id, ACTOR_ID, launch_id);
        cccc_core::antigravity_hook::record_launch(
            &home,
            group_id,
            ACTOR_ID,
            launch_id,
            status.pid,
            &status.started_at,
        )
        .expect("record launch");

        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            group_id,
            ACTOR_ID,
            &serde_json::json!({"hookEventName":"SessionStart","conversationId":"c1"}),
        )
        .expect("session start");
        let idle = fields(&home, &actor, group_id, true, "pty");
        assert_eq!(idle["effective_working_state"], "idle");
        assert_eq!(idle["effective_working_reason"], "antigravity_hook");
        assert!(idle["effective_working_updated_at"].is_string());
        assert!(super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            group_id,
            ACTOR_ID,
            &serde_json::json!({"hookEventName":"PreInvocation","conversationId":"c1"}),
        )
        .expect("pre invocation");
        let working = fields(&home, &actor, group_id, true, "pty");
        assert_eq!(working["effective_working_state"], "working");
        assert_eq!(working["effective_working_reason"], "antigravity_hook");
        assert!(!super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        // Stop without fullyIdle: true keeps the actor busy.
        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            group_id,
            ACTOR_ID,
            &serde_json::json!({"hookEventName":"Stop","conversationId":"c1","fullyIdle":false}),
        )
        .expect("stop not fully idle");
        assert_eq!(
            fields(&home, &actor, group_id, true, "pty")["effective_working_state"],
            "working"
        );
        assert!(!super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        // Stop with fullyIdle: true returns the actor to idle.
        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            group_id,
            ACTOR_ID,
            &serde_json::json!({"hookEventName":"Stop","conversationId":"c1","fullyIdle":true}),
        )
        .expect("stop fully idle");
        assert_eq!(
            fields(&home, &actor, group_id, true, "pty")["effective_working_state"],
            "idle"
        );
        assert!(super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        // Switching saved config to ACP for the next launch must not hide the
        // currently running Antigravity PTY's live hook state.
        let mut switched_next_launch = actor.clone();
        switched_next_launch.runtime_mode = RuntimeMode::Acp;
        let live_after_config_change = fields(&home, &switched_next_launch, group_id, true, "pty");
        assert_eq!(live_after_config_change["effective_working_state"], "idle");
        assert_eq!(
            live_after_config_change["effective_working_reason"],
            "antigravity_hook"
        );
    }
}
