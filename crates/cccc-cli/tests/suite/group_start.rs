//! `cccc group start` with the real program: members are launched by its
//! session host, and their CLIs are stand-ins.
use cccc_client::DaemonClient;
use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::HomeLayout;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Fixture {
    temp: tempfile::TempDir,
    client: DaemonClient,
    group: String,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut fixture = Self {
            temp,
            client: DaemonClient::new(home),
            group: String::new(),
        };
        for folder in ["bin", "user", "project"] {
            std::fs::create_dir(fixture.path(folder)).expect("folder");
        }
        let started = fixture.cccc(&["daemon", "start"]);
        assert!(started.status.success(), "{started:?}");
        let created = fixture.call("group_create", json!({"title": "t"})).await;
        fixture.group = created["group_id"].as_str().expect("Group").to_owned();
        let project = fixture.path("project");
        fixture.call("attach", json!({"path": project})).await;
        fixture
    }

    fn path(&self, name: &str) -> PathBuf {
        self.temp.path().join(name)
    }

    fn cli(&self, name: &str, script: &str) {
        let program = self.path("bin").join(name);
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).expect("CLI");
        let executable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&program, executable).expect("executable");
    }

    fn cccc(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cccc"))
            .args(args)
            .env_clear()
            .env("CCCC_HOME", self.path("home"))
            .env("HOME", self.path("user"))
            .env("CODEX_HOME", self.path("codex"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .output()
            .expect("run cccc")
    }

    async fn response(&self, op: &str, mut args: Value) -> DaemonResponse {
        args["group_id"] = json!(self.group);
        args["by"] = json!("user");
        let request = DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("arguments").clone(),
        };
        self.client.call(&request).await.expect("daemon response")
    }

    async fn call(&self, op: &str, args: Value) -> Value {
        let response = self.response(op, args).await;
        assert!(response.ok, "{op}: {:?}", response.error);
        Value::Object(response.result)
    }

    async fn member(&self, id: &str, runtime: &str, command: Value) {
        let mut args = json!({"actor_id": id, "runtime": runtime});
        if !command.is_null() {
            args["command"] = command;
        }
        self.call("actor_add", args).await;
    }

    async fn running(&self) -> Vec<(String, bool)> {
        let listed = self.call("actor_list", json!({})).await;
        let actors = listed["actors"].as_array().expect("members");
        let read = |actor: &Value| {
            let id = actor["id"].as_str().expect("ID").to_owned();
            (id, actor["running"] == true)
        };
        actors.iter().map(read).collect()
    }
}

#[tokio::test]
async fn an_outdated_program_leaves_its_neighbour_running_in_either_order() {
    for first in [true, false] {
        let f = Fixture::new().await;
        f.cli("opencode", "echo 1.19.6");
        for old in [first, !first] {
            if old {
                f.member("old", "opencode", Value::Null).await;
            } else {
                f.member("good", "custom", json!(["/bin/sleep", "300"]))
                    .await;
            }
        }
        let absent = json!([{"actor_id":"old", "reason":"command_outdated"}]);
        let mut pid = Value::Null;
        for _ in 0..2 {
            let result = f.call("group_start", json!({})).await;
            assert_eq!(result["failed_actors"], absent);
            let members = f.call("actor_list", json!({})).await;
            let good = &members["actors"][usize::from(first)];
            let old = &members["actors"][usize::from(!first)];
            assert_eq!(old["id"], "old");
            assert_eq!(old["running"], false);
            assert_eq!(old["enabled"], true);
            assert_eq!(good["id"], "good");
            assert_eq!(good["running"], true);
            assert!(good["pid"].is_number());
            if !pid.is_null() {
                assert_eq!(good["pid"], pid, "the running member was replaced");
            }
            pid = good["pid"].clone();
        }
    }
}

#[tokio::test]
async fn version_refusals_keep_single_start_errors_and_name_every_absent_member() {
    let f = Fixture::new().await;
    let mut absent = Vec::new();
    for (runtime, probe) in [
        ("claude", "echo '2.1.258 (Claude Code)'"),
        ("opencode", "echo 1.19.6"),
        ("pi", "echo 0.73.1 >&2"),
    ] {
        f.cli(runtime, probe);
        f.member(runtime, runtime, Value::Null).await;
        absent.push(json!({"actor_id":runtime, "reason":"command_outdated"}));
    }
    let group = f
        .response("group_start", json!({}))
        .await
        .error
        .expect("none started");
    assert_eq!(group.code, "actors_not_started");
    assert_eq!(group.details["failed_actors"], json!(absent));
    for op in ["actor_start", "actor_restart", "actor_new_session"] {
        let error = f
            .response(op, json!({"actor_id":"opencode"}))
            .await
            .error
            .expect("old program");
        assert_eq!(error.code, "io_error", "{op}");
        assert_eq!(
            error.message,
            "runtime_error: OpenCode 1.19.6 is unsupported; install official OpenCode V2 2.1.4 or newer"
        );
        assert_eq!(error.details["failed_actors"], json!([absent[1]]), "{op}");
    }
}

#[tokio::test]
async fn version_checks_that_cannot_identify_a_program_do_not_call_it_outdated() {
    let f = Fixture::new().await;
    for (runtime, probe) in [
        ("claude", "echo 'shim: claude 2.1.258 ready'"),
        ("opencode", "echo 'proxy 1.2.3.4'"),
        ("pi", "printf '%-4200s' 0.73.1"),
    ] {
        f.cli(runtime, probe);
        f.member(runtime, runtime, Value::Null).await;
    }
    f.member("good", "custom", json!(["/bin/sleep", "300"]))
        .await;
    let absent = json!([
        {"actor_id":"claude", "reason":"process_not_started"},
        {"actor_id":"opencode", "reason":"process_not_started"},
        {"actor_id":"pi", "reason":"process_not_started"}
    ]);
    let started = f.call("group_start", json!({})).await;
    assert_eq!(started["failed_actors"], absent);
    f.cli("claude", "echo '2.1.258 (Claude Code)'; exit 1");
    f.cli("opencode", "echo unknown");
    f.cli("pi", "echo 0.73.1 >&2; exit 1");
    let repeated = f.call("group_start", json!({})).await;
    assert_eq!(repeated["failed_actors"], absent);
}

fn install_unconfigured_pi(f: &Fixture) {
    let pi = f.path("provider.py");
    std::fs::write(
        &pi,
        include_str!("../../../cccc-daemon/src/ops/codex_voice_analyst/pi_rpc/fixture.py"),
    )
    .expect("Pi fixture");
    f.cli(
        "pi",
        &format!(
            "PI_FIXTURE_REFUSE='{}' exec python3 '{}' \"$@\"",
            f.path("configured").display(),
            pi.display()
        ),
    );
}

#[tokio::test]
async fn pi_first_mail_notice_does_not_lock_an_empty_session_or_change_mail_delivery() {
    use std::time::{Duration, Instant};
    let f = Fixture::new().await;
    install_unconfigured_pi(&f);
    f.member("lead", "custom", json!(["/bin/sleep", "300"]))
        .await;
    f.member("peer", "pi", Value::Null).await;
    f.call("group_start", json!({})).await;
    let request = DaemonRequest {
        v: 1,
        op: "send".into(),
        args: json!({"group_id": f.group, "by":"lead", "text":"hello", "to":["peer"], "message_mode":"mail"})
            .as_object().expect("arguments").clone(),
    };
    let response = f.client.call(&request).await.expect("mail");
    assert!(response.ok, "{:?}", response.error);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let tail = f.call("ledger_tail", json!({"lines":50})).await;
        if let Some(event) = tail["events"].as_array().expect("ledger").iter().find(|e| {
            e["kind"] == "runtime.delivery"
                && e["data"]["actor_id"] == "peer"
                && e["data"]["state"] != "claimed"
        }) {
            assert_eq!(event["data"]["state"], "ambiguous");
            assert!(event["data"]["reason_code"].is_null());
            break;
        }
        assert!(Instant::now() < deadline, "missing Mail notice receipt");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    std::fs::write(f.path("configured"), b"").expect("configure Pi");
    f.call("actor_restart", json!({"actor_id":"peer"})).await;
    assert_eq!(f.running().await, state(&[("lead", true), ("peer", true)]));
}

#[tokio::test]
async fn pi_rejected_chat_can_be_retried_but_does_not_replay_on_restart() {
    use std::time::{Duration, Instant};
    let f = Fixture::new().await;
    install_unconfigured_pi(&f);
    f.member("peer", "pi", Value::Null).await;
    f.call("group_start", json!({})).await;
    let sent = f
        .call(
            "send",
            json!({"text":"hello","to":["peer"],"message_mode":"send"}),
        )
        .await;
    let id = &sent["event"]["id"];
    let retry = json!({"source_event_id":id,"actor_ids":["peer"]});
    for attempt in 1..=3 {
        let deadline = Instant::now() + Duration::from_secs(10);
        if attempt == 3 {
            std::fs::write(f.path("configured"), b"").expect("configure Pi");
            f.call("actor_restart", json!({"actor_id":"peer"})).await;
            f.call("message_deliver", retry.clone()).await;
        } else if attempt == 2 {
            // The first failure is visible before the owner releases its delivery slot.
            loop {
                let response = f.response("message_deliver", retry.clone()).await;
                if response.ok {
                    break;
                }
                assert_eq!(response.error.expect("retry").code, "delivery_in_progress");
                assert!(Instant::now() < deadline, "delivery slot still held");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
        loop {
            let tail = f
                .call(
                    "ledger_tail",
                    json!({"lines":40, "with_obligation_status":true}),
                )
                .await;
            let events = tail["events"].as_array().expect("ledger");
            let deliveries: Vec<_> = events
                .iter()
                .filter(|e| e["kind"] == "runtime.delivery" && e["data"]["source_event_id"] == *id)
                .collect();
            if deliveries.len() >= 2 * attempt {
                assert_eq!(deliveries.len(), 2 * attempt);
                let record = &deliveries.last().expect("outcome")["data"];
                let message = events.iter().find(|e| e["id"] == *id).expect("source");
                let status = &message["_obligation_status"]["peer"];
                if attempt < 3 {
                    assert_eq!(record["state"], "failed");
                    assert_eq!(record["retryable"], false);
                    assert_eq!(status["delivery_reason_code"], "pi_prompt_rejected");
                    assert!(status["waiting_reason"].is_null());
                    assert!(!tail.to_string().contains("private fixture"));
                } else {
                    assert_eq!(record["state"], "accepted");
                    assert!(status["delivery_reason_code"].is_null());
                }
                break;
            }
            assert!(Instant::now() < deadline, "missing receipt {attempt}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.cccc(&["daemon", "stop", "--stop-agents"]);
    }
}

fn state(members: &[(&str, bool)]) -> Vec<(String, bool)> {
    members
        .iter()
        .map(|(id, running)| ((*id).to_owned(), *running))
        .collect()
}

#[tokio::test]
async fn members_that_cannot_start_are_named_and_the_others_run() {
    let fixture = Fixture::new().await;
    // Auggie's CLI is run to add the CCCC MCP entry before its terminal exists.
    fixture.cli("auggie", "echo 'private account detail' >&2; exit 1");
    let sleep = json!(["/bin/sleep", "300"]);
    fixture.member("managed", "codex", Value::Null).await;
    fixture.member("one", "custom", sleep.clone()).await;
    let gone = json!(["/nonexistent/private-command"]);
    fixture.member("terminal", "custom", gone).await;
    fixture.member("setup", "auggie", Value::Null).await;
    fixture.member("two", "custom", sleep).await;

    let started = fixture.cccc(&["group", "start", "--group", &fixture.group]);
    let shown = String::from_utf8_lossy(&started.stderr).into_owned();
    assert!(started.status.success(), "{shown}");
    let printed: Value = serde_json::from_slice(&started.stdout).expect("JSON result");
    assert_eq!(
        printed["failed_actors"],
        json!([
            {"actor_id": "managed", "reason": "command_not_found"},
            {"actor_id": "terminal", "reason": "command_not_found"},
            {"actor_id": "setup", "reason": "cccc_setup_failed"},
        ]),
        "{printed}"
    );
    assert_eq!(
        shown.trim(),
        "Note: managed did not start: its command was not found. \
         terminal did not start: its command was not found. \
         setup did not start: its CLI refused the CCCC setup; it may not be signed in. \
         Start each on its own to see the full error."
    );
    assert!(!printed.to_string().contains("private account detail"));
    assert_eq!(
        fixture.running().await,
        state(&[
            ("managed", false),
            ("one", true),
            ("terminal", false),
            ("setup", false),
            ("two", true),
        ])
    );
}

#[tokio::test]
async fn whatever_the_runtime_a_missing_command_leaves_out_only_its_member() {
    let fixture = Fixture::new().await;
    fixture
        .member("one", "custom", json!(["/bin/sleep", "300"]))
        .await;
    let default = Value::Null;
    let gone = |program: &str| json!([format!("/gone/bin/{program}")]);
    let absent = [
        ("amp", "default", default.clone()),
        ("antigravity", "acp", default.clone()),
        ("antigravity", "default", default.clone()),
        ("auggie", "acp", default.clone()),
        ("claude", "default", default.clone()),
        ("claude", "default", gone("claude")),
        ("codex", "default", default.clone()),
        ("codex", "default", gone("codex")),
        ("copilot", "acp", default.clone()),
        ("copilot", "default", default.clone()),
        ("deepseek", "default", default.clone()),
        ("grok", "acp", default.clone()),
        ("grok", "default", default.clone()),
        ("grok", "default", gone("grok")),
        ("hermes", "default", default.clone()),
        ("kimi", "default", default.clone()),
        ("kiro", "acp", default.clone()),
        ("kiro", "default", default.clone()),
        ("omp", "acp", default.clone()),
        ("omp", "default", default.clone()),
        ("omp", "default", gone("omp")),
        ("opencode", "default", gone("opencode")),
        ("pi", "default", default.clone()),
        ("pi", "default", gone("pi")),
        ("qoder", "acp", default.clone()),
        ("vibe", "acp", default),
    ];
    // The members' own PATH, so a CLI installed on this computer is not found.
    let path = fixture.path("bin");
    let mut expected = Vec::new();
    for (index, (runtime, mode, command)) in absent.into_iter().enumerate() {
        let id = format!("{runtime}-{mode}-{index}");
        let mut args = json!({"actor_id": id, "runtime": runtime, "runtime_mode": mode,
            "env": {"PATH": path}});
        if !command.is_null() {
            args["command"] = command;
        }
        fixture.call("actor_add", args).await;
        expected.push(json!({"actor_id": id, "reason": "command_not_found"}));
    }
    // The first attempt can leave a saved conversation ID behind. It must not
    // turn the missing command of the next attempt into another failure.
    for attempt in ["first", "second"] {
        let started = fixture.call("group_start", json!({})).await;
        assert_eq!(started["failed_actors"], json!(expected), "{attempt} start");
        let running = fixture.running().await.into_iter();
        let running: Vec<_> = running.filter(|(_, running)| *running).collect();
        assert_eq!(running, state(&[("one", true)]), "{attempt} start");
    }
}

#[tokio::test]
async fn a_setup_ended_by_a_signal_still_fails_the_start_and_stops_the_others() {
    let fixture = Fixture::new().await;
    fixture.cli("auggie", "kill -9 $$");
    fixture
        .member("one", "custom", json!(["/bin/sleep", "300"]))
        .await;
    fixture.member("setup", "auggie", Value::Null).await;

    let started = fixture.cccc(&["group", "start", "--group", &fixture.group]);
    let shown = String::from_utf8_lossy(&started.stderr).into_owned();
    assert!(!started.status.success(), "{shown}");
    assert!(shown.contains("runtime_mcp_setup_failed"), "{shown}");
    assert_eq!(
        fixture.running().await,
        state(&[("one", false), ("setup", false)])
    );
}
