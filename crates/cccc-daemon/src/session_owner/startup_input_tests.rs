use super::{ShutdownMode, controller, protocol::*};
use cccc_contracts::{Actor, ActorRuntime, ActorSubmit, Event, RunnerKind};
use cccc_core::{GroupStore, HomeLayout};
use sha2::{Digest, Sha256};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn wait_until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(
            Instant::now() < deadline,
            "owner startup fixture did not advance"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_unsubmitted_startup_input_retries_once_and_stays_released_after_keep() {
    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("Startup fixture", "").expect("group");
    let mut actor = Actor::new("member");
    actor.runtime = ActorRuntime::Copilot;
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");
    let actor_ref = ActorRef {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        actor_created_at: actor.created_at.clone(),
        generation: None,
    };
    let start = |script: &str| {
        controller::start(
            &home,
            actor_ref.clone(),
            PreparedLaunch::Pty {
                spec: cccc_runtime::LaunchSpec {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    runner: RunnerKind::Pty,
                    command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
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
                    runtime: ActorRuntime::Copilot,
                    submit: ActorSubmit::Newline,
                },
                preamble: String::new(),
            },
        )
        .expect("start held terminal")
        .terminal
        .expect("terminal")
    };
    let terminal = start(
        r#"
import os, tty
from pathlib import Path
tty.setraw(0)
os.write(1, b'\x1b[?2004hConfirm folder trust\r\n')
Path('painted').touch()
choice = os.read(0, 1)
Path('choice').write_bytes(choice)
os.write(1, '\x1b[2J\x1b[H──────────\r\n❯\r\n──────────\r\n'.encode())
def read_submission():
    data = b''
    pasted = False
    while True:
        byte = os.read(0, 1)
        if not byte:
            raise SystemExit(1)
        if byte in (b'\n', b'\r') and not pasted:
            return data.replace(b'\x1b[200~', b'').replace(b'\x1b[201~', b'').strip()
        data += byte
        if data.endswith(b'\x1b[200~'):
            pasted = True
        elif data.endswith(b'\x1b[201~'):
            pasted = False
Path('first').write_bytes(read_submission())
os.write(1, b'\x1b[2J\x1b[HWorking')
Path('second').write_bytes(read_submission())
Path('third').write_bytes(read_submission())
Path('fourth').write_bytes(read_submission())
import time
time.sleep(30)
"#,
    );
    wait_until(|| temp.path().join("painted").exists());
    let identity = controller::snapshot(&group.group_id, &actor.id)
        .expect("snapshot")
        .expect("owned actor")
        .actor;
    let client = controller::client_for(&identity).expect("client");
    let first = Event::new("chat.message", &group.group_id);
    cccc_core::ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &first)
        .expect("source event");
    let source = OperationSource {
        actor: identity.clone(),
        event_ids: vec![first.id.clone()],
        input_sha256: format!("{:x}", Sha256::digest(b"first")),
    };
    // Exercise the final writer check even when an earlier observation looked
    // ready: this admitted operation must prove zero bytes before it is reclaimed.
    let operation = client
        .mutate(Mutation::Submit {
            source: source.clone(),
            group: Box::new(group.clone()),
            actor: Box::new(actor.clone()),
            events: vec![first.clone()],
            text: "first".into(),
        })
        .expect("admit guarded attempt");
    let held = client
        .wait(&operation, Duration::from_secs(10))
        .expect("zero-input result");
    assert_eq!(held["outcome"], "not_written");
    let send = |event: &Event, text: &str| {
        controller::submit(
            &home,
            &group,
            &actor,
            std::slice::from_ref(event),
            text,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            None,
            None,
        )
        .expect("submit")
    };
    assert_eq!(send(&first, "first")["outcome"], "not_written");
    assert!(client.find(&source).expect("reclaimed source").is_empty());
    assert!(
        !temp.path().join("choice").exists(),
        "business input did not answer trust"
    );
    let keep = || {
        controller::finish(&home, ShutdownMode::PreserveAgents, "keep".into())
            .expect("keep held terminal");
        controller::initialize(&home).expect("replacement daemon controller");
        super::runtime::status(&group.group_id, &actor.id).expect("held terminal")
    };
    let waiting = keep();
    assert_eq!(waiting.started_at, terminal.started_at);
    assert!(waiting.running && waiting.startup_input_pending);
    // The retained session is already monitored even before the first input.
    let changed = || crate::ops::team_rules::changed(&home, &group.group_id);
    changed();
    assert_eq!(send(&first, "first")["outcome"], "not_written");
    assert!(!temp.path().join("choice").exists());
    super::runtime::write(&group.group_id, &actor.id, b"a")
        .expect("user answers in native terminal");
    wait_until(|| send(&first, "first")["outcome"] == "accepted");
    crate::ops::runtime_delivery::append_state(
        &home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
        &first.id,
        "pty",
        crate::ops::runtime_delivery::DeliveryOutcome::Accepted(None),
    )
    .expect("durable accepted delivery");
    let check_input = |name: &str, notice: bool| {
        wait_until(|| std::fs::metadata(temp.path().join(name)).is_ok_and(|meta| meta.len() > 0));
        let text = std::fs::read_to_string(temp.path().join(name)).expect("input");
        let line = crate::ops::team_rules::delivery_line(&group.group_id);
        let expected = if notice {
            format!("{name}\n\n{line}")
        } else {
            name.to_owned()
        };
        assert_eq!(text.replace('\r', "\n"), expected);
    };
    check_input("first", true);
    assert_eq!(
        std::fs::read_to_string(temp.path().join("choice")).expect("choice"),
        "a"
    );
    let kept = keep();
    assert_eq!(kept.pid, terminal.pid);
    assert_eq!(kept.started_at, terminal.started_at);
    assert!(
        !kept.startup_input_pending,
        "Keep must preserve the passed first-input gate"
    );
    let second = Event::new("chat.message", &group.group_id);
    assert_eq!(send(&second, "second")["outcome"], "accepted");
    check_input("second", false);
    // Replaying a plain input cannot send it again or claim the new notice.
    changed();
    assert_eq!(send(&second, "second")["outcome"], "accepted");
    let third = Event::new("chat.message", &group.group_id);
    assert_eq!(send(&third, "third")["outcome"], "accepted");
    check_input("third", true);
    // After takeover the daemon has no local receipt or pending notice.
    // Recover the input with its original suffix, even when retrying without it.
    keep();
    assert_eq!(send(&third, "third")["outcome"], "accepted");
    changed();
    assert_eq!(send(&third, "third")["outcome"], "accepted");
    let fourth = Event::new("chat.message", &group.group_id);
    assert_eq!(send(&fourth, "fourth")["outcome"], "accepted");
    check_input("fourth", true);
    super::runtime::stop(&group.group_id, &actor.id).expect("stop ready terminal");
    let closed = start("raise SystemExit(0)");
    wait_until(|| {
        super::runtime::status(&group.group_id, &actor.id)
            .is_ok_and(|status| !status.running && status.startup_input_pending)
    });
    let observe_exit = || {
        let observed = controller::observe_owners_for_maintenance(&home).expect("observe owner");
        let [exit] = observed.exited_terminals() else {
            panic!("expected one held terminal exit");
        };
        assert_eq!(exit.status.started_at, closed.started_at);
        let confirmed = exit.confirmed.clone().expect("current registration");
        (observed, confirmed)
    };
    let reconcile = |observed: &super::OwnerObservations| {
        crate::ops::actor_runtime::reconcile_observed_exits(&home, &group.group_id, observed)
            .expect("record exit");
    };
    let (observed, original) = observe_exit();
    assert!(original.lock().expect("confirmation").is_none());
    reconcile(&observed);
    let id = original
        .lock()
        .expect("confirmation")
        .clone()
        .expect("recorded");
    let (again, same) = observe_exit();
    assert!(std::sync::Arc::ptr_eq(&original, &same));
    reconcile(&again);
    let closed_after_keep = keep();
    assert_eq!(closed_after_keep.started_at, closed.started_at);
    assert!(!closed_after_keep.running && closed_after_keep.startup_input_pending);
    assert!(!observed.is_current());
    let (adopted, replacement) = observe_exit();
    assert!(!std::sync::Arc::ptr_eq(&original, &replacement));
    assert!(replacement.lock().expect("confirmation").is_none());
    reconcile(&adopted);
    assert_eq!(*replacement.lock().expect("confirmation"), Some(id));
    assert_eq!(
        cccc_core::ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
            .expect("read exit events")
            .iter()
            .filter(|event| event.kind == "actor.stop")
            .count(),
        1
    );
    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop");
}

#[test]
fn antigravity_owner_binding_withholds_during_settle_and_survives_preserve_restart() {
    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("init home");
    let actor_home = temp.path().join("onboarded-agy-home");
    let onboarding = actor_home.join(".gemini/antigravity-cli/cache/onboarding.json");
    std::fs::create_dir_all(onboarding.parent().expect("cache dir")).expect("cache dir");
    std::fs::write(&onboarding, r#"{"onboardingComplete": true}"#).expect("write onboarding");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store
        .create("Antigravity owner fixture", "")
        .expect("group");
    let mut actor = Actor::new("agy-member");
    actor.runtime = ActorRuntime::Antigravity;
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");

    let launch_id = "owner-agy-launch-1";
    let state_file =
        cccc_core::antigravity_hook::state_file_path(&home, &group.group_id, &actor.id, launch_id);
    let received = temp.path().join("received");
    let mut env = std::collections::BTreeMap::new();
    env.insert("HOME".into(), actor_home.to_string_lossy().into_owned());
    env.insert(
        "USERPROFILE".into(),
        actor_home.to_string_lossy().into_owned(),
    );
    env.insert(
        cccc_core::antigravity_hook::ENV_STATE_FILE.into(),
        state_file.to_string_lossy().into_owned(),
    );
    env.insert(
        cccc_core::antigravity_hook::ENV_LAUNCH_ID.into(),
        launch_id.into(),
    );
    let actor_ref = ActorRef {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        actor_created_at: actor.created_at.clone(),
        generation: None,
    };
    let terminal = controller::start(
        &home,
        actor_ref,
        PreparedLaunch::Pty {
            spec: cccc_runtime::LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        "stty raw -echo; printf '\\033[?2004h\\033]7501;state=error\\007Antigravity CLI 1.5.16\\r\\n──────────\\r\\n>\\r\\n──────────\\r\\n? for shortcuts\\r\\n'; exec cat > {}",
                        received.display()
                    ),
                ],
                cwd: temp.path().into(),
                env,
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
                runtime: ActorRuntime::Antigravity,
                submit: ActorSubmit::Enter,
            },
            preamble: "startup context".into(),
        },
    )
    .expect("start Antigravity terminal")
    .terminal
    .expect("terminal");
    wait_until(|| {
        !super::runtime::status(&group.group_id, &actor.id)
            .expect("startup gate status")
            .startup_input_pending
    });

    // Owner recorded the launch binding directly; SessionStart makes it idle.
    cccc_core::antigravity_hook::apply_hook_payload(
        &state_file,
        launch_id,
        &group.group_id,
        &actor.id,
        &serde_json::json!({"hookEventName":"SessionStart","conversationId":"c1"}),
    )
    .expect("session start");
    assert!(crate::ops::working_state::ready_for_mail_notice(
        &home,
        &group.group_id,
        &actor.id,
    ));

    let deliver_by = (chrono::Utc::now() + chrono::Duration::minutes(30)).to_rfc3339();
    let mut notice = Event::new("system.notify", &group.group_id);
    notice.by = "system".into();
    notice.data = serde_json::json!({
        "kind":"mail_notice","target_actor_id":actor.id,
        "context":{"actor_id":actor.id,"source_event_ids":["mail-1"],"deliver_by":deliver_by}
    })
    .as_object()
    .cloned()
    .expect("notice");
    cccc_core::ledger::append(
        &store.ledger_path(&group.group_id).expect("ledger"),
        &notice,
    )
    .expect("append notice");

    // Flip to working during the owner's 1.5s Antigravity startup settle wait.
    let flip_file = state_file.clone();
    let flip_group = group.group_id.clone();
    let flip_actor = actor.id.clone();
    let flipper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        cccc_core::antigravity_hook::apply_hook_payload(
            &flip_file,
            launch_id,
            &flip_group,
            &flip_actor,
            &serde_json::json!({"hookEventName":"PreInvocation","conversationId":"c1"}),
        )
        .expect("flip working during owner settle");
    });
    let outcome = controller::submit(
        &home,
        &group,
        &actor,
        std::slice::from_ref(&notice),
        "mail waiting",
        &AtomicBool::new(false),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("submit early notice");
    flipper.join().expect("flipper");
    assert_eq!(outcome["outcome"], "withheld");
    assert!(
        std::fs::read(&received).unwrap_or_default().is_empty(),
        "owner must not write a withheld early notice to the PTY"
    );
    assert!(matches!(
        super::observe_attempt(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            &notice.id,
            true,
        )
        .expect("observe withheld"),
        super::RetainedDelivery::Withdrawn
    ));

    // Preserve agents across a maintenance restart and verify hook state survives.
    controller::finish(&home, ShutdownMode::PreserveAgents, "keep".into()).expect("keep");
    controller::initialize(&home).expect("reattach owner");
    let kept = super::runtime::status(&group.group_id, &actor.id).expect("kept status");
    assert_eq!(kept.pid, terminal.pid);
    assert_eq!(kept.started_at, terminal.started_at);
    assert!(!crate::ops::working_state::ready_for_mail_notice(
        &home,
        &group.group_id,
        &actor.id,
    ));

    cccc_core::antigravity_hook::apply_hook_payload(
        &state_file,
        launch_id,
        &group.group_id,
        &actor.id,
        &serde_json::json!({"hookEventName":"Stop","conversationId":"c1","fullyIdle":true}),
    )
    .expect("stop after keep");
    assert!(crate::ops::working_state::ready_for_mail_notice(
        &home,
        &group.group_id,
        &actor.id,
    ));
    let projected = crate::ops::working_state::runtime_actor_fields(&home, &actor, &group, true);
    assert_eq!(projected["effective_working_state"], "idle");
    assert_eq!(projected["effective_working_reason"], "antigravity_hook");
    assert!(!projected.contains_key("terminal_program_status"));

    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop");
}

#[test]
fn terminal_program_report_is_visible_without_releasing_early_mail() {
    use serde_json::json;

    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("Terminal report fixture", "").expect("group");
    let mut actor = Actor::new("agy-report");
    actor.runtime = ActorRuntime::Antigravity;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");
    let actor_ref = ActorRef {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        actor_created_at: actor.created_at.clone(),
        generation: None,
    };
    let start = |script: &str| {
        controller::start(
            &home,
            actor_ref.clone(),
            PreparedLaunch::Pty {
                spec: cccc_runtime::LaunchSpec {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    runner: RunnerKind::Pty,
                    command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
                    cwd: temp.path().into(),
                    env: std::collections::BTreeMap::from([
                        ("HOME".into(), temp.path().to_string_lossy().into_owned()),
                        (
                            "CCCC_ACTOR_GENERATION".into(),
                            cccc_core::actors::generation_identity(&actor),
                        ),
                    ]),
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
                    runtime: ActorRuntime::Antigravity,
                    submit: ActorSubmit::Enter,
                },
                preamble: String::new(),
            },
        )
        .expect("start fixture terminal")
        .terminal
        .expect("primary terminal")
    };
    let terminal = start(
        r#"
import os, tty
from pathlib import Path
tty.setraw(0)
os.write(1, b'\x1b]7501;?\x1b\\')
answer = b''
while not answer.endswith(b'\x1b\\'):
    chunk = os.read(0, 1024)
    if not chunk:
        raise SystemExit(1)
    answer += chunk
assert answer == b'\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\'
os.write(1, b'\x1b]7501;state=blocked:kind=auth:msg=Zml4dHVyZS1wcml2YXRlLW1lc3NhZ2U=\x07')
os.read(0, 1)
os.write(1, b'\r\nFixture login prompt\r\n')
Path('after-clear').touch()
for report in (b'state=blocked:kind=permission', b'state=idle', b'state=clear'):
    if not os.read(0, 1):
        raise SystemExit(0)
    os.write(1, b'\x1b]7501;' + report + b'\x07')
os.read(0, 1)
"#,
    );
    let request = cccc_contracts::DaemonRequest {
        v: 1,
        op: "actor_list".into(),
        args: json!({"group_id": group.group_id, "by": "user"})
            .as_object()
            .cloned()
            .expect("args"),
    };
    let observe = |state: serde_json::Value, waiting_for: serde_json::Value| {
        let mut row = serde_json::Value::Null;
        wait_until(|| {
            let response = crate::handle_request(&home, &request);
            assert!(response.ok, "{:?}", response.error);
            row = response.result["actors"][0].clone();
            row["terminal_program_status"]["state"] == state
                && row["terminal_program_status"]["waiting_for"] == waiting_for
        });
        row
    };
    let step = || super::runtime::write(&group.group_id, &actor.id, b" ").expect("fixture step");
    let mut publisher = crate::ops::actor_activity::Publisher::default();
    let before = observe(json!("blocked"), json!("auth"));
    assert_eq!(before["effective_working_state"], "waiting");
    assert_eq!(
        before["effective_working_reason"],
        "pty_running_state_unknown"
    );
    assert_eq!(
        before["runtime_startup_input"]["generation"],
        terminal.started_at
    );
    assert_eq!(
        before["terminal_program_status"]["session_started_at"],
        terminal.started_at
    );
    assert_eq!(before["terminal_program_status"]["revision"], 1);
    publisher.tick(&home).expect("auth activity");
    super::runtime::clear(&group.group_id, &actor.id).expect("clear terminal history");
    step();
    wait_until(|| temp.path().join("after-clear").exists());
    let repeated = observe(json!("blocked"), json!("auth"));
    assert_eq!(
        before["terminal_program_status"],
        repeated["terminal_program_status"]
    );
    publisher.tick(&home).expect("same report");
    step();
    observe(json!("blocked"), json!("permission"));
    publisher.tick(&home).expect("permission activity");
    step();
    let idle = observe(json!("idle"), json!(null));
    assert_eq!(idle["effective_working_state"], "waiting");
    assert!(!crate::ops::working_state::ready_for_mail_notice(
        &home,
        &group.group_id,
        &actor.id,
    ));
    publisher.tick(&home).expect("idle activity");

    controller::finish(&home, ShutdownMode::PreserveAgents, "keep".into()).expect("keep");
    controller::initialize(&home).expect("reattach owner");
    let kept = super::runtime::status(&group.group_id, &actor.id).expect("kept terminal");
    assert_eq!(kept.started_at, terminal.started_at);
    observe(json!("idle"), json!(null));
    step();
    observe(json!(null), json!(null));
    publisher.tick(&home).expect("clear activity");
    super::runtime::stop(&group.group_id, &actor.id).expect("stop");
    publisher.tick(&home).expect("stop activity");
    let fresh = start("import time; time.sleep(30)");
    assert_ne!(fresh.started_at, terminal.started_at);
    let after = observe(json!(null), json!(null));
    assert_eq!(after["running"], true);
    assert!(after.get("terminal_program_status").is_none());

    let events = cccc_core::ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
        .expect("events")
        .into_iter()
        .filter(|event| event.kind == "actor.activity")
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 5);
    let states = ["blocked", "blocked", "idle", ""];
    let waits = ["auth", "permission", "", ""];
    for (index, ((event, state), wait)) in events.iter().zip(states).zip(waits).enumerate() {
        assert_eq!(
            event
                .data
                .get("terminal_program_only")
                .and_then(serde_json::Value::as_bool),
            (index > 0).then_some(true),
        );
        let report = &event.data["actors"][0]["terminal_program_status"];
        assert_eq!(report["state"].as_str().unwrap_or_default(), state);
        assert_eq!(report["waiting_for"].as_str().unwrap_or_default(), wait);
        assert_eq!(report["session_started_at"], terminal.started_at);
        assert_eq!(report["revision"], index + 1);
        assert_eq!(report.as_object().expect("report").len(), 4);
    }
    assert!(
        events[4].data["actors"][0]
            .get("terminal_program_status")
            .is_none()
    );
    assert!(!events[4].data.contains_key("terminal_program_only"));
    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop controller");
}

#[test]
fn failed_pty_start_releases_owner_registration_for_immediate_retry() {
    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("init home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("PTY retry fixture", "").expect("group");
    let mut actor = Actor::new("agy-retry");
    actor.runtime = ActorRuntime::Antigravity;
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");

    let actor_ref = ActorRef {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        actor_created_at: actor.created_at.clone(),
        generation: None,
    };
    let make_launch = |cwd: std::path::PathBuf| PreparedLaunch::Pty {
        spec: cccc_runtime::LaunchSpec {
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
            runner: RunnerKind::Pty,
            command: vec!["/bin/sh".into(), "-c".into(), "exec sleep 30".into()],
            cwd,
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
            runtime: ActorRuntime::Antigravity,
            submit: ActorSubmit::Enter,
        },
        preamble: String::new(),
    };

    // Start fails with missing cwd; owner must release its reservation without Stop.
    let Err(err) = controller::start(
        &home,
        actor_ref.clone(),
        make_launch(temp.path().join("missing-cwd")),
    ) else {
        panic!("missing cwd must fail start");
    };
    assert!(!err.to_string().is_empty());

    // Immediately retrying the same actor with a valid cwd must succeed directly.
    let started = controller::start(&home, actor_ref, make_launch(temp.path().into()))
        .expect("retry start after failed PTY launch")
        .terminal
        .expect("running terminal");
    assert!(started.running);

    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop");
}

/// Runs `test` again in a child process that sees a stand-in `cccc` launcher, as an
/// installed CCCC would provide, and no provider state from the machine's own HOME.
fn with_fixture_launcher(test: &str) -> bool {
    const CHILD: &str = "CCCC_TEST_STARTUP_INPUT_LAUNCHER";
    if std::env::var(CHILD).ok().as_deref() == Some(test) {
        return false;
    }
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().expect("isolated process");
    let launcher = temp.path().join("cccc");
    std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("fixture launcher");
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700))
        .expect("launcher permissions");
    let filter = format!("session_owner::startup_input_tests::{test}");
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([filter.as_str(), "--exact", "--nocapture"])
        .env(CHILD, test)
        .env("CCCC_LAUNCHER_PATH", launcher)
        .env("HOME", temp.path().join("provider-home"))
        .env("USERPROFILE", temp.path().join("provider-home"))
        .output()
        .expect("isolated test");
    crate::ops::isolated_test::assert_one_passed(output, &filter);
    true
}

#[test]
fn antigravity_fresh_home_onboarding_gate_survives_keep_and_releases_after_wizard() {
    if with_fixture_launcher(
        "antigravity_fresh_home_onboarding_gate_survives_keep_and_releases_after_wizard",
    ) {
        return;
    }
    let temp = tempfile::tempdir().expect("isolated home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let actor_home = temp.path().join("agy-home");
    std::fs::create_dir_all(&actor_home).expect("actor home");
    let onboarding = actor_home.join(".gemini/antigravity-cli/cache/onboarding.json");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store
        .create("Antigravity startup fixture", "")
        .expect("group");
    let mut actor = Actor::new("agy1");
    actor.runtime = ActorRuntime::Antigravity;
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor.clone());
    store.save(&group).expect("save actor");
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("home lock")
        .expect("private home is unlocked");
    controller::initialize(&home).expect("controller");
    let actor_ref = ActorRef {
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        actor_created_at: actor.created_at.clone(),
        generation: None,
    };
    let mut env = std::collections::BTreeMap::new();
    env.insert("HOME".into(), actor_home.to_string_lossy().into_owned());
    env.insert(
        "USERPROFILE".into(),
        actor_home.to_string_lossy().into_owned(),
    );
    let script = r#"
import os, tty, time
from pathlib import Path
tty.setraw(0)
os.write(1, b'\x1b[?2004hWelcome to Antigravity CLI\r\nTerms of Service & Data Use\r\n[Previous] [Done]\r\n')
Path('painted').touch()
choice = os.read(0, 1)
Path('wizard_key').write_bytes(choice)
os.write(1, b'\x1b[2J\x1b[HTrust this workspace?\r\n> 1. Yes, trust\r\n2. No, exit\r\n')
Path('trust_ready').touch()
trust_choice = os.read(0, 1)
Path('trust_key').write_bytes(trust_choice)
os.write(1, '\x1b[2J\x1b[HAntigravity CLI 1.5.16\r\n──────────\r\n>\r\n──────────\r\n? for shortcuts\r\n'.encode())
Path('prompt_ready').touch()
data = b''
pasted = False
while True:
    byte = os.read(0, 1)
    if not byte:
        raise SystemExit(1)
    if byte in (b'\n', b'\r') and not pasted:
        payload = data.replace(b'\x1b[200~', b'').replace(b'\x1b[201~', b'').strip()
        Path('first').write_bytes(payload)
        break
    data += byte
    if data.endswith(b'\x1b[200~'):
        pasted = True
    elif data.endswith(b'\x1b[201~'):
        pasted = False
time.sleep(30)
"#;
    let terminal = controller::start(
        &home,
        actor_ref.clone(),
        PreparedLaunch::Pty {
            spec: cccc_runtime::LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
                cwd: temp.path().into(),
                env: env.clone(),
                cols: 80,
                rows: 24,
            },
            history: cccc_runtime::HistoryConfig {
                path: temp.path().join("agy-terminal.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            launch: cccc_runtime::ActorLaunch {
                runtime: ActorRuntime::Antigravity,
                submit: ActorSubmit::Enter,
            },
            preamble: String::new(),
        },
    )
    .expect("start antigravity terminal")
    .terminal
    .expect("terminal");
    assert!(terminal.startup_input_pending);
    wait_until(|| temp.path().join("painted").exists());

    let first = Event::new("chat.message", &group.group_id);
    cccc_core::ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &first)
        .expect("source event");
    let send = |event: &Event, text: &str| {
        controller::submit(
            &home,
            &group,
            &actor,
            std::slice::from_ref(event),
            text,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            None,
            None,
        )
        .expect("submit")
    };
    assert_eq!(send(&first, "Reply with OK")["outcome"], "not_written");
    assert!(
        !temp.path().join("wizard_key").exists(),
        "no business byte may enter the onboarding wizard"
    );

    // Owner maintenance preservation keeps the onboarding gate intact.
    controller::finish(&home, ShutdownMode::PreserveAgents, "keep".into()).expect("keep");
    controller::initialize(&home).expect("reconnect");
    let retained = super::runtime::status(&group.group_id, &actor.id).expect("retained status");
    assert_eq!(retained.started_at, terminal.started_at);
    assert!(retained.running && retained.startup_input_pending);
    assert_eq!(send(&first, "Reply with OK")["outcome"], "not_written");

    // Cross-shell onboarding write while wizard is still visible keeps input held.
    std::fs::create_dir_all(onboarding.parent().expect("cache dir")).expect("cache dir");
    std::fs::write(&onboarding, r#"{"onboardingComplete": true}"#).expect("write onboarding");
    assert_eq!(send(&first, "Reply with OK")["outcome"], "not_written");
    assert!(!temp.path().join("wizard_key").exists());

    // User advances wizard into workspace trust -> still held even with onboardingComplete=true.
    super::runtime::write(&group.group_id, &actor.id, b"\r").expect("user completes wizard");
    wait_until(|| temp.path().join("trust_ready").exists());
    assert_eq!(send(&first, "Reply with OK")["outcome"], "not_written");
    assert!(
        !temp.path().join("trust_key").exists(),
        "no business byte may answer the workspace trust prompt"
    );

    // User accepts workspace trust -> bordered chat input appears -> delivery succeeds once.
    super::runtime::write(&group.group_id, &actor.id, b"1").expect("user accepts trust");
    wait_until(|| temp.path().join("prompt_ready").exists());
    wait_until(|| send(&first, "Reply with OK")["outcome"] == "accepted");
    wait_until(|| {
        std::fs::read_to_string(temp.path().join("first")).is_ok_and(|text| text == "Reply with OK")
    });
    assert_eq!(
        std::fs::read(temp.path().join("wizard_key")).expect("wizard key"),
        b"\r"
    );
    assert_eq!(
        std::fs::read(temp.path().join("trust_key")).expect("trust key"),
        b"1"
    );
    super::runtime::stop(&group.group_id, &actor.id).expect("stop ready terminal");

    // Early exit before onboarding completes pauses auto-wake until explicit user Start.
    std::fs::remove_file(&onboarding).expect("reset fresh home");
    let mcp_path = actor_home.join(".gemini/config/mcp_config.json");
    std::fs::create_dir_all(mcp_path.parent().expect("mcp dir")).expect("mcp dir");
    std::fs::write(
        &mcp_path,
        r#"{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"disabled":false}}}"#,
    )
    .expect("mcp config");
    let settings_path = actor_home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(settings_path.parent().expect("settings dir")).expect("settings dir");
    std::fs::write(&settings_path, r#"{"showFeedbackSurvey":false}"#).expect("settings");
    let scope_url = temp.path().to_string_lossy().into_owned();
    let scope_key = "scope_agy".to_owned();
    group.active_scope_key = scope_key.clone();
    group.scopes.push(cccc_core::Scope {
        scope_key,
        url: scope_url,
        label: "workspace".into(),
        git_remote: String::new(),
    });
    group.actors[0].command = vec![
        "python3".into(),
        "-u".into(),
        "-c".into(),
        "import time; time.sleep(30)".into(),
    ];
    group.actors[0].env = env.clone();
    store.save(&group).expect("save actor for user start");
    actor = group.actors[0].clone();

    let closed = controller::start(
        &home,
        actor_ref,
        PreparedLaunch::Pty {
            spec: cccc_runtime::LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec![
                    "python3".into(),
                    "-u".into(),
                    "-c".into(),
                    "raise SystemExit(0)".into(),
                ],
                cwd: temp.path().into(),
                env,
                cols: 80,
                rows: 24,
            },
            history: cccc_runtime::HistoryConfig {
                path: temp.path().join("agy-closed.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            launch: cccc_runtime::ActorLaunch {
                runtime: ActorRuntime::Antigravity,
                submit: ActorSubmit::Enter,
            },
            preamble: String::new(),
        },
    )
    .expect("start exiting fresh antigravity")
    .terminal
    .expect("closed terminal");
    wait_until(|| {
        super::runtime::status(&group.group_id, &actor.id)
            .is_ok_and(|status| !status.running && status.startup_input_pending)
    });
    let exited = crate::ops::actor_runtime::reap_exited().expect("reap exited");
    assert!(
        exited
            .iter()
            .any(|status| status.group_id == group.group_id
                && status.started_at == closed.started_at)
    );
    crate::ops::actor_runtime::reconcile_exited(&home, exited).expect("reconcile exit");

    let list_paused = crate::handle_request(
        &home,
        &cccc_contracts::DaemonRequest {
            v: 1,
            op: "actor_list".into(),
            args: serde_json::json!({"group_id": group.group_id})
                .as_object()
                .expect("args")
                .clone(),
        },
    );
    assert!(list_paused.ok, "{:?}", list_paused.error);
    assert_eq!(
        list_paused.result["actors"][0]["runtime_confirmation_paused"],
        serde_json::json!(true),
        "early exit before onboarding must report runtime_confirmation_paused"
    );
    let auto_wake = crate::ops::actor_runtime::apply(&home, &group, &actor.id, "actor.start")
        .expect_err("automatic wake must remain paused");
    assert_eq!(auto_wake.code, "runtime_confirmation_paused");

    // Explicit user actor_start clears the pause and launches a fresh guarded terminal.
    let user_start = crate::handle_request(
        &home,
        &cccc_contracts::DaemonRequest {
            v: 1,
            op: "actor_start".into(),
            args: serde_json::json!({
                "group_id": group.group_id,
                "actor_id": actor.id,
                "by": "user",
            })
            .as_object()
            .expect("args")
            .clone(),
        },
    );
    assert!(user_start.ok, "{:?}", user_start.error);
    let restarted = super::runtime::status(&group.group_id, &actor.id).expect("restarted status");
    assert!(restarted.running);
    assert_ne!(restarted.started_at, closed.started_at);
    assert!(restarted.startup_input_pending);
    let list_running = crate::handle_request(
        &home,
        &cccc_contracts::DaemonRequest {
            v: 1,
            op: "actor_list".into(),
            args: serde_json::json!({"group_id": group.group_id})
                .as_object()
                .expect("args")
                .clone(),
        },
    );
    assert!(list_running.ok, "{:?}", list_running.error);
    assert_eq!(
        list_running.result["actors"][0]["runtime_confirmation_paused"],
        serde_json::json!(false)
    );
    controller::finish(&home, ShutdownMode::Stop, "stop".into()).expect("stop");
}
