use super::*;
use cccc_contracts::DaemonRequest;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};

fn request(group_id: &str, args: Value) -> DaemonRequest {
    let mut args = args.as_object().cloned().expect("args");
    args.insert("group_id".into(), json!(group_id));
    DaemonRequest {
        v: 1,
        op: "task_list".into(),
        args,
    }
}

fn seeded() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("tasks", "").expect("group");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let ops =
        (1..=35)
            .map(|index| {
                json!({
            "op":"task.create",
            "title":format!("planned {index:02}"),
            "assignee":if index % 2 == 0 { Value::String("peer".into()) } else { Value::Null },
        }).as_object().cloned().expect("op")
            })
            .collect::<Vec<Map<String, Value>>>();
    contexts
        .sync(&group.group_id, &ops, None, "user", false)
        .expect("seed");
    (temp, home, group.group_id)
}

#[test]
fn pagination_is_stable_and_reports_facets() {
    let (_temp, home, group_id) = seeded();
    let first = run(
        &home,
        &request(
            &group_id,
            json!({"status":"planned","offset":"0","limit":"30"}),
        ),
    )
    .expect("first");
    let second = run(
        &home,
        &request(
            &group_id,
            json!({"status":"planned","offset":"30","limit":"30"}),
        ),
    )
    .expect("second");

    assert_eq!(first["count"], 30);
    assert_eq!(first["total_count"], 35);
    assert_eq!(first["has_more"], true);
    assert_eq!(second["count"], 5);
    assert_eq!(second["has_more"], false);
    assert_eq!(first["facets"]["status_counts"]["planned"], 35);
    assert_eq!(first["facets"]["unassigned"], 18);
    assert_eq!(first["tasks"][0]["id"], "T035");
}

#[test]
fn checklist_matches_filter_whole_tasks_before_paging() {
    let (_temp, home, group_id) = seeded();
    let store = ContextStore::new(home.clone()).expect("store");
    let ops = [
        json!({"op":"task.update","task_id":"T001","checklist":[
            {"text":"First Δelta","status":"done"},{"text":"Second Δelta"}
        ]}),
        json!({"op":"task.update","task_id":"T002","checklist":[
            {"id":"internal-key","text":"Review Δelta","status":"waiting_review"}
        ]}),
        json!({"op":"task.update","task_id":"T003","checklist":[{"text":"Δelta"}]}),
        json!({"op":"task.move","task_id":"T003","status":"done"}),
    ]
    .map(|v| v.as_object().expect("op").clone());
    store
        .sync(&group_id, &ops, None, "user", false)
        .expect("seed checklists");
    let read = |args| run(&home, &request(&group_id, args)).expect("read");
    let first = read(json!({"query":"  ΔELTA ", "statuses":"planned,done","limit":1}));
    let planned = &first["pages"]["planned"];
    assert_eq!(planned["total_count"], 2);
    assert_eq!(planned["tasks"][0]["id"], "T002");
    assert_eq!(first["pages"]["done"]["tasks"][0]["id"], "T003");
    let next = read(json!({"query":"δelta","status":"planned","offset":1,"limit":1}));
    assert_eq!(next["tasks"][0]["id"], "T001");
    assert_eq!(next["tasks_version"], first["tasks_version"]);
    let peer = read(json!({"query":"δelta","assignee":"peer"}));
    assert_eq!(peer["tasks"].as_array().expect("rows").len(), 1);
    assert_eq!(peer["tasks"][0]["id"], "T002");
    for query in [
        "internal-key",
        "waiting_review",
        "δeltasecond",
        "δelta missing",
    ] {
        assert_eq!(read(json!({"query":query}))["tasks"], json!([]));
    }
    for query in [
        "δelta second",
        "second\tFIRST",
        "  01　δELTA\nplanned   FIRST ",
    ] {
        let result = read(json!({"query":query}));
        assert_eq!(result["tasks"].as_array().expect("rows").len(), 1);
        assert_eq!(result["tasks"][0]["id"], "T001");
    }
    let by_owner = read(json!({"query":"review peer", "status":"planned", "limit":1}));
    assert_eq!(by_owner["total_count"], 1);
    assert_eq!(by_owner["tasks"][0]["id"], "T002");
    let by_status =
        read(json!({"query":"δelta planned δelta","statuses":"planned,done","limit":1}));
    assert_eq!(by_status["pages"]["planned"], *planned);
    assert_eq!(by_status["pages"]["done"]["total_count"], 1);
}

#[test]
fn legacy_listing_and_exact_task_remain_compatible() {
    let (_temp, home, group_id) = seeded();
    let listed = run(&home, &request(&group_id, json!({}))).expect("listed");
    assert_eq!(listed["tasks"].as_array().expect("tasks").len(), 35);
    assert!(listed.get("total_count").is_none());

    let exact = run(&home, &request(&group_id, json!({"task_id":"T001"}))).expect("exact");
    assert_eq!(exact["task"]["id"], "T001");
    assert_eq!(exact["delete_info"]["allowed"], true);
    assert!(exact["tasks_version"].as_str().is_some());
    assert!(!exact.contains_key("parent"));
}

#[test]
fn exact_read_follows_the_current_parent_without_expanding_siblings() {
    let (_temp, home, group_id) = seeded();
    let store = ContextStore::new(home.clone()).expect("store");
    let read = |id: &str| {
        run(
            &home,
            &request(&group_id, json!({"task_id":id,"include_parent":true})),
        )
        .expect("read")
    };
    assert_eq!(read("T001")["parent"], Value::Null);
    let copied = json!({"op":"task.create","title":"Copied detail","children":[{"id":"stale"}]});
    store
        .sync(
            &group_id,
            &[copied.as_object().expect("op").clone()],
            None,
            "user",
            false,
        )
        .expect("create from a previous read");
    for parent in ["T001", "T036"] {
        let ops = [
            json!({"op":"task.update","task_id":"T003","parent_id":parent}),
            json!({"op":"task.update","task_id":"T004","parent_id":parent,"notes":"unrelated"}),
            json!({"op":"task.update","task_id":parent,"notes":"Pause work."}),
        ]
        .map(|v| v.as_object().expect("op").clone());
        store
            .sync(&group_id, &ops, None, "user", false)
            .expect("update");
        let pair = read("T003");
        let full = read(parent);
        assert_eq!(pair["task"]["parent_id"], parent);
        assert_eq!(pair["tasks_version"], full["tasks_version"]);
        let mut expected = full["task"].clone();
        let children = expected
            .as_object_mut()
            .expect("parent")
            .remove("children")
            .expect("children");
        assert_eq!(children.as_array().expect("rows").len(), 2);
        assert_eq!(pair["parent"], expected);
        assert_eq!(pair["parent"]["notes"], "Pause work.");
    }
}

#[test]
fn parent_lookup_requires_one_exact_task() {
    let (_temp, home, group_id) = seeded();
    for args in [
        json!({"include_parent":true}),
        json!({"task_ids":"T001,T002","include_parent":true}),
        json!({"task_id":"T001","include_parent":42}),
    ] {
        assert_eq!(
            run(&home, &request(&group_id, args))
                .expect_err("invalid flag or id")
                .code,
            "invalid_args"
        );
    }
    let missing = json!({"task_id":"T999","include_parent":true});
    assert_eq!(
        run(&home, &request(&group_id, missing))
            .expect_err("missing task")
            .code,
        "task_not_found"
    );
}

#[test]
fn filters_apply_before_pagination() {
    let (_temp, home, group_id) = seeded();
    let filtered = run(
        &home,
        &request(
            &group_id,
            json!({
                "status":"planned","assignee":"peer","query":"planned","limit":10
            }),
        ),
    )
    .expect("filtered");
    assert_eq!(filtered["total_count"], 17);
    assert_eq!(filtered["count"], 10);
    assert!(
        filtered["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .all(|task| task["assignee"] == "peer")
    );

    let unassigned = run(
        &home,
        &request(
            &group_id,
            json!({"status":"planned","attention":"unassigned","limit":30}),
        ),
    )
    .expect("unassigned");
    assert_eq!(unassigned["total_count"], 18);
}

#[test]
fn batch_pages_share_one_version_and_include_an_unfiltered_index() {
    let (_temp, home, group_id) = seeded();
    let result = run(
        &home,
        &request(
            &group_id,
            json!({
                "statuses":"planned,active,done",
                "query":"planned 01",
                "limit":30,
                "include_index":true
            }),
        ),
    )
    .expect("batch");

    // "01" occurs in the title of T001 and in the IDs T010 through T019.
    assert_eq!(result["pages"]["planned"]["count"], 11);
    assert_eq!(result["pages"]["active"]["count"], 0);
    assert_eq!(result["pages"]["done"]["count"], 0);
    assert_eq!(result["task_index"].as_array().expect("index").len(), 35);
    assert!(
        result["tasks_version"]
            .as_str()
            .is_some_and(|value| value.starts_with("tasksv:"))
    );
}

#[test]
fn batch_exact_ids_preserve_requested_order() {
    let (_temp, home, group_id) = seeded();
    let result = run(
        &home,
        &request(&group_id, json!({"task_ids":"T003,T001,T404"})),
    )
    .expect("batch ids");
    let ids = result["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .map(|task| task["id"].as_str().expect("id"))
        .collect::<Vec<_>>();
    assert_eq!(ids, ["T003", "T001"]);
}

#[test]
fn open_task_hint_keeps_sorted_status_counts_and_full_dependency_info() {
    let (_temp, home, id) = seeded();
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let ops = [
        json!({"op":"task.update","task_id":"T001","outcome":"needle"}),
        json!({"op":"task.move","task_id":"T001","status":"done"}),
        json!({"op":"task.move","task_id":"T002","status":"archived"}),
        json!({"op":"task.update","task_id":"T003","blocked_by":["T001","T002"]}),
    ]
    .map(|op| op.as_object().expect("op").clone());
    contexts
        .sync(&id, &ops, None, "user", false)
        .expect("setup");
    let read = |args| run(&home, &request(&id, args)).expect("task list");
    let full = read(json!({}));
    let short = read(json!({"read_for":"open_tasks"}));
    let mut expected = full.clone();
    for row in expected["tasks"].as_array_mut().expect("rows") {
        match row["id"].as_str() {
            Some("T001") => *row = json!({"status":"done"}),
            Some("T002") => *row = json!({"status":"archived"}),
            Some("T003") => assert_eq!(row["open_blocked_by"], json!(["T002"])),
            _ => {}
        }
    }
    assert_eq!(short, expected);
    assert_eq!(read(json!({"read_for":"unknown"})), full);
    for mut args in [
        json!({"task_id":"T001"}),
        json!({"task_ids":"T001,T002"}),
        json!({"query":"needle"}),
        json!({"status":"done"}),
        json!({"limit":100}),
        json!({"assignee":"peer"}),
        json!({"attention":"unassigned"}),
        json!({"statuses":"done,archived"}),
    ] {
        let normal = read(args.clone());
        args["read_for"] = json!("open_tasks");
        assert_eq!(read(args), normal);
    }
}

#[test]
fn attention_facets_and_filters_ignore_completed_history() {
    let tasks = [
        json!({"id":"T001","status":"active","blocked_by":["T000"]}),
        json!({"id":"T002","status":"done","blocked_by":["T000"]}),
    ]
    .map(|value| value.as_object().cloned().expect("task"));

    let facets = super::task_list_query::facets(&tasks);

    assert_eq!(facets["blocked"], 1);
    assert!(super::task_list_query::matches_task(
        &tasks[0],
        None,
        Some("blocked"),
        &[],
        ""
    ));
    assert!(!super::task_list_query::matches_task(
        &tasks[1],
        None,
        Some("blocked"),
        &[],
        ""
    ));
}

#[test]
fn completed_dependencies_stop_blocking_every_task_list_shape_without_rewriting_links() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("dependency state", "").expect("group");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let ops = [
        json!({"op":"task.create","title":"prerequisite"}),
        json!({"op":"task.create","title":"dependent","blocked_by":["T001"],"open_blocked_by":[]}),
    ]
    .map(|op| op.as_object().expect("op").clone());
    contexts
        .sync(&group.group_id, &ops, None, "user", false)
        .expect("create");
    let first = run(
        &home,
        &request(&group.group_id, json!({"attention":"blocked","limit":10})),
    )
    .expect("blocked");
    assert_eq!(first["total_count"], 1);
    assert_eq!(first["tasks"][0]["open_blocked_by"], json!(["T001"]));
    let finish = [json!({"op":"task.move","task_id":"T001","status":"done"})
        .as_object()
        .expect("move")
        .clone()];
    contexts
        .sync(&group.group_id, &finish, None, "user", false)
        .expect("finish blocker");
    let stored = contexts.load(&group.group_id).expect("stored");
    let version = contexts.tasks_version(&stored);
    for args in [
        json!({"attention":"blocked","limit":10}),
        json!({"attention":"blocked","statuses":"planned,active","limit":10}),
    ] {
        let result = run(&home, &request(&group.group_id, args)).expect("filtered");
        assert_eq!(result["facets"]["blocked"], 0);
        if let Some(pages) = result.get("pages") {
            assert_eq!(pages["planned"]["total_count"], 0);
            assert_eq!(pages["active"]["total_count"], 0);
        } else {
            assert_eq!(result["total_count"], 0);
        }
    }
    for args in [
        json!({"task_id":"T002"}),
        json!({"task_ids":"T002"}),
        json!({"limit":10}),
    ] {
        let result = run(&home, &request(&group.group_id, args)).expect("task read");
        let task = if let Some(task) = result.get("task") {
            task
        } else {
            result["tasks"]
                .as_array()
                .expect("tasks")
                .iter()
                .find(|task| task["id"] == "T002")
                .expect("dependent")
        };
        assert_eq!(task["blocked_by"], json!(["T001"]));
        assert_eq!(task["open_blocked_by"], json!([]));
        assert_eq!(result["tasks_version"], version);
    }
    let after = contexts
        .load(&group.group_id)
        .expect("read unchanged store");
    assert_eq!(after.tasks, stored.tasks);
    assert!(
        after
            .tasks
            .iter()
            .all(|task| !task.contains_key("open_blocked_by"))
    );
}
