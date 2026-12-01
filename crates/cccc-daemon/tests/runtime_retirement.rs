#![cfg(unix)]

use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, DaemonResponse, GroupState, RuntimeMode};
use cccc_core::{
    GroupDoc, GroupStore, HomeLayout, actors, group_copy, ledger, profiles::ProfileStore,
};
use serde_json::{Value, json};

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("request arguments").clone(),
        },
    )
}

fn ok(response: DaemonResponse) -> Value {
    assert!(response.ok, "{:?}", response.error);
    Value::Object(response.result)
}

fn retired(response: DaemonResponse) {
    assert!(!response.ok);
    assert_eq!(
        response.error.expect("retired runtime error").code,
        "runtime_retired"
    );
}

fn saved_group(store: &GroupStore, root: &std::path::Path, enabled: bool) -> GroupDoc {
    let group = store.create("Legacy group", "").expect("group");
    let mut group = cccc_core::group_scope::attach(
        store,
        &group.group_id,
        cccc_core::scope::detect(root).expect("scope"),
    )
    .expect("attach");
    group.state = GroupState::Stopped;
    group.running = false;
    let mut actor = Actor::new("old");
    actor.runtime = ActorRuntime::Cursor;
    actor.runtime_mode = RuntimeMode::Acp;
    actor.enabled = enabled;
    actor.command = vec!["fixture-must-not-launch".into()];
    actors::add(&mut group, actor).expect("legacy actor");
    store.save(&group).expect("legacy group");
    store
        .load(&group.group_id)
        .expect("legacy group is readable")
}

fn seed_profile(home: &HomeLayout) {
    home.initialize().expect("home");
    cccc_core::fs::write_json(
        &home.root().join("state/actor_profiles/profiles.json"),
        &json!({"profiles":{
            "old":{
                "id":"old","scope":"global","owner_id":"","name":"Old Cursor",
                "runtime":"cursor","runtime_mode":"acp","command":["old-agent"],"revision":1
            },
            "other":{
                "id":"other","scope":"global","owner_id":"","name":"Unlinked Cursor",
                "runtime":"cursor","runtime_mode":"acp","revision":1
            }
        }}),
    )
    .expect("legacy profile");
}

#[test]
fn legacy_foreman_remains_readable_and_pending_while_group_starts_its_peer() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = saved_group(&store, temp.path(), true);
    let mut peer = Actor::new("peer");
    peer.runtime = ActorRuntime::Custom;
    peer.command = vec!["/bin/sleep".into(), "30".into()];
    actors::add(&mut group, peer).expect("peer");
    store.save(&group).expect("save peer");
    let group = store.load(&group.group_id).expect("saved baseline");
    let id = &group.group_id;

    let listed = |index| {
        ok(call(
            &home,
            "actor_list",
            json!({"group_id":id,"by":"user"}),
        ))["actors"][index]
            .clone()
    };
    let old = listed(0usize);
    assert_eq!(old["runtime"], "cursor");
    assert_eq!(old["runtime_mode"], "acp");
    assert_eq!(old["runtime_retired"], true);
    assert_eq!(old["running"], false);
    let args = json!({"group_id":id,"actor_id":"old","by":"user"});
    let path = store.ledger_path(id).expect("ledger");
    let before = std::fs::read(&path).expect("ledger before");
    for op in ["actor_start", "actor_restart", "actor_new_session"] {
        retired(call(&home, op, args.clone()));
    }
    assert_eq!(std::fs::read(&path).expect("ledger after"), before);
    assert_eq!(store.load(id).expect("group after refusal"), group);

    let sent = ok(call(
        &home,
        "send",
        json!({"group_id":id,"by":"user","to":["@foreman"],"message_mode":"send","text":"Keep this work"}),
    ));
    let event_id = &sent["event"]["id"];
    assert_eq!(store.load(id).expect("group after Send"), group);
    retired(call(
        &home,
        "message_deliver",
        json!({"group_id":id,"by":"user","source_event_id":event_id,"actor_ids":["old"]}),
    ));
    let started = ok(call(
        &home,
        "group_start",
        json!({"group_id":id,"by":"user"}),
    ));
    let peer_running = listed(1usize)["running"].clone();
    let old_running = listed(0usize)["running"].clone();
    ok(call(
        &home,
        "group_stop",
        json!({"group_id":id,"by":"user"}),
    ));
    assert_eq!(started["skipped_retired_actor_ids"], json!(["old"]));
    assert_eq!(peer_running, true);
    assert_eq!(old_running, false);
    assert!(
        ledger::read_all(&path)
            .expect("events")
            .iter()
            .all(|event| {
                event.kind != "runtime.delivery" || event.data["source_event_id"] != *event_id
            })
    );

    let (archive, _, _) = group_copy::export(&store, id).expect("archive");
    let copy = group_copy::import(&store, &archive, "", "Copy").expect("import");
    let copied = store.load(&copy.group_id).expect("copied group");
    assert!(!copied.running);
    assert_eq!(copied.actors[0].runtime, ActorRuntime::Cursor);
    assert_eq!(copied.actors[0].runtime_mode, RuntimeMode::Acp);
    assert_eq!(copied.actors[0].command, ["fixture-must-not-launch"]);
}

#[test]
fn retirement_refuses_new_choices_but_allows_editing_and_switching_the_saved_member() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    seed_profile(&home);
    let group = saved_group(&store, temp.path(), false);
    let id = &group.group_id;
    assert_eq!(
        ProfileStore::new(home.clone())
            .expect("profiles")
            .get("old")
            .expect("read")
            .expect("profile")["runtime"],
        "cursor"
    );
    for args in [
        json!({"group_id":id,"by":"user","actor_id":"new","runtime":"cursor"}),
        json!({"group_id":id,"by":"user","actor":{"id":"new","runtime":"cursor"}}),
        json!({"group_id":id,"by":"user","actor_id":"new","profile_id":"old"}),
    ] {
        retired(call(&home, "actor_add", args));
    }
    retired(call(
        &home,
        "actor_profile_upsert",
        json!({"by":"user","is_admin":true,"profile":{"id":"new","runtime":"cursor"}}),
    ));
    retired(call(
        &home,
        "actor_update",
        json!({"group_id":id,"actor_id":"old","by":"user","patch":{"enabled":true}}),
    ));
    ok(call(
        &home,
        "actor_update",
        json!({"group_id":id,"actor_id":"old","by":"user","patch":{"runtime":"cursor","title":"Old member"}}),
    ));
    let edited = store.load(id).expect("edited");
    let actor = &edited.actors[0];
    let base = json!({
        "group_id":id,"actor_id":"old","by":"user","is_admin":true,
        "expected_actor_generation":actors::generation_identity(actor),
        "expected_actor_updated_at":actor.updated_at,
    });
    let switch = |target: Value| {
        let mut args = base.clone();
        args["target"] = target;
        call(&home, "actor_runtime_switch", args)
    };
    retired(switch(
        json!({"kind":"managed","start":false,"profile_id":"old","expected_profile_revision":1}),
    ));
    ok(switch(
        json!({"kind":"managed","start":false,"patch":{"runtime":"custom"}}),
    ));
    let switched = store.load(id).expect("switched");
    assert_eq!(switched.actors[0].runtime, ActorRuntime::Custom);
    assert!(switched.actors[0].command.is_empty());
    assert_eq!(
        actors::generation_identity(&switched.actors[0]),
        actors::generation_identity(&group.actors[0]),
    );
}

#[test]
fn old_linked_profile_and_voice_settings_are_readable_but_cannot_launch() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    seed_profile(&home);
    let mut group = saved_group(&store, temp.path(), true);
    let actor = &mut group.actors[0];
    actor.runtime = ActorRuntime::Codex; // Last applied before someone edited the shared Profile.
    actor.runtime_mode = RuntimeMode::Default;
    actor.profile_id = "old".into();
    store.save(&group).expect("legacy link");
    let legacy = home.root().join("profiles.json");
    std::fs::rename(
        home.root().join("state/actor_profiles/profiles.json"),
        &legacy,
    )
    .expect("unmigrated profiles location");
    retired(call(
        &home,
        "actor_start",
        json!({"group_id":group.group_id,"actor_id":"old","by":"user"}),
    ));
    assert!(legacy.is_file());
    assert!(
        !home
            .root()
            .join("state/actor_profiles/profiles.json")
            .exists()
    );
    let listing = ok(call(
        &home,
        "actor_list",
        json!({"group_id":group.group_id,"by":"user"}),
    ));
    assert_eq!(listing["actors"][0]["runtime_retired"], true);
    ok(call(
        &home,
        "actor_update",
        json!({"group_id":group.group_id,"actor_id":"old","by":"user","profile_id":"old","patch":{"profile_scope":"global","profile_owner":""}}),
    ));
    let detached = ok(call(
        &home,
        "actor_update",
        json!({"group_id":group.group_id,"actor_id":"old","by":"user","profile_action":"convert_to_custom","patch":{}}),
    ));
    assert_eq!(detached["actor"]["runtime_retired"], true);
    let changed = ok(call(
        &home,
        "actor_update",
        json!({"group_id":group.group_id,"actor_id":"old","by":"user","patch":{"runtime":"grok"}}),
    ));
    assert_eq!(changed["actor"]["runtime"], "grok");
    assert_eq!(changed["actor"]["command"], json!([]));

    cccc_core::settings::update(&home, |settings| {
        settings.voice_secretary.profile_id = "old".into();
        settings.codex_voice.analyst.runtime = ActorRuntime::Cursor;
        settings.codex_voice.analyst.runtime_mode = RuntimeMode::Acp;
        Ok(())
    })
    .expect("old settings");
    let saved = cccc_core::codex_voice_settings::load(&home).expect("old Chet settings");
    assert_eq!(saved.runtime, ActorRuntime::Cursor);
    let error = cccc_core::codex_voice_settings::resolve(&home, &saved, &Default::default())
        .expect_err("Chet refuses the runtime");
    assert!(cccc_contracts::RetiredRuntime::from_io(&error).is_some());
    let secretary = ok(call(
        &home,
        "voice_secretary_settings_get",
        json!({"by":"user"}),
    ));
    assert_eq!(secretary["settings"]["profile_id"], "old");
    assert_eq!(secretary["readiness_code"], "runtime_retired");
    assert_eq!(secretary["ready"], false);
    let profiles = secretary["profiles"].as_array().expect("profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0]["id"], "old");
    assert_eq!(profiles[0]["runtime"], "cursor");
    retired(call(
        &home,
        "voice_secretary_settings_update",
        json!({
            "by":"user","settings":{"runtime":"cursor","runtime_mode":"acp"},
        }),
    ));
    let echoed = ok(call(
        &home,
        "voice_secretary_settings_update",
        json!({
            "by":"user","settings":secretary["settings"],
        }),
    ));
    assert_eq!(echoed["readiness_code"], "runtime_retired");
}

#[test]
fn a_retained_cursor_process_is_visible_and_can_be_stopped() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = saved_group(&store, temp.path(), true);
    let actor = &mut group.actors[0];
    actor.runtime = ActorRuntime::Custom;
    actor.runtime_mode = RuntimeMode::Default;
    actor.normalize_runtime_constraints();
    let submit = actor.submit;
    store.save(&group).expect("next launch settings");
    let id = &group.group_id;
    cccc_runtime::start_actor_with_history(
        cccc_runtime::LaunchSpec {
            group_id: id.clone(),
            actor_id: "old".into(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: vec!["/bin/sleep".into(), "30".into()],
            cwd: temp.path().into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        },
        cccc_runtime::HistoryConfig {
            path: temp.path().join("retained.pty"),
            max_bytes: 65_536,
            hot_bytes: 8192,
            persist: false,
        },
        cccc_runtime::ActorLaunch {
            runtime: ActorRuntime::Cursor,
            submit,
        },
    )
    .expect("simulated retained Cursor PTY");
    let args = json!({"group_id":id,"actor_id":"old","by":"user"});
    let before = call(&home, "actor_list", json!({"group_id":id,"by":"user"}));
    let refused = call(&home, "actor_start", args.clone());
    let stopped = call(&home, "actor_stop", args);
    ok(stopped);
    retired(refused);
    let old = &ok(before)["actors"][0];
    assert_eq!(old["runtime"], "custom");
    assert_eq!(old["runtime_retired"], true);
    assert_eq!(old["running"], true);
    let after = ok(call(
        &home,
        "actor_list",
        json!({"group_id":id,"by":"user"}),
    ));
    assert_eq!(after["actors"][0]["running"], false);
    assert!(after["actors"][0].get("runtime_retired").is_none());
}
