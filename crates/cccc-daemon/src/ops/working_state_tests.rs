use super::working_state::fields;
use cccc_contracts::{
    Actor, ActorRuntime, DaemonRequest, RunnerKind, RuntimeMode, RuntimeStateSource,
};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use serde_json::{Map, json};

/// A Group document under `group_id`, for projections that read no Group state.
fn group_doc(group_id: &str) -> GroupDoc {
    GroupDoc {
        group_id: group_id.into(),
        ..super::actor_delivery_render::test_group()
    }
}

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

    let state = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
    let state = fields(&home, &claude, &group_doc("g_test"), true, "pty");
    assert_eq!(state["effective_working_state"], "waiting");
    assert_eq!(
        state["effective_working_reason"],
        "managed_agent_session_pending"
    );

    let mut custom = Actor::new("peer1");
    custom.runtime = ActorRuntime::Custom;
    custom.runner = RunnerKind::Headless;
    let state = fields(&home, &custom, &group_doc("g_test"), true, "headless");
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

/// Web Model members report CCCC's turn: idle without a claimed turn, working on
/// a browser's claimed turn, and interrupted (waiting) on a Dots or Grok turn
/// whose execution is not current. A missing execution record is not current;
/// connector state that cannot be read proves nothing.
#[test]
fn web_model_members_report_their_cccc_turn() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path()).expect("fixture home");
    home.initialize().expect("initialize fixture home");
    let store = GroupStore::new(home.clone()).expect("fixture store");
    let mut group = store.create("Web Model turns", "").expect("fixture group");
    let cases = [
        ("web", ActorRuntime::WebModel, "web_model_turn"),
        ("grok", ActorRuntime::GrokWebModel, "web_model_turn"),
        ("dots", ActorRuntime::ChatgptDots, "dots_event_turn"),
    ];
    for (id, runtime, _) in cases {
        let mut actor = Actor::new(id);
        actor.runtime = runtime;
        actor.runner = RunnerKind::Headless;
        group.actors.push(actor);
    }
    store.save(&group).expect("save Web Model actors");
    let state = |group: &GroupDoc, id: &str, runner: &str| {
        let actor = group
            .actors
            .iter()
            .find(|actor| actor.id == id)
            .expect("actor");
        fields(&home, actor, group, true, runner)
    };
    for (id, _, reason) in cases {
        let state = state(&group, id, "headless");
        assert_eq!(state["effective_working_state"], "idle", "{id}");
        assert_eq!(state["effective_working_reason"], reason, "{id}");
        assert!(state["effective_working_updated_at"].is_null(), "{id}");
        assert!(state["effective_active_task_id"].is_null(), "{id}");
    }

    cccc_core::integration_state::group_update(
        &store,
        &group.group_id,
        "runtime_states",
        |states| {
            for (id, _, _) in cases {
                states[id] = json!({
                    "status": "working",
                    "active_turn_id": format!("turn-{id}"),
                    "updated_at": "2026-12-07T00:00:00Z"
                });
            }
            Ok(())
        },
    )
    .expect("claim a turn for each actor");
    // The projection reads the Group its caller loaded.
    let web = state(&group, "web", "headless");
    assert_eq!(web["effective_working_state"], "idle");
    let group = store.load(&group.group_id).expect("reload the Group");
    let web = state(&group, "web", "headless");
    assert_eq!(web["effective_working_state"], "working");
    assert_eq!(web["effective_working_reason"], "web_model_turn");
    assert_eq!(web["effective_active_task_id"], "turn-web");
    // Browser heartbeats rewrite the stored time, so it is not the claim time.
    assert!(web["effective_working_updated_at"].is_null());
    for (id, reason) in [
        ("grok", "web_model_turn_interrupted"),
        ("dots", "dots_execution_interrupted"),
    ] {
        let state = state(&group, id, "headless");
        assert_eq!(state["effective_working_state"], "waiting", "{id}");
        assert_eq!(state["effective_working_reason"], reason, "{id}");
        assert!(state["effective_active_task_id"].is_null(), "{id}");
        assert!(state["effective_working_updated_at"].is_null(), "{id}");
    }

    // A terminal still running from an earlier runtime keeps the terminal rule.
    let web = state(&group, "web", "pty");
    assert_eq!(web["effective_working_reason"], "pty_running_state_unknown");
    // Connector state that cannot be read proves nothing about a Dots or Grok
    // execution. A browser turn does not depend on it.
    std::fs::write(
        home.root().join("web_model_connectors.yaml"),
        "version: 99\n",
    )
    .expect("write an unreadable connector store");
    for (id, reason) in [
        ("grok", "web_model_turn_state_unavailable"),
        ("dots", "dots_state_unavailable"),
    ] {
        let state = state(&group, id, "headless");
        assert_eq!(state["effective_working_state"], "unknown", "{id}");
        assert_eq!(state["effective_working_reason"], reason, "{id}");
        assert!(state["effective_active_task_id"].is_null(), "{id}");
    }
    assert_eq!(
        state(&group, "web", "headless")["effective_working_state"],
        "working"
    );
}

/// Terminal output is an observation for display. It never decides the working
/// state, because output does not establish whether a process is working.
#[cfg(unix)]
mod terminal_output {
    use super::*;
    use serde_json::Value;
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
            let state = fields(home, actor, &group_doc(group_id), true, "pty");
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
            let state = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
            let state = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
            let state = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
        let fresh = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
            let state = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
    fn a_primary_grok_terminal_keeps_its_state_after_saving_acp_mode() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group_id = "g_grok_retained_terminal";
        let mut actor = Actor::new(ACTOR_ID);
        actor.runtime = ActorRuntime::Grok;
        cccc_runtime::start_actor_with_history(
            cccc_runtime::LaunchSpec {
                group_id: group_id.into(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec!["sleep".into(), "30".into()],
                cwd: temp.path().into(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            cccc_runtime::HistoryConfig {
                path: temp.path().join("terminal.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            cccc_runtime::ActorLaunch {
                runtime: actor.runtime,
                submit: actor.submit,
            },
        )
        .expect("start primary terminal");
        let _stop = StopOnDrop(group_id.into());

        actor.runtime_mode = RuntimeMode::Acp;
        assert!(crate::ops::local_headless::uses_managed_session(&actor));
        assert_unknown_state(&fields(&home, &actor, &group_doc(group_id), true, "pty"));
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
        let before = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
        let idle = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
        let working = fields(&home, &actor, &group_doc(group_id), true, "pty");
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
            fields(&home, &actor, &group_doc(group_id), true, "pty")["effective_working_state"],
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
            fields(&home, &actor, &group_doc(group_id), true, "pty")["effective_working_state"],
            "idle"
        );
        assert!(super::super::working_state::ready_for_mail_notice(
            &home, group_id, ACTOR_ID
        ));

        // Switching saved config to ACP for the next launch must not hide the
        // currently running Antigravity PTY's live hook state.
        let mut switched_next_launch = actor.clone();
        switched_next_launch.runtime_mode = RuntimeMode::Acp;
        let live_after_config_change = fields(
            &home,
            &switched_next_launch,
            &group_doc(group_id),
            true,
            "pty",
        );
        assert_eq!(live_after_config_change["effective_working_state"], "idle");
        assert_eq!(
            live_after_config_change["effective_working_reason"],
            "antigravity_hook"
        );
    }
}
