use anyhow::{Context, Result};
use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::HomeLayout;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::watch;

use crate::dispatch::dispatch;
use crate::dispatch_concurrency::DispatchLocks;

const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(10);
// Leave room in the normal 60 s client budget for reconnect and the reply.
// Only bound admission. Once the handler starts, a relay may have committed.
const RELAY_QUEUE_TIMEOUT: Duration = Duration::from_secs(15);

fn relay_expired() -> DaemonResponse {
    DaemonResponse::failure(
        "relay_queue_timeout",
        "Cross-group send expired before dispatch. This request did not send a message.",
    )
}

pub fn spawn_connection<S>(
    stream: S,
    home: HomeLayout,
    shutdown: watch::Sender<bool>,
    dispatch_locks: DispatchLocks,
) -> tokio::task::JoinHandle<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        if let Err(error) = handle(stream, home, &shutdown, &dispatch_locks).await {
            tracing::warn!(%error, "daemon connection failed");
        }
    })
}

async fn handle<S>(
    stream: S,
    home: HomeLayout,
    shutdown: &watch::Sender<bool>,
    dispatch_locks: &DispatchLocks,
) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut stream = BufReader::new(stream);
    loop {
        let mut bytes = Vec::new();
        let mut limited = (&mut stream).take((MAX_REQUEST_BYTES + 1) as u64);
        let count =
            tokio::time::timeout(REQUEST_READ_TIMEOUT, limited.read_until(b'\n', &mut bytes))
                .await
                .context("daemon request read timed out")??;
        if count == 0 {
            break;
        }
        let oversized = bytes.len() > MAX_REQUEST_BYTES;
        if oversized {
            write_response(
                stream.get_mut(),
                &DaemonResponse::failure("request_too_large", "request exceeds 16 MiB"),
            )
            .await?;
            break;
        }
        let request = match serde_json::from_slice::<DaemonRequest>(&bytes) {
            Ok(request) => request,
            Err(error) => {
                write_response(
                    stream.get_mut(),
                    &DaemonResponse::failure("invalid_request", error.to_string()),
                )
                .await?;
                continue;
            }
        };
        if *shutdown.borrow()
            && !matches!(
                request.op.as_str(),
                "chet_history_voice_delegation"
                    | "chet_history_receipt"
                    | "chet_history_result"
                    | "chet_history_not_started"
                    | "chet_group_wait_expired"
            )
        {
            write_response(
                stream.get_mut(),
                &DaemonResponse::failure("daemon_stopping", "daemon shutdown is in progress"),
            )
            .await?;
            break;
        }
        if request.op == "events_stream" {
            return crate::server_events_stream::handle(
                stream,
                home,
                request,
                shutdown.subscribe(),
            )
            .await;
        }
        if request.op == cccc_contracts::group_terminal::CHET_LEASE_OP {
            let mut shutdown = shutdown.subscribe();
            let lease = match crate::ops::group_terminal::ChetLease::register(&home, &request) {
                Ok(lease) => lease,
                Err(error) => {
                    write_response(stream.get_mut(), &crate::dispatch::response(Err(error)))
                        .await?;
                    return Ok(());
                }
            };
            write_response(
                stream.get_mut(),
                &DaemonResponse::success(Default::default()),
            )
            .await?;
            let mut byte = [0];
            tokio::select! {
                _ = stream.read(&mut byte) => {},
                _ = shutdown.changed() => {},
            }
            drop(lease);
            return Ok(());
        }
        if matches!(
            request.op.as_str(),
            "term_attach"
                | "voice_secretary_terminal_attach"
                | cccc_contracts::group_terminal::ATTACH_OP
        ) {
            return crate::server_terminal_attach::handle(
                stream,
                home,
                request,
                shutdown.subscribe(),
            )
            .await;
        }
        let response = response(&home, request, shutdown, dispatch_locks).await;
        write_response(stream.get_mut(), &response).await?;
    }
    Ok(())
}

pub(crate) async fn response(
    home: &HomeLayout,
    request: DaemonRequest,
    shutdown: &watch::Sender<bool>,
    dispatch_locks: &DispatchLocks,
) -> DaemonResponse {
    if request.op == "host_status" {
        return crate::dispatch::response(dispatch_locks.host_status.get(home, &request).await);
    }
    if crate::ops::capabilities::staged::handles(&request) {
        return crate::dispatch::response(
            crate::ops::capabilities::staged::run(home, &request, dispatch_locks).await,
        );
    }
    let should_shutdown = matches!(
        request.op.as_str(),
        "shutdown" | "shutdown_preserving_agents"
    );
    let retry_until = (request.op == "group_terminal_start")
        .then(|| tokio::time::Instant::now() + Duration::from_millis(400));
    let response = loop {
        let started = std::time::Instant::now();
        let relay = request.op == "send_cross_group";
        let acquire = dispatch_locks.acquire_for(home, &request);
        let permit = if relay {
            match tokio::time::timeout(RELAY_QUEUE_TIMEOUT, acquire).await {
                Ok(permit) => permit,
                Err(_) => return relay_expired(),
            }
        } else {
            acquire.await
        };
        let home = home.clone();
        let request_for_dispatch = request.clone();
        let response = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            // A blocking worker can itself have been queued after the
            // permit was acquired. Never start an expired send there.
            if relay && started.elapsed() >= RELAY_QUEUE_TIMEOUT {
                return relay_expired();
            }
            dispatch(&home, &request_for_dispatch)
        })
        .await
        .unwrap_or_else(|error| DaemonResponse::failure("dispatch_failed", error.to_string()));
        if retry_until.is_some_and(|deadline| tokio::time::Instant::now() < deadline)
            && response
                .error
                .as_ref()
                .is_some_and(|error| error.code == crate::ops::group_terminal::START_BUSY)
        {
            // The failed attempt created no shell. Release the Group permit
            // while the ongoing Actor launch can still need it for MCP calls.
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        }
        break response;
    };
    if should_shutdown && response.ok {
        shutdown.send(true).ok();
    }
    response
}

async fn write_response<W>(write: &mut W, response: &DaemonResponse) -> Result<()>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut payload = serde_json::to_vec(response)?;
    payload.push(b'\n');
    write.write_all(&payload).await?;
    write.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::dispatch_concurrency::DispatchLocks;
    use cccc_contracts::Event;
    use cccc_core::{GroupStore, HomeLayout, ledger};
    use serde_json::{Value, json};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::watch;

    #[tokio::test(start_paused = true)]
    async fn expired_cross_group_send_cannot_append_after_the_destination_unlocks() {
        let temp = tempfile::tempdir().expect("temporary home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let source = store.create("source", "").expect("source");
        let mut destination = store.create("destination", "").expect("destination");
        cccc_core::actors::add(&mut destination, cccc_contracts::Actor::new("peer"))
            .expect("recipient");
        store.save(&destination).expect("save destination");
        let histories = || {
            [&source.group_id, &destination.group_id]
                .map(|id| ledger::read_all(&store.ledger_path(id).expect("path")).expect("events"))
        };
        let request = cccc_contracts::DaemonRequest {
            v: 1,
            op: "send_cross_group".into(),
            args: json!({
                "group_id":source.group_id, "dst_group_id":destination.group_id,
                "by":"user", "to":["peer"], "text":"hello", "message_mode":"mail"
            })
            .as_object()
            .expect("arguments")
            .clone(),
        };
        let (shutdown, _) = watch::channel(false);
        let locks = DispatchLocks::default();
        let before = histories();
        let held = locks.group_write(&destination.group_id).await;
        let expired = tokio::time::timeout(
            Duration::from_secs(30),
            super::response(&home, request.clone(), &shutdown, &locks),
        )
        .await
        .expect("return before the client times out");
        assert_eq!(
            expired.error.expect("expired send").code,
            "relay_queue_timeout"
        );
        drop(held);
        let barrier = locks.acquire_for(&home, &request).await;
        assert_eq!(histories(), before);
        drop(barrier);

        // A new send can still succeed, with exactly one event at each end.
        let sent = super::response(&home, request, &shutdown, &locks).await;
        assert!(sent.ok, "{:?}", sent.error);
        for (old, current) in before.into_iter().zip(histories()) {
            assert_eq!(
                current
                    .iter()
                    .skip(old.len())
                    .filter(|e| e.kind == "chat.message")
                    .count(),
                1
            );
        }
    }

    #[tokio::test]
    async fn group_terminal_status_and_attach_do_not_launch_a_shell() {
        let temp = tempfile::tempdir().expect("temporary home");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("terminal fixture", "")
            .expect("group");
        let request = |op: &str, by: &str| cccc_contracts::DaemonRequest {
            v: 1,
            op: op.into(),
            args: serde_json::Map::from_iter([
                ("group_id".into(), json!(group.group_id)),
                ("by".into(), json!(by)),
                ("generation".into(), json!("old-terminal-generation")),
            ]),
        };
        let closed = json!({
            "group_id": group.group_id,
            "running": false,
            "generation": null,
            "chet_available": false,
        });
        let status = request("group_terminal_status", "user");
        for op in [
            "group_terminal_status",
            "group_terminal_start",
            "group_terminal_stop",
            "group_terminal_attachment_status",
            "group_terminal_resize",
        ] {
            let result = crate::dispatch::dispatch(&home, &request(op, "peer"));
            assert_eq!(
                result.error.expect("member lacks authority").code,
                "permission_denied",
                "{op}"
            );
        }
        let mut no_user = status.clone();
        no_user.args.remove("by");
        let result = crate::dispatch::dispatch(&home, &no_user);
        assert_eq!(
            result.error.expect("explicit user required").code,
            "permission_denied"
        );
        let mut voice = status.clone();
        voice.args.insert(
            cccc_core::voice_notifications::ORIGIN_ARG.into(),
            json!("chet"),
        );
        let result = crate::dispatch::dispatch(&home, &voice);
        assert_eq!(
            result.error.expect("voice principal is restricted").code,
            "permission_denied"
        );

        let first = crate::dispatch::dispatch(&home, &status);
        assert!(first.ok, "{:?}", first.error);
        assert_eq!(Value::Object(first.result), closed);

        // Exercise the separate streaming dispatch with an absent generation.
        for (by, expected) in [
            ("peer", "permission_denied"),
            ("user", "group_terminal_closed"),
        ] {
            let home = home.clone();
            let (mut client, server) = tokio::io::duplex(4096);
            let (shutdown, _) = watch::channel(false);
            let locks = DispatchLocks::default();
            let task = tokio::spawn(async move { handle(server, home, &shutdown, &locks).await });
            let attach = request(cccc_contracts::group_terminal::ATTACH_OP, by);
            let mut payload = serde_json::to_vec(&attach).expect("serialize attach");
            payload.push(b'\n');
            client.write_all(&payload).await.expect("send request");
            let mut line = String::new();
            tokio::time::timeout(
                Duration::from_secs(3),
                BufReader::new(client).read_line(&mut line),
            )
            .await
            .expect("response deadline")
            .expect("read response");
            let response: cccc_contracts::DaemonResponse =
                serde_json::from_str(&line).expect("response");
            assert_eq!(
                response.error.expect("attach must be rejected").code,
                expected
            );
            task.await.expect("join stream").expect("complete stream");
        }

        let result = crate::dispatch::dispatch(&home, &status);
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(Value::Object(result.result), closed);
    }

    #[tokio::test]
    async fn host_status_shares_one_sample_outside_global_dispatch_locks() {
        let temp = tempfile::tempdir().expect("temporary home");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let request = |op: &str| cccc_contracts::DaemonRequest {
            v: 1,
            op: op.into(),
            args: Default::default(),
        };
        let (shutdown, _) = watch::channel(false);
        let locks = DispatchLocks::default();
        let mut wrong = request("host_status");
        wrong
            .args
            .insert("group_id".into(), json!("not-a-group-operation"));
        let wrong = super::response(&home, wrong, &shutdown, &locks).await;
        assert_eq!(wrong.error.expect("invalid arguments").code, "invalid_args");

        let _global_write = locks.acquire_for(&home, &request("shutdown")).await;
        let (first, second) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                super::response(&home, request("host_status"), &shutdown, &locks),
                super::response(&home, request("host_status"), &shutdown, &locks),
            )
        })
        .await
        .expect("host samples never acquire the global lock");
        assert!(first.ok && second.ok);
        assert_eq!(first.result, second.result);
        let status: cccc_contracts::host_status::HostStatus =
            serde_json::from_value(Value::Object(first.result)).expect("host status shape");
        assert!(!status.sampled_at.is_empty());
        assert_eq!(
            status.cpu.busy_percent.is_some(),
            status.cpu.window_ms.is_some(),
        );

        #[cfg(target_os = "linux")]
        {
            tokio::time::sleep(Duration::from_millis(2100)).await;
            let next = tokio::time::timeout(
                Duration::from_secs(5),
                super::response(&home, request("host_status"), &shutdown, &locks),
            )
            .await
            .expect("repeat the read outside the global lock");
            assert!(next.ok);
            assert_ne!(next.result["sampled_at"], status.sampled_at);
            let window = next.result["cpu"]["window_ms"]
                .as_u64()
                .expect("CPU window");
            assert!(
                window >= 2000,
                "should reuse the previous CPU observation: {window} ms"
            );
        }

        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            assert!(
                status.disk.is_some(),
                "report disk space for the existing Home"
            );
            let missing = temp.path().join("missing-home");
            let other = HomeLayout::from_path(missing.clone()).expect("other Home");
            let reply = tokio::time::timeout(
                Duration::from_secs(5),
                super::response(&other, request("host_status"), &shutdown, &locks),
            )
            .await
            .expect("read with another Home");
            assert!(reply.ok);
            assert_eq!(reply.result["disk"], Value::Null);
            assert!(reply.result["cpu"].is_object());
            assert!(!missing.exists());
        }
    }

    #[tokio::test]
    async fn competing_choices_with_notes_are_serialized_by_the_daemon() {
        let temp = tempfile::tempdir().expect("temporary home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let request = |op: &str, args: Value| cccc_contracts::DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("request args").clone(),
        };
        let create =
            crate::handle_request(&home, &request("group_create", json!({"title": "notes"})));
        assert!(create.ok, "{:?}", create.error);
        let group = create.result["group"]["group_id"]
            .as_str()
            .expect("group")
            .to_owned();
        let actor = crate::handle_request(
            &home,
            &request(
                "actor_add",
                json!({
                    "group_id": group, "actor_id": "lead", "runtime": "custom", "by": "user"
                }),
            ),
        );
        assert!(actor.ok, "{:?}", actor.error);
        let sent = crate::handle_request(
            &home,
            &request(
                "send",
                json!({
                    "group_id": group, "by": "lead", "to": ["user"], "message_mode": "request_reply",
                    "text": "", "question": {"v": 1, "prompt": "Which?", "options": [
                        {"label": "One"}, {"label": "Two"}
                    ]}
                }),
            ),
        );
        assert!(sent.ok, "{:?}", sent.error);
        let source = sent.result["event"]["id"]
            .as_str()
            .expect("source")
            .to_owned();
        let answer = |client: &str, option: &str| {
            request(
                "reply_request_answer",
                json!({
                    "group_id": group, "source_event_id": source, "by": "user", "client_id": client,
                    "answer": {"v": 2, "option_id": option, "note": client}
                }),
            )
        };
        let (shutdown, _) = watch::channel(false);
        let locks = DispatchLocks::default();
        // `response` takes the same Group write permit as a real IPC connection.
        let (first, second) = tokio::join!(
            super::response(&home, answer("first", "A"), &shutdown, &locks),
            super::response(&home, answer("second", "B"), &shutdown, &locks),
        );
        assert_ne!(first.ok, second.ok);
        let (winner, loser) = if first.ok {
            (first, second)
        } else {
            (second, first)
        };
        assert_eq!(
            loser.error.expect("closed request").code,
            "reply_request_closed"
        );
        let status = crate::handle_request(
            &home,
            &request(
                "ledger_statuses",
                json!({
                    "group_id": group, "event_ids": [source]
                }),
            ),
        );
        assert!(status.ok, "{:?}", status.error);
        assert_eq!(
            status.result["statuses"][&source]["user_request"]["reply_event_id"],
            winner.result["event"]["id"]
        );
    }

    #[tokio::test]
    async fn stopping_accepts_only_chet_settlements_and_keeps_their_authority_checks() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let (client, server) = tokio::io::duplex(4096);
        let (shutdown, _) = watch::channel(true);
        let lock = DispatchLocks::default();
        let task = tokio::spawn(async move { handle(server, home, &shutdown, &lock).await });
        let mut client = BufReader::new(client);
        for op in [
            "chet_history_voice_delegation",
            "chet_history_receipt",
            "chet_history_result",
            "chet_history_not_started",
            "chet_group_wait_expired",
            "chet_runtime",
        ] {
            let request = json!({"v":1,"op":op,"args":{}});
            client
                .get_mut()
                .write_all(format!("{request}\n").as_bytes())
                .await
                .expect("request");
            let mut response = String::new();
            client.read_line(&mut response).await.expect("read");
            let response: Value = serde_json::from_str(&response).expect("response");
            assert_eq!(
                response["error"]["code"],
                if op == "chet_runtime" {
                    "daemon_stopping"
                } else {
                    "permission_denied"
                }
            );
        }
        task.await.expect("join").expect("finished");
    }

    #[tokio::test]
    async fn malformed_connection_does_not_panic() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let (mut client, server) = tokio::io::duplex(1024);
        let (shutdown, _) = watch::channel(false);
        let lock = DispatchLocks::default();
        let task = tokio::spawn(async move { handle(server, home, &shutdown, &lock).await });
        client.write_all(b"not-json\n").await.expect("write");
        let mut response = String::new();
        BufReader::new(&mut client)
            .read_line(&mut response)
            .await
            .expect("read");
        assert!(response.contains("invalid_request"));
        client.shutdown().await.expect("shutdown");
        assert!(task.await.expect("join").is_ok());
    }

    #[tokio::test]
    async fn connection_handles_multiple_requests() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let (mut client, server) = tokio::io::duplex(4096);
        let (shutdown, _) = watch::channel(false);
        let lock = DispatchLocks::default();
        let task = tokio::spawn(async move { handle(server, home, &shutdown, &lock).await });
        client
            .write_all(
                b"{\"v\":1,\"op\":\"ping\",\"args\":{}}\n{\"v\":1,\"op\":\"ping\",\"args\":{}}\n",
            )
            .await
            .expect("write");
        let mut reader = BufReader::new(&mut client);
        for _ in 0..2 {
            let mut response = String::new();
            reader.read_line(&mut response).await.expect("read");
            let response: cccc_contracts::DaemonResponse =
                serde_json::from_str(&response).expect("response");
            assert!(response.ok);
        }
        drop(reader);
        client.shutdown().await.expect("shutdown");
        assert!(task.await.expect("join").is_ok());
    }

    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn raw_terminal_write_does_not_block_actor_stop_dispatch() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("backpressured input", "").expect("group");
        store
            .mutate(&group.group_id, |doc| {
                let mut actor = cccc_contracts::Actor::new("peer");
                actor.runtime = cccc_contracts::ActorRuntime::Custom;
                actor.runner = cccc_contracts::RunnerKind::Pty;
                cccc_core::actors::add(doc, actor)
            })
            .expect("actor");
        cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: group.group_id.clone(), actor_id: "peer".into(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), "stty raw -echo; touch ready; while [ ! -f release ]; do sleep 0.02; done; dd bs=65536 count=16 iflag=fullblock of=/dev/null 2>/dev/null".into()],
            cwd: temp.path().into(), env: Default::default(), cols: 80, rows: 24,
        }).expect("runtime");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !temp.path().join("ready").exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let locks = DispatchLocks::default();
        let (shutdown, _) = watch::channel(false);
        let input = serde_json::from_value(json!({"v":1,"op":"terminal_write","args":{
            "group_id":group.group_id,"actor_id":"peer","data":"x".repeat(1024*1024)
        }}))
        .expect("input request");
        let (input_home, input_shutdown, input_locks) =
            (home.clone(), shutdown.clone(), locks.clone());
        let writing = tokio::spawn(async move {
            super::response(&input_home, input, &input_shutdown, &input_locks).await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let backpressured = !writing.is_finished();
        let stop = serde_json::from_value(json!({"v":1,"op":"actor_stop","args":{
            "group_id":group.group_id,"actor_id":"peer","by":"user"
        }}))
        .expect("stop request");
        let stopped = tokio::time::timeout(
            Duration::from_secs(2),
            super::response(&home, stop, &shutdown, &locks),
        )
        .await;
        std::fs::write(temp.path().join("release"), b"").expect("release fixture");
        let written = writing.await.expect("writer task");
        let _ = cccc_runtime::stop(&group.group_id, "peer");
        assert!(backpressured, "fixture must block a real input write");
        assert!(
            stopped
                .expect("stop must remain dispatchable during raw input")
                .ok
        );
        assert!(
            !written.ok,
            "interrupted input must not be reported fully written"
        );
    }

    #[tokio::test]
    async fn catalog_dispatch_keeps_permissions_without_outer_lifecycle_locks() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("catalog", "").expect("group");
        let locks = DispatchLocks::default();
        let mutation: cccc_contracts::DaemonRequest = serde_json::from_value(json!({
            "v":1,"op":"settings_update","args":{}
        }))
        .expect("mutation");
        let _global = locks.acquire(&mutation).await;
        let (shutdown, _) = watch::channel(false);
        for (by, ok) in [("peer", true), ("another_actor", false)] {
            let request = serde_json::from_value(json!({
                "v":1,"op":"capability_state",
                "args":{"group_id":group.group_id,"actor_id":"peer","by":by,"view":"mcp_catalog"}
            }))
            .expect("request");
            let response = tokio::time::timeout(
                Duration::from_secs(2),
                super::response(&home, request, &shutdown, &locks),
            )
            .await
            .expect("catalog dispatch is independent of the outer lifecycle lock");
            assert_eq!(response.ok, ok);
            if ok {
                assert!(response.result["visible_tools"].is_array());
            } else {
                assert_eq!(response.error.expect("error").code, "permission_denied");
            }
        }
    }

    #[tokio::test]
    async fn connection_upgrades_to_the_events_stream() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("events stream", "").expect("group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let (mut client, server) = tokio::io::duplex(16 * 1024);
        let (shutdown, _) = watch::channel(false);
        let lock = DispatchLocks::default();
        let task = tokio::spawn({
            let shutdown = shutdown.clone();
            async move { handle(server, home, &shutdown, &lock).await }
        });
        client
            .write_all(
                format!(
                    "{{\"v\":1,\"op\":\"events_stream\",\"args\":{{\"group_id\":\"{}\"}}}}\n",
                    group.group_id
                )
                .as_bytes(),
            )
            .await
            .expect("write stream request");
        let mut reader = BufReader::new(&mut client);
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("handshake");
        let handshake: cccc_contracts::DaemonResponse =
            serde_json::from_str(&line).expect("handshake JSON");
        assert!(handshake.ok, "{:?}", handshake.error);

        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = json!({"text":"live","message_mode":"send","to":["@all"]})
            .as_object()
            .cloned()
            .expect("event data");
        ledger::append(&ledger_path, &event).expect("append live event");
        line.clear();
        tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line))
            .await
            .expect("stream item timeout")
            .expect("stream item");
        let item: Value = serde_json::from_str(&line).expect("stream item JSON");
        assert_eq!(item["t"], "event");
        assert_eq!(item["event"]["id"], event.id);

        drop(reader);
        client.shutdown().await.expect("client shutdown");
        assert!(
            tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .expect("closed stream retires promptly")
                .expect("join")
                .is_ok()
        );
    }

    #[tokio::test]
    async fn mismatched_shutdown_fence_does_not_signal_the_daemon() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let (mut client, server) = tokio::io::duplex(1024);
        let (shutdown, receiver) = watch::channel(false);
        let lock = DispatchLocks::default();
        let task = tokio::spawn(async move { handle(server, home, &shutdown, &lock).await });
        client
            .write_all(
                format!(
                    "{{\"v\":1,\"op\":\"shutdown\",\"args\":{{\"expected_pid\":{}}}}}\n",
                    u64::from(std::process::id()) + 1
                )
                .as_bytes(),
            )
            .await
            .expect("write");
        let mut response = String::new();
        BufReader::new(&mut client)
            .read_line(&mut response)
            .await
            .expect("read");
        let response: cccc_contracts::DaemonResponse =
            serde_json::from_str(&response).expect("response");
        assert_eq!(
            response.error.expect("owner mismatch").code,
            "daemon_owner_mismatch"
        );
        assert!(!*receiver.borrow());
        client.shutdown().await.expect("shutdown connection");
        assert!(task.await.expect("join").is_ok());
    }
}
