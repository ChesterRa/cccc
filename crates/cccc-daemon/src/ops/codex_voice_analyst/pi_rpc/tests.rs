#![cfg(unix)]
use super::super::{ActorLaunchConfig, AnalystSession, LaunchConfig, process};
use super::*;
use cccc_contracts::{ActorRuntime, RuntimeMode};
use cccc_core::HomeLayout;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

struct Fixture {
    client: PiRpcClient,
    owner: super::super::ChildOwner,
    temp: tempfile::TempDir,
}
fn environment(root: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "HOME".into(),
            root.join("provider").to_string_lossy().into_owned(),
        ),
        (
            "PI_CODING_AGENT_DIR".into(),
            root.join("provider").to_string_lossy().into_owned(),
        ),
        (
            "CCCC_HOME".into(),
            root.join("cccc").to_string_lossy().into_owned(),
        ),
        (
            "PI_FIXTURE_WIRE".into(),
            root.join("wire.jsonl").to_string_lossy().into_owned(),
        ),
        (
            "PI_FIXTURE_DIRECTORY".into(),
            root.join("sessions").to_string_lossy().into_owned(),
        ),
        (
            "PI_FIXTURE_CLI".into(),
            root.join("cccc-cli").to_string_lossy().into_owned(),
        ),
    ])
}
fn executable(root: &Path) -> String {
    let file = root.join("pi");
    std::fs::write(&file, include_str!("fixture.py")).expect("write Pi executable fixture");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))
        .expect("make Pi fixture executable");
    std::fs::write(root.join("cccc-cli"), "#!/bin/sh\nexit 0\n")
        .expect("write fixture host executable");
    file.to_string_lossy().into_owned()
}
impl Fixture {
    fn new() -> Self {
        Self::for_purpose(SessionPurpose::VoiceAnalyst)
    }

    fn for_purpose(purpose: SessionPurpose) -> Self {
        let temp = tempfile::tempdir().expect("create isolated Pi fixture home");
        let command = vec![executable(temp.path())];
        let (owner, input, output) =
            process::spawn_piped_quiet(&command, temp.path(), &environment(temp.path()))
                .expect("spawn isolated Pi fixture");
        let client = PiRpcClient::new(
            input,
            output,
            "generation".into(),
            "fixture-session".into(),
            purpose,
        )
        .expect("open fixture RPC owner");
        Self {
            client,
            owner,
            temp,
        }
    }
    async fn stop(&self) {
        self.client.close().await;
        self.owner.stop().expect("stop owned Pi fixture process");
        assert!(!self.owner.running());
    }
}
async fn event(rx: &mut broadcast::Receiver<AnalystEvent>, method: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = rx.recv().await.expect("receive normalized fixture event");
            if event.message["method"] == method {
                return event.message;
            }
        }
    })
    .await
    .expect("event deadline")
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_and_secretary_can_start_pi_beside_cccc_without_exporting_its_directory() {
    const FIXTURE_ROOT: &str = "CCCC_TEST_PI_BESIDE_ROOT";
    let Some(root) = std::env::var_os(FIXTURE_ROOT).map(std::path::PathBuf::from) else {
        let temp = tempfile::tempdir().expect("isolated launcher fixture");
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "ops::codex_voice_analyst::pi_rpc::tests::chet_and_secretary_can_start_pi_beside_cccc_without_exporting_its_directory",
            ])
            .env_clear()
            .env("HOME", temp.path().join("provider"))
            .env("CODEX_HOME", temp.path().join("codex"))
            .env("CCCC_HOME", temp.path().join("ambient-cccc"))
            .env(FIXTURE_ROOT, temp.path())
            .env("CCCC_LAUNCHER_PATH", temp.path().join("install/cccc"))
            .output()
            .expect("isolated test process");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("running 1 test"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let installation = root.join("install");
    let project = root.join("project");
    let member_path = root.join("member-bin");
    for dir in [&installation, &project, &member_path] {
        std::fs::create_dir(dir).expect("create fixture directory");
    }
    let pi = executable(&installation);
    let launcher = installation.join("cccc");
    std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("CCCC fixture executable");
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700))
        .expect("executable launcher");
    std::os::unix::fs::symlink("/usr/bin/python3", member_path.join("python3"))
        .expect("provide interpreter on the member PATH");
    let home = HomeLayout::from_path(root.join("cccc")).expect("fixture home");
    home.initialize().expect("initialize");
    let workspace =
        cccc_core::voice_secretary::SecretaryTaskStore::new(home.clone()).runtime_workspace();
    std::fs::create_dir_all(&workspace).expect("Secretary workspace");
    let mut env = environment(&root);
    env.remove("CCCC_HOME");
    env.remove("PI_FIXTURE_CLI");
    env.insert("PATH".into(), member_path.to_string_lossy().into_owned());
    let config = LaunchConfig {
        workdir: project,
        runtime: ActorRuntime::Pi,
        runtime_mode: RuntimeMode::Default,
        command: vec!["pi".into()],
        environment: env,
        resume_thread_id: None,
        grok_resume_workspace_path: None,
    };
    let (_tx, cancel) = tokio::sync::watch::channel(false);
    for secretary in [false, true] {
        let session = if secretary {
            AnalystSession::launch_secretary(
                &home,
                LaunchConfig {
                    workdir: workspace.clone(),
                    ..config.clone()
                },
                cancel.clone(),
                "synthetic-fixture-grant",
            )
            .await
        } else {
            AnalystSession::launch(&home, config.clone()).await
        }
        .expect("launch adjacent Pi fixture");
        assert!(session.process_running());
        let process = format!("/proc/{}", session.process_id().expect("Pi fixture PID"));
        let arguments = std::fs::read(format!("{process}/cmdline")).expect("Pi fixture arguments");
        assert!(
            arguments
                .split(|byte| *byte == 0)
                .any(|arg| arg == pi.as_bytes())
        );
        let environment =
            std::fs::read(format!("{process}/environ")).expect("Pi fixture environment");
        let path = environment
            .split(|byte| *byte == 0)
            .find_map(|entry| entry.strip_prefix(b"PATH="))
            .expect("Pi fixture PATH");
        let path = std::str::from_utf8(path).expect("UTF-8 fixture PATH");
        let paths = std::env::split_paths(path).collect::<Vec<_>>();
        assert_eq!(&paths[1..], std::slice::from_ref(&member_path));
        assert_eq!(
            std::fs::read_link(paths[0].join("cccc")).expect("private entry"),
            launcher
        );
        let mcp = home
            .daemon_dir()
            .join("pi-managed")
            .join(session.generation())
            .join("cccc.mjs");
        let mcp = std::fs::read_to_string(mcp).expect("generated Pi MCP config");
        let expected_home = serde_json::to_string(home.root()).expect("serialize CCCC home");
        assert!(mcp.contains(&format!("\"CCCC_HOME\":{expected_home}")));
        session
            .stop(session.generation())
            .await
            .expect("stop fixture");
    }
}

#[tokio::test]
async fn only_chet_accepts_pi_slash_expansion_without_extra_commands() {
    for purpose in [
        SessionPurpose::VoiceAnalyst,
        SessionPurpose::Actor,
        SessionPurpose::VoiceSecretary,
    ] {
        let f = Fixture::for_purpose(purpose);
        let mut events = f.client.subscribe();
        let result = f
            .client
            .start_prompt("fixture-session", "d", "/tpl hello", &[])
            .await;
        if purpose == SessionPurpose::VoiceAnalyst {
            let completed = event(&mut events, "turn/completed").await;
            let turn = &completed["params"]["turn"];
            assert_eq!(turn["id"], result.expect("admit the expanded Chet prompt"));
            assert_eq!(turn["status"], "completed");
        } else {
            assert!(result.is_err());
            event(&mut events, MANAGED_AGENT_DISCONNECTED_METHOD).await;
        }
        let wire =
            std::fs::read_to_string(f.temp.path().join("wire.jsonl")).expect("read Pi commands");
        assert_eq!(
            serde_json::from_str::<Value>(&wire).expect("only the prompt was sent"),
            json!({"type":"prompt"})
        );
        f.stop().await;
    }
}

fn source(mode: &str) -> cccc_contracts::Event {
    let mut event = cccc_contracts::Event::new("chat.message", "pi-group");
    event.data.insert("message_mode".into(), json!(mode));
    event
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_separates_a_chat_refusal_from_the_empty_session_exception() {
    use crate::ops::runtime_session::native_acp::PromptReceipt;
    for (prompt, mode, fresh, rejected) in [
        ("refuse-preflight", "send", true, true),
        ("refuse-preflight", "request_reply", true, true),
        ("refuse-preflight", "mail", true, false),
        ("refuse-preflight", "send", false, true),
        ("refuse-preflight", "send+request_reply", true, true),
        ("refuse-preflight", "send+mail", true, false),
        ("refuse-preflight", "", true, false),
        ("refuse-missing", "send", true, false),
        ("refuse-string", "send", true, false),
        ("refuse-null", "send", true, false),
        ("refuse-started", "send", true, false),
        ("refuse-late", "send", true, false),
        ("refuse-other-id", "send", true, false),
        ("refuse-wrong-command", "send", true, false),
        ("refuse-history", "send", true, true),
        ("handled", "send", true, false),
        ("queued", "send", true, false),
    ] {
        let mut f = Fixture::for_purpose(SessionPurpose::Actor);
        let dir = f.temp.path().join("sessions");
        std::fs::create_dir_all(&dir).expect("session directory");
        let path = f.temp.path().join("receipt.json");
        let id = "fixture-session";
        cccc_core::fs::write_json(
            &path,
            &json!({
                "provider_session_id":id, "transport":"pi_rpc", "attempted":false,
                "session_file":dir.join("fixture_fixture-session.jsonl"),
            }),
        )
        .expect("receipt");
        f.client
            .set_prompt_receipt(PromptReceipt::actor(path.clone(), id.into(), false), fresh);
        let sources: Vec<_> = mode
            .split('+')
            .filter(|s| !s.is_empty())
            .map(source)
            .collect();
        let error = f
            .client
            .start_prompt(id, "event", prompt, &sources)
            .await
            .expect_err(prompt);
        assert_eq!(
            PiPromptRejected::confirmed(&error),
            rejected,
            "{prompt} {mode}"
        );
        assert!(!error.to_string().contains("private fixture"));
        let keep = !fresh || prompt != "refuse-preflight";
        assert_eq!(f.client.resumable(), keep, "{prompt}");
        let disk: Value = cccc_core::fs::read_json(&path).expect("receipt");
        assert_eq!(disk["attempted"], keep, "{prompt}");
        f.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_accepted_handled_queued_and_provider_failure_do_not_fake_success() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    assert!(
        f.client
            .start_prompt("fixture-session", "handled", "handled", &[])
            .await
            .is_err()
    );
    let failed = f
        .client
        .start_prompt("fixture-session", "failed", "failed", &[])
        .await
        .expect("admit failing provider fixture turn");
    let final_event = event(&mut events, "turn/completed").await;
    assert_eq!(final_event["params"]["turn"]["id"], failed);
    assert_eq!(final_event["params"]["turn"]["status"], "failed");
    assert!(
        !final_event
            .to_string()
            .contains("private fixture provider error")
    );
    assert!(
        f.client
            .start_prompt("fixture-session", "queued", "queued", &[])
            .await
            .is_err()
    );
    event(&mut events, MANAGED_AGENT_DISCONNECTED_METHOD).await;
    assert!(!f.client.running());
    assert!(events.try_recv().is_err()); // foreign settlement cannot complete queued owner
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_pending_acceptance_and_exact_turn_cancellation_clear_queue_before_abort() {
    let f = Fixture::new();
    let pending = f
        .client
        .start_prompt("fixture-session", "pending", "accepted-only", &[]);
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut pending)
            .await
            .is_err()
    );
    assert!(
        f.client
            .cancel_input("fixture-session", Some("pending"))
            .await
            .expect("cancel pending fixture input")
            .is_some()
    );
    assert_eq!(
        pending
            .await
            .expect_err("pending admission must be interrupted")
            .kind(),
        io::ErrorKind::Interrupted
    );
    let mut events = f.client.subscribe();
    let id = f
        .client
        .start_prompt("fixture-session", "hold", "hold", &[])
        .await
        .expect("admit held fixture turn");
    assert_eq!(
        f.client
            .cancel("fixture-session", "old-turn")
            .await
            .expect_err("stale turn cancellation must fail")
            .kind(),
        io::ErrorKind::NotFound
    );
    f.client
        .cancel("fixture-session", &id)
        .await
        .expect("cancel exact held fixture turn");
    assert_eq!(
        event(&mut events, "turn/completed").await["params"]["turn"]["status"],
        "interrupted"
    );
    let wire = std::fs::read_to_string(f.temp.path().join("wire.jsonl"))
        .expect("read cancellation wire fixture");
    let types: Vec<String> = wire
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).expect("decode fixture wire JSON")["type"]
                .as_str()
                .expect("fixture wire event has a type")
                .into()
        })
        .collect();
    assert_eq!(
        types,
        [
            "prompt",
            "clear_queue",
            "abort",
            "prompt",
            "clear_queue",
            "abort"
        ]
    );
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_read_retires_expired_dialogs() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    f.client
        .start_prompt("fixture-session", "expired", "dialog-expired", &[])
        .await
        .expect("admit turn with an already expired dialog");
    let approval = event(&mut events, "cccc/approvalRequired").await;
    let expired = approval["params"]["request_id"]
        .as_str()
        .expect("expired request token");

    assert!(f.client.permissions().is_empty());
    assert!(
        f.client
            .permissions
            .lock()
            .expect("visible dialogs")
            .is_empty()
    );
    assert_eq!(
        f.client
            .respond_interaction(expired, json!({"value":"one"}))
            .await
            .expect_err("expired request cannot be answered")
            .kind(),
        io::ErrorKind::NotFound,
    );
    assert!(f.client.running());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_only_live_dialogs_count_against_identity_and_capacity() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    for (prompt, expired_count) in [("dialog-expired-reuse", 1), ("dialog-expired-burst", 65)] {
        let turn = f
            .client
            .start_prompt("fixture-session", prompt, prompt, &[])
            .await
            .expect("admit turn with expired dialog history");
        for _ in 0..expired_count {
            event(&mut events, "cccc/approvalRequired").await;
        }
        let approval = event(&mut events, "cccc/approvalRequired").await;
        let token = approval["params"]["request_id"]
            .as_str()
            .expect("live token");
        let visible = f.client.permissions();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0]["request_id"], token);
        assert_eq!(visible[0]["title"], "Fixture choice");
        f.client
            .respond_interaction(token, json!({"value":"one"}))
            .await
            .expect("no-deadline dialog can still be answered");
        let done = event(&mut events, "turn/completed").await;
        assert_eq!(done["params"]["turn"]["id"], turn);
        assert_eq!(done["params"]["turn"]["status"], "completed");
        assert!(f.client.permissions().is_empty());
    }
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_interaction_tokens_reject_cancelled_provider_id_reuse() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    let old = f
        .client
        .start_prompt("fixture-session", "old", "dialog-old", &[])
        .await
        .expect("admit first dialog fixture turn");
    let old_approval = event(&mut events, "cccc/approvalRequired").await;
    assert_eq!(old_approval["params"]["turnId"], old);
    let old_token = f.client.permissions()[0]["request_id"]
        .as_str()
        .expect("old permission has an opaque request token")
        .to_owned();
    assert_eq!(old_approval["params"]["request_id"], old_token);
    f.client
        .cancel("fixture-session", &old)
        .await
        .expect("cancel old dialog fixture turn");
    let new = f
        .client
        .start_prompt("fixture-session", "new", "dialog-new", &[])
        .await
        .expect("admit replacement dialog fixture turn");
    let new_approval = event(&mut events, "cccc/approvalRequired").await;
    assert_eq!(new_approval["params"]["turnId"], new);
    let new_token = f.client.permissions()[0]["request_id"]
        .as_str()
        .expect("new permission has an opaque request token")
        .to_owned();
    assert_eq!(new_approval["params"]["request_id"], new_token);
    assert_ne!(new_token, old_token);
    assert_eq!(
        f.client
            .respond_interaction(&old_token, json!({"value":"one"}))
            .await
            .expect_err("cancelled token must be rejected")
            .kind(),
        io::ErrorKind::NotFound
    );
    assert!(
        f.client
            .respond_interaction(&new_token, json!({"value":"invalid"}))
            .await
            .is_err()
    );
    f.client
        .respond_interaction(&new_token, json!({"value":"one","id":"forged"}))
        .await
        .expect("send valid current dialog choice");
    loop {
        let done = event(&mut events, "turn/completed").await;
        if done["params"]["turn"]["id"] == new {
            assert_eq!(done["params"]["turn"]["status"], "completed");
            break;
        }
    }
    assert!(f.client.permissions().is_empty());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_foreign_live_user_record_invalidates_instead_of_claiming_owner() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    assert!(
        f.client
            .start_prompt("fixture-session", "owned", "foreign", &[])
            .await
            .is_err()
    );
    event(&mut events, MANAGED_AGENT_DISCONNECTED_METHOD).await;
    assert!(!f.client.running());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_actor_and_secretary_share_control_but_not_receipt_authority() {
    let temp = tempfile::tempdir().expect("create isolated Actor and Secretary home");
    let home =
        HomeLayout::from_path(temp.path().join("cccc")).expect("resolve isolated host layout");
    home.initialize().expect("initialize isolated host layout");
    let program = executable(temp.path());
    let env = environment(temp.path());
    let group = cccc_core::GroupStore::new(home.clone())
        .expect("open fixture Group store")
        .create("Pi fixture", "")
        .expect("create Actor fixture Group")
        .group_id;
    // The launch PATH leads with a directory of its own, so a restart can change PATH alone.
    let search_path = std::env::var("PATH").unwrap_or_default();
    let launches = temp.path().join("launches.jsonl");
    let config = |bin: &str| {
        let mut environment = env.clone();
        environment.insert(
            "PATH".into(),
            format!("{}:{search_path}", temp.path().join(bin).display()),
        );
        environment.insert(
            "PI_FIXTURE_LAUNCHES".into(),
            launches.to_string_lossy().into_owned(),
        );
        ActorLaunchConfig {
            member_environment: Default::default(),
            workdir: temp.path().into(),
            group_id: group.clone(),
            actor_id: "pi-actor".into(),
            runtime: ActorRuntime::Pi,
            runtime_mode: RuntimeMode::Default,
            command: vec![program.clone()],
            environment,
        }
    };
    let actor = AnalystSession::launch_actor(&home, config("bin"))
        .await
        .expect("launch controlled Pi Actor fixture");
    assert!(actor.structured_only());
    assert!(!actor.tui_ready());
    assert!(!actor.resumable());
    let old_generation = actor.generation().to_owned();
    let id = actor.thread_id().to_owned();
    let mut events = actor.subscribe();
    // The user can retry the same message in the same process. Both attempts
    // reach Pi, and neither creates a phantom conversation.
    for _ in 0..2 {
        let refusal = actor
            .start_turn_with_sources(
                actor.generation(),
                "delivery",
                "refuse-preflight",
                &[source("send")],
            )
            .await
            .expect_err("first prompt refused");
        assert!(PiPromptRejected::confirmed(&refusal));
        assert!(!actor.resumable());
    }
    actor
        .start_turn(actor.generation(), "delivery", "normal")
        .await
        .expect("start Actor fixture delivery");
    event(&mut events, "turn/completed").await;
    assert!(actor.resumable());
    let refusal = actor
        .start_turn_with_sources(
            actor.generation(),
            "next",
            "refuse-preflight",
            &[source("send")],
        )
        .await
        .expect_err("existing history");
    assert!(PiPromptRejected::confirmed(&refusal));
    assert!(actor.resumable());
    actor
        .stop(actor.generation())
        .await
        .expect("stop Actor fixture before restore");
    // A restart whose PATH alone changed reopens the saved session file in a Pi
    // process that runs with the new PATH.
    let resumed = AnalystSession::launch_actor(&home, config("moved-bin"))
        .await
        .expect("restore controlled Pi Actor fixture");
    assert_eq!(resumed.thread_id(), id);
    assert!(resumed.thread_resumed);
    let recorded: Vec<Value> = std::fs::read_to_string(&launches)
        .expect("read Pi fixture launches")
        .lines()
        .map(|line| serde_json::from_str(line).expect("decode Pi fixture launch"))
        .collect();
    assert_eq!(recorded.len(), 2);
    let moved = temp.path().join("moved-bin");
    let on_moved = |launch: &Value| {
        std::env::split_paths(launch["path"].as_str().expect("launch PATH")).any(|dir| dir == moved)
    };
    assert!(!on_moved(&recorded[0]));
    assert!(on_moved(&recorded[1]));
    let argv: Vec<&str> = recorded[1]["argv"]
        .as_array()
        .expect("launch argv")
        .iter()
        .map(|arg| arg.as_str().expect("argument"))
        .collect();
    let file = argv
        .windows(2)
        .find_map(|pair| (pair[0] == "--session").then_some(pair[1]))
        .expect("the restore reopens the saved session file");
    let header: Value = serde_json::from_str(
        std::fs::read_to_string(file)
            .expect("read saved Pi session")
            .lines()
            .next()
            .expect("session header"),
    )
    .expect("decode session header");
    assert_eq!(header["id"], id.as_str());
    assert!(
        resumed
            .start_turn(&old_generation, "late", "normal")
            .await
            .is_err()
    );
    let mut resumed_events = resumed.subscribe();
    resumed
        .start_turn(resumed.generation(), "restored-choice", "dialog-new")
        .await
        .expect("start a timed dialog in the replacement");
    let approval = event(&mut resumed_events, "cccc/approvalRequired").await;
    let token = approval["params"]["request_id"]
        .as_str()
        .expect("replacement dialog token");
    assert_eq!(resumed.permissions()[0]["request_id"], token);
    assert!(
        resumed
            .respond_interaction(&old_generation, token, json!({"value":"one"}))
            .await
            .is_err()
    );
    assert_eq!(resumed.permissions()[0]["request_id"], token);
    resumed
        .respond_interaction(resumed.generation(), token, json!({"value":"one"}))
        .await
        .expect("answer before the deadline in the current generation");
    event(&mut resumed_events, "turn/completed").await;
    assert!(resumed.permissions().is_empty());
    resumed
        .stop(resumed.generation())
        .await
        .expect("stop restored Pi Actor fixture");
    let store = cccc_core::voice_secretary::SecretaryTaskStore::new(home.clone());
    std::fs::create_dir_all(store.runtime_workspace()).expect("create Secretary fixture workspace");
    let analyst_file = home.daemon_dir().join("codex_voice_analyst.json");
    let analyst_receipt = json!({"thread_id":"unrelated","materialized":false});
    cccc_core::fs::write_json(&analyst_file, &analyst_receipt)
        .expect("write unrelated Analyst receipt fixture");
    let (_tx, cancel) = tokio::sync::watch::channel(false);
    let mut secretary_env = env;
    secretary_env.remove("CCCC_HOME");
    let secretary = AnalystSession::launch_secretary(
        &home,
        LaunchConfig {
            workdir: store.runtime_workspace(),
            runtime: ActorRuntime::Pi,
            runtime_mode: RuntimeMode::Default,
            command: vec![program],
            environment: secretary_env,
            resume_thread_id: None,
            grok_resume_workspace_path: None,
        },
        cancel,
        "synthetic-fixture-grant",
    )
    .await
    .expect("launch controlled Pi Secretary fixture");
    let mut events = secretary.subscribe();
    secretary
        .start_turn(secretary.generation(), "group-a", "normal")
        .await
        .expect("start first Group Secretary fixture turn");
    event(&mut events, "turn/completed").await;
    secretary
        .start_turn(secretary.generation(), "group-b", "normal")
        .await
        .expect("start second Group Secretary fixture turn");
    event(&mut events, "turn/completed").await;
    assert!(secretary.process_running());
    assert_eq!(
        cccc_core::fs::read_json::<Value>(&analyst_file)
            .expect("read unrelated Analyst receipt after Secretary turns"),
        analyst_receipt
    );
    let paths = secretary.cleanup_paths.clone();
    secretary
        .stop(secretary.generation())
        .await
        .expect("stop owned Secretary fixture");
    assert!(paths.iter().all(|path| !path.exists()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_late_preflight_dialogs_are_declined_during_queue_clear_and_abort() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    let turn = f
        .client
        .start_prompt("fixture-session", "hold-late", "hold-late", &[])
        .await
        .expect("admit late-dialog fixture turn");
    f.client
        .cancel("fixture-session", &turn)
        .await
        .expect("cancel late-dialog fixture turn");
    assert_eq!(
        event(&mut events, "turn/completed").await["params"]["turn"]["status"],
        "interrupted"
    );
    assert!(f.client.permissions().is_empty());
    f.client
        .request("get_state", json!({}), Duration::from_secs(3))
        .await
        .expect("confirm fixture protocol remains responsive after cancellation");
    let wire = std::fs::read_to_string(f.temp.path().join("wire.jsonl"))
        .expect("read late-dialog wire fixture");
    assert_eq!(wire.matches("extension_ui_response").count(), 2);
    assert!(
        wire.find("extension_ui_response")
            .expect("late dialog cancellation was written")
            < wire.find("abort").expect("abort command was written")
    );
    assert!(f.client.running());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_idle_abort_ack_does_not_release_an_unsettled_prompt_preflight() {
    let f = Fixture::new();
    let mut events = f.client.subscribe();
    let turn = f
        .client
        .start_prompt("fixture-session", "preflight", "preflight-dialog", &[])
        .await
        .expect("admit unsettled preflight dialog");
    assert_eq!(
        f.client
            .cancel("fixture-session", &turn)
            .await
            .expect_err("idle preflight abort must invalidate the session")
            .kind(),
        io::ErrorKind::BrokenPipe
    );
    event(&mut events, MANAGED_AGENT_DISCONNECTED_METHOD).await;
    assert!(!f.client.running());
    assert!(f.client.permissions().is_empty());
    assert!(
        f.client
            .start_prompt("fixture-session", "replacement", "normal", &[])
            .await
            .is_err()
    );
    let wire = std::fs::read_to_string(f.temp.path().join("wire.jsonl"))
        .expect("read preflight cancellation wire fixture");
    assert_eq!(wire.matches("\"prompt\"").count(), 1);
    f.stop().await;
}
