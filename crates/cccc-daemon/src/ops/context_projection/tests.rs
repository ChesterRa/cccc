use super::*;

fn document() -> ContextDoc {
    let task = json!({
        "id":"task-1",
        "title":"Keep the board fast",
        "outcome":"Existing outcome",
        "status":"planned",
        "assignee":"worker",
        "priority":"high",
        "parent_id":"root-task",
        "updated_at":"2026-08-19T10:00:00Z",
        "blocked_by":["dependency"],
        "waiting_on":"actor",
        "handoff_to":"reviewer",
        "task_type":"standard",
        "notes":"large private notes",
        "checklist":[{"id":"check-1","text":"measure","status":"in_progress"}],
        "custom_detail":"full-only custom field"
    })
    .as_object()
    .cloned()
    .expect("task object");
    ContextDoc {
        tasks: vec![task],
        ..ContextDoc::default()
    }
}

#[test]
fn summary_preserves_every_editable_task_field() {
    let result = project(document(), "v1".into(), "summary", &Map::new());
    let task = &result["coordination"]["tasks"][0];

    assert_eq!(task["id"], "task-1");
    assert_eq!(task["assignee"], "worker");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["parent_id"], "root-task");
    assert_eq!(task["waiting_on"], "actor");
    assert_eq!(task["handoff_to"], "reviewer");
    assert_eq!(task["task_type"], "standard");
    assert_eq!(task["notes"], "large private notes");
    assert_eq!(task["outcome"], "Existing outcome");
    assert_eq!(task["checklist"][0]["text"], "measure");
    assert!(task.get("custom_detail").is_none());
    assert!(result.get("board").is_none());
    assert_eq!(result["attention"]["blocked"], 1);
}

#[test]
fn full_context_keeps_task_objects_in_the_board_projection() {
    let result = project(document(), "v1".into(), "full", &Map::new());
    let task = &result["coordination"]["tasks"][0];

    assert_eq!(task["notes"], "large private notes");
    assert_eq!(task["checklist"][0]["text"], "measure");
    assert_eq!(result["board"]["planned"][0]["id"], "task-1");
    assert_eq!(result["board"]["planned"][0]["task_type"], "standard");
    assert_eq!(result["board"]["active"], json!([]));
    assert_eq!(result["tasks_summary"]["blocked"], 1);
    assert_eq!(result["attention"]["blocked"][0]["id"], "task-1");
}

#[test]
fn only_the_callers_bootstrap_receives_recovery_times() {
    let mut doc = document();
    for id in ["worker", "Worker"] {
        doc.agent_states.insert(
            id.to_owned(),
            Map::from_iter([("recovery_times".into(), json!({"execution":id}))]),
        );
    }
    let request = json!({"by":"worker","actor_id":"Worker","read_for":"bootstrap"});
    let args = request.as_object().expect("args");
    let recovery = project(doc.clone(), "v1".into(), "summary", args);
    assert_eq!(
        recovery["agent_states"],
        json!([{"id":"worker","recovery_times":{"execution":"worker"}}])
    );
    let ordinary = json!([{"id":"Worker"},{"id":"worker"}]);
    for detail in ["overview", "summary", "full"] {
        assert_eq!(
            project(doc.clone(), "v1".into(), detail, &Map::new())["agent_states"],
            ordinary
        );
    }
    let page = Page {
        limit: 1,
        after: 0,
        max_bytes: None,
        include_archived: false,
    };
    assert_eq!(
        project_page(doc, "v1".into(), "summary", &page).expect("page")["agent_states"],
        ordinary
    );
}

#[test]
fn recovery_resolves_dependencies_before_dropping_history_and_keeps_only_the_caller() {
    let mut doc = document();
    doc.agent_states.insert("worker".into(), Map::new());
    doc.agent_states.insert("reviewer".into(), Map::new());
    let first = &mut doc.tasks[0];
    first.insert(
        "blocked_by".into(),
        json!(["old", "closed", "unfinished", "missing"]),
    );
    first.insert(
        "notes".into(),
        json!(format!("  {}  tail", "界".repeat(236))),
    );
    first.insert("outcome".into(), json!("a".repeat(161)));
    for task in [
        json!({"id":"old","status":"done"}),
        json!({"id":"closed","status":"archived","archived_from":"done"}),
        json!({"id":"unfinished","status":"archived","archived_from":"active"}),
        json!({"id":"next","status":"active","assignee":"reviewer"}),
    ] {
        doc.tasks.push(task.as_object().expect("task").clone());
    }
    let args = json!({"by":"worker","actor_id":"reviewer","read_for":"bootstrap"});
    let args = args.as_object().expect("args");
    let result = project(doc.clone(), "v1".into(), "summary", args);
    let tasks = result["coordination"]["tasks"].as_array().expect("tasks");
    assert_eq!(result["agent_states"], json!([{"id":"worker"}]));
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[1]["id"], "next");
    assert_eq!(
        tasks[0]["open_blocked_by"],
        json!(["unfinished", "missing"])
    );
    assert_eq!(tasks[0]["notes"], format!("{}...", "界".repeat(236)));
    assert_eq!(tasks[0]["outcome"], format!("{}...", "a".repeat(157)));
    assert_eq!(tasks[0]["checklist"], doc.tasks[0]["checklist"]);
    assert_eq!(
        project(doc.clone(), "v1".into(), "full", args),
        project(doc, "v1".into(), "full", &Map::new())
    );
}

#[test]
fn coordination_preserves_complete_ordered_attention_and_counts_without_task_bodies() {
    let mut doc = document();
    doc.tasks = (1..=12)
        .map(|n| {
            let mut task = doc.tasks[0].clone();
            task.insert("id".into(), json!(format!("T{n:03}")));
            task
        })
        .collect();
    let full = project(doc.clone(), "v1".into(), "full", &Map::new());
    let args = json!({"read_for":"coordination"});
    let args = args.as_object().expect("args");
    assert_eq!(
        project(doc.clone(), "v1".into(), "summary", args),
        project(doc.clone(), "v1".into(), "summary", &Map::new())
    );
    let result = project(doc, "v1".into(), "full", args);
    assert!(result.get("board").is_none());
    assert!(result["coordination"].get("tasks").is_none());
    assert_eq!(result["tasks_summary"], full["tasks_summary"]);
    assert_eq!(result["tasks_summary"]["blocked"], 12);
    for list in ["blocked", "pending_handoffs"] {
        let rows = result["attention"][list].as_array().expect("rows");
        assert_eq!(rows.len(), 12);
        for (i, row) in rows.iter().enumerate() {
            let mut expected = full["attention"][list][i]
                .as_object()
                .expect("original")
                .clone();
            assert!(expected.remove("notes").is_some());
            assert!(expected.remove("outcome").is_some());
            assert_eq!(row, &Value::Object(expected));
        }
    }
}

#[test]
fn waiting_on_actor_or_external_is_blocked_without_a_blocked_by_list() {
    for waiting_on in ["actor", "external"] {
        let mut document = document();
        document.tasks[0].insert("blocked_by".into(), json!([]));
        document.tasks[0].insert("waiting_on".into(), json!(waiting_on));

        let summary = project(document, "v1".into(), "summary", &Map::new());

        assert_eq!(summary["attention"]["blocked"], 1, "{waiting_on}");
        assert_eq!(summary["tasks_summary"]["blocked"], 1, "{waiting_on}");
    }
}

#[test]
fn overview_omits_task_collections_and_stored_coordination_notes() {
    let mut document = document();
    document.tasks_revision = 7;
    // Coordination notes were removed; notes left in an older context file stay
    // stored but are never projected.
    document
        .coordination
        .insert("recent_decisions".into(), json!([{"summary":"old note"}]));

    let result = project(document.clone(), "v2".into(), "overview", &Map::new());

    assert_eq!(result["version"], "v2");
    assert_eq!(result["tasks_version"], "tasksv:7");
    assert!(result["coordination"].get("brief").is_some());
    for detail in ["overview", "summary", "full"] {
        let projected = project(document.clone(), "v2".into(), detail, &Map::new());
        assert!(
            projected["coordination"].get("recent_decisions").is_none(),
            "{detail}: {projected}"
        );
    }
    assert!(result["coordination"].get("tasks").is_none());
    assert!(result.get("board").is_none());
    assert!(result.get("tasks_summary").is_none());
    assert!(result.get("attention").is_none());
}

#[test]
fn resolved_dependencies_use_the_full_document_before_paging() {
    let tasks = [
        json!({"id":"T001","status":"done"}),
        json!({"id":"T002","status":"planned","blocked_by":["T001"]}),
    ]
    .map(|task| task.as_object().expect("task").clone())
    .to_vec();
    let doc = ContextDoc {
        tasks,
        ..ContextDoc::default()
    };
    let before = doc.clone();
    for detail in ["summary", "full"] {
        let result = project(doc.clone(), "v1".into(), detail, &Map::new());
        let task = &result["coordination"]["tasks"][1];
        assert_eq!(task["blocked_by"], json!(["T001"]));
        assert_eq!(task["open_blocked_by"], json!([]));
        assert_eq!(result["tasks_summary"]["blocked"], 0);
        if detail == "full" {
            assert_eq!(result["attention"]["blocked"], json!([]));
        }
        let page = project_page(
            doc.clone(),
            "v1".into(),
            detail,
            &Page {
                limit: 1,
                after: 1,
                max_bytes: None,
                include_archived: false,
            },
        )
        .expect("page");
        assert_eq!(page["coordination"]["tasks"][0]["id"], "T002");
        assert_eq!(
            page["coordination"]["tasks"][0]["open_blocked_by"],
            json!([])
        );
        assert_eq!(page["tasks_summary"]["blocked"], 0);
    }
    assert_eq!(doc.tasks, before.tasks);
}
