use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};

#[test]
fn exact_completion_is_replayable_but_mismatched_receipts_are_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = setup(&home);
    let turn = next_turn(&home, &group_id);
    let args = completion_args(&group_id, &turn, "delivery-a");

    let first = call(&home, "runtime_complete_turn", args.clone());
    let restarted = HomeLayout::from_path(home.root().to_owned()).expect("restart home");
    let replay = call(&restarted, "runtime_complete_turn", args.clone());
    assert_eq!(replay.result, first.result);
    assert_eq!(replay.result["delivery_id"], "delivery-a");

    for mismatch in [
        json!({"delivery_id":"delivery-b"}),
        json!({"event_ids":["different-event"]}),
        json!({"status":"partial"}),
    ] {
        let mut changed = args.clone();
        changed.extend(mismatch.as_object().cloned().expect("object"));
        let rejected = raw_call(&home, "runtime_complete_turn", changed);
        assert!(!rejected.ok);
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("completion_conflict")
        );
    }
}

#[test]
fn browser_observations_do_not_overwrite_runtime_delivery_or_create_mail_state() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = setup(&home);
    let turn = next_turn(&home, &group_id);
    let event_ids = turn["event_ids"].clone();
    let event_id = event_ids[0].as_str().expect("event id").to_owned();
    let base = json!({
        "group_id":group_id,
        "actor_id":"web1",
        "by":"web1",
        "turn_id":turn["turn_id"],
        "event_ids":event_ids,
        "delivery_id":"delivery-retry"
    });

    for (state, detail) in [("failed", "send unavailable"), ("submitting", "")] {
        let mut args = base.as_object().cloned().expect("args");
        args.insert(
            "browser_delivery".into(),
            json!({"state":state,"detail":detail,"provider":"chatgpt"}),
        );
        let recorded = call(&home, "web_model_browser_delivery_record", args);
        assert_eq!(
            recorded.result["event"]["kind"],
            format!("web_model.browser_delivery.{state}")
        );
    }

    let statuses = call(
        &home,
        "ledger_statuses",
        json!({"group_id":group_id,"event_ids":[event_id]}),
    );
    assert_eq!(
        statuses.result["statuses"][&event_id]["obligation_status"]["web1"]["delivery_state"],
        "failed"
    );
    assert!(
        statuses.result["statuses"][&event_id]
            .get("read_status")
            .is_none()
    );
    // Status reads carry the message's latest browser record; decorated reads attach the same.
    let browser = statuses.result["statuses"][&event_id]["web_model_delivery_status"].clone();
    assert_eq!(browser["state"], "submitting");
    assert_eq!(browser["actor_id"], "web1");
    assert_eq!(browser["delivery_id"], "delivery-retry");
    let tail = call(
        &home,
        "ledger_tail",
        json!({"group_id":group_id,"kind":"chat","limit":5,"with_obligation_status":true}),
    );
    let row = tail.result["events"]
        .as_array()
        .expect("events")
        .iter()
        .find(|event| event["id"] == json!(event_id))
        .expect("message row");
    assert_eq!(row["_web_model_delivery_status"], browser);
    let unread = call(
        &home,
        "inbox_peek",
        json!({"group_id":group_id,"actor_id":"web1","by":"web1"}),
    );
    assert_eq!(unread.result["messages"], json!([]));
}

#[test]
fn browser_delivery_preserves_failure_detail_alongside_submission_evidence() {
    let cases = [
        (
            "ambiguous",
            "Another draft was in the composer",
            "  composer_occupied  ",
            Some("composer_occupied"),
        ),
        (
            "failed",
            "The conversation was unavailable",
            "bound_conversation_unavailable",
            Some("bound_conversation_unavailable"),
        ),
        ("submitted", "message_echo", "unused", Some("message_echo")),
        ("ambiguous", "The submit could not be verified", " ", None),
    ];

    for (state, detail, evidence, expected_evidence) in cases {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group_id = setup(&home);
        let turn = next_turn(&home, &group_id);
        let recorded = call(
            &home,
            "web_model_browser_delivery_record",
            json!({
                "group_id":group_id,
                "actor_id":"web1",
                "by":"web1",
                "turn_id":turn["turn_id"],
                "event_ids":turn["event_ids"],
                "delivery_id":"evidence-fixture",
                "browser_delivery":{
                    "state":state,
                    "detail":detail,
                    "submission_evidence":evidence
                }
            }),
        );
        let event = &recorded.result["event"];
        assert_eq!(event["kind"], format!("web_model.browser_delivery.{state}"));
        let data = &event["data"];
        assert_eq!(data["submission_evidence"].as_str(), expected_evidence);
        assert_eq!(
            data["error"].as_str(),
            (state != "submitted").then_some(detail)
        );
    }
}

#[cfg(unix)]
#[test]
fn precommit_ledger_failure_does_not_create_a_completion_receipt() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group_id = setup(&home);
    let turn = next_turn(&home, &group_id);
    let args = completion_args(&group_id, &turn, "delivery-failure");
    let ledger = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger");
    std::fs::set_permissions(&ledger, std::fs::Permissions::from_mode(0o444)).expect("lock ledger");
    let failed = raw_call(&home, "runtime_complete_turn", args.clone());
    std::fs::set_permissions(&ledger, std::fs::Permissions::from_mode(0o644))
        .expect("unlock ledger");
    assert!(!failed.ok);

    let completed = call(&home, "runtime_complete_turn", args);
    assert_eq!(completed.result["delivery_id"], "delivery-failure");
}

pub(crate) fn setup(home: &HomeLayout) -> String {
    let created = call(home, "group_create", json!({"title":"completion"}));
    let group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(
        home,
        "actor_add",
        json!({"group_id":group_id,"actor_id":"web1","runtime":"web_model","by":"user"}),
    );
    call(
        home,
        "actor_start",
        json!({"group_id":group_id,"actor_id":"web1","by":"user"}),
    );
    call(
        home,
        "send",
        json!({"group_id":group_id,"by":"user","to":["web1"],"text":"work","message_mode":"send"}),
    );
    group_id
}

pub(crate) fn next_turn(home: &HomeLayout, group_id: &str) -> Value {
    call(
        home,
        "runtime_wait_next_turn",
        json!({"group_id":group_id,"actor_id":"web1"}),
    )
    .result["turn"]
        .clone()
}

pub(crate) fn completion_args(
    group_id: &str,
    turn: &Value,
    delivery_id: &str,
) -> Map<String, Value> {
    json!({
        "group_id":group_id,
        "actor_id":"web1",
        "by":"web1",
        "turn_id":turn["turn_id"],
        "event_ids":turn["event_ids"],
        "status":"done",
        "delivery_id":delivery_id
    })
    .as_object()
    .cloned()
    .expect("args")
}

pub(crate) fn call(home: &HomeLayout, op: &str, args: impl Into<Value>) -> DaemonResponse {
    let response = raw_call(
        home,
        op,
        args.into().as_object().cloned().unwrap_or_else(Map::new),
    );
    assert!(response.ok, "{op}: {:?}", response.error);
    response
}

pub(crate) fn raw_call(home: &HomeLayout, op: &str, args: Map<String, Value>) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args,
        },
    )
}
