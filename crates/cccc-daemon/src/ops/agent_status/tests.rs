use super::{AgentState, StatusQuery, StatusSource, ready_for_mail_notice, resolve};
use cccc_contracts::{Actor, ActorRuntime, RunnerKind};
use cccc_core::HomeLayout;
use cccc_runtime::{ProgramBlockedKind, ProgramState, ProgramStatus};
use std::time::{Duration, SystemTime};

fn report(state: ProgramState) -> ProgramStatus {
    ProgramStatus {
        state,
        kind: None,
        progress: None,
        app: None,
        title: None,
        message: None,
        reported_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    }
}

#[test]
fn program_reports_map_onto_the_working_state_vocabulary() {
    for (state, expected, turn_ended) in [
        (ProgramState::Working, AgentState::Working, false),
        (ProgramState::Blocked, AgentState::Blocked, false),
        (ProgramState::Idle, AgentState::Idle, true),
        (ProgramState::Done, AgentState::Idle, true),
        (ProgramState::Error, AgentState::Error, true),
    ] {
        let status = super::program_status::project(report(state));
        assert_eq!(status.state, expected, "{state:?}");
        assert_eq!(status.turn_ended, turn_ended, "{state:?}");
        assert_eq!(status.reason, "program_status");
        assert_eq!(status.source, StatusSource::ProgramStatus);
        assert_eq!(
            status.updated_at.as_deref(),
            Some("2023-11-14T22:13:20.000000Z")
        );
    }
    let mut blocked = report(ProgramState::Blocked);
    blocked.kind = Some(ProgramBlockedKind::Auth);
    blocked.message = Some("Sign in required".into());
    blocked.progress = Some(30);
    let fields = super::program_status::project(blocked).fields();
    assert_eq!(fields["effective_working_state"], "blocked");
    assert_eq!(fields["effective_status_source"], "program_status");
    assert_eq!(fields["effective_blocked_kind"], "auth");
    assert_eq!(fields["effective_status_message"], "Sign in required");
    assert_eq!(fields["effective_progress"], 30);
}

#[test]
fn a_stopped_actor_has_no_source() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let actor = Actor::new("peer1");
    let status = resolve(&StatusQuery {
        home: &home,
        actor: &actor,
        group_id: "g_stopped_status",
        running: false,
        runner_effective: "pty",
    });
    assert_eq!(status.state, AgentState::Stopped);
    assert_eq!(status.reason, "runner_not_running");
    assert_eq!(status.source, StatusSource::None);
}

/// Precedence among sources, observed on a real PTY whose program reports
/// over OSC 7501.
#[cfg(unix)]
mod precedence {
    use super::*;
    use std::path::Path;
    use std::time::Instant;

    const ACTOR_ID: &str = "peer1";
    const REPORTS_WORKING: &str =
        "printf '\\033]7501;state=working:app=test\\033\\\\'; exec sleep 30";

    struct StopOnDrop(String);

    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            let _ = cccc_runtime::stop(&self.0, ACTOR_ID);
        }
    }

    fn start(group_id: &str, cwd: &Path, script: &str) -> StopOnDrop {
        cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: group_id.into(),
            actor_id: ACTOR_ID.into(),
            runner: RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), script.into()],
            cwd: cwd.into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        })
        .expect("start terminal");
        StopOnDrop(group_id.into())
    }

    fn wait_for_report(group_id: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while cccc_runtime::program_status(group_id, ACTOR_ID)
            .ok()
            .flatten()
            .is_none()
        {
            assert!(Instant::now() < deadline, "program never reported");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn resolve_for(home: &HomeLayout, actor: &Actor, group_id: &str, runner: &str) -> AgentStatus {
        resolve(&StatusQuery {
            home,
            actor,
            group_id,
            running: true,
            runner_effective: runner,
        })
    }

    use super::super::AgentStatus;

    #[test]
    fn program_status_outranks_the_terminal_fallbacks_only_on_a_pty() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_id = "g_status_over_fallback";
        let _stop = start(group_id, temp.path(), REPORTS_WORKING);
        wait_for_report(group_id);

        let mut custom = Actor::new(ACTOR_ID);
        custom.runtime = ActorRuntime::Custom;
        let status = resolve_for(&home, &custom, group_id, "pty");
        assert_eq!(status.state, AgentState::Working);
        assert_eq!(status.source, StatusSource::ProgramStatus);

        // A configured managed session that has not registered is a fallback.
        let mut claude = Actor::new(ACTOR_ID);
        claude.runtime = ActorRuntime::Claude;
        let status = resolve_for(&home, &claude, group_id, "pty");
        assert_eq!(status.reason, "program_status");

        // A headless surface never reads terminal reports.
        let status = resolve_for(&home, &custom, group_id, "headless");
        assert_eq!(status.state, AgentState::Unknown);
        assert_eq!(status.reason, "headless_running_state_unknown");
        assert_eq!(status.source, StatusSource::None);
    }

    #[test]
    fn the_antigravity_hook_outranks_program_status() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let group_id = "g_hook_over_program_status";
        let _stop = start(group_id, temp.path(), REPORTS_WORKING);
        wait_for_report(group_id);
        let mut actor = Actor::new(ACTOR_ID);
        actor.runtime = ActorRuntime::Antigravity;
        assert_eq!(
            resolve_for(&home, &actor, group_id, "pty").source,
            StatusSource::ProgramStatus
        );
        assert!(!ready_for_mail_notice(&home, group_id, ACTOR_ID));

        let session = cccc_runtime::status(group_id, ACTOR_ID).expect("status");
        let launch_id = "agy-launch-1";
        cccc_core::antigravity_hook::record_launch(
            &home,
            group_id,
            ACTOR_ID,
            launch_id,
            session.pid,
            &session.started_at,
        )
        .expect("record launch");
        cccc_core::antigravity_hook::apply_hook_payload(
            &cccc_core::antigravity_hook::state_file_path(&home, group_id, ACTOR_ID, launch_id),
            launch_id,
            group_id,
            ACTOR_ID,
            &serde_json::json!({"hookEventName":"SessionStart","conversationId":"c1"}),
        )
        .expect("session start");

        let status = resolve_for(&home, &actor, group_id, "pty");
        assert_eq!(status.state, AgentState::Idle);
        assert_eq!(status.reason, "antigravity_hook");
        assert_eq!(status.source, StatusSource::AntigravityHook);
        assert!(ready_for_mail_notice(&home, group_id, ACTOR_ID));
    }
}
