//! Early Mail-notice admission against a managed session driven by real turn
//! events delivered through the provider reader's entry point.

use super::*;
use crate::ops::codex_voice_analyst::AnalystSession;
use serde_json::json;

// The Claude fixture resolves a control socket from its config directory;
// keep the directory for as long as the session lives.
fn session(temp: &std::path::Path) -> (Session, super::control_fixture::ControlDirectory) {
    let config = temp.canonicalize().expect("config");
    let (_listener, directory) = super::control_fixture::bind(&config);
    let session = Session {
        home: HomeLayout::from_path(config.join("home")).expect("home"),
        group_id: "g_notice".into(),
        actor_id: "peer".into(),
        workspace: Default::default(),
        managed: Arc::new(AnalystSession::claude_for_shutdown_test(
            &config,
            "abcdef09",
            Vec::new(),
            false,
        )),
        has_terminal: AtomicBool::new(true),
        viewer: Mutex::new(None),
        status: Mutex::new(HeadlessStatus {
            status: "idle".into(),
            reason: None,
            task_id: None,
            updated_at: String::new(),
            pid: None,
        }),
        stopped: AtomicBool::new(false),
        stop_lock: Mutex::new(()),
        startup_prompt: Mutex::new(None),
        active_turn: Mutex::new(None),
        turn_cut: Default::default(),
        journal_private: Vec::new(),
    };
    (session, directory)
}

fn event(kind: &str, data: serde_json::Value) -> Event {
    let mut event = Event::new(kind, "g_notice");
    event.data = data.as_object().cloned().expect("data");
    event
}

fn notice_due_in(seconds: i64) -> Event {
    let deliver_by = chrono::Utc::now() + chrono::Duration::seconds(seconds);
    let mut notice = event(
        "system.notify",
        json!({"kind":"mail_notice","context":{"deliver_by":deliver_by.to_rfc3339()}}),
    );
    notice.by = "system".into();
    notice
}

/// An early notice still within its hold window.
fn notice() -> Event {
    notice_due_in(3600)
}

fn send() -> Event {
    event("chat.message", json!({"text":"work"}))
}

fn turn(session: &Session, method: &str, id: &str) {
    super::super::output::handle_message(
        session,
        json!({"method":method,"params":{"turn":{"id":id}}}),
    );
}

fn accept(session: &Session, events: &[Event]) -> BatchSubmission {
    session.admit_batch(events, |_| BatchSubmission::Accepted(None))
}

#[tokio::test]
async fn early_notices_wait_for_the_running_turn_and_land_once_it_completes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (session, _control) = session(temp.path());
    assert!(
        session.ready_for_mail_notice(),
        "an idle Actor takes notices"
    );
    turn(&session, "turn/started", "turn-1");
    assert!(!session.ready_for_mail_notice());
    assert_eq!(accept(&session, &[notice()]), BatchSubmission::Withheld);
    turn(&session, "turn/completed", "turn-1");
    assert_eq!(
        accept(&session, &[notice()]),
        BatchSubmission::Accepted(None)
    );
}

#[tokio::test]
async fn only_early_notices_are_held_and_never_with_real_messages() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (session, _control) = session(temp.path());
    session.set_status("waiting", None);
    assert_eq!(accept(&session, &[notice()]), BatchSubmission::Withheld);
    let mut ordinary = notice();
    ordinary.by = "user".into();
    assert_eq!(
        accept(&session, &[ordinary]),
        BatchSubmission::Accepted(None)
    );
    // A notice sent at the busy delay carries no hold window.
    let mut busy_notice = event("system.notify", json!({"kind":"mail_notice","context":{}}));
    busy_notice.by = "system".into();
    assert_eq!(
        accept(&session, &[busy_notice]),
        BatchSubmission::Accepted(None)
    );
    // A mixed batch carries real messages the sender wants delivered now.
    assert_eq!(
        accept(&session, &[send(), notice()]),
        BatchSubmission::Accepted(None)
    );
    // Once the busy delay has passed a notice goes out as it always did.
    assert_eq!(
        accept(&session, &[notice_due_in(-1)]),
        BatchSubmission::Accepted(None)
    );
}

#[tokio::test]
async fn completion_only_releases_its_own_session_admission() {
    let temp = tempfile::tempdir().expect("task directory");
    let (session, _control) = session(temp.path());
    let event = Event::new("chat.message", "g_notice");
    let handle = |method: &str, id: &str| {
        super::super::output::handle_message(
            &session,
            json!({"method":method,"params":{"turn":{"id":id}}}),
        );
    };
    let token = || {
        session.turn_cut.lock().expect("admission").idle_generation(
            session.managed.generation(),
            session.ready_for_mail_notice(),
        )
    };
    let before = token().expect("initial idle");
    assert!(
        session
            .admit_batch(std::slice::from_ref(&event), |sequence| {
                session.record_admitted_turn(sequence, "first");
                BatchSubmission::Accepted(None)
            })
            .is_accepted()
    );
    handle("turn/started", "first");
    assert!(
        session
            .admit_batch(std::slice::from_ref(&event), |sequence| {
                // The input for the second delivery is admitted while completion
                // of the older provider turn is still in flight.
                handle("turn/completed", "first");
                assert!(token().is_none());
                session.record_admitted_turn(sequence, "second");
                BatchSubmission::Accepted(None)
            })
            .is_accepted()
    );
    assert!(
        token().is_none(),
        "completion of first cannot settle second"
    );
    handle("turn/started", "second");
    handle("turn/completed", "second");
    assert_ne!(token().expect("both turns settled"), before);

    assert!(
        session
            .admit_batch(&[event], |sequence| {
                handle("turn/started", "fast");
                handle("turn/completed", "fast");
                assert!(token().is_none(), "input receipt has not returned");
                session.record_admitted_turn(sequence, "fast");
                BatchSubmission::Accepted(None)
            })
            .is_accepted()
    );
    assert!(
        token().is_some(),
        "early completion matches the later receipt"
    );
    let retry = Event::new("chat.message", "g_notice");
    assert!(
        session
            .admit_batch(&[retry], |sequence| {
                session.record_replayed_admission(sequence);
                BatchSubmission::Accepted(None)
            })
            .is_accepted()
    );
    assert!(token().is_some(), "a settled replay owns no new turn");
}
