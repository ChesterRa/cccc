use super::*;
use cccc_client::DaemonClient;
use cccc_contracts::RuntimeMode;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn all_structured_adapters_run_fixed_tasks_without_analyst_authority() {
    const CHILD: &str = "CCCC_SECRETARY_STRUCTURED_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let temp = tempfile::tempdir().expect("launcher");
        let launcher = temp.path().join("cccc");
        std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("launcher");
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).expect("mode");
        for runtime in [
            "antigravity",
            "copilot",
            "devin",
            "auggie",
            "kimi",
            "kiro",
            "hermes",
            "droid",
            "claude",
            "grok",
            "opencode",
            "kilo",
        ] {
            let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args(["--exact", "ops::voice_secretary::tests::structured_fixture_tests::all_structured_adapters_run_fixed_tasks_without_analyst_authority", "--nocapture"])
            .env(CHILD, runtime).env("CCCC_LAUNCHER_PATH", &launcher)
            .output().expect("isolated fixture");
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }
    for (runtime, program) in [
        (ActorRuntime::Antigravity, "agy"),
        (ActorRuntime::Copilot, "copilot"),
        (ActorRuntime::Devin, "devin"),
        (ActorRuntime::Auggie, "auggie"),
        (ActorRuntime::Kimi, "kimi"),
        (ActorRuntime::Kiro, "kiro-cli"),
        (ActorRuntime::Hermes, "hermes"),
        (ActorRuntime::Droid, "droid"),
        (ActorRuntime::Claude, "claude"),
        (ActorRuntime::Grok, "grok"),
        (ActorRuntime::Opencode, "opencode"),
        (ActorRuntime::Kilo, "kilo"),
    ] {
        if serde_json::to_value(runtime).expect("runtime").as_str()
            != std::env::var(CHILD).ok().as_deref()
        {
            continue;
        }
        let temp = tempfile::Builder::new()
            .prefix("cccc-s-")
            .tempdir_in("/tmp")
            .expect("fixture");
        let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
        home.initialize().expect("init");
        let executable = temp.path().join(program);
        let script = include_str!("structured_fixture.py");
        std::fs::write(&executable, script).expect("provider fixture");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .expect("mode");
        let events = temp.path().join("events");
        std::fs::create_dir(&events).expect("events");
        let provider = temp.path().join("provider");
        std::fs::create_dir(&provider).expect("provider");
        let mode = if runtime.supports_acp_mode() {
            RuntimeMode::Acp
        } else {
            RuntimeMode::Default
        };
        // Antigravity runs its fixture `agy` like any other native ACP program.
        let command = vec![executable.to_string_lossy().into_owned()];
        let profiles = ProfileStore::new(home.clone()).expect("profiles");
        let profile=profiles.upsert(json!({"name":"Offline structured Secretary","runtime":runtime,"runtime_mode":mode,"command":command}).as_object().expect("profile").clone(),None).expect("profile");
        let environment = json!({"HOME":provider,"CODEX_HOME":provider.join("codex"),"CLAUDE_CONFIG_DIR":provider.join("claude"),"GROK_HOME":provider.join("grok"),"HERMES_HOME":provider.join("hermes"),"XDG_CONFIG_HOME":provider.join("config"),"XDG_DATA_HOME":provider.join("data"),"FIXTURE_HOME":home.root(),"FIXTURE_EVENTS":events,"SECRETARY_FIXTURE_RUNTIME":serde_json::to_value(runtime).expect("runtime")});
        profiles
            .update_secrets(
                profile["id"].as_str().expect("id"),
                environment.as_object().expect("env"),
                &[],
                false,
            )
            .expect("isolated environment");
        let groups = GroupStore::new(home.clone()).expect("groups");
        let a = groups.create("A", "").expect("A").group_id;
        let b = groups.create("B", "").expect("B").group_id;
        for (group, text) in [(&a, "# Alice 42\n"), (&b, "# Bob 75\n")] {
            request(
                &home,
                "assistant_voice_document_save",
                json!({"group_id":group,"document_path":"notes.md","content":text}),
            )
            .expect("document");
        }
        // An unrelated Analyst receipt must survive every Secretary session.
        let analyst_path = home.daemon_dir().join("codex_voice_analyst.json");
        let analyst_receipt = json!({"thread_id":"unrelated-analyst","materialized":false});
        cccc_core::fs::write_json(&analyst_path, &analyst_receipt).expect("Analyst baseline");
        request(
            &home,
            "voice_secretary_settings_update",
            json!({"settings":{"profile_id":profile["id"]}}),
        )
        .expect("configure");
        let daemon = tokio::spawn(crate::server::run(home.clone()));
        wait_until(|| crate::DaemonPaths::new(home.clone()).address.exists()).await;
        let client = DaemonClient::new(home.clone());
        let jobs = SecretaryTaskStore::new(home.clone());
        for (index, (group, text, path, kind)) in [
            (&a, "A source", "notes.md", "document"),
            (&b, "B question", "", "ask"),
            (&b, "B source", "notes.md", "document"),
            (&a, "A return", "notes.md", "document"),
            (&a, "Improve this", "", "prompt"),
            (&a, "HOLD pending admission", "", "ask"),
            (&a, "DISCONNECT uncertain", "", "ask"),
        ]
        .into_iter()
        .enumerate()
        {
            let operation = if kind == "prompt" {
                "assistant_voice_input_append"
            } else {
                "assistant_voice_document_instruction"
            };
            let args = if kind == "prompt" {
                json!({"group_id":group,"kind":"prompt_refine","request_id":"fixture-prompt","input_append_id":format!("source-{index}"),"composer_text":text,"composer_snapshot_hash":"fixture-hash"})
            } else {
                json!({"group_id":group,"instruction":text,"document_path":path,"input_append_id":format!("source-{index}")})
            };
            let reply = client
                .call(&DaemonRequest {
                    v: 1,
                    op: operation.into(),
                    args: args.as_object().expect("args").clone(),
                })
                .await
                .expect("source");
            assert!(reply.ok, "{runtime:?}: source rejected");
            let id = reply.result["secretary_task_id"].as_str().expect("task");
            let waiting_since = tokio::time::Instant::now();
            let mut traced = false;
            wait_until(|| {
                if waiting_since.elapsed() > Duration::from_secs(10) && !traced {
                    traced = true;
                    eprintln!(
                        "startup trace: {}",
                        std::fs::read_to_string(events.join("startup-trace.jsonl"))
                            .unwrap_or_default()
                    );
                    if let Ok(t) = jobs.load(id) {
                        eprintln!("task phase {:?}, diagnostic {}", t.phase, t.diagnostic);
                    }
                }
                if let Ok(task) = jobs.load(id) {
                    assert!(
                        task.phase != SecretaryTaskPhase::Failed,
                        "{runtime:?} startup failed: {}",
                        task.diagnostic
                    );
                }
                events.join(id).exists()
            })
            .await;
            if text.contains("HOLD") {
                let cancelled = client
                    .call(&DaemonRequest {
                        v: 1,
                        op: "voice_secretary_task_cancel".into(),
                        args: json!({"group_id":group,"task_id":id})
                            .as_object()
                            .expect("args")
                            .clone(),
                    })
                    .await
                    .expect("cancel");
                assert!(cancelled.ok);
                wait_until(|| {
                    if let Ok(t) = jobs.load(id) {
                        assert!(
                            !matches!(
                                t.phase,
                                SecretaryTaskPhase::Failed | SecretaryTaskPhase::Unconfirmed
                            ),
                            "{runtime:?} task {index} failed as {:?}: {}",
                            t.phase,
                            t.diagnostic
                        );
                    }
                    jobs.load(id).is_ok_and(|t| {
                        t.phase == SecretaryTaskPhase::Cancelled && t.cleanup_confirmed
                    })
                })
                .await;
            } else if text.contains("DISCONNECT") && runtime != ActorRuntime::Claude {
                wait_until(|| {
                    jobs.load(id).is_ok_and(|t| {
                        t.phase == SecretaryTaskPhase::Unconfirmed && t.cleanup_confirmed
                    })
                })
                .await;
                assert!(jobs.successor(id).expect("no replay").is_none());
            } else {
                let waiting_since = tokio::time::Instant::now();
                let mut traced = false;
                wait_until(|| {
                    if waiting_since.elapsed() > Duration::from_secs(10) && !traced {
                        traced = true;
                        eprintln!(
                            "completion trace: {}",
                            std::fs::read_to_string(events.join("startup-trace.jsonl"))
                                .unwrap_or_default()
                        );
                        if let Ok(t) = jobs.load(id) {
                            eprintln!(
                                "task phase {:?}, receipt {:?}, cleanup {}, diagnostic {}",
                                t.phase,
                                t.receipt.as_ref().map(|r| r.status),
                                t.cleanup_confirmed,
                                t.diagnostic
                            );
                        }
                    }
                    jobs.load(id).is_ok_and(|t| {
                        t.phase == SecretaryTaskPhase::Done
                            && t.cleanup_confirmed
                            && !t.projected_at.is_empty()
                    })
                })
                .await;
            }
            let task = jobs.load(id).expect("task");
            assert!(
                !task.isolated_document_writes,
                "trusted native Runtime cannot imply sandbox proof"
            );
            let evidence: Value =
                cccc_core::fs::read_json(&events.join(id)).expect("identity receipt");
            assert_eq!(evidence["group_id"], *group);
            assert!(
                evidence["cwd"]
                    .as_str()
                    .expect("cwd")
                    .ends_with("voice-secretary/workspace")
            );
            assert_eq!(
                cccc_core::fs::read_json::<Value>(&analyst_path).expect("Analyst unchanged"),
                analyst_receipt
            );
        }
        let completed = jobs.list().expect("tasks");
        let sessions: std::collections::HashSet<_> =
            completed.iter().map(|t| t.thread_id.clone()).collect();
        assert_eq!(
            sessions.len(),
            2,
            "{runtime:?}: normal tasks share one session; cancellation replaces it"
        );
        for group in [&a, &b] {
            assert!(
                groups
                    .load(group)
                    .expect("no secretary Actor")
                    .actors
                    .is_empty()
            );
            let file = completed
                .iter()
                .find(|t| t.target.group_id == *group && t.document_file.is_some())
                .expect("doc task")
                .document_file
                .as_ref()
                .expect("file");
            let content = std::fs::read_to_string(file).expect("document");
            assert!(content.contains(if group == &a { "Alice 42" } else { "Bob 75" }));
            assert!(!content.contains(if group == &a { "Bob 75" } else { "Alice 42" }));
        }
        if runtime == ActorRuntime::Claude {
            profiles
                .update_secrets(
                    profile["id"].as_str().expect("id"),
                    json!({"SECRETARY_FIXTURE_REJECT_LAUNCH":"1"})
                        .as_object()
                        .expect("patch"),
                    &[],
                    false,
                )
                .expect("reject fixture launch");
            let result=client.call(&DaemonRequest{v:1,op:"assistant_voice_document_instruction".into(),args:json!({"group_id":a,"instruction":"Rejected launch fixture","input_append_id":"rejected-launch"}).as_object().expect("args").clone()}).await.expect("accepted source");
            assert!(result.ok);
            let id = result.result["secretary_task_id"].as_str().expect("task");
            wait_until(|| {
                jobs.load(id)
                    .is_ok_and(|t| t.phase == SecretaryTaskPhase::Failed && t.cleanup_confirmed)
            })
            .await;
            assert!(
                events.join("rejected-without-control").exists(),
                "only the record of the stopped job was left"
            );
        }
        client
            .call(&DaemonRequest {
                v: 1,
                op: "shutdown".into(),
                args: serde_json::Map::new(),
            })
            .await
            .expect("shutdown");
        tokio::time::timeout(Duration::from_secs(10), daemon)
            .await
            .expect("bounded shutdown")
            .expect("daemon task")
            .expect("daemon");
        if runtime == ActorRuntime::Claude {
            // Fixture control services allow straggling kill/list readers, then exit.
            tokio::time::sleep(Duration::from_millis(700)).await;
            let settings_dir = home.daemon_dir().join("claude-managed");
            assert_eq!(
                std::fs::read_dir(settings_dir)
                    .expect("settings directory")
                    .count(),
                0,
                "task settings are retired after cleanup"
            );
        }
        eprintln!(
            "offline Secretary {runtime:?}: Doc/Ask/Prompt, A-B-A, cancel, isolated receipts passed"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_refusal_fails_the_task_with_the_steps_before_any_prompt() {
    const CHILD: &str = "CCCC_SECRETARY_SIGN_IN_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let temp = tempfile::tempdir().expect("launcher");
        let launcher = temp.path().join("cccc");
        std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("launcher");
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args(["--exact", "ops::voice_secretary::tests::structured_fixture_tests::a_sign_in_refusal_fails_the_task_with_the_steps_before_any_prompt", "--nocapture"])
            .env(CHILD, "1").env("CCCC_LAUNCHER_PATH", &launcher)
            .output().expect("isolated fixture");
        // A renamed or moved test must not pass by running nothing.
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::Builder::new()
        .prefix("cccc-s-login-")
        .tempdir_in("/tmp")
        .expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("init");
    let executable = temp.path().join("copilot");
    std::fs::write(&executable, include_str!("structured_fixture.py")).expect("provider fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    let events = temp.path().join("events");
    std::fs::create_dir(&events).expect("events");
    let provider = temp.path().join("provider");
    std::fs::create_dir(&provider).expect("provider");
    let profiles = ProfileStore::new(home.clone()).expect("profiles");
    let profile = profiles
        .upsert(
            json!({"name":"Signed-out Copilot","runtime":ActorRuntime::Copilot,"runtime_mode":RuntimeMode::Acp,"command":[executable.to_string_lossy()]})
                .as_object()
                .expect("profile")
                .clone(),
            None,
        )
        .expect("profile");
    // The diagnostic redacts every value set here, so none may be a word of the guidance;
    // the fixture takes its runtime from its file name.
    let environment = json!({"HOME":provider,"XDG_CONFIG_HOME":provider.join("config"),"XDG_DATA_HOME":provider.join("data"),"FIXTURE_HOME":home.root(),"FIXTURE_EVENTS":events,"SECRETARY_FIXTURE_NEEDS_LOGIN":"signed-out"});
    profiles
        .update_secrets(
            profile["id"].as_str().expect("id"),
            environment.as_object().expect("env"),
            &[],
            false,
        )
        .expect("isolated environment");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .create("A", "")
        .expect("A")
        .group_id;
    request(
        &home,
        "voice_secretary_settings_update",
        json!({"settings":{"profile_id":profile["id"]}}),
    )
    .expect("configure");
    let daemon = tokio::spawn(crate::server::run(home.clone()));
    wait_until(|| crate::DaemonPaths::new(home.clone()).address.exists()).await;
    let client = DaemonClient::new(home.clone());
    let reply = client
        .call(&DaemonRequest {
            v: 1,
            op: "assistant_voice_document_instruction".into(),
            args: json!({"group_id":group,"instruction":"Signed-out question","document_path":"","input_append_id":"signed-out"})
                .as_object()
                .expect("args")
                .clone(),
        })
        .await
        .expect("source");
    assert!(reply.ok, "source rejected");
    let id = reply.result["secretary_task_id"].as_str().expect("task");
    let jobs = SecretaryTaskStore::new(home.clone());
    wait_until(|| {
        jobs.load(id)
            .is_ok_and(|t| t.phase == SecretaryTaskPhase::Failed && t.cleanup_confirmed)
    })
    .await;
    let task = jobs.load(id).expect("task");
    assert!(
        task.diagnostic.contains("`copilot login`"),
        "{}",
        task.diagnostic
    );
    let trace = std::fs::read_to_string(events.join("startup-trace.jsonl")).expect("trace");
    assert!(trace.contains("\"acp:session/new\""), "{trace}");
    assert!(!trace.contains("session/prompt"), "{trace}");
    client
        .call(&DaemonRequest {
            v: 1,
            op: "shutdown".into(),
            args: serde_json::Map::new(),
        })
        .await
        .expect("shutdown");
    tokio::time::timeout(Duration::from_secs(10), daemon)
        .await
        .expect("bounded shutdown")
        .expect("daemon task")
        .expect("daemon");
}

/// The Hermes calls the fixture saw, split into configuration calls and session starts.
fn hermes_calls(events: &Path) -> (Vec<Value>, Vec<Value>) {
    std::fs::read_to_string(events.join("hermes-calls.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("Hermes call"))
        .partition(|call| {
            let args = call["args"].as_array().expect("arguments");
            let start = if args.first().and_then(Value::as_str) == Some("--profile") {
                2
            } else {
                0
            };
            args.get(start).and_then(Value::as_str) == Some("config")
        })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hermes_secretary_retires_the_old_cccc_entry_and_stops_at_a_conflict_or_cancel() {
    const CHILD: &str = "CCCC_SECRETARY_HERMES_PROFILE_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let temp = tempfile::tempdir().expect("launcher");
        let launcher = temp.path().join("cccc");
        std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("launcher");
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args(["--exact", "ops::voice_secretary::tests::structured_fixture_tests::a_hermes_secretary_retires_the_old_cccc_entry_and_stops_at_a_conflict_or_cancel", "--nocapture"])
            .env(CHILD, "1").env("CCCC_LAUNCHER_PATH", &launcher)
            .output().expect("isolated fixture");
        // A renamed or moved test must not pass by running nothing.
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::Builder::new()
        .prefix("cccc-s-hermes-")
        .tempdir_in("/tmp")
        .expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("init");
    // The fixture takes its runtime from its file name.
    let executable = temp.path().join("hermes");
    std::fs::write(&executable, include_str!("structured_fixture.py")).expect("provider fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    let events = temp.path().join("events");
    std::fs::create_dir(&events).expect("events");
    let provider = temp.path().join("provider");
    let hermes_home = provider.join("hermes");
    std::fs::create_dir_all(&hermes_home).expect("Hermes home");
    let config_file = hermes_home.join("config.yaml");
    let seed = |cccc: Value| {
        let config = json!({"model":{"model":"preserve-model"},"mcp_servers":{
            "cccc":cccc,
            "unrelated":{"command":"/unrelated/server","args":["preserve"],"enabled":false}
        }});
        std::fs::write(&config_file, serde_json::to_vec(&config).expect("config"))
            .expect("seed Hermes config");
    };
    // The entry CCCC 0.4.58 and earlier wrote for every session in the profile.
    seed(json!({
        "command":std::env::var("CCCC_LAUNCHER_PATH").expect("fixture CCCC"),
        "args":["mcp"],
        "env":{"CCCC_HOME":"${CCCC_HOME}","CCCC_GROUP_ID":"${CCCC_GROUP_ID}","CCCC_ACTOR_ID":"${CCCC_ACTOR_ID}"}
    }));
    let profiles = ProfileStore::new(home.clone()).expect("profiles");
    let profile = profiles
        .upsert(
            json!({"name":"Hermes Secretary","runtime":ActorRuntime::Hermes,"runtime_mode":RuntimeMode::Acp,"command":[executable.to_string_lossy()]})
                .as_object()
                .expect("profile")
                .clone(),
            None,
        )
        .expect("profile");
    let profile_id = profile["id"].as_str().expect("id");
    // The diagnostic redacts every value set here, so none may be a word of it.
    let environment = json!({"HOME":provider,"HERMES_HOME":hermes_home,"XDG_CONFIG_HOME":provider.join("config"),"XDG_DATA_HOME":provider.join("data"),"FIXTURE_HOME":home.root(),"FIXTURE_EVENTS":events});
    profiles
        .update_secrets(
            profile_id,
            environment.as_object().expect("env"),
            &[],
            false,
        )
        .expect("isolated environment");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .create("A", "")
        .expect("A")
        .group_id;
    request(
        &home,
        "voice_secretary_settings_update",
        json!({"settings":{"profile_id":profile_id}}),
    )
    .expect("configure");
    assert!(
        !events.join("hermes-calls.jsonl").exists(),
        "saving the settings runs no Hermes command"
    );
    let daemon = tokio::spawn(crate::server::run(home.clone()));
    wait_until(|| crate::DaemonPaths::new(home.clone()).address.exists()).await;
    let client = DaemonClient::new(home.clone());
    let jobs = SecretaryTaskStore::new(home.clone());
    let grant = jobs.session_grant_file();
    let ask = |text: &'static str| {
        let client = &client;
        let group = &group;
        async move {
            let reply = client
                .call(&DaemonRequest {
                    v: 1,
                    op: "assistant_voice_document_instruction".into(),
                    args: json!({"group_id":group,"instruction":text,"document_path":"","input_append_id":text})
                        .as_object()
                        .expect("args")
                        .clone(),
                })
                .await
                .expect("source");
            assert!(reply.ok, "source rejected");
            reply.result["secretary_task_id"]
                .as_str()
                .expect("task")
                .to_owned()
        }
    };

    // A new session first retires the old entry, then starts in the pinned profile.
    let id = ask("First question").await;
    wait_until(|| {
        jobs.load(&id).is_ok_and(|t| {
            t.phase == SecretaryTaskPhase::Done && t.cleanup_confirmed && !t.projected_at.is_empty()
        })
    })
    .await;
    let config: Value = cccc_core::fs::read_json(&config_file).expect("Hermes config");
    assert!(config["mcp_servers"].get("cccc").is_none(), "{config}");
    assert_eq!(
        config["mcp_servers"]["unrelated"]["args"],
        json!(["preserve"])
    );
    assert_eq!(config["model"]["model"], "preserve-model");
    let (configuration, starts) = hermes_calls(&events);
    assert!(
        configuration.iter().all(|call| call["grant"] == false),
        "the Hermes CLI never sees the task grant: {configuration:?}"
    );
    let unset = |calls: &[Value]| {
        calls
            .iter()
            .filter(|call| {
                call["args"]
                    .as_array()
                    .is_some_and(|a| a.contains(&json!("unset")))
            })
            .count()
    };
    assert_eq!(unset(&configuration), 1);
    assert_eq!(starts.len(), 1, "{starts:?}");
    assert_eq!(
        starts[0]["args"].as_array().expect("arguments")[..2],
        [json!("--profile"), json!("default")]
    );

    // A conflicting entry stops the next session before its grant or process.
    let conflict = json!({"command":"/someone/else","args":["serve"]});
    seed(conflict);
    let before = std::fs::read(&config_file).expect("conflicting config");
    profiles
        .update_secrets(
            profile_id,
            json!({"SECRETARY_FIXTURE_ROUND":"second-start"})
                .as_object()
                .expect("patch"),
            &[],
            false,
        )
        .expect("start a new session");
    let id = ask("Second question").await;
    wait_until(|| {
        jobs.load(&id)
            .is_ok_and(|t| t.phase == SecretaryTaskPhase::Failed && t.cleanup_confirmed)
    })
    .await;
    let task = jobs.load(&id).expect("task");
    assert!(
        task.diagnostic
            .contains("already defines a cccc MCP server"),
        "{}",
        task.diagnostic
    );
    assert!(!grant.exists(), "no grant for a session that did not start");
    assert_eq!(std::fs::read(&config_file).expect("kept config"), before);
    let (configuration, starts) = hermes_calls(&events);
    assert_eq!(unset(&configuration), 1);
    assert_eq!(starts.len(), 1, "no Hermes session started: {starts:?}");

    // Cancelling while Hermes reports its profile settles the task without a grant
    // or a session, even though the profile is clean again.
    std::fs::write(&config_file, b"{}").expect("clean Hermes config");
    profiles
        .update_secrets(
            profile_id,
            json!({"SECRETARY_FIXTURE_HERMES_HOLD":"held-start"})
                .as_object()
                .expect("patch"),
            &[],
            false,
        )
        .expect("hold the next profile check");
    let id = ask("Third question").await;
    wait_until(|| events.join("hermes-held").exists()).await;
    let cancelled = client
        .call(&DaemonRequest {
            v: 1,
            op: "voice_secretary_task_cancel".into(),
            args: json!({"group_id":group,"task_id":id})
                .as_object()
                .expect("args")
                .clone(),
        })
        .await
        .expect("cancel");
    assert!(cancelled.ok);
    std::fs::write(events.join("hermes-release"), b"").expect("release Hermes");
    wait_until(|| {
        jobs.load(&id)
            .is_ok_and(|t| t.phase == SecretaryTaskPhase::Cancelled && t.cleanup_confirmed)
    })
    .await;
    assert!(!grant.exists(), "no grant after a cancelled start");
    let (_, starts) = hermes_calls(&events);
    assert_eq!(starts.len(), 1, "no Hermes session started: {starts:?}");
    client
        .call(&DaemonRequest {
            v: 1,
            op: "shutdown".into(),
            args: serde_json::Map::new(),
        })
        .await
        .expect("shutdown");
    tokio::time::timeout(Duration::from_secs(10), daemon)
        .await
        .expect("bounded shutdown")
        .expect("daemon task")
        .expect("daemon");
}

pub(super) async fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while !condition() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "structured Secretary fixture timed out"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restored_claude_task_requires_native_cleanup_and_preserves_unrelated_jobs() {
    const CHILD: &str = "CCCC_SECRETARY_CLAUDE_RECOVERY_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args(["--exact", "ops::voice_secretary::tests::structured_fixture_tests::restored_claude_task_requires_native_cleanup_and_preserves_unrelated_jobs", "--nocapture"])
            .env(CHILD, "1").output().expect("fixture child");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::Builder::new()
        .prefix("cccc-s-recovery-")
        .tempdir_in("/tmp")
        .expect("temp");
    let state = temp.path().join("state");
    std::fs::create_dir(&state).expect("state");
    let alias = temp.path().join("cccc");
    std::os::unix::fs::symlink(state, &alias).expect("home alias");
    let home = HomeLayout::from_path(alias).expect("home");
    home.initialize().expect("init");
    let group_id = GroupStore::new(home.clone())
        .expect("groups")
        .create("Recovery", "")
        .expect("group")
        .group_id;
    let store = SecretaryTaskStore::new(home.clone());
    let mut task = SecretaryTask::new(
        cccc_contracts::voice_secretary::SecretaryTaskTarget {
            group_id,
            scope_key: String::new(),
            kind: SecretaryTaskKind::Ask,
            document_path: String::new(),
            request_id: String::new(),
            document_id: String::new(),
            composer_snapshot_hash: String::new(),
        },
        vec![json!({"input_id":"orphan","text":"Recovery fixture"})],
    );
    task.phase = SecretaryTaskPhase::Unconfirmed;
    task.cleanup_confirmed = false;
    store.create(&task).expect("task");
    // Restore a task produced by the preceding per-task process layout.
    std::fs::remove_dir(
        store
            .workspace(&task.task_id)
            .expect("isolated fixture invariant"),
    )
    .expect("isolated fixture invariant");
    let workspace = store
        .directory(&task.task_id)
        .expect("isolated fixture invariant")
        .join("workspace");
    std::fs::create_dir_all(&workspace).expect("workspace directory");
    let config_dir = temp.path().join("provider");
    std::fs::create_dir_all(config_dir.join("jobs/abcdef12")).expect("provider");
    cccc_core::fs::write_json(
        &config_dir.join("jobs/abcdef12/state.json"),
        &json!({"cwd":workspace}),
    )
    .expect("durable live job");
    let settings_path = home.daemon_dir().join("claude-managed/fixture.json");
    cccc_core::fs::write_secret_json(&settings_path, &json!({"env":{"CCCC_SECRETARY_TASK_TOKEN":"f".repeat(64),"CCCC_MCP_TOOL_PROFILE":"secretary-task","CLAUDE_CONFIG_DIR":config_dir,"FIXTURE_UNRELATED_JOB":"1"}})).expect("private settings");
    let owner_path = store
        .directory(&task.task_id)
        .expect("directory")
        .join("claude-owner.json");
    cccc_core::fs::write_json(
        &owner_path,
        &json!({"config_dir":config_dir,"settings_path":settings_path}),
    )
    .expect("owner");
    start(&home, None).expect("start without native control");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!store.load(&task.task_id).expect("task").cleanup_confirmed);
    assert!(
        owner_path.exists() && settings_path.exists(),
        "unresolved ownership must remain"
    );
    let executable = temp.path().join("claude");
    std::fs::write(&executable, include_str!("structured_fixture.py")).expect("fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    let (mut child, owner) = cccc_runtime::OwnedProcessTree::spawn(
        std::process::Command::new(&executable)
            .args(["--fixture-control", "--settings"])
            .arg(&settings_path)
            .current_dir(&workspace)
            .env("SECRETARY_FIXTURE_RUNTIME", "claude")
            .env("HOME", &config_dir)
            .env("CODEX_HOME", config_dir.join("codex"))
            .env_remove("CCCC_GROUP_ID")
            .env_remove("CCCC_ACTOR_ID"),
    )
    .expect("native control fixture");
    wait_until(|| config_dir.join("fixture-ready").exists()).await;
    wait_until(|| {
        store
            .load(&task.task_id)
            .is_ok_and(|task| task.cleanup_confirmed)
    })
    .await;
    assert!(store.load(&task.task_id).expect("task").cleanup_confirmed);
    assert!(!owner_path.exists() && !settings_path.exists());
    stop(&home).expect("stop");
    wait_until(|| owner.try_wait(|| child.try_wait()).expect("poll").is_some()).await;
}
