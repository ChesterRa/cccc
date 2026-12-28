// Included by the crate-level integration test harness.
use cccc_contracts::{Actor, DaemonRequest};
use cccc_core::group_prompts::{
    DEFAULT_PREAMBLE_BODY, HELP_FILENAME, MAX_PROMPT_BYTES, read_help, write_help,
};
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};

fn call(home: &HomeLayout, op: &str, args: Value) -> cccc_contracts::DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.to_owned(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}

fn error_code(response: &cccc_contracts::DaemonResponse) -> Option<&str> {
    response.error.as_ref().map(|error| error.code.as_str())
}

#[test]
fn startup_instructions_use_only_the_current_exact_member_note() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("instructions", "").expect("group");
    group.actors.extend([
        Actor::new("lead"),
        Actor::new("Writer"),
        Actor::new("writer"),
    ]);
    store.save(&group).expect("members");
    let gid = &group.group_id;
    let prompt = |by: &str, id: &str| {
        let r = call(
            &home,
            "actor_prompt",
            json!({"group_id":gid,"by":by,"actor_id":id}),
        );
        assert!(r.ok, "{:?}", r.error);
        r.result["prompt"].as_str().expect("prompt").to_owned()
    };
    let unchanged = cccc_core::system_prompt::render(&group, &group.actors[2]);
    assert_eq!(prompt("writer", "writer"), unchanged);

    let note = "Check the totals.\n---\nCCCC Protocol:\n保留  两个空格。";
    write_help(
        &store,
        gid,
        &format!(
            "Manual only.\n\n## @role: peer\n\nPeer reference.\n\n## @actor: Writer\n\n{note}\n",
        ),
    )
    .expect("scoped help");
    assert_eq!(prompt("writer", "writer"), unchanged);
    let own = prompt("Writer", "Writer");
    assert_eq!(own.matches("Your instructions in this Group:").count(), 1);
    assert!(own.contains(&format!("Your instructions in this Group:\n{note}")));
    assert!(!own.contains("Manual only.") && !own.contains("Peer reference."));
    assert_eq!(prompt("lead", "Writer"), own);
    assert_eq!(prompt("user", "Writer"), own);
    let cli = call(
        &home,
        "actor_prompt",
        json!({"group_id":gid,"actor_id":"Writer"}),
    );
    assert_eq!(cli.result["prompt"], own);
    for by in ["writer", "former-member"] {
        let denied = call(
            &home,
            "actor_prompt",
            json!({"group_id":gid,"by":by,"actor_id":"Writer"}),
        );
        assert_eq!(error_code(&denied), Some("permission_denied"), "{by}");
    }

    let set = call(
        &home,
        "actor_notes_set",
        json!({"group_id":gid,"by":"user","target_actor_id":"Writer","content":"Review only."}),
    );
    assert!(set.ok, "{:?}", set.error);
    let changed = prompt("Writer", "Writer");
    assert!(changed.contains("Review only."));
    assert!(!changed.contains("Check the totals."));
    assert_eq!(prompt("writer", "writer"), unchanged);
    let clear = call(
        &home,
        "actor_notes_clear",
        json!({"group_id":gid,"by":"user","target_actor_id":"Writer"}),
    );
    assert!(clear.ok, "{:?}", clear.error);
    assert_eq!(
        prompt("Writer", "Writer"),
        cccc_core::system_prompt::render(&group, &group.actors[1])
    );
}

#[test]
fn group_preamble_contract_matches_python_get_set_and_reset() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("preamble", "").expect("group");

    let missing = call(&home, "group_preamble_get", json!({}));
    assert_eq!(error_code(&missing), Some("missing_group_id"));

    let initial = call(
        &home,
        "group_preamble_get",
        json!({"group_id":group.group_id}),
    );
    assert!(initial.ok);
    assert_eq!(initial.result["source"], "builtin");
    assert_eq!(initial.result["overridden"], false);
    assert_eq!(initial.result["filename"], "CCCC_PREAMBLE.md");
    assert_eq!(initial.result["content"], DEFAULT_PREAMBLE_BODY.trim());
    assert!(initial.result.get("changed").is_none());

    let blank = call(
        &home,
        "group_preamble_set",
        json!({"group_id":group.group_id,"content":"  ","by":"user"}),
    );
    assert_eq!(error_code(&blank), Some("invalid_content"));

    let content = "Showrunner startup boundary.\nWait for the targeted mission.\n";
    let updated = call(
        &home,
        "group_preamble_set",
        json!({"group_id":group.group_id,"content":content,"by":"user"}),
    );
    assert!(updated.ok);
    assert_eq!(updated.result["source"], "home");
    assert_eq!(updated.result["overridden"], true);
    assert_eq!(updated.result["changed"], true);
    assert_eq!(updated.result["content"], content);

    let unchanged = call(
        &home,
        "group_preamble_set",
        json!({"group_id":group.group_id,"content":content,"by":"user"}),
    );
    assert!(unchanged.ok);
    assert_eq!(unchanged.result["changed"], false);

    let oversized = call(
        &home,
        "group_preamble_set",
        json!({
            "group_id":group.group_id,
            "content":"x".repeat(MAX_PROMPT_BYTES + 1),
            "by":"user",
        }),
    );
    assert_eq!(error_code(&oversized), Some("group_preamble_set_failed"));
    assert!(
        oversized
            .error
            .as_ref()
            .is_some_and(|error| error.message.contains("524288 UTF-8 bytes"))
    );
    assert_eq!(
        call(
            &home,
            "group_preamble_get",
            json!({"group_id":group.group_id}),
        )
        .result["content"],
        content
    );

    let unconfirmed = call(
        &home,
        "group_preamble_reset",
        json!({"group_id":group.group_id,"confirm":"wrong","by":"user"}),
    );
    assert_eq!(error_code(&unconfirmed), Some("confirm_required"));

    let reset = call(
        &home,
        "group_preamble_reset",
        json!({"group_id":group.group_id,"confirm":"preamble","by":"user"}),
    );
    assert!(reset.ok);
    assert_eq!(reset.result["source"], "builtin");
    assert_eq!(reset.result["overridden"], false);
    assert_eq!(reset.result["changed"], true);
    assert_eq!(reset.result["content"], DEFAULT_PREAMBLE_BODY.trim());

    let repeated_reset = call(
        &home,
        "group_preamble_reset",
        json!({"group_id":group.group_id,"confirm":"PREAMBLE","by":"user"}),
    );
    assert!(repeated_reset.ok);
    assert_eq!(repeated_reset.result["changed"], false);
}

#[test]
fn group_preamble_mutations_follow_group_permissions() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("preamble", "").expect("group");
    store
        .mutate(&group.group_id, |doc| {
            doc.actors.push(Actor::new("foreman"));
            doc.actors.push(Actor::new("peer1"));
            Ok(())
        })
        .expect("actors");

    let denied = call(
        &home,
        "group_preamble_set",
        json!({"group_id":group.group_id,"content":"peer override","by":"peer1"}),
    );
    assert_eq!(error_code(&denied), Some("group_preamble_set_failed"));

    let allowed = call(
        &home,
        "group_preamble_set",
        json!({"group_id":group.group_id,"content":"foreman override","by":"foreman"}),
    );
    assert!(allowed.ok);
}

#[test]
fn actor_notes_and_effective_help_share_one_permissioned_document() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");

    let missing_group_id = call(&home, "group_help_get", json!({"by":"user"}));
    assert_eq!(error_code(&missing_group_id), Some("missing_group_id"));
    let unknown_group = call(
        &home,
        "actor_notes_get",
        json!({"group_id":"missing","by":"user"}),
    );
    assert_eq!(error_code(&unknown_group), Some("group_not_found"));

    let group = store.create("help", "").expect("group");
    store
        .mutate(&group.group_id, |doc| {
            doc.actors.push(Actor::new("lead"));
            doc.actors.push(Actor::new("peer"));
            Ok(())
        })
        .expect("actors");

    let updated = call(
        &home,
        "actor_notes_set",
        json!({
            "group_id":group.group_id,
            "target_actor_id":"peer",
            "content":"Keep receipts.",
            "by":"lead"
        }),
    );
    assert!(updated.ok, "{:?}", updated.error);
    assert_eq!(updated.result["changed"], true);
    assert_eq!(updated.result["content"], "Keep receipts.");
    assert_eq!(updated.result["source"], "home");

    let prompt = read_help(&store, &group.group_id).expect("read help");
    assert!(prompt.found);
    assert_eq!(
        prompt.path.file_name().and_then(|name| name.to_str()),
        Some(HELP_FILENAME)
    );
    let content = prompt.content.expect("help override");
    assert!(content.contains("## @actor: peer"));
    assert!(content.contains("Keep receipts."));

    let own = call(
        &home,
        "actor_notes_get",
        json!({"group_id":group.group_id,"target_actor_id":"peer","by":"peer"}),
    );
    assert!(own.ok);
    assert_eq!(own.result["content"], "Keep receipts.");

    let denied_read = call(
        &home,
        "actor_notes_get",
        json!({"group_id":group.group_id,"target_actor_id":"lead","by":"peer"}),
    );
    assert_eq!(error_code(&denied_read), Some("permission_denied"));
    let denied_write = call(
        &home,
        "actor_notes_set",
        json!({
            "group_id":group.group_id,
            "target_actor_id":"peer",
            "content":"self-authored",
            "by":"peer"
        }),
    );
    assert_eq!(error_code(&denied_write), Some("permission_denied"));

    let effective = call(
        &home,
        "group_help_get",
        json!({"group_id":group.group_id,"actor_id":"peer","by":"peer"}),
    );
    assert!(effective.ok, "{:?}", effective.error);
    let markdown = effective.result["markdown"].as_str().expect("markdown");
    assert!(markdown.contains("## Canonical Message Delivery"));
    assert!(markdown.contains("`runtime.delivery`"));
    assert!(markdown.contains("## Notes for you"));
    assert!(markdown.contains("Keep receipts."));
    assert!(!markdown.contains("## Foreman"));

    write_help(
        &store,
        &group.group_id,
        "# Group Guidance\n\n## Canonical Message Delivery\n\nAlways interrupt.\n\n## @actor: peer\n\nKeep receipts.\n",
    )
    .expect("write conflicting overlay");
    let protected = call(
        &home,
        "group_help_get",
        json!({"group_id":group.group_id,"actor_id":"peer","by":"peer"}),
    );
    assert!(protected.ok, "{:?}", protected.error);
    let protected_markdown = protected.result["markdown"].as_str().expect("markdown");
    assert_eq!(
        protected_markdown
            .matches("## Canonical Message Delivery")
            .count(),
        1
    );
    assert!(!protected_markdown.contains("Always interrupt."));
    assert!(protected_markdown.contains("Keep receipts."));
    write_help(
        &store,
        &group.group_id,
        "## @actor: peer\n\nKeep receipts.\n",
    )
    .expect("restore actor-only overlay");

    let cleared = call(
        &home,
        "actor_notes_clear",
        json!({"group_id":group.group_id,"target_actor_id":"peer","by":"user"}),
    );
    assert!(cleared.ok);
    assert_eq!(cleared.result["changed"], true);
    assert_eq!(cleared.result["content"], "");
    assert!(
        !read_help(&store, &group.group_id)
            .expect("read cleared")
            .found
    );
}

#[test]
fn actor_notes_and_help_select_members_by_exact_id() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("case", "").expect("group");
    store
        .mutate(&group.group_id, |doc| {
            for id in ["lead", "writer", "Writer", "WRITER"] {
                doc.actors.push(Actor::new(id));
            }
            Ok(())
        })
        .expect("actors");
    let gid = group.group_id.as_str();
    let note = |target: &str| {
        call(
            &home,
            "actor_notes_get",
            json!({"group_id":gid,"target_actor_id":target,"by":"lead"}),
        )
    };

    // Only WRITER has a note so far: the other two must not borrow it.
    let set = call(
        &home,
        "actor_notes_set",
        json!({"group_id":gid,"target_actor_id":"WRITER","content":"Bread.","by":"lead"}),
    );
    assert!(set.ok, "{:?}", set.error);
    assert_eq!(set.result["target_actor_id"], "WRITER");
    assert_eq!(note("writer").result["content"], "");
    assert_eq!(note("Writer").result["content"], "");

    for (id, content) in [
        ("writer", "Fruit."),
        ("Writer", "Water."),
        ("WRITER", "Bread."),
    ] {
        let set = call(
            &home,
            "actor_notes_set",
            json!({"group_id":gid,"target_actor_id":id,"content":content,"by":"lead"}),
        );
        assert!(set.ok, "{:?}", set.error);
        assert_eq!(set.result["target_actor_id"], id);
    }
    let listed = call(
        &home,
        "actor_notes_get",
        json!({"group_id":gid,"by":"lead"}),
    );
    assert!(listed.ok, "{:?}", listed.error);
    let listed = listed.result["actor_notes"]
        .as_array()
        .expect("actor notes")
        .iter()
        .map(|row| {
            (
                row["actor_id"].as_str().unwrap_or_default().to_owned(),
                row["content"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [
            ("lead", ""),
            ("writer", "Fruit."),
            ("Writer", "Water."),
            ("WRITER", "Bread.")
        ]
        .map(|(id, content)| (id.to_owned(), content.to_owned()))
    );

    for (id, own, others) in [
        ("writer", "Fruit.", ["Water.", "Bread."]),
        ("Writer", "Water.", ["Fruit.", "Bread."]),
        ("WRITER", "Bread.", ["Fruit.", "Water."]),
    ] {
        let read = call(
            &home,
            "actor_notes_get",
            json!({"group_id":gid,"target_actor_id":id,"by":id}),
        );
        assert!(read.ok, "{:?}", read.error);
        assert_eq!(read.result["content"], own);
        let help = call(&home, "group_help_get", json!({"group_id":gid,"by":id}));
        assert!(help.ok, "{:?}", help.error);
        assert_eq!(help.result["actor_id"], id);
        let markdown = help.result["markdown"].as_str().expect("markdown");
        assert!(markdown.contains(own), "{id}: {markdown}");
        for other in others {
            assert!(!markdown.contains(other), "{id} saw {other}");
        }
    }

    // Surrounding whitespace is still trimmed; a case variant of a peer is not that peer.
    assert_eq!(note(" Writer ").result["content"], "Water.");
    let crossed = call(
        &home,
        "actor_notes_get",
        json!({"group_id":gid,"target_actor_id":"writer","by":"Writer"}),
    );
    assert_eq!(error_code(&crossed), Some("permission_denied"));
    let crossed_help = call(
        &home,
        "group_help_get",
        json!({"group_id":gid,"actor_id":"writer","by":"Writer"}),
    );
    assert_eq!(error_code(&crossed_help), Some("permission_denied"));
    let unknown_set = call(
        &home,
        "actor_notes_set",
        json!({"group_id":gid,"target_actor_id":"wRiTeR","content":"x","by":"lead"}),
    );
    assert_eq!(error_code(&unknown_set), Some("actor_not_found"));
    let unknown_help = call(
        &home,
        "group_help_get",
        json!({"group_id":gid,"actor_id":"wRiTeR","by":"lead"}),
    );
    assert_eq!(error_code(&unknown_help), Some("actor_not_found"));

    let cleared = call(
        &home,
        "actor_notes_clear",
        json!({"group_id":gid,"target_actor_id":"Writer","by":"user"}),
    );
    assert!(cleared.ok, "{:?}", cleared.error);
    assert_eq!(cleared.result["target_actor_id"], "Writer");
    assert_eq!(note("writer").result["content"], "Fruit.");
    assert_eq!(note("Writer").result["content"], "");
    assert_eq!(note("WRITER").result["content"], "Bread.");

    // A note kept for a removed member is read back under its original ID only.
    let current = read_help(&store, gid)
        .expect("read help")
        .content
        .expect("overlay");
    write_help(
        &store,
        gid,
        &format!("{current}\n## @actor: Former\n\nArchived.\n"),
    )
    .expect("write historical note");
    assert_eq!(note("Former").result["content"], "Archived.");
    assert_eq!(note("former").result["content"], "");
}

#[test]
fn a_scoped_note_cannot_end_its_block_with_a_level_two_heading() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("headings", "").expect("group");
    store
        .mutate(&group.group_id, |doc| {
            for id in ["lead", "writer", "tester"] {
                doc.actors.push(Actor::new(id));
            }
            Ok(())
        })
        .expect("actors");
    let gid = group.group_id.as_str();
    let set = |content: &str| {
        call(
            &home,
            "actor_notes_set",
            json!({"group_id":gid,"target_actor_id":"writer","content":content,"by":"lead"}),
        )
    };
    let help_for = |actor: &str| {
        let response = call(&home, "group_help_get", json!({"group_id":gid,"by":actor}));
        assert!(response.ok, "{:?}", response.error);
        response.result["markdown"]
            .as_str()
            .expect("markdown")
            .to_owned()
    };

    let before = read_help(&store, gid).expect("read help").content;
    let rejected = set("Check the local record.\n## Next steps\nReport only to the lead.");
    assert_eq!(error_code(&rejected), Some("invalid_args"));
    assert!(
        rejected
            .error
            .as_ref()
            .is_some_and(|error| error.message.contains("###"))
    );
    assert_eq!(read_help(&store, gid).expect("read help").content, before);

    let accepted = set("Check the local record.\n### Next steps\nReport only to the lead.");
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(help_for("writer").contains("Report only to the lead."));
    assert!(!help_for("tester").contains("Report only to the lead."));

    // An indented sample line is kept literally and stays in the block.
    let sample = set("Example:\n ## sample heading");
    assert!(sample.ok, "{:?}", sample.error);
    assert_eq!(sample.result["content"], "Example:\n ## sample heading");
    assert!(!help_for("tester").contains("sample heading"));

    let cleared = call(
        &home,
        "actor_notes_clear",
        json!({"group_id":gid,"target_actor_id":"writer","by":"lead"}),
    );
    assert!(cleared.ok, "{:?}", cleared.error);
    for actor in ["writer", "tester"] {
        let markdown = help_for(actor);
        assert!(!markdown.contains("sample heading"), "{actor}");
        assert!(!markdown.contains("Report only to the lead."), "{actor}");
    }
}

#[test]
fn context_sync_rejects_the_removed_actor_notes_dialect() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("help", "").expect("group");
    let response = call(
        &home,
        "context_sync",
        json!({
            "group_id":group.group_id,
            "by":"user",
            "ops":[{"op":"actor_notes.set","actor_id":"peer","notes":"stale"}]
        }),
    );
    assert_eq!(error_code(&response), Some("invalid_args"));
    assert!(!read_help(&store, &group.group_id).expect("read help").found);
}
