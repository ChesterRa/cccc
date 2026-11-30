use super::*;
#[test]
fn direct_group_delete_and_reset_retire_grants_and_release_quota() {
    for operation in ["group_delete", "group_reset"] {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let old = store.create("Old", "").expect("old group");
        let retained = store.create("Retained", "").expect("retained group");
        direct::configure(
            &home,
            Some(DirectListener {
                bind: "127.0.0.1:8847".into(),
                address: "127.0.0.1:8847".into(),
            }),
            None,
        )
        .expect("listener");
        direct::invite(&home, &retained.group_id).expect("retained invitation");
        for _ in 0..63 {
            direct::invite(&home, &old.group_id).expect("old invitation");
        }
        assert!(
            direct::invite(&home, &retained.group_id).is_err(),
            "fixture fills the quota"
        );
        let old_ids = direct::load(&home)
            .expect("store")
            .relations
            .into_iter()
            .filter(|r| r.local.group_id == old.group_id)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        let cache = home
            .root()
            .join("state/connect/catalog")
            .join(format!("{}.json", old_ids[0]));
        cccc_core::fs::write_json(&cache, &json!({"groups":[]})).expect("disposable catalog");
        let result = crate::dispatch::dispatch(
            &home,
            &request(
                operation,
                json!({"group_id":old.group_id,"confirm":old.group_id,"by":"user"}),
            ),
        );
        assert!(result.ok, "Group lifecycle operation succeeds");
        let direct = direct::load(&home).expect("remaining records");
        assert_eq!(
            direct.relations.len(),
            1,
            "deleted Group must not consume the quota"
        );
        assert!(old_ids.iter().all(|id| direct.retired.contains(id)));
        assert!(!cache.exists());
        direct::invite(&home, &retained.group_id).expect("quota released");
    }
}

#[test]
fn direct_admin_can_clean_preexisting_orphans_but_cannot_create_or_approve_them() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let old = store.create("Old", "").expect("old group");
    let other = store.create("Other", "").expect("other group");
    direct::configure(
        &home,
        Some(DirectListener {
            bind: "127.0.0.1:8847".into(),
            address: "127.0.0.1:8847".into(),
        }),
        None,
    )
    .expect("listener");
    direct::invite(&home, &old.group_id).expect("invite");
    let id = direct::load(&home).expect("store").relations[0].id.clone();
    // Simulate a crash after the Group disappeared but before grant retirement.
    std::fs::remove_dir_all(store.group_dir(&old.group_id).expect("dir")).expect("missing Group");
    let invoke = |op, group: &str, by| {
        crate::dispatch::dispatch(
            &home,
            &request(op, json!({"group_id":group,"id":id,"by":by})),
        )
    };
    assert!(!invoke("connect_direct_status", &old.group_id, "worker").ok);
    let status = invoke("connect_direct_status", &old.group_id, "user");
    assert!(status.ok);
    assert_eq!(status.result["relations"][0]["current"], false);
    for op in [
        "connect_direct_invite",
        "connect_direct_join",
        "connect_direct_approve",
    ] {
        assert!(!invoke(op, &old.group_id, "user").ok);
    }
    assert!(!invoke("connect_direct_revoke", &other.group_id, "user").ok);
    assert!(invoke("connect_direct_revoke", &old.group_id, "user").ok);
    assert!(invoke("connect_direct_remove", &old.group_id, "user").ok);
    let store = direct::load(&home).expect("retired store");
    assert!(store.relations.is_empty());
    assert!(store.retired.contains(&id));
}
fn request(op: &str, args: Value) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("args").clone(),
    }
}
#[test]
fn direct_management_is_user_only_and_polling_does_not_initialize_runtime() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let group = cccc_core::GroupStore::new(home.clone())
        .expect("store")
        .create("Local", "")
        .expect("group");
    let get = request(
        "connect_direct_status",
        json!({"group_id":group.group_id,"by":"user"}),
    );
    let status = crate::dispatch::dispatch(&home, &get);
    assert!(status.ok);
    assert!(status.result["listener"].is_null());
    let addresses = status.result["addresses"]
        .as_array()
        .expect("local address suggestions");
    for address in addresses {
        let advertised: std::net::SocketAddr = address["address"]
            .as_str()
            .expect("address string")
            .parse()
            .expect("socket address");
        let bind: std::net::SocketAddr = address["bind"]
            .as_str()
            .expect("bind string")
            .parse()
            .expect("socket address");
        assert!(!advertised.ip().is_unspecified());
        assert!(!advertised.ip().is_loopback());
        assert_eq!(advertised.is_ipv4(), bind.is_ipv4());
        assert_eq!(advertised.port(), bind.port());
        assert!(address["interface"].is_string());
    }
    assert!(!home.root().join("direct_connections.json").exists());
    assert!(!home.root().join("group_bridge_identity_key.yaml").exists());
    for op in [
        "connect_direct_status",
        "connect_direct_configure",
        "connect_direct_invite",
        "connect_direct_join",
        "connect_direct_approve",
        "connect_direct_revoke",
        "connect_direct_remove",
    ] {
        let response = crate::dispatch::dispatch(
            &home,
            &request(op, json!({"group_id":group.group_id,"by":"worker"})),
        );
        assert!(!response.ok);
        assert_eq!(response.error.expect("denied").code, "permission_denied");
    }
    direct::configure(
        &home,
        Some(DirectListener {
            bind: "127.0.0.1:8847".into(),
            address: "127.0.0.1:8847".into(),
        }),
        Some("Office"),
    )
    .expect("configure");
    direct::invite(&home, &group.group_id).expect("invite");
    cccc_core::fs::write_json(
        &home.root().join("state/connect/direct_status.json"),
        &json!({
            "bind":"127.0.0.1:9911", "listener":true, "error":"Stale bind error",
            "checked_at":cccc_contracts::utc_now(),
        }),
    )
    .expect("stale runtime status");
    let status = crate::dispatch::dispatch(&home, &get);
    assert_eq!(status.result["runtime"]["listener"], false);
    assert!(status.result["runtime"]["error"].is_null());
    let json = serde_json::to_string(&status).expect("json");
    assert!(!json.contains("secret"));
    assert!(!json.contains("cccc-direct:"));
    assert_eq!(status.result["relations"][0]["online"], false);
    assert!(
        status.result["relations"][0]["expires_at"]
            .as_str()
            .is_some_and(direct::unexpired)
    );
    direct::configure(&home, None, None).expect("stop");
    assert_eq!(direct::load(&home).expect("store").display_name, "Office");
}

#[test]
fn direct_status_and_connect_catalog_distinguish_invitation_expiry_live_versions_and_degraded_health()
 {
    let temp = tempfile::tempdir().expect("home");
    let a = HomeLayout::from_path(temp.path().join("a")).expect("home a");
    let b = HomeLayout::from_path(temp.path().join("b")).expect("home b");
    let sa = cccc_core::GroupStore::new(a.clone()).expect("store a");
    let sb = cccc_core::GroupStore::new(b.clone()).expect("store b");
    let ga = sa.create("Alpha", "").expect("group a");
    let gb = sb.create("Beta", "").expect("group b");
    direct::configure(
        &a,
        Some(DirectListener {
            bind: "127.0.0.1:8847".into(),
            address: "127.0.0.1:8847".into(),
        }),
        Some("Host"),
    )
    .expect("configure");
    let invitation = direct::invite(&a, &ga.group_id).expect("invite");
    let id = direct::join(&b, &gb.group_id, &invitation).expect("join");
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
    // Simulate a legacy v1 pairing created on old versions whose 30m invitation deadline passed.
    direct::update(&a, |store| {
        let rel = &mut store.relations[0];
        rel.local.client_version = "0.4.45".into();
        rel.remote.as_mut().expect("remote").client_version = "0.4.50".into();
        rel.expires_at = "2000-01-01T00:00:00Z".into();
        Ok(())
    })
    .expect("age pairing");
    // Add an unapproved expired invitation on host and an unapproved expired pending join on guest.
    let expired_invite = direct::invite(&a, &ga.group_id).expect("second invite");
    let expired_id = direct::load(&a)
        .expect("store")
        .relations
        .last()
        .expect("second")
        .id
        .clone();
    direct::update(&a, |store| {
        store
            .relations
            .iter_mut()
            .find(|r| r.id == expired_id)
            .expect("expired invite")
            .expires_at = "2000-01-01T00:00:00Z".into();
        Ok(())
    })
    .expect("expire unapproved invite");
    let gb2 = sb.create("Beta 2", "").expect("group b2");
    let pending_id = direct::join(&b, &gb2.group_id, &expired_invite).expect("join second");
    direct::update(&b, |store| {
        store
            .relations
            .iter_mut()
            .find(|r| r.id == pending_id)
            .expect("pending")
            .expires_at = "2000-01-01T00:00:00Z".into();
        Ok(())
    })
    .expect("expire pending join");

    let now = cccc_contracts::utc_now();
    cccc_core::fs::write_json(
        &a.root().join("state/connect/direct_status.json"),
        &json!({
            "checked_at": now,
            "listener": true,
            "bind": "127.0.0.1:8847",
            "error": null,
            "online": [id],
            "errors": {},
            "channels": {
                id.clone(): {
                    "connected_at": now,
                    "last_rx_at": now,
                    "last_tx_at": now,
                    "last_exchange_ok_at": now
                }
            }
        }),
    )
    .expect("runtime");

    let status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    assert!(status.ok, "{status:?}");
    let active = status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    // Approved v1 grant is NOT expired even though its invitation deadline passed.
    assert_eq!(active["state"], "active");
    assert_eq!(active["expired"], false);
    assert_eq!(active["invitation_expired"], true);
    assert_eq!(active["invitation_expires_at"], "2000-01-01T00:00:00Z");
    assert_eq!(active["online"], true);
    assert_eq!(active["health_state"], "online");
    assert_eq!(active["local"]["client_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(active["local"]["live_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(active["local"]["paired_client_version"], "0.4.45");
    // Old peer without catalog live version falls back gracefully to pairing snapshot.
    assert_eq!(active["remote"]["client_version"], "0.4.50");
    assert!(active["remote"]["live_version"].is_null());
    assert_eq!(active["remote"]["paired_client_version"], "0.4.50");

    // Unapproved expired host invitation stays expired=true, health_state=expired.
    let unapproved = status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == expired_id)
        .expect("expired invite");
    assert_eq!(unapproved["expired"], true);
    assert_eq!(unapproved["online"], false);
    assert_eq!(unapproved["health_state"], "expired");

    // Initiated pending join past deadline stays expired=true, health_state=checking_approval.
    let guest_status = crate::dispatch::dispatch(
        &b,
        &request(
            "connect_direct_status",
            json!({"group_id": gb2.group_id, "by": "user"}),
        ),
    );
    let pending_row = &guest_status.result["relations"][0];
    assert_eq!(pending_row["expired"], true);
    assert_eq!(pending_row["health_state"], "checking_approval");
    assert_eq!(pending_row["online"], false);

    // Save a fresh catalog with signed remote live_version and inject a channel exchange error.
    let remote_id = joining.local.instance_id.clone();
    cccc_core::connect_catalog::save(
        &a,
        &cccc_core::connect_catalog::PeerCatalog {
            connection_id: Some(id.clone()),
            account_origin: String::new(),
            account_id: String::new(),
            local_device_id: String::new(),
            remote_instance_id: remote_id.clone(),
            remote_device_id: String::new(),
            remote_origin: String::new(),
            remote_client_version: Some("0.4.63".into()),
            checked_at: now.clone(),
            groups: vec![cccc_contracts::connect::ConnectGroup {
                group_id: gb.group_id.clone(),
                title: "Beta".into(),
                actors: vec![],
            }],
        },
    )
    .expect("save catalog");
    cccc_core::fs::write_json(
        &a.root().join("state/connect/direct_status.json"),
        &json!({
            "checked_at": now,
            "listener": true,
            "bind": "127.0.0.1:8847",
            "error": null,
            "online": [id],
            "errors": {},
            "channels": {
                id.clone(): {
                    "connected_at": now,
                    "last_rx_at": now,
                    "last_tx_at": now,
                    "last_exchange_error": "Direct request timed out",
                    "last_exchange_error_at": now
                }
            }
        }),
    )
    .expect("degraded runtime");

    let degraded_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = degraded_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert_eq!(active["online"], true);
    assert!(active["error"].is_null(), "Web UI online error compat");
    assert_eq!(active["health_state"], "degraded");
    assert_eq!(
        active["health"]["last_exchange_error"],
        "Direct request timed out"
    );
    assert_eq!(active["remote"]["client_version"], "0.4.63");
    assert_eq!(active["remote"]["live_version"], "0.4.63");
    assert_eq!(active["remote"]["paired_client_version"], "0.4.50");
    assert_eq!(active["remote"]["version_observed_at"], now);

    // cccc_connect() and cccc_connect(instance_id, target_group_id) expose live version & health.
    let list = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    assert!(list.ok, "{list:?}");
    let row = &list.result["external_groups"][0];
    assert_eq!(row["transport"], "direct");
    assert_eq!(row["instance"]["client_version"], "0.4.63");
    assert_eq!(row["instance"]["live_version"], "0.4.63");
    assert_eq!(row["instance"]["paired_client_version"], "0.4.50");
    assert_eq!(row["online"], true);
    assert_eq!(row["health"], "degraded");
    assert_eq!(row["last_error"], "Direct request timed out");
    assert_eq!(row["catalog_fresh"], true);

    let scoped = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({
                "group_id": ga.group_id,
                "by": "user",
                "instance_id": remote_id,
                "target_group_id": gb.group_id
            }),
        ),
    );
    assert!(scoped.ok, "{scoped:?}");
    assert_eq!(scoped.result["instance"]["client_version"], "0.4.63");
    assert_eq!(scoped.result["instance"]["live_version"], "0.4.63");
    assert_eq!(scoped.result["connection"]["health"], "degraded");
    assert_eq!(scoped.result["connection"]["expired"], false);
    assert_eq!(scoped.result["connection"]["invitation_expired"], true);
    assert_eq!(
        scoped.result["connection"]["last_error"],
        "Direct request timed out"
    );

    // Online channel with stale heartbeat (>25s without incoming frame) reports degraded.
    let stale_rx = (chrono::Utc::now() - chrono::Duration::seconds(40)).to_rfc3339();
    cccc_core::fs::write_json(
        &a.root().join("state/connect/direct_status.json"),
        &json!({
            "checked_at": now,
            "listener": true,
            "bind": "127.0.0.1:8847",
            "error": null,
            "online": [id],
            "errors": {},
            "channels": {
                id.clone(): {
                    "connected_at": stale_rx,
                    "last_rx_at": stale_rx,
                    "last_tx_at": now
                }
            }
        }),
    )
    .expect("stale heartbeat runtime");
    let stale_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = stale_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert_eq!(active["health_state"], "degraded");
    assert_eq!(active["health"]["heartbeat_stale"], true);
    let stale_connect = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    assert_eq!(
        stale_connect.result["external_groups"][0]["health"],
        "degraded"
    );
    assert_eq!(
        stale_connect.result["external_groups"][0]["last_error"],
        "Direct peer heartbeat is stale"
    );

    // Healthy channel heartbeat + pending outbox delivery with last_error still surfaces degraded.
    cccc_core::fs::write_json(
        &a.root().join("state/connect/direct_status.json"),
        &json!({
            "checked_at": now,
            "listener": true,
            "bind": "127.0.0.1:8847",
            "error": null,
            "online": [id],
            "errors": {},
            "channels": {
                id.clone(): {
                    "connected_at": now,
                    "last_rx_at": now,
                    "last_tx_at": now
                }
            }
        }),
    )
    .expect("fresh heartbeat runtime");
    let sent = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_send",
            json!({
                "group_id": ga.group_id,
                "target_group_id": gb.group_id,
                "instance_id": remote_id,
                "by": "user",
                "text": "stuck delivery",
                "message_mode": "send",
                "to": ["user"],
                "client_id": "stuck-direct-1"
            }),
        ),
    );
    assert!(sent.ok, "{sent:?}");
    let delivery_id = sent.result["delivery_id"].as_str().expect("delivery id");
    let mut queued = cccc_core::connect_delivery::load(&a, &remote_id, delivery_id)
        .expect("load")
        .expect("queued");
    let older_err_at = chrono::Utc::now() - chrono::Duration::seconds(30);
    queued.progress.attempts = 5;
    queued.progress.next_attempt_at =
        Some((older_err_at + chrono::Duration::seconds(60)).to_rfc3339());
    queued.progress.last_error = Some("older backoff error".into());
    cccc_core::connect_delivery::update_progress(&a, &remote_id, delivery_id, queued.progress)
        .expect("update older progress");

    // Second delivery failed MORE recently with a shorter backoff (earlier next_attempt_at).
    let sent2 = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_send",
            json!({
                "group_id": ga.group_id,
                "target_group_id": gb.group_id,
                "instance_id": remote_id,
                "by": "user",
                "text": "newer stuck delivery",
                "message_mode": "send",
                "to": ["user"],
                "client_id": "stuck-direct-2"
            }),
        ),
    );
    assert!(sent2.ok, "{sent2:?}");
    let delivery_id2 = sent2.result["delivery_id"].as_str().expect("delivery id 2");
    let mut queued2 = cccc_core::connect_delivery::load(&a, &remote_id, delivery_id2)
        .expect("load 2")
        .expect("queued 2");
    let newer_err_at = chrono::Utc::now();
    queued2.progress.attempts = 1;
    queued2.progress.next_attempt_at =
        Some((newer_err_at + chrono::Duration::seconds(5)).to_rfc3339());
    queued2.progress.last_error = Some("peer could not confirm delivery".into());
    cccc_core::connect_delivery::update_progress(&a, &remote_id, delivery_id2, queued2.progress)
        .expect("update newer progress");

    // A cancellation that failed earlier and then entered normal `connect_original_pending` waiting
    // (`needs_receipt = false`, `next_attempt_at = now + 5s`) must NOT have its waiting deadline
    // mistaken for a newer failure timestamp that overrides `newer_err_at`.
    let orig_entry = cccc_core::connect_delivery::load(&a, &remote_id, delivery_id2)
        .expect("load orig")
        .expect("orig entry");
    let cccc_contracts::connect_message::ConnectWork::Message(orig_msg) = &orig_entry.work else {
        panic!("expected message");
    };
    let cancel_id = uuid::Uuid::new_v4().to_string();
    let cancel_source_id = uuid::Uuid::new_v4().to_string();
    let cancel_now = chrono::Utc::now();
    let cancel_work = cccc_contracts::connect_message::ConnectCancellation {
        connection_id: Some(id.clone()),
        delivery_id: cancel_id.clone(),
        account_origin: String::new(),
        account_id: String::new(),
        source: orig_msg.source.clone(),
        sender: orig_msg.sender.clone(),
        source_event_id: cancel_source_id.clone(),
        target: orig_msg.target.clone(),
        original_delivery_id: orig_msg.delivery_id.clone(),
        original_message_sha256: cccc_core::connect_delivery::digest(orig_msg),
        original_source_event_id: orig_msg.source_event_id.clone(),
        original_deliver_before: orig_msg.deliver_before.clone(),
        created_at: cancel_now.to_rfc3339(),
        deliver_before: (cancel_now + chrono::Duration::seconds(900)).to_rfc3339(),
    };
    let mut cancel_event = cccc_contracts::Event::new("chat.reply_request.cancelled", &ga.group_id);
    cancel_event.id = cancel_source_id;
    cancel_event.by = "user".into();
    let cancel_entry = cccc_contracts::connect_message::ConnectOutboxEntry {
        work: cccc_contracts::connect_message::ConnectWork::Cancel(Box::new(cancel_work)),
        source_event: cancel_event,
        progress: cccc_contracts::connect_message::ConnectDeliveryProgress {
            source_projected: true,
            attempts: 1,
            needs_receipt: false,
            next_attempt_at: Some((cancel_now + chrono::Duration::seconds(10)).to_rfc3339()),
            last_error: Some("stale cancel failure before normal waiting".into()),
        },
    };
    cccc_core::connect_delivery::reserve(&a, &cancel_entry).expect("reserve waiting cancel");

    // Unrelated peer corrupt content AND invalid filename must NOT affect this peer's pending_deliveries.
    let unrelated_peer = "unrelatedpeer0123456789abcdef";
    let unrelated_dir = a.root().join("state/connect/outbox").join(unrelated_peer);
    std::fs::create_dir_all(&unrelated_dir).expect("mkdir");
    std::fs::write(
        unrelated_dir.join("11111111-1111-1111-1111-111111111111.json"),
        b"{broken",
    )
    .expect("unrelated corrupt");
    std::fs::write(unrelated_dir.join("bad-name.json"), b"{}").expect("unrelated bad filename");

    // A Group with zero Direct relations skips outbox scanning completely.
    let empty_group = sa.create("NoDirect", "").expect("empty group");
    let empty_direct_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": empty_group.group_id, "by": "user"}),
        ),
    );
    assert!(empty_direct_status.ok, "{empty_direct_status:?}");
    assert_eq!(empty_direct_status.result["relations"], json!([]));
    let empty_connect = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({"group_id": empty_group.group_id, "by": "user"}),
        ),
    );
    assert!(empty_connect.ok, "{empty_connect:?}");
    assert_eq!(empty_connect.result["external_groups"], json!([]));

    let outbox_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = outbox_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert_eq!(active["health_state"], "degraded");
    assert_eq!(active["health"]["pending_deliveries"], 3);
    assert_eq!(
        active["health"]["last_delivery_error"],
        "peer could not confirm delivery"
    );
    assert_eq!(
        active["health"]["last_delivery_error_at"],
        newer_err_at.to_rfc3339()
    );
    let outbox_connect = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_catalog",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let row = &outbox_connect.result["external_groups"][0];
    assert_eq!(row["health"], "degraded");
    assert_eq!(row["pending_deliveries"], 3);
    assert_eq!(row["last_error"], "peer could not confirm delivery");

    // When ONLY the waiting cancellation remains, its error is preserved for timeout root cause
    // while `last_delivery_error_at` stays null instead of fabricating a newer timestamp.
    cccc_core::connect_delivery::remove_finalized(&a, &remote_id, delivery_id).expect("rm 1");
    cccc_core::connect_delivery::remove_finalized(&a, &remote_id, delivery_id2).expect("rm 2");
    let cancel_only_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = cancel_only_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert_eq!(active["health"]["pending_deliveries"], 1);
    assert_eq!(
        active["health"]["last_delivery_error"],
        "stale cancel failure before normal waiting"
    );
    assert!(
        active["health"]["last_delivery_error_at"].is_null(),
        "normal cancel waiting must not fabricate a failure timestamp: {active}"
    );

    // Corrupt outbox record or bad filename for THIS peer reports pending_deliveries=null.
    let corrupt = a
        .root()
        .join("state/connect/outbox")
        .join(&remote_id)
        .join("00000000-0000-0000-0000-000000000000.json");
    std::fs::write(&corrupt, b"{broken").expect("corrupt outbox file");
    let corrupt_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = corrupt_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert!(
        active["health"]["pending_deliveries"].is_null(),
        "unreadable outbox must not report a false count: {active}"
    );
    std::fs::remove_file(&corrupt).expect("remove corrupt");
    std::fs::write(
        a.root()
            .join("state/connect/outbox")
            .join(&remote_id)
            .join("bad-name.json"),
        b"{}",
    )
    .expect("bad filename for this peer");
    let bad_name_status = crate::dispatch::dispatch(
        &a,
        &request(
            "connect_direct_status",
            json!({"group_id": ga.group_id, "by": "user"}),
        ),
    );
    let active = bad_name_status.result["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["id"] == id)
        .expect("active relation");
    assert!(
        active["health"]["pending_deliveries"].is_null(),
        "invalid filename in target peer outbox must report null: {active}"
    );
}

#[test]
fn direct_status_on_uninitialized_or_missing_home_creates_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    let empty_dir = temp.path().join("empty_home");
    std::fs::create_dir(&empty_dir).expect("empty dir");
    let missing_dir = temp.path().join("missing_home");
    for path in [&empty_dir, &missing_dir] {
        let home = HomeLayout::from_path(path).expect("layout");
        let status = crate::dispatch::dispatch(
            &home,
            &request(
                "connect_direct_status",
                json!({"group_id": "g_0123456789ab", "by": "user"}),
            ),
        );
        assert!(status.ok, "{status:?}");
        assert_eq!(status.result["relations"], json!([]));
    }
    assert!(
        std::fs::read_dir(&empty_dir)
            .expect("read empty")
            .next()
            .is_none(),
        "polling an uninitialized HOME must not create markers or subdirectories"
    );
    assert!(
        !missing_dir.exists(),
        "polling a missing HOME must not create the directory"
    );
    // With zero target peers, load_outbox_summary never even opens state/connect/outbox.
    let blocked = temp.path().join("blocked_outbox");
    let blocked_home = HomeLayout::from_path(&blocked).expect("blocked layout");
    std::fs::create_dir_all(blocked.join("state/connect")).expect("mkdir");
    std::fs::write(blocked.join("state/connect/outbox"), b"not a directory").expect("file");
    let empty_index = load_outbox_summary(&blocked_home, &std::collections::HashSet::new());
    assert!(
        empty_index.unreadable_peers.is_empty(),
        "empty target peer set must skip outbox I/O completely"
    );
    let non_empty = load_outbox_summary(
        &blocked_home,
        &std::collections::HashSet::from(["peer0123456789abcdef"]),
    );
    assert!(
        non_empty.unreadable_peers.contains("peer0123456789abcdef"),
        "non-empty target peer set must detect unreadable outbox"
    );
}
