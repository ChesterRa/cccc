use super::*;
use crate::dispatch::dispatch;
use cccc_contracts::ActorRuntime;
use cccc_core::local_sessions::{self, NativeHost};
use cccc_runtime::group_terminal;
use std::cell::Cell;

const SOURCE: &str = "codex:terminal";

// Interleave a change after the PTY has sampled the screen, without sleeps.
type Hook = fn(&HomeLayout);
thread_local! {
    static AFTER_SAMPLE: Cell<Option<Hook>> = const { Cell::new(None) };
}

pub(super) fn after_sample(home: &HomeLayout) {
    if let Some(change) = AFTER_SAMPLE.take() {
        change(home);
    }
}

fn request(op: &str, args: Value) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("arguments").clone(),
    }
}

struct Terminal {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group: String,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = group_terminal::stop(&self.group, "fixture");
    }
}

fn invited_member() -> (Terminal, DaemonRequest) {
    let temp = tempfile::tempdir().expect("workspace");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let source = serde_json::from_value(json!({
        "source_id":SOURCE,"runtime":"codex","native_session_id":"terminal",
        "host":NativeHost::capture(std::process::id()).expect("host"),
        "cwd":temp.path(),"title":"fixture","revision":"original","codex_can_receive":true
    }))
    .expect("native record");
    let source = local_sessions::write(&home, source).expect("register");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("terminal", "").expect("group");
    let mut actor = Actor::new("member");
    actor.runtime = ActorRuntime::Codex;
    actor.external_session_id = SOURCE.into();
    let actor = cccc_core::actors::add(&mut group, actor).expect("add member");
    store.save(&group).expect("save");
    let group = group.group_id;
    let launch = serde_json::from_value(json!({
        "command":["/bin/cat"],"cwd":temp.path(),"size":[80,24],"environment":[]
    }))
    .expect("isolated PTY");
    group_terminal::start_prepared(&group, "fixture".into(), temp.path().into(), launch)
        .expect("start PTY");
    let terminal = Terminal {
        _temp: temp,
        home,
        group,
    };
    let invitation = request(
        "group_terminal_invite",
        json!({
            "by":"user","group_id":terminal.group,"generation":"fixture",
            "invitee":{"kind":"member","actor_id":actor.id}
        }),
    );
    invite(&terminal.home, &invitation).expect("invite");
    let read = request(
        "group_terminal_agent",
        json!({
            "group_id":terminal.group,"by":actor.id,"action":"read",
            "_cccc_native_binding":LocalSessionBinding {
                group_id: terminal.group.clone(),
                actor_id: actor.id.clone(),
                actor_generation: generation_identity(&actor),
                source_id: source.source_id,
                session_revision: source.revision,
            }
        }),
    );
    (terminal, read)
}

#[test]
fn group_stop_revokes_only_the_invitation_of_a_member_it_stops() {
    let (terminal, _) = invited_member();
    let store = GroupStore::new(terminal.home.clone()).expect("store");
    let mut group = store.load(&terminal.group).expect("group");
    let stop = request("group_stop", json!({"group_id":terminal.group,"by":"user"}));

    // An external member's process is outside the Group's lifecycle.
    assert!(dispatch(&terminal.home, &stop).ok);
    let invited = group_terminal::current_agent(&terminal.group).expect("still invited");

    // Install a managed member with the same id. No poll or housekeeping
    // should be needed to invalidate an invitation held by the PTY.
    group.actors[0].external_session_id.clear();
    store.save(&group).expect("managed member");
    assert_eq!(
        group_terminal::current_agent(&terminal.group),
        Some(invited)
    );
    assert!(dispatch(&terminal.home, &stop).ok);
    assert!(group_terminal::current_agent(&terminal.group).is_none());
}

#[test]
fn removing_a_source_ends_its_invitation_and_discards_an_in_flight_read() {
    let (terminal, read) = invited_member();
    assert!(dispatch(&terminal.home, &read).ok);
    AFTER_SAMPLE.set(Some(|home| {
        let remove = request(
            "local_session_control",
            json!({
                "source_id":SOURCE,"action":"remove","expected_revision":"0","by":"user"
            }),
        );
        assert_eq!(dispatch(home, &remove).result["status"], "removed");
    }));
    let response = dispatch(&terminal.home, &read);
    assert_eq!(response.error.expect("read refused").code, "not_invited");
    assert!(response.result.is_empty());
    // A status poll would refresh the invitation and mask a missed revoke.
    assert!(group_terminal::current_agent(&terminal.group).is_none());
}

#[test]
fn source_block_during_a_stale_write_refresh_keeps_only_the_receipt() {
    let (terminal, mut write) = invited_member();
    write.args.insert("action".into(), json!("run"));
    write.args.insert("command".into(), json!("true"));
    write.args.insert("request_id".into(), json!("first"));
    let first = dispatch(&terminal.home, &write);
    assert!(first.result["read"].is_object());
    write.args.insert("request_id".into(), json!("second"));
    AFTER_SAMPLE.set(Some(|home| {
        // Removal blocks the source before pausing the individual Groups.
        let mut state = local_sessions::source_control::state(home, SOURCE).expect("state");
        state.access_blocked = true;
        state.pause_complete = false;
        local_sessions::source_control::save(home, SOURCE, &state).expect("block");
    }));
    let response = dispatch(&terminal.home, &write);
    assert!(response.ok);
    assert_eq!(response.result["request_id"], "second");
    assert_eq!(response.result["result"], "not_written");
    assert_eq!(response.result["reason"], "no_version");
    assert!(!response.result.contains_key("read"));
}

#[test]
fn a_replaced_chet_origin_receives_neither_the_screen_nor_invitation_details() {
    let (terminal, _) = invited_member();
    let home = &terminal.home;
    let instance = new_id();
    let lease = request(
        "group_terminal_chet_lease",
        json!({"by":"user","instance":instance}),
    );
    let _lease = super::super::ChetLease::register(home, &lease).expect("Chet lease");
    let origin = new_id();
    voice_notifications::register_origin(home, &origin, "first", "thread", ActorRuntime::Codex)
        .expect("origin");
    invite(home, &request("group_terminal_invite", json!({
        "by":"user","group_id":terminal.group,"generation":"fixture","invitee":{"kind":"chet"}
    }))).expect("invite Chet");
    let read = request(
        "group_terminal_agent",
        json!({
            "group_id":terminal.group,"by":"user","action":"read",
            (CHET_INSTANCE_ARG):instance,(voice_notifications::ORIGIN_ARG):origin
        }),
    );
    assert!(dispatch(home, &read).ok);
    AFTER_SAMPLE.set(Some(|home| {
        voice_notifications::register_origin(
            home,
            &new_id(),
            "next",
            "thread",
            ActorRuntime::Codex,
        )
        .expect("new origin");
    }));
    let response = dispatch(home, &read);
    let error = response.error.expect("stale origin");
    assert_eq!(error.code, "not_invited");
    assert!(!error.message.contains(&terminal.group));
    assert!(response.result.is_empty());
}
