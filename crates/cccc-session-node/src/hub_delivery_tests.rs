use super::*;
use crate::{client_receive, hub, network};
use cccc_contracts::{Actor, ActorRuntime, local_session::LocalSessionRuntime};
use cccc_core::{
    GroupStore, HomeLayout, actors, ledger,
    local_sessions::{self, NativeHost, NativeSession},
    session_nodes::ClientDescriptor,
};
use iroh::SecretKey;

async fn take_offer(hub: &Hub, receiver: &Value) -> Value {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let result = daemon(hub, "local_session_receiver_next", receiver.clone())
                .await
                .expect("active receiver");
            if !result["handoff"].is_null() {
                return result["handoff"].clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("delivery worker offers the message")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handoff_offered_before_source_reload_does_not_cross_into_new_revision() {
    retry_after_native_reload(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn device_rejects_a_stale_offer_before_sync_and_the_hub_retries_it() {
    retry_after_native_reload(true).await;
}

/// One hub with its real daemon and gateway, and one paired device whose Pi
/// session is the member `member` of a running Group, with a hub receiver
/// attached for that source. Tests drive the hub side of each offer directly.
struct Fixture {
    _daemon_slot: tokio::sync::MutexGuard<'static, ()>,
    _temp: tempfile::TempDir,
    home: HomeLayout,
    hub: Arc<Hub>,
    host: Connection,
    node: Connection,
    endpoint: iroh::Endpoint,
    node_id: String,
    device: HomeLayout,
    client: ClientDescriptor,
    native: NativeSession,
    source: RemoteSessionSource,
    groups: GroupStore,
    group: cccc_core::GroupDoc,
    receiver: Value,
    daemon_task: JoinHandle<anyhow::Result<()>>,
}

async fn fixture() -> Fixture {
    let daemon_slot = crate::DAEMON_TEST_LOCK.lock().await;
    let temp = tempfile::tempdir().expect("isolated Home");
    let home = HomeLayout::from_path(temp.path().join("hub")).expect("Home");
    home.initialize().expect("initialize");
    let ticket = hub::create_invitation(&home, 0).await.expect("gateway");
    let address = SessionNodeEndpoint {
        endpoint_id: ticket.endpoint_id,
        addresses: ticket.addresses,
        relay_url: None,
    };
    let (builder, destination) = network::connect_builder(SecretKey::generate(), &address, None)
        .expect("direct endpoint configuration");
    let endpoint = builder.bind().await.expect("node endpoint");
    let node_id = endpoint.id().to_string();
    let node = tokio::time::timeout(
        Duration::from_secs(10),
        endpoint.connect(destination, SESSION_NODE_ALPN),
    )
    .await
    .expect("direct connection deadline")
    .expect("direct connection");
    let hello = protocol::call(
        &node,
        &Request::Hello {
            version: SESSION_NODE_PROTOCOL,
            name: "Revision fixture".into(),
            invite_id: Some(ticket.invite_id),
            secret: Some(ticket.secret),
        },
    )
    .await
    .expect("authenticate");

    let hub = Arc::clone(hub::hubs().lock().await.get(home.root()).expect("hub"));
    let host = hub.connections.lock().await[&node_id].1.clone();
    let daemon_home = home.clone();
    let daemon_task = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    tokio::time::timeout(Duration::from_secs(10), async {
        while daemon(&hub, "ping", json!({})).await.is_err() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("daemon startup");
    let device = HomeLayout::from_path(temp.path().join("node")).expect("node Home");
    let owner = NativeHost::capture(std::process::id()).expect("fixture owner");
    let runtime = LocalSessionRuntime::Pi;
    let native = local_sessions::write(
        &device,
        NativeSession {
            source_id: runtime.source_id(&owner.key()),
            runtime,
            native_session_id: "fixture-thread".into(),
            host: owner.clone(),
            cwd: "/node/project".into(),
            title: "Session fixture".into(),
            origin: None,
            revision: "offered-revision".into(),
            context_epoch: 0,
            codex_home: None,
            codex_can_receive: false,
            codex_program: None,
            claude_config_dir: None,
            pi_agent_dir: None,
            opencode_config_dir: None,
            opencode_server: None,
            retired: None,
        },
    )
    .expect("original native source");
    let client = ClientDescriptor {
        endpoint: address,
        node_id: node_id.clone(),
        grant_id: hello["peer"]["grant_id"].as_str().expect("grant").into(),
        secret: "fixture-broker".into(),
        owner,
        address: "127.0.0.1:1".parse().expect("fixture broker address"),
        connected: true,
        memberships: Vec::new(),
    };
    session_nodes::set_client(&device, &client).expect("connector state");
    let registered = SessionNodeSource {
        source: native.source(true),
        session_revision: native.revision.clone(),
        alive: true,
    };
    let source = session_nodes::update_sources(&home, &hub.gateway, &node_id, vec![registered])
        .expect("initial registration")
        .remove(0);
    let groups = GroupStore::new(home.clone()).expect("Groups");
    let mut group = groups.create("Revision test", "").expect("Group");
    group.running = true;
    let mut actor = Actor::new("member");
    actor.runtime = ActorRuntime::Pi;
    actor
        .external_session_id
        .clone_from(&source.source.source_id);
    actors::add(&mut group, actor).expect("Actor");
    groups.save(&group).expect("membership");
    let receiver = json!({"source_id":source.source.source_id,"connection_id":"fixture-receiver"});
    daemon(&hub, "local_session_receiver_attach", receiver.clone())
        .await
        .expect("attach hub receiver");
    Fixture {
        _daemon_slot: daemon_slot,
        _temp: temp,
        home,
        hub,
        host,
        node,
        endpoint,
        node_id,
        device,
        client,
        native,
        source,
        groups,
        group,
        receiver,
        daemon_task,
    }
}

#[derive(Debug)]
struct Receipt {
    state: String,
    reason: String,
    retryable: bool,
}

impl Fixture {
    /// A message to the member, taken by the real daemon; returns its event IDs.
    async fn send(&self, text: &str) -> Value {
        let sent = daemon(
            &self.hub,
            "message_send",
            json!({"by":"user","group_id":self.group.group_id,"to":["member"],"text":text,"message_mode":"send"}),
        )
        .await
        .expect("message enqueued by the real daemon");
        json!([sent["event"]["id"]])
    }

    fn set_member_enabled(&self, enabled: bool) {
        self.groups
            .mutate(&self.group.group_id, |group| {
                group
                    .actors
                    .iter_mut()
                    .find(|actor| actor.id == "member")
                    .expect("member")
                    .enabled = enabled;
                Ok(())
            })
            .expect("member state");
    }

    async fn ack(&self, handoff: &Value, outcome: &SessionNodeDeliveryOutcome) {
        let (state, reason) = match outcome {
            SessionNodeDeliveryOutcome::Accepted => ("accepted", ""),
            SessionNodeDeliveryOutcome::Rejected { reason } => ("failed", reason.as_str()),
            SessionNodeDeliveryOutcome::Ambiguous { reason } => ("ambiguous", reason.as_str()),
            SessionNodeDeliveryOutcome::Unavailable => ("unavailable", ""),
        };
        let mut ack = self.receiver.clone();
        ack["handoff_id"] = handoff["handoff_id"].clone();
        ack["state"] = json!(state);
        ack["reason"] = json!(reason);
        daemon(&self.hub, "local_session_receiver_ack", ack)
            .await
            .expect("acknowledge the offer");
    }

    /// The delivery records of one message, oldest first.
    fn receipts(&self, event_id: &Value) -> Vec<Receipt> {
        let ledger = self
            .groups
            .ledger_path(&self.group.group_id)
            .expect("ledger");
        ledger::read_all(&ledger)
            .expect("ledger")
            .into_iter()
            .filter(|event| {
                event.kind == "runtime.delivery"
                    && event.data.get("source_event_id") == Some(event_id)
            })
            .map(|event| {
                let text = |key: &str| {
                    event
                        .data
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                Receipt {
                    state: text("state"),
                    reason: text("reason"),
                    retryable: event.data.get("retryable").and_then(Value::as_bool) == Some(true),
                }
            })
            .collect()
    }

    /// The delivery records of one message once one in `state` is written.
    async fn receipts_after(&self, event_id: &Value, state: &str) -> Vec<Receipt> {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let receipts = self.receipts(event_id);
                if receipts.iter().any(|receipt| receipt.state == state) {
                    return receipts;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("a {state} delivery record"))
    }

    /// Transfers `handoff`, asserting that no stream reaches the device.
    async fn transfer_unsent(&self, handoff: &Value) -> SessionNodeDeliveryOutcome {
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                outcome = transfer(&self.hub, &self.node_id, &self.host, &self.source, handoff) => {
                    // Leave a moment for a stream that was opened to arrive.
                    tokio::select! {
                        _ = self.node.accept_bi() => panic!("the device received a stream"),
                        () = tokio::time::sleep(Duration::from_millis(300)) => outcome,
                    }
                }
                _ = self.node.accept_bi() => panic!("the device received a stream"),
            }
        })
        .await
        .expect("transfer decision")
    }

    /// Transfers `handoff` while the device reads its frame and answers accepted.
    async fn transfer_accepted(&self, handoff: &Value) -> SessionNodeDeliveryOutcome {
        let receive = async {
            let (mut send, mut recv) = self.node.accept_bi().await.expect("device stream");
            let request = protocol::read(&mut recv).await.expect("device frame");
            let Request::Deliver { delivery } = &request else {
                panic!("expected a device delivery");
            };
            assert_eq!(json!(delivery.handoff_id), handoff["handoff_id"]);
            protocol::write(&mut send, &json!({"outcome":{"status":"accepted"}}))
                .await
                .expect("device answer");
        };
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                transfer(&self.hub, &self.node_id, &self.host, &self.source, handoff),
                receive
            )
        })
        .await
        .expect("offer exchanged");
        outcome
    }

    async fn stop(self) {
        hub::stop(&self.home).await;
        self.endpoint.close().await;
        daemon(&self.hub, "shutdown", json!({}))
            .await
            .expect("shutdown");
        tokio::time::timeout(Duration::from_secs(5), self.daemon_task)
            .await
            .expect("daemon stops")
            .expect("daemon task")
            .expect("daemon result");
    }
}

async fn retry_after_native_reload(device_reloads_before_sync: bool) {
    let f = fixture().await;
    let (home, hub, host, node) = (&f.home, &f.hub, &f.host, &f.node);
    let (node_id, device, client) = (&f.node_id, &f.device, &f.client);
    let (source, groups, group, receiver) = (&f.source, &f.groups, &f.group, &f.receiver);
    let mut native = f.native.clone();
    let sent = daemon(
        hub,
        "message_send",
        json!({"by":"user","group_id":group.group_id,"to":["member"],"text":"An offered handoff","message_mode":"send"}),
    )
    .await
    .expect("message enqueued by the real daemon");
    let event_ids = json!([sent["event"]["id"]]);
    let handoff = take_offer(hub, receiver).await;
    assert_eq!(handoff["source_revision"], "offered-revision");
    assert_eq!(handoff["event_ids"], event_ids);

    let offered = RemoteSessionDelivery {
        handoff_id: handoff["handoff_id"].as_str().expect("ID").into(),
        source_id: native.source_id.clone(),
        source_revision: native.revision.clone(),
        membership: session_nodes::memberships(home, node_id)
            .expect("membership snapshot")
            .remove(0),
        event_ids: serde_json::from_value(event_ids.clone()).expect("event IDs"),
        text: "An offered handoff".into(),
    };
    if device_reloads_before_sync {
        // A later authoritative Sync removed this key before an older stream
        // reached admission. The original source is still alive at this point.
        session_nodes::replace_memberships(device, &client.secret, vec![]).expect("apply Sync");
        let response = client_receive::incoming_delivery(
            device,
            &cccc_client::DaemonClient::new(device.clone()),
            &client.secret,
            &DEVICE_SESSION_RUNTIMES,
            Ok(Request::Deliver {
                delivery: Box::new(offered.clone()),
            }),
            &Mutex::new(1),
            0,
        )
        .await
        .expect("old stream receives a pre-submission result");
        assert_eq!(response["outcome"]["status"], "unavailable");
        assert!(
            session_nodes::client(device)
                .expect("state")
                .expect("live")
                .memberships
                .is_empty()
        );
    }

    let mut ack = receiver.clone();
    ack["handoff_id"] = handoff["handoff_id"].clone();
    native.revision = "replacement-revision".into();
    native.native_session_id = "replacement-thread".into();
    let native = local_sessions::write(device, native).expect("reload device source");
    let updated = SessionNodeSource {
        source: native.source(true),
        session_revision: native.revision.clone(),
        alive: true,
    };
    if device_reloads_before_sync {
        let receive = async {
            let (mut send, mut recv) = node.accept_bi().await.expect("old device stream");
            let request = protocol::read(&mut recv).await.expect("old device frame");
            let Request::Deliver { delivery } = &request else {
                panic!("expected a device delivery");
            };
            assert_eq!(delivery.source_revision, "offered-revision");
            let response = client_receive::incoming_delivery(
                device,
                &cccc_client::DaemonClient::new(device.clone()),
                &client.secret,
                &DEVICE_SESSION_RUNTIMES,
                Ok(request),
                &Mutex::new(0),
                0,
            )
            .await
            .expect("device reports a definite result before native submission");
            protocol::write(&mut send, &response)
                .await
                .expect("device answer");
        };
        let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(transfer(hub, node_id, host, source, &handoff), receive)
        })
        .await
        .expect("stale offer exchanged");
        assert!(matches!(outcome, SessionNodeDeliveryOutcome::Unavailable));
        assert!(
            !device
                .root()
                .join("state/session_nodes/deliveries.json")
                .exists()
        );
        assert!(
            session_nodes::client(device)
                .expect("connector state")
                .expect("connector")
                .memberships
                .is_empty()
        );
    }
    session_nodes::update_sources(home, &hub.gateway, node_id, vec![updated])
        .expect("hub learns the current revision");
    if !device_reloads_before_sync {
        let forwarded = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                result = transfer(hub, node_id, host, source, &handoff) => {
                    assert!(matches!(result, SessionNodeDeliveryOutcome::Unavailable));
                    false
                },
                stream = node.accept_bi() => { stream.expect("device stream"); true }
            }
        })
        .await;
        assert!(!forwarded.expect("delivery decision"));
        ack["state"] = json!("accepted");
        assert!(
            daemon(hub, "local_session_receiver_ack", ack.clone())
                .await
                .is_err()
        );
    }
    ack["state"] = json!("unavailable");
    daemon(hub, "local_session_receiver_ack", ack.clone())
        .await
        .expect("confirm that the old offer never reached the device");

    let fresh = take_offer(hub, receiver).await;
    assert_eq!(fresh["event_ids"], event_ids);
    assert_ne!(fresh["handoff_id"], handoff["handoff_id"]);
    assert_eq!(fresh["source_revision"], "replacement-revision");
    let transfer = transfer(hub, node_id, host, source, &fresh);
    let receive = async {
        let (mut send, mut recv) = node.accept_bi().await.expect("device stream for new offer");
        let request = protocol::read(&mut recv).await.expect("device frame");
        let Request::Deliver { delivery } = &request else {
            panic!("unexpected device frame");
        };
        assert_eq!(delivery.source_revision, "replacement-revision");
        assert_eq!(json!(delivery.event_ids), event_ids);
        assert_eq!(json!(delivery.handoff_id), fresh["handoff_id"]);
        let rejected = client_receive::incoming_delivery(
            device,
            &cccc_client::DaemonClient::new(device.clone()),
            &client.secret,
            &LEGACY_DEVICE_SESSION_RUNTIMES,
            Ok(request),
            &Mutex::new(0),
            0,
        )
        .await
        .expect_err("a valid Pi source is outside this connection's runtime set");
        assert_eq!(
            rejected.to_string(),
            "Runtime unavailable on this connection"
        );
        protocol::write(&mut send, &json!({"outcome":{"status":"accepted"}}))
            .await
            .expect("device confirms the one offer");
    };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(transfer, receive)
    })
    .await
    .expect("new offer exchanged");
    assert!(matches!(outcome, SessionNodeDeliveryOutcome::Accepted));
    ack["state"] = json!("accepted");
    ack["handoff_id"] = fresh["handoff_id"].clone();
    daemon(hub, "local_session_receiver_ack", ack)
        .await
        .expect("complete new offer");

    let ledger = groups.ledger_path(&group.group_id).expect("ledger");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let receipts = ledger::read_all(&ledger)
                .expect("ledger")
                .into_iter()
                .filter(|event| {
                    event.kind == "runtime.delivery"
                        && event.data["source_event_id"] == event_ids[0]
                })
                .collect::<Vec<_>>();
            let accepted = receipts
                .iter()
                .filter(|event| event.data["state"] == "accepted")
                .count();
            if accepted > 0 {
                assert!(receipts.iter().any(
                    |event| event.data["state"] == "failed" && event.data["retryable"] == true
                ));
                assert_eq!(accepted, 1);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("one durable acceptance for the original message");
    let empty = daemon(hub, "local_session_receiver_next", receiver.clone())
        .await
        .expect("receiver next after acceptance");
    assert!(empty["handoff"].is_null());
    if device_reloads_before_sync {
        check_excess_device_stream(device, &client.secret, node, host, offered).await;
    }
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_paused_after_its_offer_is_sent_once_it_resumes() {
    let f = fixture().await;
    let event_ids = f.send("Offered before the member was paused").await;
    let handoff = take_offer(&f.hub, &f.receiver).await;
    // Paused between the offer and its transfer: the device is never contacted,
    // and the result says so instead of leaving the message unknown.
    f.set_member_enabled(false);
    let outcome = f.transfer_unsent(&handoff).await;
    assert!(
        matches!(outcome, SessionNodeDeliveryOutcome::Unavailable),
        "{outcome:?}"
    );
    f.ack(&handoff, &outcome).await;
    // Recorded as not submitted, so it can be offered again.
    let receipts = f.receipts_after(&event_ids[0], "failed").await;
    assert!(
        receipts.iter().any(|receipt| receipt.retryable),
        "{receipts:?}"
    );
    assert!(
        receipts.iter().all(|receipt| receipt.state != "ambiguous"),
        "{receipts:?}"
    );

    // Resumed: the daemon offers the same message again, and the device takes it once.
    f.set_member_enabled(true);
    let fresh = take_offer(&f.hub, &f.receiver).await;
    assert_ne!(fresh["handoff_id"], handoff["handoff_id"]);
    assert_eq!(fresh["event_ids"], event_ids);
    let outcome = f.transfer_accepted(&fresh).await;
    assert!(
        matches!(outcome, SessionNodeDeliveryOutcome::Accepted),
        "{outcome:?}"
    );
    f.ack(&fresh, &outcome).await;
    let receipts = f.receipts_after(&event_ids[0], "accepted").await;
    let accepted = receipts
        .iter()
        .filter(|receipt| receipt.state == "accepted");
    assert_eq!(accepted.count(), 1, "{receipts:?}");
    assert!(
        receipts.iter().all(|receipt| receipt.state != "ambiguous"),
        "{receipts:?}"
    );
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unreadable_group_fails_the_offer_with_a_reason_and_sends_nothing() {
    let f = fixture().await;
    let event_ids = f.send("Offered while another Group cannot be read").await;
    let handoff = take_offer(&f.hub, &f.receiver).await;
    // Another Group's document does not read, so the memberships cannot be listed,
    // and every further offer would fail the same way until it is repaired.
    let other = f.groups.create("Unreadable", "").expect("another Group");
    let document = f
        .groups
        .group_dir(&other.group_id)
        .expect("Group folder")
        .join("group.yaml");
    let original = std::fs::read(&document).expect("Group document");
    std::fs::write(&document, b"group_id: [unterminated").expect("damage the document");
    let outcome = f.transfer_unsent(&handoff).await;
    std::fs::write(&document, original).expect("repair the document");
    let SessionNodeDeliveryOutcome::Rejected { reason } = &outcome else {
        panic!("expected a definite failure, got {outcome:?}");
    };
    assert!(
        reason.contains("could not read its Group memberships"),
        "{reason}"
    );
    f.ack(&handoff, &outcome).await;
    // The sender sees why it failed, and nothing is left unknown.
    let receipts = f.receipts_after(&event_ids[0], "failed").await;
    let failure = receipts
        .iter()
        .find(|receipt| receipt.state == "failed")
        .expect("failure");
    assert!(
        failure
            .reason
            .contains("could not read its Group memberships"),
        "{receipts:?}"
    );
    assert!(!failure.retryable, "{receipts:?}");
    assert!(
        receipts
            .iter()
            .all(|receipt| receipt.state != "ambiguous" && receipt.state != "accepted"),
        "{receipts:?}"
    );
    // It is not offered again: a retry would come within a second.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let next = daemon(&f.hub, "local_session_receiver_next", f.receiver.clone())
        .await
        .expect("active receiver");
    assert!(next["handoff"].is_null(), "{next}");
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_takes_the_offer_without_answering_leaves_it_unknown() {
    let f = fixture().await;
    let event_ids = f.send("Offered to a device that goes quiet").await;
    let handoff = take_offer(&f.hub, &f.receiver).await;
    let receive = async {
        let (mut send, mut recv) = f.node.accept_bi().await.expect("device stream");
        let _: Request = protocol::read(&mut recv).await.expect("device frame");
        // The device took the frame and closed the stream before answering.
        send.finish().expect("close without an answer");
    };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            transfer(&f.hub, &f.node_id, &f.host, &f.source, &handoff),
            receive
        )
    })
    .await
    .expect("offer exchanged");
    assert!(
        matches!(outcome, SessionNodeDeliveryOutcome::Ambiguous { .. }),
        "{outcome:?}"
    );
    f.ack(&handoff, &outcome).await;
    // Recorded as unknown, which blocks an automatic replay.
    let receipts = f.receipts_after(&event_ids[0], "ambiguous").await;
    assert!(
        receipts.iter().all(|receipt| receipt.state != "accepted"),
        "{receipts:?}"
    );
    f.stop().await;
}

async fn check_excess_device_stream(
    device: &HomeLayout,
    secret: &str,
    node: &Connection,
    host: &Connection,
    offered: RemoteSessionDelivery,
) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    // Serve only the connector's local source listing. Offers from the former
    // native revision will settle before invoking any native adapter.
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("fixture IPC address");
    cccc_core::fs::write_json(
        &cccc_daemon::DaemonPaths::new(device.clone()).address,
        &json!({"v":1,"transport":"tcp","path":"","host":"127.0.0.1",
            "port":listener.local_addr().expect("port").port(),"pid":std::process::id(),
            "version":env!("CARGO_PKG_VERSION"),"ts":cccc_contracts::utc_now()}),
    )
    .expect("fixture address record");
    let ipc = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.expect("local request");
            let request: DaemonRequest = serde_json::from_str(&line).expect("local request");
            assert_eq!(request.op, "local_session_list");
            stream
                .get_mut()
                .write_all(b"{\"ok\":true,\"result\":{\"sources\":[]}}\n")
                .await
                .expect("local response");
        }
    });
    let daemon = cccc_client::DaemonClient::new(device.clone());
    let session = client_receive::run_session(
        device,
        &daemon,
        secret,
        node,
        DEVICE_SESSION_RUNTIMES.as_slice().into(),
    );
    let traffic = async {
        let request = Request::Deliver {
            delivery: Box::new(offered),
        };
        let frame = serde_json::to_vec(&request).expect("offer frame");
        let mut pending = Vec::new();
        for _ in 0..8 {
            let (mut send, recv) = host.open_bi().await.expect("open delivery stream");
            send.write_all(&frame[..1])
                .await
                .expect("start offer frame");
            pending.push((send, recv));
        }
        let excess = protocol::call(host, &request)
            .await
            .expect("excess stream response");
        assert_eq!(excess["outcome"]["status"], "unavailable");
        for (mut send, mut recv) in pending {
            send.write_all(&frame[1..])
                .await
                .expect("complete offer frame");
            send.finish().expect("finish offer frame");
            let response: Value = protocol::read(&mut recv)
                .await
                .expect("in-flight stream response");
            assert_eq!(response["outcome"]["status"], "unavailable");
        }
    };
    tokio::select! {
        result = session => panic!("overload ended the connector: {result:?}"),
        result = tokio::time::timeout(Duration::from_secs(8), traffic) => {
            result.expect("all streams settle on the same connection");
        }
    }
    ipc.abort();
    assert!(ipc.await.expect_err("fixture is stopped").is_cancelled());
}
