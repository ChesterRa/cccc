use super::*;
use crate::dispatch::{OpError, OpResult};

fn message(home: &HomeLayout, g: &str, by: &str) -> String {
    append(
        home,
        g,
        "chat.message",
        by,
        json!({"message_mode":"send","to":["user"],"text":"private step"}),
    )
    .id
}

fn call(home: &HomeLayout, op: &str, args: Value) -> OpResult {
    let req = DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("request arguments").clone(),
    };
    let response = crate::dispatch::dispatch(home, &req);
    if !response.ok {
        let err = response.error.expect("operation error");
        let mut failure = OpError::new(err.code, err.message);
        failure.details = err.details;
        return Err(failure);
    }
    Ok(response.result)
}

fn summary(home: &HomeLayout, g: &str) -> Value {
    call(
        home,
        "user_reply_requests_summary",
        json!({"group_ids":[g],"by":"user","include_user_tasks":true}),
    )
    .expect("summary")["groups"][0]
        .clone()
}

fn done(home: &HomeLayout, g: &str, id: &str, rev: u64) -> OpResult {
    call(
        home,
        "user_task_step_done",
        json!({"group_id":g,"task_id":id,"if_task_rev":rev,"by":"user"}),
    )
}

fn notices(home: &HomeLayout, g: &str) -> Vec<cccc_contracts::Event> {
    let path = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(g)
        .expect("ledger path");
    cccc_core::ledger::read_all(&path)
        .expect("read events")
        .into_iter()
        .filter(|e| e.kind == "system.notify")
        .collect()
}

#[test]
fn task_conversation_follows_current_instructions_without_a_task_number() {
    let (_temp, home, g) = seeded();
    let instruction = message(&home, &g, "peer-1");
    let hidden = append(
        &home,
        &g,
        "chat.message",
        "peer-1",
        json!({"message_mode":"send","to":["user"],"hidden":true,"text":"hidden"}),
    );
    let create =
        create_op(json!({"waiting_on":"user","user_instructions":[instruction,hidden.id]}));
    sync(&home, &sync_request(&g, json!([create]), "user")).expect("create");
    let ask = append(
        &home,
        &g,
        "chat.message",
        "user",
        json!({"reply_to":instruction,"to":["peer-1"],"text":"Which version?"}),
    );
    let stop = append(
        &home,
        &g,
        "chat.message",
        "peer-1",
        json!({"reply_to":ask.id,"to":["user"],"text":"Hold off for now"}),
    );
    append(
        &home,
        &g,
        "chat.message",
        "user",
        json!({"reply_to":hidden.id,"text":"not visible"}),
    );
    let mut query = json!({"group_id":g,"kind":"chat","task_id":"T001","limit":2});
    let search = |args: &Value| call(&home, "ledger_search", args.clone()).expect("search");
    assert_eq!(search(&query)["count"], 0);
    query["include_task_replies"] = json!(true);
    let latest = search(&query);
    assert_eq!(latest["events"][0]["id"], ask.id);
    assert_eq!(latest["events"][1]["id"], stop.id);
    assert_eq!(latest["has_more"], true);
    let mut earlier = query.clone();
    earlier["before"] = json!(ask.id);
    let first = search(&earlier);
    assert_eq!(first["count"], 1);
    assert_eq!(first["events"][0]["id"], instruction);
    earlier["before"] = json!(instruction);
    assert_eq!(search(&earlier)["count"], 0);
    let mut newer = query.clone();
    newer["after"] = json!(ask.id);
    assert_eq!(search(&newer)["events"][0]["id"], stop.id);
    let other = GroupStore::new(home.clone())
        .expect("store")
        .create("other", "")
        .expect("group");
    let separate = message(&home, &other.group_id, "peer-1");
    let task = create_op(json!({"waiting_on":"user","user_instructions":[separate]}));
    sync(&home, &sync_request(&other.group_id, json!([task]), "user")).expect("same number");
    let mut elsewhere = query.clone();
    elsewhere["group_id"] = json!(other.group_id);
    assert_eq!(search(&elsewhere)["events"][0]["id"], separate);
    let replacement = message(&home, &g, "peer-1");
    let replace = json!({"op":"task.update","task_id":"T001","user_instructions":[replacement]});
    sync(&home, &sync_request(&g, json!([replace]), "user")).expect("replace");
    let updated = search(&query);
    assert_eq!(updated["count"], 1);
    assert_eq!(updated["events"][0]["id"], replacement);
    done(&home, &g, "T001", 2).expect("mark done");
    assert_eq!(search(&query)["count"], 0);
}

#[test]
fn assignee_and_reply_target_track_current_members_without_a_task_edit() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "peer-1");
    let task = create_op(json!({
        "assignee":"peer-1", "waiting_on":"user", "user_instructions":[id]
    }));
    sync(&home, &sync_request(&g, json!([task]), "peer-1")).expect("create task");
    let store = GroupStore::new(home.clone()).expect("groups");
    let mut group = store.load(&g).expect("group");
    let item = || summary(&home, &g)["user_tasks"]["items"][0].clone();
    assert_eq!(item().get("assignee_title"), Some(&Value::Null));
    assert_eq!(item()["reply_target"], json!({"id":"peer-1","title":null}));
    for title in ["写作", "编辑"] {
        group
            .actors
            .iter_mut()
            .find(|a| a.id == "peer-1")
            .expect("peer")
            .title = title.into();
        store.save(&group).expect("rename member");
        let current = item();
        assert_eq!(current["assignee_title"], title);
        assert_eq!(
            current["reply_target"],
            json!({"id":"peer-1","title":title})
        );
        assert_eq!(current["assignee"], "peer-1");
        assert_eq!(current["rev"], 1);
    }
    group.actors.retain(|a| a.id != "peer-1");
    group.actors[0].title = "Lead".into();
    store.save(&group).expect("remove member");
    let current = item();
    assert_eq!(current["assignee"], "peer-1");
    assert_eq!(current.get("assignee_title"), Some(&Value::Null));
    assert_eq!(
        current["reply_target"],
        json!({"id":"foreman-1","title":"Lead"})
    );
    assert_eq!(current["rev"], 1);
    assert_eq!(
        done(&home, &g, "T001", 1).expect("confirm step")["notification"],
        "recorded"
    );
    let event = &notices(&home, &g)[0];
    assert_eq!(event.data["target_actor_id"], current["reply_target"]["id"]);
    assert!(
        event.data["message"]
            .as_str()
            .expect("notice")
            .contains("no assignee")
    );
}

#[test]
fn user_owned_step_follows_the_enabled_foreman_without_a_revision_change() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "foreman-1");
    let task = create_op(json!({"assignee":"user","waiting_on":"user","user_instructions":[id]}));
    sync(&home, &sync_request(&g, json!([task]), "foreman-1")).expect("create user step");
    let store = GroupStore::new(home.clone()).expect("groups");
    let mut group = store.load(&g).expect("group");
    let target = || {
        let item = &summary(&home, &g)["user_tasks"]["items"][0];
        assert_eq!(item["rev"], 1);
        assert_eq!(item["assignee"], "user");
        assert!(item["assignee_title"].is_null());
        item.get("reply_target")
            .expect("explicit reply target")
            .clone()
    };
    assert_eq!(target()["id"], "foreman-1");
    group.actors[0].enabled = false;
    store.save(&group).expect("disable foreman");
    assert_eq!(target(), Value::Null);
    group.actors.swap(0, 1);
    store.save(&group).expect("change foreman");
    assert_eq!(target()["id"], "peer-1");
    assert!(notices(&home, &g).is_empty());
}

#[test]
fn instructions_are_ordered_and_only_an_explicit_user_action_notifies_once() {
    let (_temp, home, g) = seeded();
    let a = message(&home, &g, "peer-1");
    let b = message(&home, &g, "peer-1");
    let item = create_op(
        json!({"assignee":"peer-1","status":"active","waiting_on":"user","handoff_to":"foreman-1",
        "user_instructions":[&b[..8],a,b]}),
    );
    sync(&home, &sync_request(&g, json!([item]), "peer-1")).expect("create task");
    let row = summary(&home, &g);
    assert_eq!(row["pending"], 0);
    assert_eq!(row["user_tasks"]["count"], 1);
    assert_eq!(
        row["user_tasks"]["items"][0]["reply_target"]["id"],
        "peer-1"
    );
    assert_eq!(
        row["user_tasks"]["items"][0]["user_instructions"],
        json!([b, a])
    );
    let old = call(
        &home,
        "user_reply_requests_summary",
        json!({"group_ids":[g]}),
    )
    .expect("ordinary summary");
    assert!(old["groups"][0].get("user_tasks").is_none());
    let again = sync(
        &home,
        &sync_request(
            &g,
            json!([{"op":"task.update","task_id":"T001","user_instructions":[b,a,b]}]),
            "peer-1",
        ),
    )
    .expect("repeat instructions");
    assert_eq!(again["task_revisions"]["T001"], 1);
    for by in ["peer-1", "system", "", "@chet"] {
        assert!(
            call(
                &home,
                "user_task_step_done",
                json!({"group_id":g,"by":by,"task_id":"T001","if_task_rev":1})
            )
            .is_err()
        );
        assert!(
            call(
                &home,
                "user_reply_requests_summary",
                json!({"by":by,"include_user_tasks":true})
            )
            .is_err()
        );
    }
    assert!(notices(&home, &g).is_empty());
    let ack = done(&home, &g, "T001", 1).expect("confirm step");
    assert_eq!(ack["rev"], 2);
    assert_eq!(ack["notification"], "recorded");
    let conflict = done(&home, &g, "T001", 1).expect_err("stale confirmation");
    assert_eq!(conflict.code, "task_conflict");
    assert_eq!(conflict.details["actual"], 2);
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
    let task = ContextStore::new(home.clone())
        .expect("context")
        .load(&g)
        .expect("load task")
        .tasks
        .remove(0);
    assert_eq!(task["status"], "active");
    assert_eq!(task["waiting_on"], "none");
    assert!(!task.contains_key("user_instructions"));
    let events = notices(&home, &g);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].by, "system");
    assert_eq!(events[0].data["target_actor_id"], "peer-1");
    assert_eq!(
        events[0].data["message"],
        "The user marked the step on T001 \"holder test\" done (task rev 1). Check what you can, then continue the task."
    );
}

#[test]
fn invalid_instruction_is_atomic_and_an_existing_create_retry_ignores_its_payload() {
    let (_temp, home, g) = seeded();
    let valid = message(&home, &g, "peer-1");
    let task = create_op(
        json!({"waiting_on":"user","user_instructions":[valid],"client_request_id":"same"}),
    );
    sync(&home, &sync_request(&g, json!([task]), "peer-1")).expect("create task");
    let other = GroupStore::new(home.clone())
        .expect("groups")
        .create("other", "")
        .expect("other group");
    for bad in [
        append(
            &home,
            &g,
            "chat.message",
            "peer-1",
            json!({"to":["user"],"message_mode":"request_reply"}),
        )
        .id,
        append(&home, &g, "chat.message", "peer-1", json!({"to":["user"]})).id,
        append(
            &home,
            &g,
            "chat.message",
            "peer-1",
            json!({"to":["foreman-1"],"message_mode":"send"}),
        )
        .id,
        append(
            &home,
            &g,
            "chat.message",
            "foreman-1",
            json!({"to":["user"],"message_mode":"send"}),
        )
        .id,
        append(
            &home,
            &g,
            "system.notify",
            "system",
            json!({"target_actor_id":"peer-1"}),
        )
        .id,
        message(&home, &other.group_id, "peer-1"),
        "/tmp/a.txt".to_owned(),
    ] {
        let err = sync(
            &home,
            &sync_request(
                &g,
                json!([
                    create_op(json!({})),
                    create_op(json!({"user_instructions":[valid,bad],"waiting_on":"user"}))
                ]),
                "peer-1",
            ),
        )
        .expect_err("invalid instruction");
        assert_eq!(err.code, "invalid_args");
        assert_eq!(err.details["event_id"], bad);
        assert!(!err.message.contains("private step"));
        let mut replay = task.clone();
        replay["user_instructions"] = json!([bad]);
        let result =
            sync(&home, &sync_request(&g, json!([replay]), "peer-1")).expect("replay create");
        assert_eq!(result["changes"][0]["replayed"], true);
        assert!(!result.contains_key("task_warnings"));
    }
    assert_eq!(
        ContextStore::new(home)
            .expect("context")
            .load(&g)
            .expect("load tasks")
            .tasks
            .len(),
        1
    );
}

#[test]
fn unreadable_short_id_and_explicit_non_wait_never_attach_instructions() {
    let (_temp, home, g) = seeded();
    let hidden = message(&home, &g, "foreman-1");
    let visible = message(&home, &g, "peer-1");
    let create = |wait: &str, id: &str| {
        let op = create_op(json!({"waiting_on":wait,"user_instructions":[id]}));
        sync(&home, &sync_request(&g, json!([op]), "peer-1")).expect_err("reject invalid task")
    };
    let error = create("user", &hidden[..16]);
    assert_eq!(error.code, "event_not_found");
    assert!(!error.message.contains(&hidden));
    assert_eq!(create("none", &visible).code, "invalid_args");
    assert!(
        ContextStore::new(home)
            .expect("context")
            .load(&g)
            .expect("load tasks")
            .tasks
            .is_empty()
    );
}

#[test]
fn changing_dependencies_invalidates_the_inbox_without_changing_the_step_revision() {
    let (_temp, home, g) = seeded();
    let a = message(&home, &g, "foreman-1");
    let task = create_op(
        json!({"assignee":"user","waiting_on":"user","blocked_by":["T001"],"user_instructions":[a]}),
    );
    sync(
        &home,
        &sync_request(
            &g,
            json!([create_op(json!({"status":"done"})), task]),
            "foreman-1",
        ),
    )
    .expect("create dependencies");
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 1);
    let set = |status: &str| {
        sync(
            &home,
            &sync_request(
                &g,
                json!([{"op":"task.move","task_id":"T001","status":status}]),
                "foreman-1",
            ),
        )
        .expect("change dependency");
    };
    set("active");
    assert_eq!(
        done(&home, &g, "T002", 1)
            .expect_err("dependency reopened")
            .code,
        "user_task_step_conflict"
    );
    assert!(notices(&home, &g).is_empty());
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
    let conversation = call(
        &home,
        "ledger_search",
        json!({
            "group_id":g,"kind":"chat","task_id":"T002","include_task_replies":true
        }),
    )
    .expect("task conversation while blocked");
    assert_eq!(conversation["events"][0]["id"], a);
    set("done");
    let item = &summary(&home, &g)["user_tasks"]["items"][0];
    assert_eq!(item["rev"], 1);
    assert_eq!(item["assignee"], "user");
    assert_eq!(item["reply_target"], json!({"id":"foreman-1","title":null}));
    assert_eq!(
        done(&home, &g, "T002", 1).expect("confirm step")["notification"],
        "recorded"
    );
    let event = &notices(&home, &g)[0];
    assert_eq!(event.data["target_actor_id"], "foreman-1");
    assert!(
        !event.data["message"]
            .as_str()
            .expect("notification text")
            .contains("no assignee")
    );
}

#[test]
fn warning_only_for_new_wait_without_steps_and_removing_the_last_instruction() {
    let (_temp, home, g) = seeded();
    let request = sync_request(
        &g,
        json!([create_op(json!({"waiting_on":"user"}))]),
        "foreman-1",
    );
    let mut dry = request.clone();
    dry.args.insert("dry_run".into(), json!(true));
    assert!(
        !sync(&home, &dry)
            .expect("dry run")
            .contains_key("task_warnings")
    );
    assert_eq!(
        sync(&home, &request).expect("create wait")["task_warnings"][0]["task_id"],
        "T001"
    );
    let patch = |fields: Value| {
        let mut op = json!({"op":"task.update","task_id":"T001"});
        op.as_object_mut()
            .expect("patch operation")
            .extend(fields.as_object().expect("patch fields").clone());
        sync(&home, &sync_request(&g, json!([op]), "foreman-1")).expect("update task")
    };
    assert!(!patch(json!({"notes":"notes","waiting_on":"user"})).contains_key("task_warnings"));
    let a = message(&home, &g, "foreman-1");
    patch(json!({"user_instructions":[a]}));
    patch(json!({"assignee":"peer-1"}));
    assert_eq!(
        summary(&home, &g)["user_tasks"]["items"][0]["assignee"],
        "peer-1"
    );
    assert_eq!(
        patch(json!({"user_instructions":[]}))["task_warnings"][0]["code"],
        "user_instructions_missing"
    );
    assert!(!patch(json!({"user_instructions":[]})).contains_key("task_warnings"));
    assert!(notices(&home, &g).is_empty());
}

#[test]
fn tracked_send_attaches_its_own_message_once_and_a_copy_drops_the_step() {
    let (_temp, home, g) = seeded();
    let req = json!({"group_id":g,"to":["user"],"by":"foreman-1","text":"Step","title":"Publish","waiting_on":"user","client_request_id":"once"});
    let result = call(&home, "tracked_send", req.clone()).expect("tracked send");
    assert_eq!(result["instructions_attached"], true);
    assert!(!result.contains_key("task_warnings"));
    let task = &summary(&home, &g)["user_tasks"]["items"][0];
    assert_eq!(task["user_instructions"], json!([result["event_id"]]));
    assert!(task["assignee"].is_null());
    assert_eq!(task["reply_target"]["id"], "foreman-1");
    assert_eq!(task["rev"], 2);
    let store = GroupStore::new(home.clone()).expect("groups");
    let (archive, _, _) = cccc_core::group_copy::export(&store, &g).expect("export");
    let copy = cccc_core::group_copy::import(&store, &archive, "", "Copy").expect("import");
    assert_eq!(summary(&home, &copy.group_id)["user_tasks"]["count"], 0);
    let original_task = ContextStore::new(home.clone())
        .expect("context")
        .load(&copy.group_id)
        .expect("load copy")
        .tasks
        .remove(0);
    assert_eq!(original_task["waiting_on"], "user");
    assert_eq!(original_task["title"], "Publish");
    assert!(!original_task.contains_key("user_instructions"));
    assert_eq!(
        done(&home, &g, "T001", 2).expect("confirm step")["notification"],
        "recorded"
    );
    let sent = notices(&home, &g);
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].data["message"]
            .as_str()
            .expect("notification text")
            .ends_with("It has no assignee in the Group; take it or reassign it.")
    );
    assert_eq!(
        call(&home, "tracked_send", req).expect("replay send")["replayed"],
        true
    );
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
}

#[test]
fn no_foreman_never_broadcasts_and_no_edit_revives_an_old_step() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "foreman-1");
    let task = create_op(json!({"waiting_on":"user","user_instructions":[id],"assignee":"peer-1"}));
    sync(&home, &sync_request(&g, json!([task]), "foreman-1")).expect("create task");
    for status in ["done", "archived"] {
        sync(
            &home,
            &sync_request(
                &g,
                json!([{"op":"task.move","status":status,"task_id":"T001"}]),
                "user",
            ),
        )
        .expect("leave wait");
        let reenter = if status == "done" {
            json!({"op":"task.move","status":"active","task_id":"T001"})
        } else {
            json!({"op":"task.restore","task_id":"T001"})
        };
        sync(&home, &sync_request(&g, json!([reenter]), "user")).expect("reopen wait");
        assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
        sync(
            &home,
            &sync_request(
                &g,
                json!([{"op":"task.update","task_id":"T001","user_instructions":[id]}]),
                "user",
            ),
        )
        .expect("add instructions");
    }
    let store = GroupStore::new(home.clone()).expect("groups");
    let mut group = store.load(&g).expect("load group");
    group.actors.clear();
    store.save(&group).expect("save group");
    super::super::actor_retirement::settle(&home, &g, "peer-1", "user");
    let task = &summary(&home, &g)["user_tasks"]["items"][0];
    assert!(task["assignee"].is_null());
    assert_eq!(task.get("reply_target"), Some(&Value::Null));
    let result = done(
        &home,
        &g,
        "T001",
        task["rev"].as_u64().expect("task revision"),
    )
    .expect("confirm step");
    assert_eq!(result["notification"], "failed");
    assert!(notices(&home, &g).is_empty());
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
}

#[test]
fn concurrent_confirmations_only_record_one_step() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "foreman-1");
    let task = create_op(json!({"waiting_on":"user","user_instructions":[id]}));
    sync(&home, &sync_request(&g, json!([task]), "foreman-1")).expect("create task");
    let start = std::sync::Barrier::new(2);
    let act = || {
        start.wait();
        done(&home, &g, "T001", 1)
    };
    std::thread::scope(|s| {
        let a = s.spawn(act);
        let b = s.spawn(act);
        let results = [
            a.join().expect("first confirmation thread"),
            b.join().expect("second confirmation thread"),
        ];
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .any(|r| r.as_ref().is_err_and(|e| e.code == "task_conflict"))
        );
    });
    assert_eq!(notices(&home, &g).len(), 1);
}

#[test]
fn user_steps_bad_task_file_does_not_hide_questions_or_affect_old_clients() {
    let (_temp, home, g) = seeded();
    append(
        &home,
        &g,
        "chat.message",
        "peer-1",
        json!({"message_mode":"request_reply","to":["user"],"text":"question"}),
    );
    let row = summary(&home, &g);
    assert_eq!(row["pending"], 1);
    assert_eq!(row["user_tasks"]["count"], 0);
    let path = GroupStore::new(home.clone())
        .expect("groups")
        .group_dir(&g)
        .expect("group directory")
        .join("context/tasks");
    std::fs::create_dir_all(&path).expect("create task folder");
    std::fs::write(path.join("T001.yaml"), b"rev: [").expect("write bad task");
    let mut query = json!({"group_id":g,"kind":"chat","task_id":"T001"});
    call(&home, "ledger_search", query.clone()).expect("exact search needs no task file");
    query["include_task_replies"] = json!(true);
    assert!(call(&home, "ledger_search", query.clone()).is_err());
    query["task_id"] = json!("T002");
    call(&home, "ledger_search", query).expect("other tasks are independent");
    let row = summary(&home, &g);
    assert_eq!(row["state"], "fresh");
    assert_eq!(row["pending"], 1);
    assert_eq!(
        row["user_tasks"],
        json!({"state":"unknown","count":null,"items":null})
    );
}

#[test]
fn notify_failure_after_commit_does_not_undo_wait_or_replay_action() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "foreman-1");
    sync(
        &home,
        &sync_request(
            &g,
            json!([create_op(
                json!({"waiting_on":"user","user_instructions":[id],"assignee":"peer-1"})
            )]),
            "foreman-1",
        ),
    )
    .expect("create task");
    let req = DaemonRequest {
        v: 1,
        op: "user_task_step_done".into(),
        args: json!({"by":"user","group_id":g,"task_id":"T001","if_task_rev":1})
            .as_object()
            .expect("request arguments")
            .clone(),
    };
    let failed = super::super::user_steps::confirm(&home, &req, |_, _, task, _, _| {
        assert_eq!(task["waiting_on"], "none");
        assert_eq!(task["assignee"], "peer-1");
        false
    })
    .expect("confirm without notice");
    assert_eq!(failed["notification"], "failed");
    assert_eq!(failed["rev"], 2);
    assert_eq!(
        done(&home, &g, "T001", 1)
            .expect_err("stale confirmation")
            .code,
        "task_conflict"
    );
    assert_eq!(summary(&home, &g)["user_tasks"]["count"], 0);
    assert!(notices(&home, &g).is_empty());
}

#[test]
fn broken_reply_history_does_not_erase_the_user_step() {
    let (_temp, home, g) = seeded();
    let id = message(&home, &g, "foreman-1");
    sync(
        &home,
        &sync_request(
            &g,
            json!([create_op(
                json!({"waiting_on":"user","user_instructions":[id]})
            )]),
            "foreman-1",
        ),
    )
    .expect("create task");
    let store = GroupStore::new(home.clone()).expect("groups");
    std::fs::write(store.ledger_path(&g).expect("ledger path"), b"{broken\n")
        .expect("break history");
    let row = summary(&home, &g);
    assert_eq!(row["state"], "unknown");
    assert_eq!(row["user_tasks"]["count"], 1);
}

#[test]
fn snooze_tracks_instruction_order_and_never_advances_the_task_revision() {
    let (_temp, home, g) = seeded();
    let a = message(&home, &g, "peer-1");
    let b = message(&home, &g, "peer-1");
    let task =
        create_op(json!({"assignee":"peer-1","waiting_on":"user","user_instructions":[a,b]}));
    sync(&home, &sync_request(&g, json!([task]), "peer-1")).expect("create task");
    let read = || {
        call(
            &home,
            "user_reply_requests_summary",
            json!({"by":"user","group_ids":[g],
        "web_reader":"admin","include_user_tasks":true,"include_snoozes":true}),
        )
        .expect("summary")["groups"][0]
            .clone()
    };
    let update = |rev: u64, until: &Value, seconds: Option<u64>| {
        call(
            &home,
            "user_snooze_set",
            json!({
                "by":"user","group_id":g,"kind":"task","id":"T001","if_task_rev":rev,
                "web_reader":"admin","duration_seconds":seconds,"if_until":until
            }),
        )
    };
    let item = read()["user_tasks"]["items"][0].clone();
    let first = update(1, &Value::Null, Some(86400)).expect("snooze task");
    let slept = read();
    assert_eq!(slept["user_tasks"]["items"][0], item);
    assert_eq!(slept["snooze"]["task_count"], 0);
    assert_eq!(slept["snooze"]["items"][0]["until"], first["until"]);
    sync(
        &home,
        &sync_request(
            &g,
            json!([{"op":"task.update","task_id":"T001","notes":"still waiting"}]),
            "peer-1",
        ),
    )
    .expect("edit notes");
    assert_eq!(read()["snooze"]["task_count"], 0);
    assert_eq!(
        update(1, &first["until"], None)
            .expect_err("stale task")
            .code,
        "task_conflict"
    );
    let changed = update(2, &first["until"], Some(604800)).expect("reschedule");
    assert_ne!(changed["until"], first["until"]);
    assert_eq!(
        update(2, &first["until"], None)
            .expect_err("stale deadline")
            .code,
        "snooze_conflict"
    );
    assert_eq!(read()["snooze"]["items"][0]["until"], changed["until"]);
    sync(
        &home,
        &sync_request(
            &g,
            json!([{"op":"task.update","task_id":"T001","user_instructions":[b,a]}]),
            "peer-1",
        ),
    )
    .expect("reorder instructions");
    assert_eq!(read()["snooze"]["task_count"], 1);
    assert_eq!(read()["snooze"]["items"], json!([]));
    let renewed = update(3, &Value::Null, Some(172800)).expect("new instructions");
    assert!(notices(&home, &g).is_empty());
    done(&home, &g, "T001", 3).expect("confirm step");
    assert_eq!(
        update(3, &renewed["until"], None)
            .expect_err("step already done")
            .code,
        "snooze_conflict"
    );
    assert_eq!(read()["snooze"]["items"], json!([]));
    assert_eq!(read()["snooze"]["task_count"], 0);
}
