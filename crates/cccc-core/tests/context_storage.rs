use cccc_core::context::{ContextDoc, ContextStore};
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};

fn op(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("operation")
}

#[test]
fn recovery_times_follow_the_fields_written_in_each_patch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let id = groups.create("recovery", "").expect("group").group_id;
    let file = groups
        .group_dir(&id)
        .expect("dir")
        .join("context/agents.yaml");
    let contexts = ContextStore::new(home).expect("store");
    // A fixed starting time also distinguishes a same-value write from a no-op.
    let old = "2020-01-01T00:00:00Z";
    let seed = json!({
        "agent_states": [
            {"actor_id":"peer","hot":{"focus":"same"},"warm":{},"updated_at":old},
            {"actor_id":"other","hot":{},"warm":{},"updated_at":old}
        ],
        "recovery_times": {
            "peer":{"execution":old,"mind_context":old},
            "other":{"execution":old}
        }
    });
    for (fields, work, mind) in [
        (json!({"focus":"same"}), true, false),
        (json!({"active_task_id":null}), true, false),
        (json!({"next_action":"count"}), true, false),
        (json!({"blockers":[]}), true, false),
        (json!({"what_changed":"recounted"}), true, false),
        (json!({"environment_summary":"new"}), false, true),
        (json!({"user_model":"new"}), false, true),
        (json!({"persona_notes":"new"}), false, true),
        (json!({"environment":"new"}), false, true),
        (json!({"user_profile":"new"}), false, true),
        (json!({"notes":"new"}), false, true),
        (json!({"focus":"new","user_model":"new"}), true, true),
        (
            json!({"commitments":["receipt"],"open_loops":["audit"]}),
            false,
            false,
        ),
        (
            json!({"recovery_times":{"execution":"invented"}}),
            false,
            false,
        ),
    ] {
        cccc_core::fs::write_yaml(&file, &seed).expect("seed");
        let mut update = op(json!({"op":"agent_state.update","actor_id":"peer"}));
        update.extend(op(fields));
        contexts
            .sync(&id, &[update], None, "peer", false)
            .expect("update");
        let doc = contexts.load(&id).expect("reload");
        let peer = &doc.agent_states["peer"];
        let now = peer["updated_at"].as_str().expect("record time");
        assert_ne!(now, old);
        assert_eq!(
            peer["recovery_times"]["execution"],
            if work { now } else { old }
        );
        assert_eq!(
            peer["recovery_times"]["mind_context"],
            if mind { now } else { old }
        );
        assert_eq!(
            doc.agent_states["other"]["recovery_times"],
            seed["recovery_times"]["other"]
        );
    }
    let clear = op(json!({"op":"agent_state.clear","actor_id":"peer"}));
    contexts
        .sync(&id, &[clear], None, "peer", false)
        .expect("clear");
    let saved: Value = cccc_core::fs::read_yaml(&file).expect("saved states");
    assert_eq!(saved["recovery_times"], json!({"other":{"execution":old}}));
    assert!(
        saved["agent_states"]
            .as_array()
            .expect("rows")
            .iter()
            .all(|row| row.get("recovery_times").is_none())
    );
    assert!(
        !contexts.load(&id).expect("cleared").agent_states["peer"].contains_key("recovery_times")
    );
}

#[test]
fn state_and_recovery_times_use_the_same_actor_id_after_reload() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let id = groups.create("recovery", "").expect("group").group_id;
    let contexts = ContextStore::new(home).expect("store");
    let apply = |operation| {
        contexts
            .sync(&id, &[op(operation)], None, "user", false)
            .expect("write");
        let doc = contexts.load(&id).expect("reload");
        assert_eq!(doc.agent_states.len(), 1);
        doc.agent_states["peer"].clone()
    };
    let first = apply(json!({"op":"agent_state.update","actor_id":" peer ","focus":"audit"}));
    assert_eq!(first["recovery_times"]["execution"], first["updated_at"]);
    let next = apply(json!({"op":"agent_state.update","actor_id":"peer","open_loops":["check"]}));
    assert_eq!(next["hot"]["focus"], "audit");
    assert_eq!(next["recovery_times"], first["recovery_times"]);
    let cleared = apply(json!({"op":"agent_state.clear","actor_id":" peer "}));
    assert!(!cleared.contains_key("recovery_times"));
    assert_eq!(cleared["hot"], json!({}));
}

#[test]
fn legacy_migration_preserves_resolved_canonical_relationships() {
    for (identity, retired_reference) in [
        ("request", false),
        ("creation", false),
        ("unchanged", false),
        ("request", true),
    ] {
        let temp = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let groups = GroupStore::new(home.clone()).expect("groups");
        let group = groups.create("migration collision", "").expect("group");
        let group_dir = groups.group_dir(&group.group_id).expect("group dir");
        let directory = group_dir.join("context");
        let mut owner = json!({"id":"T001", "title":"owner", "parent_id":"T002",
            "blocked_by":["T002"], "status":"active", "notes":"canonical"});
        if retired_reference {
            // Deletion can leave an unrelated, user-owned reference behind.
            owner["blocked_by"] = json!(["T002", "T003"]);
        }
        match identity {
            "request" => owner["client_request_id"] = json!("owner-request"),
            "creation" => {
                owner["created_at"] = json!("2026-10-10T00:00:00Z");
                owner["created_by"] = json!("user");
            }
            _ => {}
        }
        let mut dependency = json!({"id":"T002", "title":"canonical dependency"});
        for task in [
            owner.clone(),
            dependency.clone(),
            json!({"id":"T004", "title":"other"}),
        ] {
            let id = task["id"].as_str().expect("id");
            cccc_core::fs::write_yaml(&directory.join(format!("tasks/{id}.yaml")), &task)
                .expect("canonical task");
        }
        let owner_path = directory.join("tasks/T001.yaml");
        let dependency_path = directory.join("tasks/T002.yaml");
        let owner_bytes = std::fs::read(&owner_path).expect("owner bytes");
        let dependency_bytes = std::fs::read(&dependency_path).expect("dependency bytes");
        let mut legacy_owner = owner.clone();
        legacy_owner["blocked_by"] = json!(["T002"]);
        let legacy = ContextDoc {
            tasks: vec![
                op(legacy_owner),
                op(json!({"id":"T002", "title":"unrelated legacy dependency"})),
                op(
                    json!({"id":"T003", "title":"legacy child", "parent_id":"T001", "blocked_by":["T002"]}),
                ),
            ],
            ..ContextDoc::default()
        };
        let legacy_path = group_dir.join("state/context.json");
        cccc_core::fs::write_json(&legacy_path, &legacy).expect("legacy file");
        let legacy_bytes = std::fs::read(&legacy_path).expect("legacy bytes");

        let contexts = ContextStore::new(home).expect("contexts");
        let actual = contexts.load(&group.group_id).expect("migration");
        // Read projections expose revision zero without rewriting legacy files.
        owner["rev"] = json!(0);
        dependency["rev"] = json!(0);
        let find = |id: &str| {
            actual
                .tasks
                .iter()
                .find(|task| task["id"] == id)
                .expect("task")
        };
        assert_eq!(
            find("T001"),
            owner.as_object().expect("owner"),
            "{identity}"
        );
        assert_eq!(find("T002"), dependency.as_object().expect("dependency"));
        assert_eq!(find("T005")["title"], "unrelated legacy dependency");
        assert_eq!(find("T006")["parent_id"], "T001");
        assert_eq!(find("T006")["blocked_by"], json!(["T005"]));
        assert_eq!(
            std::fs::read(&owner_path).expect("owner remains"),
            owner_bytes
        );
        assert_eq!(
            std::fs::read(&dependency_path).expect("dependency remains"),
            dependency_bytes
        );
        assert_eq!(
            std::fs::read(&legacy_path).expect("legacy remains"),
            legacy_bytes
        );
        assert_eq!(
            contexts.load(&group.group_id).expect("reload").tasks,
            actual.tasks
        );
        let marker: Value =
            cccc_core::fs::read_json(&directory.join(".rust-state-migrated-v1.json"))
                .expect("migration receipt");
        assert_eq!(marker["task_id_mappings"]["T002"], "T005");
    }
}

#[test]
fn unreadable_canonical_context_is_not_treated_as_empty_or_overwritten() {
    let mut failures = Vec::new();
    for (relative, change) in [
        (
            "context.yaml",
            json!({"op":"coordination.brief.update", "objective":"replacement"}),
        ),
        (
            "tasks/T001.yaml",
            json!({"op":"task.create", "title":"replacement"}),
        ),
        (
            "agents.yaml",
            json!({"op":"agent_state.update", "actor_id":"peer", "focus":"replacement"}),
        ),
        (
            "version_state.json",
            json!({"op":"coordination.brief.update", "objective":"replacement"}),
        ),
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let groups = GroupStore::new(home.clone()).expect("groups");
        let group = groups.create("storage", "").expect("group");
        let contexts = ContextStore::new(home).expect("contexts");
        contexts
            .sync(
                &group.group_id,
                &[
                    op(json!({"op":"coordination.brief.update", "objective":"original"})),
                    op(json!({"op":"task.create", "title":"original"})),
                    op(json!({"op":"agent_state.update", "actor_id":"lead", "focus":"original"})),
                ],
                None,
                "user",
                false,
            )
            .expect("seed context");
        let path = groups
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("context")
            .join(relative);
        let malformed = b"[interrupted document";
        std::fs::write(&path, malformed).expect("corrupt isolated fixture");
        let rejected_read = contexts.load(&group.group_id).is_err();
        let rejected_write = contexts
            .sync(&group.group_id, &[op(change)], None, "user", false)
            .is_err();
        let preserved = std::fs::read(&path).expect("source remains") == malformed;
        if !(rejected_read && rejected_write && preserved) {
            failures.push(format!("{relative}: read_error={rejected_read}, write_error={rejected_write}, preserved={preserved}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn malformed_context_shapes_and_identity_metadata_are_not_discarded() {
    for (relative, text) in [
        ("context.yaml", "[]"),
        ("context.yaml", "coordination: []"),
        ("context.yaml", "meta: null"),
        ("tasks/T001.yaml", "id: T002\ntitle: mismatched"),
        ("agents.yaml", "agent_states: {}"),
        ("agents.yaml", "agent_states: [null]"),
        ("agents.yaml", "agent_states: []\nrecovery_times: []"),
        (
            "agents.yaml",
            "agent_states: []\nrecovery_times: {unknown: {}}",
        ),
        (
            "agents.yaml",
            "agent_states: [{actor_id: peer}, {actor_id: peer}]",
        ),
        ("version_state.json", "{}"),
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let groups = GroupStore::new(home.clone()).expect("groups");
        let group = groups.create("structural corruption", "").expect("group");
        let path = groups
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("context")
            .join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("parent directory");
        std::fs::write(&path, text).expect("fixture");
        let contexts = ContextStore::new(home).expect("contexts");
        assert!(
            contexts.load(&group.group_id).is_err(),
            "{relative}: {text}"
        );
        assert!(
            contexts
                .sync(
                    &group.group_id,
                    &[op(json!({"op":"task.create","title":"replacement"}))],
                    None,
                    "user",
                    false
                )
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(path).expect("preserved"), text);
    }
}

#[test]
fn task_numbers_survive_deletion_reload_and_rejected_or_dry_run_batches() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("task identity", "").expect("group");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let create = |title: &str| op(json!({"op":"task.create", "title":title}));
    contexts
        .sync(&group.group_id, &[create("parent")], None, "user", false)
        .expect("parent");
    contexts
        .sync(
            &group.group_id,
            &[op(
                json!({"op":"task.create", "title":"child", "parent_id":"T001"}),
            )],
            None,
            "user",
            false,
        )
        .expect("child");
    contexts
        .sync(
            &group.group_id,
            &[op(json!({"op":"task.delete", "task_id":"T001"}))],
            None,
            "user",
            false,
        )
        .expect("delete subtree");
    assert!(
        contexts
            .load(&group.group_id)
            .expect("deleted")
            .tasks
            .is_empty()
    );
    let contexts = ContextStore::new(home).expect("reload store");
    let before = contexts.load(&group.group_id).expect("reloaded");
    contexts
        .sync(&group.group_id, &[create("dry")], None, "user", true)
        .expect("dry run");
    assert_eq!(contexts.load(&group.group_id).expect("dry state"), before);
    assert!(
        contexts
            .sync(
                &group.group_id,
                &[create("discarded"), op(json!({"op":"unknown"}))],
                None,
                "user",
                false,
            )
            .is_err()
    );
    assert_eq!(
        contexts.load(&group.group_id).expect("rejected state"),
        before
    );
    let result = contexts
        .sync(
            &group.group_id,
            &[create("replacement")],
            None,
            "user",
            false,
        )
        .expect("replacement");
    assert_eq!(result.context.tasks[0]["id"], "T003");
    assert!(
        contexts
            .sync(
                &group.group_id,
                &[op(
                    json!({"op":"task.update", "task_id":"T001", "notes":"late"})
                )],
                None,
                "user",
                false,
            )
            .is_err()
    );
    assert!(!contexts.load(&group.group_id).expect("unchanged").tasks[0].contains_key("notes"));
}

#[test]
fn existing_task_numbers_seed_the_durable_sequence_before_last_task_deletion() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("existing tasks", "").expect("group");
    let directory = groups
        .group_dir(&group.group_id)
        .expect("directory")
        .join("context");
    std::fs::create_dir_all(directory.join("tasks")).expect("tasks");
    cccc_core::fs::write_yaml(
        &directory.join("tasks/T042.yaml"),
        &json!({"id":"T042", "title":"existing", "status":"planned"}),
    )
    .expect("existing task");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    contexts
        .sync(
            &group.group_id,
            &[op(json!({"op":"task.delete", "task_id":"T042"}))],
            None,
            "user",
            false,
        )
        .expect("delete existing task");
    let result = ContextStore::new(home)
        .expect("reloaded store")
        .sync(
            &group.group_id,
            &[op(json!({"op":"task.create", "title":"after deletion"}))],
            None,
            "user",
            false,
        )
        .expect("new task");
    assert_eq!(result.context.tasks[0]["id"], "T043");
}

#[test]
fn accepted_create_delete_batch_still_retires_its_task_number() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .create("batch identity", "")
        .expect("group");
    ContextStore::new(home.clone())
        .expect("contexts")
        .sync(
            &group.group_id,
            &[
                op(json!({"op":"task.create", "title":"temporary"})),
                op(json!({"op":"task.delete", "task_id":"T001"})),
            ],
            None,
            "user",
            false,
        )
        .expect("accepted batch");
    let contexts = ContextStore::new(home).expect("reloaded store");
    assert!(
        contexts
            .load_overview(&group.group_id)
            .expect("overview")
            .tasks
            .is_empty()
    );
    let result = contexts
        .sync(
            &group.group_id,
            &[op(json!({"op":"task.create", "title":"replacement"}))],
            None,
            "user",
            false,
        )
        .expect("replacement");
    assert_eq!(result.context.tasks[0]["id"], "T002");
}

/// One batch creates a whole tree under the caller's own ids, and a retry of
/// the same batch returns the tasks it created instead of a second tree.
#[test]
fn a_retried_tree_batch_returns_the_tasks_it_created() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .create("client ids", "")
        .expect("group");
    let contexts = ContextStore::new(home).expect("contexts");
    let sync = |by: &str, ops: Vec<Value>| {
        contexts.sync(
            &group.group_id,
            &ops.into_iter().map(op).collect::<Vec<_>>(),
            None,
            by,
            false,
        )
    };
    let tree = || {
        vec![
            json!({"op":"task.create","title":"ship the release","client_request_id":"release"}),
            json!({"op":"task.create","title":"build","client_request_id":"build",
                "parent_ref":"release"}),
            json!({"op":"task.create","title":"publish","client_request_id":"publish",
                "parent_ref":"release","blocked_by_refs":["build"]}),
        ]
    };
    let task_ids = |changes: &[Value]| {
        changes
            .iter()
            .map(|change| change["task_id"].clone())
            .collect::<Vec<_>>()
    };

    let first = sync("lead", tree()).expect("tree");
    assert_eq!(
        task_ids(&first.changes),
        [json!("T001"), json!("T002"), json!("T003")]
    );
    let tasks = &first.context.tasks;
    assert_eq!(tasks[1]["parent_id"], "T001");
    assert_eq!(tasks[2]["parent_id"], "T001");
    assert_eq!(tasks[2]["blocked_by"], json!(["T002"]));
    assert_eq!(tasks[2]["client_request_id"], "publish");
    assert!(tasks[2].get("parent_ref").is_none() && tasks[2].get("blocked_by_refs").is_none());

    let retry = sync("lead", tree()).expect("retry");
    assert_eq!(retry.context.tasks.len(), 3, "the retry creates nothing");
    assert_eq!(task_ids(&retry.changes), task_ids(&first.changes));
    assert!(retry.changes.iter().all(|c| c["replayed"] == true));

    // The ids are each caller's own: another caller gets its own task, and
    // cannot hang work under the first caller's tasks by their ids.
    let other = sync(
        "peer1",
        vec![json!({"op":"task.create","title":"ship the release","client_request_id":"release"})],
    )
    .expect("another caller");
    assert_eq!(other.changes[0]["task_id"], "T004");
    assert!(other.changes[0].get("replayed").is_none());
    let foreign = sync(
        "peer1",
        vec![json!({"op":"task.create","title":"test","parent_ref":"build"})],
    )
    .expect_err("not peer1's id");
    assert!(
        foreign
            .to_string()
            .contains("task ref build names no task created by peer1"),
        "{foreign}"
    );
    let both = sync(
        "lead",
        vec![json!({"op":"task.create","title":"x","parent_id":"T001","parent_ref":"release"})],
    )
    .expect_err("one parent");
    assert!(
        both.to_string().contains("parent_id or parent_ref"),
        "{both}"
    );
    assert_eq!(
        contexts.load(&group.group_id).expect("context").tasks.len(),
        4,
        "rejected batches write nothing"
    );

    // A deleted task no longer holds its id.
    sync("lead", vec![json!({"op":"task.delete","task_id":"T003"})]).expect("delete");
    let again = sync(
        "lead",
        vec![
            json!({"op":"task.create","title":"publish","client_request_id":"publish",
                "parent_ref":"release"}),
        ],
    )
    .expect("recreate");
    assert_eq!(again.changes[0]["task_id"], "T005");
    assert!(again.changes[0].get("replayed").is_none());
}

#[test]
fn newer_context_versions_are_refused_without_overwriting_files() {
    for (relative, text, expected_version) in [
        (
            "context/context.yaml",
            "v: 4\ncoordination: {}\nmeta: {}\n",
            "found version 4",
        ),
        (
            "context/version_state.json",
            r#"{"v": 4, "global_rev": 1}"#,
            "found version 4",
        ),
        (
            "context/version_state.json",
            r#"{"v": 5, "future_only": true}"#,
            "found version 5",
        ),
        (
            "state/context.json",
            r#"{"v": 4, "revision": 1, "updated_at": "2026-01-01T00:00:00Z"}"#,
            "found version 4",
        ),
        (
            "state/context.json",
            r#"{"v": 300, "future_schema": true}"#,
            "found version 300",
        ),
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let groups = GroupStore::new(home.clone()).expect("groups");
        let group = groups.create("newer context version", "").expect("group");
        let path = groups
            .group_dir(&group.group_id)
            .expect("group dir")
            .join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
        std::fs::write(&path, text).expect("write fixture");
        let contexts = ContextStore::new(home).expect("contexts");

        let load_err = contexts
            .load(&group.group_id)
            .expect_err("newer context version must fail load");
        assert_eq!(
            load_err.kind(),
            std::io::ErrorKind::InvalidData,
            "{relative}"
        );
        let msg = load_err.to_string();
        assert!(msg.contains(expected_version), "{relative}: {msg}");
        assert!(
            msg.contains("highest supported version is 3"),
            "{relative}: {msg}"
        );

        let overview_err = contexts
            .load_overview(&group.group_id)
            .expect_err("newer context version must fail load_overview");
        assert_eq!(
            overview_err.kind(),
            std::io::ErrorKind::InvalidData,
            "{relative}"
        );

        let sync_err = contexts
            .sync(
                &group.group_id,
                &[op(
                    json!({"op":"coordination.brief.update","objective":"replacement"}),
                )],
                None,
                "user",
                false,
            )
            .expect_err("newer context version must fail sync");
        assert_eq!(
            sync_err.kind(),
            std::io::ErrorKind::InvalidData,
            "{relative}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("preserved"),
            text,
            "{relative}"
        );
    }
}

#[test]
fn current_and_older_context_versions_still_load_and_migrate() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups
        .create("supported context versions", "")
        .expect("group");
    let group_dir = groups.group_dir(&group.group_id).expect("group dir");
    let contexts = ContextStore::new(home).expect("contexts");

    std::fs::write(
        group_dir.join("context/context.yaml"),
        "v: 3\ncoordination:\n  brief:\n    objective: keep\nmeta: {}\n",
    )
    .expect("context.yaml v3");
    std::fs::write(
        group_dir.join("context/version_state.json"),
        r#"{"v": 3, "global_rev": 2, "context_rev": 1}"#,
    )
    .expect("version_state.json v3");
    let loaded = contexts.load(&group.group_id).expect("v3 loads");
    assert_eq!(loaded.v, 3);
    assert_eq!(loaded.revision, 2);
    assert_eq!(loaded.coordination["brief"]["objective"], "keep");

    // Legacy state/context.json with an older version (v: 2) still migrates.
    let legacy_group = groups.create("legacy v2", "").expect("legacy group");
    let legacy_dir = groups
        .group_dir(&legacy_group.group_id)
        .expect("legacy dir");
    std::fs::write(
        legacy_dir.join("state/context.json"),
        serde_json::to_vec(&ContextDoc {
            v: 2,
            revision: 1,
            updated_at: "2026-01-01T00:00:00Z".into(),
            coordination: serde_json::from_value(json!({"brief":{"objective":"legacy"}}))
                .expect("coord"),
            ..ContextDoc::default()
        })
        .expect("serialize legacy"),
    )
    .expect("write legacy");
    let migrated = contexts
        .load(&legacy_group.group_id)
        .expect("v2 legacy migrates");
    assert_eq!(migrated.coordination["brief"]["objective"], "legacy");
}
