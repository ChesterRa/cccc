use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::{GroupStore, HomeLayout, blobs, ledger};
use serde_json::{Map, Value, json};

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    store: GroupStore,
    origin: String,
    receiver: String,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let origin = store.create("origin", "").expect("origin").group_id;
    let receiver = store.create("receiver", "").expect("receiver").group_id;
    call(
        &home,
        "actor_add",
        json!({"group_id":receiver,"actor_id":"receiver","by":"user"}),
    );
    // A paused Group records messages without starting a runtime.
    store
        .mutate(&receiver, |group| {
            group.state = cccc_contracts::GroupState::Paused;
            Ok(())
        })
        .expect("pause fixture");
    Fixture {
        _temp: temp,
        home,
        store,
        origin,
        receiver,
    }
}

impl Fixture {
    fn count(&self, group_id: &str) -> usize {
        ledger::read_all(&self.store.ledger_path(group_id).expect("ledger path"))
            .expect("ledger")
            .len()
    }
}

#[test]
fn cross_group_reply_delivers_its_files_to_both_groups_and_settles_the_obligation() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question","message_mode":"request_reply"
        }),
    );
    let parent = sent.result["dst_event"]["id"].clone();
    let blob = blobs::store(&f.home, &f.receiver, b"png bytes").expect("blob");
    assert!(blobs::resolve(&f.home, &f.origin, &blob.path).is_err());

    let reply = call(
        &f.home,
        "reply",
        json!({
            "group_id":f.receiver,"by":"receiver","reply_to":parent,"text":"see image",
            "attachments":[{"path":blob.path,"kind":"file","mime_type":"image/png","title":"shot.png"}]
        }),
    );

    let expected = json!([{
        "kind":"image","path":blob.path,"title":"shot.png","mime_type":"image/png",
        "bytes":9,"sha256":blob.sha256
    }]);
    assert_eq!(reply.result["event"]["data"]["attachments"], expected);
    assert_eq!(reply.result["dst_event"]["data"]["attachments"], expected);
    assert_eq!(reply.result["dst_event"]["group_id"], f.origin);
    let delivered = blobs::resolve(&f.home, &f.origin, &blob.path).expect("readable in origin");
    assert_eq!(std::fs::read(delivered).expect("read"), b"png bytes");
    let status = call(
        &f.home,
        "ledger_statuses",
        json!({"group_id":f.receiver,"event_ids":[parent]}),
    );
    assert_eq!(
        status.result["statuses"][parent.as_str().expect("parent")]["obligation_status"]["receiver"]
            ["replied"],
        true
    );
}

#[test]
fn both_copies_of_a_cross_group_message_keep_the_original_member_ids() {
    let f = fixture();
    call(
        &f.home,
        "actor_add",
        json!({"group_id":f.origin,"actor_id":"author","by":"user"}),
    );
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"author",
            "to":["receiver"],"text":"First","message_mode":"send"
        }),
    );
    let outgoing = &sent.result["src_event"]["id"];
    let incoming = &sent.result["dst_event"]["id"];
    let reply = json!({"group_id":f.receiver,"by":"user","reply_to":incoming,"text":"Response","message_mode":"mail","client_id":"prior"});
    let delivered = call(&f.home, "reply", reply.clone());
    for (group, id) in [(&f.origin, "author"), (&f.receiver, "receiver")] {
        call(
            &f.home,
            "actor_add",
            json!({"group_id":group,"actor_id":"other","title":id,"by":"user"}),
        );
        call(
            &f.home,
            "actor_remove",
            json!({"group_id":group,"actor_id":id,"by":"user"}),
        );
    }
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let replay = call(&f.home, "reply", reply);
    assert_eq!(replay.result["dst_event"], delivered.result["dst_event"]);

    for (op, source, destination, mut args) in [
        (
            "reply",
            &f.receiver,
            &f.origin,
            json!({"group_id":f.receiver,"by":"user","reply_to":incoming}),
        ),
        (
            "send_cross_group",
            &f.origin,
            &f.receiver,
            json!({
                "group_id":f.origin,"by":"user","dst_group_id":f.receiver,"reply_to":outgoing,"to":["receiver"]
            }),
        ),
    ] {
        args["message_mode"] = json!("mail");
        let mut preflight = args.clone();
        preflight["operation"] = json!(op);
        preflight["has_attachments"] = json!(true);
        let denied = call_raw(&f.home, "message_upload_preflight", preflight);
        assert_eq!(
            denied.error.expect("preflight rejected").code,
            "invalid_recipient"
        );
        let blob = blobs::store(&f.home, source, source.as_bytes()).expect("source file");
        args["attachments"] = json!([{"path":blob.path,"kind":"file","title":"notes.txt"}]);
        let denied = call_raw(&f.home, op, args).error.expect("reply rejected");
        assert_eq!(denied.code, "invalid_recipient");
        assert!(denied.message.contains("is no longer a member"));
        assert!(blobs::resolve(&f.home, destination, &blob.path).is_err());
    }
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
}

#[test]
fn interrupted_relay_cannot_change_its_recorded_destination_on_retry() {
    let f = fixture();
    let mut saved = cccc_contracts::Event::new("chat.message", &f.origin);
    saved.by = "user".into();
    saved.data = json!({
        "client_id":"pending","message_mode":"send","text":"Transfer","to":["user"],
        "dst_group_id":f.receiver,"dst_to":["former"],"dst_message_mode":"send"
    })
    .as_object()
    .expect("source event fields")
    .clone();
    ledger::append(
        &f.store.ledger_path(&f.origin).expect("source ledger path"),
        &saved,
    )
    .expect("source only");
    call(
        &f.home,
        "actor_add",
        json!({"group_id":f.receiver,"actor_id":"current","title":"Former","by":"user"}),
    );
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let mut retry = json!({"group_id":f.origin,"by":"user","dst_group_id":f.receiver,
        "text":"Transfer","to":["former"],"client_id":"pending","message_mode":"send"});
    let failed = call_raw(&f.home, "send_cross_group", retry.clone());
    assert_eq!(
        failed.error.expect("retry rejected").code,
        "invalid_recipient"
    );
    retry["operation"] = json!("send_cross_group");
    retry["has_attachments"] = json!(true);
    let failed = call_raw(&f.home, "message_upload_preflight", retry);
    assert_eq!(
        failed.error.expect("retry preflight rejected").code,
        "invalid_recipient"
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
}

#[test]
fn a_cross_group_reply_by_short_id_records_full_parents_once() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question","message_mode":"request_reply"
        }),
    );
    let parent = sent.result["dst_event"]["id"]
        .as_str()
        .expect("parent")
        .to_owned();
    let origin_parent = sent.result["src_event"]["id"]
        .as_str()
        .expect("origin parent")
        .to_owned();
    let reply = |reply_to: &str| {
        call(
            &f.home,
            "reply",
            json!({
                "group_id":f.receiver,"by":"receiver","reply_to":reply_to,
                "text":"answer","client_id":"short-cross-group-reply"
            }),
        )
    };
    let first = reply(&parent[..8]);
    assert_eq!(first.result["dst_event"]["group_id"], f.origin);
    assert_eq!(
        first.result["dst_event"]["data"]["reply_to"],
        origin_parent.as_str()
    );
    assert_eq!(
        first.result["src_event"]["data"]["reply_to"],
        parent.as_str()
    );
    assert_eq!(
        first.result["src_event"]["data"]["dst_reply_to"],
        origin_parent.as_str()
    );
    let written = (f.count(&f.origin), f.count(&f.receiver));
    for retry in [reply(&parent), reply(&parent[..8])] {
        assert_eq!(
            retry.result["dst_event"]["id"],
            first.result["dst_event"]["id"]
        );
        assert_eq!(
            retry.result["src_event"]["id"],
            first.result["src_event"]["id"]
        );
    }
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), written);
}

#[test]
fn invalid_cross_group_attachments_write_nothing_in_either_group() {
    let f = fixture();
    let own = blobs::store(&f.home, &f.origin, b"origin bytes").expect("own blob");
    let corrupt = blobs::store(&f.home, &f.origin, b"before change").expect("corrupt fixture");
    std::fs::write(
        blobs::resolve(&f.home, &f.origin, &corrupt.path).expect("source path"),
        b"after changes",
    )
    .expect("change stored source");
    let foreign = blobs::store(&f.home, &f.receiver, b"receiver bytes").expect("foreign");
    // A sparse file just over the limit, stored as a content-addressed name.
    let oversized = "f".repeat(64);
    let file = std::fs::File::create(
        f.store
            .state_dir(&f.origin)
            .expect("state")
            .join("blobs")
            .join(&oversized),
    )
    .expect("oversized");
    file.set_len(100 * 1024 * 1024 + 1).expect("size");
    let before = (f.count(&f.origin), f.count(&f.receiver));

    for (attachment, code) in [
        (json!({"path":corrupt.path}), "invalid_attachments"),
        (json!({"path":foreign.path}), "invalid_attachments"),
        (
            json!({"path":own.path,"sha256":"0".repeat(64)}),
            "invalid_attachments",
        ),
        (json!({"path":own.path,"bytes":1}), "invalid_attachments"),
        (
            json!({"path":format!("state/blobs/{oversized}")}),
            "attachment_too_large",
        ),
    ] {
        let rejected = call_raw(
            &f.home,
            "send_cross_group",
            json!({
                "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
                "text":"files","message_mode":"send","attachments":[attachment]
            }),
        );
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some(code),
            "{attachment}"
        );
        assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
    }
    assert!(blobs::resolve(&f.home, &f.receiver, &own.path).is_err());
    assert!(blobs::resolve(&f.home, &f.receiver, &oversized).is_err());
}

#[test]
fn a_retried_cross_group_send_completes_its_files_once() {
    let f = fixture();
    let blob = blobs::store(&f.home, &f.origin, b"report").expect("blob");
    let args = json!({
        "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "text":"report","client_id":"files-once","message_mode":"send",
        "attachments":[{"path":blob.path,"mime_type":"text/plain","title":"report.txt"}]
    });
    let before = (f.count(&f.origin), f.count(&f.receiver));

    // Fail after the source audit entry: the destination ledger cannot be written.
    let path = f.store.ledger_path(&f.receiver).expect("ledger path");
    let held = path.with_extension("retry-fixture");
    std::fs::rename(&path, &held).expect("hold ledger");
    std::fs::create_dir(&path).expect("block ledger");
    let pending = call_raw(&f.home, "send_cross_group", args.clone());
    std::fs::remove_dir(&path).expect("unblock ledger");
    std::fs::rename(&held, &path).expect("restore ledger");
    assert!(!pending.ok);
    assert_eq!(
        (f.count(&f.origin), f.count(&f.receiver)),
        (before.0 + 1, before.1)
    );

    // An upload retry of the interrupted send must reach the commit, not stop
    // at preflight as if the destination copy existed.
    let preflight = json!({
        "operation":"send_cross_group","group_id":f.origin,"dst_group_id":f.receiver,
        "by":"user","to":["receiver"],"message_mode":"send","client_id":"files-once",
        "has_attachments":true
    });
    assert_eq!(
        call(&f.home, "message_upload_preflight", preflight.clone()).result["ready"],
        true
    );

    let recovered = call(&f.home, "send_cross_group", args.clone());
    assert_eq!(
        recovered.result["dst_event"]["data"]["attachments"][0]["sha256"],
        blob.sha256
    );
    assert!(blobs::resolve(&f.home, &f.receiver, &blob.path).is_ok());
    let repeated = call(&f.home, "send_cross_group", args);
    assert_eq!(repeated.result["duplicate"], true);
    let replay = call(&f.home, "message_upload_preflight", preflight);
    assert_eq!(replay.result["duplicate"], true);
    assert_eq!(
        replay.result["result"]["dst_event"]["id"],
        recovered.result["dst_event"]["id"]
    );
    assert_eq!(
        (f.count(&f.origin), f.count(&f.receiver)),
        (before.0 + 1, before.1 + 1)
    );
}

#[test]
fn cross_group_scope_uses_the_destination_and_replays_both_records_once() {
    let f = fixture();
    let parent = f._temp.path().join("workspace");
    let child = parent.join("project");
    std::fs::create_dir_all(child.join("src")).expect("destination project");
    let attach = |path: &std::path::Path| {
        call(
            &f.home,
            "attach",
            json!({"group_id":f.receiver,"path":path,"by":"user"}),
        )
    };
    let outer = attach(&parent);
    let inner = attach(&child);
    let expected = &inner.result["scope_key"];
    assert_ne!(&outer.result["scope_key"], expected);
    let args = json!({
        "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "text":"read the project","message_mode":"send","path":child.join("src"),
        "client_id":"project-relay"
    });
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let first = call(&f.home, "send_cross_group", args.clone());
    let copy = &first.result["dst_event"];
    assert_eq!(&copy["scope_key"], expected);
    assert_eq!(&copy["data"]["scope_key"], expected);
    assert_eq!(
        copy["data"]["src_event_id"],
        first.result["src_event"]["id"]
    );
    let retry = call(&f.home, "send_cross_group", args);
    assert_eq!(retry.result["duplicate"], true);
    assert_eq!(retry.result["src_event"], first.result["src_event"]);
    assert_eq!(&retry.result["dst_event"], copy);
    assert_eq!(
        (f.count(&f.origin), f.count(&f.receiver)),
        (before.0 + 1, before.1 + 1)
    );
}

#[test]
fn cross_group_invalid_scope_is_rejected_before_upload_or_source_recording() {
    let f = fixture();
    let blob = blobs::store(&f.home, &f.origin, b"scope payload").expect("blob");
    let unattached = f._temp.path().join("unattached");
    std::fs::create_dir(&unattached).expect("unattached directory");
    let args = json!({
        "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "text":"scope payload","message_mode":"send","path":unattached,
        "attachments":[{"path":blob.path}]
    });
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let mut preflight = args.clone();
    preflight
        .as_object_mut()
        .expect("object")
        .remove("attachments");
    preflight["operation"] = json!("send_cross_group");
    preflight["has_attachments"] = json!(true);
    let mut outcomes = Vec::new();
    for (op, request) in [
        ("message_upload_preflight", preflight),
        ("send_cross_group", args),
    ] {
        let rejected = call_raw(&f.home, op, request);
        outcomes.push((
            op,
            rejected.ok,
            rejected.error.map(|error| error.code),
            (f.count(&f.origin), f.count(&f.receiver)),
            blobs::resolve(&f.home, &f.receiver, &blob.path).is_ok(),
        ));
    }
    assert!(
        outcomes.iter().all(|(_, ok, code, counts, placed)| !ok
            && code.as_deref() == Some("scope_not_attached")
            && *counts == before
            && !placed),
        "{outcomes:?}"
    );
}

#[test]
fn cross_group_unusable_destination_blob_is_rejected_without_recording_or_replacing_it() {
    let mut outcomes = Vec::new();
    for corrupt_file in [false, true] {
        let f = fixture();
        let blob = blobs::store(&f.home, &f.origin, b"original payload").expect("blob");
        let destination = f
            .store
            .state_dir(&f.receiver)
            .expect("state")
            .join("blobs")
            .join(&blob.sha256);
        std::fs::create_dir_all(destination.parent().expect("parent")).expect("blobs directory");
        if corrupt_file {
            std::fs::write(&destination, b"modified payload").expect("corrupt fixture");
        } else {
            std::fs::create_dir(&destination).expect("blocked fixture");
        }
        let before = (f.count(&f.origin), f.count(&f.receiver));
        let rejected = call_raw(
            &f.home,
            "send_cross_group",
            json!({
                "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
                "text":"original payload","message_mode":"send","attachments":[{"path":blob.path}]
            }),
        );
        outcomes.push((
            corrupt_file,
            rejected.ok,
            (f.count(&f.origin), f.count(&f.receiver)),
            before,
        ));
        if corrupt_file {
            assert_eq!(
                std::fs::read(&destination).expect("existing file"),
                b"modified payload"
            );
        } else {
            assert!(destination.is_dir());
        }
    }
    assert!(
        outcomes
            .iter()
            .all(|(_, ok, counts, before)| !ok && counts == before),
        "{outcomes:?}"
    );
}

#[test]
fn upload_preflight_accepts_cross_group_sends_and_replies_but_not_outsiders() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question","message_mode":"request_reply"
        }),
    );
    let parent = sent.result["dst_event"]["id"].clone();
    let send = call(
        &f.home,
        "message_upload_preflight",
        json!({
            "operation":"send_cross_group","group_id":f.origin,"dst_group_id":f.receiver,
            "by":"user","to":["receiver"],"message_mode":"send","has_attachments":true
        }),
    );
    assert_eq!(send.result["ready"], true);
    let reply = call(
        &f.home,
        "message_upload_preflight",
        json!({
            "operation":"reply","group_id":f.receiver,"by":"receiver","reply_to":parent,
            "has_attachments":true
        }),
    );
    assert_eq!(reply.result["ready"], true);
    let outsider = call_raw(
        &f.home,
        "message_upload_preflight",
        json!({
            "operation":"send_cross_group","group_id":f.origin,"dst_group_id":f.receiver,
            "by":"stranger","to":["receiver"],"message_mode":"send","has_attachments":true
        }),
    );
    assert_eq!(
        outsider.error.as_ref().map(|error| error.code.as_str()),
        Some("permission_denied")
    );
}

#[test]
fn scope_files_sent_to_another_group_arrive_without_the_source_scope() {
    let f = fixture();
    let scope = f._temp.path().join("project");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("frame.png"), b"frame").expect("file");
    call(
        &f.home,
        "attach",
        json!({"group_id":f.origin,"path":scope,"by":"user"}),
    );
    let args = json!({
        "group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "message_mode":"send","client_id":"scope-file","paths":["frame.png"],"path":scope
    });

    let sent = call(&f.home, "send_files", args.clone());

    let delivered = &sent.result["dst_event"]["data"];
    assert_eq!(delivered["text"], "[files] frame.png");
    assert_eq!(delivered["attachments"][0]["kind"], "image");
    assert!(delivered.get("path").is_none());
    let path = delivered["attachments"][0]["path"].as_str().expect("path");
    assert_eq!(
        std::fs::read(blobs::resolve(&f.home, &f.receiver, path).expect("delivered"))
            .expect("read"),
        b"frame"
    );
    let before = (f.count(&f.origin), f.count(&f.receiver));
    assert_eq!(call(&f.home, "send_files", args).result["duplicate"], true);
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
}

#[test]
fn a_local_message_claiming_another_origin_cannot_reply_into_that_group() {
    let f = fixture();
    let genuine = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.receiver,"dst_group_id":f.origin,"by":"user",
            "to":["user"],"text":"genuine","message_mode":"send"
        }),
    );
    // A message the receiver kept to itself was never sent to the origin.
    let private = call(
        &f.home,
        "send",
        json!({"group_id":f.receiver,"by":"user","to":["user"],"text":"private","message_mode":"send"}),
    );
    // A plain send keeps caller-supplied provenance fields and author as data.
    let forged = call(
        &f.home,
        "send",
        json!({
            "group_id":f.origin,"by":format!("{}::user", f.receiver),"to":["user"],
            "text":"forged","message_mode":"send",
            "src_group_id":f.receiver,"src_event_id":private.result["event"]["id"]
        }),
    );
    let blob = blobs::store(&f.home, &f.origin, b"payload").expect("blob");
    let before = f.count(&f.receiver);

    for reply_to in
        [
            forged.result["event"]["id"].clone(),
            json!(call(
            &f.home,
            "send",
            json!({
                "group_id":f.origin,"by":"user","to":["user"],"text":"invented",
                "message_mode":"send","src_group_id":f.receiver,"src_event_id":"no-such-event"
            }),
        )
        .result["event"]["id"]),
        ]
    {
        let rejected = call_raw(
            &f.home,
            "reply",
            json!({
                "group_id":f.origin,"by":"user","reply_to":reply_to,"text":"leak",
                "to":[format!("{}::user", f.receiver)],
                "attachments":[{"path":blob.path}]
            }),
        );
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("invalid_recipient")
        );
    }
    assert_eq!(f.count(&f.receiver), before);
    assert!(blobs::resolve(&f.home, &f.receiver, &blob.path).is_err());

    // The genuine delivery still accepts a reply with the file.
    let reply = call(
        &f.home,
        "reply",
        json!({
            "group_id":f.origin,"by":"user","reply_to":genuine.result["dst_event"]["id"],
            "text":"answer","to":[format!("{}::user", f.receiver)],
            "attachments":[{"path":blob.path}]
        }),
    );
    assert_eq!(reply.result["dst_event"]["group_id"], f.receiver);
}

#[cfg(unix)]
#[test]
fn an_interrupted_cross_group_reply_upload_is_completed_not_replayed() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    // An agent asks, so the answer may go back as Mail.
    call(
        &f.home,
        "actor_add",
        json!({"group_id":f.origin,"actor_id":"asker","by":"user"}),
    );
    f.store
        .mutate(&f.origin, |group| {
            group.state = cccc_contracts::GroupState::Paused;
            Ok(())
        })
        .expect("pause origin");
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"asker",
            "to":["receiver"],"text":"question","message_mode":"send"
        }),
    );
    let parent = sent.result["dst_event"]["id"].clone();
    let blob = blobs::store(&f.home, &f.receiver, b"answer file").expect("blob");
    let reply = json!({
        "group_id":f.receiver,"by":"receiver","reply_to":parent,"text":"answer",
        "message_mode":"mail","client_id":"reply-once","attachments":[{"path":blob.path}]
    });
    let preflight = json!({
        "operation":"reply","group_id":f.receiver,"by":"receiver","reply_to":parent,
        "message_mode":"mail","client_id":"reply-once","has_attachments":true
    });

    // The origin stays readable but refuses the far copy.
    let origin_ledger = f.store.ledger_path(&f.origin).expect("ledger path");
    std::fs::set_permissions(&origin_ledger, std::fs::Permissions::from_mode(0o444))
        .expect("read-only");
    if std::fs::OpenOptions::new()
        .append(true)
        .open(&origin_ledger)
        .is_ok()
    {
        eprintln!("ledger write-failure case skipped: this process bypasses file mode bits");
        return;
    }
    let pending = call_raw(&f.home, "reply", reply.clone());
    std::fs::set_permissions(&origin_ledger, std::fs::Permissions::from_mode(0o644))
        .expect("writable");
    assert!(!pending.ok);

    assert_eq!(
        call(&f.home, "message_upload_preflight", preflight.clone()).result["ready"],
        true
    );
    let recovered = call(&f.home, "reply", reply);
    assert_eq!(recovered.result["dst_event"]["group_id"], f.origin);
    assert_eq!(recovered.result["message_mode"], "mail");

    // A replay carries the reply op's result: local event, mode, far copy.
    let replay = call(&f.home, "message_upload_preflight", preflight.clone());
    assert_eq!(replay.result["duplicate"], true);
    for field in ["event", "dst_event", "message_mode"] {
        assert_eq!(
            replay.result["result"][field], recovered.result[field],
            "{field}"
        );
    }
    // Reusing the client_id for another parent conflicts, as the reply op does.
    let other = call(
        &f.home,
        "send",
        json!({"group_id":f.receiver,"by":"user","to":["user"],"text":"other","message_mode":"send"}),
    );
    let mut moved = preflight;
    moved["reply_to"] = other.result["event"]["id"].clone();
    assert_eq!(
        call_raw(&f.home, "message_upload_preflight", moved)
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("idempotency_conflict")
    );
}

#[test]
fn a_reply_to_an_own_outbound_message_continues_the_destination_thread_once() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question"
        }),
    );
    let source = sent.result["src_event"]["id"]
        .as_str()
        .expect("source")
        .to_owned();
    let copy = sent.result["dst_event"]["id"]
        .as_str()
        .expect("copy")
        .to_owned();
    // Mail names the same source without waking the paused receiver and
    // racing the ledger counts below with an unrelated delivery receipt.
    call(
        &f.home,
        "send",
        json!({
            "message_mode":"mail","group_id":f.receiver,"by":"user","to":["receiver"],"text":"forwarded",
            "src_group_id":f.origin,"src_event_id":source
        }),
    );
    let destination_ledger = f
        .store
        .ledger_path(&f.receiver)
        .expect("destination ledger");
    assert_eq!(
        ledger::find_relay(&destination_ledger, &source)
            .expect("relay")
            .map(|event| event.id),
        Some(copy.clone())
    );

    let reply = json!({
        "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "text":"follow-up","reply_to":source,"client_id":"own-outbound-reply"
    });
    // A reply in that thread takes a reply's modes.
    let mut asking = reply.clone();
    asking["message_mode"] = json!("request_reply");
    asking["client_id"] = json!("own-outbound-ask");
    let unchanged = (f.count(&f.origin), f.count(&f.receiver));
    let refused = call_raw(&f.home, "send_cross_group", asking);
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_message_mode")
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), unchanged);
    let first = call(&f.home, "send_cross_group", reply.clone());
    assert_eq!(first.result["dst_event"]["data"]["reply_to"], copy.as_str());
    assert_eq!(
        first.result["src_event"]["data"]["reply_to"],
        source.as_str()
    );
    assert_eq!(
        first.result["src_event"]["data"]["dst_reply_to"],
        copy.as_str()
    );

    let written = (f.count(&f.origin), f.count(&f.receiver));
    for _ in 0..2 {
        let retry = call(&f.home, "send_cross_group", reply.clone());
        assert_eq!(
            retry.result["dst_event"]["id"],
            first.result["dst_event"]["id"]
        );
        assert_eq!(
            retry.result["src_event"]["id"],
            first.result["src_event"]["id"]
        );
    }
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), written);

    let mut changed = reply.clone();
    changed["reply_to"] = first.result["src_event"]["id"].clone();
    let conflict = call_raw(&f.home, "send_cross_group", changed.clone());
    assert_eq!(
        conflict.error.as_ref().map(|error| error.code.as_str()),
        Some("idempotency_conflict")
    );
    changed["operation"] = json!("send_cross_group");
    changed["has_attachments"] = json!(true);
    let conflict = call_raw(&f.home, "message_upload_preflight", changed);
    assert_eq!(
        conflict.error.as_ref().map(|error| error.code.as_str()),
        Some("idempotency_conflict")
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), written);
}

#[test]
fn a_reply_to_an_own_outbound_message_without_its_delivered_copy_writes_nothing() {
    let f = fixture();
    let mut saved = cccc_contracts::Event::new("chat.message", &f.origin);
    saved.by = "user".into();
    saved.data = json!({
        "message_mode":"send","text":"Undelivered","to":["user"],
        "dst_group_id":f.receiver,"dst_to":["receiver"],"dst_message_mode":"send"
    })
    .as_object()
    .expect("source event fields")
    .clone();
    ledger::append(
        &f.store.ledger_path(&f.origin).expect("source ledger path"),
        &saved,
    )
    .expect("source only");
    // Only a manual forward exists on the far side; it is not the delivery.
    call(
        &f.home,
        "send",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"user","to":["receiver"],"text":"forwarded",
            "src_group_id":f.origin,"src_event_id":saved.id
        }),
    );
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let mut reply = json!({
        "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user","to":["receiver"],
        "text":"follow-up","reply_to":saved.id,"client_id":"undelivered-parent"
    });
    let refused = call_raw(&f.home, "send_cross_group", reply.clone());
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("reply_target_unavailable")
    );
    reply["operation"] = json!("send_cross_group");
    reply["has_attachments"] = json!(true);
    let refused = call_raw(&f.home, "message_upload_preflight", reply);
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("reply_target_unavailable")
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
}

#[test]
fn replies_to_a_file_only_cross_group_message_quote_its_file_on_both_sides() {
    let f = fixture();
    let blob = blobs::store(&f.home, &f.origin, b"png bytes").expect("blob");
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],
            "attachments":[{"path":blob.path,"kind":"file","mime_type":"image/png","title":"shot.png"}]
        }),
    );
    let answer = call(
        &f.home,
        "reply",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"receiver",
            "reply_to":sent.result["dst_event"]["id"],"text":"seen"
        }),
    );
    let follow_up = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"reply_to":sent.result["src_event"]["id"],"text":"thanks"
        }),
    );
    // Each result names the caller's record src_event and the far copy dst_event.
    for reply in [&answer, &follow_up] {
        for side in ["src_event", "dst_event"] {
            assert_eq!(
                reply.result[side]["data"]["quote_text"], "shot.png",
                "{side}"
            );
        }
    }
    assert_eq!(
        follow_up.result["dst_event"]["data"]["reply_to"],
        sent.result["dst_event"]["id"]
    );
}

#[test]
fn a_connect_record_with_the_same_client_id_is_not_a_partial_local_relay() {
    let f = fixture();
    let mut saved = cccc_contracts::Event::new("chat.message", &f.origin);
    saved.by = "user".into();
    saved.data = json!({
        "client_id":"shared","message_mode":"send","text":"To a peer","to":["user"],
        "dst_group_id":f.receiver,"dst_instance_id":"peer","dst_to":["receiver"],
        "dst_message_mode":"send","connect_message":{}
    })
    .as_object()
    .expect("source event fields")
    .clone();
    ledger::append(
        &f.store.ledger_path(&f.origin).expect("source ledger path"),
        &saved,
    )
    .expect("connect record");
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let mut send = json!({
        "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
        "to":["receiver"],"text":"To a peer","client_id":"shared"
    });
    let refused = call_raw(&f.home, "send_cross_group", send.clone());
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("idempotency_conflict")
    );
    send["operation"] = json!("send_cross_group");
    send["has_attachments"] = json!(true);
    let refused = call_raw(&f.home, "message_upload_preflight", send);
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("idempotency_conflict")
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
}

#[test]
fn a_cross_group_reply_does_not_reach_a_new_member_reusing_the_original_id() {
    let f = fixture();
    let readd = |group: &str, id: &str| {
        for op in ["actor_remove", "actor_add"] {
            call(
                &f.home,
                op,
                json!({"group_id":group,"actor_id":id,"by":"user"}),
            );
        }
    };
    let refused = |op: &str, args: Value, id: &str| {
        let before = (f.count(&f.origin), f.count(&f.receiver));
        let error = call_raw(&f.home, op, args).error.expect("reply rejected");
        assert_eq!(error.code, "invalid_recipient", "{op}");
        let reason = format!("earlier registration of {id}.");
        assert!(error.message.contains(&reason), "{op}: {}", error.message);
        assert!(error.message.contains("new message without reply_to"));
        assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before, "{op}");
    };

    // Our own outbound message: its recipient was replaced since.
    let outbound = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question"
        }),
    );
    readd(&f.receiver, "receiver");
    // The member's ID and its `@` form resolve to the same replaced registration.
    for token in ["receiver", "@receiver"] {
        let follow_up = json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":[token],"text":"follow-up","reply_to":outbound.result["src_event"]["id"]
        });
        refused("send_cross_group", follow_up.clone(), "receiver");
        let mut upload = follow_up;
        upload["operation"] = json!("send_cross_group");
        upload["has_attachments"] = json!(true);
        refused("message_upload_preflight", upload, "receiver");
    }

    // An incoming message: its author was replaced since.
    call(
        &f.home,
        "actor_add",
        json!({"group_id":f.origin,"actor_id":"asker","by":"user"}),
    );
    let incoming = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"asker",
            "to":["receiver"],"text":"question"
        }),
    );
    readd(&f.origin, "asker");
    for to in [None, Some(format!("{}::@asker", f.origin))] {
        let mut answer = json!({
            "message_mode":"send","group_id":f.receiver,"by":"receiver",
            "reply_to":incoming.result["dst_event"]["id"],"text":"answer"
        });
        if let Some(to) = to {
            answer["to"] = json!([to]);
        }
        refused("reply", answer.clone(), "asker");
        let mut upload = answer;
        upload["operation"] = json!("reply");
        upload["has_attachments"] = json!(true);
        refused("message_upload_preflight", upload, "asker");
    }
}

#[test]
fn only_the_delivered_copy_routes_a_reply_back_to_its_origin() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "message_mode":"send","group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"question"
        }),
    );
    let forward = call(
        &f.home,
        "send",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"user","to":["receiver"],"text":"forwarded",
            "src_group_id":f.origin,"src_event_id":sent.result["src_event"]["id"]
        }),
    );
    let origin_user = format!("{}::user", f.origin);
    let before = (f.count(&f.origin), f.count(&f.receiver));
    let refused = call_raw(
        &f.home,
        "reply",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"receiver","to":[origin_user],
            "reply_to":forward.result["event"]["id"],"text":"answer"
        }),
    );
    assert_eq!(
        refused.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_recipient")
    );
    assert_eq!((f.count(&f.origin), f.count(&f.receiver)), before);
    let reply = call(
        &f.home,
        "reply",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"receiver","to":[origin_user],
            "reply_to":sent.result["dst_event"]["id"],"text":"answer"
        }),
    );
    assert_eq!(reply.result["dst_event"]["group_id"], f.origin.as_str());
    assert_eq!(
        reply.result["dst_event"]["data"]["reply_to"],
        sent.result["src_event"]["id"]
    );
}

#[test]
fn a_manual_forward_does_not_take_a_cancellation_meant_for_the_delivered_copy() {
    let f = fixture();
    let sent = call(
        &f.home,
        "send_cross_group",
        json!({
            "group_id":f.origin,"dst_group_id":f.receiver,"by":"user",
            "to":["receiver"],"text":"please answer","message_mode":"request_reply"
        }),
    );
    let source = sent.result["src_event"]["id"].clone();
    call(
        &f.home,
        "send",
        json!({
            "message_mode":"send","group_id":f.receiver,"by":"user","to":["receiver"],"text":"forwarded",
            "src_group_id":f.origin,"src_event_id":source
        }),
    );
    let cancelled = call(
        &f.home,
        "reply_request_cancel",
        json!({"group_id":f.origin,"source_event_id":source,"by":"user"}),
    );
    assert_eq!(cancelled.result["propagation"]["transport"], "local");
    assert_eq!(
        cancelled.result["propagation"]["event"]["data"]["source_event_id"],
        sent.result["dst_event"]["id"]
    );
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = call_raw(home, op, args);
    assert!(response.ok, "{op} failed: {:?}", response.error);
    response
}

fn call_raw(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}
