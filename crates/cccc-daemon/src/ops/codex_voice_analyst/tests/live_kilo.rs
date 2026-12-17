use super::super::*;
use super::live_support::{ProbeDaemon, wait_for_turn_status, wait_for_turn_text};
use futures_util::{FutureExt, StreamExt};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Native Kilo + real ACP/HTTP, with a local model and isolated provider state.
/// No user credentials or paid inference. Actor and Analyst use the same probe.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_kilo_shared_actor_and_analyst_when_enabled() {
    if std::env::var("CCCC_KILO_MANAGED_LIVE").as_deref() != Ok("1") {
        return;
    }
    shared_actor_and_analyst(ActorRuntime::Kilo, "KILO").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_opencode_shared_actor_and_analyst_with_local_model_when_enabled() {
    if std::env::var("CCCC_OPENCODE_MANAGED_LOCAL").as_deref() != Ok("1") {
        return;
    }
    shared_actor_and_analyst(ActorRuntime::Opencode, "OPENCODE").await;
}

async fn shared_actor_and_analyst(runtime: ActorRuntime, prefix: &str) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local model");
    let endpoint = format!(
        "http://{}/v1",
        listener.local_addr().expect("model address")
    );
    let model_server = tokio::spawn(async move {
        axum::serve(
            listener,
            axum::Router::new().route("/v1/chat/completions", axum::routing::post(local_model)),
        )
        .await
        .expect("serve local model");
    });
    let observed = std::panic::AssertUnwindSafe(async {
        for purpose in [SessionPurpose::Actor, SessionPurpose::VoiceAnalyst] {
            let temp = tempfile::tempdir().expect("isolated provider home");
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("CCCC home");
            home.initialize().expect("initialize CCCC home");
            let store = cccc_core::GroupStore::new(home.clone()).expect("group store");
            let mut group = store.create("Kilo probe", "").expect("create group");
            let root = temp.path().join("project");
            std::fs::create_dir_all(&root).expect("project directory");
            let mut environment = BTreeMap::from([
                ("HOME".into(), temp.path().to_string_lossy().into_owned()),
                (
                    format!("{prefix}_DB"),
                    temp.path().join("kilo.db").to_string_lossy().into_owned(),
                ),
                ("TERM".into(), "xterm-256color".into()),
                (
                    format!("{prefix}_CONFIG_CONTENT"),
                    json!({
                        "model":"cccc-test/first", "small_model":"cccc-test/first",
                        "provider":{"cccc-test":{
                            "npm":"@ai-sdk/openai-compatible",
                            "options":{"baseURL":endpoint,"apiKey":"local-test"},
                            "models":{"first":{"name":"First"}}
                        }}
                    })
                    .to_string(),
                ),
            ]);
            for part in ["CONFIG", "DATA", "STATE", "CACHE"] {
                environment.insert(
                    format!("XDG_{part}_HOME"),
                    temp.path()
                        .join(part.to_lowercase())
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            let mut command = vec![
                std::env::var(format!("CCCC_{prefix}_EXECUTABLE"))
                    .unwrap_or_else(|_| prefix.to_ascii_lowercase()),
            ];
            if runtime == ActorRuntime::Kilo {
                command.push("--pure".into());
            }
            // The provider requests the member's tool list while opening the session.
            // The probe itself launches the member, so disable automatic startup.
            let _daemon = matches!(purpose, SessionPurpose::Actor).then(|| {
                let mut actor = cccc_contracts::Actor::new("kilo-test");
                actor.runtime = runtime;
                actor.enabled = false;
                cccc_core::actors::add(&mut group, actor).expect("add probe member");
                store.save(&group).expect("save probe member");
                ProbeDaemon::start(&home, &root, &environment)
            });
            let mut previous = None;
            for cycle in 0..3 {
                eprintln!("{runtime:?} {purpose:?} cycle {cycle}");
                let session = match purpose {
                    SessionPurpose::Actor => {
                        AnalystSession::launch_actor(
                            &home,
                            ActorLaunchConfig {
                                member_environment: Default::default(),
                                runtime_mode: cccc_contracts::RuntimeMode::Default,
                                workdir: root.clone(),
                                group_id: group.group_id.clone(),
                                actor_id: "kilo-test".into(),
                                runtime,
                                command: command.clone(),
                                environment: environment.clone(),
                            },
                        )
                        .await
                    }
                    SessionPurpose::VoiceAnalyst => {
                        AnalystSession::launch(
                            &home,
                            LaunchConfig {
                                runtime_mode: cccc_contracts::RuntimeMode::Default,
                                workdir: root.clone(),
                                runtime,
                                command: command.clone(),
                                environment: environment.clone(),
                                resume_thread_id: previous.clone(),
                                grok_resume_workspace_path: None,
                            },
                        )
                        .await
                    }
                    SessionPurpose::VoiceSecretary => unreachable!("separate secretary admission"),
                }
                .expect("launch managed Kilo");
                let result = std::panic::AssertUnwindSafe(async {
                    if let Some(id) = &previous {
                        assert_eq!(session.thread_id(), id);
                        assert!(session.thread_resumed);
                    }
                    let mut events = session.subscribe();
                    cccc_runtime::start(cccc_runtime::LaunchSpec {
                        group_id: group.group_id.clone(),
                        actor_id: "kilo-test".into(),
                        runner: cccc_contracts::RunnerKind::Pty,
                        command: session.actor_tui_command(),
                        cwd: root.clone(),
                        env: session.tui_environment(),
                        cols: 120,
                        rows: 40,
                    })
                    .expect("native TUI");
                    assert!(
                        tokio::task::block_in_place(|| cccc_runtime::wait_for_input_ready(
                            &group.group_id,
                            "kilo-test",
                            Duration::from_secs(15),
                            &AtomicBool::new(false)
                        ))
                        .expect("native input readiness")
                    );
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    while let Ok(event) = events.try_recv() {
                        assert_ne!(
                            event.message["method"], "turn/started",
                            "startup must remain idle"
                        );
                        assert_ne!(event.message["method"], MANAGED_AGENT_DISCONNECTED_METHOD);
                    }
                    if cycle == 1 {
                        for index in 0..3 {
                            let turn = session
                                .start_turn(
                                    session.generation(),
                                    &format!("probe-{index}"),
                                    "Say hello.",
                                )
                                .await
                                .expect("prompt result");
                            assert_eq!(
                                wait_for_turn_text(&mut events, &turn.turn_id).await,
                                "KILO_FINAL"
                            );
                        }
                        let turn = session
                            .start_turn(session.generation(), "cancel-probe", "SLOW")
                            .await
                            .expect("cancellable prompt");
                        // The native TUI must cancel the same ACP-originated work.
                        // Wait for each native acknowledgement: two raw Esc bytes
                        // read together are decoded as Alt+Esc by OpenTUI.
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        let cursor = cccc_runtime::retained_history(&group.group_id, "kilo-test")
                            .expect("native output cursor")
                            .end_cursor;
                        cccc_runtime::write(&group.group_id, "kilo-test", b"\x1b")
                            .expect("first Esc");
                        wait_for_cancel_confirmation(&group.group_id, cursor).await;
                        cccc_runtime::write(&group.group_id, "kilo-test", b"\x1b")
                            .expect("second Esc");
                        assert_eq!(
                            wait_for_turn_status(&mut events, &turn.turn_id).await,
                            "cancelled"
                        );

                        // Busy Voice follow-ups use the same native input path as Actors.
                        // A long paste also verifies that readiness precedes payload delivery.
                        let busy_turn = session
                            .start_turn(session.generation(), "busy-probe", "QUEUE_SLOW")
                            .await
                            .expect("busy prompt");
                        let followup = format!("{} NATIVE_FOLLOWUP", "detail ".repeat(2400));
                        session
                            .register_native_input(
                                session.generation(),
                                "native-followup",
                                &followup,
                            )
                            .await
                            .expect("register follow-up");
                        cccc_runtime::write(
                            &group.group_id,
                            "kilo-test",
                            format!("\x1b[200~{followup}\x1b[201~").as_bytes(),
                        )
                        .expect("paste follow-up");
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                        cccc_runtime::write(&group.group_id, "kilo-test", b"\r")
                            .expect("submit follow-up");
                        let native_turn = tokio::time::timeout(Duration::from_secs(30), async {
                            loop {
                                let event = events.recv().await.expect("native event");

                                if event.requested_delegation_id.as_deref()
                                    == Some("native-followup")
                                {
                                    let id = if event.message["method"] == "turn/started" {
                                        &event.message["params"]["turn"]["id"]
                                    } else {
                                        &event.message["params"]["turnId"]
                                    };
                                    break id.as_str().expect("correlated turn id").to_owned();
                                }
                            }
                        })
                        .await
                        .expect("native follow-up must be correlated");
                        if runtime == ActorRuntime::Kilo {
                            assert_ne!(
                                native_turn, busy_turn.turn_id,
                                "queued input must own a new turn"
                            );
                        }
                        let answer = wait_for_turn_text(&mut events, &native_turn).await;
                        assert_eq!(
                            answer, "KILO_NATIVE_FINAL",
                            "follow-up must not inherit the previous answer"
                        );
                    }
                })
                .catch_unwind()
                .await;

                previous = Some(session.thread_id().to_owned());
                let _ = cccc_runtime::stop(&group.group_id, "kilo-test");
                session.stop(session.generation()).await.expect("stop Kilo");
                result.expect("Kilo shared-session assertions");
            }
        }
    })
    .catch_unwind()
    .await;
    model_server.abort();
    observed.expect("Kilo admission probe");
}

async fn wait_for_cancel_confirmation(group_id: &str, mut cursor: u64) {
    let mut output = String::new();
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let page = cccc_runtime::history_since(group_id, "kilo-test", cursor, 65536)
                .expect("native TUI output after first Esc");
            cursor = page.end_cursor;
            output.push_str(&page.data);
            if output.contains("again to interrupt") {
                return;
            }
            assert!(
                cccc_runtime::status(group_id, "kilo-test")
                    .expect("native TUI status")
                    .running,
                "native TUI stopped before acknowledging the first Esc"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "native TUI did not acknowledge first Esc within 15 seconds; new output bytes={}",
            output.len()
        )
    });
}

async fn local_model(axum::Json(body): axum::Json<Value>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let input = body["messages"]
        .as_array()
        .and_then(|items| items.last())
        .map(ToString::to_string)
        .unwrap_or_default();
    let delay = if input.contains("QUEUE_SLOW") {
        6
    } else if input.contains("SLOW") {
        60
    } else {
        0
    };

    let content = if input.contains("NATIVE_FOLLOWUP") {
        "KILO_NATIVE_FINAL"
    } else {
        "KILO_FINAL"
    };
    let delta = json!({"id":"probe","object":"chat.completion.chunk","created":1,"model":"first","choices":[{"index":0,"delta":{"role":"assistant","content":content},"finish_reason":null}]});
    let end = json!({"id":"probe","object":"chat.completion.chunk","created":1,"model":"first","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
    let first = futures_util::stream::once(async move {
        // Force the previous prompt RPC to finish before the queued answer starts.
        // Without this gap a fast fixture can hide cross-turn result attribution.
        if content == "KILO_NATIVE_FINAL" {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok::<_, std::convert::Infallible>(format!("data: {delta}\n\n"))
    });
    let last = futures_util::stream::once(async move {
        if delay > 0 {
            tokio::time::sleep(Duration::from_secs(delay)).await;
        }
        Ok::<_, std::convert::Infallible>(format!("data: {end}\n\ndata: [DONE]\n\n"))
    });
    (
        [("content-type", "text/event-stream")],
        axum::body::Body::from_stream(first.chain(last)),
    )
        .into_response()
}
