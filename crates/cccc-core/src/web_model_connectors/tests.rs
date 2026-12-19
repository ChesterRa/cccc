use super::*;

#[test]
fn a_connector_snapshot_does_not_wait_for_or_change_the_write_lock() {
    let (_temp, home, _) = fixture();
    let path = store_path(&home);
    let before = std::fs::read(&path).expect("published connector state");
    let (locked, entered) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let locked_home = home.clone();
    let writer = std::thread::spawn(move || {
        fs::with_exclusive_lock(&lock_path(&locked_home), || {
            locked.send(()).expect("lock acquired");
            released.recv().expect("release lock");
            Ok(())
        })
        .expect("writer lock");
    });
    entered.recv().expect("writer ready");
    let (finished, observed) = std::sync::mpsc::channel();
    let observed_home = home.clone();
    let reader = std::thread::spawn(move || {
        finished
            .send(snapshot(&observed_home).map(|items| items.len()))
            .expect("snapshot result");
    });
    let read_while_locked = observed.recv_timeout(std::time::Duration::from_secs(2));
    release.send(()).expect("release writer");
    writer.join().expect("writer stopped");
    reader.join().expect("reader stopped");
    assert!(matches!(read_while_locked, Ok(Ok(1))));
    assert!(before == std::fs::read(path).expect("unchanged connector state"));
}

fn fixture() -> (tempfile::TempDir, HomeLayout, Value) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let configured = configure(&home).expect("configure");
    (temp, home, configured)
}
fn bound(home: &HomeLayout, id: &str, actor: &str, session: &str) -> Value {
    let pair = begin_pairing(home, id, "g_fixture", actor, "generation-1", false).expect("begin");
    accept_pairing(home, id, pair["code"].as_str().expect("code"), session).expect("accept");
    confirm_pairing(
        home,
        id,
        "g_fixture",
        actor,
        "generation-1",
        pair["pairing_id"].as_str().expect("operation"),
        &format!("https://chatgpt.com/c/conversation-{actor}"),
    )
    .expect("confirm")
}
#[test]
fn old_actor_credentials_require_reconfiguration_without_mutating_history() {
    let (_temp, home, _) = fixture();
    let legacy =
        json!({"connectors":{"old":{"group_id":"g_old","actor_id":"a","secret":"old-secret"}}});
    fs::write_secret_yaml(&store_path(&home), &legacy).expect("old fixture");
    let bytes = std::fs::read(store_path(&home)).expect("read");
    assert!(load(&home).expect("boot").is_empty());
    assert!(requires_reconfiguration(&home).expect("status"));
    assert_eq!(std::fs::read(store_path(&home)).expect("unchanged"), bytes);
    let configured = configure(&home).expect("explicit reconfigure");
    assert!(!secret_matches(&configured["connector"], "old-secret"));
    assert!(!requires_reconfiguration(&home).expect("status"));
}
#[test]
fn rotation_preserves_binding_but_rejects_old_credential_and_stores_no_secret() {
    let (_temp, home, first) = fixture();
    let id = first["connector"]["connector_id"].as_str().expect("id");
    let before = bound(&home, id, "a", "host-a");
    let rotated = configure(&home).expect("rotate");
    assert_eq!(rotated["connector"]["connector_id"], id);
    assert!(!secret_matches(
        &rotated["connector"],
        first["secret"].as_str().expect("old secret")
    ));
    assert!(secret_matches(
        &rotated["connector"],
        rotated["secret"].as_str().expect("secret")
    ));
    assert_eq!(
        binding_for_session(&rotated["connector"], "host-a"),
        Some(before)
    );
    let disk = std::fs::read_to_string(store_path(&home)).expect("store");
    assert!(!disk.contains(rotated["secret"].as_str().expect("secret")));
    assert!(!disk.contains(first["secret"].as_str().expect("secret")));
}
#[test]
fn host_metadata_is_scoped_stable_and_strict() {
    let (_temp, home, c) = fixture();
    let c = &c["connector"];
    let meta = json!({"openai/session":"host-A","openai/subject":"same-user"});
    let a = session_key(c, &meta).expect("key");
    assert_eq!(session_key(c, &meta).expect("same"), a);
    assert_ne!(
        session_key(
            c,
            &json!({"openai/session":"host-B","openai/subject":"same-user"})
        )
        .expect("B"),
        a
    );
    assert_ne!(
        session_key(c, &json!({"openai/session":"host-A"})).expect("no subject"),
        a
    );
    for bad in [
        Value::Null,
        json!({}),
        json!({"openai/session":7}),
        json!({"openai/session":"\n"}),
        json!({"openai/session":"valid","openai/subject":null}),
    ] {
        assert!(session_key(c, &bad).is_err());
    }
    let rotated = configure(&home).expect("rotate");
    assert_eq!(
        session_key(&rotated["connector"], &meta).expect("rotation keeps identity"),
        a
    );
    assert!(!a.contains("host-A"));
}
#[test]
fn host_identity_diagnostics_are_scoped_component_hashes_not_routing_keys() {
    let (_temp, home, configured) = fixture();
    let connector = &configured["connector"];
    let metadata = json!({"openai/session":"synthetic-conversation",
        "openai/subject":"synthetic-user","openai/organization":"synthetic-org",
        "unrelated":"synthetic-private-metadata"});
    let routing = session_key(connector, &metadata).expect("routing key");
    assert_eq!(
        routing,
        hash(
            &json!([
                "cccc-web-model-session-v1",
                connector["connector_id"],
                connector["routing_salt"],
                metadata["openai/session"],
                metadata["openai/subject"],
                metadata["openai/organization"]
            ])
            .to_string()
        )
    );
    let fingerprints = host_identity_fingerprints(connector, &metadata).expect("fingerprints");
    assert_eq!(fingerprints.as_object().expect("object").len(), 3);
    for value in fingerprints.as_object().expect("object").values() {
        assert_eq!(value.as_str().expect("hash").len(), 64);
        assert_ne!(value, &json!(routing));
    }
    assert!(!fingerprints.to_string().contains("synthetic"));
    let mut changed = metadata.clone();
    changed["openai/organization"] = json!("synthetic-other-org");
    let other = host_identity_fingerprints(connector, &changed).expect("changed organization");
    assert_eq!(fingerprints["session"], other["session"]);
    assert_eq!(fingerprints["subject"], other["subject"]);
    assert_ne!(fingerprints["organization"], other["organization"]);
    changed
        .as_object_mut()
        .expect("metadata")
        .remove("openai/subject");
    let absent = host_identity_fingerprints(connector, &changed).expect("missing optional field");
    assert!(absent["subject"].is_null());
    assert_eq!(absent["session"], fingerprints["session"]);
    assert!(host_identity_fingerprints(connector, &json!({})).is_err());
    assert!(host_identity_fingerprints(connector, &json!({"openai/session":7})).is_err());
    let rotated = configure(&home).expect("credential rotation");
    assert_eq!(
        fingerprints,
        host_identity_fingerprints(&rotated["connector"], &metadata).expect("rotation")
    );
    let mut other_connector = connector.clone();
    other_connector["routing_salt"] = json!("synthetic-other-salt");
    let other = host_identity_fingerprints(&other_connector, &metadata).expect("other connector");
    for field in ["session", "subject", "organization"] {
        assert_ne!(fingerprints[field], other[field]);
    }
}

#[test]
fn pairing_is_one_session_and_needs_explicit_confirmation() {
    let (_temp, home, c) = fixture();
    let id = c["connector"]["connector_id"].as_str().expect("id");
    let p = begin_pairing(&home, id, "g_fixture", "a", "generation-1", false).expect("begin");
    let code = p["code"].as_str().expect("code");
    let first = accept_pairing(&home, id, code, "session-a").expect("accept");
    assert_eq!(
        accept_pairing(&home, id, code, "session-a").expect("retry"),
        first
    );
    assert!(accept_pairing(&home, id, code, "session-b").is_err());
    assert!(binding_for_session(&load(&home).expect("load")[0], "session-a").is_none());
    assert!(
        !std::fs::read_to_string(store_path(&home))
            .expect("store")
            .contains(code)
    );
    let pair_id = p["pairing_id"].as_str().expect("id");
    assert!(
        confirm_pairing(
            &home,
            id,
            "g_fixture",
            "a",
            "new-generation",
            pair_id,
            "https://chatgpt.com/c/a"
        )
        .is_err()
    );
    let b = confirm_pairing(
        &home,
        id,
        "g_fixture",
        "a",
        "generation-1",
        pair_id,
        "https://chatgpt.com/c/a",
    )
    .expect("confirm");
    assert_eq!(
        confirm_pairing(
            &home,
            id,
            "g_fixture",
            "a",
            "generation-1",
            pair_id,
            "https://chatgpt.com/c/a"
        )
        .expect("confirm retry"),
        b
    );
    assert!(
        confirm_pairing(
            &home,
            id,
            "g_fixture",
            "a",
            "generation-1",
            pair_id,
            "https://chatgpt.com/c/different"
        )
        .is_err()
    );
    assert!(
        binding_for_actor(
            &load(&home).expect("load")[0],
            "g_fixture",
            "a",
            "new-generation"
        )
        .is_none()
    );
}
#[test]
fn conflicting_conversations_expiration_and_revocation_fail_closed() {
    let (_temp, home, c) = fixture();
    let id = c["connector"]["connector_id"].as_str().expect("id");
    bound(&home, id, "a", "session-a");
    let p = begin_pairing(&home, id, "g_fixture", "b", "generation-1", false).expect("begin");
    let code = p["code"].as_str().expect("code");
    accept_pairing(&home, id, code, "session-a").expect("candidate");
    assert!(
        confirm_pairing(
            &home,
            id,
            "g_fixture",
            "b",
            "generation-1",
            p["pairing_id"].as_str().expect("id"),
            "https://chatgpt.com/c/b"
        )
        .is_err()
    );
    update_connector(&home, id, |c| {
        c["pairings"][route_key("g_fixture", "b")]["expires_at_ms"] = json!(0)
    })
    .expect("expire");
    assert!(accept_pairing(&home, id, code, "session-a").is_err());
    revoke(&home, id).expect("revoke");
    assert!(binding_for_session(&load(&home).expect("load")[0], "session-a").is_none());
    assert!(begin_pairing(&home, id, "g_fixture", "a", "generation-1", false).is_err());
}
#[test]
fn actor_retirement_and_rollback_preserve_other_routes_and_global_credentials() {
    let (_temp, home, c) = fixture();
    let id = c["connector"]["connector_id"].as_str().expect("id");
    let a = bound(&home, id, "a", "session-a");
    let b = bound(&home, id, "b", "session-b");
    let retired = retire_actor(&home, "g_fixture", "a").expect("retire");
    let connector = &load(&home).expect("load")[0];
    assert!(binding_for_session(connector, "session-a").is_none());
    assert_eq!(binding_for_session(connector, "session-b"), Some(b));
    assert!(secret_matches(
        connector,
        c["secret"].as_str().expect("secret")
    ));
    restore(&home, &retired).expect("rollback");
    assert_eq!(
        binding_for_session(&load(&home).expect("load")[0], "session-a"),
        Some(a)
    );
    retire_group(&home, "g_fixture").expect("retire Group");
    assert!(
        load(&home).expect("load")[0]["bindings"]
            .as_object()
            .expect("bindings")
            .is_empty()
    );
}
#[test]
fn conversation_targets_are_native_https_chatgpt_conversations() {
    assert_eq!(
        conversation_url("https://chatgpt.com/g/g-example/c/abc-123?x=1#y").expect("valid"),
        "https://chatgpt.com/g/g-example/c/abc-123"
    );
    for url in [
        "http://chatgpt.com/c/a",
        "https://elsewhere.example/c/a",
        "https://chatgpt.com/",
        "https://chatgpt.com/c/WEB:pending",
        "https://name@chatgpt.com/c/a",
    ] {
        assert!(conversation_url(url).is_err(), "{url}");
    }
}

#[test]
fn pairing_receipt_and_failure_are_scoped_to_one_attempt() {
    let (_temp, home, c) = fixture();
    let id = c["connector"]["connector_id"].as_str().expect("id");
    let first = begin_pairing(&home, id, "g_fixture", "a", "gen", false).expect("begin");
    let code = first["code"].as_str().expect("code");
    let accepted = accept_pairing(&home, id, code, "session-a").expect("accept");
    assert!(
        accepted["receipt"]
            .as_str()
            .expect("receipt")
            .starts_with("CCCC_PAIR_RECEIPT_")
    );
    assert_eq!(
        accept_pairing(&home, id, code, "session-a").expect("retry")["receipt"],
        accepted["receipt"]
    );
    assert!(accept_pairing(&home, id, code, "session-b").is_err());
    let old_id = first["pairing_id"].as_str().expect("id");
    fail_pairing(&home, id, "g_fixture", "a", old_id, "pairing_timeout").expect("fail");
    assert!(accept_pairing(&home, id, code, "session-a").is_err());
    assert!(
        confirm_pairing(
            &home,
            id,
            "g_fixture",
            "a",
            "gen",
            old_id,
            "https://chatgpt.com/c/a"
        )
        .is_err()
    );
    let second =
        begin_pairing(&home, id, "g_fixture", "a", "gen", false).expect("retry explicitly");
    assert!(cancel_pairing(&home, id, "g_fixture", "a", old_id).is_err());
    assert!(fail_pairing(&home, id, "g_fixture", "a", old_id, "pairing_interrupted").is_err());
    let new_id = second["pairing_id"].as_str().expect("id");
    accept_pairing(
        &home,
        id,
        second["code"].as_str().expect("code"),
        "session-a",
    )
    .expect("accept");
    confirm_pairing(
        &home,
        id,
        "g_fixture",
        "a",
        "gen",
        new_id,
        "https://chatgpt.com/c/a",
    )
    .expect("confirm");
    assert!(fail_pairing(&home, id, "g_fixture", "a", new_id, "pairing_timeout").is_err());
    cancel_pairing(&home, id, "g_fixture", "a", new_id).expect("late cancel does not unbind");
    assert!(binding_for_session(&load(&home).expect("store")[0], "session-a").is_some());
}

#[test]
fn automatic_attempt_fences_survive_expiry_cancellation_and_other_actor_setup() {
    let (_temp, home, configured) = fixture();
    let id = configured["connector"]["connector_id"]
        .as_str()
        .expect("id");
    let a = begin_pairing(&home, id, "g", "a", "gen", true).expect("A");
    update_connector(&home, id, |c| {
        c["pairings"][route_key("g", "a")]["expires_at_ms"] = json!(0)
    })
    .expect("expire A");
    let b = begin_pairing(&home, id, "g", "b", "gen", true).expect("B");
    let current = load(&home).expect("store").remove(0);
    assert_eq!(
        pairing_for_actor(&current, "g", "a").expect("expiry fence")["pairing_id"],
        a["pairing_id"]
    );
    assert!(accept_pairing(&home, id, a["code"].as_str().expect("code"), "host-a").is_err());
    cancel_pairing(&home, id, "g", "b", b["pairing_id"].as_str().expect("id")).expect("cancel");
    assert!(accept_pairing(&home, id, b["code"].as_str().expect("code"), "host-b").is_err());
    assert_eq!(
        pairing_for_actor(&load(&home).expect("store")[0], "g", "b").expect("cancel fence")["state"],
        "cancelled"
    );
    let c = begin_pairing(&home, id, "g", "c", "gen", true).expect("C");
    accept_pairing(&home, id, c["code"].as_str().expect("code"), "host-c").expect("accept C");
    let d = begin_pairing(&home, id, "other-group", "d", "gen", true).expect("D");
    let manual = begin_pairing(&home, id, "g", "manual", "gen", false).expect("manual");
    interrupt_automatic_pairings(&home, "g", None).expect("pause");
    assert!(
        confirm_pairing(
            &home,
            id,
            "g",
            "c",
            "gen",
            c["pairing_id"].as_str().expect("id"),
            "https://chatgpt.com/c/c"
        )
        .is_err()
    );
    let current = load(&home).expect("store").remove(0);
    assert_eq!(
        pairing_for_actor(&current, "g", "c").expect("C")["error_code"],
        "pairing_interrupted"
    );
    assert_eq!(
        pairing_for_actor(&current, "g", "b").expect("B")["state"],
        "cancelled"
    );
    assert!(accept_pairing(&home, id, d["code"].as_str().expect("code"), "host-d").is_ok());
    assert!(
        accept_pairing(
            &home,
            id,
            manual["code"].as_str().expect("code"),
            "host-manual"
        )
        .is_ok()
    );
}

#[test]
fn grok_bindings_are_native_and_isolate_provider_routes() {
    let (_temp, home, chatgpt) = fixture();
    let cid = chatgpt["connector"]["connector_id"]
        .as_str()
        .expect("connector");
    let chat_binding = bound(&home, cid, "chat", "host-chat");
    let configured = configure_provider(&home, "grok_web").expect("Grok connector");
    let id = configured["connector"]["connector_id"]
        .as_str()
        .expect("Grok ID");
    let url = "https://grok.com/bot/00000000-0000-4000-8000-000000000001";
    let original = bind_grok(&home, id, "g_fixture", "bot", "generation", url).expect("bind");
    assert_eq!(original["transport"], "grok_webhook");
    assert_eq!(
        bind_grok(&home, id, "g_fixture", "bot", "generation", url).expect("same binding"),
        original
    );
    assert!(bind_grok(&home, id, "g_fixture", "other", "generation", url).is_err());
    assert!(begin_pairing(&home, id, "g_fixture", "bot", "generation", false).is_err());
    let snapshot = retire_actor(&home, "g_fixture", "bot").expect("retire");
    restore(&home, &snapshot).expect("restore");
    let connectors = load(&home).expect("connectors");
    let chat = connectors
        .iter()
        .find(|c| c["connector_id"] == cid)
        .expect("ChatGPT");
    assert_eq!(binding_for_session(chat, "host-chat"), Some(chat_binding));
    let grok = connectors
        .iter()
        .find(|c| c["connector_id"] == id)
        .expect("Grok");
    assert_eq!(
        binding_for_actor(grok, "g_fixture", "bot", "generation"),
        Some(original.clone())
    );
    let replacement =
        bind_grok(&home, id, "g_fixture", "bot", "new-generation", url).expect("replace");
    assert_ne!(replacement["revision"], original["revision"]);
}

#[test]
fn v2_chatgpt_routes_and_credentials_survive_provider_store_upgrade() {
    let (_temp, home, c) = fixture();
    let id = c["connector"]["connector_id"]
        .as_str()
        .expect("valid test fixture");
    bound(&home, id, "a", "host-a");
    let original = load(&home).expect("valid test fixture").remove(0);
    fs::write_secret_yaml(
        &store_path(&home),
        &json!({"version":2,"connector":original}),
    )
    .expect("valid test fixture");
    configure_provider(&home, "grok_web").expect("valid test fixture");
    let upgraded = load(&home).expect("valid test fixture");
    assert_eq!(upgraded.len(), 2);
    assert_eq!(
        upgraded.iter().find(|c| c["connector_id"] == id),
        Some(&original)
    );
}

#[test]
fn grok_url_requires_exact_provider_and_bot() {
    let url = "https://grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a";
    assert_eq!(
        grok_bot_url(&format!("{url}?x=1#other")).expect("valid test fixture"),
        url
    );
    for bad in [
        "http://grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a",
        "https://grok.com/",
        "https://grok.com/bot/no",
        "https://grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a/extra",
        "https://evil.grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a",
        "https://user@grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a",
    ] {
        assert!(grok_bot_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn create_if_absent_never_rotates_an_active_connector() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let created = create_provider_if_absent(&home, "chatgpt_web")
        .expect("create")
        .expect("absent, so created");
    assert!(
        created["secret"]
            .as_str()
            .is_some_and(|secret| secret.starts_with("wmcs_"))
    );
    let before = load(&home).expect("load");
    // A second one-click create, e.g. from a stale page, changes nothing.
    assert!(
        create_provider_if_absent(&home, "chatgpt_web")
            .expect("check")
            .is_none()
    );
    assert_eq!(load(&home).expect("load"), before);
    // After revocation it may create a fresh connector again.
    let id = created["connector"]["connector_id"].as_str().expect("id");
    assert!(revoke(&home, id).expect("revoke"));
    assert!(
        create_provider_if_absent(&home, "chatgpt_web")
            .expect("create")
            .is_some()
    );
}

#[test]
fn explicit_rotation_preserves_routes_and_refuses_missing_or_revoked_connectors() {
    for provider in ["chatgpt_web", "grok_web"] {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        assert!(rotate_provider(&home, provider).is_err());
        assert!(
            !store_path(&home).exists(),
            "rotation cannot create an entrance"
        );
        let first = configure_provider(&home, provider).expect("create");
        let id = first["connector"]["connector_id"].as_str().expect("id");
        update(&home, |root| {
            let c = &mut root["connectors"][provider];
            c["bindings"] = json!({"route":{"generation":"g1","revision":2}});
            c["pairings"] = json!({"pending":{"code":"test-only"}});
            c["dots"] = json!({"state":"active","wake":{"id":"fixture-wake"}});
            Ok(())
        })
        .expect("state fixture");
        let before = load(&home).expect("load").remove(0);
        let rotated = rotate_provider(&home, provider).expect("rotate");
        let after = &rotated["connector"];
        for field in [
            "connector_id",
            "created_at",
            "routing_mode",
            "routing_key",
            "routing_salt",
            "bindings",
            "pairings",
            "dots",
        ] {
            assert_eq!(after[field], before[field], "preserve {field}");
        }
        assert_eq!(rotated["outcome"], "rotated");
        assert!(!secret_matches(
            after,
            first["secret"].as_str().expect("old secret")
        ));
        assert!(secret_matches(
            after,
            rotated["secret"].as_str().expect("new secret")
        ));
        revoke(&home, id).expect("revoke");
        let revoked_bytes = std::fs::read(store_path(&home)).expect("store");
        assert!(rotate_provider(&home, provider).is_err());
        assert_eq!(
            std::fs::read(store_path(&home)).expect("store"),
            revoked_bytes
        );
    }
}

fn fresh_home() -> (tempfile::TempDir, HomeLayout) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    (temp, home)
}

#[test]
fn only_a_current_empty_store_is_certainly_empty() {
    let (_temp, home) = fresh_home();
    let path = store_path(&home);
    assert!(!path.exists(), "a fresh home starts without a store");
    assert!(
        !certainly_empty(&home),
        "a missing store keeps the full check"
    );

    retire_actor(&home, "g_fixture", "peer").expect("actor added");
    assert!(
        certainly_empty(&home),
        "adding an Actor publishes a current empty store"
    );

    for (document, label) in [
        ("connectors: {}\n", "a missing version"),
        ("version: 1\nconnectors: {}\n", "version 1"),
        ("version: 2\n", "version 2 without a connector"),
        (
            "version: 2\nconnector: {provider: chatgpt_web}\n",
            "version 2",
        ),
        ("version: 4\nconnectors: {}\n", "an unknown version"),
        (
            "version: 3\nconnectors: []\n",
            "connectors that are not a map",
        ),
        (
            "version: 3\nconnectors: {}\nrequires_reconfiguration: true\n",
            "a reconfiguration marker",
        ),
        (
            "version: 3\nconnectors: {}\nrequires_reconfiguration: null\n",
            "a malformed marker",
        ),
        ("version: 3\nconnectors: {\n", "a broken document"),
    ] {
        std::fs::write(&path, document).expect("fixture");
        assert!(!certainly_empty(&home), "{label} keeps the full check");
    }
    // The limit is 1024 bytes: a comment pads the same empty store to it.
    let padded = |length: usize| {
        let head = "version: 3\nconnectors: {}\n# ";
        format!("{head}{}\n", "x".repeat(length - head.len() - 1))
    };
    std::fs::write(&path, padded(1024)).expect("fixture");
    assert!(
        certainly_empty(&home),
        "a document of exactly 1024 bytes is read"
    );
    std::fs::write(&path, padded(1025)).expect("fixture");
    assert!(
        !certainly_empty(&home),
        "an oversized document keeps the full check"
    );
    std::fs::write(
        &path,
        "version: 3\nconnectors: {}\nrequires_reconfiguration: false\n",
    )
    .expect("fixture");
    assert!(
        certainly_empty(&home),
        "a cleared marker still counts as empty"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).expect("deny");
        // Root reads through the mode bits, leaving no read failure to observe.
        if std::fs::read(&path).is_err() {
            assert!(
                !certainly_empty(&home),
                "an unreadable store keeps the full check"
            );
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("allow");
    }
}

#[test]
fn any_configured_or_revoked_connector_keeps_the_full_check() {
    let (_temp, home) = fresh_home();
    retire_actor(&home, "g_fixture", "peer").expect("actor added");
    assert!(certainly_empty(&home), "starts empty");
    let configured = configure(&home).expect("ChatGPT Web only");
    let id = configured["connector"]["connector_id"]
        .as_str()
        .expect("connector id")
        .to_owned();
    assert!(
        !certainly_empty(&home),
        "ChatGPT Web alone keeps the full check"
    );
    begin_pairing(&home, &id, "g_fixture", "peer", "generation-1", false).expect("pairing");
    assert!(!certainly_empty(&home), "a pairing keeps the full check");
    assert!(revoke(&home, &id).expect("revoke"));
    assert!(
        !certainly_empty(&home),
        "a revoked entry keeps the full check"
    );
}
