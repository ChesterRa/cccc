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

fn append(
    home: &HomeLayout,
    group: &str,
    kind: &str,
    by: &str,
    data: Value,
) -> cccc_contracts::Event {
    let path = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(group)
        .expect("path");
    let mut event = cccc_contracts::Event::new(kind, group);
    event.by = by.to_owned();
    event.data = data.as_object().expect("event data").clone();
    cccc_core::ledger::append(&path, &event).expect("append");
    event
}

fn add_foreman(home: &HomeLayout, group: &str) {
    let doc = GroupStore::new(home.clone())
        .expect("store")
        .load(group)
        .expect("group");
    append(
        home,
        group,
        "actor.add",
        "user",
        json!({"actor":doc.actors[0]}),
    );
}

fn coordination(home: &HomeLayout, group: &str) -> Value {
    let document = ContextStore::new(home.clone())
        .expect("store")
        .load_overview(group)
        .expect("overview");
    super::context_projection::project(document, "version".into(), "overview", &Default::default())
        ["coordination"]
        .take()
}

#[test]
fn constraint_keep_requires_a_current_addressed_user_message_and_an_explicit_writer() {
    let (_temp, home, id) = seeded();
    let note = |by, data| append(&home, &id, "chat.message", by, data);
    let to_lead = json!({"to":["foreman-1"],"text":"Private source text"});
    let earlier = note("user", to_lead.clone());
    add_foreman(&home, &id);
    let imported = note("user", to_lead.clone());
    append(&home, &id, "group.create", "user", json!({"imported":true}));
    let source = note("user", to_lead.clone());
    let keep = |event: &str| {
        json!({"op":"coordination.constraint.keep","event_id":event,
        "text":"Shared summary","constraints_rev":0,"_source_at":"wrong"})
    };
    for invalid in [
        earlier.id,
        imported.id,
        source.id[..8].to_owned(),
        note("peer-1", to_lead.clone()).id,
        note("user", json!({"to":["peer-1"]})).id,
        note(
            "user",
            json!({"to":["foreman-1"],"src_group_id":"elsewhere"}),
        )
        .id,
        note("user", json!({"to":["foreman-1"],"transport":"im"})).id,
        append(&home, &id, "system.notify", "user", to_lead).id,
    ] {
        let error = sync(
            &home,
            &sync_request(&id, json!([keep(&invalid)]), "foreman-1"),
        )
        .expect_err("ineligible source");
        assert_eq!(error.code, "event_not_found");
        assert!(!error.message.contains(&invalid));
    }
    for by in ["peer-1", "system", ""] {
        let request = sync_request(&id, json!([keep(&source.id)]), by);
        assert_eq!(
            sync(&home, &request).expect_err("unauthorized").code,
            "permission_denied"
        );
    }
    let mut request = sync_request(&id, json!([keep(&source.id)]), "user");
    request.args.remove("by");
    assert_eq!(
        sync(&home, &request).expect_err("anonymous").code,
        "permission_denied"
    );
    {
        let mut request = sync_request(&id, json!([keep(&source.id)]), "user");
        request.args.insert(
            cccc_core::voice_notifications::ORIGIN_ARG.into(),
            json!("service"),
        );
        assert_eq!(
            sync(&home, &request).expect_err("assistant").code,
            "permission_denied"
        );
    }
    let mut request = sync_request(&id, json!([keep(&source.id)]), "foreman-1");
    request.args.insert("dry_run".into(), json!(true));
    assert!(
        !sync(&home, &request)
            .expect("preview")
            .contains_key("constraints_rev")
    );
    assert_eq!(coordination(&home, &id)["constraints_rev"], 0);
    request.args.remove("dry_run");
    let committed = sync(&home, &request).expect("keep");
    assert_eq!(committed["constraints_rev"], 1);
    let view = coordination(&home, &id);
    assert_eq!(view["constraint_meta"][0]["source_at"], source.ts);
    assert_eq!(view["constraint_meta"][0]["recorded_by"], "foreman-1");
    assert!(!view.to_string().contains(&source.id));
    assert!(!view.to_string().contains("Private source text"));
    let store = GroupStore::new(home.clone()).expect("store");
    let path = store.ledger_path(&id).expect("path");
    let rows = cccc_core::ledger::read_all(&path).expect("read");
    let changes = rows
        .iter()
        .filter(|e| e.kind == "context.sync")
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 1);
    assert!(!json!(changes).to_string().contains(&source.id));
    add_foreman(&home, &id);
    assert_eq!(
        sync(&home, &request).expect_err("previous generation").code,
        "event_not_found"
    );
}

#[test]
fn legacy_history_and_a_delegated_whole_list_do_not_grant_service_entry_writes() {
    let (_tmp, home, id) = seeded();
    let record = |revision| {
        let msg = append(
            &home,
            &id,
            "chat.message",
            "user",
            json!({"to":["foreman-1"],"text":"Keep it"}),
        );
        sync(
            &home,
            &sync_request(
                &id,
                json!([{"op":"coordination.constraint.keep","constraints_rev":revision,
            "text":"Shared","event_id":msg.id,"_constraint_writer":"user"}]),
                "foreman-1",
            ),
        )
    };
    record(0).expect("old Group without a join event");
    assert_eq!(
        coordination(&home, &id)["constraint_meta"][0]["recorded_by"],
        "foreman-1"
    );
    let group = GroupStore::new(home.clone())
        .expect("store")
        .load(&id)
        .expect("group");
    let mut actor = json!(group.actors[0]);
    actor["runtime"] = json!("retired-runtime");
    append(&home, &id, "actor.add", "user", json!({"actor":actor}));
    record(1).expect("old runtime does not change membership");
    let origin = "e".repeat(32);
    cccc_core::voice_notifications::register_origin(
        &home,
        &origin,
        "analyst",
        "thread",
        cccc_contracts::ActorRuntime::Codex,
    )
    .expect("service");
    let mut request = sync_request(
        &id,
        json!([{"op":"coordination.brief.update","constraints":["Other"]}]),
        "user",
    );
    request.args.insert(
        cccc_core::voice_notifications::ORIGIN_ARG.into(),
        json!(origin),
    );
    sync(&home, &request).expect("existing service write");
    let current = coordination(&home, &id);
    assert_eq!(
        current["constraint_meta"][0]["recorded_by"],
        cccc_core::actors::CHET_SERVICE_PRINCIPAL
    );
    request.args.insert("ops".into(),json!([{"op":"coordination.constraint.drop","constraint_id":current["constraint_meta"][0]["id"]}]));
    assert_eq!(
        sync(&home, &request)
            .expect_err("no personal withdrawal")
            .code,
        "permission_denied"
    );
}

#[test]
fn reset_keeps_the_foreman_but_does_not_let_a_previous_generation_record_new_instructions() {
    let (_tmp, home, old) = seeded();
    let mut reset = sync_request(&old, json!([]), "user");
    reset.op = "group_reset".into();
    reset.args.insert("confirm".into(), json!(old));
    let result = super::group_reset::reset(&home, &reset).expect("reset");
    let id = result["group_id"].as_str().expect("new group");
    let event = append(
        &home,
        id,
        "chat.message",
        "user",
        json!({"to":["foreman-1"],"text":"Use A"}),
    );
    let mut keep = sync_request(
        id,
        json!([{"op":"coordination.constraint.keep","event_id":event.id,
        "constraints_rev":0,"text":"Use A"}]),
        "foreman-1",
    );
    keep.args
        .insert("_cccc_constraint_generation".into(), json!("previous"));
    assert_eq!(
        sync(&home, &keep).expect_err("old generation").code,
        "event_not_found"
    );
    keep.args.remove("_cccc_constraint_generation");
    assert_eq!(
        sync(&home, &keep).expect("initial member")["constraints_rev"],
        1
    );
}

#[test]
fn replacing_withdrawing_and_undoing_guard_the_exact_entry_and_retire_its_source() {
    let (_temp, home, id) = seeded();
    add_foreman(&home, &id);
    let note = || {
        append(
            &home,
            &id,
            "chat.message",
            "user",
            json!({"to":["foreman-1"],"text":"instruction"}),
        )
    };
    let old = note();
    let change = note();
    let write = |ops, by| sync(&home, &sync_request(&id, ops, by));
    let add = |rev| json!({"op":"coordination.constraint.keep","text":"A","event_id":old.id,"constraints_rev":rev});
    let drop_one = |key: &Value| json!({"op":"coordination.constraint.drop","constraint_id":key});
    assert_eq!(
        write(json!([add(0), add(0)]), "foreman-1")
            .expect_err("stale second edit")
            .code,
        "version_conflict"
    );
    assert_eq!(coordination(&home, &id)["constraints_rev"], 0);
    write(json!([add(0), add(1)]), "foreman-1").expect("two entries from one message");
    let before = coordination(&home, &id);
    let first = &before["constraint_meta"][0]["id"];
    let second = &before["constraint_meta"][1]["id"];
    assert_ne!(first, second);
    let replace = json!({"op":"coordination.constraint.keep","text":"B","replaces":first,"event_id":change.id});
    write(json!([replace]), "foreman-1").expect("replace");
    let view = coordination(&home, &id);
    assert_eq!(view["brief"]["constraints"], json!(["B", "A"]));
    assert_eq!(
        view["constraint_meta"][0]["replaces"],
        json!({"id":first,"date":old.ts})
    );
    assert_ne!(view["constraint_meta"][0]["id"], *first);
    assert_eq!(view["constraint_meta"][1]["id"], *second);
    assert_eq!(
        write(json!([drop_one(first)]), "user")
            .expect_err("old ID")
            .code,
        "version_conflict"
    );
    assert_eq!(
        write(json!([drop_one(second)]), "foreman-1")
            .expect_err("no instruction")
            .code,
        "invalid_args"
    );
    let removed = write(json!([drop_one(second)]), "user").expect("drop");
    assert_eq!(removed["constraints_rev"], 4);
    assert_eq!(
        write(json!([add(4)]), "foreman-1")
            .expect_err("retired source")
            .code,
        "event_not_found"
    );
    write(json!([add(4)]), "user").expect("restore from receipt");
    assert_ne!(
        coordination(&home, &id)["constraint_meta"][1]["id"],
        *second
    );
    assert_eq!(
        write(json!([add(4)]), "user").expect_err("stale undo").code,
        "version_conflict"
    );
    let clear = json!({"op":"coordination.brief.update","constraints":[],"constraints_rev":5});
    assert_eq!(
        write(json!([clear]), "user").expect("clear")["constraints_rev"],
        6
    );
    let mut replay = add(6);
    replay["event_id"] = json!(change.id);
    assert_eq!(
        write(json!([replay]), "foreman-1")
            .expect_err("whole-list retirement")
            .code,
        "event_not_found"
    );
}

#[test]
fn a_legacy_list_write_preserves_exact_matches_in_duplicate_order() {
    let (_temp, home, id) = seeded();
    let write = |op| sync(&home, &sync_request(&id, json!([op]), "system"));
    let replace = |list| json!({"op":"coordination.brief.update","constraints":list});
    let lines = json!(["a", "b\nc", " a ", "a"]);
    let sorted = json!(["a", " a ", "a", "b\nc"]);
    write(replace(lines.clone())).expect("old writer");
    let first = coordination(&home, &id);
    let meta = &first["constraint_meta"];
    write(replace(sorted.clone())).expect("reorder");
    let next = coordination(&home, &id);
    assert_eq!(
        next["constraint_meta"],
        json!([meta[0], meta[2], meta[3], meta[1]])
    );
    let mut stale = replace(lines);
    stale["constraints_rev"] = json!(1);
    assert_eq!(write(stale).expect_err("stale").code, "version_conflict");
    assert_eq!(
        write(replace(sorted)).expect("same list")["constraints_rev"],
        2
    );
    write(json!({"op":"coordination.brief.update","objective":"same rules"})).expect("unrelated");
    assert_eq!(coordination(&home, &id)["constraints_rev"], 2);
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

mod user_steps;
