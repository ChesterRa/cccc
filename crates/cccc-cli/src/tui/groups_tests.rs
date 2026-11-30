use super::*;
use serde_json::json;

fn row(group_id: &str, title: &str, state: &str, running: bool, count: u64) -> Value {
    json!({
        "group_id": group_id,
        "title": title,
        "state": state,
        "running": running,
        "desired_running": running,
        "runtime_status": {"running_actor_count": count, "runtime_running": running},
    })
}

#[test]
fn group_states_read_the_way_the_web_shows_them() {
    let cases = [
        (row("g1", "a", "paused", true, 2), GroupStatus::Paused),
        (row("g2", "b", "paused", false, 0), GroupStatus::Paused),
        (row("g3", "c", "active", false, 0), GroupStatus::Offline),
        (row("g4", "d", "idle", true, 1), GroupStatus::Idle),
        (row("g5", "e", "active", true, 3), GroupStatus::Running),
        (row("g6", "f", "stopped", false, 0), GroupStatus::Stopped),
        (row("g8", "h", "stopped", true, 1), GroupStatus::Stopped),
        (row("g9", "i", "idle", false, 0), GroupStatus::Offline),
    ];
    for (value, status) in cases {
        let group = summary(&value).expect("summary");
        assert_eq!(group.status, status, "{value}");
    }
    let started_empty = summary(&row("g7", "empty", "active", false, 0)).expect("summary");
    // No running actors does not change the recorded lifecycle.
    assert_eq!(started_empty.status, GroupStatus::Offline);
    assert_eq!(started_empty.state, "active");
    let stopped_with_running = summary(&row("g8", "stopped", "stopped", true, 1)).expect("summary");
    assert_eq!(stopped_with_running.status, GroupStatus::Stopped);
    assert_eq!(stopped_with_running.running_actors, Some(1));
}

#[test]
fn a_group_the_daemon_could_not_observe_is_unknown_unless_paused_or_stopped() {
    let unobserved = |state: &str| {
        json!({
            "group_id": "g", "state": state, "desired_running": true,
            "runtime_status": {"lifecycle_state": state, "available": false},
        })
    };
    for (state, status) in [
        ("active", GroupStatus::Unknown),
        ("idle", GroupStatus::Unknown),
        ("paused", GroupStatus::Paused),
        ("stopped", GroupStatus::Stopped),
    ] {
        let group = summary(&unobserved(state)).expect("summary");
        assert_eq!(group.status, status, "{state}");
        assert_eq!(group.running_actors, None, "{state}");
    }
    assert_eq!(GroupStatus::Unknown.label(), "Unknown");
}

#[test]
fn rows_without_an_id_are_left_out_and_missing_fields_have_defaults() {
    assert!(summary(&json!({"title": "no id"})).is_none());
    let bare = summary(&json!({"group_id": "g_bare"})).expect("summary");
    assert_eq!(bare.name(), "g_bare");
    assert_eq!(bare.state, "active");
    assert_eq!(bare.status, GroupStatus::Offline);
    assert_eq!(bare.running_actors, Some(0));
}

#[test]
fn running_groups_come_first_then_by_name() {
    let mut list = GroupList::default();
    let now = Instant::now();
    let read = [
        row("g_z", "zeta", "stopped", false, 0),
        row("g_b", "Beta", "active", true, 1),
        row("g_p", "paused", "paused", false, 0),
        row("g_a", "alpha", "active", true, 2),
        row("g_i", "idle", "idle", true, 1),
    ]
    .iter()
    .filter_map(summary)
    .collect();
    list.record(Ok(read), now);
    let order: Vec<&str> = list.groups.iter().map(|g| g.group_id.as_str()).collect();
    assert_eq!(order, ["g_a", "g_b", "g_i", "g_p", "g_z"]);
    assert_eq!(list.running(), 3);
    assert_eq!(list.position("g_p"), Some(3));
    assert!(list.find("g_gone").is_none());
}

#[test]
fn a_failed_read_keeps_the_last_groups() {
    let mut list = GroupList::default();
    let first = Instant::now();
    list.record(
        Ok(vec![
            summary(&row("g1", "a", "active", true, 1)).expect("summary"),
        ]),
        first,
    );
    list.record(Err("daemon unavailable".into()), Instant::now());
    assert_eq!(list.groups.len(), 1);
    assert_eq!(list.last_ok, Some(first));
    assert_eq!(list.error.as_deref(), Some("daemon unavailable"));
}

#[test]
fn members_are_named_by_state_and_kind() {
    let actor = |id: &str, runtime: &str, enabled: bool, running: bool, external: &str| {
        json!({
            "id": id, "title": "", "runtime": runtime, "role": "peer",
            "enabled": enabled, "running": running, "external_session_id": external,
        })
    };
    let cases = [
        (
            actor("m1", "codex", true, true, ""),
            MemberState::Running,
            false,
        ),
        (
            actor("m2", "codex", true, false, ""),
            MemberState::Stopped,
            false,
        ),
        (
            actor("m3", "codex", false, false, ""),
            MemberState::Off,
            false,
        ),
        (
            actor("n1", "claude", true, true, "claude:s"),
            MemberState::Ready,
            true,
        ),
        (
            actor("n2", "pi", true, false, "pi:s"),
            MemberState::NotReceiving,
            true,
        ),
        (
            actor("n3", "opencode", false, true, "opencode:s"),
            MemberState::AccessPaused,
            true,
        ),
    ];
    for (value, state, native) in cases {
        let member = member(&value).expect("member");
        assert_eq!((member.state, member.native), (state, native), "{value}");
    }
    assert_eq!(runtime_label("codex"), "Codex CLI");
    assert_eq!(runtime_label("claude"), "Claude Code");
    assert_eq!(runtime_label("opencode"), "OpenCode");
    assert_eq!(runtime_label("grok_web_model"), "Grok Web");
    assert_eq!(runtime_label("something-new"), "something-new");
}

#[test]
fn managed_confirmation_needs_action_before_running_is_shown() {
    let actor = |enabled: bool, running: bool, native: bool, required: bool, paused: bool| {
        let mut value = json!({
            "id":"claude", "runtime":"claude", "role":"peer", "enabled":enabled,
            "running":running, "external_session_id":if native { "claude:s" } else { "" }
        });
        value["runtime_confirmation_required"] = json!(required);
        value["runtime_confirmation_paused"] = json!(paused);
        value
    };
    for (value, label) in [
        (actor(true, true, false, true, false), "confirm Web"),
        (actor(true, true, false, true, true), "confirm Web"),
        (actor(true, false, false, false, true), "confirm retry"),
        (actor(true, true, false, false, true), "confirm retry"),
        (actor(true, false, false, false, false), "stopped"),
        (actor(false, false, false, true, true), "off"),
        (actor(true, false, true, true, true), "not receiving"),
    ] {
        assert_eq!(
            member(&value).expect("member").state.label(),
            label,
            "{value}"
        );
    }
}

#[test]
fn a_member_the_daemon_could_not_observe_is_unknown() {
    let unobserved = json!({
        "id": "c1", "runtime": "claude", "role": "peer", "enabled": true,
        "effective_working_state": "unknown",
        "effective_working_reason": "runtime_owner_unavailable",
        "runtime_observation_error": "session owner could not confirm this member",
    });
    assert_eq!(
        member(&unobserved).expect("member").state,
        MemberState::Unknown
    );
    // The daemon's ordinary unknown turn state is not this: the member still runs.
    let busy = json!({
        "id": "c2", "runtime": "claude", "enabled": true, "running": true,
        "effective_working_state": "unknown",
        "effective_working_reason": "headless_running_state_unknown",
    });
    assert_eq!(member(&busy).expect("member").state, MemberState::Running);
}

#[test]
fn web_model_access_does_not_claim_the_browser_is_running() {
    for runtime in ["web_model", "chatgpt_dots", "grok_web_model"] {
        for (enabled, running, state) in [
            (true, true, MemberState::WebAccessEnabled),
            (true, false, MemberState::WebAccessEnabled),
            (false, false, MemberState::AccessPaused),
        ] {
            let value = json!({
                "id":"web", "runtime":runtime, "enabled":enabled, "running":running
            });
            assert_eq!(member(&value).expect("member").state, state, "{value}");
        }
    }
}

#[test]
fn member_reads_for_another_group_replace_instead_of_mixing() {
    let now = Instant::now();
    let one = |id: &str| Member {
        id: id.into(),
        runtime: "Codex".into(),
        role: "peer".into(),
        native: false,
        state: MemberState::Running,
        startup_generation: String::new(),
    };
    let mut list = MemberList::default();
    assert!(list.may_have_native(), "unknown members may be native");
    list.record("g1", Ok(vec![one("a")]), now);
    assert!(!list.may_have_native());
    list.record("g1", Err("slow".into()), now);
    assert_eq!(
        list.members.len(),
        1,
        "a failed read keeps the last members"
    );
    assert!(list.may_have_native(), "the members may have changed since");
    list.record("g2", Err("slow".into()), now);
    assert_eq!(list.group_id, "g2");
    assert!(list.members.is_empty(), "g1's members never show as g2's");
    assert_eq!(list.last_ok, None);
}

fn startup_member(manual: bool, generation: &str) -> Value {
    json!({
        "id": "qoder", "title": "", "runtime": "qoder", "role": "peer",
        "enabled": true, "running": true, "external_session_id": "",
        "runtime_startup_input": {"generation": generation, "manual_release": manual},
    })
}

#[test]
fn a_manual_release_wait_shows_immediately() {
    let member = member(&startup_member(true, "g1")).expect("member");
    assert_eq!(member.state, MemberState::StartupWaiting);
}

#[test]
fn an_ordinary_startup_wait_shows_only_after_the_web_grace_period() {
    let t0 = Instant::now();
    let mut list = MemberList::default();
    let read = || Ok(vec![member(&startup_member(false, "g1")).expect("member")]);
    list.record("g", read(), t0);
    assert_eq!(
        list.members[0].state,
        MemberState::Running,
        "a fresh wait stays running: terminals usually finish starting"
    );
    list.record("g", read(), t0 + STARTUP_WAIT_SHOWN_AFTER);
    assert_eq!(
        list.members[0].state,
        MemberState::StartupWaiting,
        "the same generation waiting past the grace period is stuck"
    );
}

#[test]
fn a_new_generation_restarts_the_grace_period() {
    let t0 = Instant::now();
    let mut list = MemberList::default();
    let read = |generation: &str| {
        Ok(vec![
            member(&startup_member(false, generation)).expect("member"),
        ])
    };
    list.record("g", read("g1"), t0);
    list.record("g", read("g2"), t0 + STARTUP_WAIT_SHOWN_AFTER);
    assert_eq!(
        list.members[0].state,
        MemberState::Running,
        "a restart is a new wait, not a stuck one"
    );
}

#[test]
fn a_member_without_a_startup_wait_never_shows_waiting() {
    let mut value = startup_member(false, "g1");
    value
        .as_object_mut()
        .expect("object")
        .remove("runtime_startup_input");
    let member = member(&value).expect("member");
    assert_eq!(member.state, MemberState::Running);
    assert!(member.startup_generation.is_empty());
}

#[test]
fn switching_groups_keeps_the_wait_clock_running() {
    let t0 = Instant::now();
    let mut list = MemberList::default();
    let read = || Ok(vec![member(&startup_member(false, "g1")).expect("member")]);
    list.record("g1", read(), t0);
    list.record("g2", Ok(vec![]), t0 + std::time::Duration::from_secs(1));
    assert_eq!(list.group_id, "g2");
    list.record("g1", read(), t0 + STARTUP_WAIT_SHOWN_AFTER);
    assert_eq!(
        list.members[0].state,
        MemberState::StartupWaiting,
        "switching groups must not restart the grace period"
    );
}
