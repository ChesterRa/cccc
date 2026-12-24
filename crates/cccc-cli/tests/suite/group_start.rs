//! `cccc group start` with the real program: members are launched by its
//! session host, and their CLIs are stand-ins.
use cccc_client::DaemonClient;
use cccc_contracts::DaemonRequest;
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
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .output()
            .expect("run cccc")
    }

    async fn call(&self, op: &str, mut args: Value) -> Value {
        args["group_id"] = json!(self.group);
        args["by"] = json!("user");
        let request = DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("arguments").clone(),
        };
        let response = self.client.call(&request).await.expect("daemon response");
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
