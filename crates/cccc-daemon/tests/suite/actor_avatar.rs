use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::{GroupStore, HomeLayout, blobs};
use serde_json::{Map, Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really pixels";

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group: String,
    scope: std::path::PathBuf,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let created = ok(&home, "group_create", json!({"title":"Avatars"}));
    let group = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let scope = temp.path().join("project");
    std::fs::create_dir_all(&scope).expect("scope");
    ok(
        &home,
        "attach",
        json!({"group_id":group,"path":scope,"by":"user"}),
    );
    for (id, title) in [("lead", "Lead"), ("cobalt", "Cobalt")] {
        ok(
            &home,
            "actor_add",
            json!({"group_id":group,"actor_id":id,"title":title,"runtime":"codex","by":"user"}),
        );
    }
    Fixture {
        _temp: temp,
        home,
        group,
        scope,
    }
}

fn actor(f: &Fixture, id: &str) -> cccc_contracts::Actor {
    GroupStore::new(f.home.clone())
        .expect("store")
        .load(&f.group)
        .expect("group")
        .actors
        .into_iter()
        .find(|actor| actor.id == id)
        .expect("actor")
}

#[test]
fn a_member_sets_its_own_badge_and_the_missing_parts_come_from_it() {
    let f = fixture();
    let ping = ok(&f.home, "ping", json!({}));
    assert_eq!(ping.result["capabilities"]["actor_avatar_update"], true);

    let set = ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge"}),
    );
    assert_eq!(set.result["actor"]["avatar_badge"]["text"], "Co");
    assert_eq!(
        set.result["actor"]["avatar_badge"]["color"],
        cccc_core::avatar::default_color("cobalt")
    );
    assert_eq!(set.result["event"]["kind"], "actor.update");
    assert_eq!(set.result["event"]["by"], "cobalt");

    let chosen = ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge","initials":"Co","color":"teal"}),
    );
    assert_eq!(
        chosen.result["actor"]["avatar_badge"],
        json!({"text":"Co","color":"teal"})
    );
}

#[test]
fn members_cannot_change_another_members_avatar_and_the_user_can() {
    let f = fixture();
    // The foreman is no exception.
    let denied = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"lead","mode":"default"}),
    );
    assert_eq!(code(&denied), Some("permission_denied"));
    let unknown = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"ghost","mode":"default"}),
    );
    assert_eq!(code(&unknown), Some("permission_denied"));
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"user","mode":"badge","initials":"铁"}),
    );
    assert_eq!(actor(&f, "cobalt").avatar_badge.expect("badge").text, "铁");
}

#[test]
fn bad_badges_are_refused() {
    let f = fixture();
    for (initials, color) in [("Fee", "teal"), ("F e", "teal"), ("Fe", "#ff0000")] {
        let refused = call(
            &f.home,
            "actor_avatar_update",
            json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge","initials":initials,"color":color}),
        );
        assert_eq!(code(&refused), Some("invalid_args"), "{initials} {color}");
    }
    let typed = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge","initials":42}),
    );
    assert_eq!(code(&typed), Some("invalid_args"));
    let mode = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"emoji"}),
    );
    assert_eq!(code(&mode), Some("invalid_args"));
    assert!(actor(&f, "cobalt").avatar_badge.is_none());
}

#[test]
fn a_member_uses_an_image_from_its_workspace_and_only_from_there() {
    let f = fixture();
    std::fs::write(f.scope.join("cobalt.png"), PNG).expect("image");
    std::fs::write(f.scope.join("cobalt.svg"), b"<svg/>").expect("svg");
    let outside = f._temp.path().join("outside.png");
    std::fs::write(&outside, PNG).expect("outside");

    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge"}),
    );
    let set = ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"image","path":"cobalt.png"}),
    );
    let stored = actor(&f, "cobalt");
    assert!(stored.avatar_badge.is_none(), "an image replaces the badge");
    assert_eq!(
        set.result["actor"]["avatar_asset_path"],
        stored.avatar_asset_path
    );
    assert_eq!(
        std::fs::read(blobs::resolve(&f.home, &f.group, &stored.avatar_asset_path).expect("blob"))
            .expect("read"),
        PNG
    );

    let svg = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"image","path":"cobalt.svg"}),
    );
    assert_eq!(code(&svg), Some("avatar_unsupported_type"));
    let escaped = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"image","path":outside}),
    );
    assert_eq!(code(&escaped), Some("invalid_path"));
    let traversal = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"image","path":"../outside.png"}),
    );
    assert_eq!(code(&traversal), Some("invalid_path"));
    assert_eq!(
        actor(&f, "cobalt").avatar_asset_path,
        stored.avatar_asset_path
    );

    // The user may name any file on this computer.
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"lead","by":"user","mode":"image","path":outside}),
    );
}

#[test]
fn default_clears_both_and_a_save_cannot_set_both() {
    let f = fixture();
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge"}),
    );
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"default"}),
    );
    let reset = actor(&f, "cobalt");
    assert!(reset.avatar_badge.is_none() && reset.avatar_asset_path.is_empty());

    let both = call(
        &f.home,
        "actor_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"user",
               "avatar_asset_path":"state/blobs/x","avatar_badge":{"text":"Co","color":"teal"}}),
    );
    assert!(!both.ok);
    // The older image path of actor_update still replaces a badge.
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge"}),
    );
    ok(
        &f.home,
        "actor_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"user","avatar_asset_path":"state/blobs/x"}),
    );
    assert!(actor(&f, "cobalt").avatar_badge.is_none());
}

#[test]
fn messages_keep_the_badge_their_sender_wore() {
    let f = fixture();
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge","initials":"Co","color":"rose"}),
    );
    let sent = ok(
        &f.home,
        "send",
        json!({"group_id":f.group,"by":"cobalt","to":["user"],"text":"hello","message_mode":"send"}),
    );
    assert_eq!(
        sent.result["event"]["data"]["sender_avatar_badge"],
        json!({"text":"Co","color":"rose"})
    );
    ok(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"default"}),
    );
    let plain = ok(
        &f.home,
        "send",
        json!({"group_id":f.group,"by":"cobalt","to":["user"],"text":"again","message_mode":"send"}),
    );
    assert!(
        plain.result["event"]["data"]
            .get("sender_avatar_badge")
            .is_none()
    );
}

#[test]
fn members_without_a_local_workspace_use_badges_even_when_the_group_has_one() {
    let f = fixture();
    std::fs::write(f.scope.join("pic.png"), PNG).expect("image");
    GroupStore::new(f.home.clone())
        .expect("store")
        .mutate(&f.group, |group| {
            let mut web = cccc_contracts::Actor::new("web");
            web.runtime = cccc_contracts::ActorRuntime::WebModel;
            cccc_core::actors::add(group, web)?;
            let mut paired = cccc_contracts::Actor::new("paired");
            paired.runtime = cccc_contracts::ActorRuntime::Codex;
            paired.external_session_id = format!(
                "{}device-1:codex",
                cccc_contracts::session_node::REMOTE_SOURCE_PREFIX
            );
            cccc_core::actors::add(group, paired)
        })
        .expect("members");
    for id in ["web", "paired"] {
        let image = call(
            &f.home,
            "actor_avatar_update",
            json!({"group_id":f.group,"actor_id":id,"by":id,"mode":"image","path":"pic.png"}),
        );
        assert_eq!(code(&image), Some("missing_workspace"), "{id}");
        let badge = ok(
            &f.home,
            "actor_avatar_update",
            json!({"group_id":f.group,"actor_id":id,"by":id,"mode":"badge","initials":"W"}),
        );
        assert_eq!(badge.result["actor"]["avatar_badge"]["text"], "W", "{id}");
    }
}

#[test]
fn a_change_the_ledger_cannot_record_is_undone() {
    let f = fixture();
    let before = actor(&f, "cobalt");
    let ledger = GroupStore::new(f.home.clone())
        .expect("store")
        .ledger_path(&f.group)
        .expect("ledger path");
    std::fs::remove_file(&ledger).expect("remove ledger");
    std::fs::create_dir(&ledger).expect("replace ledger with directory");
    let failed = call(
        &f.home,
        "actor_avatar_update",
        json!({"group_id":f.group,"actor_id":"cobalt","by":"cobalt","mode":"badge","initials":"Co"}),
    );
    assert!(!failed.ok);
    let after = actor(&f, "cobalt");
    assert!(after.avatar_badge.is_none());
    assert_eq!(after.updated_at, before.updated_at);
}

fn code(response: &DaemonResponse) -> Option<&str> {
    response.error.as_ref().map(|error| error.code.as_str())
}

fn ok(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = call(home, op, args);
    assert!(response.ok, "{op}: {:?}", response.error);
    response
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}
