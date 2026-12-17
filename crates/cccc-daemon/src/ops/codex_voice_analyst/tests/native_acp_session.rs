use super::super::*;
use cccc_contracts::RuntimeMode;
use serde_json::json;
use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

fn fixture(runtime: ActorRuntime) -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let program = temp.path().join(native_acp::name(runtime));
    std::fs::write(&program, include_str!("native_acp_fixture.py")).expect("script");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).expect("executable");
    (temp, home, program.to_string_lossy().into_owned())
}
fn environment(root: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "HOME".into(),
            root.join("provider").to_string_lossy().into_owned(),
        ),
        (
            "XDG_CONFIG_HOME".into(),
            root.join("provider/config").to_string_lossy().into_owned(),
        ),
        (
            "XDG_DATA_HOME".into(),
            root.join("provider/data").to_string_lossy().into_owned(),
        ),
        ("ACP_FIXTURE_CLI".into(), "/bin/true".into()),
    ])
}
async fn terminal(events: &mut broadcast::Receiver<AnalystEvent>) -> Value {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let event = events.recv().await.expect("event");
            if event.message["method"] == "turn/completed" {
                return event.message;
            }
        }
    })
    .await
    .expect("completion")
}
async fn wait_interaction(session: &AnalystSession) -> Value {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let Some(request) = session.permissions().first() {
                return request.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("interaction")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_model_is_applied_after_both_new_and_load_and_rejection_is_visible() {
    for (runtime, requested, selected, method, field) in [
        (
            ActorRuntime::Auggie,
            "fixture-model",
            "fixture-model[fast=true]",
            "session/set_model",
            "modelId",
        ),
        (
            ActorRuntime::Devin,
            "Fixture model",
            "fixture-model-medium",
            "session/set_config_option",
            "value",
        ),
    ] {
        let (temp, home, program) = fixture(runtime);
        let mut config = LaunchConfig::new(temp.path());
        config.runtime = runtime;
        config.runtime_mode = RuntimeMode::Acp;
        config.command = vec![program, "--model".into(), requested.into()];
        config.environment = environment(temp.path());
        let session = AnalystSession::launch(&home, config.clone())
            .await
            .expect("new");
        let id = session.thread_id().to_owned();
        cccc_core::fs::write_json(
            &home.daemon_dir().join("codex_voice_analyst.json"),
            &json!({"thread_id":id,"materialized":false}),
        )
        .expect("Voice host receipt");
        let mut events = session.subscribe();
        session
            .start_turn(session.generation(), "materialize", "fixture")
            .await
            .expect("admission");
        terminal(&mut events).await;
        session.stop(session.generation()).await.expect("stop");
        config.resume_thread_id = Some(id.clone());
        let resumed = AnalystSession::launch(&home, config.clone())
            .await
            .expect("load");
        assert_eq!(resumed.thread_id(), id);
        resumed.stop(resumed.generation()).await.expect("stop");
        let frames =
            std::fs::read_to_string(temp.path().join("fixture_requests.jsonl")).expect("frames");
        let selections: Vec<Value> = frames
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("fixture frame"))
            .filter(|frame| frame["method"] == method)
            .collect();
        assert_eq!(selections.len(), 2);
        assert!(
            selections
                .iter()
                .all(|frame| frame["params"][field] == selected)
        );
        config.command[2] = "unavailable".into();
        assert!(AnalystSession::launch(&home, config).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_acp_actors_isolate_empty_and_attempted_sessions_and_inject_mcp() {
    for runtime in [
        ActorRuntime::Copilot,
        ActorRuntime::Devin,
        ActorRuntime::Auggie,
    ] {
        let (temp, home, program) = fixture(runtime);
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("fixture", "")
            .expect("group");
        // The launch PATH leads with a directory of its own, so a restart can change PATH alone.
        let search_path = std::env::var("PATH").unwrap_or_default();
        let launch_on = |id: &str, bin: &str| {
            let mut environment = environment(temp.path());
            environment.insert(
                "PATH".into(),
                format!("{}:{search_path}", temp.path().join(bin).display()),
            );
            ActorLaunchConfig {
                member_environment: Default::default(),
                workdir: temp.path().into(),
                group_id: group.group_id.clone(),
                actor_id: id.into(),
                runtime,
                runtime_mode: RuntimeMode::Acp,
                command: vec![program.clone()],
                environment,
            }
        };
        let launch = |id: &str| launch_on(id, "bin");
        let modified = || {
            let mut config = launch("alpha");
            config
                .member_environment
                .insert("FIRST_USE".into(), "1".into());
            config.environment.insert("FIRST_USE".into(), "1".into());
            config
        };
        let empty = AnalystSession::launch_actor(&home, modified())
            .await
            .expect("empty");
        assert!(empty.structured_only());
        assert!(!empty.tui_ready());
        let empty_id = empty.thread_id().to_owned();
        empty.stop(empty.generation()).await.expect("stop empty");
        crate::ops::runtime_session::check_adapter(&home, &launch("alpha"))
            .expect("a setting can change before the first prompt");
        let first = AnalystSession::launch_actor(&home, launch("alpha"))
            .await
            .expect("replace never-attempted empty");
        assert_ne!(first.thread_id(), empty_id);
        let second = AnalystSession::launch_actor(&home, launch("beta"))
            .await
            .expect("second actor");
        assert_ne!(first.thread_id(), second.thread_id());
        let mut events = first.subscribe();
        first
            .start_turn(first.generation(), "delivery-1", "fixture task")
            .await
            .expect("turn");
        assert_eq!(
            terminal(&mut events).await["params"]["turn"]["status"],
            "completed"
        );
        let id = first.thread_id().to_owned();
        first.stop(first.generation()).await.expect("stop");
        let refusal = crate::ops::runtime_session::check_adapter(&home, &modified())
            .expect_err("changes matter after a prompt");
        assert_eq!(
            crate::ops::runtime_session::decision::refused(&refusal),
            Some(crate::ops::runtime_session::decision::Conflict::Settings)
        );
        // A restart whose PATH alone changed loads the same session in a provider
        // process that runs with the new PATH.
        let resumed = AnalystSession::launch_actor(&home, launch_on("alpha", "moved-bin"))
            .await
            .expect("resume populated");
        assert_eq!(resumed.thread_id(), id);
        assert!(resumed.thread_resumed);
        resumed.stop(resumed.generation()).await.expect("stop");
        second.stop(second.generation()).await.expect("stop second");
        std::fs::write(temp.path().join("fixture_reject_load"), "").expect("force load failure");
        assert!(
            AnalystSession::launch_actor(&home, launch("alpha"))
                .await
                .is_err()
        );
        let frames =
            std::fs::read_to_string(temp.path().join("fixture_requests.jsonl")).expect("frames");
        assert_eq!(
            frames.matches("\"method\": \"session/new\"").count(),
            3,
            "resume failure must not replace attempted work"
        );
        let requests: Vec<Value> = frames
            .lines()
            .map(|line| serde_json::from_str(line).expect("json"))
            .collect();
        let loads: Vec<&Value> = requests
            .iter()
            .filter(|frame| frame["method"] == "session/load")
            .collect();
        assert_eq!(loads.len(), 2, "the moved-PATH load and the rejected one");
        assert!(loads.iter().all(|frame| frame["params"]["sessionId"] == id));
        let moved = temp.path().join("moved-bin");
        let moved_launches = std::fs::read_to_string(temp.path().join("fixture_path.jsonl"))
            .expect("provider PATHs")
            .lines()
            .map(|line| serde_json::from_str::<String>(line).expect("PATH json"))
            .filter(|path| std::env::split_paths(path).any(|dir| dir == moved))
            .count();
        assert_eq!(
            moved_launches, 1,
            "only the resumed provider ran with the new PATH"
        );
        if runtime != ActorRuntime::Copilot {
            for id in ["alpha", "beta"] {
                assert!(requests.iter().any(|frame| {
                    frame["params"]["mcpServers"][0]["env"]
                        .as_array()
                        .is_some_and(|env| {
                            env.iter().any(|entry| {
                                entry["name"] == "CCCC_ACTOR_ID" && entry["value"] == id
                            })
                        })
                }));
            }
        } else {
            let launches =
                std::fs::read_to_string(temp.path().join("fixture_launch.jsonl")).expect("argv");
            let arguments: Vec<Vec<String>> = launches
                .lines()
                .map(|line| serde_json::from_str(line).expect("argv json"))
                .collect();
            for id in ["alpha", "beta"] {
                assert!(arguments.iter().any(|argv| {
                    argv
                        .iter()
                        .position(|arg| arg == "--additional-mcp-config")
                        .is_some_and(|at| serde_json::from_str::<Value>(&argv[at + 1])
                            .expect("mcp json")["mcpServers"]["cccc"]["env"]["CCCC_ACTOR_ID"]
                            == id)
                }));
            }
            assert!(
                !temp
                    .path()
                    .join("provider/.copilot/mcp-config.json")
                    .exists()
            );
        }
    }
}

async fn interaction_fixture(runtime: ActorRuntime) -> (tempfile::TempDir, AnalystSession) {
    let (temp, home, program) = fixture(runtime);
    let mut config = LaunchConfig::new(temp.path());
    config.runtime = runtime;
    config.runtime_mode = RuntimeMode::Acp;
    config.command = vec![program];
    config.environment = environment(temp.path());
    let host = BTreeMap::from([
        ("SHLVL".to_owned(), "1".to_owned()),
        (
            "FIXTURE_API_TOKEN".to_owned(),
            "private-host-value".to_owned(),
        ),
    ]);
    config
        .environment
        .insert("CUSTOM".to_owned(), "private-config-value".to_owned());
    let session = AnalystSession::launch_with_group_terminal(&home, config, None, host)
        .await
        .expect("launch");
    cccc_core::fs::write_json(
        &home.daemon_dir().join("codex_voice_analyst.json"),
        &json!({"thread_id":session.thread_id(),"materialized":false}),
    )
    .expect("isolated host receipt");
    (temp, session)
}

fn wire_replies(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("fixture_requests.jsonl"))
        .expect("frames")
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).expect("wire frame"))
        .filter(|r| r.get("result").is_some())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_choices_require_an_explicit_answer_on_the_pending_request() {
    let (temp, session) = interaction_fixture(ActorRuntime::Devin).await;
    let ManagedProtocol::Acp(protocol) = &session.protocol else {
        panic!("ACP")
    };
    let generation = session.generation();
    session
        .start_turn(generation, "turn", "HOLD")
        .await
        .expect("start");
    let question = json!({"id":"ask","method":"session/request_permission","params":{
        "toolCall":{"toolCallId":"q","title":"AskUserQuestion",
            "rawInput":{"summary":["private-config-value","private-host-value"]},
            "content":[{"type":"content","content":{"type":"text","text":"Which option 1 or 2?"}}]},
        "options":[
            {"optionId":"q0_opt_0","kind":"allow_once","name":"Option 1"},
            {"optionId":"q0_opt_1","kind":"allow_once","name":"Option 2"},
            {"optionId":"q0_skip","kind":"reject_once","name":"Skip"}
        ]
    }});
    for index in [1, 2] {
        protocol
            .request(
                "fixture/notify",
                json!({"frames":[question]}),
                Duration::from_secs(3),
            )
            .await
            .expect("question");
        let card = wait_interaction(&session).await;
        let token = card["request_id"].as_str().expect("token");
        assert_eq!(card["title"], "Which option 1 or 2?");
        assert_eq!(
            card["details"],
            json!({"summary":["[redacted]", "[redacted]"]})
        );
        assert_eq!(card["choices"], json!(["Option 1", "Option 2", "Skip"]));
        let legacy = session
            .respond_permission(generation, token, true)
            .await
            .expect_err("old-style answer must leave the question pending");
        assert_eq!(legacy.kind(), std::io::ErrorKind::InvalidInput);
        assert!(
            legacy
                .to_string()
                .contains("Choose an option from the current request")
        );
        assert!(
            session
                .respond_interaction(generation, token, json!({"choice_index":3}))
                .await
                .is_err()
        );
        assert_eq!(session.permissions(), vec![card.clone()]);

        let reply = json!({"choice_index":index});
        session
            .respond_interaction(generation, token, reply.clone())
            .await
            .expect("answer");
        assert!(session.permissions().is_empty());
        assert_eq!(
            session
                .respond_interaction(generation, token, reply)
                .await
                .expect_err("already answered")
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }
    protocol
        .request("fixture/finish", json!({}), Duration::from_secs(3))
        .await
        .expect("finish");
    assert_eq!(
        wire_replies(temp.path()),
        [
            json!({"jsonrpc":"2.0","id":"ask","result":{"outcome":{"outcome":"selected","optionId":"q0_opt_1"}}}),
            json!({"jsonrpc":"2.0","id":"ask","result":{"outcome":{"outcome":"selected","optionId":"q0_skip"}}}),
        ]
    );
    session.stop(generation).await.expect("stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reused_provider_ids_never_accept_retired_interaction_replies() {
    for (runtime, text) in [
        (ActorRuntime::Auggie, "PERMISSION"),
        (ActorRuntime::Copilot, "PERMISSION"),
        (ActorRuntime::Devin, "PERMISSION"),
    ] {
        let (_temp, session) = interaction_fixture(runtime).await;
        let mut events = session.subscribe();
        session
            .start_turn(session.generation(), "old-request", text)
            .await
            .expect("old admission");
        let old = wait_interaction(&session).await;
        session
            .interrupt(session.generation(), "ignored-by-acp")
            .await
            .expect("cancel old request");
        terminal(&mut events).await;
        session
            .start_turn(session.generation(), "replacement-request", text)
            .await
            .expect("replacement admission");
        let replacement = wait_interaction(&session).await;
        let reply = json!({"allow":true});
        let stale_reply = session
            .respond_interaction(
                session.generation(),
                old["request_id"].as_str().expect("old token"),
                reply.clone(),
            )
            .await;
        // The fixture deliberately reuses the wire RPC id in the next turn.
        assert!(
            stale_reply.is_err(),
            "stale {runtime:?}/{text} reply accepted"
        );
        assert_ne!(old["request_id"], replacement["request_id"]);
        assert_eq!(session.permissions(), vec![replacement.clone()]);
        session
            .respond_interaction(
                session.generation(),
                replacement["request_id"]
                    .as_str()
                    .expect("replacement token"),
                reply,
            )
            .await
            .expect("reply to current request");
        assert_eq!(
            terminal(&mut events).await["params"]["turn"]["status"],
            "completed"
        );
        session.stop(session.generation()).await.expect("stop");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn externally_settled_approval_retires_only_its_own_token_and_rpc() {
    let (temp, session) = interaction_fixture(ActorRuntime::Devin).await;
    let ManagedProtocol::Acp(protocol) = &session.protocol else {
        panic!("ACP")
    };
    let mut events = session.subscribe();
    let generation = session.generation();
    session
        .start_turn(generation, "turn", "HOLD")
        .await
        .expect("start");
    let notify = |frames: Value| {
        protocol.request(
            "fixture/notify",
            json!({"frames":frames}),
            Duration::from_secs(3),
        )
    };
    let request = |id: Value, call: &str| {
        json!({"id":id,"method":"session/request_permission","params":{
            "toolCall":{"toolCallId":call,"title":"Edit","rawInput":call},
            "options":[{"optionId":"once","kind":"allow_once"}]
        }})
    };
    let update = |call: &str, status: &str| {
        json!({"method":"session/update","params":{
            "_meta":{"promptId":"live"},
            "update":{"sessionUpdate":"tool_call_update","toolCallId":call,"status":status}
        }})
    };
    notify(json!([
        request(json!(0), "first"),
        request(json!("rpc-b"), "second")
    ]))
    .await
    .expect("both pending");
    let pending = session.permissions();
    assert_eq!(pending.len(), 2);
    let token = |call: &str| {
        pending
            .iter()
            .find(|r| r["details"] == call)
            .expect("matching call")["request_id"]
            .as_str()
            .expect("token")
            .to_owned()
    };
    let first = token("first");
    let second = token("second");

    let mut replay = update("first", "failed");
    replay["params"]["_meta"]["isReplay"] = json!(true);
    let mut foreign = update("second", "failed");
    foreign["params"]["sessionId"] = json!("unrelated");
    let mut old = update("first", "failed");
    old["params"]["_meta"]["promptId"] = json!("older");
    notify(json!([
        update("first", "in_progress"),
        replay,
        foreign,
        old,
        update("other", "completed")
    ]))
    .await
    .expect("ignored terminals");
    assert_eq!(session.permissions(), pending);

    // The other viewer answered. Hermes closes the approval with a titleless
    // failed update even when the underlying edit itself succeeded.
    notify(json!([
        update("first", "failed"),
        update("first", "failed")
    ]))
    .await
    .expect("remote answer");
    assert_eq!(session.permissions().len(), 1);
    assert_eq!(session.permissions()[0]["request_id"], second);
    let stale = session.respond_permission(generation, &first, false).await;
    let stale_interaction = session
        .respond_interaction(generation, &first, json!({"allow":true}))
        .await;
    for reply in [stale, stale_interaction] {
        assert_eq!(
            reply.expect_err("retired request").kind(),
            std::io::ErrorKind::NotFound
        );
    }
    session
        .respond_permission(generation, &second, true)
        .await
        .expect("remaining request");
    // A result for an already answered call is a no-op. A provider can
    // also report a finished call directly, without a prior announcement.
    let mut complete = update("third", "completed");
    complete["params"]["update"]["sessionUpdate"] = json!("tool_call");
    notify(json!([
        update("second", "completed"),
        request(json!(9), "third"),
        complete
    ]))
    .await
    .expect("late completion and separate announcement");
    assert!(session.permissions().is_empty());
    let mut flags = Vec::new();
    while let Ok(event) = events.try_recv() {
        assert_ne!(event.message["method"], "turn/completed");
        if event.message["method"] == "thread/status/changed" {
            flags.push(event.message["params"]["status"]["activeFlags"].clone());
        }
    }
    // A and B pending, A closed elsewhere, B answered here, C raised and closed.
    let waiting = json!(["waitingOnApproval"]);
    assert_eq!(
        flags,
        [
            waiting.clone(),
            waiting.clone(),
            waiting.clone(),
            json!([]),
            waiting,
            json!([])
        ]
    );
    protocol
        .request("fixture/finish", json!({}), Duration::from_secs(3))
        .await
        .expect("finish");
    assert_eq!(
        terminal(&mut events).await["params"]["turn"]["status"],
        "completed"
    );
    assert_eq!(
        wire_replies(temp.path()),
        vec![
            json!({"jsonrpc":"2.0","id":0,"result":{"outcome":{"outcome":"cancelled"}}}),
            json!({"jsonrpc":"2.0","id":"rpc-b","result":{"outcome":{"outcome":"selected","optionId":"once"}}}),
            json!({"jsonrpc":"2.0","id":9,"result":{"outcome":{"outcome":"cancelled"}}}),
        ]
    );
    session.stop(generation).await.expect("stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_before_admission_keeps_attempted_receipt() {
    let (temp, home, program) = fixture(ActorRuntime::Devin);
    let group = cccc_core::GroupStore::new(home.clone())
        .expect("store")
        .create("fixture", "")
        .expect("group");
    let launch = || ActorLaunchConfig {
        member_environment: Default::default(),
        workdir: temp.path().into(),
        group_id: group.group_id.clone(),
        actor_id: "worker".into(),
        runtime: ActorRuntime::Devin,
        runtime_mode: RuntimeMode::Acp,
        command: vec![program.clone()],
        environment: environment(temp.path()),
    };
    let session = AnalystSession::launch_actor(&home, launch())
        .await
        .expect("session");
    assert!(
        session
            .start_turn(
                session.generation(),
                "uncertain",
                "DISCONNECT_BEFORE_RECEIPT"
            )
            .await
            .is_err()
    );
    let receipt = crate::ops::runtime_session::native_acp::receipt_path(
        &home,
        &group.group_id,
        "worker",
        ActorRuntime::Devin,
    )
    .expect("path");
    assert_eq!(
        cccc_core::fs::read_json::<Value>(&receipt).expect("receipt")["attempted"],
        true
    );
    session.stop(session.generation()).await.expect("stop");
    std::fs::write(temp.path().join("fixture_reject_load"), "").expect("flag");
    assert!(AnalystSession::launch_actor(&home, launch()).await.is_err());
    let frames =
        std::fs::read_to_string(temp.path().join("fixture_requests.jsonl")).expect("frames");
    assert_eq!(frames.matches("\"method\": \"session/new\"").count(), 1);
    assert_eq!(frames.matches("\"method\": \"session/prompt\"").count(), 1);
}
