use super::context::sync;
use cccc_contracts::DaemonRequest;
use cccc_core::context::ContextStore;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Value, json};

fn seeded() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("holders", "").expect("group");
    group.actors.push(cccc_contracts::Actor::new("foreman-1"));
    group.actors.push(cccc_contracts::Actor::new("peer-1"));
    store.save(&group).expect("save group");
    (temp, home, group.group_id)
}

fn sync_request(group_id: &str, ops: Value, by: &str) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: "context_sync".into(),
        args: json!({"group_id":group_id,"ops":ops,"by":by})
            .as_object()
            .cloned()
            .expect("args"),
    }
}

fn create_op(extra: Value) -> Value {
    let mut op = json!({"op":"task.create","title":"holder test"});
    if let Some(fields) = extra.as_object() {
        for (key, value) in fields {
            op[key] = value.clone();
        }
    }
    op
}

#[test]
fn task_write_receipts_return_each_targets_final_committed_revision() {
    let (_temp, home, group_id) = seeded();
    let write = |operations| {
        sync(&home, &sync_request(&group_id, operations, "user")).expect("context write")
    };
    let create = create_op(json!({"client_request_id":"receipt-fixture"}));
    let created = write(json!([create.clone()]));
    let task_id = created["changes"][0]["task_id"]
        .as_str()
        .expect("created task");
    assert_eq!(created["task_revisions"], json!({(task_id): 1}));

    let other = write(json!([create_op(json!({"title":"other planned task"}))]));
    let other_id = other["changes"][0]["task_id"].as_str().expect("other task");
    let updated = write(json!([
        {"op":"task.update","task_id":format!(" {task_id} "),"notes":"updated","if_task_rev":1},
        {"op":"task.move","task_id":task_id,"status":"active","if_task_rev":2},
    ]));
    assert_eq!(updated["task_revisions"], json!({(task_id): 3}));

    let mut preview = sync_request(
        &group_id,
        json!([{"op":"task.update","task_id":task_id,"notes":"dry run","if_task_rev":3}]),
        "user",
    );
    preview.args.insert("dry_run".into(), json!(true));
    let dry_run = sync(&home, &preview).expect("dry run");
    assert!(!dry_run.contains_key("task_revisions"));

    let unchanged = write(json!([
        {"op":"task.update","task_id":task_id,"notes":"updated","if_task_rev":3},
        {"op":"task.delete","task_id":other_id,"if_task_rev":1},
    ]));
    assert_eq!(unchanged["task_revisions"], json!({(task_id): 3}));

    let replayed = write(json!([create]));
    assert_eq!(replayed["changes"][0]["replayed"], true);
    assert_eq!(replayed["task_revisions"], json!({(task_id): 3}));

    let recorded = GroupStore::new(home.clone()).expect("store");
    let ledger_path = recorded.ledger_path(&group_id).expect("ledger path");
    let events = cccc_core::ledger::read_all(&ledger_path).expect("ledger");
    assert!(events.iter().any(|event| event.kind == "context.sync"));
    assert!(
        events
            .iter()
            .all(|event| !event.data.contains_key("task_revisions"))
    );
}

#[test]
fn rule_notice_distinguishes_an_empty_field_from_clearing_rules() {
    let (_temp, home, group_id) = seeded();
    let actor = cccc_contracts::Actor::new("peer-1");
    let notice = || super::team_rules::check(&home, &group_id, &actor, "session");
    let write = |constraints: Value| {
        let request = sync_request(
            &group_id,
            json!([{"op":"coordination.brief.update","objective":"A goal","constraints":constraints}]),
            "user",
        );
        sync(&home, &request).expect("save brief");
    };

    assert!(notice().is_none(), "record the initial empty rules");
    write(json!([]));
    let stored = ContextStore::new(home.clone())
        .expect("context store")
        .load(&group_id)
        .expect("committed brief");
    assert_eq!(stored.coordination["brief"]["constraints"], json!([]));
    assert!(notice().is_none(), "the rules were empty before the save");

    write(json!(["Rule A"]));
    notice().expect("new rule produces a notice").delivered();
    write(json!([]));
    notice()
        .expect("clearing a rule produces a notice")
        .delivered();
    assert!(notice().is_none());
}

#[test]
fn rule_notice_tracks_committed_constraints() {
    let (_temp, home, group_id) = seeded();
    let update = |rule: &str| json!({"op":"coordination.brief.update","constraints":[rule]});
    let write = |operations| {
        sync(&home, &sync_request(&group_id, operations, "user")).expect("context write")
    };
    let actor = cccc_contracts::Actor::new("peer-1");
    let notice = || super::team_rules::check(&home, &group_id, &actor, "session");
    write(json!([update("Rule A")]));
    assert!(notice().is_none());

    write(
        json!([{"op":"coordination.brief.update","objective":"New objective"}, update("Rule A")]),
    );
    assert!(notice().is_none());
    write(json!([update("Rule B"), update("Rule A")]));
    assert!(notice().is_none(), "only the committed list matters");

    let mut preview = sync_request(&group_id, json!([update("Rule B")]), "user");
    preview.args.insert("dry_run".into(), json!(true));
    sync(&home, &preview).expect("dry run");
    assert!(notice().is_none());

    let rejected = sync_request(
        &group_id,
        json!([update("Rule B"), {"op":"unknown"}]),
        "user",
    );
    assert!(sync(&home, &rejected).is_err());
    assert!(notice().is_none());

    write(json!([update("Rule B")]));
    notice()
        .expect("the committed change is pending")
        .delivered();
    assert!(notice().is_none());

    let ledger = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger path");
    std::fs::remove_file(&ledger).expect("remove fixture ledger");
    std::fs::create_dir(&ledger).expect("block ledger append");
    let cannot_append = sync_request(&group_id, json!([update("Rule C")]), "user");
    assert!(sync(&home, &cannot_append).is_err());
    assert_eq!(
        ContextStore::new(home.clone())
            .expect("context store")
            .load(&group_id)
            .expect("committed context")
            .coordination["brief"]["constraints"],
        json!(["Rule C"])
    );
    assert!(
        notice().is_some(),
        "the committed rule changed before the append failed"
    );
}

#[test]
fn create_rejects_unknown_assignee_and_lists_valid_ids() {
    let (_temp, home, group_id) = seeded();
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":"not-a-member"}))]),
            "user",
        ),
    )
    .expect_err("bogus assignee must fail");
    assert_eq!(error.code, "invalid_args");
    assert!(!error.message.contains("not-a-member"));
    assert!(error.message.contains("foreman-1"));
    assert!(error.message.contains("peer-1"));
    assert!(error.message.contains("user"));
}

#[test]
fn create_rejects_unknown_handoff_target() {
    let (_temp, home, group_id) = seeded();
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"handoff_to":"ghost"}))]),
            "user",
        ),
    )
    .expect_err("bogus handoff target must fail");
    assert_eq!(error.code, "invalid_args");
}

#[test]
fn create_accepts_members_user_and_unassigned() {
    let (_temp, home, group_id) = seeded();
    for value in [json!("peer-1"), json!("user"), json!(null), json!("")] {
        let result = sync(
            &home,
            &sync_request(
                &group_id,
                json!([create_op(json!({"assignee":value}))]),
                "user",
            ),
        );
        assert!(result.is_ok(), "value must pass: {result:?}");
    }
}

#[test]
fn create_rejects_non_string_holder() {
    let (_temp, home, group_id) = seeded();
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":42}))]),
            "user",
        ),
    )
    .expect_err("numeric assignee must fail");
    assert_eq!(error.code, "invalid_args");
    assert!(
        error.message.contains("valid: foreman-1, peer-1, user"),
        "the error names the valid holders: {}",
        error.message
    );
}

fn seed_legacy_task(home: &HomeLayout, group_id: &str) -> String {
    // A legacy ledger may already hold assignees nobody validates; writes happened
    // before the rule. Seed one through the core store, which carries no membership rule.
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let ops = vec![
        json!({"op":"task.create","title":"legacy","assignee":"gone-member"})
            .as_object()
            .cloned()
            .expect("op"),
    ];
    let result = contexts
        .sync(group_id, &ops, None, "user", false)
        .expect("seed legacy");
    result.context.tasks[0]["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

#[test]
fn roundtripped_legacy_value_does_not_block_unrelated_edits() {
    let (_temp, home, group_id) = seeded();
    let task_id = seed_legacy_task(&home, &group_id);
    let result = sync(
        &home,
        &sync_request(
            &group_id,
            json!([{"op":"task.update","task_id":task_id,"title":"renamed","assignee":"gone-member"}]),
            "user",
        ),
    );
    assert!(result.is_ok(), "unchanged round-trip must pass: {result:?}");
}

#[test]
fn legacy_value_can_be_cleared_and_corrected() {
    let (_temp, home, group_id) = seeded();
    let task_id = seed_legacy_task(&home, &group_id);
    for value in [json!(""), json!("peer-1")] {
        let result = sync(
            &home,
            &sync_request(
                &group_id,
                json!([{"op":"task.update","task_id":task_id,"assignee":value}]),
                "user",
            ),
        );
        assert!(
            result.is_ok(),
            "clearing or correcting must pass: {result:?}"
        );
    }
}

#[test]
fn changing_to_another_bogus_value_is_rejected() {
    let (_temp, home, group_id) = seeded();
    let task_id = seed_legacy_task(&home, &group_id);
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([{"op":"task.update","task_id":task_id,"assignee":"other-ghost"}]),
            "user",
        ),
    )
    .expect_err("changing to a new bogus value must fail");
    assert_eq!(error.code, "invalid_args");
}

#[test]
fn replayed_create_returns_original_despite_retired_holder() {
    let (_temp, home, group_id) = seeded();
    sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(
                json!({"assignee":"peer-1","client_request_id":" req-1 "})
            )]),
            "user",
        ),
    )
    .expect("first create");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let original_id = contexts
        .load(&group_id)
        .expect("load")
        .tasks
        .iter()
        .find(|task| task.get("client_request_id").and_then(Value::as_str) == Some("req-1"))
        .and_then(|task| task.get("id").and_then(Value::as_str))
        .expect("original task")
        .to_owned();
    // The member retires; the replay writes nothing and must stay valid.
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.load(&group_id).expect("group");
    group.actors.retain(|actor| actor.id != "peer-1");
    store.save(&group).expect("save");
    sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(
                json!({"assignee":"peer-1","client_request_id":" req-1 "})
            )]),
            "user",
        ),
    )
    .expect("replay must succeed even though the assignee retired");
    let after = contexts.load(&group_id).expect("load");
    let matching = after
        .tasks
        .iter()
        .filter(|task| task.get("client_request_id").and_then(Value::as_str) == Some("req-1"))
        .count();
    assert_eq!(matching, 1, "replay must not write a second task");
    let still = after
        .tasks
        .iter()
        .find(|task| task.get("id").and_then(Value::as_str) == Some(original_id.as_str()));
    assert!(still.is_some(), "original task survives");
}

#[test]
fn peer_rules_are_unchanged() {
    let (_temp, home, group_id) = seeded();
    // A peer may still not create a task assigned to somebody else, and the
    // permission error must win over the membership error.
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":"foreman-1"}))]),
            "peer-1",
        ),
    )
    .expect_err("peer assigning to another member must fail");
    assert_eq!(error.code, "permission_denied");
    // A peer assigning to itself passes both rules.
    let result = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":"peer-1"}))]),
            "peer-1",
        ),
    );
    assert!(result.is_ok(), "peer self-assignment must pass: {result:?}");
}
