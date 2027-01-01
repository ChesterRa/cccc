#![cfg(unix)]

use cccc_client::DaemonClient;
use cccc_contracts::{DaemonRequest, DaemonResponse, Event};
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};
use std::time::Duration;

#[tokio::test]
async fn serializes_delivery_and_keeps_read_as_a_separate_fact() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    let daemon = tokio::spawn(cccc_daemon::run(home.clone()));
    wait_until(|| cccc_daemon::DaemonPaths::new(home.clone()).address.exists()).await;
    let client = DaemonClient::new(home.clone());
    let created = daemon_call(
        &client,
        "group_create",
        json!({"title":"message-delivery-test","by":"user"}),
    )
    .await;
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project scope");
    daemon_call(
        &client,
        "attach",
        json!({"group_id":group_id,"path":project,"by":"user"}),
    )
    .await;
    daemon_call(
        &client,
        "group_preamble_set",
        json!({"group_id":group_id,"content":"Use the CCCC delivery protocol.","by":"user"}),
    )
    .await;
    daemon_call(
        &client,
        "actor_add",
        json!({
            "group_id":group_id,
            "actor_id":"peer1",
            "runtime":"custom",
            "submit":"newline",
            "command":["sh","-c","stty -echo -icanon min 1 time 0; IFS= read -r preamble; IFS= read -r first; IFS= read -r second; IFS= read -r third; IFS= read -r fourth; printf 'PREAMBLE:%s\\nFIRST:%s\\nSECOND:%s\\nTHIRD:%s\\nFOURTH:%s' \"$preamble\" \"$first\" \"$second\" \"$third\" \"$fourth\"; sleep 30"],
            "by":"user"
        }),
    )
    .await;
    daemon_call(
        &client,
        "actor_start",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    )
    .await;

    let first = daemon_call(
        &client,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"one",
            "message_mode":"send"
        }),
    )
    .await;
    let second = daemon_call(
        &client,
        "tracked_send",
        json!({"group_id":group_id,"by":"user","to":["peer1"],"text":"two"}),
    )
    .await;
    let notify = daemon_call(
        &client,
        "system_notify",
        json!({"group_id":group_id,"by":"system","to":["peer1"],"text":"notice"}),
    )
    .await;
    let reply = daemon_call(
        &client,
        "reply",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":["peer1"],
            "reply_to":first.result["event"]["id"],
            "text":"fix it"
        }),
    )
    .await;
    assert_eq!(first.result["message_mode"], "send");
    assert_eq!(second.result["message_mode"], "send");
    assert!(notify.result.get("delivery").is_none());
    assert_eq!(notify.result["event"]["data"]["im_visibility"], "internal");
    assert_eq!(reply.result["message_mode"], "send");
    let first_event_id = first.result["event"]["id"]
        .as_str()
        .expect("first event id");
    let second_event_id = second.result["event"]["id"]
        .as_str()
        .expect("second event id");
    let reply_event_id = reply.result["event"]["id"]
        .as_str()
        .expect("reply event id");

    // The envelope carries the event's original timestamp to the second.
    let sent = |result: &Map<String, Value>| {
        let ts = result["event"]["ts"].as_str().expect("event ts");
        format!("{}Z", &ts[..19])
    };
    let (first_sent, second_sent) = (sent(&first.result), sent(&second.result));
    let (notify_sent, reply_sent) = (sent(&notify.result), sent(&reply.result));

    wait_for(
        &client,
        &group_id,
        &format!("[event_id={reply_event_id} sent={reply_sent}]"),
    )
    .await;
    let tail = daemon_call(
        &client,
        "terminal_tail",
        json!({"group_id":group_id,"actor_id":"peer1","strip_ansi":false}),
    )
    .await;
    let text = tail.result["text"].as_str().unwrap_or_default();
    assert!(text.contains("PREAMBLE:[CCCC] You are peer1"));
    assert!(text.contains(&format!(
        "FIRST:[cccc] user → peer1 [event_id={first_event_id} sent={first_sent}]: one"
    )));
    assert!(text.contains(&format!(
        "SECOND:[cccc] user → peer1 [event_id={second_event_id} sent={second_sent}]: two"
    )));
    assert!(text.contains(&format!(
        "THIRD:[cccc] SYSTEM (info) [sent={notify_sent}]: notice"
    )));
    assert!(text.contains(&format!(
        "FOURTH:[cccc] user → peer1 (reply:{}) [event_id={reply_event_id} sent={reply_sent}]",
        &first_event_id[..8]
    )));
    assert!(text.contains("> \"one\": fix it"));

    let inbox = daemon_call(
        &client,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":10}),
    )
    .await;
    assert_eq!(inbox.result["messages"], json!([]));
    assert!(inbox.result["event"].is_null());
    let empty = daemon_call(
        &client,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    )
    .await;
    assert_eq!(empty.result["messages"], json!([]));

    daemon_call(&client, "shutdown", json!({})).await;
    tokio::time::timeout(Duration::from_secs(5), daemon)
        .await
        .expect("daemon shutdown timeout")
        .expect("daemon task")
        .expect("daemon result");
}

#[tokio::test]
async fn foreman_role_start_after_removal_delivers_only_unsettled_messages() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    let daemon = tokio::spawn(cccc_daemon::run(home.clone()));
    wait_until(|| cccc_daemon::DaemonPaths::new(home.clone()).address.exists()).await;
    let client = DaemonClient::new(home.clone());
    let created = daemon_call(
        &client,
        "group_create",
        json!({"title":"foreman succession","by":"user"}),
    )
    .await;
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project scope");
    daemon_call(
        &client,
        "attach",
        json!({"group_id":group_id,"path":project,"by":"user"}),
    )
    .await;
    let receiver = r#"stty -echo -icanon min 1 time 0; while IFS= read -r line; do printf 'RECEIVED:%s\n' "$line"; done"#;
    for actor_id in ["lead", "peer1", "sender"] {
        daemon_call(
            &client,
            "actor_add",
            json!({
                "group_id":group_id,"actor_id":actor_id,"runtime":"custom",
                "submit":"newline","command":["sh","-c",receiver],"by":"user",
            }),
        )
        .await;
    }
    let group_args = json!({"group_id":group_id,"by":"user"});
    daemon_call(&client, "group_start", group_args.clone()).await;
    let mut seen_by_lead = Vec::new();
    for text in ["settled first", "settled second", "settled third"] {
        let sent = daemon_call(
            &client,
            "send",
            json!({"group_id":group_id,"by":"user","text":text,"message_mode":"send"}),
        )
        .await;
        assert_eq!(sent.result["event"]["data"]["to"], json!(["@foreman"]));
        seen_by_lead.push(
            sent.result["event"]["id"]
                .as_str()
                .expect("source id")
                .to_owned(),
        );
    }
    let store = GroupStore::new(home).expect("store");
    let path = store.ledger_path(group_id).expect("ledger path");
    let receipts = || ledger::read_all(&path).expect("ledger");
    let original_ids = seen_by_lead.iter().map(String::as_str).collect::<Vec<_>>();
    wait_for_role_acceptance(&path, "lead", &original_ids).await;
    assert!(!receipts().iter().any(|event| {
        event.kind == "runtime.delivery"
            && event.data["actor_id"] == "peer1"
            && event.data["source_event_id"]
                .as_str()
                .is_some_and(|id| original_ids.contains(&id))
    }));

    let mail = daemon_call(
        &client,
        "send",
        json!({"group_id":group_id,"by":"user","text":"read by the former Foreman","message_mode":"mail"}),
    )
    .await;
    let mail_id = mail.result["event"]["id"].as_str().expect("mail id");
    let read = daemon_call(
        &client,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"lead","by":"lead"}),
    )
    .await;
    assert_eq!(read.result["messages"][0]["id"], mail_id);

    daemon_call(&client, "group_stop", group_args.clone()).await;
    // An agent can leave work for the Foreman without starting the stopped Group.
    let pending = daemon_call(
        &client,
        "send",
        json!({
            "group_id":group_id,"by":"sender","to":["@foreman"],"message_mode":"send",
            "text":"still waiting","insight":"The next Foreman should receive this work.",
        }),
    )
    .await;
    let waiting_id = pending.result["event"]["id"].as_str().expect("waiting id");
    assert!(!receipts().iter().any(|event| {
        event.kind == "runtime.delivery" && event.data["source_event_id"] == waiting_id
    }));
    daemon_call(
        &client,
        "actor_remove",
        json!({"group_id":group_id,"actor_id":"lead","by":"user"}),
    )
    .await;
    assert!(receipts().iter().any(|event| {
        event.kind == "group.foreman_change"
            && event.data["from"] == "lead"
            && event.data["to"] == "peer1"
    }));
    daemon_call(&client, "group_start", group_args.clone()).await;
    wait_for(&client, group_id, waiting_id).await;
    wait_for_role_acceptance(&path, "peer1", &[waiting_id]).await;
    let text = daemon_call(
        &client,
        "terminal_tail",
        json!({"group_id":group_id,"actor_id":"peer1","strip_ansi":true}),
    )
    .await;
    let text = text.result["text"].as_str().expect("successor output");
    assert!(text.contains("still waiting"));
    let replayed = receipts()
        .into_iter()
        .filter(|event| {
            event.kind == "runtime.delivery"
                && event.data["actor_id"] == "peer1"
                && matches!(event.data["state"].as_str(), Some("claimed" | "accepted"))
        })
        .filter_map(|event| {
            let id = event.data["source_event_id"].as_str()?;
            seen_by_lead
                .iter()
                .any(|settled| settled == id)
                .then(|| id.to_owned())
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        replayed.is_empty(),
        "successor re-claimed settled sources: {replayed:?}"
    );
    assert!(seen_by_lead.iter().all(|id| !text.contains(id)));

    let first = &seen_by_lead[0];
    let status_args = json!({"group_id":group_id,"event_ids":[first,mail_id]});
    let before = daemon_call(&client, "ledger_statuses", status_args.clone()).await;
    let before = &before.result["statuses"];
    assert_eq!(before[first]["obligation_status"], json!({}));
    assert_eq!(before[mail_id]["read_status"]["peer1"], false);
    let unread = daemon_call(
        &client,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    )
    .await;
    assert_eq!(unread.result["messages"][0]["id"], mail_id);

    daemon_call(
        &client,
        "message_deliver",
        json!({"group_id":group_id,"actor_ids":["peer1"],"source_event_id":first,"by":"user"}),
    )
    .await;
    wait_for(&client, group_id, first).await;
    wait_for_role_acceptance(&path, "peer1", &[first]).await;
    let after = daemon_call(&client, "ledger_statuses", status_args).await;
    assert_eq!(
        after.result["statuses"][first]["obligation_status"]["peer1"]["delivery_state"],
        "accepted"
    );
    daemon_call(&client, "group_stop", group_args).await;
    daemon_call(&client, "shutdown", json!({})).await;
    tokio::time::timeout(Duration::from_secs(5), daemon)
        .await
        .expect("daemon shutdown timeout")
        .expect("daemon task")
        .expect("daemon result");
}

async fn wait_for_role_acceptance(path: &std::path::Path, actor: &str, source_ids: &[&str]) {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let events = ledger::read_all(path).expect("ledger");
            if source_ids.iter().all(|id| {
                events.iter().any(|event| {
                    event.kind == "runtime.delivery"
                        && event.data["actor_id"] == actor
                        && event.data["source_event_id"] == *id
                        && event.data["state"] == "accepted"
                })
            }) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{actor} did not accept {source_ids:?}"));
}

fn role_inbox_fixture() -> (
    tempfile::TempDir,
    HomeLayout,
    cccc_core::GroupDoc,
    std::path::PathBuf,
) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("role inbox", "").expect("group");
    let path = store.ledger_path(&group.group_id).expect("ledger");
    for actor_id in ["lead", "peer1", "sender"] {
        let actor = cccc_core::actors::add(&mut group, cccc_contracts::Actor::new(actor_id))
            .expect("actor");
        role_inbox_event(&group, &path, "actor.add", json!({"actor":actor}));
    }
    store.save(&group).expect("save group");
    (temp, home, group, path)
}

fn role_inbox_event(
    group: &cccc_core::GroupDoc,
    path: &std::path::Path,
    kind: &str,
    data: Value,
) -> Event {
    let mut event = Event::new(kind, &group.group_id);
    event.by = if kind == "chat.message" {
        "user"
    } else {
        "system"
    }
    .into();
    event.data = data.as_object().expect("event data").clone();
    ledger::append(path, &event).expect("append event");
    event
}

#[test]
fn foreman_role_pending_preserves_the_audience_in_a_stable_roster() {
    let (_temp, home, group, path) = role_inbox_fixture();
    let send = |to: &[&str], mode: &str| {
        role_inbox_event(
            &group,
            &path,
            "chat.message",
            json!({"to":to,"message_mode":mode,"text":"fixture"}),
        )
        .id
    };
    let already_delivered = send(&["@foreman"], "send");
    role_inbox_event(
        &group,
        &path,
        "runtime.delivery",
        json!({"actor_id":"lead","source_event_id":already_delivered,"state":"accepted"}),
    );
    let foreman = send(&["@foreman"], "send");
    let peers = send(&["@peers"], "send");
    let everyone = send(&["@all"], "send");
    let direct = send(&["peer1"], "send");
    let mail = send(&["@foreman"], "mail");

    let pending = |actor| {
        cccc_core::inbox::pending_deliveries(&home, &group, actor, 40)
            .expect("pending")
            .into_iter()
            .map(|event| event.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pending("lead"), [foreman, everyone.clone()]);
    assert_eq!(pending("peer1"), [peers.clone(), everyone.clone(), direct]);
    assert_eq!(pending("sender"), [peers, everyone]);
    let unread = cccc_core::inbox::list_unread(&home, &group, "lead", 40).expect("mail");
    assert_eq!(
        unread.iter().map(|event| &event.id).collect::<Vec<_>>(),
        [&mail]
    );
}

#[test]
fn foreman_role_mixed_recipients_and_direct_notices_keep_their_own_routes() {
    let (_temp, home, group, path) = role_inbox_fixture();
    let mixed = role_inbox_event(
        &group,
        &path,
        "chat.message",
        json!({"to":["@foreman","peer1"],"message_mode":"send","text":"fixture"}),
    );
    // Peer acceptance settles only the direct recipient, leaving the Foreman pending.
    role_inbox_event(
        &group,
        &path,
        "runtime.delivery",
        json!({"actor_id":"peer1","source_event_id":mixed.id,"state":"accepted"}),
    );
    let primary = role_inbox_event(
        &group,
        &path,
        "system.notify",
        json!({"to":["@foreman"],"target_actor_id":"peer1","actor_id":"lead","text":"primary target"}),
    );
    let fallback = role_inbox_event(
        &group,
        &path,
        "system.notify",
        json!({"to":["@foreman"],"actor_id":"sender","text":"fallback target"}),
    );
    let pending = |actor| {
        cccc_core::inbox::pending_deliveries(&home, &group, actor, 40)
            .expect("pending")
            .into_iter()
            .map(|event| event.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pending("lead"), [mixed.id]);
    assert_eq!(pending("peer1"), [primary.id]);
    assert_eq!(pending("sender"), [fallback.id]);
}

#[test]
fn foreman_role_first_delivery_uses_only_settled_receipts_from_earlier_recipients() {
    let (_temp, home, mut group, path) = role_inbox_fixture();
    group.actors.remove(0);
    let mut expected = Vec::new();
    for (state, retryable, keep) in [
        ("accepted", None, false),
        ("ambiguous", None, false),
        ("withdrawn", None, false),
        ("failed", Some(false), false),
        ("failed", Some(true), true),
        ("failed", None, true),
        ("claimed", None, true),
    ] {
        let source = role_inbox_event(
            &group,
            &path,
            "chat.message",
            json!({"to":["@foreman","@foreman"],"message_mode":"send","text":"fixture"}),
        );
        let mut receipt = json!({"actor_id":"lead","source_event_id":source.id,"state":state});
        if let Some(retryable) = retryable {
            receipt["retryable"] = json!(retryable);
        }
        role_inbox_event(&group, &path, "runtime.delivery", receipt);
        if keep {
            expected.push(source.id);
        }
    }
    let notice = role_inbox_event(
        &group,
        &path,
        "system.notify",
        json!({"to":["@foreman"],"kind":"info","message":"fixture"}),
    );
    role_inbox_event(
        &group,
        &path,
        "runtime.delivery",
        json!({"actor_id":"lead","source_event_id":notice.id,"state":"accepted"}),
    );
    let pending = || {
        cccc_core::inbox::pending_deliveries(&home, &group, "peer1", 40)
            .expect("pending")
            .into_iter()
            .map(|event| event.id)
            .collect::<Vec<_>>()
    };
    let gap = || {
        cccc_core::inbox::unclaimed_or_unsubmitted_deliveries(&home, &group, "peer1", None, 40)
            .expect("gap")
            .into_iter()
            .map(|event| event.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pending(), expected);
    assert_eq!(gap(), expected);

    // Once this recipient has a receipt, its ordinary retry policy applies.
    role_inbox_event(
        &group,
        &path,
        "runtime.delivery",
        json!({"actor_id":"peer1","source_event_id":notice.id,"state":"failed","retryable":true}),
    );
    expected.push(notice.id);
    assert_eq!(pending(), expected);
    assert_eq!(gap(), expected);
}

#[test]
fn set_foreman_requires_a_stopped_group_and_a_user_selected_visible_member() {
    let (_temp, home, mut group, path) = role_inbox_fixture();
    let group_id = &group.group_id;
    let store = GroupStore::new(home.clone()).expect("store");
    let mut helper = cccc_contracts::Actor::new("helper");
    helper.internal_kind = Some("test-helper".into());
    group.actors.insert(0, helper);
    store.save(&group).expect("save internal actor");
    let set = |by, actor_id| {
        call_raw(
            &home,
            "group_set_foreman",
            json!({"group_id":group_id,"actor_id":actor_id,"by":by}),
        )
    };
    let error_code = |response: DaemonResponse| response.error.expect("rejected").code;
    assert_eq!(error_code(set("user", "peer1")), "group_not_stopped");
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    assert_eq!(error_code(set("lead", "peer1")), "permission_denied");
    assert_eq!(error_code(set("peer1", "peer1")), "permission_denied");
    let no_caller = call_raw(
        &home,
        "group_set_foreman",
        json!({"group_id":group_id,"actor_id":"peer1"}),
    );
    assert_eq!(error_code(no_caller), "permission_denied");
    for target in ["helper", "missing"] {
        assert_eq!(error_code(set("user", target)), "invalid_foreman_target");
    }
    let snapshot = store.load(group_id).expect("stopped group");
    let before = std::fs::read(&path).expect("ledger before no-op");
    let same = set("user", "lead");
    assert!(same.ok);
    assert_eq!(
        Value::Object(same.result),
        json!({
            "group_id":group_id,"changed":false,"previous_foreman_id":"lead","foreman_id":"lead",
        })
    );
    assert_eq!(store.load(group_id).expect("group after no-op"), snapshot);
    assert_eq!(std::fs::read(&path).expect("ledger after no-op"), before);

    if block_ledger_writes(&path) {
        let refused = set("user", "peer1");
        allow_ledger_writes(&path);
        assert!(!refused.ok, "ledger failure must reject the change");
        assert_eq!(store.load(group_id).expect("rolled back roster"), snapshot);
        assert_eq!(std::fs::read(&path).expect("rolled back ledger"), before);
    }
    let changed = set("user", "peer1");
    assert!(changed.ok, "{:?}", changed.error);
    assert_eq!(changed.result["changed"], true);
    assert_eq!(changed.result["previous_foreman_id"], "lead");
    assert_eq!(changed.result["foreman_id"], "peer1");
    let stored = store.load(group_id).expect("updated roster");
    assert_eq!(stored.state, cccc_contracts::GroupState::Stopped);
    assert_eq!(
        stored.actors,
        [0, 2, 1, 3].map(|i| snapshot.actors[i].clone()),
        "move one member and preserve the other actor records"
    );
    let events = ledger::read_all(&path).expect("ledger");
    let changes = events
        .iter()
        .filter(|event| event.kind == "group.foreman_change")
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].by, "user");
    assert_eq!(changes[0].data["from"], "lead");
    assert_eq!(changes[0].data["to"], "peer1");

    let edit = |kind| {
        call_raw(
            &home,
            "actor_update",
            json!({"group_id":group_id,"actor_id":"peer1","by":"user","patch":{"internal_kind":kind}}),
        )
    };
    assert_eq!(error_code(edit(json!("test-helper"))), "unsupported_field");
    let echoed = edit(Value::Null);
    assert!(echoed.ok, "echoing the existing classification is allowed");
    assert!(
        echoed.result["event"]["data"]["patch"]
            .as_object()
            .expect("update patch")
            .get("internal_kind")
            .is_none(),
        "the echo must not be recorded as a visibility edit"
    );
    assert_eq!(
        cccc_core::actors::effective_role(&store.load(group_id).expect("final roster"), "peer1"),
        Some(cccc_contracts::ActorRole::Foreman)
    );
}

#[test]
fn set_foreman_refuses_a_new_foreman_on_a_retired_runtime() {
    let (_temp, home, mut group, path) = role_inbox_fixture();
    let group_id = group.group_id.clone();
    let store = GroupStore::new(home.clone()).expect("store");
    // CCCC no longer starts Cursor; the Foreman and peer1 both still name it.
    for actor in group.actors.iter_mut().filter(|actor| actor.id != "sender") {
        actor.runtime = cccc_contracts::ActorRuntime::Cursor;
    }
    store.save(&group).expect("save retired runtimes");
    let set = |actor_id: &str| {
        call_raw(
            &home,
            "group_set_foreman",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        )
    };
    // A running Group is refused for that first, whoever is chosen.
    let running = set("peer1");
    assert_eq!(running.error.expect("running").code, "group_not_stopped");
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    let snapshot = store.load(&group_id).expect("stopped group");
    let before = std::fs::read(&path).expect("ledger before");
    let refused = set("peer1");
    assert_eq!(refused.error.expect("refused").code, "runtime_retired");
    assert_eq!(store.load(&group_id).expect("unchanged roster"), snapshot);
    assert_eq!(std::fs::read(&path).expect("ledger after"), before);
    // The Group keeps its Foreman, and can still be given one that starts.
    assert_eq!(set("lead").result["changed"], false);
    let changed = set("sender");
    assert!(changed.ok, "{:?}", changed.error);
    assert_eq!(changed.result["foreman_id"], "sender");
}

#[test]
fn set_foreman_waits_for_a_disabled_member_whose_terminal_is_running() {
    let (temp, home, group, _) = role_inbox_fixture();
    let group_id = &group.group_id;
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    GroupStore::new(home.clone())
        .expect("store")
        .mutate(group_id, |group| {
            group
                .actors
                .iter_mut()
                .find(|actor| actor.id == "sender")
                .expect("disabled member")
                .enabled = false;
            Ok(())
        })
        .expect("disable member");
    cccc_runtime::start(cccc_runtime::LaunchSpec {
        group_id: group_id.clone(),
        actor_id: "sender".into(),
        runner: cccc_contracts::RunnerKind::Pty,
        command: vec!["sleep".into(), "30".into()],
        cwd: temp.path().to_owned(),
        env: Default::default(),
        cols: 80,
        rows: 24,
    })
    .expect("fixture terminal");
    let args = json!({"group_id":group_id,"actor_id":"peer1","by":"user"});
    let rejected = call_raw(&home, "group_set_foreman", args.clone());
    cccc_runtime::stop(group_id, "sender").expect("stop fixture terminal");
    assert_eq!(
        rejected.error.expect("running actor must block").code,
        "group_not_stopped"
    );
    assert_eq!(
        call(&home, "group_set_foreman", args).result["changed"],
        true
    );
}

#[test]
fn stopped_foreman_changes_keep_unsettled_messages_from_each_peer_interval() {
    let (_temp, home, group, path) = role_inbox_fixture();
    let group_id = &group.group_id;
    let store = GroupStore::new(home.clone()).expect("store");
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    let set = |actor_id| {
        call(
            &home,
            "group_set_foreman",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        )
    };
    let send = |to: &[&str]| {
        role_inbox_event(
            &group,
            &path,
            "chat.message",
            json!({"to":to,"message_mode":"send","text":"fixture"}),
        )
        .id
    };
    let pending = || {
        let group = store.load(group_id).expect("current roster");
        cccc_core::inbox::pending_deliveries(&home, &group, "peer1", 40)
            .expect("pending")
            .into_iter()
            .map(|event| event.id)
            .collect::<Vec<_>>()
    };
    let before = send(&["@peers"]);
    assert_eq!(pending().as_slice(), std::slice::from_ref(&before));
    set("peer1");
    let during_first = send(&["@peers"]);
    let mixed = send(&["@foreman", "@peers"]);
    let named = send(&["@peers", "peer1"]);
    let everyone = send(&["@peers", "@all"]);
    let recorded = send(&["@peers"]);
    role_inbox_event(
        &group,
        &path,
        "runtime.delivery",
        json!({"actor_id":"peer1","source_event_id":recorded,"state":"failed","retryable":true}),
    );
    set("lead"); // Restore exactly the initial roster before the next read.
    assert_eq!(
        pending(),
        [
            before.clone(),
            mixed.clone(),
            named.clone(),
            everyone.clone(),
            recorded.clone(),
        ]
    );

    let between = send(&["@peers"]);
    set("peer1");
    let during_second = send(&["@peers"]);
    set("sender");
    let after = send(&["@peers"]);
    let expected = [
        before,
        mixed,
        named,
        everyone,
        recorded.clone(),
        between,
        after,
    ];
    assert_eq!(pending(), expected);

    let gap = cccc_core::inbox::unclaimed_or_unsubmitted_deliveries(
        &home,
        &store.load(group_id).expect("roster"),
        "peer1",
        None,
        40,
    )
    .expect("gap");
    assert_eq!(
        gap.iter().map(|event| &event.id).collect::<Vec<_>>(),
        expected.iter().collect::<Vec<_>>()
    );
    let status_ids = expected
        .iter()
        .chain([&during_first, &during_second])
        .collect::<Vec<_>>();
    let result = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":status_ids}),
    );
    let statuses = &result.result["statuses"];
    for id in &expected {
        assert!(statuses[id]["obligation_status"].get("peer1").is_some());
    }
    for id in [&during_first, &during_second] {
        assert!(statuses[id]["obligation_status"].get("peer1").is_none());
    }
    assert_eq!(
        statuses[&recorded]["obligation_status"]["peer1"]["delivery_state"],
        "failed"
    );
}

#[test]
fn a_legacy_visibility_edit_does_not_hide_pending_peer_messages() {
    let (_temp, home, mut group, path) = role_inbox_fixture();
    let group_id = &group.group_id;
    let store = GroupStore::new(home.clone()).expect("store");
    let mut helper = cccc_contracts::Actor::new("helper");
    helper.internal_kind = Some("test-helper".into());
    group.actors.insert(0, helper);
    store.save(&group).expect("save legacy roster");
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );

    let send = |text| {
        role_inbox_event(
            &group,
            &path,
            "chat.message",
            json!({"to":["@peers"],"message_mode":"send","text":text}),
        )
        .id
    };
    let recorded_tenure = send("while lead was Foreman");
    let legacy_visibility = |kind| {
        role_inbox_event(
            &group,
            &path,
            "actor.update",
            json!({"actor_id":"helper","patch":{"internal_kind":kind}}),
        );
    };
    legacy_visibility(Value::Null);
    let peer_message = send("while the previously hidden helper was Foreman");
    legacy_visibility(json!("test-helper"));

    call(
        &home,
        "group_set_foreman",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let roster = store.load(group_id).expect("current roster");
    let pending =
        cccc_core::inbox::pending_deliveries(&home, &roster, "lead", 40).expect("pending");
    assert_eq!(
        pending.iter().map(|event| &event.id).collect::<Vec<_>>(),
        [&peer_message]
    );

    let result = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[recorded_tenure,peer_message]}),
    );
    let statuses = &result.result["statuses"];
    assert!(
        statuses[&recorded_tenure]["obligation_status"]
            .get("lead")
            .is_none()
    );
    assert!(
        statuses[&peer_message]["obligation_status"]
            .get("lead")
            .is_some()
    );
}

#[test]
fn accepted_role_sends_keep_their_recipient_rows_after_foreman_changes() {
    let (_temp, home, group, path) = role_inbox_fixture();
    let group_id = &group.group_id;
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    let send_with_receipt = |selector, actor_id, state| {
        let source = role_inbox_event(
            &group,
            &path,
            "chat.message",
            json!({"to":[selector],"message_mode":"send","text":"fixture"}),
        );
        role_inbox_event(
            &group,
            &path,
            "runtime.delivery",
            json!({"actor_id":actor_id,"source_event_id":source.id,"state":state,"retryable":false}),
        );
        source.id
    };
    let foreman_send = send_with_receipt("@foreman", "lead", "accepted");
    let peer_send = send_with_receipt("@peers", "peer1", "accepted");
    let failed_send = send_with_receipt("@foreman", "lead", "failed");
    call(
        &home,
        "group_set_foreman",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let statuses = || {
        call(
            &home,
            "ledger_statuses",
            json!({"group_id":group_id,"event_ids":[foreman_send,peer_send,failed_send]}),
        )
        .result
    };
    let result = statuses();
    let rows = &result["statuses"];
    assert_eq!(
        rows[&foreman_send]["obligation_status"]["lead"]["delivery_state"],
        "accepted"
    );
    assert!(
        rows[&foreman_send]["obligation_status"]
            .get("peer1")
            .is_none()
    );
    assert_eq!(
        rows[&peer_send]["obligation_status"]["peer1"]["delivery_state"],
        "accepted"
    );
    assert!(
        rows[&failed_send]["obligation_status"]
            .get("lead")
            .is_none()
    );

    for operation in ["actor_remove", "actor_add"] {
        call(
            &home,
            operation,
            json!({"group_id":group_id,"actor_id":"lead","by":"user"}),
        );
    }
    assert!(
        statuses()["statuses"][&foreman_send]["obligation_status"]
            .get("lead")
            .is_none(),
        "a new registration with the same ID has no historical receipt row"
    );
}

#[test]
fn empty_recipients_follow_the_group_default_policy() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"default-recipient-test","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for actor_id in ["lead", "peer1"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }

    let default_send = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":[],"text":"foreman only",
            "message_mode":"send"
        }),
    );
    assert_eq!(
        default_send.result["event"]["data"]["to"],
        json!(["@foreman"])
    );

    call(
        &home,
        "group_settings_update",
        json!({"group_id":group_id,"by":"user","patch":{"default_send_to":"broadcast"}}),
    );
    let broadcast = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":[],"text":"everyone",
            "message_mode":"send"
        }),
    );
    assert_eq!(broadcast.result["event"]["data"]["to"], json!(["@all"]));

    let actor_message = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":[],"text":"status update",
            "message_mode":"send"
        }),
    );
    assert_eq!(actor_message.result["event"]["data"]["to"], json!(["@all"]));
}

#[test]
fn send_reply_and_inbox_enforce_audience_domains() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"audience-domain-test","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for actor_id in ["peer1", "peer2"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }

    let mail = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"read later",
            "message_mode":"mail"
        }),
    );
    assert_eq!(mail.result["event"]["data"]["message_mode"], "mail");
    let user_request = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"peer1","to":["user"],"text":"please decide",
            "message_mode":"request_reply"
        }),
    );

    for mode in ["send", "request_reply", "mail"] {
        let response = call_raw(
            &home,
            "send",
            json!({
                "group_id":group_id,"by":"peer1","to":["user","peer2"],
                "text":"split this audience","message_mode":mode
            }),
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("mixed_recipient_kinds")
        );
    }

    let mail_to_user = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"peer1","to":["user"],"text":"invalid mail",
            "message_mode":"mail"
        }),
    );
    assert_eq!(
        mail_to_user.error.as_ref().map(|error| error.code.as_str()),
        Some("mail_requires_actor_recipient")
    );

    let reply_mail_to_user = call_raw(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"peer1","to":["user"],
            "reply_to":user_request.result["event"]["id"],"text":"invalid reply mail",
            "message_mode":"mail"
        }),
    );
    assert_eq!(
        reply_mail_to_user
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("mail_requires_actor_recipient")
    );

    for op in ["inbox_peek", "inbox_read"] {
        let response = call_raw(
            &home,
            op,
            json!({"group_id":group_id,"actor_id":"user","by":"user"}),
        );
        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("invalid_inbox_recipient")
        );
    }
    let history = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"user","by":"user"}),
    );
    assert!(
        history.result["messages"]
            .as_array()
            .is_some_and(|messages| !messages.is_empty())
    );
}

#[test]
fn inbox_read_consumes_only_mail_in_append_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group_id = stopped_peer_group(&home, "consume inbox");
    let notify = call(
        &home,
        "system_notify",
        json!({
            "group_id":group_id,"by":"system","title":"notify first",
            "message":"notify first","target_actor_id":"peer1"
        }),
    );
    let mail = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"mail second",
            "message_mode":"mail"
        }),
    );

    let peek = call(
        &home,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":10}),
    );
    assert_eq!(
        peek.result["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|event| event["id"].as_str().expect("event id"))
            .collect::<Vec<_>>(),
        vec![mail.result["event"]["id"].as_str().expect("mail id")]
    );

    let first = call(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":1}),
    );
    assert_eq!(
        first.result["messages"][0]["id"],
        mail.result["event"]["id"]
    );
    assert_eq!(first.result["event"]["kind"], "mail.read");

    let second = call(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":10}),
    );
    assert_eq!(second.result["messages"], json!([]));
    assert!(second.result["event"].is_null());
    assert_eq!(
        first.result["cursor"]["event_id"],
        mail.result["event"]["id"]
    );
    assert_ne!(notify.result["event"]["id"], mail.result["event"]["id"]);

    let empty = call(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );
    assert_eq!(empty.result["messages"], json!([]));
    assert!(empty.result["event"].is_null());
}

#[test]
fn exact_message_history_is_visible_generation_scoped_and_non_consuming() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = stopped_peer_group(&home, "exact history");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer2","by":"user"}),
    );
    let body = "quoted \"message\" 界😀\n".repeat(1_000);
    let store = GroupStore::new(home.clone()).expect("store");
    let path = store.ledger_path(&group_id).expect("ledger");
    // A user send would wake the stopped Group and race the ledger snapshots.
    let append = |to: &str, text: &str, mode: &str| {
        let mut event = Event::new("chat.message", &group_id);
        event.by = "user".into();
        event.data = json!({"to":[to],"text":text,"message_mode":mode})
            .as_object()
            .expect("data")
            .clone();
        ledger::append(&path, &event).expect("fixture event");
        event.id
    };
    let old_id = append("peer1", &body, "request_reply");
    let private_id = append("peer2", "other Actor only", "send");
    for _ in 0..110 {
        append("peer1", "newer", "send");
    }
    let before = std::fs::read(&path).expect("ledger before read");
    let exact = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":old_id}),
    );
    assert_eq!(exact.result["messages"].as_array().map(Vec::len), Some(1));
    assert_eq!(exact.result["messages"][0]["data"]["text"], body);
    assert!(
        exact.result["delivery_text"]
            .as_str()
            .expect("rendered message")
            .contains(&body)
    );
    assert_eq!(exact.result["has_more"], false);
    assert_eq!(std::fs::read(&path).expect("ledger after read"), before);
    let notice = call(
        &home,
        "system_notify",
        json!({
            "group_id":group_id,"by":"system","title":"notice","message":"Complete system guidance",
            "target_actor_id":"peer1"
        }),
    );
    let exact_notice = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":notice.result["event"]["id"]}),
    );
    assert_eq!(exact_notice.result["messages"][0]["kind"], "system.notify");
    assert!(
        exact_notice.result["delivery_text"]
            .as_str()
            .expect("notice text")
            .contains("Complete system guidance")
    );
    for event_id in [json!(private_id), json!("missing")] {
        let denied = call_raw(
            &home,
            "message_history",
            json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":event_id}),
        );
        assert_eq!(denied.error.expect("not visible").code, "event_not_found");
    }
    let conflict = call_raw(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":old_id,"limit":1}),
    );
    assert_eq!(
        conflict.error.expect("exclusive exact lookup").code,
        "invalid_args"
    );
    call(
        &home,
        "actor_remove",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let stale = call_raw(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":old_id}),
    );
    assert_eq!(stale.error.expect("old generation").code, "event_not_found");
}

#[tokio::test]
async fn a_reply_retry_must_name_the_recorded_parent_before_upload_or_send() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = stopped_peer_group(&home, "reply retries");
    let path = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger");
    let send = |by: &str, to: &str, key: &str| {
        let sent = call(
            &home,
            "send",
            json!({
                "group_id":group_id,"by":by,"to":[to],"text":key,
                "client_id":key,"message_mode":"send"
            }),
        );
        sent.result["event"]["id"]
            .as_str()
            .expect("sent")
            .to_owned()
    };
    let first = send("user", "peer1", "first");
    let second = send("user", "peer1", "second");
    send("peer1", "user", "standalone");
    let args = json!({
        "group_id":group_id,"by":"peer1","reply_to":first,"text":"original","client_id":"answer"
    });
    let original = call(&home, "reply", args.clone());
    assert_eq!(original.result["event"]["data"]["reply_to"], first);

    // A stored Connect record keeps its own replay rules. A local key cannot
    // be reused to reply to that record even before Connect routing starts.
    let mut remote = Event::new("chat.message", &group_id);
    remote.by = "peer1".into();
    remote.data = json!({
        "client_id":"remote","message_mode":"send","connect_message":{},
        "dst_instance_id":"other","dst_group_id":"g_remote","text":"outbound"
    })
    .as_object()
    .expect("data")
    .clone();
    ledger::append(&path, &remote).expect("Connect fixture");
    // Let both parent deliveries fail in this group without a project root.
    // Their background receipts must not race the ledger comparison below.
    wait_until(|| {
        let events = ledger::read_all(&path).expect("delivery receipts");
        [first.as_str(), second.as_str()].into_iter().all(|id| {
            events.iter().any(|event| {
                event.kind == "runtime.delivery"
                    && event.data["source_event_id"] == id
                    && event.data["state"] == "failed"
            })
        })
    })
    .await;
    let before = std::fs::read(&path).expect("ledger before retries");
    for op in ["reply", "message_upload_preflight"] {
        let retry = |key: &str, parent: &str| {
            let mut request = args.clone();
            request["client_id"] = json!(key);
            request["reply_to"] = json!(parent);
            if parent == first {
                request["text"] = json!("edited");
            }
            if op == "message_upload_preflight" {
                request["operation"] = json!("reply");
                request["has_attachments"] = json!(true);
            }
            call_raw(&home, op, request)
        };
        for (key, parent) in [
            ("answer", &second),
            ("standalone", &second),
            ("answer", &remote.id),
        ] {
            let error = retry(key, parent).error.expect("different reply target");
            assert_eq!(error.code, "idempotency_conflict");
            assert_eq!(
                error.message,
                "client_id was already accepted for a different reply target"
            );
        }
        let missing = retry("answer", "missing-parent")
            .error
            .expect("missing parent");
        assert_eq!(missing.code, "event_not_found");
        for (key, expected) in [
            ("answer", &original.result["event"]),
            ("remote", &json!(remote)),
        ] {
            let replay = retry(key, &first);
            assert_eq!(replay.result["duplicate"], true);
            let result = if op == "reply" {
                &replay.result
            } else {
                assert_eq!(replay.result["ready"], false);
                replay.result["result"]
                    .as_object()
                    .expect("duplicate result")
            };
            assert_eq!(&result["event"], expected);
        }
    }
    assert_eq!(std::fs::read(&path).expect("ledger after retries"), before);
}

#[test]
fn short_event_ids_resolve_only_among_events_the_caller_can_read() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = stopped_peer_group(&home, "short ids");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer2","by":"user"}),
    );
    let path = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger");
    // Fixed IDs make shared prefixes deterministic.
    let append = |id: &str, to: &str, text: &str| {
        let mut event = Event::new("chat.message", &group_id);
        event.id = id.into();
        event.by = "user".into();
        event.data = json!({"to":[to],"text":text,"message_mode":"send"})
            .as_object()
            .expect("data")
            .clone();
        ledger::append(&path, &event).expect("fixture event");
    };
    let first = format!("abcdef01{}", "a".repeat(24));
    let second = format!("abcdef01{}", "b".repeat(24));
    let hidden = format!("abcdef02{}", "c".repeat(24));
    let shadowed = format!("fedcba98{}", "d".repeat(24));
    let visible = format!("fedcba98{}", "e".repeat(24));
    append(&first, "peer1", "first");
    append(&second, "peer1", "second");
    append(&hidden, "peer2", "hidden");
    append(&shadowed, "peer2", "other Actor only");
    append(&visible, "peer1", "visible");
    let read = |event_id: &str| {
        call_raw(
            &home,
            "message_history",
            json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","event_id":event_id}),
        )
    };

    let unique = read(&first[..9]);
    assert_eq!(unique.result["messages"][0]["id"], first.as_str());
    // An event the caller cannot read neither matches nor makes a prefix ambiguous.
    assert_eq!(
        read("fedcba98").result["messages"][0]["id"],
        visible.as_str()
    );
    let ambiguous = read("abcdef01").error.expect("two readable matches");
    assert_eq!(ambiguous.code, "event_id_ambiguous");
    assert!(ambiguous.message.contains(&first) && ambiguous.message.contains(&second));
    assert!(!ambiguous.message.contains(&hidden));
    for denied in [
        "abcdef02",
        "abcdef0",
        "ABCDEF01A",
        format!("{first}0").as_str(),
    ] {
        assert_eq!(
            read(denied).error.expect("not resolvable").code,
            "event_not_found",
            "{denied}"
        );
    }

    let before = std::fs::read(&path).expect("ledger before");
    let rejected = call_raw(
        &home,
        "reply",
        json!({"group_id":group_id,"by":"peer1","reply_to":"abcdef01","text":"which one?"}),
    );
    assert_eq!(
        rejected.error.expect("ambiguous parent").code,
        "event_id_ambiguous"
    );
    assert_eq!(std::fs::read(&path).expect("ledger after"), before);
    // The user's ports always send full IDs; a short one is not resolved for them.
    let user_short = call_raw(
        &home,
        "reply",
        json!({"group_id":group_id,"by":"user","to":["peer1"],"reply_to":&first[..9],"text":"hi"}),
    );
    assert_eq!(
        user_short.error.expect("user needs the full ID").code,
        "event_not_found"
    );

    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"peer1","reply_to":&first[..9],
            "text":"answer","client_id":"short-parent-retry"
        }),
    );
    assert_eq!(reply.result["event"]["data"]["reply_to"], first.as_str());
    // A retry naming the full parent is the same logical reply.
    let retry = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"peer1","reply_to":first,
            "text":"answer","client_id":"short-parent-retry"
        }),
    );
    assert_eq!(retry.result["event"]["id"], reply.result["event"]["id"]);
    let preflight = call(
        &home,
        "message_upload_preflight",
        json!({
            "group_id":group_id,"by":"peer1","operation":"reply","reply_to":&first[..9],
            "has_attachments":true,"client_id":"short-parent-retry"
        }),
    );
    assert_eq!(preflight.result["duplicate"], true);
    assert_eq!(
        preflight.result["result"]["event"]["id"],
        reply.result["event"]["id"]
    );

    call(
        &home,
        "actor_remove",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    assert_eq!(
        read(&visible[..8]).error.expect("old generation").code,
        "event_not_found"
    );
}

#[test]
fn message_history_pages_and_filters_without_consuming_mail() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group_id = stopped_peer_group(&home, "message history");
    let direct = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"direct update",
            "message_mode":"send"
        }),
    );
    let requested = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"please answer",
            "message_mode":"request_reply"
        }),
    );
    let mail = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"read later",
            "message_mode":"mail"
        }),
    );

    let first_page = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":2}),
    );
    assert_eq!(
        first_page.result["messages"]
            .as_array()
            .expect("history")
            .iter()
            .map(|event| event["id"].as_str().expect("event id"))
            .collect::<Vec<_>>(),
        vec![
            mail.result["event"]["id"].as_str().expect("mail id"),
            requested.result["event"]["id"]
                .as_str()
                .expect("requested id")
        ]
    );
    assert_eq!(first_page.result["has_more"], true);

    let older = call(
        &home,
        "message_history",
        json!({
            "group_id":group_id,"actor_id":"peer1","by":"peer1",
            "before_event_id":mail.result["event"]["id"],"limit":10
        }),
    );
    assert_eq!(
        older.result["messages"]
            .as_array()
            .expect("older history")
            .iter()
            .map(|event| event["id"].as_str().expect("event id"))
            .collect::<Vec<_>>(),
        vec![
            requested.result["event"]["id"]
                .as_str()
                .expect("requested id"),
            direct.result["event"]["id"].as_str().expect("direct id")
        ]
    );
    assert_eq!(older.result["has_more"], false);

    let searched = call(
        &home,
        "message_history",
        json!({
            "group_id":group_id,"actor_id":"peer1","by":"peer1",
            "query":"PLEASE ANSWER","limit":10
        }),
    );
    assert_eq!(
        searched.result["messages"][0]["id"],
        requested.result["event"]["id"]
    );
    assert_eq!(
        searched.result["messages"].as_array().map(Vec::len),
        Some(1)
    );

    let inbox = call(
        &home,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );
    assert_eq!(
        inbox.result["messages"][0]["id"],
        mail.result["event"]["id"]
    );
    assert_eq!(inbox.result["messages"].as_array().map(Vec::len), Some(1));
}

#[test]
fn inbox_read_rejects_a_non_object_cursor_document_without_overwriting_it() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group_id = stopped_peer_group(&home, "malformed cursor");
    call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1"],"text":"read me",
            "message_mode":"mail"
        }),
    );
    let cursor_path = GroupStore::new(home.clone())
        .expect("store")
        .state_dir(&group_id)
        .expect("state dir")
        .join("read_cursors.json");
    std::fs::write(&cursor_path, b"[]").expect("non-object cursor fixture");

    let response = call_raw(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );

    assert!(!response.ok);
    assert_eq!(
        std::fs::read_to_string(cursor_path).expect("preserved cursor document"),
        "[]"
    );
}

#[test]
fn actor_generation_bounds_inbox_read_and_reply_status() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"actor generation order","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(
        &home,
        "group_stop",
        json!({"group_id":group_id,"by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    let ledger_path = store.ledger_path(&group_id).expect("ledger");
    let message = |timestamp: &str, text: &str, mode: &str| {
        let mut event = Event::new("chat.message", &group_id);
        event.ts = timestamp.into();
        event.by = "user".into();
        event.data = json!({
            "text":text,"to":["peer1"],"message_mode":mode
        })
        .as_object()
        .cloned()
        .expect("message data");
        event
    };
    let before_actor = message("2999-01-01T00:00:00Z", "before actor", "mail");
    ledger::append(&ledger_path, &before_actor).expect("pre-actor append");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let after_actor = message("2000-01-01T00:00:00Z", "after actor", "mail");
    ledger::append(&ledger_path, &after_actor).expect("post-actor append");
    let reply_request = message("1999-01-01T00:00:00Z", "reply after actor", "request_reply");
    ledger::append(&ledger_path, &reply_request).expect("reply request append");

    let inbox = call(
        &home,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":10}),
    );
    assert_eq!(
        inbox.result["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|event| event["id"].as_str().expect("event id"))
            .collect::<Vec<_>>(),
        vec![after_actor.id.as_str()]
    );

    let statuses = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[before_actor.id,after_actor.id,reply_request.id]}),
    );
    let old = &statuses.result["statuses"][&before_actor.id];
    assert!(old["read_status"].get("peer1").is_none());
    assert!(old["obligation_status"].get("peer1").is_none());
    let current = &statuses.result["statuses"][&after_actor.id];
    assert_eq!(current["read_status"]["peer1"], false);
    assert_eq!(
        current["obligation_status"]["peer1"]["reply_requested"],
        false
    );
    assert!(current.get("ack_status").is_none());
    let requested = &statuses.result["statuses"][&reply_request.id];
    assert!(requested.get("read_status").is_none());
    assert_eq!(
        requested["obligation_status"]["peer1"]["reply_requested"],
        true
    );
    let history = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );
    assert_eq!(
        history.result["messages"]
            .as_array()
            .expect("history")
            .iter()
            .map(|event| event["id"].as_str().expect("event id"))
            .collect::<Vec<_>>(),
        vec![reply_request.id.as_str(), after_actor.id.as_str()]
    );

    let consumed = call(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );
    assert_eq!(consumed.result["cursor"]["event_id"], after_actor.id);
    call(
        &home,
        "actor_remove",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let cursor_path = store
        .state_dir(&group_id)
        .expect("state dir")
        .join("read_cursors.json");
    if cursor_path.exists() {
        std::fs::remove_file(cursor_path).expect("remove cursor state");
    }
    let after_recreate = call(
        &home,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1","limit":10}),
    );
    assert_eq!(after_recreate.result["messages"], json!([]));
    let history_after_recreate = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"actor_id":"peer1","by":"peer1"}),
    );
    assert_eq!(history_after_recreate.result["messages"], json!([]));
}

#[test]
fn send_files_records_typescript_sources_as_text() {
    use cccc_contracts::GroupState;

    let temp = tempfile::tempdir().expect("tempdir");
    let scope = temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("app.ts"), b"export const total = 1;\n").expect("source");
    // Three camera transport stream packets: a timestamp, then the sync byte.
    let mut clip = vec![0_u8; 4 + 3 * 192];
    for index in 0..3 {
        clip[4 + index * 192] = 0x47;
    }
    std::fs::write(scope.join("clip.mts"), &clip).expect("clip");

    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"typescript files","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":scope,"by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    GroupStore::new(home.clone())
        .expect("store")
        .mutate(group_id, |group| {
            group.state = GroupState::Idle;
            Ok(())
        })
        .expect("idle");

    let sent = call(
        &home,
        "send_files",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":["worker"],
            "message_mode":"send",
            "paths":["app.ts", "clip.mts"]
        }),
    );
    let attachments = sent.result["event"]["data"]["attachments"]
        .as_array()
        .expect("attachments");
    assert_eq!(attachments[0]["title"], "app.ts");
    assert_eq!(attachments[0]["kind"], "file");
    assert_eq!(attachments[0]["mime_type"], "text/plain");
    assert_eq!(attachments[1]["title"], "clip.mts");
    assert_eq!(attachments[1]["mime_type"], "video/mp2t");
}

#[test]
fn send_files_uses_the_active_scope_and_normal_send_contract() {
    use cccc_contracts::GroupState;

    let temp = tempfile::tempdir().expect("tempdir");
    let scope = temp.path().join("scope");
    let outside = temp.path().join("outside.txt");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("frame.png"), b"\x89PNG\r\n\x1a\nfixture").expect("image");
    std::fs::write(scope.join("brief.txt"), b"reader brief").expect("brief");
    std::fs::write(&outside, b"outside").expect("outside");

    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"send-files","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":scope,"by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    store
        .mutate(group_id, |group| {
            group.state = GroupState::Idle;
            Ok(())
        })
        .expect("idle");

    let sent = call(
        &home,
        "send_files",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":["worker"],
            "message_mode":"send",
            "paths":[scope.join("frame.png"), "brief.txt"]
        }),
    );
    let event = &sent.result["event"];
    assert_eq!(event["kind"], "chat.message");
    assert_eq!(event["data"]["text"], "[files] frame.png, brief.txt");
    assert_eq!(event["data"]["to"], json!(["worker"]));
    assert_eq!(
        event["data"]["scope_key"],
        store.load(group_id).expect("group").active_scope_key
    );
    let attachments = event["data"]["attachments"]
        .as_array()
        .expect("attachments");
    assert_eq!(attachments.len(), 2);
    assert_eq!(attachments[0]["kind"], "image");
    assert_eq!(attachments[0]["title"], "frame.png");
    assert_eq!(attachments[0]["mime_type"], "image/png");
    assert_eq!(attachments[1]["kind"], "file");
    assert_eq!(attachments[1]["title"], "brief.txt");
    for attachment in attachments {
        let blob = cccc_core::blobs::resolve(
            &home,
            group_id,
            attachment["path"].as_str().expect("blob path"),
        )
        .expect("blob");
        assert!(blob.is_file());
        assert_eq!(
            std::fs::metadata(blob).expect("metadata").len(),
            attachment["bytes"].as_u64().expect("bytes")
        );
    }
    assert_eq!(
        store.load(group_id).expect("group").state,
        GroupState::Active
    );

    let before = ledger::read_all(&store.ledger_path(group_id).expect("ledger"))
        .expect("events")
        .len();
    let rejected = call_raw(
        &home,
        "send_files",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],
            "message_mode":"send","paths":[outside]
        }),
    );
    assert_eq!(
        rejected.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_path")
    );
    assert_eq!(
        ledger::read_all(&store.ledger_path(group_id).expect("ledger"))
            .expect("events")
            .len(),
        before
    );
}

#[test]
fn send_files_preflights_rejection_and_replay_before_blob_storage() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scope = temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("payload.bin"), b"accepted payload").expect("payload");
    std::fs::write(scope.join("duplicate.bin"), b"must not be stored").expect("duplicate");

    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"send-files-preflight","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":scope,"by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    let blob_dir = store
        .state_dir(group_id)
        .expect("state directory")
        .join("blobs");
    let blob_files = || {
        let mut files = std::fs::read_dir(&blob_dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>();
        files.sort();
        files
    };

    let invalid_mode = call_raw(
        &home,
        "send_files",
        json!({
            "group_id":group_id,"paths":["payload.bin"],"by":"user",
            "to":["user"],"message_mode":"urgent"
        }),
    );
    assert_eq!(
        invalid_mode.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_message_mode")
    );
    assert!(blob_files().is_empty());

    for (recipients, mode, expected_code) in [
        (json!(["user"]), "mail", "mail_requires_actor_recipient"),
        (json!(["user", "peer1"]), "send", "mixed_recipient_kinds"),
    ] {
        let invalid_audience = call_raw(
            &home,
            "send_files",
            json!({
                "group_id":group_id,"paths":["payload.bin"],"by":"user",
                "to":recipients,"message_mode":mode
            }),
        );
        assert_eq!(
            invalid_audience
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            Some(expected_code)
        );
        assert!(blob_files().is_empty());
    }

    let rejected = call_raw(
        &home,
        "send_files",
        json!({
            "group_id":group_id,"paths":["payload.bin"],"by":"user",
            "to":["missing-actor"],"message_mode":"send"
        }),
    );
    assert_eq!(
        rejected.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_recipient")
    );
    assert!(blob_files().is_empty());

    let sent = call(
        &home,
        "send_files",
        json!({
            "group_id":group_id,"paths":["payload.bin"],"by":"user",
            "to":["user"],"message_mode":"send","client_id":"send-files-preflight-key"
        }),
    );
    let event_id = sent.result["event"]["id"]
        .as_str()
        .expect("event id")
        .to_owned();
    let blobs_after_send = blob_files();
    assert_eq!(blobs_after_send.len(), 1);

    let replayed = call(
        &home,
        "send_files",
        json!({
            "group_id":group_id,"paths":["duplicate.bin"],"by":"user",
            "to":["user"],"message_mode":"send","client_id":"send-files-preflight-key"
        }),
    );
    assert_eq!(replayed.result["event"]["id"], event_id);
    assert_eq!(blob_files(), blobs_after_send);
    assert_eq!(
        ledger::read_all(&store.ledger_path(group_id).expect("ledger"))
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "chat.message")
            .count(),
        1
    );
}

#[test]
fn slash_skill_dispatch_persists_hidden_control_contract_and_replays_by_client_id() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("initialize");
    let created = call(
        &home,
        "group_create",
        json!({"title":"slash-skill-test","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"architect","by":"user"}),
    );
    call(
        &home,
        "capability_import",
        json!({
            "group_id":group_id,
            "by":"user",
            "record":{
            "capability_id":"skill:test:using-superpowers",
            "kind":"skill",
            "name":"using-superpowers",
            "capsule_text":"Use the superpowers workflow for this task."
        }}),
    );

    let args = json!({
        "group_id":group_id,
        "by":"user",
        "to":["architect"],
        "task_text":"开始执行",
        "command":"/using-superpowers",
        "capability_id":"skill:test:using-superpowers",
        "client_id":"slash-client-1",
        "reply_to":"event-original",
        "quote_text":"原始请求"
    });
    let first = call(&home, "slash_skill_dispatch", args.clone());
    assert_eq!(first.result["hidden"], true);
    assert_eq!(first.result["accepted"], true);
    assert_eq!(first.result["message_mode"], "send");
    assert_eq!(first.result["command"], "/using-superpowers");
    assert_eq!(
        first.result["capability_id"],
        "skill:test:using-superpowers"
    );
    assert_eq!(first.result["to"], json!(["architect"]));
    assert!(
        first.result["event_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    assert!(first.result.get("replayed").is_none());

    let ledger_path = GroupStore::new(home.clone())
        .expect("group store")
        .ledger_path(group_id)
        .expect("ledger path");
    let events = ledger::read_all(&ledger_path).expect("ledger");
    let chat_events = events
        .iter()
        .filter(|event| event.kind == "chat.message")
        .collect::<Vec<_>>();
    assert_eq!(chat_events.len(), 1);
    let event = chat_events[0];
    let text = event.data["text"].as_str().expect("control text");
    assert!(text.starts_with("[CCCC] INTERNAL CONTROL"));
    assert!(text.contains("skill_command: /using-superpowers"));
    assert!(text.contains("capability_id: skill:test:using-superpowers"));
    assert!(text.contains("call `cccc_capability_use` with this capability_id"));
    assert!(text.ends_with("User task:\n开始执行"));
    assert_eq!(event.data["attachments"], json!([]));
    assert!(event.data.get("task_text").is_none());
    assert!(event.data.get("command").is_none());
    assert!(event.data.get("capability_id").is_none());
    assert_eq!(
        event.data["refs"],
        json!([{
            "kind":"text",
            "title":"slash_skill_dispatch",
            "hidden":true,
            "control_kind":"slash_skill_dispatch",
            "command":"/using-superpowers",
            "capability_id":"skill:test:using-superpowers",
            "task_text":"开始执行"
        }])
    );

    let replay = call(&home, "slash_skill_dispatch", args);
    assert_eq!(replay.result["replayed"], true);
    assert_eq!(replay.result["event_id"], first.result["event_id"]);
    assert_eq!(
        ledger::read_all(&ledger_path)
            .expect("ledger after replay")
            .iter()
            .filter(|event| event.kind == "chat.message")
            .count(),
        1
    );
}

#[test]
fn replies_default_to_the_original_audience_and_reject_self_delivery() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"reply-recipient-test","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for actor_id in ["lead", "peer1"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }

    let user_message = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["lead"],"text":"question",
            "message_mode":"send"
        }),
    );
    let user_message_id = user_message.result["event"]["id"]
        .as_str()
        .expect("event id");
    let default_reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead","to":[],
            "reply_to":user_message_id,"text":"answer"
        }),
    );
    assert_eq!(default_reply.result["event"]["data"]["to"], json!(["user"]));

    let mail_request = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"peer1","to":["lead"],"text":"reply later",
            "message_mode":"request_reply"
        }),
    );
    let mail_reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],
            "reply_to":mail_request.result["event"]["id"],"text":"mail answer",
            "message_mode":"mail"
        }),
    );
    assert_eq!(mail_reply.result["message_mode"], "mail");
    assert_eq!(mail_reply.result["event"]["data"]["message_mode"], "mail");
    let mail_status = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[mail_request.result["event"]["id"]]}),
    );
    let mail_request_id = mail_request.result["event"]["id"]
        .as_str()
        .expect("mail request id");
    assert_eq!(
        mail_status.result["statuses"][mail_request_id]["obligation_status"]["lead"]["replied"],
        true
    );

    let nested = call_raw(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead","to":["user"],
            "reply_to":user_message_id,"text":"nested request",
            "message_mode":"request_reply"
        }),
    );
    assert_eq!(
        nested.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_message_mode")
    );

    let self_reply = call_raw(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead","to":["lead"],
            "reply_to":user_message_id,"text":"wrong target"
        }),
    );
    assert!(!self_reply.ok);
    assert_eq!(
        self_reply.error.as_ref().map(|error| error.code.as_str()),
        Some("no_enabled_recipients")
    );

    let lead_message = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],"text":"update",
            "message_mode":"send"
        }),
    );
    let own_message_reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead",
            "reply_to":lead_message.result["event"]["id"],"text":"follow-up"
        }),
    );
    assert_eq!(
        own_message_reply.result["event"]["data"]["to"],
        json!(["peer1"])
    );

    let explicit_reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],
            "reply_to":user_message_id,"text":"ask peer"
        }),
    );
    assert_eq!(
        explicit_reply.result["event"]["data"]["to"],
        json!(["peer1"])
    );
}

#[test]
fn peer_insight_gate_validates_before_persisting_and_exempts_user_only_messages() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"peer-insight-test","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"lead","by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer1","by":"user"}),
    );

    let missing = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],"text":"work",
            "message_mode":"mail","require_peer_insight":true
        }),
    );
    assert!(!missing.ok);
    assert_eq!(
        missing.error.as_ref().map(|error| error.code.as_str()),
        Some("peer_insight_required")
    );
    assert_eq!(
        missing.error.expect("peer insight error").details["new_side_effects"],
        false
    );

    let user_only = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":["user"],"text":"status",
            "message_mode":"send","require_peer_insight":true
        }),
    );
    assert!(user_only.ok);

    let accepted = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],"text":"work",
            "message_mode":"mail","insight":"  reconsider the dependency boundary  ","require_peer_insight":true
        }),
    );
    assert!(accepted.ok);
    assert_eq!(
        accepted.result["event"]["data"]["insight"],
        "reconsider the dependency boundary"
    );
    assert!(
        accepted.result["event"]["data"]
            .get("require_peer_insight")
            .is_none()
    );

    call(
        &home,
        "actor_update",
        json!({"group_id":group_id,"actor_id":"peer1","patch":{"enabled":false},"by":"user"}),
    );
    let disabled = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"lead","to":["peer1"],"text":"wake and review",
            "message_mode":"mail","require_peer_insight":true
        }),
    );
    assert_eq!(
        disabled.error.as_ref().map(|error| error.code.as_str()),
        Some("peer_insight_required")
    );
}

#[test]
fn cross_group_peer_insight_gate_precedes_both_ledger_writes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let source = call(&home, "group_create", json!({"title":"source","by":"user"}));
    let destination = call(
        &home,
        "group_create",
        json!({"title":"destination","by":"user"}),
    );
    let source_id = source.result["group"]["group_id"]
        .as_str()
        .expect("source id");
    let destination_id = destination.result["group"]["group_id"]
        .as_str()
        .expect("destination id");
    call(
        &home,
        "actor_add",
        json!({"group_id":destination_id,"actor_id":"reviewer","by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    let source_ledger = store.ledger_path(source_id).expect("source ledger");
    let destination_ledger = store
        .ledger_path(destination_id)
        .expect("destination ledger");
    let before_source = ledger::read_all(&source_ledger)
        .expect("source events")
        .len();
    let before_destination = ledger::read_all(&destination_ledger)
        .expect("destination events")
        .len();

    for (to, mode, expected_code) in [
        (json!(["user", "reviewer"]), "send", "mixed_recipient_kinds"),
        (json!(["user"]), "mail", "mail_requires_actor_recipient"),
    ] {
        let rejected = call_raw(
            &home,
            "send_cross_group",
            json!({
                "group_id":source_id,"dst_group_id":destination_id,"by":"user",
                "to":to,"text":"invalid audience","message_mode":mode
            }),
        );
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some(expected_code)
        );
    }
    assert_eq!(
        ledger::read_all(&source_ledger)
            .expect("source events after audience rejection")
            .len(),
        before_source
    );
    assert_eq!(
        ledger::read_all(&destination_ledger)
            .expect("destination events after audience rejection")
            .len(),
        before_destination
    );

    let rejected = call_raw(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "to":["reviewer"],"text":"review this","message_mode":"mail",
            "require_peer_insight":true
        }),
    );
    assert_eq!(
        rejected.error.as_ref().map(|error| error.code.as_str()),
        Some("peer_insight_required")
    );
    assert_eq!(
        ledger::read_all(&source_ledger)
            .expect("source events")
            .len(),
        before_source
    );
    assert_eq!(
        ledger::read_all(&destination_ledger)
            .expect("destination events")
            .len(),
        before_destination
    );

    let accepted = call(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "to":["reviewer"],"text":"review this","insight":"check the outcome",
            "message_mode":"mail","require_peer_insight":true,"client_id":"cross-group-1"
        }),
    );
    assert!(
        accepted.result["source_event"]["data"]
            .get("require_peer_insight")
            .is_none()
    );
    assert!(
        accepted.result["event"]["data"]
            .get("require_peer_insight")
            .is_none()
    );
    let source_after_accept = ledger::read_all(&source_ledger)
        .expect("source events")
        .len();
    let destination_after_accept = ledger::read_all(&destination_ledger)
        .expect("destination events")
        .len();
    let replay = call(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "to":["reviewer"],"text":"changed retry body","require_peer_insight":true,
            "message_mode":"mail","client_id":"cross-group-1"
        }),
    );
    assert_eq!(replay.result["duplicate"], true);
    assert_eq!(
        ledger::read_all(&source_ledger)
            .expect("source events")
            .len(),
        source_after_accept
    );
    assert_eq!(
        ledger::read_all(&destination_ledger)
            .expect("destination events")
            .len(),
        destination_after_accept
    );
}

#[test]
fn local_cross_group_reply_request_cancellation_reaches_the_relayed_event_once() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let source = call(&home, "group_create", json!({"title":"source","by":"user"}));
    let destination = call(
        &home,
        "group_create",
        json!({"title":"destination","by":"user"}),
    );
    let source_id = source.result["group"]["group_id"]
        .as_str()
        .expect("source id");
    let destination_id = destination.result["group"]["group_id"]
        .as_str()
        .expect("destination id");
    let sent = call(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "to":["user"],"text":"please answer","message_mode":"request_reply"
        }),
    );
    let source_event_id = sent.result["src_event"]["id"]
        .as_str()
        .expect("source event id");
    let destination_event_id = sent.result["dst_event"]["id"]
        .as_str()
        .expect("destination event id");

    let cancelled = call(
        &home,
        "reply_request_cancel",
        json!({"group_id":source_id,"source_event_id":source_event_id,"by":"user"}),
    );
    assert_eq!(cancelled.result["propagation"]["transport"], "local");
    let cancel_event_id = cancelled.result["event"]["id"]
        .as_str()
        .expect("cancel event id");
    let destination_ledger = GroupStore::new(home.clone())
        .and_then(|store| store.ledger_path(destination_id))
        .expect("destination ledger");
    let propagated = ledger::read_all(&destination_ledger)
        .expect("destination events")
        .into_iter()
        .filter(|event| event.kind == "chat.reply_request.cancelled")
        .collect::<Vec<_>>();
    assert_eq!(propagated.len(), 1);
    assert_eq!(propagated[0].data["source_event_id"], destination_event_id);
    assert_eq!(propagated[0].data["src_event_id"], cancel_event_id);
    assert_eq!(propagated[0].data["src_message_event_id"], source_event_id);

    let replay = call(
        &home,
        "reply_request_cancel",
        json!({"group_id":source_id,"source_event_id":source_event_id,"by":"user"}),
    );
    assert_eq!(replay.result["duplicate"], true);
    assert_eq!(
        ledger::read_all(&destination_ledger)
            .expect("destination events after replay")
            .into_iter()
            .filter(|event| event.kind == "chat.reply_request.cancelled")
            .count(),
        1
    );
}

#[test]
fn tracked_send_to_a_member_by_title_assigns_its_actor_id() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"tracked-title","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.load(&group_id).expect("group");
    group
        .actors
        .iter_mut()
        .find(|actor| actor.id == "worker")
        .expect("worker")
        .title = "Reviewer".into();
    store.save(&group).expect("save group");
    // Both tokens reach the member. The title also makes it the task holder, under its actor
    // ID; an `@` mention leaves the task unassigned.
    for (token, title, holder) in [
        ("reviewer", "By title", "worker"),
        ("@worker", "By mention", ""),
    ] {
        let sent = call(
            &home,
            "tracked_send",
            json!({
                "group_id":group_id,"by":"user","to":[token],"title":title,
                "text":"check the report"
            }),
        );
        assert_eq!(sent.result["event"]["data"]["to"], json!(["worker"]));
        let task_id = sent.result["task_id"].as_str().expect("task id");
        let context = call(
            &home,
            "context_get",
            json!({"group_id":group_id,"by":"user"}),
        );
        let task = context.result["coordination"]["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|task| task["id"] == task_id)
            .cloned()
            .expect("tracked task");
        assert_eq!(sent.result["context_result"]["task"], task);
        assert_eq!(
            task["assignee"].as_str().unwrap_or_default(),
            holder,
            "holder for {token}"
        );
    }
}

#[test]
fn tracked_send_creates_links_and_recovers_idempotently() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"tracked-send","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    let rejected = call_raw(
        &home,
        "tracked_send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"title":"Rejected",
            "text":"missing insight","require_peer_insight":true
        }),
    );
    assert_eq!(
        rejected.error.as_ref().map(|error| error.code.as_str()),
        Some("peer_insight_required")
    );
    assert_eq!(
        call(
            &home,
            "context_get",
            json!({"group_id":group_id,"by":"user"})
        )
        .result["coordination"]["tasks"]
            .as_array()
            .expect("tasks")
            .len(),
        0
    );
    let legacy_message_priority = call_raw(
        &home,
        "tracked_send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"title":"Rejected",
            "text":"legacy message priority","message_priority":"urgent"
        }),
    );
    assert_eq!(
        legacy_message_priority
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("unsupported_message_fields")
    );
    let legacy_priority = call_raw(
        &home,
        "tracked_send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"title":"Rejected",
            "text":"legacy priority","priority":"attention"
        }),
    );
    assert_eq!(
        legacy_priority
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("unsupported_message_fields")
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"peer","by":"user"}),
    );
    let forbidden = call_raw(
        &home,
        "tracked_send",
        json!({
            "group_id":group_id,"by":"peer","to":["worker"],"title":"Rejected",
            "text":"cross-assigned by peer"
        }),
    );
    assert_eq!(
        forbidden.error.as_ref().map(|error| error.code.as_str()),
        Some("context_sync_error")
    );
    assert_eq!(
        call(
            &home,
            "context_get",
            json!({"group_id":group_id,"by":"user"})
        )
        .result["coordination"]["tasks"]
            .as_array()
            .expect("tasks")
            .len(),
        0
    );
    let args = json!({
        "group_id":format!(" {group_id} "),
        "by":" user ",
        "to":["worker"],
        "title":" Fix delivery ",
        "text":" Implement and verify ",
        "outcome":"Delivery is reliable",
        "task_priority":" normal ",
        "checklist":[{"text":"add tests"}],
        "idempotency_key":" tracked-1 "
    });
    let first = call(&home, "tracked_send", args.clone());
    assert_eq!(first.result["task_created"], true);
    assert_eq!(first.result["message_sent"], true);
    assert_eq!(first.result["partial_failure"], false);
    assert_eq!(first.result["task_ref"]["kind"], "task_ref");
    assert_eq!(first.result["event"]["data"]["refs"][0]["kind"], "task_ref");
    assert_eq!(
        first.result["event"]["data"]["text"],
        "Implement and verify"
    );
    assert_eq!(first.result["event"]["data"]["message_mode"], "send");
    assert!(first.result["event"]["data"].get("priority").is_none());
    let task_id = first.result["task_id"].as_str().expect("task id");

    let context = call(
        &home,
        "context_get",
        json!({"group_id":group_id,"by":"user"}),
    );
    let task = context.result["coordination"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["id"] == task_id)
        .expect("tracked task");
    assert_eq!(task["title"], "Fix delivery");
    assert_eq!(task["outcome"], "Delivery is reliable");
    assert_eq!(task["assignee"], "worker");
    let receipt = &first.result["context_result"];
    assert!(receipt.get("context").is_none());
    assert_eq!(&receipt["task"], task);
    assert_eq!(receipt["version"], context.result["version"]);
    assert_eq!(receipt["changes"][0]["task_id"], task_id);
    assert_eq!(receipt["dry_run"], false);
    assert_eq!(receipt.get("review_due"), Some(&Value::Null));

    let replay = call(&home, "tracked_send", args);
    assert_eq!(replay.result["replayed"], true);
    assert!(!replay.result.contains_key("context_result"));
    assert_eq!(replay.result["task_id"], task_id);
    assert_eq!(replay.result["event_id"], first.result["event_id"]);
    assert_eq!(
        call(
            &home,
            "context_get",
            json!({"group_id":group_id,"by":"user"})
        )
        .result["coordination"]["tasks"]
            .as_array()
            .expect("tasks")
            .len(),
        1
    );

    let args_with_reference = json!({
        "group_id": group_id,
        "by": "user",
        "to": ["worker"],
        "title": "Fix delivery",
        "text": "Use the earlier task as background",
        "refs": [first.result["task_ref"]],
        "idempotency_key": "tracked-with-reference"
    });
    let linked = call(&home, "tracked_send", args_with_reference.clone());
    assert_ne!(linked.result["task_id"], first.result["task_id"]);
    assert_eq!(
        linked.result["context_result"]["task"]["id"],
        linked.result["task_id"]
    );
    assert_eq!(
        linked.result["event"]["data"]["refs"],
        json!([first.result["task_ref"], linked.result["task_ref"]])
    );
    let history = call(
        &home,
        "message_history",
        json!({"group_id":group_id,"by":"worker","actor_id":"worker","event_id":linked.result["event_id"]}),
    );
    let delivered = history.result["delivery_text"]
        .as_str()
        .expect("delivery text");
    for id in [
        task_id,
        linked.result["task_id"].as_str().expect("linked task"),
    ] {
        assert!(delivered.contains(&format!("task_ref: {id} · Fix delivery")));
    }
    let linked_replay = call(&home, "tracked_send", args_with_reference);
    assert_eq!(linked_replay.result["replayed"], true);
    assert_eq!(linked_replay.result["event_id"], linked.result["event_id"]);
    assert_eq!(
        linked_replay.result["event"]["data"]["refs"],
        linked.result["event"]["data"]["refs"]
    );
    assert_eq!(linked_replay.result["task_id"], linked.result["task_id"]);
    assert_eq!(linked_replay.result["task_ref"], linked.result["task_ref"]);

    let without_key = call(
        &home,
        "tracked_send",
        json!({
            "group_id":group_id,"by":"user","to":"worker","title":"No key",
            "text":"send once","checklist":"first\nsecond",
            "refs":[null,"invalid",{"kind":"text","title":"source"}]
        }),
    );
    assert_eq!(without_key.result["event"]["data"].get("client_id"), None);
    let context = call(
        &home,
        "context_get",
        json!({"group_id":group_id,"by":"user"}),
    );
    let no_key_task = context.result["coordination"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["id"] == without_key.result["task_id"])
        .expect("task");
    assert_eq!(
        no_key_task["checklist"],
        json!([{"text":"first"},{"text":"second"}])
    );
    assert!(no_key_task.get("client_request_id").is_none());
    assert_eq!(&without_key.result["context_result"]["task"], no_key_task);
    assert_eq!(
        without_key.result["event"]["data"]["refs"],
        json!([
            {"kind":"text","title":"source"},
            {
                "kind":"task_ref",
                "task_id":without_key.result["task_id"],
                "title":"No key",
                "status":"planned",
                "waiting_on":"actor",
                "handoff_to":""
            }
        ])
    );

    // Match Send on a new delegation. A replay adds no advisory or message.
    let store = GroupStore::new(home.clone()).expect("store");
    let path = store.ledger_path(group_id).expect("ledger path");
    let from_foreman = |key: &str| {
        json!({
            "group_id":group_id,"by":"worker","to":["peer"],"title":key,
            "text":"please review","idempotency_key":key
        })
    };
    let mut tracked = Map::new();
    for (key, paused) in [("active", false), ("paused", true)] {
        if paused {
            store
                .mutate(group_id, |group| {
                    group.state = cccc_contracts::GroupState::Paused;
                    Ok(())
                })
                .expect("pause group");
        }
        let plain = call(
            &home,
            "send",
            json!({"group_id":group_id,"by":"worker","to":["peer"],"text":key,"message_mode":"send"}),
        );
        tracked = call(&home, "tracked_send", from_foreman(key)).result;
        assert_eq!(tracked["message_sent"], true);
        for field in ["send_recipient_advisories", "send_advisory"] {
            assert_eq!(plain.result.get(field).is_some(), paused, "{key} {field}");
            assert_eq!(tracked.get(field), plain.result.get(field), "{key} {field}");
        }
    }
    let before = chat_message_count(&path);
    let replay = call(&home, "tracked_send", from_foreman("paused"));
    assert_eq!(replay.result["replayed"], true);
    assert_eq!(replay.result["event_id"], tracked["event_id"]);
    assert_eq!(replay.result["task_id"], tracked["task_id"]);
    assert_eq!(replay.result.get("send_recipient_advisories"), None);
    assert_eq!(replay.result.get("send_advisory"), None);
    assert_eq!(chat_message_count(&path), before);
}

fn chat_message_count(path: &std::path::Path) -> usize {
    ledger::read_all(path)
        .expect("ledger")
        .iter()
        .filter(|event| event.kind == "chat.message")
        .count()
}

#[test]
fn tracked_send_reports_the_created_task_when_send_fails_and_reuses_it_on_retry() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group_id = stopped_peer_group(&home, "tracked send recovery");
    let store = GroupStore::new(home.clone()).expect("store");
    let ledger_path = store.ledger_path(&group_id).expect("ledger path");
    // Waking the recipient reads automation state after task creation but before message append.
    store
        .mutate(&group_id, |group| {
            group.state = cccc_contracts::GroupState::Paused;
            group.automation.insert("rules".into(), json!([]));
            Ok(())
        })
        .expect("pause group");
    let state = store
        .state_dir(&group_id)
        .expect("state")
        .join("automation.json");
    std::fs::write(&state, b"{").expect("malformed automation state");
    let args = json!({
        "group_id":group_id,"by":"user","to":["peer1"],
        "text":"Check the report","idempotency_key":"report"
    });
    let send = || call(&home, "tracked_send", args.clone()).result;

    let failed = send();
    assert_eq!(failed["task_created"], true);
    assert_eq!(failed["partial_failure"], true);
    assert_eq!(failed["message_sent"], false);
    assert_eq!(failed["message_error"]["code"], "io_error");
    assert_eq!(failed["recovered_from_partial_failure"], false);
    assert_eq!(chat_message_count(&ledger_path), 0);
    let task_id = failed["task_id"].as_str().expect("task id");
    assert_eq!(failed["context_result"]["task"]["id"], task_id);
    assert!(failed["context_result"].get("context").is_none());

    std::fs::write(&state, b"{}").expect("repair automation state");
    let recovered = send();
    assert_eq!(recovered["task_id"], task_id);
    assert_eq!(recovered["task_created"], false);
    assert_eq!(recovered["message_sent"], true);
    assert_eq!(recovered["partial_failure"], false);
    assert_eq!(recovered["recovered_from_partial_failure"], true);
    assert_eq!(recovered.get("context_result"), Some(&Value::Null));

    let replay = send();
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["event_id"], recovered["event_id"]);
    assert!(!replay.contains_key("context_result"));
    assert!(!replay.contains_key("recovered_from_partial_failure"));
    assert_eq!(chat_message_count(&ledger_path), 1);
    let context = call(
        &home,
        "context_get",
        json!({"group_id":group_id,"by":"user"}),
    );
    assert_eq!(
        context.result["coordination"]["tasks"],
        json!([failed["context_result"]["task"]])
    );
}

#[test]
fn manual_delivery_resumes_a_paused_group_after_claiming() {
    use cccc_contracts::GroupState;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"manual-delivery-paused","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    let source = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"later",
            "message_mode":"mail"
        }),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    store
        .mutate(group_id, |group| {
            group.state = GroupState::Paused;
            Ok(())
        })
        .expect("pause group");

    let response = call_raw(
        &home,
        "message_deliver",
        json!({
            "group_id":group_id,"by":"user","actor_ids":["worker"],
            "source_event_id":source.result["event"]["id"]
        }),
    );
    assert!(response.ok, "manual delivery failed: {response:?}");
    assert_eq!(response.result["delivery_state"], "claimed");
    assert_eq!(
        store.load(group_id).expect("resumed group").state,
        GroupState::Active
    );
    let ledger_path = store.ledger_path(group_id).expect("ledger path");
    assert!(
        ledger::read_all(&ledger_path)
            .expect("ledger")
            .iter()
            .any(|event| event.kind == "runtime.delivery" && event.data["state"] == "claimed")
    );
}

#[test]
fn manual_delivery_is_blocked_without_a_claim_for_disabled_actor() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"manual-delivery-disabled","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"worker","by":"user"}),
    );
    let source = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"later",
            "message_mode":"mail"
        }),
    );
    call(
        &home,
        "actor_update",
        json!({
            "group_id":group_id,"actor_id":"worker","patch":{"enabled":false},"by":"user"
        }),
    );

    let response = call_raw(
        &home,
        "message_deliver",
        json!({
            "group_id":group_id,"by":"user","actor_ids":["worker"],
            "source_event_id":source.result["event"]["id"]
        }),
    );
    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("delivery_blocked")
    );
    assert_eq!(
        response
            .error
            .as_ref()
            .map(|error| &error.details["reason"]),
        Some(&json!("actor_disabled"))
    );
    let store = GroupStore::new(home.clone()).expect("store");
    let ledger_path = store.ledger_path(group_id).expect("ledger path");
    assert!(
        ledger::read_all(&ledger_path)
            .expect("ledger")
            .iter()
            .all(|event| event.kind != "runtime.delivery")
    );
}

#[test]
fn manual_delivery_reports_the_actual_conflicting_claim_without_partial_reservation() {
    use cccc_contracts::GroupState;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"manual-delivery-conflict","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for actor_id in ["peer1", "peer2"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }
    let source = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["peer1","peer2"],"text":"later",
            "message_mode":"mail"
        }),
    );
    let source_event_id = source.result["event"]["id"]
        .as_str()
        .expect("source event id");
    let store = GroupStore::new(home.clone()).expect("store");
    let ledger_path = store.ledger_path(group_id).expect("ledger path");
    for (actor_id, state) in [("peer1", "ambiguous"), ("peer2", "claimed")] {
        let mut event = Event::new("runtime.delivery", group_id);
        event.by = "system".into();
        event.data = json!({
            "actor_id":actor_id,
            "source_event_id":source_event_id,
            "state":state,
            "transport":"manual_request"
        })
        .as_object()
        .cloned()
        .expect("delivery data");
        ledger::append(&ledger_path, &event).expect("append delivery state");
    }
    store
        .mutate(group_id, |group| {
            group.state = GroupState::Paused;
            Ok(())
        })
        .expect("pause group");

    let response = call_raw(
        &home,
        "message_deliver",
        json!({
            "group_id":group_id,"by":"user","actor_ids":["peer1","peer2"],
            "source_event_id":source_event_id,"force_ambiguous":true
        }),
    );

    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("delivery_in_progress")
    );
    assert_eq!(
        response
            .error
            .as_ref()
            .map(|error| &error.details["actor_id"]),
        Some(&json!("peer2"))
    );
    assert_eq!(
        ledger::read_all(&ledger_path)
            .expect("ledger")
            .iter()
            .filter(|event| event.kind == "runtime.delivery")
            .count(),
        2
    );
    assert_eq!(
        store.load(group_id).expect("unchanged group").state,
        GroupState::Paused
    );
}

#[test]
fn message_domain_contracts_cover_install_reply_idle_stream_and_validation() {
    use cccc_contracts::GroupState;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"message-contracts","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({
            "group_id":group_id,"actor_id":"worker","title":"Stream Worker","by":"user"
        }),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    store
        .mutate(group_id, |group| {
            group.state = GroupState::Idle;
            Ok(())
        })
        .expect("idle");

    let install = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],
            "text":"/install owner/repo","message_mode":"send"
        }),
    );
    assert_eq!(
        install.result["event"]["data"]["refs"][0]["capability_id"],
        "skill:cccc:install"
    );
    assert_eq!(
        store.load(group_id).expect("group").state,
        GroupState::Active
    );

    let reply_request = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"respond",
            "message_mode":"request_reply"
        }),
    );
    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,"by":"worker","reply_to":reply_request.result["event"]["id"],
            "text":"done"
        }),
    );
    assert_eq!(reply.result["event"]["data"]["message_mode"], "send");
    assert!(reply.result.get("ack_event").is_none());
    let cancelled_request = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"cancel reply",
            "message_mode":"request_reply"
        }),
    );
    let cancelled = call(
        &home,
        "reply_request_cancel",
        json!({
            "group_id":group_id,"by":"user",
            "source_event_id":cancelled_request.result["event"]["id"]
        }),
    );
    assert_eq!(
        cancelled.result["event"]["kind"],
        "chat.reply_request.cancelled"
    );

    let start = call(
        &home,
        "stream_emit",
        json!({"group_id":group_id,"by":"worker","op":"start","text":"a"}),
    );
    let stream_id = start.result["stream_id"].as_str().expect("stream id");
    assert!(!stream_id.is_empty());
    assert_eq!(
        start.result["event"]["data"]["sender_title"],
        "Stream Worker"
    );
    let update = call(
        &home,
        "stream_emit",
        json!({"group_id":group_id,"by":"worker","op":"update","stream_id":stream_id,"text":"b"}),
    );
    assert_eq!(update.result["stream_id"], stream_id);
    let missing_stream = call_raw(
        &home,
        "stream_emit",
        json!({"group_id":group_id,"by":"worker","op":"end"}),
    );
    assert_eq!(
        missing_stream
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("missing_stream_id")
    );

    let missing_attachment = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"",
            "message_mode":"send","attachments":[{"path":"state/blobs/missing"}]
        }),
    );
    assert_eq!(
        missing_attachment
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("invalid_attachments")
    );
    let outside_scope = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["worker"],"text":"path",
            "message_mode":"send","path":temp.path().join("outside").to_string_lossy()
        }),
    );
    assert_eq!(
        outside_scope
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("scope_not_attached")
    );
}

#[test]
fn a_message_takes_its_scope_only_from_a_path_the_daemon_checked() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"scoped message","by":"user"}),
    );
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let project = temp.path().join("project");
    std::fs::create_dir_all(project.join("src")).expect("project");
    let attached = call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":project,"by":"user"}),
    );
    let scope_key = attached.result["scope_key"]
        .as_str()
        .expect("scope")
        .to_owned();

    let scoped = call(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["user"],"text":"scoped",
            "message_mode":"send","path":project.join("src").to_string_lossy()
        }),
    );
    assert_eq!(scoped.result["event"]["scope_key"], scope_key);
    assert_eq!(scoped.result["event"]["data"]["scope_key"], scope_key);

    // A scope comes only from a checked path; a caller cannot claim one.
    let ledger = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger");
    let before = std::fs::read_to_string(&ledger).expect("ledger before");
    let claimed = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,"by":"user","to":["user"],"text":"claimed",
            "message_mode":"send","scope_key":scope_key
        }),
    );
    let error = claimed.error.expect("claimed scope");
    assert_eq!(error.code, "unknown_arguments");
    assert_eq!(error.details["unknown"], json!(["scope_key"]));
    assert_eq!(
        std::fs::read_to_string(&ledger).expect("ledger after"),
        before
    );
}

#[test]
fn message_paths_select_the_innermost_project_in_either_attachment_order() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let parent = temp.path().join("workspace");
    let child = parent.join("api");
    let file = child.join("src/note.txt");
    let sibling = parent.join("api-docs");
    std::fs::create_dir_all(child.join("src")).expect("child");
    std::fs::create_dir(&sibling).expect("sibling");
    std::fs::write(&file, "example").expect("file");

    for (first, second) in [(&parent, &child), (&child, &parent)] {
        let a = call(&home, "attach", json!({"path":first,"by":"user"}));
        let group_id = &a.result["group_id"];
        let b = call(
            &home,
            "attach",
            json!({"group_id":group_id,"path":second,"by":"user"}),
        );
        let (outer, inner) = if first == &parent {
            (&a.result["scope_key"], &b.result["scope_key"])
        } else {
            (&b.result["scope_key"], &a.result["scope_key"])
        };
        assert_ne!(outer, inner);
        for (path, expected) in [
            (&parent, outer),
            (&child, inner),
            (&file, inner),
            (&sibling, outer),
        ] {
            let sent = call(
                &home,
                "send",
                json!({
                    "group_id":group_id,"by":"user","to":["user"],"text":"see note",
                    "message_mode":"send","path":path
                }),
            );
            let event = &sent.result["event"];
            assert_eq!(&event["scope_key"], expected, "{first:?} first, {path:?}");
            assert_eq!(&event["data"]["scope_key"], expected);
        }

        // The second attachment is active. A file message uses that workspace
        // even when the request names another project in the singular path.
        let sent = call(
            &home,
            "send_files",
            json!({
                "group_id":group_id,"by":"user","to":["user"],"message_mode":"send",
                "paths":[file],"path":first
            }),
        );
        let event = &sent.result["event"];
        assert_eq!(event["scope_key"], b.result["scope_key"]);
        assert_eq!(
            event["data"]["path"],
            json!(second.canonicalize().expect("root"))
        );
    }
}

#[test]
fn retired_delegation_is_rejected_and_user_cross_group_reply_still_works() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let source = call(&home, "group_create", json!({"title":"source","by":"user"}));
    let destination = call(
        &home,
        "group_create",
        json!({"title":"destination","by":"user"}),
    );
    let source_id = source.result["group"]["group_id"].as_str().expect("source");
    let destination_id = destination.result["group"]["group_id"]
        .as_str()
        .expect("destination");
    call(
        &home,
        "actor_add",
        json!({"group_id":source_id,"actor_id":"source-lead","by":"user"}),
    );
    call(
        &home,
        "actor_add",
        json!({"group_id":destination_id,"actor_id":"target-lead","by":"user"}),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    for group_id in [source_id, destination_id] {
        store
            .mutate(group_id, |group| {
                group.state = cccc_contracts::GroupState::Paused;
                Ok(())
            })
            .expect("pause fixture");
    }

    let direct = call(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "to":["target-lead"],"text":"schema","message_mode":"send"
        }),
    );
    assert_eq!(direct.result["src_event"], direct.result["source_event"]);
    assert_eq!(direct.result["dst_event"], direct.result["event"]);
    assert_eq!(direct.result["source_event"]["by"], "user");
    assert_eq!(direct.result["event"]["by"], format!("{source_id}::user"));

    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":destination_id,"by":"target-lead",
            "reply_to":direct.result["event"]["id"],
            "text":"answer","message_mode":"send"
        }),
    );
    assert_eq!(reply.result["dst_event"]["group_id"], source_id);
    assert_eq!(reply.result["dst_event"]["data"]["to"], json!(["user"]));
    assert_eq!(
        reply.result["dst_event"]["data"]["reply_to"],
        direct.result["source_event"]["id"]
    );

    let source_ledger = store.ledger_path(source_id).expect("source ledger");
    let target_ledger = store.ledger_path(destination_id).expect("target ledger");
    let before_source = std::fs::read(&source_ledger).expect("source history");
    let before_target = std::fs::read(&target_ledger).expect("target history");
    let delegated = call_raw(
        &home,
        "relay_user_delegation",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"user",
            "text":"#destination 请处理","source_event_id":"source-message"
        }),
    );
    assert!(!delegated.ok);
    assert_eq!(delegated.error.expect("error").code, "unknown_op");
    assert_eq!(
        std::fs::read(source_ledger).expect("source history"),
        before_source
    );
    assert_eq!(
        std::fs::read(target_ledger).expect("target history"),
        before_target
    );
}

async fn wait_for(client: &DaemonClient, group_id: &str, expected: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let tail = daemon_call(
            client,
            "terminal_tail",
            json!({"group_id":group_id,"actor_id":"peer1","strip_ansi":false}),
        )
        .await;
        if tail.result["text"]
            .as_str()
            .unwrap_or_default()
            .contains(expected)
        {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "PTY did not receive {expected:?}; tail={:?}",
            tail.result["text"].as_str().unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn stopped_peer_group(home: &HomeLayout, title: &str) -> String {
    let created = call(home, "group_create", json!({"title":title,"by":"user"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(home, "group_stop", json!({"group_id":group_id,"by":"user"}));
    call(
        home,
        "actor_add",
        json!({
            "group_id":group_id,"actor_id":"peer1","runtime":"custom",
            "command":["sh","-c","exit 0"],"by":"user"
        }),
    );
    group_id
}

async fn daemon_call(client: &DaemonClient, op: &str, args: Value) -> DaemonResponse {
    let request = DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().cloned().unwrap_or_else(Map::new),
    };
    let response = client.call(&request).await.expect("daemon request");
    assert!(
        response.ok,
        "{op} failed: {:?}",
        response.error.as_ref().map(|error| &error.message)
    );
    response
}

async fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition timed out"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Fail ledger appends while reads still work. Root/CAP_DAC_OVERRIDE bypass
/// mode bits; such a run skips the case rather than pretending it was tested.
fn block_ledger_writes(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444)).expect("read-only");
    if std::fs::OpenOptions::new().append(true).open(path).is_ok() {
        allow_ledger_writes(path);
        eprintln!("ledger write-failure case skipped: this process bypasses file mode bits");
        return false;
    }
    true
}

fn allow_ledger_writes(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).expect("writable");
}

#[test]
fn message_writes_reject_unknown_arguments_before_any_effect() {
    let temp = tempfile::tempdir().expect("tempdir");
    let scope = temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("payload.bin"), b"never stored").expect("payload");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let create = |title: &str| {
        call(&home, "group_create", json!({"title":title,"by":"user"})).result["group"]["group_id"]
            .as_str()
            .expect("group id")
            .to_owned()
    };
    let group_id = create("unknown-arguments");
    let destination_id = create("unknown-arguments-destination");
    call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":scope,"by":"user"}),
    );
    // A command that exits at once, so no real provider starts even if a
    // check is removed and a message wakes an Actor.
    for actor in ["lead", "peer1"] {
        call(
            &home,
            "actor_add",
            json!({
                "group_id":group_id,"actor_id":actor,"runtime":"custom",
                "command":["/bin/true"],"by":"user"
            }),
        );
    }
    let parent = call(
        &home,
        "send",
        json!({"group_id":group_id,"by":"user","to":["lead"],"text":"question","message_mode":"mail"}),
    )
    .result["event"]["id"]
        .as_str()
        .expect("parent")
        .to_owned();

    let store = GroupStore::new(home.clone()).expect("store");
    let blob_dir = store.state_dir(&group_id).expect("state").join("blobs");
    // The ledger, blob, task and Group document changes these requests could
    // make; an Actor wake-up changes the Group document.
    let effects = || {
        let ledger = |id: &str| {
            std::fs::read_to_string(store.ledger_path(id).expect("ledger")).unwrap_or_default()
        };
        let blobs = std::fs::read_dir(&blob_dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .count();
        let tasks = call(
            &home,
            "context_get",
            json!({"group_id":group_id,"by":"user"}),
        )
        .result["coordination"]["tasks"]
            .clone();
        let group = serde_json::to_value(store.load(&group_id).expect("group")).expect("doc");
        (
            ledger(&group_id),
            ledger(&destination_id),
            blobs,
            tasks,
            group,
        )
    };
    let rejected = |op: &str, args: Value, unknown: &[&str]| {
        let error = call_raw(&home, op, args)
            .error
            .unwrap_or_else(|| panic!("{op} accepted an unknown argument"));
        assert_eq!(error.code, "unknown_arguments", "{op}: {}", error.message);
        assert_eq!(error.details["unknown"], json!(unknown), "{op}");
        assert_eq!(error.details["new_side_effects"], false, "{op}");
        assert!(
            !error.message.contains("never-echoed"),
            "{op}: {}",
            error.message
        );
    };
    let before = effects();

    // A misspelt mode, question options at the top level, a guessed
    // recipients field: each was stored or ignored before.
    rejected(
        "send",
        json!({"group_id":group_id,"by":"user","to":["peer1"],"text":"t","message_mode":"send","mdoe":"never-echoed"}),
        &["mdoe"],
    );
    rejected(
        "message_send",
        json!({
            "group_id":group_id,"by":"lead","to":["user"],"text":"t","message_mode":"request_reply",
            "question":{"v":1,"prompt":"Which?"},"options":[{"label":"A"},{"label":"B"}]
        }),
        &["options"],
    );
    rejected(
        "send",
        json!({"group_id":group_id,"by":"user","recipients":["peer1"],"text":"t","message_mode":"send","scope_key":"s"}),
        &["recipients", "scope_key"],
    );
    rejected(
        "reply",
        json!({"group_id":group_id,"by":"lead","reply_to":parent,"text":"t","thread":"t1"}),
        &["thread"],
    );
    rejected(
        "send_files",
        json!({"group_id":group_id,"by":"user","paths":["payload.bin"],"to":["peer1"],"message_mode":"send","caption":"c"}),
        &["caption"],
    );
    for operation in ["connect_send", "connect_send_files"] {
        rejected(
            operation,
            json!({
                "group_id":group_id,"by":"user","instance_id":"unresolved-peer",
                "target_group_id":"remote-group","client_id":"never-accepted",
                "text":"never-echoed","paths":["payload.bin"],
                "message_mode":"send","mdoe":"never-echoed"
            }),
            &["mdoe"],
        );
    }
    rejected(
        "message_upload_preflight",
        json!({
            "operation":"send","has_attachments":true,"group_id":group_id,"by":"user",
            "to":["peer1"],"text":"t","message_mode":"send","paths":["payload.bin"]
        }),
        &["paths"],
    );
    rejected(
        "send_cross_group",
        json!({"group_id":group_id,"dst_group_id":destination_id,"by":"user","text":"t","message_mode":"send","dst_to":["@foreman"]}),
        &["dst_to"],
    );
    rejected(
        "tracked_send",
        json!({"group_id":group_id,"by":"user","to":["peer1"],"title":"T","text":"t","message_mode":"mail"}),
        &["message_mode"],
    );
    rejected(
        "system_notify",
        json!({"group_id":group_id,"by":"system","kind":"info","title":"T","text":"t","format":"markdown"}),
        &["format"],
    );
    rejected(
        "slash_skill_dispatch",
        json!({"group_id":group_id,"by":"user","task_text":"t","command":"/x","capability_id":"skill:x","text":"overwritten"}),
        &["text"],
    );
    assert!(effects() == before, "a rejected request had an effect");

    // Fields a handler refuses itself keep their own error.
    let legacy = call_raw(
        &home,
        "reply",
        json!({"group_id":group_id,"by":"lead","reply_to":parent,"text":"t","priority":"urgent"}),
    );
    assert_eq!(
        legacy.error.as_ref().map(|error| error.code.as_str()),
        Some("unsupported_message_fields")
    );

    // An accepted request still replays; a retry that adds an unknown key
    // fails without replaying.
    let request = json!({"group_id":group_id,"by":"user","to":["peer1"],"text":"once","message_mode":"mail","client_id":"stable"});
    let first = call(&home, "send", request.clone());
    let again = call(&home, "send", request.clone());
    assert_eq!(again.result["duplicate"], true);
    assert_eq!(again.result["event"]["id"], first.result["event"]["id"]);
    let mut changed = request.as_object().cloned().expect("request");
    changed.insert("mdoe".into(), json!("mail"));
    rejected("send", Value::Object(changed), &["mdoe"]);

    // Shapes earlier MCP versions send are still accepted: a raw
    // idempotency key and no mode on a reply, `actor_id` on a notification.
    call(
        &home,
        "reply",
        json!({"group_id":group_id,"by":"lead","actor_id":"lead","reply_to":parent,"text":"ok","idempotency_key":"old-reply"}),
    );
    call(
        &home,
        "system_notify",
        json!({"group_id":group_id,"by":"lead","actor_id":"peer1","kind":"info","title":"T","message":"m"}),
    );
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = call_raw(home, op, args);
    assert!(
        response.ok,
        "{op} failed: {:?}",
        response.error.as_ref().map(|error| &error.message)
    );
    response
}

fn call_raw(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let request = DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().cloned().unwrap_or_else(Map::new),
    };
    cccc_daemon::handle_request(home, &request)
}

#[test]
fn antigravity_recovers_failed_startup_with_bounded_automatic_delivery() {
    // Public CLI resolution is part of native MCP preparation. Give this test
    // its own launcher without changing the environment of parallel tests.
    if std::env::var_os("CCCC_TEST_AGY_DELIVERY_CHILD").is_none() {
        let temp = tempfile::tempdir().expect("launcher fixture");
        let launcher = temp.path().join("cccc");
        std::fs::write(&launcher, b"fixture launcher (never invoked)").expect("launcher");
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "antigravity_recovers_failed_startup_with_bounded_automatic_delivery",
                "--nocapture",
            ])
            .env("CCCC_TEST_AGY_DELIVERY_CHILD", "1")
            .env("CCCC_LAUNCHER_PATH", launcher)
            .output()
            .expect("isolated test process");
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"startup-recovery","by":"user"}),
    );
    let gid = created.result["group"]["group_id"]
        .as_str()
        .expect("startup fixture");
    call(
        &home,
        "attach",
        json!({"group_id":gid,"path":temp.path(),"by":"user"}),
    );
    let script = temp.path().join("input.py");
    let provider_home = temp.path().join("provider-home");
    let config = provider_home.join(".gemini/config/mcp_config.json");
    std::fs::create_dir_all(config.parent().expect("config directory")).expect("provider home");
    std::fs::write(
        &config,
        r#"{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"]}}}"#,
    )
    .expect("isolated, already configured MCP");
    // First-run onboarding is done in this HOME: the startup gate it would hold is
    // covered elsewhere, and this test is about recovering from failed starts.
    let onboarding = provider_home.join(".gemini/antigravity-cli/cache/onboarding.json");
    std::fs::create_dir_all(onboarding.parent().expect("onboarding directory"))
        .expect("onboarding cache");
    std::fs::write(&onboarding, r#"{"onboardingComplete":true}"#).expect("finished onboarding");
    let received = temp.path().join("received");
    let fixture = r#"#!/usr/bin/env python3
import os,sys,tty,pathlib
root=pathlib.Path(sys.argv[1]);tty.setraw(0)
os.write(1,'\x1b[?2004hAntigravity CLI 1.5.16\r\n──────────\r\n>\r\n──────────\r\n? for shortcuts\r\n'.encode())
while True:
 data=os.read(0,65536)
 if not data:break
 with (root/'received').open('ab') as f:f.write(data)
"#;
    // The executable is temporarily absent. Exercise real startup failures and
    // the existing pending worker, without involving operator-confirmation APIs.
    call(
        &home,
        "actor_add",
        json!({"group_id":gid,"actor_id":"agy","runtime":"antigravity",
        "command":[script,temp.path()],"env":{"HOME":provider_home,"USERPROFILE":provider_home},"by":"user"}),
    );
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let sources = (0..70)
            .map(|index| {
                call(
                    &home,
                    "send",
                    json!({"group_id":gid,"by":"user","to":["agy"],
                "text":format!("QUEUED_TASK_{index}_END"),"message_mode":"send"}),
                )
            })
            .collect::<Vec<_>>();
        std::thread::sleep(Duration::from_secs(4));
        assert!(!received.exists(), "failed startup cannot accept input");
        std::fs::write(&script, fixture).expect("install fixture");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .expect("fixture executable");
        let ids = sources
            .iter()
            .map(|source| &source.result["event"]["id"])
            .collect::<Vec<_>>();
        let ledger_path = GroupStore::new(home.clone())
            .expect("startup fixture")
            .ledger_path(gid)
            .expect("startup fixture");
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            let events = ledger::read_all(&ledger_path).expect("startup fixture");
            if ids.iter().all(|id| {
                events.iter().any(|e| {
                    e.kind == "runtime.delivery"
                        && &e.data["source_event_id"] == *id
                        && e.data["state"] == "accepted"
                })
            }) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "existing queue must resume"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
        let input = std::fs::read_to_string(&received).expect("startup fixture");
        assert!(!input.contains("MCP setup request"));
        assert_eq!(input.matches("[CCCC] You are agy").count(), 1);
        for index in 0..70 {
            assert_eq!(
                input.matches(&format!("QUEUED_TASK_{index}_END")).count(),
                1
            );
        }
        assert!(
            input.matches('\r').count() >= 2,
            "waiting work must retain bounded submissions"
        );
        for submission in input.split('\r') {
            assert!(
                submission.matches("QUEUED_TASK_").count() <= 64,
                "failed startup must not grow the deferred batch beyond its limit"
            );
        }
        let events = ledger::read_all(&ledger_path).expect("startup fixture");
        assert_eq!(
            events.iter().filter(|e| e.kind == "chat.message").count(),
            70
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e.kind == "runtime.delivery" && e.data["state"] == "accepted")
                .count(),
            70
        );
    }));
    call(&home, "group_stop", json!({"group_id":gid,"by":"user"}));
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[test]
fn reply_strips_forwarded_inbound_markers_so_the_event_relays_to_im() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"reply-marker-scrub","by":"user"}),
    );
    let gid = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(
        &home,
        "actor_add",
        json!({
            "group_id":gid,"actor_id":"peer1","runtime":"custom","submit":"newline",
            "command":["sh","-c","sleep 30"],"by":"user"
        }),
    );
    // An inbound IM message carries transport/source markers in its data.
    let source = call(
        &home,
        "send",
        json!({
            "group_id":gid,"by":"user","to":["peer1"],"text":"inbound",
            "message_mode":"send",
            "transport":"im","im_platform":"telegram","im_chat_id":"42",
            "im_thread_id":"","source_platform":"telegram",
            "source_user_id":"u1","source_message_id":"42:9"
        }),
    );
    let source_id = source.result["event"]["id"].clone();

    // Helpers that forward the source event's data into the reply args must
    // not poison the outbound event: it is new traffic, not an IM echo.
    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":gid,"by":"peer1","reply_to":source_id,"text":"back",
            "transport":"im","im_platform":"telegram","im_chat_id":"42",
            "source_platform":"telegram","source_user_id":"u1",
            "source_message_id":"42:9"
        }),
    );
    let data = &reply.result["event"]["data"];
    for key in [
        "transport",
        "im_platform",
        "im_chat_id",
        "im_thread_id",
        "source_platform",
        "source_user_id",
        "source_message_id",
    ] {
        assert!(data.get(key).is_none(), "key {key} must be scrubbed");
    }
    assert_eq!(data["reply_to"], source_id);
}

#[test]
fn local_cross_group_reply_routes_back_to_origin_and_threads_there() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let source = call(&home, "group_create", json!({"title":"source","by":"user"}));
    let destination = call(
        &home,
        "group_create",
        json!({"title":"destination","by":"user"}),
    );
    let source_id = source.result["group"]["group_id"].as_str().expect("source");
    let destination_id = destination.result["group"]["group_id"]
        .as_str()
        .expect("destination");
    for (group_id, actor_id) in [(source_id, "sender"), (destination_id, "receiver")] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }
    let store = GroupStore::new(home.clone()).expect("store");
    for group_id in [source_id, destination_id] {
        store
            .mutate(group_id, |group| {
                group.state = cccc_contracts::GroupState::Paused;
                Ok(())
            })
            .expect("pause fixture");
    }
    let sent = call(
        &home,
        "send_cross_group",
        json!({
            "group_id":source_id,"dst_group_id":destination_id,"by":"sender",
            "to":["receiver"],"text":"question","message_mode":"request_reply"
        }),
    );
    let source_event_id = sent.result["source_event"]["id"].clone();
    let delivered_id = sent.result["event"]["id"].clone();
    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":destination_id,"by":"receiver","reply_to":delivered_id,
            "text":"answer","message_mode":"mail","client_id":"cross-reply"
        }),
    );
    assert_eq!(reply.result["transport"], "local");
    assert_eq!(reply.result["dst_event"]["group_id"], source_id);
    assert_eq!(
        reply.result["dst_event"]["by"],
        format!("{destination_id}::receiver")
    );
    assert_eq!(reply.result["dst_event"]["data"]["to"], json!(["sender"]));
    assert_eq!(
        reply.result["dst_event"]["data"]["reply_to"],
        source_event_id
    );

    assert_eq!(reply.result["event"]["group_id"], destination_id);
    assert_eq!(reply.result["event"]["by"], "receiver");
    assert_eq!(reply.result["event"]["data"]["reply_to"], delivered_id);
    assert_eq!(reply.result["message_mode"], "mail");
    let status = call(
        &home,
        "ledger_statuses",
        json!({
            "group_id":destination_id, "event_ids":[delivered_id]
        }),
    );
    assert_eq!(
        status.result["statuses"][delivered_id.as_str().expect("delivered id")]["obligation_status"]
            ["receiver"]["replied"],
        true
    );

    let count = |group_id| {
        ledger::read_all(&store.ledger_path(group_id).expect("path"))
            .expect("events")
            .len()
    };
    let before = (count(source_id), count(destination_id));
    let repeated = call(
        &home,
        "reply",
        json!({
            "group_id":destination_id, "by":"receiver", "reply_to":delivered_id,
            "text":"answer", "message_mode":"mail", "client_id":"cross-reply"
        }),
    );
    assert_eq!(repeated.result["event"], reply.result["event"]);
    assert_eq!(repeated.result["dst_event"], reply.result["dst_event"]);
    assert_eq!(repeated.result["duplicate"], true);
    assert_eq!((count(source_id), count(destination_id)), before);
    for to in [
        json!([format!("{destination_id}::receiver")]),
        json!([format!("{source_id}::sender"), "receiver"]),
        json!([format!("{source_id}::sender"), "g_other::sender"]),
    ] {
        let rejected = call_raw(
            &home,
            "reply",
            json!({
                "group_id":destination_id,"by":"receiver","reply_to":delivered_id,
                "text":"invalid audience","to":to,"message_mode":"mail"
            }),
        );
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("invalid_recipient")
        );
    }
    assert_eq!((count(source_id), count(destination_id)), before);

    // Simulate failure after the local audit event was accepted. Retry must
    // recover the remote parent from that event, without duplicating either copy.
    // The origin stays readable: replies prove their route from its ledger.
    let path = store.ledger_path(source_id).expect("ledger path");
    if !block_ledger_writes(&path) {
        return;
    }
    let pending = call_raw(
        &home,
        "reply",
        json!({
            "group_id":destination_id, "by":"receiver", "reply_to":delivered_id,
            "text":"retry answer", "message_mode":"mail", "client_id":"partial-reply"
        }),
    );
    allow_ledger_writes(&path);
    assert!(!pending.ok);
    assert_eq!(
        (count(source_id), count(destination_id)),
        (before.0, before.1 + 1)
    );
    let recovered = call(
        &home,
        "reply",
        json!({
            "group_id":destination_id, "by":"receiver", "reply_to":delivered_id,
            "text":"retry answer", "message_mode":"mail", "client_id":"partial-reply"
        }),
    );
    assert_eq!(recovered.result["event"]["data"]["reply_to"], delivered_id);
    assert_eq!(
        recovered.result["dst_event"]["data"]["reply_to"],
        source_event_id
    );
    assert_eq!(
        (count(source_id), count(destination_id)),
        (before.0 + 1, before.1 + 1)
    );
}

#[test]
fn cross_group_retries_reject_conflicting_routes_even_after_partial_delivery() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let origin = store.create("origin", "").expect("origin");
    let receiver = store.create("receiver", "").expect("receiver");
    let other = store.create("other", "").expect("other");
    let parent = |group_id: &str| {
        call(
            &home,
            "send_cross_group",
            json!({
                "group_id":group_id,"dst_group_id":receiver.group_id,"by":"user",
                "to":["user"],"text":"question","message_mode":"send"
            }),
        )
    };
    let first = parent(&origin.group_id);
    let second = parent(&other.group_id);
    let local = call(
        &home,
        "send",
        json!({"group_id":receiver.group_id,"text":"local","to":["user"],"message_mode":"send"}),
    );
    let read = |group_id: &str| {
        ledger::read_all(&store.ledger_path(group_id).expect("ledger path")).expect("ledger")
    };
    for partial in [false, true] {
        let client_id = if partial { "partial" } else { "delivered" };
        let original_args = json!({
            "group_id":receiver.group_id,"by":"user","reply_to":first.result["dst_event"]["id"],
            "text":"original answer","message_mode":"send","client_id":client_id
        });
        let path = store.ledger_path(&origin.group_id).expect("ledger path");
        if partial && !block_ledger_writes(&path) {
            continue;
        }
        let accepted = call_raw(&home, "reply", original_args.clone());
        if partial {
            allow_ledger_writes(&path);
        }
        assert_eq!(accepted.ok, !partial);
        let before = (
            read(&origin.group_id),
            read(&receiver.group_id),
            read(&other.group_id),
        );
        // A changed parent must not route the accepted reply into another Group,
        // or turn an incomplete cross-group delivery into a local duplicate.
        for reply_to in [
            &second.result["dst_event"]["id"],
            &local.result["event"]["id"],
        ] {
            let mut retry = original_args.clone();
            retry["reply_to"] = reply_to.clone();
            let rejected = call_raw(&home, "reply", retry);
            assert!(
                !rejected.ok,
                "a reused client_id must keep its accepted parent"
            );
            assert_eq!(
                rejected.error.as_ref().map(|error| error.code.as_str()),
                Some("idempotency_conflict")
            );
        }
        let rejected = call_raw(
            &home,
            "send_cross_group",
            json!({
                "group_id":receiver.group_id,"dst_group_id":other.group_id,"by":"user",
                "text":"changed destination","to":["user"],"message_mode":"send","client_id":client_id
            }),
        );
        assert!(!rejected.ok);
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("idempotency_conflict")
        );
        assert_eq!(
            (
                read(&origin.group_id),
                read(&receiver.group_id),
                read(&other.group_id)
            ),
            before
        );
        let recovered = call(&home, "reply", original_args);
        assert_eq!(recovered.result["dst_event"]["group_id"], origin.group_id);
        assert_eq!(
            recovered.result["dst_event"]["data"]["text"],
            "original answer"
        );
        assert_eq!(
            recovered.result["dst_event"]["data"]["reply_to"],
            first.result["src_event"]["id"]
        );
        assert_eq!(read(&other.group_id), before.2);
        assert_eq!(read(&receiver.group_id), before.1);
        assert_eq!(
            read(&origin.group_id).len(),
            before.0.len() + usize::from(partial)
        );
    }
}

#[test]
fn scope_identity_keeps_existing_git_rewrite_attachment_addressable() {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().expect("temporary home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let git_config = temp.path().join("gitconfig");
    std::fs::write(&git_config, "").expect("isolated Git config");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(&project)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &git_config)
            .output()
            .expect("valid test fixture");
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .expect("git output")
            .trim()
            .to_owned()
    };
    git(&["init", "--quiet"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/synthetic/example.git",
    ]);
    git(&[
        "config",
        "--local",
        "url.https://proxy.invalid/synthetic/.insteadOf",
        "https://github.com/synthetic/",
    ]);
    let legacy_remote = cccc_core::scope::normalize_remote(&git(&["remote", "get-url", "origin"]));
    let legacy_key = format!("s_{:x}", Sha256::digest(legacy_remote.as_bytes()))[..14].to_owned();
    let mut scope = cccc_core::scope::detect(&project).expect("detect scope");
    scope.scope_key = legacy_key.clone();
    scope.git_remote = legacy_remote;
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("existing", "").expect("Group");
    cccc_core::group_scope::attach(&store, &group.group_id, scope).expect("attach scope");
    let result = call_raw(
        &home,
        "group_use",
        json!({"group_id":group.group_id,"path":project,"by":"user"}),
    );
    assert!(
        result.ok,
        "The already-attached unchanged directory must remain usable: {:?}",
        result.error
    );
}

cccc_daemon::session_owner_test_entry!();
