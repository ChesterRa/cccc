mod auth_support;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::{Map, Value};
use tower::ServiceExt;

#[tokio::test]
async fn exhibit_mode_rejects_writes_with_stable_error() {
    let (_temp, home) = home();
    let response = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit)
        .oneshot(
            Request::post("/api/v1/groups")
                .body(Body::from(r#"{"title":"blocked"}"#))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(payload["error"]["code"], "read_only");
}

#[tokio::test]
async fn exhibit_mode_does_not_serve_developer_diagnostics() {
    let (_temp, home) = home();
    let app = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit);
    for path in [
        "/api/v1/debug/snapshot?group_id=g_one",
        "/api/v1/debug/tail_logs?component=daemon",
    ] {
        let response = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).expect("request"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["error"]["code"], "read_only", "{path}");
    }
}

#[tokio::test]
async fn exhibit_without_terminal_access_rejects_both_transcript_reads_before_dispatch() {
    let (_temp, home) = home();
    let app = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit);
    for read in ["tail", "history"] {
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/v1/groups/g_one/terminal/{read}?actor_id=one"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["error"]["code"], "read_only_terminal");
    }
}

#[tokio::test]
async fn normal_mode_does_not_apply_read_only_guard() {
    let (_temp, home) = home();
    let response = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Normal)
        .oneshot(
            Request::post("/missing")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_ne!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn exhibit_mode_rejects_mutating_get_and_websocket_routes() {
    let (_temp, home) = home();
    let app = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit);
    for path in [
        "/api/v1/registry/reconcile",
        "/nomcp/s/session-1/send",
        "/api/v1/groups/g_1/assistants/voice_secretary/transcriptions/ws",
    ] {
        let response = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).expect("request"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["error"]["code"], "read_only", "{path}");
    }
}

#[tokio::test]
async fn normal_mode_lets_the_transcription_socket_reach_its_handler() {
    let (_temp, home) = home();
    let response = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Normal)
        .oneshot(
            Request::get("/api/v1/groups/g_1/assistants/voice_secretary/transcriptions/ws")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    // The request reaches the socket route and is refused for its missing upgrade header.
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("upgrade"));
}

#[tokio::test]
async fn exhibit_mode_rejects_filesystem_reads_like_legacy_web() {
    let (_temp, home) = home();
    let app = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit);
    for path in ["/api/v1/fs/recent", "/api/v1/fs/list?path=~"] {
        let response = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).expect("request"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let payload: Value = serde_json::from_slice(
            &response
                .into_body()
                .collect()
                .await
                .expect("body")
                .to_bytes(),
        )
        .expect("json");
        assert_eq!(payload["error"]["code"], "read_only", "{path}");
    }
}

#[tokio::test]
async fn exhibit_mode_rejects_directory_creation() {
    let (temp, home) = home();
    let response = auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit)
        .oneshot(
            Request::post("/api/v1/fs/directory")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"parent": temp.path(), "name": "blocked"}).to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(!temp.path().join("blocked").exists());
}

#[tokio::test]
async fn exhibit_ping_matches_python_contract() {
    let (_temp, home) = home();
    let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("store")
        .create("admin", Vec::new(), true, None)
        .expect("admin");
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;

    let response =
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit)
            .oneshot(
                Request::get("/api/v1/ping?include_home=true")
                    .header(
                        axum::http::header::AUTHORIZATION,
                        format!("Bearer {}", token.token),
                    )
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(payload["result"]["web"]["mode"], "exhibit");
    assert_eq!(payload["result"]["web"]["read_only"], true);
    assert_eq!(
        payload["result"]["home"],
        home.root().to_string_lossy().as_ref()
    );
    assert_eq!(payload["result"]["daemon"]["implementation"], "rust");
    // This app is embedded in the test process, which has no registered
    // executable identity. The process-level build_identity test covers the
    // real Web entry point; an empty-to-empty comparison would not do that.
    assert!(payload["result"]["build"].get("source_id").is_none());
    assert_eq!(
        payload["result"]["daemon"]["build"],
        payload["result"]["build"]
    );
    assert_eq!(
        payload["result"]["web"]["assets_id"],
        cccc_web::web_assets_info().expect("Web assets").assets_id
    );
    assert_eq!(
        payload["result"]["web"]["entry_script"],
        cccc_web::web_assets_info()
            .expect("Web assets")
            .entry_script
    );
    assert!(payload["result"]["daemon"]["executable"].is_string());

    for endpoint in ["/api/v1/ping", "/api/v1/health"] {
        let response =
            auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit)
                .oneshot(
                    Request::get(endpoint)
                        .header(
                            axum::http::header::AUTHORIZATION,
                            format!("Bearer {}", token.token),
                        )
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
        let payload: Value = serde_json::from_slice(
            &response
                .into_body()
                .collect()
                .await
                .expect("body")
                .to_bytes(),
        )
        .expect("json");
        assert!(payload["result"].get("executable").is_none(), "{endpoint}");
        assert!(
            payload["result"]["daemon"].get("executable").is_none(),
            "{endpoint}"
        );
        assert!(payload["result"].get("home").is_none(), "{endpoint}");
    }

    shutdown_daemon(&home).await;
    daemon.await.expect("daemon task").expect("daemon");
}

#[tokio::test]
async fn exhibit_browser_surface_socket_reports_read_only_error() {
    let (_temp, home) = home();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            auth_support::authenticated_app_with_mode(home, cccc_web::WebMode::Exhibit),
        )
        .await
    });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{address}/api/v1/groups/g_test/presentation/browser_surface/ws?slot=main"
    ))
    .await
    .expect("connect");
    let message = socket
        .next()
        .await
        .expect("message")
        .expect("websocket message");
    let payload: Value = serde_json::from_str(message.to_text().expect("text")).expect("json");
    assert_eq!(payload["error"]["code"], "read_only_browser_surface");
    server.abort();
}

async fn wait_for_daemon(home: &HomeLayout) {
    let client = cccc_client::DaemonClient::new(home.clone());
    for _ in 0..100 {
        if client
            .call(&DaemonRequest {
                v: 1,
                op: "ping".into(),
                args: Map::new(),
            })
            .await
            .is_ok()
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("daemon did not start");
}

async fn shutdown_daemon(home: &HomeLayout) {
    cccc_client::DaemonClient::new(home.clone())
        .call(&DaemonRequest {
            v: 1,
            op: "shutdown".into(),
            args: Map::new(),
        })
        .await
        .expect("shutdown daemon");
}

fn home() -> (tempfile::TempDir, HomeLayout) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    (temp, home)
}

cccc_daemon::session_owner_test_entry!();
