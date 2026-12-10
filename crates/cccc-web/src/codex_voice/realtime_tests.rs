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
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(Ok(Message::Text(payload))) = socket.next().await {
            let value: Value = serde_json::from_str(&payload).expect("server event");
            if value["type"] == event {
                return value;
            }
        }
        panic!("socket closed before {event}");
    })
    .await
    .expect("expected server event")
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

#[tokio::test]
async fn formal_socket_owner_enables_notifications_only_after_media_and_refuses_unbound_input() {
    let fixture = Fixture::start(chet()).await;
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
    send(&mut socket, json!({"type":"media_ready"})).await;
    let message = next_event(&mut socket, "preferences_changed").await;
    let preferences = voice_notifications::preferences(&fixture.home).expect("updated preferences");
    assert!(preferences.chet_enabled);
    assert_eq!(message["revision"], preferences.revision);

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
    send(
        &mut socket,
        json!({"type":"provider_turn","event":"turn.done","turn":{
            "id":"user-1","role":"user","start_ms":900,"end_ms":1200,
        }}),
    )
    .await;
    let receipt = next_event(&mut socket, "relay_outcome").await;
    assert_eq!(receipt["reason"], "turn_spans_switch");
    assert_eq!(receipt["target_revision"], 2);
    let notice = next_event(&mut socket, "switch_notice").await;
    assert_eq!(notice["target_revision"], 2);
    send(&mut socket, json!({"type":"stop"})).await;
}

#[tokio::test]
async fn formal_notification_preflight_uses_the_owner_and_exact_viewed_result() {
    use cccc_core::chet_history::{Outcome, Store, TextRequest};
    let fixture = Fixture::start(chet()).await;
    let daemon = tokio::spawn(cccc_daemon::run(fixture.home.clone()));
    let client = cccc_client::DaemonClient::new(fixture.home.clone());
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
