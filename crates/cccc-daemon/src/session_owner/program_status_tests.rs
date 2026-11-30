//! OSC 7501 program status read from a PTY held by a separate session owner.

use super::{ShutdownMode, controller, protocol::*};
use cccc_contracts::{Actor, ActorRuntime, ActorSubmit, Event, RunnerKind};
use cccc_core::{GroupStore, HomeLayout};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "{what} did not happen");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn owner_held_pty_reports_program_status_and_gates_early_mail_notices() {
    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("init home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("Program status owner", "").expect("group");
    let mut actor = Actor::new("member");
    actor.runtime = ActorRuntime::Custom;
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");

    let received = temp.path().join("received");
    let script = format!(
        "stty raw -echo; \
         printf '\\033]7501;state=blocked:kind=question:app=test\\033\\\\'; \
         while [ ! -f idle ]; do sleep 0.02; done; \
         printf '\\033]7501;state=idle:app=test\\007'; \
         exec cat > {}",
        received.display()
    );
    controller::start(
        &home,
        ActorRef {
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
            actor_created_at: actor.created_at.clone(),
            generation: None,
        },
        PreparedLaunch::Pty {
            spec: cccc_runtime::LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec!["/bin/sh".into(), "-c".into(), script],
                cwd: temp.path().into(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            history: cccc_runtime::HistoryConfig {
                path: temp.path().join("terminal.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            launch: cccc_runtime::ActorLaunch {
                runtime: ActorRuntime::Custom,
                submit: ActorSubmit::Newline,
            },
            preamble: "startup context".into(),
        },
    )
    .expect("start owned terminal")
    .terminal
    .expect("owned terminal");
    // The PTY lives in the owner process, not in this one.
    assert!(matches!(
        ::cccc_runtime::program_status(&group.group_id, &actor.id),
        Err(::cccc_runtime::RuntimeError::NotFound(_, _))
    ));

    let projected =
        || crate::ops::working_state::runtime_actor_fields(&home, &actor, &group.group_id, true);
    wait_until("blocked report", || {
        projected()["effective_working_state"] == "blocked"
    });
    let blocked = projected();
    assert_eq!(blocked["effective_working_reason"], "program_status");
    assert_eq!(blocked["effective_blocked_kind"], "question");
    let ready =
        || crate::ops::working_state::ready_for_mail_notice(&home, &group.group_id, &actor.id);
    assert!(!ready(), "a blocked program must not admit early Mail");

    let deliver_by = (chrono::Utc::now() + chrono::Duration::minutes(30)).to_rfc3339();
    let notice = |source: &str| {
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.by = "system".into();
        notice.data = serde_json::json!({
            "kind":"mail_notice","target_actor_id":actor.id,
            "context":{"actor_id":actor.id,"source_event_ids":[source],"deliver_by":deliver_by}
        })
        .as_object()
        .cloned()
        .expect("notice");
        cccc_core::ledger::append(
            &store.ledger_path(&group.group_id).expect("ledger"),
            &notice,
        )
        .expect("append notice");
        notice
    };
    let submit = |event: &Event| {
        controller::submit(
            &home,
            &group,
            &actor,
            std::slice::from_ref(event),
            "mail waiting",
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            None,
        )
        .expect("submit early notice")
    };
    let held = notice("mail-1");
    let outcome = submit(&held);
    assert_eq!(outcome["outcome"], "withheld", "{outcome}");

    std::fs::write(temp.path().join("idle"), "").expect("advance to idle");
    wait_until("idle report", || {
        projected()["effective_working_state"] == "idle"
    });
    assert_eq!(projected()["effective_working_reason"], "program_status");
    assert!(ready(), "an idle program admits early Mail");
    let admitted = notice("mail-2");
    assert_eq!(submit(&admitted)["outcome"], "accepted");
    wait_until("notice written to the PTY", || {
        std::fs::read_to_string(&received).is_ok_and(|text| text.contains("mail waiting"))
    });

    super::runtime::stop(&group.group_id, &actor.id).expect("stop");
    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop owner");
}
