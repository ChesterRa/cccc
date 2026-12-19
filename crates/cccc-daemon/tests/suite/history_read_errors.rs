// Included by the crate-level integration test harness. A retry checks its
// key against history; when that history cannot be read, the step stops
// instead of treating the earlier record as missing.

use std::path::PathBuf;

use cccc_contracts::{DaemonError, DaemonRequest, DaemonResponse, Event};
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};

const NOT_CHECKED: &str = "CCCC could not check whether this message was already sent. This attempt did not add a message. If you retry later, use the same retry key and identical parameters.";
const COPY_UNCONFIRMED: &str = "CCCC recorded the source message but could not verify the destination copy. Delivery is unconfirmed. If you retry later, use the same retry key and identical parameters.";
const PROPAGATION_UNCONFIRMED: &str = "CCCC recorded the cancellation locally but could not verify the destination copy. To retry propagation, cancel the same request again later.";
const CANCELLATION_UNCONFIRMED: &str = "CCCC could not verify whether the original request was cancelled. This attempt did not send a copy. If you retry later, use the same retry key and identical parameters.";
const RELATION_UNCONFIRMED: &str = "CCCC could not verify the link between the original message and its copy. This attempt did not send a reply.";

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    source: String,
    destination: String,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut groups = Vec::new();
        for title in ["source", "destination"] {
            let created = ok(&home, "group_create", json!({"title": title}));
            let group_id = created["group"]["group_id"]
                .as_str()
                .expect("group id")
                .to_owned();
            ok(
                &home,
                "actor_add",
                json!({"group_id": group_id, "actor_id": "lead", "runtime": "custom", "by": "user"}),
            );
            groups.push(group_id);
        }
        let destination = groups.pop().expect("destination");
        let source = groups.pop().expect("source");
        Self {
            _temp: temp,
            home,
            source,
            destination,
        }
    }

    fn ledger(&self, group_id: &str) -> PathBuf {
        GroupStore::new(self.home.clone())
            .expect("store")
            .ledger_path(group_id)
            .expect("ledger path")
    }

    // Decoding a malformed gzip stream fails even for privileged users.
    // The active ledger stays writable, so a missing guard could still append.
    fn break_history(&self, group_id: &str) -> PathBuf {
        let segments = self
            .ledger(group_id)
            .parent()
            .expect("group directory")
            .join("state/ledger/segments");
        std::fs::create_dir_all(&segments).expect("segments");
        let segment = segments.join("unreadable.jsonl.gz");
        std::fs::write(&segment, b"invalid gzip stream").expect("segment");
        segment
    }

    fn source_without_copy(&self, args: &Value) -> String {
        let segment = self.break_history(&self.destination);
        let refused = fail(&self.home, "send_cross_group", args.clone());
        assert_eq!(refused.message, COPY_UNCONFIRMED);
        std::fs::remove_file(segment).expect("restore destination");
        let sources = self.messages(&self.source);
        assert_eq!(sources.len(), 1);
        assert_eq!(self.copies(&sources[0].id), 0);
        sources[0].id.clone()
    }

    fn append_raw(&self, group_id: &str, bytes: &[u8]) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(self.ledger(group_id))
            .expect("ledger")
            .write_all(bytes)
            .expect("append");
    }

    fn copies(&self, source_event_id: &str) -> usize {
        ledger::read_all(&self.ledger(&self.destination))
            .expect("destination ledger")
            .iter()
            .filter(|event| {
                event.kind == "chat.message"
                    && event.data.get("src_event_id").and_then(Value::as_str)
                        == Some(source_event_id)
            })
            .count()
    }

    fn messages(&self, group_id: &str) -> Vec<Event> {
        ledger::read_all(&self.ledger(group_id))
            .expect("ledger")
            .into_iter()
            .filter(|event| event.kind == "chat.message")
            .collect()
    }

    fn relay(&self, mode: &str, key: &str) -> Value {
        json!({
            "group_id": self.source, "by": "lead", "dst_group_id": self.destination,
            "to": ["lead"], "text": "Please check the build", "message_mode": mode,
            "client_id": key
        })
    }
}

#[test]
fn a_retry_whose_history_cannot_be_read_adds_no_message() {
    let f = Fixture::new();
    let args = json!({"group_id": f.source, "by": "user", "to": ["lead"],
        "text": "only once", "message_mode": "send", "client_id": "retry-1"});
    let first = ok(&f.home, "send", args.clone());
    let segment = f.break_history(&f.source);
    let refused = fail(&f.home, "send", args.clone());
    assert_eq!(refused.code, "idempotency_unavailable");
    assert_eq!(refused.message, NOT_CHECKED);
    std::fs::remove_file(segment).expect("restore history");
    let replayed = ok(&f.home, "send", args);
    assert_eq!(replayed["duplicate"], true);
    assert_eq!(replayed["event"]["id"], first["event"]["id"]);
    assert_eq!(f.messages(&f.source).len(), 1);
}

#[test]
fn an_unreadable_destination_does_not_get_a_second_copy() {
    let f = Fixture::new();
    let args = f.relay("send", "relay-1");
    let first = ok(&f.home, "send_cross_group", args.clone());
    let source_id = first["src_event"]["id"]
        .as_str()
        .expect("source")
        .to_owned();
    let segment = f.break_history(&f.destination);
    let refused = fail(&f.home, "send_cross_group", args.clone());
    assert_eq!(refused.code, "idempotency_unavailable");
    assert_eq!(refused.message, COPY_UNCONFIRMED);
    let mut check = args.clone();
    check["operation"] = json!("send_cross_group");
    check["has_attachments"] = json!(true);
    let preflight = fail(&f.home, "message_upload_preflight", check);
    assert_eq!(preflight.message, COPY_UNCONFIRMED);
    std::fs::remove_file(segment).expect("restore history");
    assert_eq!(f.copies(&source_id), 1);
    let replayed = ok(&f.home, "send_cross_group", args);
    assert_eq!(replayed["duplicate"], true);
    assert_eq!(replayed["dst_event"]["id"], first["dst_event"]["id"]);
    assert_eq!(f.copies(&source_id), 1);
}

#[test]
fn a_first_relay_names_the_copy_it_could_not_verify() {
    let f = Fixture::new();
    let args = f.relay("send", "relay-2");
    let segment = f.break_history(&f.destination);
    let refused = fail(&f.home, "send_cross_group", args.clone());
    assert_eq!(refused.code, "idempotency_unavailable");
    assert_eq!(refused.message, COPY_UNCONFIRMED);
    std::fs::remove_file(segment).expect("restore history");
    // The source was recorded before the destination check; the retry
    // completes that same pair instead of writing a second source.
    assert_eq!(f.messages(&f.source).len(), 1);
    let completed = ok(&f.home, "send_cross_group", args);
    let source_id = completed["src_event"]["id"].as_str().expect("source");
    assert_eq!(source_id, f.messages(&f.source)[0].id);
    assert_eq!(f.copies(source_id), 1);
}

#[test]
fn a_cancel_reports_the_propagation_it_could_not_verify() {
    let f = Fixture::new();
    let sent = ok(
        &f.home,
        "send_cross_group",
        f.relay("request_reply", "ask-1"),
    );
    let source_id = sent["src_event"]["id"].as_str().expect("source").to_owned();
    let segment = f.break_history(&f.destination);
    let cancel = json!({"group_id": f.source, "source_event_id": source_id, "by": "lead"});
    let first = ok(&f.home, "reply_request_cancel", cancel.clone());
    assert_eq!(first["propagation"]["state"], "failed");
    assert_eq!(
        first["propagation"]["error"]["code"],
        "idempotency_unavailable"
    );
    assert_eq!(
        first["propagation"]["error"]["message"],
        PROPAGATION_UNCONFIRMED
    );
    std::fs::remove_file(segment).expect("restore history");
    let again = ok(&f.home, "reply_request_cancel", cancel);
    assert_eq!(again["propagation"]["state"], "sent");
    let cancellations = ledger::read_all(&f.ledger(&f.destination))
        .expect("destination ledger")
        .iter()
        .filter(|event| event.kind == "chat.reply_request.cancelled")
        .count();
    assert_eq!(cancellations, 1);
}

#[test]
fn a_destination_that_names_no_group_has_no_copy_to_cancel() {
    let f = Fixture::new();
    // An ordinary send keeps a caller-written dst_group_id as message data.
    let sent = ok(
        &f.home,
        "send",
        json!({
            "group_id": f.source, "by": "user", "to": ["lead"], "text": "Please check",
            "message_mode": "request_reply", "dst_group_id": "not a group"
        }),
    );
    assert_eq!(sent["event"]["data"]["dst_group_id"], "not a group");
    let source_id = sent["event"]["id"].as_str().expect("source").to_owned();
    let cancel = json!({"group_id": f.source, "source_event_id": source_id, "by": "user"});
    let cancelled = ok(&f.home, "reply_request_cancel", cancel);
    assert_eq!(cancelled["propagation"]["state"], "not_applicable");
}

#[test]
fn a_check_toward_a_destination_that_names_no_group_ignores_an_earlier_key() {
    let f = Fixture::new();
    let send = |key: &str| {
        json!({
            "group_id": f.source, "by": "user", "to": ["lead"], "text": "Please check",
            "message_mode": "send", "dst_group_id": "not a group", "client_id": key
        })
    };
    let check = |key: &str| {
        let mut args = send(key);
        args["operation"] = json!("send_cross_group");
        args["has_attachments"] = json!(true);
        args
    };
    ok(&f.home, "send", send("recorded"));
    let fresh = fail(&f.home, "message_upload_preflight", check("fresh"));
    let recorded = fail(&f.home, "message_upload_preflight", check("recorded"));
    assert_eq!(fresh.code, "not_found");
    assert_eq!(
        (recorded.code, recorded.message),
        (fresh.code, fresh.message)
    );
    assert_eq!(f.messages(&f.source).len(), 1);
}

#[test]
fn a_cancelled_request_is_not_completed_by_a_retry() {
    let f = Fixture::new();
    let args = f.relay("request_reply", "ask-2");
    let source_id = f.source_without_copy(&args);
    let cancel = json!({"group_id": f.source, "source_event_id": source_id, "by": "lead"});
    let cancelled = ok(&f.home, "reply_request_cancel", cancel);
    assert_eq!(cancelled["propagation"]["state"], "not_applicable");
    let mut check = args.clone();
    check["operation"] = json!("send_cross_group");
    check["has_attachments"] = json!(true);
    for (op, request) in [
        ("message_upload_preflight", check),
        ("send_cross_group", args),
    ] {
        let closed = fail(&f.home, op, request);
        assert_eq!(closed.code, "reply_request_closed", "{op}");
        assert_eq!(closed.message, "this request is already cancelled", "{op}");
        assert_eq!(closed.details["state"], "cancelled", "{op}");
    }
    assert_eq!(f.copies(&source_id), 0);
}

#[test]
fn a_cross_group_file_send_checks_membership_before_reading_history() {
    let f = Fixture::new();
    let segment = f.break_history(&f.source);
    let mut args = f.relay("send", "file-key");
    args["paths"] = json!(["note.txt"]);
    args["by"] = json!("unknown");
    assert_eq!(
        fail(&f.home, "send_files", args.clone()).code,
        "permission_denied"
    );
    args["by"] = json!("lead");
    assert_eq!(
        fail(&f.home, "send_files", args).code,
        "idempotency_unavailable"
    );
    std::fs::remove_file(segment).expect("restore history");
    assert!(f.messages(&f.source).is_empty());
    assert!(f.messages(&f.destination).is_empty());
}

#[test]
fn a_manual_forward_with_an_invalid_origin_is_a_routing_error() {
    let f = Fixture::new();
    let parent = ok(
        &f.home,
        "send",
        json!({
            "group_id": f.source, "by": "user", "to": ["lead"], "text": "Forwarded",
            "message_mode": "send", "src_group_id": "bad", "src_event_id": "manual"
        }),
    );
    let reply = json!({
        "group_id": f.source, "by": "lead", "to": ["bad::lead"],
        "reply_to": parent["event"]["id"], "text": "Done"
    });
    let error = fail(&f.home, "reply", reply);
    assert_eq!(error.code, "invalid_recipient");
    assert_eq!(
        error.message,
        "the reply target is not a delivery from that group"
    );
    assert_eq!(f.messages(&f.source).len(), 1);
}

#[test]
fn a_reply_link_that_cannot_be_read_is_not_called_missing() {
    let f = Fixture::new();
    let sent = ok(&f.home, "send_cross_group", f.relay("send", "relay-3"));
    let copy_id = sent["dst_event"]["id"].as_str().expect("copy").to_owned();
    let reply = json!({"group_id": f.destination, "by": "lead", "reply_to": copy_id,
        "to": [format!("{}::lead", f.source)], "text": "Done"});
    let segment = f.break_history(&f.source);
    let refused = fail(&f.home, "reply", reply.clone());
    assert_eq!(refused.code, "io_error");
    assert_eq!(refused.message, RELATION_UNCONFIRMED);
    std::fs::remove_file(segment).expect("restore history");
    ok(&f.home, "reply", reply);
}

#[test]
fn a_damaged_cancellation_record_blocks_completing_a_request() {
    let f = Fixture::new();
    let args = f.relay("request_reply", "ask-3");
    let source_id = f.source_without_copy(&args);
    // Ordinary reads skip a damaged record; the completion check does not.
    f.append_raw(&f.source, b"{\"kind\":\"chat.reply_request.cancelled\",\n");
    let refused = fail(&f.home, "send_cross_group", args.clone());
    assert_eq!(refused.code, "idempotency_unavailable");
    assert_eq!(refused.message, CANCELLATION_UNCONFIRMED);
    assert_eq!(f.copies(&source_id), 0);
}

#[test]
fn a_cancellation_without_its_final_newline_still_closes_the_request() {
    let f = Fixture::new();
    let args = f.relay("request_reply", "ask-4");
    let source_id = f.source_without_copy(&args);
    let mut cancel = Event::new("chat.reply_request.cancelled", &f.source);
    cancel.by = "lead".into();
    cancel
        .data
        .insert("source_event_id".into(), json!(source_id));
    f.append_raw(&f.source, &serde_json::to_vec(&cancel).expect("event"));
    let closed = fail(&f.home, "send_cross_group", args);
    assert_eq!(closed.code, "reply_request_closed");
    assert_eq!(f.copies(&source_id), 0);
}

#[test]
fn a_deleted_destination_is_reported_alike_by_preflight_commit_and_cancel() {
    let f = Fixture::new();
    let args = f.relay("request_reply", "ask-5");
    let sent = ok(&f.home, "send_cross_group", args.clone());
    let source_id = sent["src_event"]["id"].as_str().expect("source").to_owned();
    ok(
        &f.home,
        "group_delete",
        json!({"group_id": f.destination, "by": "user"}),
    );
    let mut check = args.clone();
    check["operation"] = json!("send_cross_group");
    check["has_attachments"] = json!(true);
    for (op, request) in [
        ("message_upload_preflight", check),
        ("send_cross_group", args),
    ] {
        assert_eq!(fail(&f.home, op, request).code, "not_found", "{op}");
    }
    let cancel = json!({"group_id": f.source, "source_event_id": source_id, "by": "lead"});
    let cancelled = ok(&f.home, "reply_request_cancel", cancel);
    assert_eq!(cancelled["propagation"]["state"], "not_applicable");
}

fn ok(home: &HomeLayout, op: &str, args: Value) -> Map<String, Value> {
    let response = handle(home, op, args);
    assert!(response.ok, "{op}: {:?}", response.error);
    response.result
}

fn fail(home: &HomeLayout, op: &str, args: Value) -> DaemonError {
    let response = handle(home, op, args);
    assert!(!response.ok, "{op} should fail: {:?}", response.result);
    response.error.expect("error")
}

fn handle(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}
