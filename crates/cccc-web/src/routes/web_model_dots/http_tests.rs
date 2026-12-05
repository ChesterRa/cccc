//! Shared-entrance tests use an owned Home and in-process HTTP router. No
//! browser, provider CLI or callback connection is used. Test options never
//! modify the process environment.
use super::super::remote_maintenance_test_daemon::TestDaemons;
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, Event};
use cccc_core::{GroupStore, HomeLayout, access_tokens::AccessTokenStore, actors, ledger};
use std::time::Duration;
use tower::ServiceExt;

struct Fixture {
    _temp: tempfile::TempDir,
    state: AppState,
    router: Router,
    group_id: String,
    connector_id: String,
    secret: String,
    admin: String,
    daemon: Option<tokio::task::JoinHandle<()>>,
    daemon_sources: TestDaemons,
}

impl Fixture {
    fn new() -> Self {
        let daemon_sources = TestDaemons::new();
        let temp = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("Shared ChatGPT", "").expect("group");
        for (id, runtime) in [
            ("browser", ActorRuntime::WebModel),
            ("dots", ActorRuntime::ChatgptDots),
        ] {
            let mut actor = Actor::new(id);
            actor.runtime = runtime;
            actor.enabled = false;
            actors::add(&mut group, actor).expect("actor");
        }
        store.save(&group).expect("save");
        let configured = connectors::configure(&home).expect("connector");
        let connector_id = configured["connector"]["connector_id"]
            .as_str()
            .expect("id")
            .to_owned();
        let secret = configured["secret"].as_str().expect("secret").to_owned();
        connectors::bind_dots(
            &home,
            &connector_id,
            &group.group_id,
            "dots",
            &group.actors[1].generation,
        )
        .expect("Dots binding");
        let metadata =
            json!({"openai/session":"synthetic-browser-session","openai/subject":"synthetic-user"});
        let session_key =
            connectors::session_key(&configured["connector"], &metadata).expect("session key");
        let pair = connectors::begin_pairing(
            &home,
            &connector_id,
            &group.group_id,
            "browser",
            &group.actors[0].generation,
            false,
        )
        .expect("pair");
        connectors::accept_pairing(
            &home,
            &connector_id,
            pair["code"].as_str().expect("code"),
            &session_key,
        )
        .expect("accept");
        connectors::confirm_pairing(
            &home,
            &connector_id,
            &group.group_id,
            "browser",
            &group.actors[0].generation,
            pair["pairing_id"].as_str().expect("pair id"),
            "https://chatgpt.com/c/synthetic-browser",
        )
        .expect("browser binding");
        let admin = AccessTokenStore::new(home.clone())
            .expect("access store")
            .create("admin", Vec::new(), true, None)
            .expect("admin")
            .token;
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let (router, _, _, state) = crate::app_with_shutdown(
            home,
            shutdown,
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "dots-http-fixture".into(),
        );
        Self {
            _temp: temp,
            state,
            router,
            group_id: group.group_id,
            connector_id,
            secret,
            admin,
            daemon: None,
            daemon_sources,
        }
    }

    async fn start_daemon(&mut self) {
        let home = self.state.home.clone();
        self.daemon = Some(self.daemon_sources.spawn(home));
        self.daemon_sources.started(&self.state.client).await;
    }

    #[cfg(target_os = "linux")]
    async fn restart_preserving(&mut self) {
        let ping = self
            .state
            .client
            .call(&DaemonRequest {
                v: 1,
                op: "ping".into(),
                args: Default::default(),
            })
            .await
            .expect("daemon identity before maintenance");
        assert!(ping.ok);
        let daemon_pid = u32::try_from(ping.result["pid"].as_u64().expect("daemon PID"))
            .expect("native daemon PID");
        if self.daemon_sources.runs_in_test_process() {
            let candidate = cccc_core::update_capabilities::UpdateCapabilities {
                preserve_agents: true,
                owner_contracts: vec![1],
                mcp_daemon_contracts: cccc_contracts::MCP_DAEMON_ACCEPTED_CONTRACTS.to_vec(),
                ..Default::default()
            };
            assert!(
                cccc_daemon::session_owner::preservation_check(&self.state.home, &candidate)
                    .await
                    .allowed
            );
        }
        let response = self
            .state
            .client
            .call(&DaemonRequest {
                v: 1,
                op: "shutdown_preserving_agents".into(),
                args: Default::default(),
            })
            .await
            .expect("maintenance request");
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.result["mode"], "preserve_agents");
        tokio::time::timeout(Duration::from_secs(5), self.daemon.take().expect("daemon"))
            .await
            .expect("maintenance timeout")
            .expect("daemon task");
        let receipt = cccc_daemon::session_owner::read_shutdown_report(
            &self.state.home,
            daemon_pid,
            response.result["request_id"].as_str(),
        )
        .expect("shutdown report")
        .expect("matching maintenance receipt");
        assert!(receipt.retained.is_empty() && receipt.confirmed_stopped.is_empty());
        if self.daemon_sources.expects_remote_receipt() {
            assert_eq!(receipt.unconfirmed.len(), 1);
            assert_eq!(receipt.unconfirmed[0].group_id, self.group_id);
            assert_eq!(receipt.unconfirmed[0].actor_id, "dots");
            assert!(receipt.unconfirmed[0].owner_id.is_none());
            assert!(receipt.unconfirmed[0].generation.is_none());
        } else {
            assert!(
                receipt.unconfirmed.is_empty(),
                "selected old build has no remote receipt rows"
            );
        }
        let _ = self.state.shutdown.send(());
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let (router, _, _, state) = crate::app_with_shutdown(
            self.state.home.clone(),
            shutdown,
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "dots-http-after-maintenance".into(),
        );
        self.router = router;
        self.state = state;
        self.start_daemon().await;
        if self.daemon_sources.runs_in_test_process() {
            let observed =
                cccc_daemon::session_owner::observations(&self.state.home, Duration::from_secs(5))
                    .await
                    .expect("remote observations");
            assert!(observed.running.is_empty());
            assert_eq!(observed.unconfirmed.len(), 1);
            assert!(observed.unconfirmed[0].owner_id.is_none());
            assert!(observed.unconfirmed[0].generation.is_none());
        }
    }

    fn connector(&self) -> Value {
        connectors::load(&self.state.home)
            .expect("load")
            .into_iter()
            .find(|connector| connector["connector_id"] == self.connector_id)
            .expect("connector")
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .expect("body");
        (
            status,
            serde_json::from_slice(&body).expect("JSON response"),
        )
    }

    fn mcp_request(&self, method: &str, mut params: Value, modern: bool) -> Request<Body> {
        let mut builder = Request::builder()
            .method("POST")
            .uri(format!("/mcp/web-model/{}", self.connector_id))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.secret));
        if modern {
            params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(protocol::VERSION);
            params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
            builder = builder
                .header("mcp-protocol-version", protocol::VERSION)
                .header("mcp-method", method);
            if method == "tools/call" {
                builder = builder.header("mcp-name", params["name"].as_str().expect("tool name"));
            }
        }
        builder
            .body(Body::from(
                json!({"jsonrpc":"2.0","id":"fixture-request","method":method,"params":params})
                    .to_string(),
            ))
            .expect("request")
    }

    async fn mcp(&self, method: &str, params: Value, modern: bool) -> (StatusCode, Value) {
        self.send(self.mcp_request(method, params, modern)).await
    }

    async fn admin_get(&self, uri: &str) -> (StatusCode, Value) {
        self.send(
            Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {}", self.admin))
                .body(Body::empty())
                .expect("request"),
        )
        .await
    }

    async fn close(&mut self) {
        let _ = self.state.shutdown.send(());
        if let Some(daemon) = self.daemon.take() {
            self.state
                .client
                .call(&DaemonRequest {
                    v: 1,
                    op: "shutdown".into(),
                    args: Default::default(),
                })
                .await
                .expect("owned shutdown");
            tokio::time::timeout(Duration::from_secs(5), daemon)
                .await
                .expect("shutdown timeout")
                .expect("daemon task");
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.state.shutdown.send(());
        if let Some(daemon) = self.daemon.take() {
            daemon.abort();
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn claimed_dot_turn_survives_maintenance_without_replaying_input() {
    let mut fixture = Fixture::new();
    let groups = GroupStore::new(fixture.state.home.clone()).expect("store");
    groups
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.state = cccc_contracts::GroupState::Active;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("enable Dot");
    fixture.start_daemon().await;
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        connector["dots"]["subscription"] = json!({"enabled":true,
            "subscription_id":"maintenance-subscription",
            "callback_url":"https://callback.invalid/maintenance",
            "signing_secret":"synthetic-maintenance-key","expires_at_ms":null});
        Ok(())
    })
    .expect("subscription without a callback worker");
    let pairing = connectors::begin_dots_pairing(&fixture.state.home, &fixture.connector_id)
        .expect("pairing")
        .expect("new pairing");
    let metadata = json!({"openai/session":"synthetic-maintenance-dot",
        "openai/subject":"synthetic-maintenance-user"});
    let (_, paired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair",
            "arguments":{"code":pairing["code"]},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(
        paired["result"]["isError"], false,
        "pairing requires the owned daemon before maintenance can be tested"
    );
    assert_eq!(paired["result"]["structuredContent"]["state"], "bound");
    let mut source = Event::new("chat.message", &fixture.group_id);
    source.by = "user".into();
    source.data = json!({"to":["dots"],"message_mode":"send",
        "text":"one Dot task across maintenance"})
    .as_object()
    .expect("source")
    .clone();
    let ledger_path = groups.ledger_path(&fixture.group_id).expect("ledger");
    ledger::append(&ledger_path, &source).expect("append source");
    let next = || DaemonRequest {
        v: 1,
        op: "dots_events_next_delivery".into(),
        args: json!({"by":"user"}).as_object().expect("args").clone(),
    };
    let response = fixture.state.client.call(&next()).await.expect("wake");
    assert!(response.ok, "{:?}", response.error);
    let delivery = response.result["delivery"].clone();
    assert_eq!(delivery["attempt"], 1);
    let connector_before = fixture.connector();

    // Preserve a wake whose peer may have received it without returning an
    // HTTP receipt. Its retry is the same wake, never a new business input.
    fixture.restart_preserving().await;
    assert!(
        fixture.connector() == connector_before,
        "maintenance must preserve the saved connector state"
    );
    let response = fixture
        .state
        .client
        .call(&next())
        .await
        .expect("leased wake");
    assert!(response.ok, "{:?}", response.error);
    assert!(response.result["delivery"].is_null());
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        connector["dots"]["wake"]["sent_at_ms"] = json!(0);
        Ok(())
    })
    .expect("expire only the sending lease");
    let response = fixture
        .state
        .client
        .call(&next())
        .await
        .expect("retry wake");
    assert!(response.ok, "{:?}", response.error);
    let retried = &response.result["delivery"];
    assert_eq!(retried["event_id"], delivery["event_id"]);
    assert_eq!(retried["epoch"], delivery["epoch"]);
    assert_eq!(retried["event"], delivery["event"]);
    assert_eq!(retried["attempt"], 2);
    let (_, claim) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn",
            "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(claim["result"]["isError"], false);
    let work = claim["result"]["structuredContent"].clone();
    assert_eq!(work["status"], "work_available");
    assert_eq!(work["turn"]["event_ids"], json!([source.id]));
    let connector_claimed = fixture.connector();

    fixture.restart_preserving().await;
    assert!(
        fixture.connector() == connector_claimed,
        "maintenance must preserve the original execution state"
    );
    let (_, duplicate) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn",
            "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(
        duplicate["result"]["structuredContent"]["status"],
        "turn_in_progress"
    );
    let (_, reply) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_message_reply",
            "arguments":{"actor_token":work["actor_token"],"event_id":source.id,
                "text":"Original Dot turn completed after restart","mode":"send",
                "insight":"One claimed turn retains its authority"}}),
            true,
        )
        .await;
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    let completion = json!({"actor_token":work["actor_token"],
        "turn_id":work["turn"]["turn_id"],"event_ids":work["turn"]["event_ids"]});
    for _ in 0..2 {
        let (_, result) = fixture
            .mcp(
                "tools/call",
                json!({"name":"cccc_runtime_complete_turn",
                "arguments":completion}),
                true,
            )
            .await;
        assert_ne!(result["result"]["isError"], true, "{result}");
    }
    let response = fixture
        .state
        .client
        .call(&next())
        .await
        .expect("no extra wake");
    assert!(response.ok, "{:?}", response.error);
    assert!(response.result["delivery"].is_null());
    let events = ledger::read_all(&ledger_path).expect("events");
    assert_eq!(
        events.iter().filter(|event| event.id == source.id).count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "runtime.delivery"
                && event.data["source_event_id"] == source.id
                && event.data["state"] == "accepted")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "runtime.turn.completed"
                && event.data["turn_id"] == work["turn"]["turn_id"])
            .count(),
        1
    );
    fixture.daemon_sources.assert_switched();
    fixture.close().await;
}

#[tokio::test]
async fn authenticated_modern_scan_and_legacy_catalog_share_the_same_connector() {
    let mut fixture = Fixture::new();
    for method in ["server/discover", "events/list", "tools/list"] {
        let (status, response) = fixture.mcp(method, json!({}), true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["id"], "fixture-request");
        assert_eq!(response["result"]["resultType"], "complete");
        assert_eq!(response["result"]["cacheScope"], "private");
        match method {
            "server/discover" => {
                assert_eq!(
                    response["result"]["supportedVersions"],
                    json!([protocol::VERSION])
                );
                assert!(response["result"]["capabilities"]["events"].is_object());
                assert_eq!(
                    response["result"]["instructions"],
                    cccc_mcp::CAPABILITY_INSTRUCTIONS
                );
            }
            "events/list" => {
                let event = &response["result"]["events"][0];
                assert_eq!(event["name"], EVENT_NAME);
                let description = event["inputSchema"]["properties"]["actor_token"]["description"]
                    .as_str()
                    .expect("subscription credential purpose");
                assert!(description.contains("subscription only"));
                assert!(description.contains("cannot claim work"));
            }
            _ => assert!(
                response["result"]["tools"]
                    .as_array()
                    .is_some_and(|tools| !tools.is_empty())
            ),
        }
    }
    let (status, initialized) = fixture.mcp("initialize", json!({}), false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        initialized["result"]["instructions"],
        cccc_mcp::CAPABILITY_INSTRUCTIONS
    );
    let (status, legacy) = fixture.mcp("tools/list", json!({}), false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(legacy["result"]["resultType"].is_null());
    let (_, modern) = fixture.mcp("tools/list", json!({}), true).await;
    assert_eq!(legacy["result"]["tools"], modern["result"]["tools"]);
    for tool in legacy["result"]["tools"].as_array().expect("tools") {
        if matches!(
            tool["name"].as_str(),
            Some("cccc_pair" | "cccc_runtime_wait_next_turn")
        ) {
            assert!(tool["inputSchema"]["properties"]["actor_token"].is_null());
        } else {
            assert!(tool["inputSchema"]["properties"]["actor_token"].is_object());
            assert!(
                !tool["inputSchema"]["required"]
                    .as_array()
                    .is_some_and(|required| required.contains(&json!("actor_token")))
            );
        }
    }
    assert!(fixture.connector()["dots"]["wake"].is_null());
    fixture.close().await;
}

#[tokio::test]
async fn shared_mcp_authentication_is_required_for_discovery_and_event_catalogs() {
    let mut fixture = Fixture::new();
    for method in ["server/discover", "events/list"] {
        let mut request = fixture.mcp_request(method, json!({}), true);
        request.headers_mut().remove(header::AUTHORIZATION);
        let (status, _) = fixture.send(request).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let mut request = fixture.mcp_request(method, json!({}), true);
        request.headers_mut().insert(
            header::AUTHORIZATION,
            "Bearer invalid-synthetic-credential"
                .parse()
                .expect("header"),
        );
        let (status, _) = fixture.send(request).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    fixture.close().await;
}

#[tokio::test]
async fn invalid_event_credentials_never_fall_back_to_a_paired_browser_session() {
    let mut fixture = Fixture::new();
    for token in [Value::Null, json!("invalid-event-credential")] {
        let arguments = if token.is_null() {
            json!({})
        } else {
            json!({"actor_token":token})
        };
        let metadata = if token.is_null() {
            json!({})
        } else {
            json!({"openai/session":"synthetic-browser-session","openai/subject":"synthetic-user"})
        };
        let (status,response) = fixture.mcp("tools/call",json!({"name":"cccc_runtime_wait_next_turn","arguments":arguments,"_meta":metadata}),true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["result"]["isError"], true);
        assert!(response["result"]["structuredContent"]["turn"].is_null());
    }
    let connector = fixture.connector();
    let binding = connectors::binding_for_actor(
        &connector,
        &fixture.group_id,
        "dots",
        connector["dots"]["generation"]
            .as_str()
            .expect("generation"),
    )
    .expect("binding");
    let subscription =
        connectors::dots_subscription_token(&connector, &binding).expect("subscription token");
    let (_, response) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn","arguments":{"actor_token":subscription}}),
            true,
        )
        .await;
    assert_eq!(response["result"]["isError"], true);
    assert!(fixture.connector()["dots"]["execution"].is_null());
    fixture.close().await;
}

#[tokio::test]
async fn rejected_pairing_remains_in_shared_diagnostics_after_status_reads() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let pair = connectors::begin_dots_pairing(&fixture.state.home, &fixture.connector_id)
        .expect("setup")
        .expect("new pair");
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        let key = json!([fixture.group_id, "dots"]).to_string();
        connector["pairings"][key]["expires_at_ms"] = json!(0);
        Ok(())
    })
    .expect("expire fixture code");
    let metadata = json!({"openai/session":"synthetic-dot-session"});
    let (_, rejected) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair","arguments":{"code":pair["code"]},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(rejected["result"]["isError"], true);
    assert_eq!(fixture.connector()["last_error"], "pairing_expired");
    let (_, observed) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_connector_status","arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_ne!(observed["result"]["isError"], true);
    let (_, listed) = fixture.admin_get("/api/v1/web-model/connectors").await;
    let log = &listed["result"]["connectors"][0]["events_log"];
    assert_eq!(log.as_array().expect("diagnostics").len(), 1);
    assert_eq!(log[0]["tool_name"], "cccc_pair");
    assert_eq!(log[0]["ok"], false);
    assert_eq!(log[0]["reason"], "pairing_expired");
    assert!(
        !listed
            .to_string()
            .contains(pair["code"].as_str().expect("code"))
    );
    assert!(!listed.to_string().contains(&fixture.secret));
    assert!(fixture.connector()["dots"]["execution"].is_null());
    fixture.close().await;
}

#[tokio::test]
async fn paused_dot_pairing_preserves_identity_and_resumes_without_repairing() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let pair = connectors::begin_dots_pairing(&fixture.state.home, &fixture.connector_id)
        .expect("setup")
        .expect("new Dot pair");
    let metadata = json!({"openai/session":"synthetic-dot-session",
        "openai/subject":"synthetic-user","openai/organization":"synthetic-org"});
    let (_, paired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair",
        "arguments":{"code":pair["code"]},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(paired["result"]["structuredContent"]["state"], "bound");
    let (_, paused) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn",
        "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(paused["result"]["isError"], true);
    assert!(
        paused["result"]["structuredContent"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("paired_actor_stopped"))
    );
    let (_, status) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_connector_status",
        "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    let status = &status["result"]["structuredContent"];
    assert_eq!(status["paired"], true);
    assert_eq!(status["enabled"], false);
    assert_eq!(status["subscribed"], false);
    // Setup phases retain their priority while the independent access flag is
    // paused; consumers must not infer enabled state from the phase alone.
    assert_eq!(status["state"], "waiting_subscription");
    let mut changed = metadata.clone();
    changed["openai/organization"] = json!("synthetic-other-org");
    changed["unrelated-private-metadata"] = json!("synthetic-do-not-log");
    let (_, unpaired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn",
        "arguments":{},"_meta":changed}),
            true,
        )
        .await;
    assert!(
        unpaired["result"]["structuredContent"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("conversation_not_paired"))
    );
    let (_, listed) = fixture.admin_get("/api/v1/web-model/connectors").await;
    let log = &listed["result"]["connectors"][0]["events_log"];
    assert_eq!(log.as_array().expect("diagnostics").len(), 3);
    assert_eq!(log[1]["reason"], "paired_actor_stopped");
    assert_eq!(log[2]["reason"], "conversation_not_paired");
    assert_eq!(log[0]["host_identity"], log[1]["host_identity"]);
    for field in ["session", "subject"] {
        assert_eq!(
            log[0]["host_identity"][field],
            log[2]["host_identity"][field]
        );
    }
    assert_ne!(
        log[0]["host_identity"]["organization"],
        log[2]["host_identity"]["organization"]
    );
    for private in [
        "synthetic-dot-session",
        "synthetic-user",
        "synthetic-org",
        "synthetic-other-org",
        "synthetic-do-not-log",
        &fixture.secret,
        pair["code"].as_str().expect("code"),
    ] {
        assert!(!listed.to_string().contains(private));
    }
    let before = fixture.connector()["bindings"].clone();
    let groups = GroupStore::new(fixture.state.home.clone()).expect("store");
    groups
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.state = cccc_contracts::GroupState::Active;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("resume access without provider work");
    let (_, resumed) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn",
        "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_ne!(resumed["result"]["isError"], true, "{resumed}");
    assert_eq!(resumed["result"]["structuredContent"]["status"], "idle");
    assert_eq!(
        fixture.connector()["events_log"][3]["host_identity"],
        log[0]["host_identity"]
    );
    let after = fixture.connector()["bindings"].clone();
    let key = json!([fixture.group_id, "dots"]).to_string();
    for field in ["session_key", "revision", "generation", "pairing_id"] {
        assert_eq!(before[&key][field], after[&key][field]);
    }
    assert!(fixture.connector()["dots"]["execution"].is_null());
    fixture.close().await;
}

#[tokio::test]
async fn paired_dot_status_waits_for_subscription_without_creating_work() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let pair = connectors::begin_dots_pairing(&fixture.state.home, &fixture.connector_id)
        .expect("setup")
        .expect("new Dot pair");
    let metadata = json!({"openai/session":"synthetic-dot-session"});
    let (_, paired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair",
        "arguments":{"code":pair["code"]},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(paired["result"]["structuredContent"]["state"], "bound");
    let groups = GroupStore::new(fixture.state.home.clone()).expect("store");
    groups
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.state = cccc_contracts::GroupState::Active;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("enable Dot");
    let before = fixture.connector()["dots"].clone();
    let ledger_before = std::fs::read(groups.ledger_path(&fixture.group_id).expect("ledger"))
        .expect("ledger bytes");
    let (_, response) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_connector_status",
        "arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(
        response["result"]["structuredContent"]["state"],
        "waiting_subscription"
    );
    assert_eq!(response["result"]["structuredContent"]["paired"], true);
    assert!(fixture.connector()["dots"] == before);
    assert_only_background_activity_appended(
        &groups.ledger_path(&fixture.group_id).expect("ledger"),
        &ledger_before,
        "reading connector status",
    );
    fixture.close().await;
}

#[tokio::test]
async fn host_javascript_forwards_current_claim_arguments_without_business_code_credentials() {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let mut fixture = Fixture::new();
    let store = GroupStore::new(fixture.state.home.clone()).expect("store");
    let project = fixture._temp.path().join("host-workspace");
    std::fs::create_dir(&project).expect("workspace");
    cccc_core::group_scope::attach(
        &store,
        &fixture.group_id,
        cccc_core::scope::detect(&project).expect("scope"),
    )
    .expect("attach workspace");
    store
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.state = cccc_contracts::GroupState::Active;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("enable Dot");
    fixture.start_daemon().await;
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        connector["dots"]["subscription"] = json!({"enabled":true,"subscription_id":"fixture-sub",
            "callback_url":"https://callback.invalid/fixture","signing_secret":"synthetic-only","expires_at_ms":null});
        Ok(())
    }).expect("subscription without network delivery");
    let pair = connectors::begin_dots_pairing(&fixture.state.home, &fixture.connector_id)
        .expect("pairing")
        .expect("new pairing");
    let metadata =
        json!({"openai/session":"synthetic-host-dot","openai/subject":"synthetic-host-user"});
    let (_, paired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair",
        "arguments":{"code":pair["code"]},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(paired["result"]["structuredContent"]["state"], "bound");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("owned HTTP listener");
    let address = listener.local_addr().expect("address");
    let router = fixture.router.clone();
    let http = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .expect("owned HTTP server");
    });
    for mode in ["retained-reference", "original-tool-output"] {
        let mut event = Event::new("chat.message", &fixture.group_id);
        event.by = "user".into();
        event.data = json!({"to":["dots"],"message_mode":"send","text":mode})
            .as_object()
            .expect("source")
            .clone();
        ledger::append(
            &store.ledger_path(&fixture.group_id).expect("ledger"),
            &event,
        )
        .expect("seed source");
        let wake = fixture
            .state
            .client
            .call(&DaemonRequest {
                v: 1,
                op: "dots_events_next_delivery".into(),
                args: json!({"by":"user"}).as_object().expect("args").clone(),
            })
            .await
            .expect("wake");
        assert!(wake.result["delivery"]["event"]["data"]["event_id"].is_string());
        let mut child = tokio::process::Command::new("node")
            .args([
                "--input-type=module",
                "--eval",
                include_str!("../../../tests/fixtures/native_tool_client.mjs"),
            ])
            .current_dir(&project)
            .env("CCCC_HOME", fixture.state.home.root())
            .env("CODEX_HOME", fixture._temp.path().join("codex"))
            .env("CLAUDE_CONFIG_DIR", fixture._temp.path().join("claude"))
            .env("NO_PROXY", "127.0.0.1,localhost")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("isolated JavaScript host client");
        let input = json!({"url":format!("http://{address}/mcp/web-model/{}", fixture.connector_id),
            "secret":fixture.secret,"metadata":metadata,"mode":mode});
        {
            let mut stdin = child.stdin.take().expect("private input pipe");
            stdin
                .write_all(&serde_json::to_vec(&input).expect("input"))
                .await
                .expect("private input");
        }
        let output = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
            .await
            .expect("host client timeout")
            .expect("host client exit");
        assert!(
            output.status.success(),
            "host client: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains(&fixture.secret));
        let report: Value = serde_json::from_slice(&output.stdout).expect("safe host report");
        assert_eq!(report["mode"], mode);
        assert_eq!(report["claim_count"], 1);
        for field in [
            "code_completed",
            "reply_completed",
            "turn_completed",
            "temporary_context_discarded",
        ] {
            assert_eq!(report[field], true);
        }
        let (_, state) = fixture
            .admin_get(&format!(
                "/api/v1/web-model/dots?group_id={}&actor_id=dots",
                fixture.group_id
            ))
            .await;
        assert_eq!(state["result"]["active_turn_id"], "");
        assert_eq!(state["result"]["last_execution"]["status"], "done");
    }
    let events =
        ledger::read_all(&store.ledger_path(&fixture.group_id).expect("ledger")).expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "chat.message" && event.by == "dots")
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(
                |event| event.kind == "runtime.turn.completed" && event.data["actor_id"] == "dots"
            )
            .count(),
        2
    );
    http.abort();
    let _ = http.await;
    fixture.close().await;
}

#[tokio::test]
async fn paired_dot_claims_successive_turns_without_saved_credentials_or_event_payload() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let store = GroupStore::new(fixture.state.home.clone()).expect("store");
    store
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.state = cccc_contracts::GroupState::Active;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("enable Dots");
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        connector["dots"]["subscription"] = json!({"subscription_id":"fixture-sub","enabled":true,
            "callback_url":"https://callback.invalid/fixture","signing_secret":"synthetic-only-secret","expires_at_ms":null});
        Ok(())
    }).expect("subscription");
    // A fresh background run only receives the saved handler. Subscription
    // arguments, setup chat history and event data are not available to it.
    let (_, setup) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/dots")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(
                    json!({"group_id":fixture.group_id,"actor_id":"dots","action":"connect"})
                        .to_string(),
                ))
                .expect("setup request"),
        )
        .await;
    assert_eq!(setup["ok"], true);
    let instructions = setup["result"]["instructions"]
        .as_str()
        .expect("instructions");
    assert!(
        instructions.contains("cccc_pair"),
        "setup must explicitly pair the Dot conversation before background claims"
    );
    let handler = instructions
        .split_once("BEGIN CCCC DOTS HANDLER\n")
        .expect("setup must provide a self-contained handler")
        .1
        .split_once("\nEND CCCC DOTS HANDLER")
        .expect("handler boundary")
        .0;
    assert!(
        handler.lines().any(|line| line == "{}"),
        "saved handler must claim without a literal persistent credential"
    );
    let saved_task = serde_json::to_vec(&json!({"instructions":handler})).expect("save handler");
    let saved: Value = serde_json::from_slice(&saved_task).expect("restore handler");
    let claim_args: Value = serde_json::from_str(
        saved["instructions"]
            .as_str()
            .expect("saved instructions")
            .lines()
            .find(|line| *line == "{}")
            .expect("credential-free claim arguments"),
    )
    .expect("claim arguments");
    assert_eq!(claim_args, json!({}));
    let connector = fixture.connector();
    let route = connectors::binding_for_actor(
        &connector,
        &fixture.group_id,
        "dots",
        connector["dots"]["generation"]
            .as_str()
            .expect("generation"),
    )
    .expect("Dots route");
    let grant =
        connectors::dots_subscription_token(&connector, &route).expect("subscription grant");
    assert!(
        !handler.contains(&grant),
        "saved task instructions must contain no permanent credential"
    );
    let metadata =
        json!({"openai/session":"synthetic-dot-session","openai/subject":"synthetic-user"});
    let (_, unpaired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_runtime_wait_next_turn","arguments":{},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(unpaired["result"]["isError"], true);
    let pairing_args: Value = serde_json::from_str(
        instructions
            .lines()
            .find(|line| line.starts_with("{\"code\":"))
            .expect("setup-only pairing code"),
    )
    .expect("pairing arguments");
    // The operator may pause/resume access while following the copied setup.
    // That revokes task execution authority, not this unexpired Actor pairing.
    let issued_epoch = fixture.connector()["dots"]["epoch"].clone();
    for op in ["actor_stop", "actor_start"] {
        let response = fixture
            .state
            .client
            .call(&DaemonRequest {
                v: 1,
                op: op.into(),
                args: json!({"group_id":fixture.group_id,"actor_id":"dots","by":"user"})
                    .as_object()
                    .expect("lifecycle request")
                    .clone(),
            })
            .await
            .expect("owned lifecycle response");
        assert!(response.ok, "{op} must succeed");
    }
    assert!(fixture.connector()["dots"]["epoch"] != issued_epoch);
    let ledger_before =
        std::fs::read(store.ledger_path(&fixture.group_id).expect("ledger")).expect("ledger bytes");
    let (_, paired) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_pair","arguments":pairing_args,"_meta":metadata}),
            true,
        )
        .await;
    assert_ne!(
        paired["result"]["isError"], true,
        "explicit setup pairs the Dot without a browser"
    );
    assert_eq!(paired["result"]["structuredContent"]["state"], "bound");
    assert_eq!(
        paired["result"]["structuredContent"]["routing_mode"],
        "mcp_events"
    );
    assert!(fixture.connector()["dots"]["execution"].is_null());
    assert_only_background_activity_appended(
        &store.ledger_path(&fixture.group_id).expect("ledger"),
        &ledger_before,
        "pairing",
    );
    for tool in [
        "cccc_help",
        "cccc_context_get",
        "cccc_code_exec",
        "cccc_runtime_complete_turn",
    ] {
        for arguments in [json!({}), json!({"actor_token":grant})] {
            let (_, response) = fixture
                .mcp(
                    "tools/call",
                    json!({"name":tool,"arguments":arguments,"_meta":metadata}),
                    true,
                )
                .await;
            assert_eq!(
                response["result"]["isError"], true,
                "pairing or subscription cannot authorize {tool}"
            );
        }
    }
    for invalid_metadata in [
        json!({}),
        json!({"openai/session":"unpaired-dot"}),
        json!({"openai/session":"synthetic-dot-session","openai/subject":"another-user"}),
    ] {
        let (_, rejected) = fixture.mcp("tools/call", json!({"name":"cccc_runtime_wait_next_turn","arguments":{},"_meta":invalid_metadata}), true).await;
        assert_eq!(rejected["result"]["isError"], true);
        assert!(rejected["result"]["structuredContent"]["turn"].is_null());
    }
    let mut tokens = Vec::new();
    let mut previous_completion = None;
    for text in ["first Dots packet", "second Dots packet"] {
        let mut event = Event::new("chat.message", &fixture.group_id);
        event.by = "user".into();
        event.data.insert("to".into(), json!(["dots"]));
        event.data.insert("message_mode".into(), json!("send"));
        event.data.insert("text".into(), json!(text));
        ledger::append(
            &store.ledger_path(&fixture.group_id).expect("ledger"),
            &event,
        )
        .expect("seed");
        let wake = fixture
            .state
            .client
            .call(&DaemonRequest {
                v: 1,
                op: "dots_events_next_delivery".into(),
                args: json!({"by":"user"}).as_object().expect("args").clone(),
            })
            .await
            .expect("wake");
        let delivery = &wake.result["delivery"];
        assert!(
            delivery["event"]["data"]["actor_token"].is_null(),
            "events must carry no execution credential"
        );
        assert!(delivery["event"]["data"]["event_id"].is_string());
        // Getting corrected instructions for an already subscribed, woken Actor
        // must preserve the binding, queued source, wake and execution epoch.
        let before = fixture.connector()["dots"].clone();
        let ledger_before = std::fs::read(store.ledger_path(&fixture.group_id).expect("ledger"))
            .expect("ledger bytes");
        let (_, restored) = fixture
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/web-model/dots")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                    .body(Body::from(
                        json!({"group_id":fixture.group_id,"actor_id":"dots","action":"connect"})
                            .to_string(),
                    ))
                    .expect("restore request"),
            )
            .await;
        assert_eq!(restored["ok"], true);
        let restored_handler = restored["result"]["instructions"]
            .as_str()
            .expect("restored instructions")
            .split_once("BEGIN CCCC DOTS HANDLER\n")
            .expect("handler start")
            .1
            .split_once("\nEND CCCC DOTS HANDLER")
            .expect("handler end")
            .0;
        assert!(restored_handler == handler);
        assert!(
            !restored["result"]["instructions"]
                .as_str()
                .expect("instructions")
                .contains("wm_pair_")
        );
        assert!(fixture.connector()["dots"] == before);
        assert_only_background_activity_appended(
            &store.ledger_path(&fixture.group_id).expect("ledger"),
            &ledger_before,
            "restoring instructions",
        );
        // Load the handler afresh for every independent run; never inject the
        // private connector's subscription arguments into the runtime context.
        let restored_task: Value = serde_json::from_slice(&saved_task).expect("new background run");
        let arguments: Value = serde_json::from_str(
            restored_task["instructions"]
                .as_str()
                .expect("saved instructions")
                .lines()
                .find(|line| *line == "{}")
                .expect("credential-free saved claim arguments"),
        )
        .expect("claim arguments");
        let (_, response) = fixture
            .mcp(
                "tools/call",
                json!({"name":"cccc_runtime_wait_next_turn",
            "arguments":arguments,"_meta":metadata}),
                true,
            )
            .await;
        assert_ne!(
            response["result"]["isError"], true,
            "claim must work without receiving event data"
        );
        let packet = &response["result"]["structuredContent"];
        assert_eq!(packet["status"], "work_available");
        let token = packet["actor_token"]
            .as_str()
            .expect("execution capability")
            .to_owned();
        assert_eq!(token.len(), 43);
        assert!(
            token != grant,
            "execution and subscription credentials must differ"
        );
        assert!(packet["turn"].to_string().contains(text));
        let (_, duplicate) = fixture
            .mcp(
                "tools/call",
                json!({"name":"cccc_runtime_wait_next_turn",
            "arguments":{},"_meta":metadata}),
                true,
            )
            .await;
        assert_eq!(
            duplicate["result"]["structuredContent"]["status"],
            "turn_in_progress"
        );
        assert!(duplicate["result"]["structuredContent"]["turn"].is_null());
        assert!(duplicate["result"]["structuredContent"]["actor_token"].is_null());
        assert_eq!(
            duplicate["result"]["structuredContent"]["reason_code"],
            "dots_turn_unfinished"
        );
        assert!(
            duplicate["result"]["structuredContent"]["instructions"]
                .as_str()
                .expect("recovery guidance")
                .contains("End this turn")
        );
        if let Some(old) = tokens.last() {
            let path = store.ledger_path(&fixture.group_id).expect("ledger");
            let (_, forged) = fixture.mcp("tools/call", json!({"name":"cccc_runtime_complete_turn","arguments":{"actor_token":old,"turn_id":packet["turn"]["turn_id"],"event_ids":packet["turn"]["event_ids"]}}), true).await;
            assert_eq!(forged["result"]["isError"], true);
            assert!(
                !ledger::read_all(&path)
                    .expect("ledger")
                    .iter()
                    .any(|event| {
                        event.kind == "runtime.turn.completed"
                            && event.data["turn_id"] == packet["turn"]["turn_id"]
                    })
            );
            let (_, retried) = fixture
                .mcp(
                    "tools/call",
                    json!({"name":"cccc_runtime_complete_turn","arguments":previous_completion}),
                    true,
                )
                .await;
            assert_ne!(retried["result"]["isError"], true);
            let (_, stale) = fixture
                .mcp(
                    "tools/call",
                    json!({"name":"cccc_context_get",
                "arguments":{"actor_token":old}}),
                    true,
                )
                .await;
            assert_eq!(stale["result"]["isError"], true);
        }
        let (_, completed) = fixture
            .mcp(
                "tools/call",
                json!({"name":"cccc_runtime_complete_turn",
            "arguments":{"actor_token":token,"turn_id":packet["turn"]["turn_id"],
                "event_ids":packet["turn"]["event_ids"],"status":"done"}}),
                true,
            )
            .await;
        assert_ne!(completed["result"]["isError"], true);
        previous_completion = Some(
            json!({"actor_token":token,"turn_id":packet["turn"]["turn_id"],"event_ids":packet["turn"]["event_ids"],"status":"done"}),
        );
        tokens.push(token);
    }
    assert!(
        tokens[0] != tokens[1],
        "each turn needs a distinct credential"
    );
    let (_, public) = fixture
        .admin_get(&format!(
            "/api/v1/web-model/dots?group_id={}&actor_id=dots",
            fixture.group_id
        ))
        .await;
    let ledger = std::fs::read_to_string(store.ledger_path(&fixture.group_id).expect("ledger"))
        .expect("read ledger");
    let (_, diagnostics) = fixture.admin_get("/api/v1/web-model/connectors").await;
    let log = diagnostics["result"]["connectors"][0]["events_log"]
        .as_array()
        .expect("shared call history");
    assert!(log.len() <= 10);
    let last = log.last().expect("completion recorded");
    assert_eq!(last["tool_name"], "cccc_runtime_complete_turn");
    assert_eq!(last["ok"], true);
    for private in tokens.iter().chain(std::iter::once(&grant)) {
        assert!(!public.to_string().contains(private));
        assert!(!diagnostics.to_string().contains(private));
        assert!(!ledger.contains(private));
    }
    fixture.close().await;
}

#[tokio::test]
async fn paired_chatgpt_tools_still_route_normally_when_dots_uses_the_same_plugin() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let store = GroupStore::new(fixture.state.home.clone()).expect("store");
    store
        .mutate(&fixture.group_id, |group| {
            group.actors[0].enabled = true;
            Ok(())
        })
        .expect("enable browser binding");
    let mut event = Event::new("chat.message", &fixture.group_id);
    event.by = "user".into();
    event.data.insert("to".into(), json!(["browser"]));
    event
        .data
        .insert("text".into(), json!("ordinary-browser-route-sentinel"));
    ledger::append(
        &store.ledger_path(&fixture.group_id).expect("ledger"),
        &event,
    )
    .expect("seed");
    let metadata =
        json!({"openai/session":"synthetic-browser-session","openai/subject":"synthetic-user"});
    let (status, response) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_message_history","arguments":{"limit":10},"_meta":metadata}),
            true,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(response["result"]["isError"], true);
    assert!(
        response["result"]["structuredContent"]
            .to_string()
            .contains("ordinary-browser-route-sentinel")
    );
    assert_eq!(response["result"]["resultType"], "complete");
    let (_, legacy) = fixture
        .mcp(
            "tools/call",
            json!({"name":"cccc_message_history","arguments":{"limit":10},"_meta":metadata}),
            false,
        )
        .await;
    assert_ne!(legacy["result"]["isError"], true);
    assert!(legacy["result"]["resultType"].is_null());
    assert!(fixture.connector()["dots"]["execution"].is_null());
    fixture.close().await;
}

#[tokio::test]
async fn status_and_connector_reads_keep_private_state_and_do_not_create_work() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |connector| {
        connector["dots"]["subscription"] = json!({"subscription_id":"fixture-sub","enabled":true,
            "callback_url":"https://private-callback.invalid/?secret=synthetic-private-url",
            "signing_secret":"synthetic-signing-secret","expires_at_ms":null});
        Ok(())
    })
    .expect("private fixture");
    let before = fixture.connector()["dots"].clone();
    let group_path = GroupStore::new(fixture.state.home.clone())
        .expect("store")
        .group_dir(&fixture.group_id)
        .expect("dir")
        .join("group.yaml");
    let group_before = std::fs::read(&group_path).expect("group bytes");
    let ledger_path = GroupStore::new(fixture.state.home.clone())
        .expect("store")
        .ledger_path(&fixture.group_id)
        .expect("ledger");
    let ledger_before = std::fs::read(&ledger_path).unwrap_or_default();
    for _ in 0..3 {
        for uri in [
            format!(
                "/api/v1/web-model/dots?group_id={}&actor_id=dots",
                fixture.group_id
            ),
            "/api/v1/web-model/connectors".into(),
        ] {
            let (status, response) = fixture.admin_get(&uri).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(response["ok"], true);
            let text = response.to_string();
            for private in [
                "private-callback.invalid",
                "synthetic-private-url",
                "synthetic-signing-secret",
                fixture.secret.as_str(),
            ] {
                assert!(
                    !text.contains(private),
                    "public reads must not contain private state"
                );
            }
            assert!(!text.contains("subscription_token"));
            assert!(!text.contains("instructions"));
        }
    }
    assert_eq!(fixture.connector()["dots"], before);
    assert_eq!(
        std::fs::read(group_path).expect("group bytes"),
        group_before
    );
    assert_eq!(
        std::fs::read(ledger_path).unwrap_or_default(),
        ledger_before
    );
    assert!(
        fixture
            .state
            .browser_surfaces
            .sessions
            .lock()
            .await
            .is_empty()
    );
    fixture.close().await;
}

#[tokio::test]
async fn event_setup_does_not_start_an_actor_or_create_a_wake() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let (status, response) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/dots")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(
                    json!({"group_id":fixture.group_id,"actor_id":"dots","action":"connect"})
                        .to_string(),
                ))
                .expect("connect request"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["ok"], true);
    assert!(response["result"]["subscription_token"].is_null());
    assert!(
        response["result"]["instructions"]
            .as_str()
            .is_some_and(|text| {
                text.contains("native event-triggered task in Dots")
                    && text.contains("this Dot's ChatGPT account")
                    && text.contains("Refresh its tools and events")
                    && text.contains("permissions")
                    && text.contains("cccc_runtime_wait_next_turn")
                    && text.contains("cccc_runtime_complete_turn")
            })
    );
    let group = GroupStore::new(fixture.state.home.clone())
        .expect("store")
        .load(&fixture.group_id)
        .expect("group");
    assert!(!group.actors[1].enabled);
    assert!(!group.running);
    assert!(fixture.connector()["dots"]["wake"].is_null());
    assert!(
        fixture
            .state
            .browser_surfaces
            .sessions
            .lock()
            .await
            .is_empty()
    );
    GroupStore::new(fixture.state.home.clone())
        .expect("store")
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("enable Dots without starting a provider");
    let (status, repeated) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/dots")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(
                    json!({"group_id":fixture.group_id,"actor_id":"dots","action":"connect"})
                        .to_string(),
                ))
                .expect("repeat setup request"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(repeated["result"]["subscription_token"].is_null());
    // An explicit unpaired setup request replaces only the expiring code;
    // its subscription credential and saved handler stay the same.
    let handler = |value: &Value| {
        value["result"]["instructions"]
            .as_str()
            .expect("instructions")
            .split_once("BEGIN CCCC DOTS HANDLER\n")
            .expect("handler start")
            .1
            .split_once("\nEND CCCC DOTS HANDLER")
            .expect("handler end")
            .0
            .to_owned()
    };
    assert!(handler(&repeated) == handler(&response));
    let connector = fixture.connector();
    let route = connectors::binding_for_actor(
        &connector,
        &fixture.group_id,
        "dots",
        connector["dots"]["generation"]
            .as_str()
            .expect("generation"),
    )
    .expect("binding");
    let subscription =
        connectors::dots_subscription_token(&connector, &route).expect("subscription grant");
    for setup in [&response, &repeated] {
        assert!(
            setup["result"]["instructions"]
                .as_str()
                .expect("instructions")
                .contains(&subscription)
        );
    }
    assert!(fixture.connector()["dots"]["wake"].is_null());
    assert!(
        fixture
            .state
            .browser_surfaces
            .sessions
            .lock()
            .await
            .is_empty()
    );
    fixture.close().await;
}

#[tokio::test]
async fn dots_is_excluded_from_browser_auto_delivery_even_with_an_active_binding() {
    let mut fixture = Fixture::new();
    GroupStore::new(fixture.state.home.clone())
        .expect("store")
        .mutate(&fixture.group_id, |group| {
            group.running = true;
            group.actors[1].enabled = true;
            Ok(())
        })
        .expect("active Dots");
    assert!(!super::super::web_model_supervisor::actor_delivery_enabled(
        &fixture.state,
        &fixture.group_id,
        "dots"
    ));
    let pairings_before = fixture.connector()["pairings"].clone();
    let (status, response) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/pairing")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(
                    json!({"group_id":fixture.group_id,"actor_id":"dots","action":"connect"})
                        .to_string(),
                ))
                .expect("pairing request"),
        )
        .await;
    assert!(status.is_client_error());
    assert_eq!(response["ok"], false);
    assert_eq!(fixture.connector()["pairings"], pairings_before);
    assert!(
        fixture
            .state
            .browser_surfaces
            .sessions
            .lock()
            .await
            .is_empty()
    );
    fixture.close().await;
}

#[tokio::test]
async fn grok_modern_discovery_does_not_advertise_chatgpt_events() {
    let mut fixture = Fixture::new();
    let configured =
        connectors::configure_provider(&fixture.state.home, "grok_web").expect("Grok connector");
    let id = configured["connector"]["connector_id"]
        .as_str()
        .expect("Grok id");
    let secret = configured["secret"].as_str().expect("Grok secret");
    let mut request = fixture.mcp_request("server/discover", json!({}), true);
    *request.uri_mut() = format!("/mcp/web-model/{id}").parse().expect("URI");
    request.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {secret}").parse().expect("header"),
    );
    let (status, response) = fixture.send(request).await;
    assert_eq!(status, StatusCode::OK);
    assert!(response["result"]["capabilities"]["tools"].is_object());
    assert!(response["result"]["capabilities"]["events"].is_null());
    assert_eq!(
        response["result"]["instructions"],
        cccc_mcp::CAPABILITY_INSTRUCTIONS
    );
    fixture.close().await;
}

#[tokio::test]
async fn modern_unknown_methods_and_unsupported_versions_have_protocol_statuses() {
    let mut fixture = Fixture::new();
    let (status, response) = fixture.mcp("unknown/method", json!({}), true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(response["error"]["code"], -32601);
    let mut request = fixture.mcp_request("tools/list", json!({}), true);
    let body = json!({"jsonrpc":"2.0","id":"fixture-request","method":"tools/list","params":{"_meta":{
        "io.modelcontextprotocol/protocolVersion":"2099-01-01","io.modelcontextprotocol/clientCapabilities":{}}}});
    *request.body_mut() = Body::from(body.to_string());
    request.headers_mut().insert(
        "mcp-protocol-version",
        "2099-01-01".parse().expect("version"),
    );
    let (status, response) = fixture.send(request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], -32022);
    fixture.close().await;
}

#[tokio::test]
async fn subscription_refresh_and_unsubscribe_use_modern_wire_contract_and_fixed_verification_cache()
 {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let current = fixture.connector();
    let binding = connectors::dots_subscription_binding(
        &current,
        &connectors::dots_subscription_token(
            &current,
            current["bindings"]
                .as_object()
                .expect("routes")
                .values()
                .find(|b| b["transport"] == "mcp_events")
                .expect("route"),
        )
        .expect("token"),
    )
    .expect("route");
    let token = connectors::dots_subscription_token(&current, &binding).expect("token");
    let callback = "https://example.com/owned-verified-callback";
    let secret = format!("whsec_{}", STANDARD.encode([3_u8; 32]));
    let id = format!(
        "dots_sub_{:x}",
        Sha256::digest(
            json!([
                fixture.connector_id,
                callback,
                binding["revision"],
                EVENT_NAME
            ])
            .to_string()
            .as_bytes()
        )
    );
    let verified = chrono::Utc::now().timestamp_millis() - 1000;
    connectors::dots_update(&fixture.state.home, &fixture.connector_id, |c| {
        c["dots"]["subscription"] = json!({"subscription_id":id,"callback_url":callback,"signing_secret":secret,
            "enabled":true,"expires_at_ms":null,"verified_at_ms":verified});
        Ok(())
    }).expect("verified synthetic subscription");
    let base = json!({"name":EVENT_NAME,"arguments":{"actor_token":token},"delivery":{"mode":"webhook","url":callback,"secret":secret},"cursor":null});
    for ttl in [None, Some(json!(30_000)), Some(Value::Null)] {
        let mut params = base.clone();
        if let Some(ttl) = ttl.clone() {
            params["ttlMs"] = ttl;
        }
        let (status, response) = fixture.mcp("events/subscribe", params, true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["result"]["id"], id);
        assert_eq!(response["result"]["resultType"], "complete");
        assert_eq!(response["result"]["cursor"], Value::Null);
        assert_eq!(response["result"]["truncated"], false);
        assert!(response["result"].get("subscription_id").is_none());
        let saved = fixture.connector();
        assert_eq!(
            saved["dots"]["subscription"]["verified_at_ms"], verified,
            "refresh does not slide the verification cache expiry"
        );
        if ttl != Some(json!(30_000)) {
            assert_eq!(response["result"]["refreshBefore"], Value::Null);
            assert_eq!(saved["dots"]["subscription"]["expires_at_ms"], Value::Null);
        } else {
            let expires = chrono::DateTime::parse_from_rfc3339(
                response["result"]["refreshBefore"]
                    .as_str()
                    .expect("finite expiry"),
            )
            .expect("ISO expiry")
            .timestamp_millis();
            assert_eq!(saved["dots"]["subscription"]["expires_at_ms"], expires);
            let max = 30_000;
            let remaining = expires - chrono::Utc::now().timestamp_millis();
            assert!((max - 5000..=max).contains(&remaining));
        }
    }
    let mut invalid = base.clone();
    invalid["delivery"]["url"] = json!("https://127.0.0.1/");
    let (status, response) = fixture.mcp("events/subscribe", invalid.clone(), true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], -32015);
    assert_eq!(response["error"]["data"]["reason"], "non_public_callback");
    let (status, response) = fixture.mcp("events/unsubscribe", base, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["result"]["resultType"], "complete");
    assert!(response["result"].get("unsubscribed").is_none());
    assert_eq!(
        fixture.connector()["dots"]["subscription"]["enabled"],
        false
    );
    // A later call does not hide why an earlier subscription was refused, and
    // the log names no credential or callback address.
    let log = fixture.connector()["events_log"].clone();
    let calls = log.as_array().expect("event call log");
    assert_eq!(calls.len(), 5);
    assert_eq!(
        calls[3],
        json!({"at":calls[3]["at"],"method":"events/subscribe","ok":false,"reason":"callback_ip_literal_non_public"})
    );
    assert_eq!(
        calls[4],
        json!({"at":calls[4]["at"],"method":"events/unsubscribe","ok":true,"reason":null})
    );
    assert!(
        calls
            .iter()
            .all(|call| call["ok"] == (call["reason"] == Value::Null))
    );
    let text = log.to_string();
    assert!(!text.contains(&token) && !text.contains(&secret) && !text.contains(callback));
    // The settings page reads the same log and the bound Actor from the list,
    // and the list carries no subscription credential or callback.
    let (status, listed) = fixture
        .send(
            Request::builder()
                .uri("/api/v1/web-model/connectors")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::empty())
                .expect("list request"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let listed = &listed["result"]["connectors"][0];
    assert_eq!(listed["events_log"], log);
    assert_eq!(
        listed["dots_actor"],
        json!({"group_id":fixture.group_id,"actor_id":"dots"})
    );
    let listed = listed.to_string();
    assert!(!listed.contains(&token) && !listed.contains(&secret) && !listed.contains(callback));
    // Exercise the bound through HTTP failures rejected before any network I/O.
    // Thirteen calls retain the last ten: the three oldest successful refreshes
    // leave the log, while the earlier failure and unsubscribe remain visible.
    for _ in 0..8 {
        let (status, response) = fixture.mcp("events/subscribe", invalid.clone(), true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(response["error"]["data"]["reason"], "non_public_callback");
    }
    let bounded_log = fixture.connector()["events_log"].clone();
    let retained = bounded_log.as_array().expect("bounded event call log");
    assert_eq!(retained.len(), 10);
    assert!(retained[0] == calls[3], "keep the oldest retained failure");
    assert!(retained[1] == calls[4], "keep the retained unsubscribe");
    assert!(retained[2..].iter().all(|call| {
        call["method"] == "events/subscribe"
            && call["ok"] == false
            && call["reason"] == "callback_ip_literal_non_public"
    }));
    let bounded_text = bounded_log.to_string();
    assert!(
        !bounded_text.contains(&token)
            && !bounded_text.contains(&secret)
            && !bounded_text.contains(callback)
            && !bounded_text.contains("127.0.0.1"),
        "retained diagnostics must not contain credentials or callback addresses"
    );
    // Unsubscribing through a refused address gives ChatGPT the same shared
    // code, while the diagnostics name the check.
    let (status, response) = fixture.mcp("events/unsubscribe", invalid, true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["data"]["reason"], "non_public_callback");
    let log = fixture.connector()["events_log"].clone();
    let last = log
        .as_array()
        .and_then(|calls| calls.last())
        .expect("last call");
    assert_eq!(last["method"], "events/unsubscribe");
    assert_eq!(last["reason"], "callback_ip_literal_non_public");
    fixture.close().await;
}

#[tokio::test]
async fn one_click_create_is_idempotent_and_explicit_rotation_preserves_bindings() {
    let mut fixture = Fixture::new();
    fixture.start_daemon().await;
    let before = fixture.connector();
    for flags in [
        json!({}),
        json!({"create_only":true}),
        json!({"create_only":false}),
        json!({"rotate":false}),
    ] {
        let mut args = json!({"provider":"chatgpt_web"});
        args.as_object_mut()
            .expect("args")
            .extend(flags.as_object().expect("flags").clone());
        let (status, response) = fixture
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/web-model/connectors")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                    .body(Body::from(args.to_string()))
                    .expect("create"),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["result"]["outcome"], "existing");
        assert_eq!(
            response["result"]["connector"]["connector_id"],
            fixture.connector_id
        );
        assert_eq!(response["result"]["connector"]["secret_available"], false);
        assert!(response["result"].get("secret").is_none());
        assert!(
            response["result"]["connector"]
                .get("connector_url_path_token")
                .is_none()
        );
        assert!(response["result"]["connector"].get("secret_hash").is_none());
        assert!(!response.to_string().contains(&fixture.secret));
        assert_eq!(fixture.connector(), before);
    }
    for name in ["create_only", "rotate"] {
        for flag in [json!("true"), json!(1), Value::Null] {
            let mut args = json!({"provider":"chatgpt_web"});
            args[name] = flag;
            let (status, _) = fixture
                .send(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/web-model/connectors")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                        .body(Body::from(args.to_string()))
                        .expect("invalid flag"),
                )
                .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(fixture.connector(), before);
        }
    }
    let (status, response) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/connectors")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(
                    json!({"provider":"chatgpt_web","rotate":true}).to_string(),
                ))
                .expect("rotate"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["result"]["outcome"], "rotated");
    assert_eq!(response["result"]["connector"]["secret_available"], true);
    let after = fixture.connector();
    for field in [
        "connector_id",
        "bindings",
        "pairings",
        "dots",
        "routing_salt",
    ] {
        assert_eq!(after[field], before[field], "preserve {field}");
    }
    let (old_status, _) = fixture.mcp("initialize", json!({}), false).await;
    assert_eq!(old_status, StatusCode::FORBIDDEN);
    fixture.secret = response["result"]["secret"]
        .as_str()
        .expect("replacement secret")
        .into();
    let (new_status, _) = fixture.mcp("initialize", json!({}), false).await;
    assert_eq!(new_status, StatusCode::OK);
    connectors::revoke(&fixture.state.home, &fixture.connector_id).expect("revoked fixture");
    let (status, created) = fixture
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/v1/web-model/connectors")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", fixture.admin))
                .body(Body::from(json!({"provider":"chatgpt_web"}).to_string()))
                .expect("fresh create"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["result"]["outcome"], "created");
    assert_ne!(
        created["result"]["connector"]["connector_id"],
        fixture.connector_id
    );
    assert_eq!(created["result"]["connector"]["secret_available"], true);
    let secret = created["result"]["secret"].as_str().expect("new secret");
    assert!(
        created["result"]["connector"]["connector_url_path_token"]
            .as_str()
            .expect("token URL")
            .ends_with(secret)
    );
    fixture.close().await;
}

/// The operation under test writes nothing to the ledger. The daemon's
/// once-a-second activity publisher may still project running Actors into the
/// window, so only its `actor.activity` lines may follow the snapshot.
fn assert_only_background_activity_appended(
    path: &std::path::Path,
    before: &[u8],
    operation: &str,
) {
    let after = std::fs::read(path).expect("ledger bytes");
    let appended = after
        .strip_prefix(before)
        .unwrap_or_else(|| panic!("{operation} must not rewrite the ledger"));
    for line in String::from_utf8_lossy(appended).lines() {
        let event: Event = serde_json::from_str(line).expect("ledger event");
        assert!(
            event.kind == "actor.activity" && event.by == "system",
            "{operation} must not write {}",
            event.kind
        );
    }
}
