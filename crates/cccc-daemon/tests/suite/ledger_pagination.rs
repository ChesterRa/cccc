// Included by the crate-level integration test harness.
use cccc_contracts::{DaemonRequest, DaemonResponse, Event};
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};

#[test]
fn chat_pagination_filters_noise_before_applying_limit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"pagination"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");

    for index in 0..5 {
        append(&home, group_id, "chat.message", &format!("chat-{index}"));
        for noise in 0..30 {
            append(
                &home,
                group_id,
                "actor.activity",
                &format!("noise-{index}-{noise}"),
            );
        }
    }

    let tail = call(
        &home,
        "ledger_tail",
        json!({"group_id":group_id,"kind":"chat","limit":2}),
    );
    assert_eq!(ids(&tail), ["chat-3", "chat-4"]);
    assert_eq!(tail.result["count"], 2);
    assert_eq!(tail.result["has_more"], true);

    let older = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"chat","before":"chat-3","limit":2}),
    );
    assert_eq!(ids(&older), ["chat-1", "chat-2"]);
    assert_eq!(older.result["has_more"], true);

    let oldest = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"chat","before":"chat-1","limit":2}),
    );
    assert_eq!(ids(&oldest), ["chat-0"]);
    assert_eq!(oldest.result["has_more"], false);
}

#[test]
fn messages_kind_pages_chat_and_notifications_without_internal_events() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"messages"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for index in 0..3 {
        append(&home, group_id, "chat.message", &format!("chat-{index}"));
        append(
            &home,
            group_id,
            "runtime.delivery",
            &format!("noise-{index}"),
        );
        append(&home, group_id, "system.notify", &format!("notify-{index}"));
        append(&home, group_id, "mail.read", &format!("read-{index}"));
    }

    let latest = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"messages","limit":4}),
    );
    assert_eq!(ids(&latest), ["chat-1", "notify-1", "chat-2", "notify-2"]);
    assert_eq!(latest.result["count"], 4);
    assert_eq!(latest.result["has_more"], true);
    let older = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"messages","before":"chat-1","limit":4}),
    );
    assert_eq!(ids(&older), ["chat-0", "notify-0"]);
    assert_eq!(older.result["has_more"], false);

    let all = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"all","limit":2}),
    );
    assert_eq!(ids(&all), ["notify-2", "read-2"]);

    let window = call(
        &home,
        "ledger_window",
        json!({"group_id":group_id,"kind":"messages","center":"notify-1","before":1,"after":1}),
    );
    assert_eq!(ids(&window), ["chat-1", "notify-1", "chat-2"]);

    for limit in [0, 5] {
        let tail = call_raw(
            &home,
            "ledger_tail",
            json!({"group_id":group_id,"kind":"messages","limit":limit}),
        );
        assert_eq!(
            tail.error.map(|error| error.code).as_deref(),
            Some("invalid_args"),
            "ledger_tail must reject kind=messages (limit {limit})"
        );
    }
}

#[test]
fn sender_union_uses_one_history_cursor_and_filters_before_limiting() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"sender union"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    for index in 0..10 {
        let mut event = Event::new("chat.message", group_id);
        event.id = format!("message-{index}");
        event.by = ["lead", "other", "peer"][index % 3].into();
        event.data.insert("text".into(), json!("matching text"));
        append_event(&home, &event);
        append(&home, group_id, "actor.activity", &format!("noise-{index}"));
    }
    let query = json!({"group_id":group_id,"kind":"chat","by_any":["lead","peer"],"limit":3});
    let latest = call(&home, "ledger_search", query.clone());
    assert_eq!(ids(&latest), ["message-6", "message-8", "message-9"]);
    assert_eq!(latest.result["has_more"], true);
    let mut older = query.clone();
    older["before"] = json!("message-6");
    let older = call(&home, "ledger_search", older);
    assert_eq!(ids(&older), ["message-2", "message-3", "message-5"]);
    let mut oldest = query.clone();
    oldest["before"] = json!("message-2");
    let oldest = call(&home, "ledger_search", oldest);
    assert_eq!(ids(&oldest), ["message-0"]);
    assert_eq!(oldest.result["has_more"], false);
    let mut after = query.clone();
    after["after"] = json!("message-3");
    after["limit"] = json!(2);
    let after = call(&home, "ledger_search", after);
    assert_eq!(ids(&after), ["message-5", "message-6"]);
    assert_eq!(after.result["has_more"], true);
    let mut exact = query;
    exact["by"] = json!("lead");
    assert_eq!(
        ids(&call(&home, "ledger_search", exact)),
        ["message-3", "message-6", "message-9"]
    );
}

#[test]
fn attachment_filter_keeps_chat_messages_with_attachments_across_pages() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"attachments"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    let file = json!([{"path":"state/blobs/0123","title":"report.pdf"}]);
    // Every third message carries an attachment; the others carry none, an empty
    // array or a non-array value, and a notification with attachments never matches.
    for index in 0..9 {
        let mut event = Event::new("chat.message", group_id);
        event.id = format!("message-{index}");
        event.by = ["lead", "peer"][index % 2].into();
        event.data.insert("text".into(), json!("text"));
        match index % 3 {
            0 => {
                event.data.insert("attachments".into(), file.clone());
            }
            1 => {
                event.data.insert("attachments".into(), json!([]));
            }
            _ => {
                event.data.insert("attachments".into(), json!("report.pdf"));
            }
        }
        append_event(&home, &event);
        let mut notice = Event::new("system.notify", group_id);
        notice.id = format!("notice-{index}");
        notice.data.insert("attachments".into(), file.clone());
        append_event(&home, &notice);
    }
    let query = json!({"group_id":group_id,"kind":"all","has_attachments":true,"limit":2});
    let latest = call(&home, "ledger_search", query.clone());
    assert_eq!(ids(&latest), ["message-3", "message-6"]);
    assert_eq!(latest.result["has_more"], true);
    let mut older = query.clone();
    older["before"] = json!("message-3");
    let older = call(&home, "ledger_search", older);
    assert_eq!(ids(&older), ["message-0"]);
    assert_eq!(older.result["has_more"], false);
    let mut with_sender = query.clone();
    with_sender["by_any"] = json!(["lead"]);
    with_sender["limit"] = json!(10);
    assert_eq!(
        ids(&call(&home, "ledger_search", with_sender)),
        ["message-0", "message-6"]
    );
    let mut unrestricted = query;
    unrestricted["has_attachments"] = json!(false);
    unrestricted["kind"] = json!("chat");
    unrestricted["limit"] = json!(20);
    assert_eq!(ids(&call(&home, "ledger_search", unrestricted)).len(), 9);
    for value in [json!("true"), json!(1)] {
        let response = call_raw(
            &home,
            "ledger_search",
            json!({"group_id":group_id,"has_attachments":value}),
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("invalid attachment filter").code,
            "invalid_args"
        );
    }
}

#[test]
fn invalid_sender_collections_do_not_silently_remove_the_filter() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"invalid senders"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    for value in [json!("lead"), json!(["lead", 1]), json!([""])] {
        let response = call_raw(
            &home,
            "ledger_search",
            json!({"group_id":group_id,"by_any":value}),
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("invalid senders").code,
            "invalid_args"
        );
    }
    let empty = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"chat","by_any":[]}),
    );
    assert!(ids(&empty).is_empty());
}

#[test]
fn message_window_is_centered_and_reports_both_directions() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"window"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for index in 0..7 {
        append(&home, group_id, "chat.message", &format!("chat-{index}"));
    }

    let window = call(
        &home,
        "ledger_window",
        json!({"group_id":group_id,"kind":"chat","center":"chat-3","before":2,"after":2}),
    );
    assert_eq!(
        ids(&window),
        ["chat-1", "chat-2", "chat-3", "chat-4", "chat-5"]
    );
    assert_eq!(window.result["center_index"], 2);
    assert_eq!(window.result["has_more_before"], true);
    assert_eq!(window.result["has_more_after"], true);
}

#[test]
fn reply_persists_quote_snapshot_for_refresh_rendering() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"reply quote"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    call(
        &home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"lead","by":"user"}),
    );
    append(&home, group_id, "chat.message", "target");

    let reply = call(
        &home,
        "reply",
        json!({
            "group_id":group_id,
            "reply_to":"target",
            "text":"response",
            "by":"lead"
        }),
    );

    assert_eq!(reply.result["event"]["data"]["reply_to"], "target");
    assert_eq!(reply.result["event"]["data"]["quote_text"], "target");
}

#[test]
fn message_persists_immutable_sender_snapshot() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"sender snapshot"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    let avatar = cccc_core::blobs::store(&home, group_id, b"original avatar").expect("avatar");
    call(
        &home,
        "actor_add",
        json!({
            "group_id":group_id,
            "actor_id":"alice",
            "title":"Original title",
            "runtime":"claude",
            "avatar_asset_path":avatar.path,
            "by":"user"
        }),
    );

    // The snapshot is the host's; a caller cannot supply it.
    let spoofed = call_raw(
        &home,
        "send",
        json!({
            "group_id":group_id,
            "by":"alice",
            "to":["user"],
            "text":"hello",
            "message_mode":"send",
            "sender_title":"Spoofed title",
            "sender_runtime":"custom",
            "sender_avatar_path":"state/blobs/spoofed"
        }),
    );
    let error = spoofed.error.expect("spoofed snapshot");
    assert_eq!(error.code, "unknown_arguments");
    assert_eq!(
        error.details["unknown"],
        json!(["sender_avatar_path", "sender_runtime", "sender_title"])
    );
    let sent = call(
        &home,
        "send",
        json!({"group_id":group_id,"by":"alice","to":["user"],"text":"hello","message_mode":"send"}),
    );
    let event_id = sent.result["event"]["id"].as_str().expect("event id");
    call(
        &home,
        "actor_update",
        json!({
            "group_id":group_id,
            "actor_id":"alice",
            "title":"Changed title",
            "avatar_asset_path":"",
            "by":"user"
        }),
    );

    let window = call(
        &home,
        "ledger_window",
        json!({"group_id":group_id,"kind":"chat","center":event_id,"before":0,"after":0}),
    );
    let data = &window.result["events"][0]["data"];
    assert_eq!(data["sender_title"], "Original title");
    assert_eq!(data["sender_runtime"], "claude");
    assert_eq!(data["sender_avatar_path"], avatar.path);
}

#[test]
fn ledger_statuses_restore_read_and_reply_state() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"message statuses"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id");
    for actor_id in ["alice", "bob"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
        );
    }
    let sent = call(
        &home,
        "send",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":["alice"],
            "text":"please respond",
            "message_mode":"request_reply"
        }),
    );
    let request_event_id = sent.result["event"]["id"]
        .as_str()
        .expect("event id")
        .to_owned();
    let mail = call(
        &home,
        "send",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":["alice"],
            "text":"read when ready",
            "message_mode":"mail"
        }),
    );
    let mail_event_id = mail.result["event"]["id"]
        .as_str()
        .expect("Mail event id")
        .to_owned();
    call(
        &home,
        "send",
        json!({
            "group_id":group_id,
            "by":"user",
            "to":[],
            "text":"proxied user message",
            "reply_to":request_event_id,
            "actor_id":"alice",
            "message_mode":"send"
        }),
    );

    let before = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[request_event_id,mail_event_id]}),
    );
    assert_eq!(
        before.result["statuses"][&mail_event_id]["read_status"]["alice"],
        false
    );
    assert_eq!(
        before.result["statuses"][&request_event_id]["obligation_status"]["alice"]["replied"],
        false
    );
    assert!(
        before.result["statuses"][&request_event_id]
            .get("read_status")
            .is_none()
    );
    assert!(
        before.result["statuses"][&mail_event_id]["read_status"]
            .get("bob")
            .is_none()
    );

    call(
        &home,
        "inbox_read",
        json!({"group_id":group_id,"actor_id":"alice","limit":1,"by":"user"}),
    );
    let after_read = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[request_event_id,mail_event_id]}),
    );
    assert_eq!(
        after_read.result["statuses"][&mail_event_id]["read_status"]["alice"],
        true
    );
    assert_eq!(
        after_read.result["statuses"][&request_event_id]["obligation_status"]["alice"]["replied"],
        false
    );
    assert!(
        after_read.result["statuses"][&request_event_id]
            .get("read_status")
            .is_none()
    );
    call(
        &home,
        "reply",
        json!({
            "group_id":group_id,
            "reply_to":request_event_id,
            "text":"done",
            "by":"alice"
        }),
    );

    let after = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[request_event_id,mail_event_id]}),
    );
    assert_eq!(
        after.result["statuses"][&mail_event_id]["read_status"]["alice"],
        true
    );
    let status = &after.result["statuses"][&request_event_id];
    assert!(status.get("read_status").is_none());
    assert_eq!(status["obligation_status"]["alice"]["replied"], true);
    assert_eq!(
        status["obligation_status"]["alice"]["reply_requested"],
        true
    );
    assert!(status.get("ack_status").is_none());

    let single = call(
        &home,
        "message_read_status",
        json!({"group_id":group_id,"event_id":mail_event_id}),
    );
    assert_eq!(single.result["read_status"]["alice"], true);
}

#[test]
fn ledger_and_context_reads_reject_a_missing_group() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    for (op, args) in [
        ("ledger_tail", json!({"group_id":"g_missing"})),
        ("ledger_search", json!({"group_id":"g_missing","q":"x"})),
        (
            "ledger_window",
            json!({"group_id":"g_missing","center":"event-missing"}),
        ),
        (
            "ledger_statuses",
            json!({"group_id":"g_missing","event_ids":["event-missing"]}),
        ),
        (
            "message_read_status",
            json!({"group_id":"g_missing","event_id":"event-missing"}),
        ),
        (
            "context_get",
            json!({"group_id":"g_missing","detail":"summary"}),
        ),
        ("task_list", json!({"group_id":"g_missing"})),
    ] {
        let response = call_raw(&home, op, args);
        assert!(!response.ok, "{op} unexpectedly succeeded");
        assert_eq!(
            response.error.expect("missing-group error").code,
            "group_not_found",
            "{op} returned the wrong error"
        );
    }
}

fn append(home: &HomeLayout, group_id: &str, kind: &str, id: &str) {
    let mut event = Event::new(kind, group_id);
    event.id = id.into();
    event.by = "user".into();
    event.data.insert("text".into(), json!(id));
    append_event(home, &event);
}

fn append_event(home: &HomeLayout, event: &Event) {
    let path = GroupStore::new(home.clone())
        .expect("group store")
        .ledger_path(&event.group_id)
        .expect("ledger path");
    ledger::append(&path, event).expect("append fixture event");
}

fn ids(response: &DaemonResponse) -> Vec<&str> {
    response.result["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| event["id"].as_str().expect("event id"))
        .collect()
}

#[test]
fn ledger_maintenance_rejects_a_deleted_group_without_recreating_it() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"maintenance"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    append(&home, &group_id, "chat.message", "before-delete");
    call(&home, "ledger_snapshot", json!({"group_id":group_id}));
    call(&home, "ledger_compact", json!({"group_id":group_id}));

    call(
        &home,
        "group_delete",
        json!({"group_id":group_id,"by":"user"}),
    );
    let group_dir = home.groups_dir().join(&group_id);
    assert!(!group_dir.exists());
    for op in ["ledger_snapshot", "ledger_compact"] {
        let response = call_raw(&home, op, json!({"group_id":group_id}));
        assert_eq!(
            response.error.map(|error| error.code).as_deref(),
            Some("group_not_found"),
            "{op} must reject a deleted Group"
        );
        assert!(
            !group_dir.exists(),
            "{op} must not recreate the deleted Group's directory"
        );
    }
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = call_raw(home, op, args);
    assert!(response.ok, "{op}: {:?}", response.error);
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

#[test]
fn recorded_ledger_recipient_and_time_filters_compose_with_pagination() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let created = call(&home, "group_create", json!({"title":"ledger filters"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    let mut events: Vec<Event> =
        serde_json::from_str(include_str!("../fixtures/ledger-search/events.json"))
            .expect("recorded events");
    for event in &mut events {
        event.group_id = group_id.into();
        append_event(&home, event);
    }
    let selected = events
        .iter()
        .filter(|event| {
            event
                .data
                .get("to")
                .and_then(Value::as_array)
                .is_some_and(|to| to.contains(&json!("actor-03")))
        })
        .collect::<Vec<_>>();
    assert!(
        selected.len() >= 4,
        "recording must exercise multiple pages"
    );
    let since = &selected[1].ts;
    let until = &selected[selected.len() - 2].ts;
    let expected = selected
        .iter()
        .filter(|event| event.ts >= *since && event.ts <= *until)
        .map(|event| event.id.as_str())
        .collect::<Vec<_>>();
    let query = json!({"group_id":group_id,"kind":"chat","to":"actor-03","since_ts":since,"until_ts":until,"limit":1});
    let latest = call(&home, "ledger_search", query.clone());
    assert_eq!(ids(&latest), [*expected.last().expect("last")]);
    assert_eq!(latest.result["has_more"], true);
    let mut older = query.clone();
    older["before"] = json!(expected.last().expect("cursor"));
    assert_eq!(
        ids(&call(&home, "ledger_search", older)),
        [expected[expected.len() - 2]]
    );
    let mut forward = query.clone();
    forward["after"] = json!(events[0].id);
    assert_eq!(
        ids(&call(&home, "ledger_search", forward.clone())),
        [expected[0]]
    );
    forward["limit"] = json!(200);
    assert_eq!(
        ids(&call(&home, "ledger_search", forward.clone())),
        expected
    );
    forward["by_any"] = json!([selected[1].by]);
    let narrowed = selected
        .iter()
        .filter(|event| event.ts >= *since && event.ts <= *until && event.by == selected[1].by)
        .map(|event| event.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids(&call(&home, "ledger_search", forward)), narrowed);
    let only_since = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"to":"actor-03","since_ts":since}),
    );
    assert_eq!(
        ids(&only_since),
        selected
            .iter()
            .skip(1)
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
    );
    let only_until = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"to":"actor-03","until_ts":until}),
    );
    assert_eq!(
        ids(&only_until),
        selected
            .iter()
            .take(selected.len() - 1)
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
    );
    let wrong_sender = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"to":"actor-03","by":"actor-01"}),
    );
    assert!(ids(&wrong_sender).is_empty());
    // RFC3339 offsets compare instants, not their string spelling.
    let boundary = chrono::DateTime::parse_from_rfc3339(since)
        .expect("timestamp")
        .with_timezone(&chrono::FixedOffset::east_opt(3600).expect("offset"))
        .to_rfc3339();
    let exact = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"to":"actor-03","since_ts":boundary,"until_ts":since}),
    );
    assert_eq!(ids(&exact), [selected[1].id.as_str()]);
    let none = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"to":"unknown-recipient"}),
    );
    assert!(ids(&none).is_empty());
}

fn task_membership_fixture() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/task_conversation_membership.json"
    )))
    .expect("task membership fixture")
}

fn append_task_cases<'a>(
    home: &HomeLayout,
    group_id: &str,
    cases: &'a Value,
    flag: &str,
) -> Vec<&'a str> {
    let mut expected = Vec::new();
    for case in cases.as_array().expect("membership cases") {
        let id = case["id"].as_str().expect("event id");
        let mut event = Event::new(case["kind"].as_str().unwrap_or("chat.message"), group_id);
        event.id = id.into();
        event.by = case["by"].as_str().unwrap_or("user").into();
        event.data = case["data"].as_object().expect("message data").clone();
        append_event(home, &event);
        if case[flag].as_bool().expect("whether it matches") {
            expected.push(id);
        }
    }
    expected
}

#[test]
fn ledger_search_filters_exact_task_membership_before_paging() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let created = call(&home, "group_create", json!({"title":"task filters"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    let fixture = task_membership_fixture();
    let task_id = fixture["task_id"].as_str().expect("task ID");
    let expected = append_task_cases(&home, group_id, &fixture["cases"], "matches");
    let all = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"task_id":task_id}),
    );
    assert_eq!(ids(&all), expected);
    let query = json!({"group_id":group_id,"task_id":task_id,"limit":1});
    let first = call(&home, "ledger_search", query.clone());
    assert_eq!(ids(&first), ["outbound"]);
    assert_eq!(first.result["has_more"], true);
    let mut older = query.clone();
    older["before"] = json!("text");
    let older = call(&home, "ledger_search", older);
    assert_eq!(ids(&older), ["old-ref"]);
    assert_eq!(older.result["has_more"], false);
    let mut with_text = query;
    with_text["q"] = json!("starting");
    assert_eq!(ids(&call(&home, "ledger_search", with_text)), ["old-ref"]);
    let plain = call(
        &home,
        "ledger_search",
        json!({"group_id":group_id,"kind":"chat","q":"via the group bridge","limit":1}),
    );
    assert_eq!(ids(&plain), ["inbound-bridge"]);
}

#[test]
fn task_replies_follow_the_visible_chains_in_the_shared_web_fixture() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let created = call(
        &home,
        "group_create",
        json!({"title":"visible task replies"}),
    );
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    let fixture = task_membership_fixture();
    let expected = append_task_cases(&home, group_id, &fixture["reply_cases"], "member");
    let path = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(group_id)
        .expect("ledger");
    let before = std::fs::read(&path).expect("ledger");
    let page = call(
        &home,
        "ledger_search",
        json!({
            "group_id":group_id,"kind":"chat","task_id":fixture["task_id"],"include_task_replies":true,
            "with_read_status":true,"with_obligation_status":true
        }),
    );
    assert_eq!(ids(&page), expected);
    assert_eq!(std::fs::read(&path).expect("after search"), before);
}

#[test]
fn task_reply_pages_follow_only_earlier_parents_across_cursors() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"task replies"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    for (id, text, parent) in [
        ("root", "any news?", ""),
        ("sibling", "other work", "root"),
        ("missing", "broken chain", "gone"),
        ("forward", "out of order", "task"),
        ("task", "T7", "root"),
        ("first", "work in progress", "task"),
        ("unrelated", "unrelated", "sibling"),
        ("final", "ready", "first"),
        ("cycle", "loop", "cycle"),
    ] {
        let mut event = Event::new("chat.message", group_id);
        event.id = id.into();
        event.data.insert("text".into(), json!(text));
        event.data.insert("reply_to".into(), json!(parent));
        append_event(&home, &event);
    }
    let query = json!({
        "group_id":group_id, "kind":"chat", "task_id":"T7",
        "include_task_replies":true, "limit":2
    });
    let latest = call(&home, "ledger_search", query.clone());
    assert_eq!(ids(&latest), ["first", "final"]);
    assert_eq!(latest.result["has_more"], true);
    assert_eq!(latest.result["include_task_replies"], true);
    let mut older = query.clone();
    older["before"] = json!("first");
    let earlier = call(&home, "ledger_search", older);
    assert_eq!(ids(&earlier), ["task"]);
    assert_eq!(earlier.result["has_more"], false);
    let mut forward = query.clone();
    forward["after"] = json!("first");
    assert_eq!(
        ids(&call(&home, "ledger_search", forward.clone())),
        ["final"]
    );
    forward["after"] = json!("final");
    let empty = call(&home, "ledger_search", forward);
    assert!(ids(&empty).is_empty());
    assert_eq!(empty.result["include_task_replies"], true);
    for flag in [Value::Null, json!(false)] {
        let mut exact = query.clone();
        exact["include_task_replies"] = flag;
        let page = call(&home, "ledger_search", exact);
        assert_eq!(ids(&page), ["task"]);
        assert!(!page.result.contains_key("include_task_replies"));
    }
}

#[test]
fn task_reply_search_requires_a_task_and_no_other_active_filters() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let created = call(&home, "group_create", json!({"title":"task reply options"}));
    let query = json!({
        "group_id":created.result["group"]["group_id"],"kind":"chat","task_id":"T7",
        "include_task_replies":true, "by_any":[], "has_attachments":false, "q":"  ",
        "by":"", "to":null, "since_ts":null, "until_ts":null
    });
    let empty = call(&home, "ledger_search", query.clone());
    assert_eq!(empty.result["include_task_replies"], true);
    for (key, value) in [
        ("include_task_replies", json!("true")),
        ("kind", json!("messages")),
        ("kind", Value::Null),
        ("task_id", Value::Null),
        ("q", json!("progress")),
        ("by", json!("user")),
        ("by_any", json!(["user"])),
        ("has_attachments", json!(true)),
        ("to", json!("user")),
        ("since_ts", json!("2026-01-01T00:00:00Z")),
        ("until_ts", json!("2026-01-02T00:00:00Z")),
    ] {
        let mut args = query.clone();
        args[key] = value;
        let error = call_raw(&home, "ledger_search", args)
            .error
            .expect("invalid filter");
        assert_eq!(error.code, "invalid_args", "{key}");
    }
}

#[test]
fn ledger_search_rejects_invalid_recipient_and_time_filters() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let created = call(&home, "group_create", json!({"title":"filter validation"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    for patch in [
        json!({"to":17}),
        json!({"to":" "}),
        json!({"task_id":7}),
        json!({"task_id":"T"}),
        json!({"task_id":" "}),
        json!({"since_ts":"yesterday"}),
        json!({"until_ts":3}),
        json!({"since_ts":"2026-10-22T10:00:00Z","until_ts":"2026-10-22T09:00:00Z"}),
    ] {
        let mut args = patch.as_object().expect("object").clone();
        args.insert("group_id".into(), json!(group_id));
        let response = call_raw(&home, "ledger_search", Value::Object(args));
        assert!(!response.ok, "invalid filter accepted: {patch}");
        assert_eq!(response.error.expect("error").code, "invalid_args");
    }
}

#[test]
fn ledger_search_keywords_match_only_what_a_reader_sees() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let created = call(&home, "group_create", json!({"title":"keyword scope"}));
    let group_id = created.result["group"]["group_id"].as_str().expect("group");
    let cases = [
        (
            "plain",
            "chat.message",
            json!({"text":"Deploy the 紫色 banner","to":["peer-1"],"client_id":"local_77"}),
        ),
        (
            "insight",
            "chat.message",
            json!({"text":"done","insight":"cache warmed first"}),
        ),
        (
            "quoted",
            "chat.message",
            json!({"text":"agreed","quote_text":"Deploy the banner"}),
        ),
        (
            "file",
            "chat.message",
            json!({"text":"see file","attachments":[
                {"kind":"file","path":"state/blobs/abc_report-q3.pdf","title":""},
                {"kind":"file","path":"state/blobs/def","title":"Roadmap draft"}
            ]}),
        ),
        (
            "task",
            "chat.message",
            json!({"text":"status","refs":[{"kind":"task_ref","task_id":"T42","title":"Ship search"}]}),
        ),
        (
            "notice",
            "system.notify",
            json!({"kind":"error","title":"Delivery failed","message":"peer offline","target_actor_id":"peer-2"}),
        ),
    ];
    for (id, kind, data) in cases {
        let mut event = Event::new(kind, group_id);
        event.id = id.into();
        event.by = "user".into();
        event.data = data.as_object().expect("data").clone();
        append_event(&home, &event);
    }
    let search = |q: &str| -> Vec<String> {
        let response = call(&home, "ledger_search", json!({"group_id":group_id,"q":q}));
        ids(&response).into_iter().map(String::from).collect()
    };
    // Field names, recipients, client IDs and kinds are not text a reader sees.
    for metadata in ["chat", "text", "peer-1", "local_77", "user"] {
        assert!(search(metadata).is_empty(), "{metadata} matched metadata");
    }
    assert_eq!(search("deploy"), ["plain"]);
    assert_eq!(search("紫色"), ["plain"]);
    assert_eq!(search("BANNER deploy"), ["plain"]);
    assert!(search("deploy roadmap").is_empty());
    assert_eq!(search("warmed"), ["insight"]);
    assert_eq!(search("report-q3"), ["file"]);
    assert_eq!(search("roadmap"), ["file"]);
    assert!(search("blobs").is_empty());
    assert_eq!(search("t42"), ["task"]);
    assert_eq!(search("ship search"), ["task"]);
    assert_eq!(search("offline peer-2"), ["notice"]);
    assert_eq!(search("error"), ["notice"]);
    // A blank query is no keyword at all, as an empty one.
    assert_eq!(search("   "), search(""));
    assert!(search("").len() > 6);
}
