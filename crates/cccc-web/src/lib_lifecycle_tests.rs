use super::*;

#[tokio::test]
async fn building_the_standalone_web_app_installs_a_tls_provider() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");

    let _router = app(home);

    assert!(
        rustls::crypto::CryptoProvider::get_default().is_some(),
        "the Web crate must initialize TLS without relying on the CLI binary"
    );
}

#[tokio::test]
async fn windows_reserved_port_retries_with_zero_and_returns_the_effective_listener() {
    let attempts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = std::sync::Arc::clone(&attempts);
    let listener =
        web_listener::bind_web_listener_with("127.0.0.1", 8848, true, move |host, port| {
            let observed = std::sync::Arc::clone(&observed);
            async move {
                observed
                    .lock()
                    .expect("attempts")
                    .push((host.clone(), port));
                if port == 8848 {
                    Err(std::io::Error::from_raw_os_error(10013))
                } else {
                    tokio::net::TcpListener::bind((host, port)).await
                }
            }
        })
        .await
        .expect("fallback listener");

    assert_eq!(
        *attempts.lock().expect("attempts"),
        [("127.0.0.1".to_owned(), 8848), ("127.0.0.1".to_owned(), 0)]
    );
    assert!(listener.local_addr().expect("effective address").port() > 0);
}

#[tokio::test]
async fn occupied_requested_web_port_suggests_how_to_choose_another() {
    use std::io;

    for windows in [false, true] {
        let error = web_listener::bind_web_listener_with(
            "127.0.0.1",
            8448,
            windows,
            |_host, _port| async {
                Err(io::Error::new(io::ErrorKind::AddrInUse, "occupied fixture"))
            },
        )
        .await
        .expect_err("occupied requested port");
        let message = error.to_string();
        assert!(message.contains("127.0.0.1"), "{message}");
        assert!(message.contains("8448"), "{message}");
        assert!(
            message.contains("for `cccc`, use `--port <port>`"),
            "{message}"
        );
        assert!(format!("{error:?}").contains("occupied fixture"));
        assert_eq!(
            error.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(io::ErrorKind::AddrInUse)
        );
    }
}

#[tokio::test]
async fn other_web_bind_failures_do_not_claim_the_requested_port_is_occupied() {
    use std::io;

    // Windows may deny the requested port and then fail while finding an ephemeral port.
    let fallback =
        web_listener::bind_web_listener_with("127.0.0.1", 8448, true, |_host, port| async move {
            if port == 8448 {
                Err(io::Error::from_raw_os_error(10013))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "no ephemeral port",
                ))
            }
        })
        .await
        .expect_err("ephemeral fallback failed");
    assert_eq!(fallback.to_string(), "no ephemeral port");
    assert_eq!(
        fallback.downcast_ref::<io::Error>().map(io::Error::kind),
        Some(io::ErrorKind::AddrInUse)
    );

    for (port, kind, detail) in [
        (0, io::ErrorKind::AddrInUse, "no ephemeral port"),
        (8448, io::ErrorKind::PermissionDenied, "binding denied"),
    ] {
        let error = web_listener::bind_web_listener_with(
            "127.0.0.1",
            port,
            false,
            move |_host, _port| async move { Err(io::Error::new(kind, detail)) },
        )
        .await
        .expect_err("fixture bind failure");
        assert_eq!(error.to_string(), detail);
    }
}
use futures_util::StreamExt;
use tower::ServiceExt;

#[tokio::test]
async fn explicit_shutdown_stops_web_server() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        serve_until(home, "127.0.0.1", 0, async {}),
    )
    .await
    .expect("Web shutdown timeout")
    .expect("Web result");
    assert!(result.port() > 0);
}

#[tokio::test]
async fn supervised_listener_reports_its_actual_ephemeral_address() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let (address_tx, mut address_rx) = tokio::sync::mpsc::unbounded_channel();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_until_mode_supervised(
        home,
        "127.0.0.1",
        0,
        WebMode::Normal,
        async {
            let _ = stopped.await;
        },
        Some(Arc::new(move |address| {
            let _ = address_tx.send(address);
            Ok(())
        })),
    ));
    let address = tokio::time::timeout(std::time::Duration::from_secs(2), address_rx.recv())
        .await
        .expect("listener callback timeout")
        .expect("listener address");
    assert!(address.port() > 0);
    let ready = reqwest::get(format!("http://{address}/api/v1/ready"))
        .await
        .expect("ready request");
    assert!(ready.status().is_success());
    stop.send(()).expect("shutdown");
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), server)
        .await
        .expect("shutdown timeout")
        .expect("server task")
        .expect("server result");
    assert!(matches!(outcome, ServeOutcome::Stopped(actual) if actual == address));
}

#[tokio::test]
async fn a_listener_its_host_refuses_answers_nothing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let bound = Arc::new(std::sync::Mutex::new(None));
    let seen = Arc::clone(&bound);
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        serve_until_mode_supervised(
            home,
            "127.0.0.1",
            0,
            WebMode::Normal,
            std::future::pending(),
            Some(Arc::new(move |address| {
                *seen.lock().expect("address") = Some(address);
                anyhow::bail!("the host cannot serve")
            })),
        ),
    )
    .await
    .expect("the Web ends by itself");
    let error = result.expect_err("refused by its host");
    assert_eq!(error.to_string(), "the host cannot serve");
    let address = bound.lock().expect("address").expect("bound first");
    assert!(tokio::net::TcpStream::connect(address).await.is_err());
}

#[test]
fn remote_listener_requires_an_administrator_access_token() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    assert!(ensure_listener_auth(&home, "0.0.0.0:8848".parse().expect("address")).is_err());
    assert!(ensure_listener_auth(&home, "127.0.0.1:8848".parse().expect("address")).is_ok());
    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("scoped", vec!["g_test".into()], false, None)
        .expect("scoped token");
    assert!(ensure_listener_auth(&home, "0.0.0.0:8848".parse().expect("address")).is_err());
    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    assert!(ensure_listener_auth(&home, "0.0.0.0:8848".parse().expect("address")).is_ok());
}

#[tokio::test]
async fn scoped_tokens_cannot_access_global_codex_voice_authority() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let group = cccc_core::GroupStore::new(home.clone())
        .expect("groups")
        .create("Voice scope", "")
        .expect("group");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("scoped", vec![group.group_id.clone()], false, None)
        .expect("scoped token");
    let router = app_with_mode(home, WebMode::Normal);

    for request in [
        Request::builder()
            .uri("/api/v1/codex_voice/calls/active")
            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
            .body(Body::empty())
            .expect("active request"),
        Request::builder()
            .method("POST")
            .uri("/api/v1/codex_voice/calls")
            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
            .body(Body::empty())
            .expect("start request"),
    ] {
        let response = router.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn shutdown_closes_active_sse_response() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let (shutdown, _) = broadcast::channel(1);
    let response = app_with_shutdown(
        home,
        shutdown.clone(),
        WebMode::Normal,
        None,
        LiveBinding::from_env(),
        new_web_runtime_id(),
    )
    .0
    .oneshot(
        axum::http::Request::builder()
            .uri("/api/v1/events/stream")
            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
            .body(Body::empty())
            .expect("request"),
    )
    .await
    .expect("SSE response");
    let mut body = response.into_body().into_data_stream();
    tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
        .await
        .expect("connected event timeout")
        .expect("connected event missing")
        .expect("connected event");
    shutdown.send(()).expect("active SSE subscriber");
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
            .await
            .expect("SSE shutdown timeout")
            .is_none()
    );
}

#[tokio::test]
async fn headless_stream_restores_a_snapshot_before_live_increments() {
    use std::io::Write;
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("headless snapshot fixture");
    let token = AccessTokenStore::new(home.clone())
        .expect("headless snapshot fixture")
        .create("admin", Vec::new(), true, None)
        .expect("headless snapshot fixture");
    let store = cccc_core::GroupStore::new(home.clone()).expect("headless snapshot fixture");
    let group = store
        .create("snapshot fixture", "")
        .expect("headless snapshot fixture");
    let path = store
        .state_dir(&group.group_id)
        .expect("headless snapshot fixture")
        .join("headless/events.jsonl");
    std::fs::create_dir_all(path.parent().expect("headless snapshot fixture"))
        .expect("headless snapshot fixture");
    std::fs::write(
        &path,
        "{\"id\":\"old\",\"actor_id\":\"a\",\"type\":\"headless.turn.started\"}\n",
    )
    .expect("headless snapshot fixture");
    let (shutdown, _) = broadcast::channel(1);
    let response = app_with_shutdown(
        home,
        shutdown.clone(),
        WebMode::Normal,
        None,
        LiveBinding::from_env(),
        new_web_runtime_id(),
    )
    .0
    .oneshot(
        axum::http::Request::builder()
            .uri(format!("/api/v1/groups/{}/headless/stream", group.group_id))
            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
            .body(Body::empty())
            .expect("headless snapshot fixture"),
    )
    .await
    .expect("headless snapshot fixture");
    let mut body = response.into_body().into_data_stream();
    let first = tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
        .await
        .expect("headless snapshot fixture")
        .expect("headless snapshot fixture")
        .expect("headless snapshot fixture");
    let first = std::str::from_utf8(&first).expect("headless snapshot fixture");
    assert!(first.contains("event: headless.snapshot"));
    assert!(first.contains("\"id\":\"old\""));
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("headless snapshot fixture");
    writeln!(
        file,
        "{{\"id\":\"new\",\"actor_id\":\"a\",\"type\":\"headless.message.delta\"}}"
    )
    .expect("headless snapshot fixture");
    let next = tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
        .await
        .expect("headless snapshot fixture")
        .expect("headless snapshot fixture")
        .expect("headless snapshot fixture");
    let next = std::str::from_utf8(&next).expect("headless snapshot fixture");
    assert!(next.contains("event: headless\n"));
    assert!(next.contains("\"id\":\"new\""));
    assert!(!next.contains("\"id\":\"old\""));
    shutdown.send(()).expect("headless snapshot fixture");
}

#[tokio::test]
async fn shutdown_closes_headless_sse_response() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let group = store.create("headless shutdown", "").expect("group");
    let events = store
        .state_dir(&group.group_id)
        .expect("state")
        .join("headless/events.jsonl");
    std::fs::create_dir_all(events.parent().expect("events parent")).expect("headless dir");
    std::fs::write(&events, "").expect("events file");
    let (shutdown, _) = broadcast::channel(1);
    let response = app_with_shutdown(
        home,
        shutdown.clone(),
        WebMode::Normal,
        None,
        LiveBinding::from_env(),
        new_web_runtime_id(),
    )
    .0
    .oneshot(
        axum::http::Request::builder()
            .uri(format!(
                "/api/v1/groups/{}/headless/stream?replay=false",
                group.group_id
            ))
            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
            .body(Body::empty())
            .expect("request"),
    )
    .await
    .expect("headless SSE response");
    let mut body = response.into_body().into_data_stream();
    shutdown.send(()).expect("active headless SSE subscriber");
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
            .await
            .expect("headless SSE shutdown timeout")
            .is_none()
    );
}

#[tokio::test]
async fn voice_shutdown_timeout_leaves_the_original_worker_running() {
    let (release, released) = tokio::sync::oneshot::channel();
    let (finished, observed) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let _ = released.await;
        let _ = finished.send(());
    });
    await_codex_voice_shutdown(Some(task), std::time::Duration::from_millis(25)).await;
    release.send(()).expect("worker still owns the receiver");
    tokio::time::timeout(std::time::Duration::from_secs(1), observed)
        .await
        .expect("detached shutdown finishes")
        .expect("worker was not cancelled");
}
