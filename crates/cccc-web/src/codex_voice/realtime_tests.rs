use super::*;
use cccc_core::{access_tokens::AccessTokenStore, voice_notifications};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::Duration;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Fixture {
    _directory: tempfile::TempDir,
    address: std::net::SocketAddr,
    home: HomeLayout,
    generation: String,
    owner: String,
    other_admin: String,
    server: JoinHandle<()>,
}

impl Fixture {
    async fn start(target: SelectedVoiceTarget) -> Self {
        let directory = tempfile::tempdir().expect("fixture home");
        let home = HomeLayout::from_path(directory.path()).expect("home");
        Self::start_in(directory, home, target).await
    }

    async fn start_in(
        directory: tempfile::TempDir,
        home: HomeLayout,
        target: SelectedVoiceTarget,
    ) -> Self {
        home.initialize().expect("home layout");
        let tokens = AccessTokenStore::new(home.clone()).expect("access store");
        let owner = tokens
            .create("voice-owner", vec![], true, None)
            .expect("owner")
            .token;
        let other_admin = tokens
            .create("other-admin", vec![], true, None)
            .expect("admin")
            .token;
        let principal = VoiceRelayPrincipal::Administrator {
            user_id: "voice-owner".into(),
            token_id: cccc_core::access_tokens::token_id(&owner),
        };
        let mut preferences = voice_notifications::preferences(&home).expect("initial preferences");
        preferences.chet_enabled = false;
        voice_notifications::save_preferences(&home, preferences).expect("disable Chet");

        let call = Arc::new(
            CodexVoiceCall::start_realtime(&home, None, &principal)
                .await
                .expect("formal lease"),
        );
        let generation = call.generation().to_owned();
        let session = Arc::new(ActiveSession {
            verbosity: Default::default(),
            notification_paused: tokio::sync::watch::channel(false).0,
            call,
            analyst: Default::default(),
            client_session_id: "voice-fixture".into(),
            offer_digest: [0; 32],
            answer_sdp: String::new(),
            provider_connection: None,
            voice: "cove".into(),
            connection_state: AtomicU8::new(CONNECTION_UNATTACHED),
            realtime: Some(RealtimeTarget::new(target, principal)),
        });
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let (router, _, _, state) = crate::app_with_shutdown(
            home.clone(),
            shutdown,
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "realtime-fixture".into(),
        );
        state.codex_voice.state.lock().await.active = Some(session);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listen");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("fixture server");
        });
        Self {
            _directory: directory,
            address,
            home,
            generation,
            owner,
            other_admin,
            server,
        }
    }

    async fn connect(&self, token: &str) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
        let mut request = format!(
            "ws://{}/api/v1/codex_voice/calls/{}/events",
            self.address, self.generation,
        )
        .into_client_request()
        .expect("WS request");
        request.headers_mut().insert(
            "authorization",
            format!("Bearer {token}").parse().expect("fixture header"),
        );
        tokio_tungstenite::connect_async(request)
            .await
            .map(|(socket, _)| socket)
    }

    async fn start_daemon(&self) -> (cccc_client::DaemonClient, JoinHandle<anyhow::Result<()>>) {
        let daemon = tokio::spawn(cccc_daemon::run(self.home.clone()));
        let client = cccc_client::DaemonClient::new(self.home.clone());
        let ping = cccc_contracts::DaemonRequest {
            v: 1,
            op: "ping".into(),
            args: Default::default(),
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while !client.call(&ping).await.is_ok_and(|response| response.ok) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("isolated daemon ready");
        (client, daemon)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn send(socket: &mut Socket, event: Value) {
    socket
        .send(Message::Text(event.to_string().into()))
        .await
        .expect("browser frame");
}

async fn next_event(socket: &mut Socket, event: &str) -> Value {
    let mut saw_pause = false;
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(Ok(Message::Text(payload))) = socket.next().await {
            let value: Value = serde_json::from_str(&payload).expect("server event");
            if value["type"] == event {
                return value;
            }
            saw_pause |= value["type"] == "notification_status" && value["paused"] == true;
        }
        panic!("socket closed before {event}");
    })
    .await
    .unwrap_or_else(|e| {
        panic!("expected server event {event} (saw notification pause: {saw_pause}): {e}")
    })
}

fn chet() -> SelectedVoiceTarget {
    SelectedVoiceTarget {
        view: VoiceTargetView::chet(),
        member: None,
    }
}

fn provider_action(id: &str, turn: Option<&str>) -> Value {
    json!({"type":"provider_event","event":{
        "type":"delegation.created",
        "item":{"id":id,"type":"delegation","target":"client","user_bidi_turn_id":turn,
                "content":[{"type":"input_text","text":json!({
                    "action":"submit", "messages":[{"to":[{"name":"Chet"}],"text":"Check this."}],
                }).to_string()}]},
    }})
}

fn final_turn(id: &str, start_ms: u64, end_ms: u64, transcript: &str) -> Value {
    json!({"type":"provider_turn","event":"turn.done","turn":{
        "id":id,"role":"user","start_ms":start_ms,"end_ms":end_ms,"transcript":transcript,
    }})
}

#[tokio::test]
async fn another_page_stopping_the_call_sends_a_normal_close_reason() {
    let fixture = Fixture::start(chet()).await;
    let mut socket = fixture.connect(&fixture.owner).await.expect("owner socket");
    next_event(&mut socket, "ready").await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("HTTP client");
    let stopped: Value = client
        .delete(format!(
            "http://{}/api/v1/codex_voice/calls/{}",
            fixture.address, fixture.generation,
        ))
        .bearer_auth(&fixture.other_admin)
        .send()
        .await
        .expect("stop from the other page")
        .error_for_status()
        .expect("stop success")
        .json()
        .await
        .expect("stop response");
    assert_eq!(stopped["result"]["stopped"], true);
    let close = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Close(Some(frame)) = message {
                return frame;
            }
        }
        panic!("call socket did not report its normal close");
    })
    .await
    .expect("call close timeout");
    assert_eq!(
        close.code,
        tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Normal
    );
    assert_eq!(close.reason.as_str(), "call_stopped");
}

#[cfg(unix)]
#[tokio::test]
async fn formal_chet_start_rejection_records_its_own_start_problem() {
    use super::acp_regression_tests::{cold_fixture_with_source, isolated_child};

    if isolated_child(
        "codex_voice::realtime_tests::formal_chet_start_rejection_records_its_own_start_problem",
    ) {
        return;
    }
    let (directory, home, _, _, _) = cold_fixture_with_source("#!/bin/sh\nexit 1\n");
    std::fs::remove_file(directory.path().join("devin")).expect("remove fixture Runtime");
    let fixture = Fixture::start_in(directory, home, chet()).await;
    let mut socket = fixture.connect(&fixture.owner).await.expect("owner socket");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;

    send(&mut socket, provider_action("request", Some("turn"))).await;
    send(
        &mut socket,
        final_turn("turn", 9200, 11600, "Check the report."),
    )
    .await;
    let refused = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(refused["recipients"][0]["state"], "rejected");
    assert_eq!(refused["reason"], "codex_voice_analyst_start_failed");

    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("HTTP client");
    let status: Value = client
        .get(format!("http://{}/api/v1/chet/status", fixture.address))
        .bearer_auth(&fixture.owner)
        .send()
        .await
        .expect("Chet status")
        .error_for_status()
        .expect("Chet status success")
        .json()
        .await
        .expect("Chet status response");
    assert_eq!(
        status["result"]["start_problem"],
        json!({"code":"command_not_found"})
    );
    send(&mut socket, json!({"type":"stop"})).await;
}

#[tokio::test]
async fn formal_socket_owner_enables_notifications_only_after_media_and_refuses_unbound_input() {
    let fixture = Fixture::start(chet()).await;
    let groups = cccc_core::GroupStore::new(fixture.home.clone()).expect("Group store");
    let group = groups.create("Subscribed Group", "").expect("Group");
    let path = groups.ledger_path(&group.group_id).expect("Group ledger");
    let mut preferences = voice_notifications::preferences(&fixture.home).expect("preferences");
    preferences.groups.insert(
        group.group_id.clone(),
        cccc_contracts::voice_notifications::NotificationScope::ToUser,
    );
    voice_notifications::save_preferences(&fixture.home, preferences).expect("subscribe to Group");
    let append_report = |text| {
        let mut event = cccc_contracts::Event::new("chat.message", &group.group_id);
        event.by = "review".into();
        event.data = json!({"to":["user"],"text":text})
            .as_object()
            .expect("fixture message data")
            .clone();
        cccc_core::ledger::append(&path, &event).expect("append Group report");
        event.id
    };
    let rejected = fixture.connect(&fixture.other_admin).await;
    assert!(matches!(
        rejected,
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) if response.status().as_u16() == 403
    ));
    let mut socket = fixture
        .connect(&fixture.owner)
        .await
        .expect("owner connects");
    let ready = next_event(&mut socket, "ready").await;
    assert_eq!(
        ready["call"]["target"],
        json!({"kind":"chet","name":"Chet"})
    );
    assert!(ready["call"]["analyst_generation"].is_null());
    assert!(
        !voice_notifications::preferences(&fixture.home)
            .expect("still off")
            .chet_enabled
    );
    append_report("Arrived before the media was ready");
    send(&mut socket, json!({"type":"media_ready"})).await;
    let message = next_event(&mut socket, "preferences_changed").await;
    let preferences = voice_notifications::preferences(&fixture.home).expect("updated preferences");
    assert!(preferences.chet_enabled);
    assert_eq!(message["revision"], preferences.revision);
    let live = append_report("Arrived in the connected call");
    let report = next_event(&mut socket, "provider_command").await;
    assert_eq!(
        report["result_id"],
        format!("group-message:{}:{live}", group.group_id)
    );
    assert_eq!(report["wait_for_idle"], true);

    send(&mut socket, provider_action("missing-origin", None)).await;
    let receipt = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(receipt["reason"], "turn_origin_unconfirmed");
    assert_eq!(receipt["recipients"], json!([]));
    send(&mut socket, json!({"type":"stop"})).await;
}

#[tokio::test]
async fn formal_socket_rejects_an_action_spanning_an_acknowledged_switch() {
    let member = SelectedVoiceTarget {
        view: VoiceTargetView {
            identity: VoiceTarget::Member {
                group_id: "g_unavailable".into(),
                actor_id: "review".into(),
            },
            name: "Review".into(),
            group_title: Some("Prior Group".into()),
            runtime: None,
        },
        member: Some(VoiceMemberBinding {
            group_generation: "group-one".into(),
            scope_key: String::new(),
            member_generation: "member-one".into(),
        }),
    };
    // This fixture attaches to an existing call whose prior member is unavailable.
    // The next selection is a live Chet target and uses the normal control socket.
    let fixture = Fixture::start(member).await;
    let mut socket = fixture
        .connect(&fixture.owner)
        .await
        .expect("owner connects");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    let unavailable = next_event(&mut socket, "error").await;
    assert_eq!(unavailable["code"], "target_unavailable");
    send(
        &mut socket,
        json!({"type":"switch_target","request_id":"switch-1","target":{"kind":"chet"}}),
    )
    .await;
    let switching = next_event(&mut socket, "target_switching").await;
    assert_eq!(switching["request_id"], "switch-1");
    loop {
        let command = next_event(&mut socket, "provider_command").await;
        if command["switch_request_id"] == "switch-1" {
            let cue = command["message"]["content"][0]["text"]
                .as_str()
                .expect("switch cue");
            assert!(cue.contains("switch pending"));
            assert!(!cue.contains("Chet"));
            break;
        }
    }
    send(
        &mut socket,
        provider_action("during-boundary", Some("user-1")),
    )
    .await;
    send(&mut socket, json!({"type":"provider_receipt","pending":0,"context_ack":{
        "type":"session.context.appended","start_ms":1000,"end_ms":1100,"switch_request_id":"switch-1",
    }})).await;
    let changed = next_event(&mut socket, "target_changed").await;
    assert_eq!(changed["call"]["target_revision"], 2);
    assert_eq!(changed["call"]["target"]["name"], "Chet");
    let confirmed = next_event(&mut socket, "provider_command").await;
    let cue = confirmed["message"]["content"][0]["text"]
        .as_str()
        .expect("switch cue");
    assert!(cue.starts_with("CCCC target changed"));
    assert!(cue.contains("Chet"));
    send(
        &mut socket,
        final_turn("user-1", 900, 1200, "Check the logs."),
    )
    .await;
    let receipt = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(receipt["reason"], "turn_spans_switch");
    assert_eq!(receipt["target_revision"], 2);
    let notice = next_event(&mut socket, "switch_notice").await;
    assert_eq!(notice["target_revision"], 2);
    send(&mut socket, json!({"type":"stop"})).await;
}

#[cfg(unix)]
#[tokio::test]
async fn formal_socket_records_and_delivers_only_to_the_selected_member() {
    use super::acp_regression_tests::isolated_child;
    use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, GroupState};
    use cccc_core::{GroupStore, actors, group_scope, ledger, scope};

    if isolated_child(
        "codex_voice::realtime_tests::formal_socket_records_and_delivers_only_to_the_selected_member",
    ) {
        return;
    }
    let fixture = Fixture::start(chet()).await;
    let (client, daemon) = fixture.start_daemon().await;
    let workspace = fixture._directory.path().join("members");
    std::fs::create_dir(&workspace).expect("member workspace");
    let store = GroupStore::new(fixture.home.clone()).expect("group store");
    let created = store.create("Voice relay fixture", "").expect("group");
    let mut group = group_scope::attach(
        &store,
        &created.group_id,
        scope::detect(&workspace).expect("scope"),
    )
    .expect("scope attached");
    let selected = workspace.join("selected.txt");
    let other = workspace.join("other.txt");
    // Like the agent TUIs CCCC drives, the reader takes its terminal raw. A cooked
    // terminal caps a line at MAX_CANON (1024 bytes on macOS) and drops the rest of
    // the line, its Enter included, so the multi-kilobyte startup prompt would never
    // end its line and every later message would be lost.
    const CAPTURE: &str = "import codecs, os, sys, tty\ntty.setraw(0)\ndecode = codecs.getincrementaldecoder('utf-8')('replace').decode\nwith open(sys.argv[1], 'a', buffering=1) as output:\n print('ready', file=output)\n while data := os.read(0, 65536):\n  output.write(decode(data).replace('\\r', '\\n'))\n";
    for (id, path) in [("selected", &selected), ("other", &other)] {
        let mut actor = Actor::new(id);
        actor.title = "Same name".into();
        actor.runtime = ActorRuntime::Custom;
        actor.command = vec![
            "python3".into(),
            "-I".into(),
            "-B".into(),
            "-c".into(),
            CAPTURE.into(),
            path.display().to_string(),
        ];
        actors::add(&mut group, actor).expect("fixture actor");
    }
    group.state = GroupState::Active;
    group.running = true;
    store.save(&group).expect("active group");
    let actor_request = |op: &str, id| DaemonRequest {
        v: 1,
        op: op.into(),
        args: json!({"by":"user","group_id":group.group_id,"actor_id":id})
            .as_object()
            .expect("actor arguments")
            .clone(),
    };
    for id in ["selected", "other"] {
        let response = client
            .call(&actor_request("actor_start", id))
            .await
            .expect("actor start");
        assert!(response.ok, "actor start: {:?}", response.error);
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while !selected.is_file() || !other.is_file() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("fixture readers started");

    let mut socket = fixture.connect(&fixture.owner).await.expect("owner");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;
    send(
        &mut socket,
        provider_action("old-request", Some("old-turn")),
    )
    .await;
    send(
        &mut socket,
        json!({"type":"switch_target","request_id":"pick-member","target":{
            "kind":"member","group_id":group.group_id,"actor_id":"selected",
        }}),
    )
    .await;
    next_event(&mut socket, "target_switching").await;
    loop {
        if next_event(&mut socket, "provider_command").await["switch_request_id"] == "pick-member" {
            break;
        }
    }
    send(&mut socket, json!({"type":"provider_receipt","pending":0,"context_ack":{
        "type":"session.context.appended","start_ms":1000,"end_ms":1100,"switch_request_id":"pick-member",
    }})).await;
    let changed = next_event(&mut socket, "target_changed").await;
    assert_eq!(changed["call"]["target"]["actor_id"], "selected");
    send(
        &mut socket,
        final_turn("old-turn", 100, 900, "This belonged to Chet."),
    )
    .await;
    assert_eq!(
        next_event(&mut socket, "relay_outcome").await["reason"],
        "previous_target_superseded"
    );

    // Nearby speech in this same target interval is private unless delegated.
    send(
        &mut socket,
        final_turn("nearby", 1200, 2850, "Private aside before the task."),
    )
    .await;
    let transcript = "Read the build log. Do not modify any files.";
    let mut request = provider_action("member-request", Some("member-turn"));
    request["context"] =
        json!({"messages":[{"role":"assistant","text":"Private context sentinel"}]});
    send(&mut socket, request).await;
    send(
        &mut socket,
        provider_action("duplicate-member-request", Some("member-turn")),
    )
    .await;
    send(
        &mut socket,
        final_turn("member-turn", 3100, 5200, transcript),
    )
    .await;
    let receipt = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(receipt["recipients"][0]["state"], "recorded");
    assert_eq!(receipt["recipients"][0]["asked"], transcript);
    assert_eq!(receipt["recipients"][0]["group_id"], group.group_id);
    let path = store.ledger_path(&group.group_id).expect("group ledger");
    let messages: Vec<_> = ledger::read_all(&path)
        .expect("ledger")
        .into_iter()
        .filter(|event| event.kind == "chat.message")
        .collect();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].data["to"], json!(["selected"]));
    assert_eq!(messages[0].data["origin"], "voice_relay");
    assert_eq!(messages[0].data["text"], transcript);
    assert_eq!(receipt["recipients"][0]["event_id"], messages[0].id);

    let captured = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let text = std::fs::read_to_string(&selected).expect("selected receiver");
            if text.contains(transcript) {
                break text;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("selected member actually received the transcript");
    assert!(captured.contains("User speech relayed by CCCC realtime voice."));
    assert!(!captured.contains("Private context sentinel"));
    assert!(!captured.contains("Private aside before the task."));
    assert!(!captured.contains("This belonged to Chet."));
    assert!(!captured.contains("Check this."));
    assert!(
        !std::fs::read_to_string(&other)
            .expect("other receiver")
            .contains(transcript)
    );

    send(&mut socket, json!({"type":"stop"})).await;
    for id in ["selected", "other"] {
        let response = client
            .call(&actor_request("actor_stop", id))
            .await
            .expect("actor stop");
        assert!(response.ok, "actor stop: {:?}", response.error);
    }
    daemon.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn formal_chet_relays_the_verified_turn_and_only_private_context() {
    use super::acp_regression_tests::{cold_fixture_with_source, isolated_child};
    use cccc_contracts::voice_notifications::NotificationScope;
    use cccc_contracts::{Actor, Event, codex_voice::relay::with_source_note};
    use cccc_core::{GroupStore, ledger};

    if isolated_child(
        "codex_voice::realtime_tests::formal_chet_relays_the_verified_turn_and_only_private_context",
    ) {
        return;
    }
    let (directory, home, _, _, _) = cold_fixture_with_source(include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    ));
    let fixture = Fixture::start_in(directory, home, chet()).await;
    let mut socket = fixture.connect(&fixture.owner).await.expect("owner");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;

    // A listening cue falls between two user turns. Only the second
    // has a delegation. Wait for its final text, then admit it exactly once.
    send(
        &mut socket,
        final_turn("u1", 9200, 11600, "Try a test command."),
    )
    .await;
    send(
        &mut socket,
        json!({"type":"provider_turn","event":"turn.done","turn":{
            "id":"a1","role":"assistant","start_ms":11400,"end_ms":12200,
        }}),
    )
    .await;
    send(
        &mut socket,
        json!({"type":"provider_turn","event":"turn.created","turn":{
            "id":"private-turn","role":"user","start_ms":12000,"end_ms":12200,
        }}),
    )
    .await;
    let first = "Show the current date and time.";
    let private = "Earlier private context";
    let mut request = provider_action("private-request", Some("private-turn"));
    request["context"] = json!({"messages":[{"role":"user","text":private}]});
    send(&mut socket, request).await;
    send(
        &mut socket,
        provider_action("duplicate-request", Some("private-turn")),
    )
    .await;
    send(&mut socket, final_turn("private-turn", 12000, 15200, first)).await;
    let accepted = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(accepted["recipients"][0]["state"], "accepted");
    assert_eq!(accepted["recipients"][0]["asked"], first);

    let groups = GroupStore::new(fixture.home.clone()).expect("group store");
    let mut group = groups.create("Voice reporting fixture", "").expect("group");
    group.actors.push(Actor::new("reporter"));
    groups.save(&group).expect("group actor");
    let mut prefs = voice_notifications::preferences(&fixture.home).expect("preferences");
    prefs
        .groups
        .insert(group.group_id.clone(), NotificationScope::AllChat);
    voice_notifications::save_preferences(&fixture.home, prefs).expect("enable reports");
    let mut report = Event::new("chat.message", &group.group_id);
    report.by = "reporter".into();
    report.data = json!({"to":["user"],"message_mode":"send","text":"This is Group context."})
        .as_object()
        .expect("report")
        .clone();
    ledger::append(
        &groups.ledger_path(&group.group_id).expect("ledger"),
        &report,
    )
    .expect("Group report");
    let result_id = loop {
        let command = next_event(&mut socket, "provider_command").await;
        if let Some(id) = command["result_id"]
            .as_str()
            .filter(|id| id.starts_with("group-message:"))
        {
            break id.to_owned();
        }
    };
    let prepared = reqwest::Client::new()
        .post(format!(
            "http://{}/api/v1/codex_voice/calls/{}/notification-output",
            fixture.address, fixture.generation
        ))
        .bearer_auth(&fixture.owner)
        .json(&json!({"result_id":result_id}))
        .send()
        .await
        .expect("prepare Group notification")
        .error_for_status()
        .expect("prepared")
        .json::<Value>()
        .await
        .expect("Group context command");
    assert!(prepared.to_string().contains("This is Group context."));

    // The browser has not acknowledged output submission. The host already
    // made Group text available for injection into the conversation.
    let second = "Check whether the tests passed. Keep the files as they are.";
    let mut request = provider_action("mixed-request", Some("mixed-turn"));
    request["context"] = json!({"messages":[{"role":"assistant","text":"This is Group context."}]});
    send(&mut socket, request).await;
    send(&mut socket, final_turn("mixed-turn", 35000, 38800, second)).await;
    let accepted = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(accepted["recipients"][0]["state"], "accepted");
    assert_eq!(accepted["recipients"][0]["asked"], second);

    // Two nearby, completed turns each get a delegation. Never concatenate
    // them or let a duplicate signal send a second copy of the same turn.
    let query = "Run the report check.";
    let correction = "Cancel the report check. Do not run it.";
    send(&mut socket, final_turn("q", 41000, 43000, query)).await;
    send(&mut socket, final_turn("fix", 43300, 45800, correction)).await;
    for (id, turn) in [
        ("ask", "q"),
        ("ask", "q"),
        ("repeat", "q"),
        ("correct", "fix"),
    ] {
        send(&mut socket, provider_action(id, Some(turn))).await;
    }
    for expected in [query, correction] {
        let accepted = next_event(&mut socket, "relay_outcome").await;
        assert_eq!(accepted["recipients"][0]["state"], "accepted");
        assert_eq!(accepted["recipients"][0]["asked"], expected);
    }

    // A nearby valid transcript cannot supply a missing or conflicting one.
    for (id, text) in [("empty", ""), ("conflict", "Do not send this.")] {
        send(&mut socket, final_turn(id, 46000, 47000, text)).await;
        if id == "conflict" {
            send(&mut socket, final_turn(id, 46000, 47000, "Different.")).await;
        }
        send(&mut socket, provider_action(id, Some(id))).await;
        assert_eq!(
            next_event(&mut socket, "relay_outcome").await["reason"],
            "turn_text_unavailable"
        );
    }

    let requests = cccc_core::codex_voice_settings::workdir(&fixture.home)
        .expect("fixture workdir")
        .join("fixture_requests.jsonl");
    let prompts = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let prompts: Vec<_> = std::fs::read_to_string(&requests)
                .expect("fixture requests")
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter(|frame| frame["method"] == "session/prompt")
                .map(|frame| {
                    frame["params"]["prompt"][0]["text"]
                        .as_str()
                        .expect("prompt")
                        .to_owned()
                })
                .collect();
            if prompts.len() >= 4 {
                break prompts;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("all admitted requests reached Chet");
    assert_eq!(prompts.len(), 4);
    // The ACP host also sends its existing instructions on the first request.
    let excerpt = prompts[0]
        .split_once(&format!(
            "\n\n{}\n\n<voice_conversation_context>\n",
            with_source_note(first)
        ))
        .and_then(|(_, excerpt)| excerpt.strip_suffix("\n</voice_conversation_context>"))
        .expect("source note and current transcript before the excerpt");
    let excerpt: Value = serde_json::from_str(excerpt).expect("bounded context JSON");
    assert_eq!(excerpt["messages"][0]["text"], private);
    assert_eq!(prompts[1], with_source_note(second));
    assert_eq!(prompts[2], with_source_note(query));
    assert_eq!(prompts[3], with_source_note(correction));
    send(&mut socket, json!({"type":"stop"})).await;
}

#[cfg(unix)]
#[tokio::test]
async fn stopping_chet_detaches_it_without_stopping_a_formal_call() {
    use super::acp_regression_tests::{cold_fixture_with_source, isolated_child};

    if isolated_child(
        "codex_voice::realtime_tests::stopping_chet_detaches_it_without_stopping_a_formal_call",
    ) {
        return;
    }
    let (directory, home, _, _, _) = cold_fixture_with_source(include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    ));
    let fixture = Fixture::start_in(directory, home, chet()).await;
    let (_client, daemon) = fixture.start_daemon().await;
    let mut socket = fixture.connect(&fixture.owner).await.expect("owner");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;
    send(&mut socket, provider_action("first", Some("first-turn"))).await;
    send(
        &mut socket,
        final_turn("first-turn", 5000, 7400, "Please check the fixture"),
    )
    .await;
    let attached = next_event(&mut socket, "call_updated").await;
    assert!(attached["call"]["analyst_generation"].is_string());
    let accepted = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(accepted["recipients"][0]["state"], "accepted");

    // Hold the second proposal before its final transcript, and prove the
    // socket consumed it before the other page stops and restarts Chet.
    send(
        &mut socket,
        provider_action("waiting", Some("waiting-turn")),
    )
    .await;
    send(&mut socket, json!({"type":"heartbeat"})).await;
    next_event(&mut socket, "heartbeat").await;

    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("HTTP client");
    let stopped: Value = client
        .post(format!("http://{}/api/v1/chet/stop", fixture.address))
        .bearer_auth(&fixture.owner)
        .send()
        .await
        .expect("stop Chet")
        .error_for_status()
        .expect("successful Stop")
        .json()
        .await
        .expect("stop response");
    assert_eq!(stopped["result"]["manually_stopped"], true);
    let updated = next_event(&mut socket, "call_updated").await;
    assert_eq!(updated["call"]["generation"], fixture.generation);
    assert_eq!(updated["call"]["connected"], true);
    assert!(updated["call"]["analyst_generation"].is_null());
    assert_eq!(updated["call"]["target"], attached["call"]["target"]);
    assert_eq!(
        updated["call"]["target_revision"],
        attached["call"]["target_revision"]
    );

    client
        .post(format!("http://{}/api/v1/chet/start", fixture.address))
        .bearer_auth(&fixture.owner)
        .send()
        .await
        .expect("restart Chet")
        .error_for_status()
        .expect("successful Start");
    send(
        &mut socket,
        final_turn(
            "waiting-turn",
            10000,
            12400,
            "An earlier proposal awaiting its text",
        ),
    )
    .await;
    let stale = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(stale["reason"], "target_unavailable");
    assert_eq!(stale["recipients"][0]["state"], "rejected");
    assert_eq!(
        stale["recipients"][0]["asked"],
        "An earlier proposal awaiting its text"
    );

    client
        .post(format!("http://{}/api/v1/chet/stop", fixture.address))
        .bearer_auth(&fixture.owner)
        .send()
        .await
        .expect("stop newer Chet")
        .error_for_status()
        .expect("successful Stop");

    send(&mut socket, provider_action("second", Some("second-turn"))).await;
    send(
        &mut socket,
        final_turn("second-turn", 15000, 17400, "Please check after Stop"),
    )
    .await;
    let refused = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(refused["reason"], "chet_stopped");
    assert_eq!(refused["recipients"][0]["reason"], "chet_stopped");
    assert_eq!(refused["recipients"][0]["state"], "rejected");
    send(&mut socket, json!({"type":"stop"})).await;
    daemon.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn formal_chet_closes_accepted_work_in_history_log_and_output() {
    use super::acp_regression_tests::{cold_fixture_with_source, isolated_child};
    use cccc_core::chet_history::{Record, Store};
    use std::collections::BTreeSet;

    if isolated_child(
        "codex_voice::realtime_tests::formal_chet_closes_accepted_work_in_history_log_and_output",
    ) {
        return;
    }
    let source = include_str!("../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py")
        .replacen(
            "        if \"DISCONNECT_BEFORE_RECEIPT\" in text:",
            concat!(
                "        emit({\"method\": \"session/update\", \"params\": {\"sessionId\": session_id, ",
                "\"update\": {\"sessionUpdate\": \"user_message_chunk\", \"content\": {\"type\": \"text\", \"text\": text}}}})\n",
                "        if \"DISCONNECT_BEFORE_RECEIPT\" in text:",
            ),
            1,
        )
        .replacen("update(\"live:\" + text)", "update(\" \" if \"EMPTY_RESULT\" in text else \"live:\" + text)", 1)
        .replacen(
            "            if \"HOLD\" not in text:\n                finish()",
            concat!(
                "            if \"NO_STOP_REASON\" in text:\n",
                "                emit({\"id\": active, \"result\": {}})\n",
                "                active = None\n",
                "            elif \"HOLD\" not in text:\n                finish()",
            ),
            1,
        );
    let (directory, home, _, _, _) = cold_fixture_with_source(&source);
    let fixture = Fixture::start_in(directory, home, chet()).await;
    let (_client, daemon) = fixture.start_daemon().await;
    let mut socket = fixture.connect(&fixture.owner).await.expect("owner");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;
    let history = Store::new(fixture.home.root());

    for (i, (request, state, expected)) in [
        (
            "FAIL_AFTER_RECEIPT",
            "failed",
            "This request did not complete. Check the request in Chet for details.",
        ),
        (
            "EMPTY_RESULT",
            "completed_empty",
            "This request completed without a result to read out.",
        ),
        ("HOLD running", "cancelled", "This request was cancelled."),
        (
            "Cancel me while queued",
            "not_started",
            "This request did not start. Check the request in Chet for details.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let turn = format!("user-{i}");
        send(
            &mut socket,
            provider_action(&format!("task-{i}"), Some(&turn)),
        )
        .await;
        let start = 5000 + i as u64 * 5000;
        send(&mut socket, final_turn(&turn, start, start + 2400, request)).await;
        let accepted = next_event(&mut socket, "relay_outcome").await;
        assert_eq!(accepted["recipients"][0]["state"], "accepted");
        assert_eq!(accepted["recipients"][0]["asked"], request);
        if i == 2 {
            // Keep a real admitted turn open so the next accepted task waits in the host queue.
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let facts = history
                        .after(0, 100)
                        .expect("history after admission")
                        .records;
                    let input = facts.iter().find_map(|record| match record {
                        Record::VoiceDelegation { id, delegation, .. }
                            if delegation.text == request =>
                        {
                            Some(*id)
                        }
                        _ => None,
                    });
                    if input.is_some_and(|id| {
                        facts.iter().any(|record| {
                            matches!(record,
                        Record::Receipt { input_id, .. } if *input_id == id)
                        })
                    }) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("running voice request has a receipt");
            continue;
        }
        let expected = if i == 3 {
            send(&mut socket, json!({"type":"cancel_current"})).await;
            vec![
                (state, expected),
                ("cancelled", "This request was cancelled."),
            ]
        } else {
            vec![(state, expected)]
        };
        let (mut statuses, mut bodies) = (BTreeSet::new(), BTreeSet::new());
        tokio::time::timeout(Duration::from_secs(12), async {
            while statuses.len() < expected.len() || bodies.len() < expected.len() {
                let frame = socket.next().await.expect("open socket").expect("frame");
                let Message::Text(payload) = frame else {
                    continue;
                };
                let event: Value = serde_json::from_str(&payload).expect("server event");
                if event["type"] == "reply_received" {
                    let status = event["chet_status"]
                        .as_str()
                        .expect("confirmed terminal status");
                    assert_eq!(event["source"]["kind"], "chet");
                    let id: uuid::Uuid =
                        serde_json::from_value(event["reply_id"].clone()).expect("history ID");
                    let facts = history.after(0, 100).expect("history before log").records;
                    assert!(facts.iter().any(|record| match record {
                        Record::Result {
                            id: fact, outcome, ..
                        } if *fact == id => {
                            if status == "completed_empty" {
                                outcome.status == "completed" && outcome.text.trim().is_empty()
                            } else {
                                outcome.status == status
                            }
                        }
                        Record::NotStarted { id: fact, .. } if *fact == id =>
                            status == "not_started",
                        _ => false,
                    }));
                    assert!(statuses.insert(status.to_owned()), "duplicate terminal log");
                } else if let Some(id) = event["result_id"]
                    .as_str()
                    .filter(|_| event["type"] == "provider_command")
                {
                    assert_eq!(event["wait_for_idle"], true);
                    let response = reqwest::Client::new()
                        .post(format!(
                            "http://{}/api/v1/codex_voice/calls/{}/notification-output",
                            fixture.address, fixture.generation
                        ))
                        .bearer_auth(&fixture.owner)
                        .json(&json!({"result_id":id}))
                        .send()
                        .await
                        .expect("preflight")
                        .error_for_status()
                        .expect("prepared")
                        .json::<Value>()
                        .await
                        .expect("provider command");
                    let body = response["result"]["message"]["content"][0]["text"]
                        .as_str()
                        .expect("report");
                    assert!(body.contains("first say in the user's language that it is from Chet"));
                    let (_, payload) = body.split_once('\n').expect("report payload");
                    let payload: Value = serde_json::from_str(payload).expect("structured report");
                    let text = payload["messages"][0]["text"].as_str().expect("fixed text");
                    assert!(bodies.insert(text.to_owned()), "duplicate terminal report");
                    send(
                        &mut socket,
                        json!({"type":"notification_output_submitted","result_id":id}),
                    )
                    .await;
                }
            }
        })
        .await
        .expect("all Chet outcomes reach the call and the provider preflight");
        assert_eq!(
            statuses,
            expected
                .iter()
                .map(|(status, _)| (*status).to_owned())
                .collect()
        );
        assert_eq!(
            bodies,
            expected
                .iter()
                .map(|(_, text)| (*text).to_owned())
                .collect()
        );
    }

    for (id, start, request) in [
        ("missing-end", 26000, "NO_STOP_REASON"),
        ("after-missing", 31000, "Run the next check"),
    ] {
        send(&mut socket, provider_action(id, Some(id))).await;
        send(&mut socket, final_turn(id, start, start + 2400, request)).await;
        let accepted = next_event(&mut socket, "relay_outcome").await;
        assert_eq!(accepted["recipients"][0]["state"], "accepted");
    }
    // A later request completed through the same writer. Any earlier terminal
    // fact would now be visible, and both reports have crossed the scan boundary.
    let reply = next_event(&mut socket, "reply_received").await;
    assert_eq!(reply["topic"], "Run the next check");
    assert!(reply["chet_status"].is_null());
    let facts = history
        .after(0, 100)
        .expect("history after next request")
        .records;
    let input = facts
        .iter()
        .find_map(|record| match record {
            Record::VoiceDelegation { id, delegation, .. }
                if delegation.text == "NO_STOP_REASON" =>
            {
                Some(*id)
            }
            _ => None,
        })
        .expect("unknown request recorded");
    assert!(facts.iter().any(|record| matches!(record,
        Record::Receipt { input_id, .. } if *input_id == input)));
    assert!(!facts.iter().any(|record| match record {
        Record::Result { input_ids, .. } => input_ids.contains(&input),
        Record::NotStarted { input_id, .. } => *input_id == input,
        _ => false,
    }));
    // The reply above is read from Chet's history; the voice report comes from a
    // separate scan of that history, so give it time to record the last result.
    let results = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let results = voice_notifications::snapshot(&fixture.home)
                .expect("reports")
                .results
                .len();
            if results >= 5 {
                break results;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("voice reports recorded");
    assert_eq!(results, 5);
    let request_log = cccc_core::codex_voice_settings::workdir(&fixture.home)
        .expect("fixture workdir")
        .join("fixture_requests.jsonl");
    let prompt_count = std::fs::read_to_string(request_log)
        .expect("Runtime prompt log")
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            message["method"] == "session/prompt"
                && message["params"]["prompt"][0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("NO_STOP_REASON"))
        })
        .count();
    assert_eq!(prompt_count, 1, "unconfirmed request is not replayed");
    send(&mut socket, json!({"type":"stop"})).await;
    daemon.abort();
}

#[tokio::test]
async fn formal_notification_preflight_uses_the_owner_and_exact_viewed_result() {
    use cccc_core::chet_history::{Outcome, Store, TextRequest};
    let fixture = Fixture::start(chet()).await;
    let (_, daemon) = fixture.start_daemon().await;
    let mut socket = fixture
        .connect(&fixture.owner)
        .await
        .expect("owner connects");
    next_event(&mut socket, "ready").await;
    send(&mut socket, json!({"type":"media_ready"})).await;
    next_event(&mut socket, "preferences_changed").await;

    let history = Store::new(fixture.home.root());
    let input = uuid::Uuid::new_v4();
    let result = uuid::Uuid::new_v4();
    history
        .register_input(
            input,
            TextRequest {
                text: "Check the fixture".into(),
                context: None,
            },
        )
        .expect("fixture request");
    history
        .record_result(
            result,
            vec![input],
            Outcome {
                generation: "fixture-chet".into(),
                turn_id: "fixture-turn".into(),
                status: "completed".into(),
                text: "The implementation check is complete.".into(),
                error: "Private diagnostic".into(),
            },
        )
        .expect("fixture result");

    let id = loop {
        let command = next_event(&mut socket, "provider_command").await;
        if let Some(id) = command["result_id"].as_str() {
            assert_eq!(command["wait_for_idle"], true);
            assert!(!command.to_string().contains("implementation check"));
            break id.to_owned();
        }
    };
    let http = reqwest::Client::new();
    let base = format!("http://{}/api/v1/codex_voice", fixture.address);
    let url = format!("{base}/calls/{}/notification-output", fixture.generation);
    let forbidden = http
        .post(&url)
        .bearer_auth(&fixture.other_admin)
        .json(&json!({"result_id":id}))
        .send()
        .await
        .expect("other admin");
    assert_eq!(forbidden.status(), reqwest::StatusCode::FORBIDDEN);
    let prepare = || {
        http.post(&url)
            .bearer_auth(&fixture.owner)
            .json(&json!({"result_id":id}))
            .send()
    };
    let prepared = prepare()
        .await
        .expect("owner preflight")
        .error_for_status()
        .expect("prepared")
        .json::<Value>()
        .await
        .expect("prepared report");
    let body = prepared["result"]["message"]["content"][0]["text"]
        .as_str()
        .expect("excerpt");
    assert!(body.contains("The implementation check is complete."));
    assert!(!body.contains("Private diagnostic"));

    http.post(format!("{base}/messages/viewed"))
        .bearer_auth(&fixture.owner)
        .json(&json!({"chet_result_ids":[result]}))
        .send()
        .await
        .expect("viewed")
        .error_for_status()
        .expect("viewed saved");
    let suppressed = prepare()
        .await
        .expect("owner preflight")
        .error_for_status()
        .expect("suppressed")
        .json::<Value>()
        .await
        .expect("suppression response");
    assert!(suppressed["result"]["message"].is_null());
    send(&mut socket, json!({"type":"stop"})).await;
    daemon.abort();
}
