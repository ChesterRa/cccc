use super::super::*;
use super::support::{fake_app_server, fake_disconnecting_app_server};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[tokio::test]
async fn actor_resume_rejection_never_starts_a_replacement_codex_thread() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("websocket");
        for method in ["initialize", "config/read", "thread/resume"] {
            let Message::Text(text) = socket.next().await.expect("frame").expect("text") else {
                panic!("request");
            };
            let request: Value = serde_json::from_str(&text).expect("JSON");
            assert_eq!(request["method"], method);
            let response = if method == "config/read" {
                json!({"id":request["id"],"error":{"code":-32601,"message":"no config"}})
            } else if method == "thread/resume" {
                assert!(request["params"].get("developerInstructions").is_none());
                assert_eq!(request["params"]["threadId"], "retained-conversation");
                json!({"id":request["id"],"error":{"code":-32600,"message":"saved thread unavailable"}})
            } else {
                json!({"id":request["id"],"result":{}})
            };
            socket
                .send(Message::Text(response.to_string().into()))
                .await
                .expect("reply");
        }
        if let Ok(Some(Ok(Message::Text(text)))) =
            tokio::time::timeout(Duration::from_secs(1), socket.next()).await
        {
            let request: Value = serde_json::from_str(&text).expect("JSON");
            panic!(
                "failed resume issued unexpected provider work: {}",
                request["method"]
            );
        }
    });
    let result = AnalystSession::connect(ConnectConfig {
        binding: WorkspaceBinding {
            root: std::env::current_dir().expect("cwd"),
        },
        generation: "rejected-resume".into(),
        endpoint,
        remote_tui_prefix: vec!["codex".into()],
        environment: Default::default(),
        sandbox: None,
        resume_thread_id: Some("retained-conversation".into()),
        expected: None,
        process: None,
        delegations: HashMap::new(),
        purpose: SessionPurpose::Actor,
    })
    .await;
    assert!(result.is_err(), "a failed resume must remain explicit");
    server.await.expect("no fallback thread/start");
}

#[tokio::test]
async fn a_resumed_actor_thread_must_report_the_new_model_and_effort() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;
    let change = crate::ops::runtime_session::decision::Change {
        original_model: "gpt-a".into(),
        target_model: "gpt-b".into(),
        original_effort: "low".into(),
        target_effort: "high".into(),
    };
    for (reported_effort, confirmed) in [("high", true), ("low", false)] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("websocket");
            for method in ["initialize", "config/read", "thread/resume"] {
                let Message::Text(text) = socket.next().await.expect("frame").expect("text") else {
                    panic!("request");
                };
                let request: Value = serde_json::from_str(&text).expect("JSON");
                assert_eq!(request["method"], method);
                let response = if method == "config/read" {
                    json!({"id":request["id"],"result":{"config":{"developer_instructions":null}}})
                } else if method == "thread/resume" {
                    let params = &request["params"];
                    assert_eq!(
                        params["developerInstructions"],
                        cccc_core::system_prompt::standing_rules()
                    );
                    assert_eq!(params["threadId"], "saved-thread");
                    assert_eq!(params["model"], "gpt-b");
                    assert_eq!(params["config"]["model_reasoning_effort"], "high");
                    json!({"id":request["id"],"result":{
                        "thread":{"id":"saved-thread"},
                        "model":"gpt-b",
                        "reasoningEffort":reported_effort,
                    }})
                } else {
                    json!({"id":request["id"],"result":{}})
                };
                socket
                    .send(Message::Text(response.to_string().into()))
                    .await
                    .expect("reply");
            }
        });
        let result = AnalystSession::connect(ConnectConfig {
            binding: WorkspaceBinding {
                root: std::env::current_dir().expect("cwd"),
            },
            generation: format!("confirm-{reported_effort}"),
            endpoint,
            remote_tui_prefix: [
                "codex",
                "-m",
                "gpt-b",
                "-c",
                "model_reasoning_effort=\"high\"",
            ]
            .map(str::to_owned)
            .to_vec(),
            environment: Default::default(),
            sandbox: None,
            resume_thread_id: Some("saved-thread".into()),
            expected: Some(change.clone()),
            process: None,
            delegations: HashMap::new(),
            purpose: SessionPurpose::Actor,
        })
        .await;
        match result {
            Ok(session) => {
                assert!(confirmed, "an unapplied effort must not be accepted");
                assert!(session.thread_resumed);
            }
            Err(error) => {
                assert!(!confirmed, "{error}");
                assert_eq!(
                    error.to_string(),
                    crate::ops::runtime_session::decision::UNCONFIRMED
                );
            }
        }
        server.await.expect("server");
    }
}

#[tokio::test]
async fn new_codex_sessions_fail_before_attach_if_durable_history_is_unavailable() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    for purpose in [SessionPurpose::Actor, SessionPurpose::VoiceAnalyst] {
        for failure in [
            "thread/name/set",
            "thread/read",
            "mismatched history",
            "missing history",
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("listener");
            let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.expect("accept");
                let mut socket = tokio_tungstenite::accept_async(stream)
                    .await
                    .expect("websocket");
                for method in [
                    "initialize",
                    "config/read",
                    "thread/start",
                    "thread/name/set",
                    "thread/read",
                ] {
                    if method == "config/read" && purpose != SessionPurpose::Actor {
                        continue;
                    }
                    let Message::Text(text) = socket.next().await.expect("frame").expect("text")
                    else {
                        panic!("expected request");
                    };
                    let request: Value = serde_json::from_str(&text).expect("request");
                    assert_eq!(request["method"], method);
                    let response = if method == failure {
                        json!({"id":request["id"],"error":{"code":-32600,"message":"rollout unavailable"}})
                    } else {
                        let result = match method {
                            "config/read" => json!({"config":{}}),
                            "thread/start" => {
                                if purpose == SessionPurpose::Actor {
                                    assert!(
                                        request["params"].get("developerInstructions").is_none()
                                    );
                                }
                                json!({"thread":{"id":"empty-thread","path":"planned-only.jsonl"}})
                            }
                            "thread/read" if failure == "mismatched history" => {
                                json!({"thread":{"id":"other-thread","turns":[]}})
                            }
                            "thread/read" => json!({"thread":{"id":"empty-thread"}}),
                            _ => json!({}),
                        };
                        json!({"id":request["id"],"result":result})
                    };
                    socket
                        .send(Message::Text(response.to_string().into()))
                        .await
                        .expect("response");
                    if method == failure {
                        break;
                    }
                }
            });
            let result = AnalystSession::connect(ConnectConfig {
                binding: WorkspaceBinding {
                    root: std::env::current_dir().expect("cwd"),
                },
                generation: "failed-persistence".into(),
                endpoint,
                remote_tui_prefix: vec!["codex".into()],
                environment: Default::default(),
                sandbox: None,
                resume_thread_id: None,
                expected: None,
                process: None,
                delegations: HashMap::new(),
                purpose,
            })
            .await;
            assert!(
                result.is_err(),
                "{purpose:?}: {failure} must not expose an attachable session"
            );
            server.await.expect("server");
        }
    }
}

#[tokio::test]
async fn a_conversation_opens_only_in_the_sandbox_its_command_names() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    let named = "sandbox_mode=\"read-only\"".to_owned();
    let sandbox = launch_limits::sandbox_of(&[named]).expect("a narrower sandbox");
    for reported in ["readOnly", "workspaceWrite", "dangerFullAccess", ""] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("websocket");
            for method in ["initialize", "config/read", "thread/resume"] {
                let Message::Text(text) = socket.next().await.expect("frame").expect("text") else {
                    panic!("request");
                };
                let request: Value = serde_json::from_str(&text).expect("JSON");
                assert_eq!(request["method"], method);
                let mut result = json!({});
                if method == "thread/resume" {
                    assert_eq!(request["params"]["sandbox"], "read-only");
                    assert_eq!(request["params"]["approvalPolicy"], "never");
                    result = json!({"thread": {"id": "saved-thread"}});
                    if !reported.is_empty() {
                        result["sandbox"] = json!({"type": reported});
                    }
                }
                let response = json!({"id": request["id"], "result": result});
                socket
                    .send(Message::Text(response.to_string().into()))
                    .await
                    .expect("reply");
            }
        });
        let result = AnalystSession::connect(ConnectConfig {
            binding: WorkspaceBinding {
                root: std::env::current_dir().expect("cwd"),
            },
            generation: format!("sandbox-{reported}"),
            endpoint,
            remote_tui_prefix: vec!["codex".into()],
            environment: Default::default(),
            sandbox: Some(sandbox),
            resume_thread_id: Some("saved-thread".into()),
            expected: None,
            process: None,
            delegations: HashMap::new(),
            purpose: SessionPurpose::Actor,
        })
        .await;
        match result {
            Ok(_) => assert_eq!(reported, "readOnly"),
            Err(error) => {
                assert_ne!(reported, "readOnly", "{error}");
                let limit = UnkeptLimit::from_io(&error).expect("typed refusal");
                assert_eq!(limit.reason, UnkeptLimit::UNCONFIRMED);
                assert_eq!(limit.option, "read-only");
            }
        }
        server.await.expect("server");
    }
}

#[tokio::test]
async fn one_delegation_maps_to_one_turn_and_supports_steer_interrupt_and_tui() {
    let (endpoint, server, turn_starts, elicitation_response) = fake_app_server().await;
    let binding = WorkspaceBinding {
        root: std::env::current_dir().expect("cwd"),
    };
    let session = AnalystSession::connect(ConnectConfig {
        binding,
        generation: "generation-a".into(),
        endpoint: endpoint.clone(),
        remote_tui_prefix: vec![
            "codex".into(),
            "-c".into(),
            "model_provider=\"ZAI\"".into(),
            "--model".into(),
            "glm-5.3".into(),
        ],
        environment: Default::default(),
        sandbox: None,
        resume_thread_id: None,
        expected: None,
        process: None,
        delegations: HashMap::new(),
        purpose: SessionPurpose::VoiceAnalyst,
    })
    .await
    .expect("connect");
    assert!(
        session.tui_ready(),
        "thread creation must make the native TUI attachable without a model turn"
    );
    assert_eq!(
        turn_starts.load(Ordering::SeqCst),
        0,
        "launching a managed session must not manufacture model work"
    );
    assert_eq!(
        session.actor_tui_command(),
        session.tui_command(),
        "a fresh Actor terminal must attach to the controller-created thread",
    );
    let mut events = session.subscribe();

    let first = session
        .start_turn("generation-a", "delegation-1", "inspect the repository")
        .await
        .expect("first turn");
    let replay = session
        .start_turn("generation-a", "delegation-1", "duplicate text is ignored")
        .await
        .expect("deduped turn");
    assert_eq!(first, replay);
    assert_eq!(turn_starts.load(Ordering::SeqCst), 1);
    assert_eq!(first.turn_id, "turn-1");

    let completion = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let event = events.recv().await.expect("event");
            if event.message["method"] == "turn/completed" {
                break event;
            }
        }
    })
    .await
    .expect("completion event");
    assert_eq!(completion.generation, "generation-a");
    assert_eq!(completion.message["params"]["turn"]["id"], "turn-1");

    session
        .steer("generation-a", &first.turn_id, "also inspect the tests")
        .await
        .expect("steer");
    session
        .interrupt("generation-a", &first.turn_id)
        .await
        .expect("interrupt");
    let elicitation = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let event = events.recv().await.expect("event");
            if event.message["method"] == "mcpServer/elicitation/request" {
                break event;
            }
        }
    })
    .await
    .expect("elicitation event");
    session
        .respond_mcp_elicitation("generation-a", &elicitation, ElicitationAction::Accept)
        .await
        .expect("elicitation response");
    assert_eq!(
        session
            .start_turn("stale-generation", "delegation-2", "must fail")
            .await
            .expect_err("stale generation")
            .kind(),
        io::ErrorKind::InvalidInput
    );

    let response_deadline = Instant::now() + Duration::from_secs(2);
    while elicitation_response
        .lock()
        .expect("elicitation response lock")
        .is_none()
        && Instant::now() < response_deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        elicitation_response
            .lock()
            .expect("elicitation response lock")
            .as_ref()
            .expect("elicitation response")["result"]["action"],
        "accept"
    );
    assert_eq!(
        session.tui_command(),
        vec![
            "codex",
            "-c",
            "model_provider=\"ZAI\"",
            "--model",
            "glm-5.3",
            "--remote",
            endpoint.as_str(),
            "resume",
            "thread-1",
            "--no-alt-screen"
        ]
    );
    let session = session
        .reconnect("generation-a")
        .await
        .expect("reconnect session");
    assert_ne!(session.generation(), "generation-a");
    assert_eq!(session.thread_id(), "thread-1");
    assert!(
        session
            .tui_command()
            .windows(2)
            .any(|pair| pair == ["-c", "model_provider=\"ZAI\""])
    );
    assert_eq!(
        session
            .start_turn(
                session.generation(),
                "delegation-1",
                "must remain deduplicated"
            )
            .await
            .expect("replayed receipt"),
        first
    );
    let second = session
        .start_turn(session.generation(), "delegation-2", "new work")
        .await
        .expect("new turn after reconnect");
    assert_eq!(second.turn_id, "turn-2");
    assert_eq!(turn_starts.load(Ordering::SeqCst), 2);
    session
        .stop(session.generation())
        .await
        .expect("stop session");
    server.await.expect("fake server");
}

#[tokio::test]
async fn disconnected_start_is_reported_and_the_ambiguous_delegation_is_not_replayed() {
    let (endpoint, server, turn_starts) = fake_disconnecting_app_server().await;
    let session = AnalystSession::connect(ConnectConfig {
        binding: WorkspaceBinding {
            root: std::env::current_dir().expect("cwd"),
        },
        generation: "generation-disconnect".into(),
        endpoint,
        remote_tui_prefix: vec![PathBuf::from("codex").to_string_lossy().into_owned()],
        environment: Default::default(),
        sandbox: None,
        resume_thread_id: None,
        expected: None,
        process: None,
        delegations: HashMap::new(),
        purpose: SessionPurpose::VoiceAnalyst,
    })
    .await
    .expect("connect");
    let mut events = session.subscribe();

    assert_eq!(
        session
            .start_turn(
                "generation-disconnect",
                "delegation-ambiguous",
                "the server will disconnect",
            )
            .await
            .expect_err("disconnected start")
            .kind(),
        io::ErrorKind::BrokenPipe
    );
    let disconnected = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let event = events.recv().await.expect("disconnect event");
            if event.message["method"] == super::super::MANAGED_AGENT_DISCONNECTED_METHOD {
                return event;
            }
        }
    })
    .await
    .expect("disconnect timeout");
    assert_eq!(disconnected.generation, "generation-disconnect");
    assert_eq!(
        session
            .start_turn(
                "generation-disconnect",
                "delegation-ambiguous",
                "must not be sent twice",
            )
            .await
            .expect_err("ambiguous replay must be fenced")
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(turn_starts.load(Ordering::SeqCst), 1);
    session
        .stop("generation-disconnect")
        .await
        .expect("stop disconnected session");
    server.await.expect("disconnecting fake server");
}

/// Real exchanges with a Codex 0.159.1 app-server whose config.toml names
/// gpt-6.1-sol, for a command that declares gpt-6-luna. Each ran on a fresh
/// app-server with the params a managed session sends, once without a model
/// and once with the declared one; the resumed thread was opened without one.
const DECLARED_MODEL_CAPTURE: &str =
    include_str!("../../fixtures/codex_thread_model_0_159_1.jsonl");

fn declared_model_capture() -> (Value, HashMap<String, Vec<Value>>) {
    let mut lines = DECLARED_MODEL_CAPTURE
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("capture line"));
    let header = lines.next().expect("capture header")["capture"].clone();
    let mut responses: HashMap<String, Vec<Value>> = HashMap::new();
    for line in lines {
        if line["frame"].get("method").is_none() {
            let exchange = line["exchange"].as_str().expect("exchange").to_owned();
            responses
                .entry(exchange)
                .or_default()
                .push(line["frame"].clone());
        }
    }
    (header, responses)
}

/// Answers one connection with the captured responses of the exchange its
/// thread request matches, and returns the model the app-server reported.
async fn replay_declared_model_capture(listener: tokio::net::TcpListener, kind: &str) -> String {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (header, responses) = declared_model_capture();
    let declared = header["command"][2].clone();
    let (stream, _) = listener.accept().await.expect("accept");
    let mut socket = tokio_tungstenite::accept_async(stream)
        .await
        .expect("websocket");
    let mut exchange = &responses[&format!("{kind}_without_model")];
    let mut model = String::new();
    let methods: &[&str] = if kind == "start" {
        &[
            "initialize",
            "thread/start",
            "thread/name/set",
            "thread/read",
        ]
    } else {
        &["initialize", "thread/resume"]
    };
    for (index, method) in methods.iter().enumerate() {
        // This capture predates the optional settings read. Answer it separately
        // so the captured model selection exchange stays intact.
        if index == 1 {
            let Message::Text(text) = socket.next().await.expect("frame").expect("text") else {
                panic!("expected config/read");
            };
            let read: Value = serde_json::from_str(&text).expect("request");
            assert_eq!(read["method"], "config/read");
            assert_eq!(
                read["params"],
                serde_json::json!({
                    "includeLayers": false, "cwd": std::env::current_dir().expect("cwd")
                })
            );
            let reply = serde_json::json!({
                "id":read["id"], "result":{"config":{"developer_instructions":"Project rule."}}
            });
            socket
                .send(Message::Text(reply.to_string().into()))
                .await
                .expect("config");
        }
        let Message::Text(text) = socket.next().await.expect("frame").expect("text") else {
            panic!("expected {method}");
        };
        let request: Value = serde_json::from_str(&text).expect("request");
        assert_eq!(request["method"], *method);
        if index == 1 {
            let rules = cccc_core::system_prompt::standing_rules();
            assert_eq!(
                request["params"]["developerInstructions"],
                format!("Project rule.\n\n{rules}")
            );
            let wanted = &request["params"]["model"];
            assert!(wanted.is_null() || *wanted == declared, "model {wanted}");
            let with = if wanted.is_null() { "without" } else { "with" };
            exchange = &responses[&format!("{kind}_{with}_model")];
            model = exchange[1]["result"]["thread"]["model"]
                .as_str()
                .expect("thread model")
                .to_owned();
        }
        let mut response = exchange[index].clone();
        response["id"] = request["id"].clone();
        socket
            .send(Message::Text(response.to_string().into()))
            .await
            .expect("response");
    }
    model
}

#[tokio::test]
async fn new_and_resumed_codex_threads_run_the_model_the_command_declares() {
    let (header, _) = declared_model_capture();
    let executable = std::env::current_exe().expect("test executable");
    let prepared = super::super::launch_command::prepare(
        &[
            executable.to_string_lossy().into_owned(),
            "-m".into(),
            "gpt-6-luna".into(),
        ],
        &Default::default(),
    )
    .expect("command");
    for kind in ["start", "resume"] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
        let server = tokio::spawn(replay_declared_model_capture(listener, kind));
        let session = AnalystSession::connect(ConnectConfig {
            binding: WorkspaceBinding {
                root: std::env::current_dir().expect("cwd"),
            },
            generation: format!("declared-model-{kind}"),
            endpoint,
            remote_tui_prefix: prepared.remote_tui_prefix.clone(),
            environment: Default::default(),
            sandbox: None,
            resume_thread_id: (kind == "resume").then(|| {
                header["resumed_thread_id"]
                    .as_str()
                    .expect("resumed thread")
                    .to_owned()
            }),
            expected: None,
            process: None,
            delegations: HashMap::new(),
            purpose: SessionPurpose::Actor,
        })
        .await
        .expect("connect");
        let model = server.await.expect("replayed app-server");
        assert_eq!(
            model, "gpt-6-luna",
            "thread/{kind} left the thread on {model}, not the declared model"
        );
        drop(session);
    }
}
