use super::*;
use crate::connect_transport::{PeerClient, tests::send_request};
use cccc_core::{GroupStore, connect_catalog};
#[tokio::test]
async fn pending_direct_peer_recovers_approval_after_expiry() {
    let temp = tempfile::tempdir().expect("temp");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home");
    let ga = GroupStore::new(a.clone())
        .expect("store")
        .create("A", "")
        .expect("group");
    let gb = GroupStore::new(b.clone())
        .expect("store")
        .create("B", "")
        .expect("group");
    let reserve = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("port");
    let address = reserve.local_addr().expect("address").to_string();
    direct::configure(
        &a,
        Some(DirectListener {
            bind: address.clone(),
            address,
        }),
        None,
    )
    .expect("listener");
    let text = direct::invite(&a, &ga.group_id).expect("invite");
    let id = direct::join(&b, &gb.group_id, &text).expect("join");
    let joining = direct::load(&b).expect("store").relations.remove(0);
    direct::hello(
        &a,
        &id,
        &joining.invitation.as_ref().expect("invitation").secret,
        &joining.local,
        &joining.local.public_key,
    )
    .expect("request received");
    direct::set_state(&a, &ga.group_id, &id, true).expect("approve while peer is offline");
    for home in [&a, &b] {
        direct::update(home, |s| {
            s.relations[0].expires_at = "2000-01-01T00:00:00Z".into();
            Ok(())
        })
        .expect("expiry boundary");
    }
    // The unavailable receiver owns its port until the attempted dial ends;
    // do not send the preflight TLS handshake to a newly bound process.
    let closer = tokio::spawn(async move {
        let (stream, _) = reserve.accept().await.expect("preflight connection");
        drop(stream);
        reserve
    });
    assert!(
        dial(
            b.clone(),
            DispatchLocks::default(),
            Channels::default(),
            joining,
            &mut RetryState::default()
        )
        .await
        .is_err()
    );
    let reserve = tokio::time::timeout(Duration::from_secs(5), closer)
        .await
        .expect("preflight deadline")
        .expect("preflight closer");
    drop(reserve);
    assert_eq!(
        direct::load(&b)
            .expect("transport failure retains pending")
            .relations[0]
            .state,
        DirectState::Pending
    );
    let ca = Channels::default();
    let cb = Channels::default();
    let mut services = JoinSet::new();
    services.spawn(run(a.clone(), DispatchLocks::default(), ca.clone()));
    wait(|| {
        cccc_core::fs::read_json::<Value>(&a.root().join("state/connect/direct_status.json"))
            .ok()
            .is_some_and(|s| s["listener"] == true)
    })
    .await;
    services.spawn(run(b.clone(), DispatchLocks::default(), cb.clone()));
    let recovered = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if direct::load(&b).expect("store").relations[0].state == DirectState::Active
                && ca.0.lock().await.contains_key(&id)
                && cb.0.lock().await.contains_key(&id)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await;
    if recovered.is_ok() {
        let peer = InstanceIdentity::load(&b).expect("peer identity").peer_id;
        crate::connect_transport::refresh_catalog_scoped(
            &a,
            &PeerClient {
                http: None,
                direct: ca,
            },
            &peer,
            Some(&id),
        )
        .await
        .expect("recovered channel can exchange an authorized catalog");
    }
    services.abort_all();
    while services.join_next().await.is_some() {}
    assert!(
        recovered.is_ok(),
        "receiver approval must survive expiry and a lost/offline response"
    );
}
pub(super) async fn wait(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("condition converges");
}

async fn wait_for_direct_listener(home: &HomeLayout) {
    wait(|| {
        cccc_core::fs::read_json::<Value>(&home.root().join("state/connect/direct_status.json"))
            .ok()
            .is_some_and(|status| status["listener"] == true)
    })
    .await;
}

fn request(op: &str, args: Value) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("args").clone(),
    }
}
#[tokio::test]
async fn two_homes_pair_and_exchange_files_replies_reconnect_and_revoke_without_web_or_account() {
    let temp = tempfile::tempdir().expect("temp");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home");
    let sa = GroupStore::new(a.clone()).expect("store");
    let sb = GroupStore::new(b.clone()).expect("store");
    let ga = sa.create("A", "").expect("group");
    let mut gb = sb.create("B", "").expect("group");
    cccc_core::actors::add(&mut gb, cccc_contracts::Actor::new("worker")).expect("actor");
    sb.save(&gb).expect("save");
    let unused = sb.create("Unshared", "").expect("group");
    let reserve = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let address = reserve.local_addr().expect("address").to_string();
    direct::configure(
        &a,
        Some(DirectListener {
            bind: address.clone(),
            address,
        }),
        None,
    )
    .expect("configure");
    let text = direct::invite(&a, &ga.group_id).expect("invite");
    let id = direct::join(&b, &gb.group_id, &text).expect("join");
    let ka = InstanceIdentity::load(&a).expect("key");
    let kb = InstanceIdentity::load(&b).expect("key");
    assert!(
        !cccc_core::membership::load(&a)
            .expect("membership")
            .logged_in
    );
    assert!(direct::load(&b).expect("store").listener.is_none());
    let ca = Channels::default();
    let cb = Channels::default();
    let la = DispatchLocks::default();
    let lb = DispatchLocks::default();
    let mut services = JoinSet::new();
    drop(reserve);
    services.spawn(run(a.clone(), la.clone(), ca.clone()));
    wait_for_direct_listener(&a).await;
    services.spawn(run(b.clone(), lb.clone(), cb.clone()));
    wait(|| direct::load(&a).expect("store").relations[0].state == DirectState::Pending).await;
    assert!(direct::binding(&a, &kb.peer_id, &id).is_err());
    direct::set_state(&a, &ga.group_id, &id, true).expect("approve");
    wait(|| direct::load(&b).expect("store").relations[0].state == DirectState::Active).await;
    let client_a = PeerClient {
        http: None,
        direct: ca.clone(),
    };
    let client_b = PeerClient {
        http: None,
        direct: cb.clone(),
    };
    crate::connect_transport::refresh_catalog_scoped(&a, &client_a, &kb.peer_id, Some(&id))
        .await
        .expect("catalog");
    let catalog = connect_catalog::load_scoped(&a, &kb.peer_id, Some(&id))
        .expect("cache")
        .expect("catalog");
    assert_eq!(catalog.groups.len(), 1);
    assert_eq!(catalog.groups[0].group_id, gb.group_id);
    assert_eq!(
        catalog.remote_client_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert!(
        !crate::dispatch::dispatch(
            &a,
            &send_request(
                &ga.group_id,
                &unused.group_id,
                &kb.peer_id,
                json!(["worker"]),
                "not-shared"
            )
        )
        .ok
    );
    let mut send = send_request(
        &ga.group_id,
        &gb.group_id,
        &kb.peer_id,
        json!(["worker"]),
        "direct-question",
    );
    send.args
        .insert("message_mode".into(), json!("request_reply"));
    let bytes = vec![42; 96 * 1024];
    let blob = cccc_core::blobs::store(&a, &ga.group_id, &bytes).expect("blob");
    send.args.insert(
        "attachments".into(),
        json!([{"path":blob.path,"name":"bytes.bin","mime_type":"application/octet-stream"}]),
    );
    let sent = crate::dispatch::dispatch(&a, &send);
    assert!(sent.ok, "{sent:?}");
    let delivery = sent.result["delivery_id"].as_str().expect("id");
    let mut interrupted = cccc_core::connect_delivery::load(&a, &kb.peer_id, delivery)
        .expect("outbox")
        .expect("pending");
    crate::connect_transport::delivery::process(&a, &client_a, &la, &kb.peer_id, delivery)
        .await
        .expect("deliver");
    let events =
        cccc_core::ledger::read_all(&sb.ledger_path(&gb.group_id).expect("path")).expect("ledger");
    let received = events
        .iter()
        .find(|e| e.kind == "chat.message")
        .expect("message");
    let blob = received.data["attachments"][0]["path"]
        .as_str()
        .expect("blob");
    assert_eq!(
        std::fs::read(cccc_core::blobs::resolve(&b, &gb.group_id, blob).expect("path"))
            .expect("bytes"),
        bytes
    );
    let reply = crate::dispatch::dispatch(
        &b,
        &request(
            "reply",
            json!({"group_id":gb.group_id,"by":"worker","reply_to":received.id,"text":"direct reply","client_id":"direct-reply"}),
        ),
    );
    assert!(reply.ok, "{reply:?}");
    // Stop both channel services; durable work and grants survive. The joining side still has no listener.
    services.abort_all();
    while services.join_next().await.is_some() {}
    let ca = Channels::default();
    let cb = Channels::default();
    services.spawn(run(a.clone(), la.clone(), ca.clone()));
    services.spawn(run(b.clone(), lb.clone(), cb.clone()));
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if ca.0.lock().await.contains_key(&id) && cb.0.lock().await.contains_key(&id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("reconnect");
    let client_b = PeerClient {
        direct: cb,
        ..client_b
    };
    crate::connect_transport::delivery::process(
        &b,
        &client_b,
        &lb,
        &ka.peer_id,
        reply.result["delivery_id"].as_str().expect("id"),
    )
    .await
    .expect("reverse delivery");
    let events =
        cccc_core::ledger::read_all(&sa.ledger_path(&ga.group_id).expect("path")).expect("ledger");
    assert!(
        events
            .iter()
            .any(|e| e.data.get("text") == Some(&json!("direct reply")))
    );
    // Simulate loss after remote acceptance but before the local receipt checkpoint.
    interrupted.progress.needs_receipt = true;
    cccc_core::connect_delivery::reserve(&a, &interrupted).expect("recover pending checkpoint");
    let recovered = PeerClient {
        http: client_a.http.clone(),
        direct: ca.clone(),
    };
    crate::connect_transport::delivery::process(&a, &recovered, &la, &kb.peer_id, delivery)
        .await
        .expect("recover receipt");
    let received_again =
        cccc_core::ledger::read_all(&sb.ledger_path(&gb.group_id).expect("path")).expect("ledger");
    assert_eq!(
        received_again
            .iter()
            .filter(|e| e.kind == "chat.message"
                && e.data.get("text") == Some(&json!("durable Connect message")))
            .count(),
        1
    );
    let queued = crate::dispatch::dispatch(
        &a,
        &send_request(
            &ga.group_id,
            &gb.group_id,
            &kb.peer_id,
            json!(["worker"]),
            "queued-before-revoke",
        ),
    );
    assert!(queued.ok, "{queued:?}");
    direct::set_state(&a, &ga.group_id, &id, false).expect("revoke");
    let client_a = PeerClient {
        direct: ca,
        ..client_a
    };
    assert!(
        crate::connect_transport::refresh_catalog_scoped(&a, &client_a, &kb.peer_id, Some(&id))
            .await
            .is_err()
    );
    assert!(
        !crate::dispatch::dispatch(
            &a,
            &send_request(
                &ga.group_id,
                &gb.group_id,
                &kb.peer_id,
                json!(["worker"]),
                "revoked"
            )
        )
        .ok
    );
    crate::connect_transport::delivery::process(
        &a,
        &client_a,
        &la,
        &kb.peer_id,
        queued.result["delivery_id"].as_str().expect("id"),
    )
    .await
    .expect("retire revoked pending work");
    assert!(
        cccc_core::connect_delivery::pending_ids(&a)
            .expect("pending")
            .is_empty()
    );
    services.abort_all();
}
#[tokio::test]
async fn malformed_or_oversized_frames_are_rejected_before_payload_allocation() {
    use tokio::io::AsyncWriteExt;
    let (mut writer, mut reader) = tokio::io::duplex(64);
    writer
        .write_u32((MAX_FRAME + 1) as u32)
        .await
        .expect("header");
    assert!(read::<Frame>(&mut reader, MAX_FRAME).await.is_err());
    writer.write_u32(1).await.expect("header");
    writer.write_all(b"{").await.expect("payload");
    assert!(read::<Frame>(&mut reader, MAX_FRAME).await.is_err());
}

#[tokio::test]
async fn standalone_background_catalog_and_outbox_need_no_account_snapshot() {
    let temp = tempfile::tempdir().expect("temp");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home");
    let sa = GroupStore::new(a.clone()).expect("store");
    let sb = GroupStore::new(b.clone()).expect("store");
    let ga = sa.create("A", "").expect("group");
    let mut gb = sb.create("B", "").expect("group");
    cccc_core::actors::add(&mut gb, cccc_contracts::Actor::new("worker")).expect("actor");
    sb.save(&gb).expect("save");
    let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let address = socket.local_addr().expect("address").to_string();
    direct::configure(
        &a,
        Some(DirectListener {
            bind: address.clone(),
            address,
        }),
        Some("Receiving office"),
    )
    .expect("listener");
    let invitation = direct::invite(&a, &ga.group_id).expect("invitation");
    let id = direct::join(&b, &gb.group_id, &invitation).expect("join");
    let mut tasks = JoinSet::new();
    drop(socket);
    tasks.spawn(crate::connect_transport::run(
        a.clone(),
        DispatchLocks::default(),
    ));
    wait_for_direct_listener(&a).await;
    tasks.spawn(crate::connect_transport::run(
        b.clone(),
        DispatchLocks::default(),
    ));
    wait(|| direct::load(&a).expect("store").relations[0].state == DirectState::Pending).await;
    direct::set_state(&a, &ga.group_id, &id, true).expect("approve");
    let peer = InstanceIdentity::load(&b).expect("key").peer_id;
    wait(|| {
        connect_catalog::load_scoped(&a, &peer, Some(&id))
            .expect("catalog")
            .is_some()
    })
    .await;
    // A damaged optional account cache must not disable standalone discovery.
    std::fs::create_dir_all(a.root().join("secrets")).expect("secrets");
    std::fs::write(
        a.root().join("secrets/connect.json"),
        b"invalid account cache",
    )
    .expect("fixture");
    let discover = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({"group_id":ga.group_id,"by":"user"}),
        ),
    );
    assert!(discover.ok);
    assert_eq!(discover.result["external_groups"][0]["transport"], "direct");
    let accepted = crate::dispatch::dispatch(
        &a,
        &send_request(
            &ga.group_id,
            &gb.group_id,
            &peer,
            json!(["worker"]),
            "automatic-direct-delivery",
        ),
    );
    assert!(accepted.ok, "{accepted:?}");
    wait(|| {
        cccc_core::ledger::read_all(&sb.ledger_path(&gb.group_id).expect("path"))
            .expect("events")
            .iter()
            .any(|e| e.kind == "chat.message")
    })
    .await;
    wait(|| {
        cccc_core::connect_delivery::pending_ids(&a)
            .expect("outbox")
            .is_empty()
    })
    .await;
    tasks.abort_all();
}

#[tokio::test]
async fn pending_direct_peer_reconciles_expired_removed_and_deleted_receiver_grants() {
    for decision in ["expired", "removed", "deleted_group"] {
        let temp = tempfile::tempdir().expect("temp");
        let a = HomeLayout::from_path(temp.path().join("a")).expect("home");
        let b = HomeLayout::from_path(temp.path().join("b")).expect("home");
        let sa = GroupStore::new(a.clone()).expect("store");
        let ga = sa.create("A", "").expect("group");
        let gb = GroupStore::new(b.clone())
            .expect("store")
            .create("B", "")
            .expect("group");
        let reserve = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
        let address = reserve.local_addr().expect("address").to_string();
        drop(reserve);
        direct::configure(
            &a,
            Some(DirectListener {
                bind: address.clone(),
                address,
            }),
            None,
        )
        .expect("listener");
        let text = direct::invite(&a, &ga.group_id).expect("invite");
        let id = direct::join(&b, &gb.group_id, &text).expect("join");
        for home in [&a, &b] {
            direct::update(home, |s| {
                s.relations[0].expires_at = "2000-01-01T00:00:00Z".into();
                Ok(())
            })
            .expect("deadline passed");
        }
        match decision {
            "removed" => direct::remove(&a, &ga.group_id, &id).expect("remove expired invitation"),
            "deleted_group" => {
                sa.delete(&ga.group_id).expect("delete receiver Group");
            }
            _ => {}
        }
        let expected = if decision == "expired" {
            DirectState::Expired
        } else {
            DirectState::Revoked
        };
        let mut services = JoinSet::new();
        let ca = Channels::default();
        let cb = Channels::default();
        services.spawn(run(a.clone(), DispatchLocks::default(), ca.clone()));
        wait(|| {
            cccc_core::fs::read_json::<Value>(&a.root().join("state/connect/direct_status.json"))
                .ok()
                .is_some_and(|s| s["listener"] == true)
        })
        .await;
        services.spawn(run(b.clone(), DispatchLocks::default(), cb.clone()));
        wait(|| direct::load(&b).expect("store").relations[0].state == expected).await;
        assert!(ca.0.lock().await.is_empty());
        assert!(cb.0.lock().await.is_empty());
        assert!(
            direct::set_state(&a, &ga.group_id, &id, true).is_err(),
            "no new approval past expiry or retirement"
        );
        direct::remove(&b, &gb.group_id, &id).expect("remove confirmed closed record");
        assert!(
            direct::join(&b, &gb.group_id, &text).is_err(),
            "retired ID cannot be replayed"
        );
        services.abort_all();
        while services.join_next().await.is_some() {}
    }
}

#[test]
fn connect_catalog_page_client_version_is_wire_compatible_with_older_peers() {
    use cccc_contracts::connect::{ConnectCatalogPage, ConnectGroup};
    #[derive(serde::Deserialize)]
    struct LegacyCatalogPage {
        groups: Vec<ConnectGroup>,
        next: Option<String>,
    }

    // Newer peer response -> older peer deserialization ignores client_version.
    let newer = json!({
        "groups": [{"group_id": "g_1", "title": "One", "actors": []}],
        "next": null,
        "client_version": "0.4.63"
    });
    let legacy: LegacyCatalogPage =
        serde_json::from_value(newer).expect("older peer ignores additive client_version");
    assert_eq!(legacy.groups.len(), 1);
    assert!(legacy.next.is_none());

    // Older peer response (no client_version) -> newer peer falls back to None.
    let older = json!({
        "groups": [{"group_id": "g_1", "title": "One", "actors": []}],
        "next": null
    });
    let parsed: ConnectCatalogPage =
        serde_json::from_value(older).expect("newer peer tolerates missing client_version");
    assert!(parsed.client_version.is_none());
}

#[tokio::test]
async fn direct_reconnect_refreshes_live_version_and_channel_telemetry_despite_stale_pairing_versions()
 {
    let temp = tempfile::tempdir().expect("temp");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home a");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home b");
    let ga = GroupStore::new(a.clone())
        .expect("store a")
        .create("A", "")
        .expect("group a");
    let gb = GroupStore::new(b.clone())
        .expect("store b")
        .create("B", "")
        .expect("group b");
    let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let address = socket.local_addr().expect("address").to_string();
    direct::configure(
        &a,
        Some(DirectListener {
            bind: address.clone(),
            address,
        }),
        Some("Host"),
    )
    .expect("listener");
    let text = direct::invite(&a, &ga.group_id).expect("invite");
    let id = direct::join(&b, &gb.group_id, &text).expect("join");
    let joining = direct::load(&b).expect("store b").relations.remove(0);
    direct::hello(
        &a,
        &id,
        &joining.invitation.as_ref().expect("inv").secret,
        &joining.local,
        &joining.local.public_key,
    )
    .expect("hello");
    direct::set_state(&a, &ga.group_id, &id, true).expect("approve");
    direct::update(&b, |store| {
        store.relations[0].state = DirectState::Active;
        Ok(())
    })
    .expect("activate guest");
    // Freeze both sides with old pairing-time client_version + past v1 invitation deadline.
    for home in [&a, &b] {
        direct::update(home, |store| {
            let rel = &mut store.relations[0];
            rel.local.client_version = "0.4.45".into();
            rel.remote.as_mut().expect("remote").client_version = "0.4.50".into();
            rel.expires_at = "2000-01-01T00:00:00Z".into();
            Ok(())
        })
        .expect("freeze old versions");
    }
    let ka = InstanceIdentity::load(&a).expect("key a").peer_id;
    let kb = InstanceIdentity::load(&b).expect("key b").peer_id;
    let ca = Channels::default();
    let cb = Channels::default();
    let mut services = JoinSet::new();
    drop(socket);
    services.spawn(run(a.clone(), DispatchLocks::default(), ca.clone()));
    wait_for_direct_listener(&a).await;
    services.spawn(run(b.clone(), DispatchLocks::default(), cb.clone()));
    wait(|| {
        ca.0.try_lock().is_ok_and(|all| all.contains_key(&id))
            && cb.0.try_lock().is_ok_and(|all| all.contains_key(&id))
    })
    .await;
    crate::connect_transport::refresh_catalog_scoped(
        &a,
        &PeerClient {
            http: None,
            direct: ca.clone(),
        },
        &kb,
        Some(&id),
    )
    .await
    .expect("host refreshes guest catalog");
    crate::connect_transport::refresh_catalog_scoped(
        &b,
        &PeerClient {
            http: None,
            direct: cb.clone(),
        },
        &ka,
        Some(&id),
    )
    .await
    .expect("guest refreshes host catalog");
    // Wait for both sides' 2s runtime telemetry tick to persist channels[id].last_exchange_ok_at.
    for home in [&a, &b] {
        wait(|| {
            cccc_core::fs::read_json::<Value>(&home.root().join("state/connect/direct_status.json"))
                .ok()
                .and_then(|s| {
                    s["channels"][&id]["last_exchange_ok_at"]
                        .as_str()
                        .map(|_| ())
                })
                .is_some()
        })
        .await;
    }
    for (home, group_id) in [(&a, &ga.group_id), (&b, &gb.group_id)] {
        let status = crate::dispatch::dispatch(
            home,
            &request(
                "connect_direct_status",
                json!({"group_id": group_id, "by": "user"}),
            ),
        );
        assert!(status.ok, "{status:?}");
        let rel = &status.result["relations"][0];
        assert_eq!(rel["expired"], false);
        assert_eq!(rel["invitation_expired"], true);
        assert_eq!(rel["online"], true);
        assert_eq!(rel["health_state"], "online");
        assert_eq!(rel["local"]["client_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(rel["local"]["paired_client_version"], "0.4.45");
        assert_eq!(rel["remote"]["client_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(rel["remote"]["live_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(rel["remote"]["paired_client_version"], "0.4.50");
        assert!(rel["health"]["connected_at"].is_string());
        assert!(rel["health"]["last_rx_at"].is_string());
        assert!(rel["health"]["last_exchange_ok_at"].is_string());
    }
    services.abort_all();
    while services.join_next().await.is_some() {}
}

#[tokio::test]
async fn accept_records_errors_only_for_authenticated_relations_not_spoofed_peers() {
    let temp = tempfile::tempdir().expect("temp");
    let host = HomeLayout::from_path(temp.path().join("host")).expect("host");
    let guest = HomeLayout::from_path(temp.path().join("guest")).expect("guest");
    let rogue = HomeLayout::from_path(temp.path().join("rogue")).expect("rogue");
    let gh = GroupStore::new(host.clone())
        .expect("store")
        .create("Host", "")
        .expect("group");
    let gg = GroupStore::new(guest.clone())
        .expect("store")
        .create("Guest", "")
        .expect("group");
    let gr = GroupStore::new(rogue.clone())
        .expect("store")
        .create("Rogue", "")
        .expect("group");
    let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let address = socket.local_addr().expect("address").to_string();
    direct::configure(
        &host,
        Some(DirectListener {
            bind: address.clone(),
            address: address.clone(),
        }),
        None,
    )
    .expect("listener");
    let text = direct::invite(&host, &gh.group_id).expect("invite");
    let id = direct::join(&guest, &gg.group_id, &text).expect("join");
    let mut guest_rel = direct::load(&guest).expect("store").relations.remove(0);
    direct::hello(
        &host,
        &id,
        &guest_rel.invitation.as_ref().expect("inv").secret,
        &guest_rel.local,
        &guest_rel.local.public_key,
    )
    .expect("bind guest");
    direct::set_state(&host, &gh.group_id, &id, true).expect("approve");

    let mut services = JoinSet::new();
    drop(socket);
    services.spawn(run(
        host.clone(),
        DispatchLocks::default(),
        Channels::default(),
    ));
    wait_for_direct_listener(&host).await;

    // A rogue TLS identity trying to use the known relation ID must NOT pollute host errors[id].
    let rogue_local = direct::endpoint(&rogue, &gr.group_id).expect("rogue endpoint");
    let mut spoofed_rel = guest_rel.clone();
    spoofed_rel.local = rogue_local;
    let _ = handshake::dial(
        rogue.clone(),
        DispatchLocks::default(),
        Channels::default(),
        spoofed_rel,
        &mut RetryState::default(),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(2200)).await;
    let status =
        cccc_core::fs::read_json::<Value>(&host.root().join("state/connect/direct_status.json"))
            .expect("status");
    assert!(
        status["errors"].get(&id).is_none(),
        "unauthenticated peer must not spoof errors[id]: {status}"
    );

    // An authenticated peer presenting a mismatched secret DOES record host-side accept error.
    guest_rel.invitation.as_mut().expect("inv").secret = "0".repeat(64);
    let _ = handshake::dial(
        guest.clone(),
        DispatchLocks::default(),
        Channels::default(),
        guest_rel,
        &mut RetryState::default(),
    )
    .await;
    wait(|| {
        cccc_core::fs::read_json::<Value>(&host.root().join("state/connect/direct_status.json"))
            .ok()
            .and_then(|s| s["errors"][&id].as_str().map(|_| ()))
            .is_some()
    })
    .await;

    // A locally initiated relation on the same listening host with a real dial error
    // must NOT have its error cleared by an unrelated inbound connection using that ID.
    let unreachable_port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("reserve dead port")
        .local_addr()
        .expect("addr");
    direct::configure(
        &guest,
        Some(DirectListener {
            bind: unreachable_port.to_string(),
            address: unreachable_port.to_string(),
        }),
        None,
    )
    .expect("guest dead listener");
    let gg2 = GroupStore::new(guest.clone())
        .expect("store")
        .create("Guest 2", "")
        .expect("group 2");
    let outbound_invite = direct::invite(&guest, &gg2.group_id).expect("outbound invite");
    let outbound_id = direct::join(&host, &gh.group_id, &outbound_invite).expect("host joins");
    wait(|| {
        cccc_core::fs::read_json::<Value>(&host.root().join("state/connect/direct_status.json"))
            .ok()
            .and_then(|s| s["errors"][&outbound_id].as_str().map(|_| ()))
            .is_some()
    })
    .await;
    let host_addr = direct::load(&host)
        .expect("store")
        .listener
        .expect("listener")
        .address;
    let mut rogue_probe = direct::load(&host)
        .expect("store")
        .relations
        .into_iter()
        .find(|r| r.id == outbound_id)
        .expect("outbound relation");
    rogue_probe.local = direct::endpoint(&rogue, &gr.group_id).expect("rogue endpoint");
    let probe_inv = rogue_probe.invitation.as_mut().expect("invitation");
    probe_inv.address = host_addr;
    probe_inv.host = direct::endpoint(&host, &gh.group_id).expect("host endpoint");
    let _ = handshake::dial(
        rogue.clone(),
        DispatchLocks::default(),
        Channels::default(),
        rogue_probe,
        &mut RetryState::default(),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(2200)).await;
    let after_probe =
        cccc_core::fs::read_json::<Value>(&host.root().join("state/connect/direct_status.json"))
            .expect("status");
    assert!(
        after_probe["errors"][&outbound_id].is_string(),
        "unrelated inbound Revoked reply must not clear locally-initiated dial error: {after_probe}"
    );
    services.abort_all();
    while services.join_next().await.is_some() {}
}

#[tokio::test]
async fn cancellation_next_attempt_after_waiting_clears_consumed_deadline_while_in_flight() {
    let temp = tempfile::tempdir().expect("temp");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home a");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home b");
    let sa = GroupStore::new(a.clone()).expect("store a");
    let sb = GroupStore::new(b.clone()).expect("store b");
    let ga = sa.create("A", "").expect("group a");
    let mut gb = sb.create("B", "").expect("group b");
    cccc_core::actors::add(&mut gb, cccc_contracts::Actor::new("worker")).expect("actor");
    sb.save(&gb).expect("save");
    direct::configure(
        &a,
        Some(DirectListener {
            bind: "127.0.0.1:8847".into(),
            address: "127.0.0.1:8847".into(),
        }),
        None,
    )
    .expect("listener");
    let text = direct::invite(&a, &ga.group_id).expect("invite");
    let id = direct::join(&b, &gb.group_id, &text).expect("join");
    let joining = direct::load(&b).expect("store b").relations.remove(0);
    direct::hello(
        &a,
        &id,
        &joining.invitation.as_ref().expect("inv").secret,
        &joining.local,
        &joining.local.public_key,
    )
    .expect("hello");
    direct::set_state(&a, &ga.group_id, &id, true).expect("approve");
    let peer = joining.local.instance_id.clone();

    let now = chrono::Utc::now();
    let cancel_id = uuid::Uuid::new_v4().to_string();
    let cancel_source_id = uuid::Uuid::new_v4().to_string();
    let orig_delivery_id = uuid::Uuid::new_v4().to_string();
    let orig_source_id = uuid::Uuid::new_v4().to_string();
    let cancel_work = cccc_contracts::connect_message::ConnectCancellation {
        connection_id: Some(id.clone()),
        delivery_id: cancel_id.clone(),
        account_origin: String::new(),
        account_id: String::new(),
        source: cccc_contracts::connect_message::ConnectGroupAddress {
            instance_id: InstanceIdentity::load(&a).expect("key a").peer_id,
            device_id: String::new(),
            group_id: ga.group_id.clone(),
            title: ga.title.clone(),
        },
        sender: cccc_contracts::connect::ConnectActor {
            id: "user".into(),
            title: "User".into(),
            generation: String::new(),
            enabled: true,
            role: None,
        },
        source_event_id: cancel_source_id.clone(),
        target: cccc_contracts::connect_message::ConnectGroupAddress {
            instance_id: peer.clone(),
            device_id: String::new(),
            group_id: gb.group_id.clone(),
            title: gb.title.clone(),
        },
        original_delivery_id: orig_delivery_id,
        original_message_sha256: "a".repeat(64),
        original_source_event_id: orig_source_id,
        original_deliver_before: (now + chrono::Duration::seconds(900)).to_rfc3339(),
        created_at: now.to_rfc3339(),
        deliver_before: (now + chrono::Duration::seconds(900)).to_rfc3339(),
    };
    let mut cancel_event = cccc_contracts::Event::new("chat.reply_request.cancelled", &ga.group_id);
    cancel_event.id = cancel_source_id;
    cancel_event.by = "user".into();
    // Simulate a cancellation that previously failed once, then entered `connect_original_pending`
    // waiting (`needs_receipt = false`) whose waiting deadline just elapsed.
    let cancel_entry = cccc_contracts::connect_message::ConnectOutboxEntry {
        work: cccc_contracts::connect_message::ConnectWork::Cancel(Box::new(cancel_work)),
        source_event: cancel_event,
        progress: cccc_contracts::connect_message::ConnectDeliveryProgress {
            source_projected: true,
            attempts: 1,
            needs_receipt: false,
            next_attempt_at: Some((now - chrono::Duration::seconds(1)).to_rfc3339()),
            last_error: Some("earlier cancel timeout".into()),
        },
    };
    cccc_core::connect_delivery::reserve(&a, &cancel_entry).expect("reserve cancel");

    // Hold the direct channel request open without replying so we can inspect the exact
    // in-flight checkpoint persisted before any response returns.
    let channels = Channels::default();
    let (tx, mut rx) = mpsc::channel::<Job>(4);
    channels.0.lock().await.insert(id.clone(), tx);
    let client = PeerClient {
        http: None,
        direct: channels,
    };
    let locks = DispatchLocks::default();
    let home_bg = a.clone();
    let peer_bg = peer.clone();
    let cancel_id_bg = cancel_id.clone();
    let inflight = tokio::spawn(async move {
        let _ = crate::connect_transport::delivery::process(
            &home_bg,
            &client,
            &locks,
            &peer_bg,
            &cancel_id_bg,
        )
        .await;
    });
    let (_req, _reply_guard) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("request dispatched")
        .expect("job");

    let persisted = cccc_core::connect_delivery::load(&a, &peer, &cancel_id)
        .expect("load")
        .expect("still in outbox while in flight");
    assert!(persisted.progress.needs_receipt);
    assert!(
        persisted.progress.next_attempt_at.is_none(),
        "in-flight cancellation must clear consumed waiting deadline"
    );
    assert_eq!(
        persisted.progress.last_error.as_deref(),
        Some("earlier cancel timeout")
    );
    let status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    assert!(status.ok, "{status:?}");
    let rel = &status.result["relations"][0];
    assert_eq!(
        rel["health"]["last_delivery_error"],
        "earlier cancel timeout"
    );
    assert!(
        rel["health"]["last_delivery_error_at"].is_null(),
        "in-flight retry after normal waiting must not fabricate a failure timestamp: {rel}"
    );
    inflight.abort();
    let _ = inflight.await;
}
