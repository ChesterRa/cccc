use super::*;
use crate::{browser_surface, im_runtime, ledger_event_hub};
use axum::response::IntoResponse;
use cccc_client::DaemonClient;
use cccc_core::{GroupStore, HomeLayout, ledger};
use futures_util::{StreamExt, stream};
use std::sync::Arc;
use std::time::Duration;

fn local_principal() -> Principal {
    Principal {
        user_id: "local".into(),
        allowed_groups: Vec::new(),
        is_admin: true,
        raw_token: String::new(),
    }
}

#[test]
fn global_event_projects_user_message_and_request_metadata() {
    use serde_json::json;

    for (kind, sender, recipient, mode, destination, expected) in [
        (
            "chat.message",
            "agent",
            "user",
            "send",
            None,
            Some("message"),
        ),
        (
            "chat.message",
            "agent",
            "@user",
            "request_reply",
            None,
            Some("request"),
        ),
        ("chat.message", "user", "user", "send", None, None),
        (
            "chat.message",
            "agent",
            "worker",
            "request_reply",
            None,
            None,
        ),
        (
            "chat.message",
            "agent",
            "user",
            "request_reply",
            Some("g_destination"),
            None,
        ),
        ("group.create", "agent", "user", "send", None, None),
    ] {
        let mut event = cccc_contracts::Event::new(kind, "g_test");
        event.by = sender.into();
        event.data.insert("to".into(), json!([recipient]));
        event.data.insert("message_mode".into(), json!(mode));
        event.data.insert("text".into(), json!("example message"));
        if let Some(destination) = destination {
            event.data.insert("dst_group_id".into(), json!(destination));
        }

        let projected = global_sse_event(&event);
        assert_eq!(projected.event, GLOBAL_EVENT_NAME);
        assert_eq!(projected.id.as_deref(), Some(event.id.as_str()));
        let mut data = json!({
            "v": event.v,
            "id": event.id,
            "ts": event.ts,
            "kind": event.kind,
            "group_id": event.group_id,
        });
        if let Some(expected) = expected {
            data["user"] = json!(expected);
        }
        assert_eq!(
            projected.data, data,
            "{kind} by {sender} to {recipient} in {mode}, destination {destination:?}"
        );
    }
}

#[test]
fn the_global_stream_reports_the_error_count_of_member_activity_only() {
    use serde_json::json;

    let frame = |kind: &str, data: serde_json::Value| {
        let mut event = cccc_contracts::Event::new(kind, "g_test");
        event.data = data.as_object().cloned().expect("event data");
        global_sse_event(&event).data["error_actor_count"].clone()
    };
    let activity = json!({"actors":[{"id":"peer"}],"error_actor_count":1});
    assert_eq!(frame("actor.activity", activity.clone()), 1);
    assert_eq!(
        frame("actor.activity", json!({"actors":[],"error_actor_count":0})),
        0
    );
    // Written by an earlier version, or by another kind of event.
    assert!(frame("actor.activity", json!({"actors":[]})).is_null());
    assert!(frame("chat.message", activity).is_null());
}

#[tokio::test]
async fn an_already_open_group_stream_stops_after_its_token_is_removed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("store")
        .create("revocation", "")
        .expect("group");
    let tokens = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("tokens");
    let token = tokens
        .create("viewer", vec![group.group_id.clone()], false, None)
        .expect("viewer");
    tokens
        .create("administrator", Vec::new(), true, None)
        .expect("admin");
    let principal = Principal {
        user_id: token.user_id.clone(),
        allowed_groups: token.allowed_groups.clone(),
        is_admin: false,
        raw_token: token.token.clone(),
    };
    let response = group_events(
        State(test_state(home)),
        Path(group.group_id),
        HeaderMap::new(),
        Extension(principal),
        Query(ResourceFrameQuery::default()),
    )
    .await
    .expect("stream")
    .into_response();
    let mut body = response.into_body().into_data_stream();
    let connected = body.next().await.expect("connected chunk").expect("chunk");
    assert!(String::from_utf8_lossy(&connected).contains("connected"));
    tokens.delete(&token.token_id()).expect("remove viewer");
    let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
        .await
        .expect("current access check")
        .expect("revocation event")
        .expect("chunk");
    assert!(String::from_utf8_lossy(&chunk).contains("auth_required"));
    assert!(body.next().await.is_none());
}

#[tokio::test]
async fn a_group_stream_stops_sending_diagnostics_after_demotion() {
    use serde_json::json;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("delivery view", "").expect("group");
    let tokens = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("tokens");
    let token = tokens
        .create("admin", Vec::new(), true, None)
        .expect("admin");
    tokens
        .create("other admin", Vec::new(), true, None)
        .expect("other admin");
    let principal = Principal {
        user_id: token.user_id.clone(),
        allowed_groups: Vec::new(),
        is_admin: true,
        raw_token: token.token.clone(),
    };
    let path = store.ledger_path(&group.group_id).expect("ledger");
    let anchor = cccc_contracts::Event::new("chat.message", &group.group_id);
    ledger::append(&path, &anchor).expect("anchor");
    let mut delivery =
        cccc_contracts::Event::new("web_model.browser_delivery.ambiguous", &group.group_id);
    delivery
        .data
        .insert("error".into(), json!("private-diagnostic-marker"));
    delivery
        .data
        .insert("submission_evidence".into(), json!("composer_occupied"));
    let state = test_state(home);
    let response = group_events(
        State(state.clone()),
        Path(group.group_id.clone()),
        HeaderMap::new(),
        Extension(principal.clone()),
        Query(ResourceFrameQuery::default()),
    )
    .await
    .expect("admin stream")
    .into_response();
    let mut body = response.into_body().into_data_stream();
    let connected = body.next().await.expect("connected").expect("chunk");
    assert!(String::from_utf8_lossy(&connected).contains("connected"));
    ledger::append(&path, &delivery).expect("live delivery");
    let before = tokio::time::timeout(Duration::from_secs(2), body.next())
        .await
        .expect("admin delivery")
        .expect("delivery chunk")
        .expect("chunk");
    assert!(String::from_utf8_lossy(&before).contains("private-diagnostic-marker"));
    tokens
        .update(
            &token.token_id(),
            Some(vec![group.group_id.clone()]),
            Some(false),
        )
        .expect("demote token")
        .expect("token exists");
    let mut later = cccc_contracts::Event::new(&delivery.kind, &group.group_id);
    later.data = delivery.data.clone();
    ledger::append(&path, &later).expect("subsequent live delivery");
    let closed = tokio::time::timeout(Duration::from_secs(2), body.next())
        .await
        .expect("access check")
        .expect("access changed")
        .expect("event");
    let closed = String::from_utf8_lossy(&closed);
    assert!(closed.contains("auth_required"));
    assert!(!closed.contains("private-diagnostic-marker"));
    assert!(
        tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .expect("old subscription ends")
            .is_none()
    );

    // A new subscription can use the reduced role on the still-authorized Group.
    let mut restricted = group_source(
        state,
        group.group_id,
        principal,
        ResourceFrameQuery::default(),
        anchor.id,
    )
    .expect("subscribe");
    assert_eq!(
        restricted
            .next()
            .await
            .expect("connected")
            .expect("event")
            .event,
        "connected"
    );
    let replay = restricted
        .next()
        .await
        .expect("replayed delivery")
        .expect("event");
    assert_eq!(replay.id.as_deref(), Some(delivery.id.as_str()));
    assert_eq!(
        replay.data["data"]["submission_evidence"],
        "composer_occupied"
    );
    assert!(
        !replay
            .data
            .to_string()
            .contains("private-diagnostic-marker")
    );
}

async fn encoded_event_name(event: StreamEvent) -> String {
    let response = Sse::new(stream::iter([Ok::<_, Infallible>(event.into_sse())])).into_response();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read SSE body");
    String::from_utf8(body.to_vec()).expect("SSE is UTF-8")
}

#[tokio::test]
async fn stream_event_names_match_frontend_listeners() {
    let event = cccc_contracts::Event::new("chat.message", "g_test");
    assert!(
        encoded_event_name(global_sse_event(&event))
            .await
            .contains("event: event\n")
    );
    let group = encoded_event_name(group_ledger_event(event, false)).await;
    assert!(group.contains("event: ledger\n"));
    assert!(group.contains("id: "));
}

fn test_state(home: HomeLayout) -> AppState {
    let ledger_events = ledger_event_hub::LedgerEventHub::new(home.clone());
    AppState {
        client: DaemonClient::new(home.clone()),
        browser_surfaces: Arc::new(browser_surface::BrowserSurfaces::default()),
        connect_frames: Arc::new(crate::connect_frames::ConnectFrames::default()),
        connect_http: crate::connect_frames::HttpClients::new().map_err(|error| error.to_string()),
        codex_voice: Arc::new(crate::codex_voice::CodexVoiceSessions::default()),
        notebooklm_auth: Arc::new(crate::notebooklm_auth::AuthFlowManager::default()),
        ledger_events: ledger_events.clone(),
        im_workers: Arc::new(im_runtime::ImWorkerRegistry::new(ledger_events)),
        shutdown: broadcast::channel(1).0,
        restart: None,
        live_binding: crate::LiveBinding::from_env(),
        runtime_id: "web_test".into(),
        runtime_proof_key: "proof_test".into(),
        runtime_client_key: "client_test".into(),
        web_mode: crate::WebMode::Normal,
        exhibit_allow_terminal: false,
        push: Default::default(),
        home,
    }
}

#[tokio::test]
async fn last_event_id_replay_crosses_multiple_pages_without_gaps() {
    const REPLAY_COUNT: usize = 2_050;
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("paged SSE replay", "").expect("group");
    let path = store.ledger_path(&group.group_id).expect("ledger path");
    let cursor = cccc_contracts::Event::new("chat.message", &group.group_id);
    ledger::append(&path, &cursor).expect("cursor");
    let expected = (0..REPLAY_COUNT)
        .map(|index| {
            let mut event = cccc_contracts::Event::new("chat.message", &group.group_id);
            event.data.insert("index".into(), serde_json::json!(index));
            ledger::append(&path, &event).expect("append replay event");
            event.id
        })
        .collect::<Vec<_>>();
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("last-event-id"),
        cursor.id.parse().expect("header value"),
    );
    let response = group_events(
        State(test_state(home)),
        Path(group.group_id),
        headers,
        Extension(local_principal()),
        Query(ResourceFrameQuery::default()),
    )
    .await
    .expect("group stream")
    .into_response();
    let mut body = response.into_body().into_data_stream();
    let mut received = Vec::with_capacity(REPLAY_COUNT);
    while received.len() < REPLAY_COUNT {
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .expect("SSE replay timeout")
            .expect("SSE body ended")
            .expect("SSE body chunk");
        let text = String::from_utf8(chunk.to_vec()).expect("SSE is UTF-8");
        received.extend(
            text.lines()
                .filter_map(|line| line.strip_prefix("id: "))
                .map(str::to_owned),
        );
    }
    assert_eq!(received, expected);
}

#[tokio::test]
async fn initial_replay_suppresses_events_already_queued_by_the_subscription() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("SSE replay race", "").expect("group");
    let path = store.ledger_path(&group.group_id).expect("ledger path");
    let cursor = cccc_contracts::Event::new("chat.message", &group.group_id);
    ledger::append(&path, &cursor).expect("cursor");
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("last-event-id"),
        cursor.id.parse().expect("header value"),
    );
    let response = group_events(
        State(test_state(home)),
        Path(group.group_id.clone()),
        headers,
        Extension(local_principal()),
        Query(ResourceFrameQuery::default()),
    )
    .await
    .expect("group stream")
    .into_response();
    let expected = (0..2)
        .map(|_| {
            let event = cccc_contracts::Event::new("chat.message", &group.group_id);
            ledger::append(&path, &event).expect("append queued event");
            event.id
        })
        .collect::<Vec<_>>();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut body = response.into_body().into_data_stream();
    let mut received = Vec::new();
    while received.len() < expected.len() {
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .expect("SSE replay timeout")
            .expect("SSE body ended")
            .expect("SSE body chunk");
        let text = String::from_utf8(chunk.to_vec()).expect("SSE is UTF-8");
        received.extend(
            text.lines()
                .filter_map(|line| line.strip_prefix("id: "))
                .map(str::to_owned),
        );
    }
    assert_eq!(received, expected);
    assert!(
        tokio::time::timeout(Duration::from_millis(150), body.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn reconnect_skips_stale_actor_activity_but_keeps_durable_and_live_events() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("SSE activity replay", "").expect("group");
    let path = store.ledger_path(&group.group_id).expect("ledger path");
    let cursor = cccc_contracts::Event::new("chat.message", &group.group_id);
    ledger::append(&path, &cursor).expect("cursor");

    let missed_activity = cccc_contracts::Event::new("actor.activity", &group.group_id);
    ledger::append(&path, &missed_activity).expect("missed activity");
    let durable_event = cccc_contracts::Event::new("chat.message", &group.group_id);
    ledger::append(&path, &durable_event).expect("durable event");

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("last-event-id"),
        cursor.id.parse().expect("header value"),
    );
    let response = group_events(
        State(test_state(home)),
        Path(group.group_id.clone()),
        headers,
        Extension(local_principal()),
        Query(ResourceFrameQuery::default()),
    )
    .await
    .expect("group stream")
    .into_response();
    let mut body = response.into_body().into_data_stream();
    let mut replayed = String::new();
    while !replayed.contains(&durable_event.id) {
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .expect("SSE replay timeout")
            .expect("SSE body ended")
            .expect("SSE body chunk");
        replayed.push_str(std::str::from_utf8(&chunk).expect("SSE is UTF-8"));
    }
    assert!(!replayed.contains(&missed_activity.id));

    let live_activity = cccc_contracts::Event::new("actor.activity", &group.group_id);
    ledger::append(&path, &live_activity).expect("live activity");
    let mut live = String::new();
    while !live.contains(&live_activity.id) {
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .expect("live SSE timeout")
            .expect("SSE body ended")
            .expect("SSE body chunk");
        live.push_str(std::str::from_utf8(&chunk).expect("SSE is UTF-8"));
    }
}
