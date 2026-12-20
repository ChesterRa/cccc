use super::*;
use axum::extract::ConnectInfo;
use cccc_contracts::DaemonRequest;
use serde_json::{Map, json};
use std::net::SocketAddr;

fn peer(address: &str) -> ConnectInfo<SocketAddr> {
    ConnectInfo(address.parse().expect("peer address"))
}

fn local_get(path: &str) -> Request<Body> {
    Request::get(path)
        .header(header::HOST, "127.0.0.1:8848")
        .extension(peer("127.0.0.1:42000"))
        .body(Body::empty())
        .expect("request")
}

async fn response_json(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&body).expect("json")
}

#[tokio::test]
async fn direct_loopback_web_is_passwordless_without_creating_a_token() {
    let (_temp, home) = home();
    let response = cccc_web::app(home.clone())
        .oneshot(
            Request::get("/api/v1/access-tokens")
                .header(header::HOST, "127.0.0.1:8848")
                .extension(peer("127.0.0.1:42000"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");

    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        AccessTokenStore::new(home)
            .expect("store")
            .list()
            .expect("tokens")
            .is_empty()
    );
}

#[tokio::test]
async fn configured_tokens_do_not_hide_the_local_admin_session_projection() {
    let (_temp, home) = home();
    AccessTokenStore::new(home.clone())
        .expect("store")
        .create("configured-admin", Vec::new(), true, None)
        .expect("admin token");
    let app = cccc_web::app(home);

    let session = app
        .clone()
        .oneshot(local_get("/api/v1/web_access/session"))
        .await
        .expect("session response");
    assert_eq!(session.status(), StatusCode::OK);
    let session = response_json(session).await;
    let projection = &session["result"]["web_access_session"];
    assert_eq!(projection["login_active"], true);
    assert_eq!(projection["current_browser_signed_in"], true);
    assert_eq!(projection["access_token_count"], 1);
    assert_eq!(projection["can_access_global_settings"], true);
    assert_eq!(projection["user_id"], "local");
    assert_eq!(projection["is_admin"], true);
    assert_eq!(projection["principal_kind"], "local");
    assert!(projection["token_id"].is_null());

    let ready = app
        .oneshot(local_get(
            "/api/v1/ready?challenge=local-runtime-proof-challenge",
        ))
        .await
        .expect("ready response");
    assert_eq!(ready.status(), StatusCode::OK);
    let ready = response_json(ready).await;
    assert!(ready["result"]["runtime_id"].as_str().is_some());
    assert!(ready["result"]["proof"].as_str().is_some());
}

#[tokio::test]
async fn token_sessions_report_which_credential_they_hold() {
    let (_temp, home) = home();
    let store = AccessTokenStore::new(home.clone()).expect("store");
    let first = store
        .create("shared-label", Vec::new(), true, None)
        .expect("first token");
    let second = store
        .create("shared-label", Vec::new(), false, None)
        .expect("second token");
    let app = cccc_web::app(home);

    let mut seen = Vec::new();
    for token in [&first, &second] {
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/v1/web_access/session")
                    .header(header::HOST, "127.0.0.1:8848")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                    .extension(peer("203.0.113.5:42000"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("session response");
        assert_eq!(response.status(), StatusCode::OK);
        let session = response_json(response).await;
        let projection = &session["result"]["web_access_session"];
        assert_eq!(projection["principal_kind"], "token");
        assert_eq!(projection["user_id"], "shared-label");
        assert_eq!(projection["token_id"], token.token_id());
        seen.push(token.token_id());
    }
    assert_ne!(seen[0], seen[1]);

    let anonymous = app
        .oneshot(
            Request::get("/api/v1/web_access/session")
                .header(header::HOST, "127.0.0.1:8848")
                .extension(peer("203.0.113.5:42000"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("anonymous response");
    let anonymous = response_json(anonymous).await;
    let projection = &anonymous["result"]["web_access_session"];
    assert_eq!(projection["principal_kind"], "anonymous");
    assert!(projection["token_id"].is_null());
}

#[tokio::test]
async fn configured_tokens_do_not_hide_the_local_admin_ping_projection() {
    let (_temp, home) = home();
    AccessTokenStore::new(home.clone())
        .expect("store")
        .create("configured-admin", Vec::new(), true, None)
        .expect("admin token");
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;

    let response = cccc_web::app(home.clone())
        .oneshot(local_get("/api/v1/ping?include_home=true"))
        .await
        .expect("ping response");
    assert_eq!(response.status(), StatusCode::OK);
    let payload = response_json(response).await;
    assert_eq!(payload["result"]["web"]["read_only"], false);
    assert_eq!(
        payload["result"]["home"],
        json!(home.root().to_string_lossy())
    );

    let _ = cccc_client::DaemonClient::new(home)
        .call(&DaemonRequest {
            v: 1,
            op: "shutdown".into(),
            args: Map::new(),
        })
        .await;
    daemon.await.expect("daemon task").expect("daemon");
}

#[tokio::test]
async fn remote_peer_cannot_spoof_a_loopback_host_for_passwordless_access() {
    let (_temp, home) = home();
    let response = cccc_web::app(home)
        .oneshot(
            Request::get("/api/v1/access-tokens")
                .header(header::HOST, "127.0.0.1:8848")
                .extension(peer("192.0.2.10:42000"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn forwarding_headers_withhold_passwordless_admin_when_an_admin_token_exists() {
    let (_temp, home) = home();
    AccessTokenStore::new(home.clone())
        .expect("store")
        .create("configured-admin", Vec::new(), true, None)
        .expect("admin token");
    let app = cccc_web::app(home);

    let direct = app
        .clone()
        .oneshot(local_get("/api/v1/access-tokens"))
        .await
        .expect("direct response");
    assert_eq!(direct.status(), StatusCode::OK);

    // A proxy on this computer connects from loopback and can pass on a loopback Host.
    for headers in [
        &[
            ("x-forwarded-host", "127.0.0.1:8848"),
            ("x-forwarded-proto", "http"),
        ][..],
        &[("x-forwarded-for", "127.0.0.1")][..],
        &[("forwarded", "host=127.0.0.1:8848")][..],
    ] {
        let mut request = local_get("/api/v1/access-tokens");
        for (name, value) in headers {
            request
                .headers_mut()
                .insert(*name, value.parse().expect("header value"));
        }
        let response = app
            .clone()
            .oneshot(request)
            .await
            .expect("proxied response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{headers:?}");
    }
}

#[tokio::test]
async fn passwordless_local_write_requires_the_exact_loopback_origin() {
    let (_temp, home) = home();
    let app = cccc_web::app(home);
    let allowed = app
        .clone()
        .oneshot(
            Request::post("/api/v1/web_access/logout")
                .header(header::HOST, "localhost:8848")
                .header(header::ORIGIN, "http://localhost:8848")
                .extension(peer("[::1]:42000"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(allowed.status(), StatusCode::OK);

    let missing_origin = app
        .oneshot(
            Request::post("/api/v1/web_access/logout")
                .header(header::HOST, "localhost:8848")
                .extension(peer("127.0.0.1:42000"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(missing_origin.status(), StatusCode::UNAUTHORIZED);
}

async fn wait_for_daemon(home: &HomeLayout) {
    for _ in 0..100 {
        if home.daemon_dir().join("ccccd.addr.json").exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("daemon address was not created");
}

#[tokio::test]
async fn local_first_admin_creation_needs_no_copied_bootstrap_code() {
    let (_temp, home) = home();
    let response = cccc_web::app(home.clone())
        .oneshot(
            Request::post("/api/v1/access-tokens")
                .header(header::HOST, "127.0.0.1:8848")
                .header(header::ORIGIN, "http://127.0.0.1:8848")
                .header(header::CONTENT_TYPE, "application/json")
                .extension(peer("127.0.0.1:42000"))
                .body(Body::from(r#"{"user_id":"owner","is_admin":true}"#))
                .expect("fixture operation"),
        )
        .await
        .expect("fixture operation");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key(header::SET_COOKIE));
    assert_eq!(
        AccessTokenStore::new(home.clone())
            .expect("fixture operation")
            .list()
            .expect("fixture operation")
            .len(),
        1
    );
    assert!(!home.root().join("web_bootstrap_token").exists());
}

#[tokio::test]
async fn remote_or_cross_origin_first_admin_creation_still_requires_bootstrap() {
    for (origin, peer_address, forwarded) in [
        ("http://attacker.example", "127.0.0.1:42000", None),
        ("http://127.0.0.1:8848", "192.0.2.1:42000", None),
        (
            "http://127.0.0.1:8848",
            "127.0.0.1:42000",
            Some(("x-forwarded-for", "192.0.2.1")),
        ),
        (
            "http://127.0.0.1:8848",
            "127.0.0.1:42000",
            Some(("x-forwarded-for", "127.0.0.1")),
        ),
        (
            "http://127.0.0.1:8848",
            "127.0.0.1:42000",
            Some(("x-forwarded-proto", "http")),
        ),
    ] {
        let (_temp, home) = home();
        let mut request = Request::post("/api/v1/access-tokens")
            .header(header::HOST, "127.0.0.1:8848")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json")
            .extension(peer(peer_address));
        if let Some((name, value)) = forwarded {
            request = request.header(name, value);
        }
        let response = cccc_web::app(home.clone())
            .oneshot(
                request
                    .body(Body::from(r#"{"user_id":"owner","is_admin":true}"#))
                    .expect("fixture operation"),
            )
            .await
            .expect("fixture operation");
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{origin} {peer_address} {forwarded:?}"
        );
        assert!(
            AccessTokenStore::new(home)
                .expect("fixture operation")
                .list()
                .expect("fixture operation")
                .is_empty()
        );
    }
}

#[tokio::test]
async fn confirmed_local_account_link_initializes_one_admin_and_binds_browser() {
    let (_temp, home) = home();
    cccc_core::membership::save(
        &home,
        &cccc_core::membership::MembershipState {
            logged_in: true,
            device_id: Some("fixture-device".into()),
            device_token: Some("fixture-device-token".into()),
            account_origin: Some("http://127.0.0.1:9".into()),
            ..Default::default()
        },
    )
    .expect("fixture operation");
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;
    let app = cccc_web::app(home.clone());
    let store = AccessTokenStore::new(home.clone()).expect("fixture operation");
    let mut issued = None;
    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/v1/membership/login/poll")
                    .header(header::HOST, "127.0.0.1:8848")
                    .header(header::ORIGIN, "http://127.0.0.1:8848")
                    .extension(peer("127.0.0.1:42000"))
                    .body(Body::empty())
                    .expect("fixture operation"),
            )
            .await
            .expect("fixture operation");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().contains_key(header::SET_COOKIE));
        let tokens = store.list().expect("fixture operation");
        assert_eq!(tokens.len(), 1);
        if let Some(previous) = &issued {
            assert_eq!(&tokens[0].token_id(), previous);
        }
        issued = Some(tokens[0].token_id());
    }
    assert!(!home.root().join("web_bootstrap_token").exists());
    let _ = cccc_client::DaemonClient::new(home)
        .call(&DaemonRequest {
            v: 1,
            op: "shutdown".into(),
            args: Map::new(),
        })
        .await;
    daemon
        .await
        .expect("fixture operation")
        .expect("fixture operation");
}
