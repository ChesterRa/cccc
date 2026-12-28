use super::{ClientError, DaemonClient};
use cccc_contracts::{DaemonAddress, DaemonRequest, DaemonResponse, Transport};
use cccc_core::HomeLayout;
use serde_json::Map;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

async fn test_server(name: &str) -> (PathBuf, HomeLayout, TcpListener) {
    let root = std::env::temp_dir().join(format!(
        "cccc-client-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let home = HomeLayout::from_path(root.clone()).expect("home");
    home.initialize().expect("initialize");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = DaemonAddress {
        v: 1,
        transport: Transport::Tcp,
        path: String::new(),
        host: "127.0.0.1".into(),
        port: listener.local_addr().expect("address").port(),
        pid: std::process::id(),
        version: "test".into(),
        source_id: String::new(),
        ts: "test".into(),
    };
    tokio::fs::write(
        home.daemon_dir().join("ccccd.addr.json"),
        serde_json::to_vec(&address).expect("serialize address"),
    )
    .await
    .expect("write address");
    (root, home, listener)
}

fn request(op: &str) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: op.into(),
        args: Map::new(),
    }
}

#[test]
fn host_client_does_not_inherit_an_assistant_origin() {
    let home = HomeLayout::from_path(std::env::temp_dir().join("cccc-client-identity-test"))
        .expect("home path");
    let assistant = DaemonClient::new(home.clone());
    let host = DaemonClient::new(home).without_voice_origin();
    let marker = cccc_core::voice_notifications::ORIGIN_ARG;
    for op in [
        "send",
        "connect_send",
        "connect_send_files",
        "message_upload_preflight",
        "context_sync",
    ] {
        let mut assistant_request = request(op);
        assistant.apply_voice_origin(&mut assistant_request, Some("fixture-origin".into()));
        assert_eq!(
            assistant_request
                .args
                .get(marker)
                .and_then(|value| value.as_str()),
            Some("fixture-origin"),
            "{op}"
        );
        let mut plain_request = request(op);
        assistant.apply_voice_origin(&mut plain_request, Some(String::new()));
        assert!(!plain_request.args.contains_key(marker), "{op}");
    }
    let mut host_request = request("send");
    host_request
        .args
        .insert(marker.into(), "caller-value".into());
    host.apply_voice_origin(&mut host_request, Some("fixture-origin".into()));
    assert!(!host_request.args.contains_key(marker));
    let mut unrelated = request("group_list");
    assistant.apply_voice_origin(&mut unrelated, Some("fixture-origin".into()));
    assert!(!unrelated.args.contains_key(marker));
}

#[tokio::test]
async fn opens_a_fresh_connection_for_each_non_streaming_call() {
    let (root, home, listener) = test_server("fresh-call").await;
    let server = tokio::spawn(async move {
        let (first, _) = listener.accept().await.expect("first accept");
        let mut first = BufReader::new(first);
        let mut first_request = String::new();
        first
            .read_line(&mut first_request)
            .await
            .expect("read first request");
        assert!(!first_request.is_empty());
        let mut payload =
            serde_json::to_vec(&DaemonResponse::success(Map::new())).expect("response");
        payload.push(b'\n');
        first.get_mut().write_all(&payload).await.expect("write");
        first.get_mut().flush().await.expect("flush");

        let (second, _) = tokio::time::timeout(Duration::from_millis(500), listener.accept())
            .await
            .expect("second call must establish a fresh connection")
            .expect("second accept");
        respond_once(second).await;
    });
    let client = DaemonClient::new(home).with_timeout(Duration::from_secs(2));

    assert!(client.call(&request("ping")).await.expect("first call").ok);
    assert!(client.call(&request("ping")).await.expect("second call").ok);
    server.await.expect("server");
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn a_later_call_succeeds_after_the_peer_closed_the_previous_connection() {
    let (root, home, listener) = test_server("idle-reconnect").await;
    let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (first, _) = listener.accept().await.expect("first accept");
        respond_once(first).await;
        closed_tx.send(()).expect("signal close");

        let (second, _) = listener.accept().await.expect("second accept");
        respond_once(second).await;
    });
    let client = DaemonClient::new(home).with_timeout(Duration::from_secs(2));

    assert!(client.call(&request("ping")).await.expect("first call").ok);
    closed_rx.await.expect("first connection closed");
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(client.call(&request("ping")).await.expect("second call").ok);

    server.await.expect("server");
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn response_loss_does_not_replay_a_sent_request() {
    let (root, home, listener) = test_server("no-replay").await;
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("first accept");
        let mut stream = BufReader::new(stream);
        let mut request = String::new();
        stream.read_line(&mut request).await.expect("read request");
        assert!(!request.is_empty());
        drop(stream);
        tokio::time::timeout(Duration::from_millis(200), listener.accept())
            .await
            .is_ok()
    });
    let client = DaemonClient::new(home)
        .with_timeout(Duration::from_secs(2))
        .with_connect_wait(Duration::from_secs(1));

    assert!(matches!(
        client.call(&request("non_idempotent_write")).await,
        Err(ClientError::OutcomeUnknown { .. })
    ));
    assert!(!server.await.expect("server"), "request was replayed");
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn timeout_after_send_reports_unknown_outcome() {
    let (root, home, listener) = test_server("timeout").await;
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut stream = BufReader::new(stream);
        let mut request = String::new();
        stream.read_line(&mut request).await.expect("read request");
        assert!(!request.is_empty());
        tokio::time::sleep(Duration::from_secs(1)).await;
    });
    let client = DaemonClient::new(home)
        .with_timeout(Duration::from_millis(50))
        .with_connect_wait(Duration::from_secs(1));

    assert!(matches!(
        client.call(&request("slow_write")).await,
        Err(ClientError::OutcomeUnknown { .. })
    ));
    server.abort();
    let _ = server.await;
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn streaming_upgrade_preserves_buffered_raw_bytes_and_is_never_pooled() {
    let (root, home, listener) = test_server("stream-upgrade").await;
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("stream accept");
        let mut stream = BufReader::new(stream);
        let mut request = String::new();
        stream
            .read_line(&mut request)
            .await
            .expect("stream request");
        let mut payload =
            serde_json::to_vec(&DaemonResponse::success(Map::new())).expect("response");
        payload.extend_from_slice(b"\nraw\xff");
        stream
            .get_mut()
            .write_all(&payload)
            .await
            .expect("raw response");
        stream.get_mut().flush().await.expect("raw flush");
        let mut input = [0_u8; 5];
        stream.read_exact(&mut input).await.expect("raw input");
        assert_eq!(&input, b"input");

        let (normal, _) = listener.accept().await.expect("normal accept");
        respond_once(normal).await;
    });
    let client = DaemonClient::new(home).with_timeout(Duration::from_secs(2));
    let (response, mut stream) = client
        .upgrade(&request("term_attach"))
        .await
        .expect("upgrade");
    assert!(response.ok);
    let mut raw = [0_u8; 4];
    stream
        .read_exact(&mut raw)
        .await
        .expect("buffered raw bytes");
    assert_eq!(&raw, b"raw\xff");
    stream.write_all(b"input").await.expect("raw input");
    stream.flush().await.expect("raw input flush");
    drop(stream);

    assert!(client.call(&request("ping")).await.expect("normal call").ok);
    server.await.expect("server");
    std::fs::remove_dir_all(root).expect("cleanup");
}

async fn respond_once(stream: tokio::net::TcpStream) {
    let mut stream = BufReader::new(stream);
    let mut request = String::new();
    stream.read_line(&mut request).await.expect("read request");
    assert!(!request.is_empty());
    let mut payload = serde_json::to_vec(&DaemonResponse::success(Map::new())).expect("response");
    payload.push(b'\n');
    stream.get_mut().write_all(&payload).await.expect("write");
    stream.get_mut().flush().await.expect("flush");
}

#[tokio::test]
async fn connect_wait_sends_once_when_the_address_appears_after_maintenance() {
    let (root, home, listener) = test_server("connect-wait-missing").await;
    let path = super::address_path(&home);
    let bytes = tokio::fs::read(&path).await.expect("saved address");
    tokio::fs::remove_file(&path)
        .await
        .expect("maintenance gap");
    assert!(matches!(
        DaemonClient::new(home.clone()).call(&request("ping")).await,
        Err(ClientError::AddressUnavailable(_))
    ));
    let server = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        tokio::fs::write(path, bytes).await.expect("daemon returns");
        let (stream, _) = listener.accept().await.expect("one admitted request");
        respond_once(stream).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    });
    let client = DaemonClient::new(home)
        .with_timeout(Duration::from_secs(2))
        .with_connect_wait(Duration::from_secs(1));
    assert!(
        client
            .call(&request("non_idempotent_write"))
            .await
            .expect("wait for daemon")
            .ok
    );
    server.await.expect("server");
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn connect_wait_rereads_a_stale_address_before_sending() {
    let (root, home, old_listener) = test_server("connect-wait-replaced").await;
    let path = super::address_path(&home);
    let mut address: DaemonAddress =
        serde_json::from_slice(&tokio::fs::read(&path).await.expect("old address"))
            .expect("old daemon address");
    // Prime the cache with a successful call, then replace the daemon endpoint.
    let initial = tokio::spawn(async move {
        let (stream, _) = old_listener.accept().await.expect("old daemon");
        respond_once(stream).await;
    });
    let client = DaemonClient::new(home)
        .with_timeout(Duration::from_secs(2))
        .with_connect_wait(Duration::from_secs(1));
    assert!(
        client
            .call(&request("ping"))
            .await
            .expect("old daemon call")
            .ok
    );
    initial.await.expect("old endpoint closed");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("new endpoint");
    address.port = listener.local_addr().expect("new address").port();
    let server = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        tokio::fs::write(path, serde_json::to_vec(&address).expect("new address"))
            .await
            .expect("publish replacement");
        let (stream, _) = listener.accept().await.expect("new daemon");
        respond_once(stream).await;
    });
    assert!(
        client
            .call(&request("ping"))
            .await
            .expect("replacement call")
            .ok
    );
    server.await.expect("new daemon server");
    std::fs::remove_dir_all(root).expect("cleanup");
}

#[tokio::test]
async fn connect_wait_is_bounded_without_creating_a_daemon_or_hiding_bad_state() {
    let (root, home, listener) = test_server("connect-wait-bounded").await;
    drop(listener);
    std::fs::remove_dir_all(&root).expect("absent home fixture");
    let client = DaemonClient::new(home.clone())
        .with_timeout(Duration::from_millis(40))
        .with_connect_wait(Duration::from_secs(1));
    let error = client
        .call(&request("ping"))
        .await
        .expect_err("no daemon address");
    assert!(matches!(error, ClientError::Timeout));
    assert_eq!(
        error.to_string(),
        "CCCC could not be reached in time. This request was not sent. Retry only this step."
    );
    assert!(
        !home.root().exists(),
        "waiting must not initialize or start anything"
    );
    home.initialize().expect("prepare invalid address fixture");
    tokio::fs::write(super::address_path(&home), b"not-json")
        .await
        .expect("damaged address");
    assert!(matches!(
        client.call(&request("ping")).await,
        Err(ClientError::Protocol(_))
    ));
    assert!(!super::retryable_connect(&ClientError::Transport(
        std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "fixture access denied"
        )
    )));
    std::fs::remove_dir_all(root).expect("cleanup");
}
