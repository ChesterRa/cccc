#![cfg(unix)]
mod auth_support;

use cccc_contracts::{Actor, DaemonAddress, DaemonRequest, DaemonResponse, RunnerKind, Transport};
use cccc_core::{GroupStore, HomeLayout, actors};
use cccc_runtime::{HistoryConfig, LaunchSpec};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

#[path = "support/terminal_ws.rs"]
mod support;
use support::*;

// Both fixtures run daemons in-process and share the runtime manager. One
// daemon's shutdown must not stop the other fixture's terminal sessions.
static DAEMON_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn secretary_websocket_only_shows_verified_writer_status() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    async fn reply(
        listener: &TcpListener,
        response: DaemonResponse,
    ) -> (DaemonRequest, BufReader<TcpStream>) {
        let (stream, _) = listener.accept().await.expect("daemon connection");
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.expect("daemon request");
        let request = serde_json::from_str(&line).expect("request JSON");
        let response = serde_json::to_string(&response).expect("response JSON");
        stream
            .write_all(format!("{response}\n").as_bytes())
            .await
            .expect("daemon reply");
        (request, stream)
    }

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let ipc = TcpListener::bind("127.0.0.1:0").await.expect("daemon bind");
    let address = DaemonAddress {
        v: 1,
        transport: Transport::Tcp,
        path: String::new(),
        host: "127.0.0.1".into(),
        port: ipc.local_addr().expect("address").port(),
        pid: std::process::id(),
        version: "test".into(),
        source_id: String::new(),
        ts: "test".into(),
    };
    std::fs::write(
        home.daemon_dir().join("ccccd.addr.json"),
        serde_json::to_vec(&address).expect("address JSON"),
    )
    .expect("write address");
    let fixture = tokio::spawn(async move {
        let (attach, mut terminal) = reply(
            &ipc,
            DaemonResponse::success(
                json!({"attachment_id":17,"terminal_writable":true})
                    .as_object()
                    .expect("attachment payload")
                    .clone(),
            ),
        )
        .await;
        assert_eq!(attach.op, "voice_secretary_terminal_attach");
        assert_eq!(attach.args["generation"], "fixture-generation");

        for status in [Some(false), Some(true), None] {
            let response = match status {
                Some(writable) => DaemonResponse::success(
                    json!({"terminal_writable":writable})
                        .as_object()
                        .expect("writer status")
                        .clone(),
                ),
                None => DaemonResponse::failure("io_error", "writer status unavailable"),
            };
            let (request, _) = reply(&ipc, response).await;
            assert_eq!(request.op, "voice_secretary_terminal_attachment_status");
            assert_eq!(request.args["generation"], attach.args["generation"]);
            assert_eq!(request.args["attachment_id"], 17);
            assert_eq!(request.args["by"], "user");
        }
        let read = terminal.read(&mut [0u8; 1]).await.expect("attachment EOF");
        assert_eq!(read, 0);
    });

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("web bind");
    let address = listener.local_addr().expect("web address");
    let app = auth_support::authenticated_app(home);
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{address}/api/v1/voice-secretary/term?generation=fixture-generation"
    ))
    .await
    .expect("Secretary terminal websocket");
    assert_eq!(
        read_attach_payload(&mut socket).await["terminal_writable"],
        true
    );
    assert!(
        !read_writable_payload(&mut socket).await,
        "control moved away"
    );
    assert!(read_writable_payload(&mut socket).await, "control returned");
    assert!(
        !read_writable_payload(&mut socket).await,
        "status unavailable"
    );
    socket.close(None).await.expect("close terminal");
    tokio::time::timeout(Duration::from_secs(3), fixture)
        .await
        .expect("attachment released")
        .expect("daemon fixture");
    server.abort();
}

#[tokio::test]
async fn websocket_attach_streams_full_replay_and_keeps_legacy_clients_compatible() {
    let _guard = DAEMON_TEST_LOCK.lock().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("terminal replay", "").expect("group");
    let actor_id = "replay-peer";
    actors::add(&mut group, Actor::new(actor_id)).expect("actor");
    store.save(&group).expect("save group");

    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;

    cccc_runtime::start_with_history(
        LaunchSpec {
            group_id: group.group_id.clone(),
            actor_id: actor_id.into(),
            runner: RunnerKind::Pty,
            command: vec![
                "sh".into(),
                "-c".into(),
                r"printf 'history-start\r\n'; head -c 600000 /dev/zero | tr '\0' 'x'; printf '\r\n\033[2J\033[Hcurrent screen'; sleep 5".into(),
            ],
            cwd: temp.path().into(),
            env: BTreeMap::new(),
            cols: 80,
            rows: 24,
        },
        HistoryConfig {
            path: temp.path().join("terminal").join("websocket.pty"),
            max_bytes: 10 * 1024 * 1024,
            hot_bytes: 10 * 1024 * 1024,
            persist: true,
        },
    )
    .expect("start terminal");
    wait_for_terminal_output(&group.group_id, actor_id).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let web_home = home.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, auth_support::authenticated_app(web_home)).await
    });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{address}/api/v1/groups/{}/actors/{actor_id}/term?mode=viewer&output_flow=ack_v1",
        group.group_id
    ))
    .await
    .expect("connect terminal websocket");

    let attach = next_binary_frame(&mut socket).await;
    assert_eq!(attach.first(), Some(&b'3'));
    let attach_payload: Value = serde_json::from_slice(&attach[1..]).expect("attach json");
    assert_eq!(attach_payload["terminal_writable"], false);
    assert_eq!(attach_payload["terminal_response_owner"], "server_v1");
    assert_eq!(attach_payload["output_flow_control"]["protocol"], "ack_v1");
    assert_eq!(
        attach_payload["output_flow_control"]["window_bytes"],
        256 * 1024
    );
    assert_eq!(attach_payload["replay_cursor"], 0);
    let replay_end_cursor = attach_payload["replay_end_cursor"]
        .as_u64()
        .expect("replay end cursor");
    assert!(replay_end_cursor > 512 * 1024);

    let (output, consumed_cursor) = read_replay(
        &mut socket,
        attach_payload["replay_cursor"].as_u64().unwrap_or(0),
        true,
    )
    .await;
    let output = String::from_utf8(output).expect("utf8 terminal output");
    assert!(
        output.len() > 512 * 1024,
        "full replay was truncated at {} bytes",
        output.len()
    );
    assert!(output.contains("history-start"));
    assert!(output.contains("\u{1b}[2J\u{1b}[H"));
    assert!(output.contains("current screen"));
    assert_eq!(consumed_cursor, replay_end_cursor);

    let _ = socket.send(Message::Close(None)).await;

    let (mut legacy_socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{address}/api/v1/groups/{}/actors/{actor_id}/term?mode=viewer",
        group.group_id
    ))
    .await
    .expect("connect legacy terminal websocket");
    let legacy_attach = next_binary_frame(&mut legacy_socket).await;
    let legacy_payload: Value =
        serde_json::from_slice(&legacy_attach[1..]).expect("legacy attach json");
    assert!(legacy_payload.get("output_flow_control").is_none());
    let (legacy_output, legacy_cursor) = read_replay(
        &mut legacy_socket,
        legacy_payload["replay_cursor"].as_u64().unwrap_or(0),
        false,
    )
    .await;
    assert!(legacy_output.ends_with(b"current screen"));
    assert_eq!(legacy_cursor, legacy_payload["replay_end_cursor"]);
    let _ = legacy_socket.send(Message::Close(None)).await;

    let control_url = format!(
        "ws://{address}/api/v1/groups/{}/actors/{actor_id}/term?mode=control&since={replay_end_cursor}",
        group.group_id
    );
    let (mut first_control, _) = tokio_tungstenite::connect_async(&control_url)
        .await
        .expect("connect first control");
    let first_control_attach = read_attach_payload(&mut first_control).await;
    assert_eq!(first_control_attach["terminal_writable"], true);

    let (mut second_control, _) = tokio_tungstenite::connect_async(&control_url)
        .await
        .expect("connect second control");
    let second_control_attach = read_attach_payload(&mut second_control).await;
    assert_eq!(second_control_attach["terminal_writable"], false);

    let (mut takeover, _) =
        tokio_tungstenite::connect_async(format!("{control_url}&takeover=true"))
            .await
            .expect("connect takeover control");
    let takeover_attach = read_attach_payload(&mut takeover).await;
    assert_eq!(takeover_attach["terminal_writable"], true);
    assert_eq!(takeover_attach["writer_replaced"], true);
    assert!(!read_writable_payload(&mut first_control).await);
    let _ = takeover.send(Message::Close(None)).await;
    assert!(read_writable_payload(&mut first_control).await);

    // A browser that slept asks whether its connection is alive; the answer repeats its state.
    for (socket, writable) in [(&mut first_control, true), (&mut second_control, false)] {
        socket
            .send(Message::Binary(b"6".as_slice().into()))
            .await
            .expect("ask for the state");
        assert_eq!(read_writable_payload(socket).await, writable);
    }
    let _ = second_control.send(Message::Close(None)).await;
    let _ = first_control.send(Message::Close(None)).await;

    cccc_runtime::stop(&group.group_id, actor_id).expect("stop terminal");
    shutdown_daemon(&home).await;
    daemon.await.expect("daemon task").expect("daemon");
    server.abort();
}

#[tokio::test]
async fn high_volume_initial_replay_does_not_starve_control_input() {
    let _guard = DAEMON_TEST_LOCK.lock().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("terminal control", "").expect("group");
    let actor_id = "control-peer";
    actors::add(&mut group, Actor::new(actor_id)).expect("actor");
    store.save(&group).expect("save group");

    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;

    cccc_runtime::start_with_history(
        LaunchSpec {
            group_id: group.group_id.clone(),
            actor_id: actor_id.into(),
            runner: RunnerKind::Pty,
            command: vec![
                "sh".into(),
                "-c".into(),
                "exec yes 012345678901234567890123456789".into(),
            ],
            cwd: temp.path().into(),
            env: BTreeMap::new(),
            cols: 80,
            rows: 24,
        },
        HistoryConfig {
            path: temp.path().join("terminal").join("control.pty"),
            max_bytes: 2 * 1024 * 1024,
            hot_bytes: 2 * 1024 * 1024,
            persist: false,
        },
    )
    .expect("start terminal");
    wait_for_terminal_bytes(&group.group_id, actor_id, 1024 * 1024).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let web_home = home.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, auth_support::authenticated_app(web_home)).await
    });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!(
        "ws://{address}/api/v1/groups/{}/actors/{actor_id}/term?mode=control&output_flow=ack_v1",
        group.group_id
    ))
    .await
    .expect("connect terminal websocket");

    let attach = next_binary_frame(&mut socket).await;
    assert_eq!(attach.first(), Some(&b'3'));
    socket
        .send(Message::Binary(vec![b'0', 3].into()))
        .await
        .expect("queue ctrl-c");

    let stopped = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let _ = tokio::time::timeout(Duration::from_millis(50), socket.next()).await;
            let stopped = match cccc_runtime::status(&group.group_id, actor_id) {
                Ok(status) => !status.running,
                Err(cccc_runtime::RuntimeError::NotFound(_, _)) => true,
                Err(_) => false,
            };
            if stopped {
                break;
            }
        }
    })
    .await
    .is_ok();

    let _ = socket.send(Message::Close(None)).await;
    let _ = cccc_runtime::stop(&group.group_id, actor_id);
    shutdown_daemon(&home).await;
    daemon.await.expect("daemon task").expect("daemon");
    server.abort();
    assert!(stopped, "Ctrl-C was starved by the initial replay loop");
}

#[tokio::test]
async fn viewers_follow_the_size_the_writer_gives_the_pty() {
    let _guard = DAEMON_TEST_LOCK.lock().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");

    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;
    // Started the way the product starts it: the PTY lives in a session owner process.
    let group = daemon_call(
        &home,
        "group_create",
        json!({"title":"terminal size","by":"user"}),
    )
    .await;
    let group_id = group["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let actor_id = "size-peer";
    daemon_call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":project,"by":"user"}),
    )
    .await;
    daemon_call(
        &home,
        "actor_add",
        json!({
            "group_id":group_id,
            "actor_id":actor_id,
            "runtime":"custom",
            "command":["sh","-c","printf 'current screen'; exec sleep 30"],
            "by":"user"
        }),
    )
    .await;
    daemon_call(
        &home,
        "actor_start",
        json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
    )
    .await;
    wait_for_daemon_terminal_output(&home, &group_id, actor_id).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let web_home = home.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, auth_support::authenticated_app(web_home)).await
    });
    let terminal_url = |mode: &str| {
        format!("ws://{address}/api/v1/groups/{group_id}/actors/{actor_id}/term?mode={mode}")
    };
    let (mut writer, _) = tokio_tungstenite::connect_async(terminal_url("control"))
        .await
        .expect("connect writer");
    assert_eq!(
        read_attach_payload(&mut writer).await["terminal_writable"],
        true
    );
    writer
        .send(resize_frame(100, 30))
        .await
        .expect("writer sizes the PTY");
    let (mut viewer, _) = tokio_tungstenite::connect_async(terminal_url("viewer"))
        .await
        .expect("connect viewer");
    let viewer_attach = read_attach_payload(&mut viewer).await;
    assert_eq!(viewer_attach["terminal_writable"], false);
    assert_eq!(viewer_attach["terminal_size_updates"], true);
    assert_eq!(read_size_payload(&mut viewer, (100, 30)).await, (100, 30));

    writer
        .send(resize_frame(132, 40))
        .await
        .expect("writer resizes");
    assert_eq!(read_size_payload(&mut viewer, (132, 40)).await, (132, 40));

    // A viewer never sizes the PTY, even when its own window is smaller.
    viewer
        .send(resize_frame(60, 20))
        .await
        .expect("viewer sends a size");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let status = daemon_call(
        &home,
        "term_attachment_status",
        json!({"group_id":group_id,"actor_id":actor_id,"attachment_id":0}),
    )
    .await;
    assert_eq!(
        (status["cols"].as_u64(), status["rows"].as_u64()),
        (Some(132), Some(40))
    );

    let _ = viewer.send(Message::Close(None)).await;
    let _ = writer.send(Message::Close(None)).await;
    daemon_call(
        &home,
        "actor_stop",
        json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
    )
    .await;
    shutdown_daemon(&home).await;
    daemon.await.expect("daemon task").expect("daemon");
    server.abort();
}

cccc_daemon::session_owner_test_entry!();
