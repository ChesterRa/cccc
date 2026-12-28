//! Offline provider protocol and isolated launch state; no real calls or login.
use super::*;
use cccc_contracts::{ActorRuntime, AgentRuntimeSettings, RuntimeMode};
use serde_json::{Value, json};
use std::{collections::BTreeMap, os::unix::fs::PermissionsExt, time::Duration};

pub(super) fn isolated_child(name: &str) -> bool {
    if std::env::var_os("CCCC_TEST_VOICE_ACP_CHILD").is_some() {
        return false;
    }
    let temp = tempfile::tempdir().expect("child environment");
    let launcher = temp.path().join("cccc");
    std::fs::write(&launcher, "#!/bin/sh\nexit 1\n").expect("launcher");
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", name, "--nocapture"])
        .env("CCCC_TEST_VOICE_ACP_CHILD", "1")
        .env("CCCC_LAUNCHER_PATH", launcher)
        .env("HOME", temp.path().join("provider-home"))
        .env("CCCC_HOME", temp.path().join("cccc-home"))
        .env("CODEX_HOME", temp.path().join("codex"))
        .env("GROK_HOME", temp.path().join("grok"))
        .env_remove("GROK_AUTH_PATH")
        .env_remove("CCCC_CODEX_AUTH_PATH")
        .output()
        .expect("fixture child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success()
            && stdout
                .lines()
                .any(|line| line.starts_with("test result: ok. 1 passed;")),
        "isolated test {name} failed or did not run:\n{stdout}\n{stderr}"
    );
    true
}

#[test]
fn isolated_child_rejects_a_missing_test() {
    let error = std::panic::catch_unwind(|| isolated_child("a_test_that_does_not_exist"))
        .expect_err("an empty child run must not pass");
    let message = error.downcast_ref::<String>().expect("failure message");
    assert!(message.contains("failed or did not run"));
}

pub(super) async fn fixture() -> (
    tempfile::TempDir,
    HomeLayout,
    CodexVoiceSessions,
    AgentRuntimeSettings,
    BTreeMap<String, String>,
) {
    fixture_with_source(include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    ))
    .await
}

async fn fixture_with_source(
    source: &str,
) -> (
    tempfile::TempDir,
    HomeLayout,
    CodexVoiceSessions,
    AgentRuntimeSettings,
    BTreeMap<String, String>,
) {
    let (temp, home, sessions, settings, env) = cold_fixture_with_source(source);
    let runtime = Arc::new(
        persistence::launch_analyst(&home)
            .await
            .expect("warm Analyst"),
    );
    runtime.start_monitor(
        home.clone(),
        Arc::clone(&sessions.chet_history_write_failed),
    );
    persistence::persist_analyst(&home, &runtime, false).expect("empty receipt");
    sessions.state.lock().await.analyst = Some(runtime);
    (temp, home, sessions, settings, env)
}

pub(super) fn cold_fixture_with_source(
    source: &str,
) -> (
    tempfile::TempDir,
    HomeLayout,
    CodexVoiceSessions,
    AgentRuntimeSettings,
    BTreeMap<String, String>,
) {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let program = temp.path().join("devin");
    std::fs::write(&program, source).expect("protocol fixture");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).expect("executable");
    let settings = AgentRuntimeSettings {
        runtime: ActorRuntime::Devin,
        runtime_mode: RuntimeMode::Acp,
        command: vec![program.to_string_lossy().into_owned()],
        ..Default::default()
    };
    let env = BTreeMap::from([
        (
            "HOME".into(),
            temp.path().join("provider").to_string_lossy().into_owned(),
        ),
        (
            "CODEX_HOME".into(),
            temp.path().join("codex").to_string_lossy().into_owned(),
        ),
        (
            "XDG_CONFIG_HOME".into(),
            temp.path()
                .join("provider/config")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "XDG_DATA_HOME".into(),
            temp.path()
                .join("provider/data")
                .to_string_lossy()
                .into_owned(),
        ),
    ]);
    cccc_core::codex_voice_settings::save(&home, &settings).expect("settings");
    cccc_core::codex_voice_settings::replace_private_environment(&home, &env).expect("env");
    let sessions = CodexVoiceSessions::default();
    (temp, home, sessions, settings, env)
}

struct ChetHttpFixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    router: axum::Router,
    state: crate::AppState,
    token: String,
    client: cccc_client::DaemonClient,
    daemon: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl ChetHttpFixture {
    async fn new() -> Self {
        let source = include_str!(
            "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
        );
        let (temp, home, _, _, _) = cold_fixture_with_source(source);
        let daemon_home = home.clone();
        let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
        let client =
            cccc_client::DaemonClient::new(home.clone()).with_timeout(Duration::from_secs(2));
        tokio::time::timeout(Duration::from_secs(10), async {
            while !client
                .call(&chet_daemon_request("ping", json!({})))
                .await
                .is_ok_and(|r| r.ok)
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("fixture daemon ready");
        let tokens = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("tokens");
        let token = tokens
            .create("admin", vec![], true, None)
            .expect("admin")
            .token;
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let (router, _, _, state, _) = crate::app_with_shutdown_and_recovery(
            home.clone(),
            shutdown,
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "fixture".into(),
            None,
        );
        Self {
            _temp: temp,
            home,
            router,
            state,
            token,
            client,
            daemon,
        }
    }

    fn link_runtime_profile(
        &self,
    ) -> (cccc_core::profiles::ProfileStore, BTreeMap<String, String>) {
        let profiles =
            cccc_core::profiles::ProfileStore::new(self.home.clone()).expect("profile store");
        let settings = cccc_core::codex_voice_settings::load(&self.home).expect("fixture settings");
        let env = cccc_core::codex_voice_settings::private_environment(&self.home)
            .expect("fixture environment");
        profiles
            .upsert(
                json!({
                    "id": "ap_chet", "name": "Chet fixture", "runtime": settings.runtime,
                    "runtime_mode": settings.runtime_mode, "command": settings.command
                })
                .as_object()
                .expect("profile object")
                .clone(),
                None,
            )
            .expect("create shared profile");
        profiles
            .replace_secrets("ap_chet", env.clone())
            .expect("initial profile environment");
        let linked = AgentRuntimeSettings {
            profile_id: "ap_chet".into(),
            ..Default::default()
        };
        cccc_core::codex_voice_settings::save(&self.home, &linked)
            .expect("bind Chet to the profile");
        (profiles, env)
    }

    fn configure_opencode(&self) -> PathBuf {
        let executable = self._temp.path().join("opencode");
        std::fs::write(
            &executable,
            include_str!(
                "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/opencode_v2_fixture.py"
            ),
        )
        .expect("offline OpenCode fixture");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .expect("fixture executable");
        let root = self._temp.path().join("opencode-events");
        let settings = AgentRuntimeSettings {
            runtime: ActorRuntime::Opencode,
            runtime_mode: RuntimeMode::Default,
            command: vec![executable.to_string_lossy().into_owned()],
            ..Default::default()
        };
        cccc_core::codex_voice_settings::save(&self.home, &settings).expect("OpenCode settings");
        let mut env = cccc_core::codex_voice_settings::private_environment(&self.home)
            .expect("fixture environment");
        env.insert(
            "OPENCODE_FIXTURE_DIR".into(),
            root.to_string_lossy().into_owned(),
        );
        cccc_core::codex_voice_settings::replace_private_environment(&self.home, &env)
            .expect("OpenCode fixture environment");
        root
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Value,
    ) -> (axum::http::StatusCode, Value) {
        use tower::ServiceExt;
        let request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {}", self.token),
            )
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .expect("request");
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("body");
        (
            status,
            serde_json::from_slice(&bytes).expect("JSON response"),
        )
    }

    async fn wait_queued(&self, id: uuid::Uuid) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if self.state.codex_voice.chet_status().await["queued"]
                    .as_array()
                    .is_some_and(|queued| queued.contains(&json!(id)))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("Chet input admitted to queue");
    }

    async fn wait_for(&self, id: uuid::Uuid, kind: &str) -> Vec<Value> {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let (status, value) = self
                    .request("GET", &format!("/api/v1/chet/inputs/{id}"), json!(null))
                    .await;
                assert_eq!(status, axum::http::StatusCode::OK);
                let records = value["result"]["records"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if records.iter().any(|record| record["kind"] == kind) {
                    break records;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("expected history fact")
    }

    /// The input a Group message was registered as, once it is.
    async fn group_input(&self, event_id: &str) -> uuid::Uuid {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let history = self
                    .client
                    .call(&chet_daemon_request(
                        "chet_history_list",
                        json!({"by":"user","after":"0","limit":100}),
                    ))
                    .await
                    .expect("history");
                if let Some(id) = history.result["records"]
                    .as_array()
                    .expect("records")
                    .iter()
                    .find(|row| {
                        row["kind"] == "group_input" && row["input"]["event_id"] == event_id
                    })
                    .and_then(|row| row["id"].as_str())
                {
                    break uuid::Uuid::parse_str(id).expect("UUID");
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Group input registered")
    }

    /// The Group messages handed to the Runtime, in order.
    fn group_prompts(&self) -> Vec<Value> {
        let requests = cccc_core::codex_voice_settings::workdir(&self.home)
            .expect("workdir")
            .join("fixture_requests.jsonl");
        std::fs::read_to_string(requests)
            .expect("fixture requests")
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|request| request["method"] == "session/prompt")
            .filter_map(|request| {
                request["params"]["prompt"][0]["text"]
                    .as_str()
                    .and_then(|text| text.lines().last())
                    .and_then(|line| serde_json::from_str::<Value>(line).ok())
            })
            .filter(|body| body["event_id"].is_string())
            .collect()
    }

    async fn stop(self) {
        self.state
            .codex_voice
            .shutdown()
            .await
            .expect("stop fixture Analyst");
        self.client
            .call(&chet_daemon_request("shutdown", json!({})))
            .await
            .expect("daemon shutdown");
        tokio::time::timeout(Duration::from_secs(10), self.daemon)
            .await
            .expect("daemon stops")
            .expect("daemon task")
            .expect("daemon result");
    }
}

fn chet_daemon_request(op: &str, args: Value) -> cccc_contracts::DaemonRequest {
    cccc_contracts::DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("object").clone(),
    }
}

async fn wait_opencode_fixture(ready: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("OpenCode fixture transition");
}

fn opencode_fixture_requests(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("requests.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("fixture HTTP request"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_checks_a_linked_profile_while_opencode_admission_is_pending() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_checks_a_linked_profile_while_opencode_admission_is_pending",
    ) {
        return;
    }
    let f = ChetHttpFixture::new().await;
    let root = f.configure_opencode();
    let (profiles, env) = f.link_runtime_profile();
    let first = uuid::Uuid::new_v4();
    let second = uuid::Uuid::new_v4();
    let submit = |id: uuid::Uuid, text: &'static str| {
        f.request(
            "POST",
            "/api/v1/chet/inputs",
            json!({"id":id,"request":{"text":text,"context":null}}),
        )
    };
    assert!(submit(first, "DELAY_ADMISSION").await.0.is_success());
    wait_opencode_fixture(|| root.join("admission-started").exists()).await;
    // The first registration is durable, but its admission still holds the
    // manager lock. Neither a second registration nor a retry can wait on it.
    tokio::time::timeout(Duration::from_secs(5), async {
        assert!(submit(second, "SECOND").await.0.is_success());
        let mut changed = env.clone();
        changed.insert("CHET_FIXTURE_SETTING".into(), "changed".into());
        profiles
            .replace_secrets("ap_chet", changed)
            .expect("change linked profile");
        let (_, retry) = submit(second, "SECOND").await;
        assert_eq!(retry["result"]["registration"], "existing");
        let third = uuid::Uuid::new_v4();
        let (_, refused) = submit(third, "THIRD").await;
        assert_eq!(refused["error"]["code"], "chet_restart_required");
        let (_, lookup) = f
            .request("GET", &format!("/api/v1/chet/inputs/{third}"), json!(null))
            .await;
        assert!(lookup["result"]["records"].is_null());
    })
    .await
    .expect("registration must not wait for the OpenCode receipt");
    profiles
        .replace_secrets("ap_chet", env)
        .expect("restore linked profile");
    std::fs::write(root.join("release-admission"), "go").expect("release receipt");
    f.wait_for(first, "result").await;
    f.wait_for(second, "result").await;
    assert_eq!(opencode_fixture_requests(&root).len(), 2);
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_chet_inputs_keep_the_bound_session_and_separate_results_while_busy() {
    if isolated_child(
        "codex_voice::acp_regression_tests::opencode_chet_inputs_keep_the_bound_session_and_separate_results_while_busy",
    ) {
        return;
    }
    use cccc_daemon::experimental_codex_voice::VoiceDelegationAdmission;
    let fixture = ChetHttpFixture::new().await;
    let root = fixture.configure_opencode();
    // The Web registered this Group source while Chet was stopped. A later
    // private admission must not turn its elapsed, unblocked wait into an expiry.
    let group_wait = Arc::new(GroupWaitDeadline::new(tokio::time::Instant::now()));
    fixture
        .state
        .codex_voice
        .observe_chet_group_wait(uuid::Uuid::new_v4(), "group-fixture", &group_wait)
        .await;
    let ids = [
        uuid::Uuid::new_v4(),
        uuid::Uuid::new_v4(),
        uuid::Uuid::new_v4(),
    ];
    let texts = ["FIRST_DELAY_ADMISSION_HOLD_FIRST", "SECOND", "THIRD"];
    let submit = |index: usize| {
        fixture.request(
            "POST",
            "/api/v1/chet/inputs",
            json!({"id":ids[index],"request":{"text":texts[index],"context":null}}),
        )
    };
    assert_eq!(submit(0).await.0, axum::http::StatusCode::OK);
    wait_opencode_fixture(|| root.join("admission-started").exists()).await;
    // Private Chat joins the bound session's inbox: the second input waits for
    // the first admission, then enters the inbox while the first turn runs.
    assert_eq!(submit(1).await.0, axum::http::StatusCode::OK);
    std::fs::write(root.join("release-admission"), "go").expect("release HTTP receipt");
    fixture.wait_for(ids[0], "receipt").await;
    wait_opencode_fixture(|| opencode_fixture_requests(&root).len() == 2).await;
    let analyst = fixture
        .state
        .codex_voice
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("OpenCode owner");
    assert!(analyst.analyst.tui_ready());
    assert!(!analyst.analyst.structured_only());
    let mut lifecycle = analyst.analyst.subscribe_lifecycle();
    let terminal = analyst
        .attach_terminal(
            cccc_runtime::TerminalAttachMode::Control,
            false,
            None,
            false,
            None,
        )
        .await
        .expect("native terminal remains usable");
    assert!(
        terminal
            .input()
            .write(b"/new\n")
            .expect("switch visible chat")
    );
    wait_opencode_fixture(|| {
        std::fs::read_to_string(root.join("terminal-session"))
            .is_ok_and(|session| session == "ses_visible_other")
    })
    .await;
    assert!(terminal.input().write(b"TUI_ONLY\n").expect("native input"));
    wait_opencode_fixture(|| root.join("terminal-inputs.jsonl").exists()).await;
    assert_eq!(submit(2).await.0, axum::http::StatusCode::OK);
    // HTTP registration returns before asynchronous admission; establish its order first.
    fixture.wait_queued(ids[2]).await;
    // Result notifications and Group input must not use the switched terminal either.
    assert!(matches!(
        analyst
            .analyst
            .begin_actor_result("result-notice", "NOTICE", false)
            .await
            .expect("queue result"),
        VoiceDelegationAdmission::Queued { .. }
    ));
    assert!(matches!(
        analyst
            .analyst
            .submit_group_input_until("group-input", "GROUP", &group_wait)
            .await
            .expect("queue Group input"),
        VoiceDelegationAdmission::Queued { .. }
    ));
    // Private inputs share the inbox; a result notice and a Group input each
    // wait for a turn of their own.
    assert_eq!(opencode_fixture_requests(&root).len(), 3);
    std::fs::write(root.join("release-completion"), "go").expect("finish first turn");
    for (id, text) in ids.into_iter().zip(texts) {
        let records = fixture.wait_for(id, "result").await;
        let result = records
            .iter()
            .find(|r| r["kind"] == "result")
            .expect("own result");
        assert_eq!(result["input_ids"], json!([id]));
        assert_eq!(result["outcome"]["status"], "completed");
        assert_eq!(result["outcome"]["text"], format!("Answer: {text}"));
        assert_eq!(records.iter().filter(|r| r["kind"] == "result").count(), 1);
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let AnalystLifecycleEvent::Completed {
                delegation_ids,
                result,
                ..
            } = lifecycle.recv().await.expect("lifecycle")
                && delegation_ids.iter().any(|id| id == "group-input")
            {
                assert_eq!(result, "Answer: GROUP");
                break;
            }
        }
    })
    .await
    .expect("Group queue resumed");
    let requests = opencode_fixture_requests(&root);
    assert_eq!(
        requests
            .iter()
            .map(|r| r["text"].as_str().expect("text"))
            .collect::<Vec<_>>(),
        [texts[0], texts[1], texts[2], "NOTICE", "GROUP"]
    );
    assert!(
        requests
            .iter()
            .all(|r| r["sessionID"] == "ses_chet_fixture")
    );
    // Private text keeps OpenCode's own delivery setting; exclusive turns queue.
    assert_eq!(
        requests
            .iter()
            .map(|r| r.get("delivery").and_then(Value::as_str))
            .collect::<Vec<_>>(),
        [None, None, None, Some("queue"), Some("queue")]
    );
    assert_eq!(
        requests
            .iter()
            .map(|r| r["id"].as_str().expect("HTTP request ID"))
            .collect::<std::collections::HashSet<_>>()
            .len(),
        5
    );
    let terminal_inputs =
        std::fs::read_to_string(root.join("terminal-inputs.jsonl")).expect("native trace");
    let terminal_inputs = terminal_inputs
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("terminal input trace record"))
        .collect::<Vec<_>>();
    assert_eq!(
        terminal_inputs,
        [json!({"sessionID":"ses_visible_other","text":"TUI_ONLY"})]
    );
    wait_opencode_fixture(|| {
        analyst
            .analyst
            .try_in_flight()
            .is_some_and(|(queued, working)| queued.is_empty() && working.is_empty())
    })
    .await;
    drop(terminal);
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_chet_unconfirmed_admission_does_not_replay_or_start_later_inputs() {
    if isolated_child(
        "codex_voice::acp_regression_tests::opencode_chet_unconfirmed_admission_does_not_replay_or_start_later_inputs",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let root = fixture.configure_opencode();
    let first = uuid::Uuid::new_v4();
    let next = uuid::Uuid::new_v4();
    for (id, text) in [
        (first, "DELAY_ADMISSION_DISCONNECT_ADMISSION"),
        (next, "MUST_NOT_START"),
    ] {
        let (status, _) = fixture
            .request(
                "POST",
                "/api/v1/chet/inputs",
                json!({"id":id,"request":{"text":text,"context":null}}),
            )
            .await;
        assert_eq!(status, axum::http::StatusCode::OK);
        if id == first {
            wait_opencode_fixture(|| root.join("admission-started").exists()).await;
        }
    }
    // NEXT waits behind the first admission, which holds the Chet owner.
    std::fs::write(root.join("release-admission"), "go").expect("disconnect HTTP admission");
    let analyst = fixture
        .state
        .codex_voice
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("OpenCode owner");
    wait_opencode_fixture(|| {
        analyst.info().warning == "analyst_disconnected"
            && analyst
                .analyst
                .try_in_flight()
                .is_some_and(|(queued, working)| queued.is_empty() && working.is_empty())
    })
    .await;
    let (status, next_history) = fixture
        .request("GET", &format!("/api/v1/chet/inputs/{next}"), json!(null))
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    let next_records = next_history["result"]["records"]
        .as_array()
        .expect("next input history");
    assert!(next_records.iter().any(|r| r["kind"] == "input"));
    // Invalidation may drain NEXT as not_started, or race with an already failed
    // local admission that conservatively leaves it unconfirmed. Neither sends it.
    assert!(
        !next_records
            .iter()
            .any(|r| r["kind"] == "result" || r["kind"] == "receipt")
    );
    let (status, first_records) = fixture
        .request("GET", &format!("/api/v1/chet/inputs/{first}"), json!(null))
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert!(
        !first_records["result"]["records"]
            .as_array()
            .expect("first input history records")
            .iter()
            .any(|r| r["kind"] == "result")
    );
    let requests = opencode_fixture_requests(&root);
    assert_eq!(
        requests.len(),
        1,
        "uncertain input is not retried and queued work is not started"
    );
    assert!(
        requests[0]["text"]
            .as_str()
            .expect("unconfirmed HTTP request text")
            .contains("DISCONNECT_ADMISSION")
    );
    assert!(
        !root.join("terminal-inputs.jsonl").exists(),
        "unconfirmed admission must not fall back to typing into the viewer"
    );
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_http_submits_once_and_exposes_history_without_a_voice_call() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_http_submits_once_and_exposes_history_without_a_voice_call",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let (status, empty) = fixture
        .request("GET", "/api/v1/chet/history", json!(null))
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(empty["result"]["records"], json!([]));
    assert!(!fixture.home.root().join("state/chet").exists());

    let id = uuid::Uuid::new_v4();
    let body = json!({"id":id,"request":{"text":"HTTP fixture request","context":null}});
    let (status, first) = fixture
        .request("POST", "/api/v1/chet/inputs", body.clone())
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(first["result"]["registration"], "inserted");
    let (status, duplicate) = fixture.request("POST", "/api/v1/chet/inputs", body).await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(duplicate["result"]["registration"], "existing");
    let records = fixture.wait_for(id, "result").await;
    assert_eq!(records.iter().filter(|r| r["kind"] == "input").count(), 1);
    assert_eq!(records.iter().filter(|r| r["kind"] == "receipt").count(), 1);
    assert!(records.iter().any(|r| {
        r["kind"] == "result"
            && r["outcome"]["text"]
                .as_str()
                .is_some_and(|s| s.contains("HTTP fixture request"))
    }));
    let requests = cccc_core::codex_voice_settings::workdir(&fixture.home)
        .expect("workdir")
        .join("fixture_requests.jsonl");
    let prompt_count = std::fs::read_to_string(requests)
        .expect("fixture requests")
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|request| request["method"] == "session/prompt")
        .count();
    assert_eq!(prompt_count, 1);
    assert!(fixture.state.codex_voice.current().await.call.is_none());
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_manual_stop_keeps_history_and_resume_fenced_to_the_owner() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_manual_stop_keeps_history_and_resume_fenced_to_the_owner",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let sessions = &fixture.state.codex_voice;
    let (code, cold) = fixture
        .request("GET", "/api/v1/chet/status", json!(null))
        .await;
    assert!(code.is_success());
    assert_eq!(cold["result"]["manually_stopped"], false);
    assert!(cold["result"]["generation"].is_null());

    let (code, started) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert!(code.is_success(), "{started}");
    let original = started["result"]["generation"]
        .as_str()
        .expect("owner generation");
    let epoch = sessions.chet_epoch();
    let original_thread = sessions
        .state
        .lock()
        .await
        .analyst
        .as_ref()
        .expect("started owner")
        .analyst
        .thread_id()
        .to_owned();
    let (_, repeated) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert_eq!(repeated["result"]["generation"], original);
    assert!(sessions.current().await.call.is_none());
    let workdir = cccc_core::codex_voice_settings::workdir(&fixture.home).expect("workspace");
    let request_log = workdir.join("fixture_requests.jsonl");
    assert!(
        !std::fs::read_to_string(&request_log)
            .expect("protocol log")
            .contains("session/prompt")
    );

    let running_id = uuid::Uuid::new_v4();
    let running =
        json!({"id":running_id,"request":{"text":"HOLD a received input","context":null}});
    let (_, first) = fixture
        .request("POST", "/api/v1/chet/inputs", running.clone())
        .await;
    assert_eq!(first["result"]["registration"], "inserted");
    fixture.wait_for(running_id, "receipt").await;
    let queued = uuid::Uuid::new_v4();
    let (_, second) = fixture
        .request(
            "POST",
            "/api/v1/chet/inputs",
            json!({
                "id":queued,"request":{"text":"This input stays in the host queue","context":null},
            }),
        )
        .await;
    assert_eq!(second["result"]["registration"], "inserted");
    fixture.wait_queued(queued).await;

    let (code, stopped) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert!(code.is_success(), "{stopped}");
    assert_eq!(stopped["result"]["manually_stopped"], true);
    assert!(stopped["result"]["generation"].is_null());
    assert_eq!(
        CodexVoiceSessions::default()
            .chet_user_status(&fixture.home)
            .expect("reopen status")["manually_stopped"],
        true
    );
    let (_, repeated_stop) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert_eq!(repeated_stop["result"], stopped["result"]);
    let (_, queued_history) = fixture
        .request("GET", &format!("/api/v1/chet/inputs/{queued}"), json!(null))
        .await;
    let queued_facts = queued_history["result"]["records"]
        .as_array()
        .expect("history after Stop");
    assert!(queued_facts.iter().any(|r| r["kind"] == "not_started"));
    assert!(!queued_facts.iter().any(|r| r["kind"] == "receipt"));
    let running_facts = fixture.wait_for(running_id, "receipt").await;
    assert!(
        !running_facts
            .iter()
            .any(|r| matches!(r["kind"].as_str(), Some("result" | "not_started")))
    );

    let (_, existing) = fixture
        .request("POST", "/api/v1/chet/inputs", running.clone())
        .await;
    assert_eq!(existing["result"]["registration"], "existing");
    let mut conflict = running;
    conflict["request"]["text"] = json!("different request with the same UUID");
    let (_, conflict) = fixture
        .request("POST", "/api/v1/chet/inputs", conflict)
        .await;
    assert_eq!(conflict["error"]["code"], "chet_history_id_conflict");
    let unsent = uuid::Uuid::new_v4();
    let newer = json!({"id":unsent,"request":{"text":"while stopped","context":null}});
    let (_, rejected) = fixture
        .request("POST", "/api/v1/chet/inputs", newer.clone())
        .await;
    assert_eq!(rejected["error"]["code"], "chet_stopped");
    let (_, absent) = fixture
        .request("GET", &format!("/api/v1/chet/inputs/{unsent}"), json!(null))
        .await;
    assert!(absent["result"]["records"].is_null());

    let (_, embedded) = fixture.request("POST", "/api/v1/codex_voice/calls", json!({
        "offer_sdp":"Fixture offer should never reach the provider",
        "client_session_id":"embedded-assistant-fixture",
        "application_context":{"id":"fixture","mode":"assistant","instructions":"This is a fixture"},
    })).await;
    assert_eq!(embedded["error"]["code"], "chet_stopped");
    assert_eq!(
        cccc_core::voice_recording_lease::current(&fixture.home).expect("mic lease"),
        json!({})
    );

    let refuse_resume = workdir.join("fixture_reject_load");
    std::fs::write(&refuse_resume, "refuse session/load").expect("fixture marker");
    let (_, failed_start) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert_eq!(failed_start["error"]["code"], "chet_start_failed");
    let (_, after_failure) = fixture
        .request("GET", "/api/v1/chet/status", json!(null))
        .await;
    assert_eq!(after_failure["result"]["manually_stopped"], true);
    assert!(after_failure["result"]["generation"].is_null());
    assert_eq!(
        failed_start["error"]["details"]["start_problem"],
        after_failure["result"]["start_problem"]
    );
    assert_eq!(
        after_failure["result"]["start_problem"]["code"],
        "start_failed"
    );
    assert!(after_failure["result"]["fresh_start_token"].is_string());
    std::fs::remove_file(refuse_resume).expect("allow fixture resume");

    let (code, restarted) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert!(code.is_success(), "{restarted}");
    assert!(restarted["result"].get("fresh_start_token").is_none());
    assert_eq!(restarted["result"]["manually_stopped"], false);
    assert_ne!(restarted["result"]["generation"], original);
    let current = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("resumed owner");
    assert_eq!(current.analyst.thread_id(), original_thread);
    assert!(matches!(
        sessions
            .submit_chet_input(
                &fixture.home,
                unsent,
                &cccc_core::chet_history::TextRequest {
                    text: "a request waiting on the old epoch".into(),
                    context: None,
                },
                epoch
            )
            .await,
        Err(ChetSubmitError::NotStarted)
    ));
    let log = std::fs::read_to_string(&request_log).expect("protocol log after resume");
    assert_eq!(log.matches("session/prompt").count(), 1);
    assert!(log.contains("session/load"));
    let (_, after_restart) = fixture.request("POST", "/api/v1/chet/inputs", newer).await;
    assert_eq!(after_restart["result"]["registration"], "inserted");
    fixture.wait_for(unsent, "result").await;
    let settings_path = fixture.home.root().join("settings.yaml");
    let settings = std::fs::read(&settings_path).expect("fixture settings");
    std::fs::write(&settings_path, "codex_voice: [").expect("corrupt fixture settings");
    for (method, path) in [
        ("GET", "/api/v1/chet/status"),
        ("POST", "/api/v1/chet/start"),
        ("POST", "/api/v1/chet/stop"),
    ] {
        let (_, unavailable) = fixture.request(method, path, json!(null)).await;
        assert_eq!(unavailable["error"]["code"], "chet_settings_unavailable");
    }
    assert_eq!(
        sessions
            .current()
            .await
            .analyst
            .expect("owner retained")
            .generation,
        restarted["result"]["generation"]
            .as_str()
            .expect("restarted generation")
    );
    std::fs::write(&settings_path, settings).expect("restore fixture settings");
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_fresh_start_requires_the_failed_resume_and_explicit_confirmation() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_fresh_start_requires_the_failed_resume_and_explicit_confirmation",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let (profiles, env) = fixture.link_runtime_profile();
    let id = uuid::Uuid::new_v4();
    let (_, submitted) = fixture
        .request(
            "POST",
            "/api/v1/chet/inputs",
            json!({"id":id, "request":{"text":"materialize this session","context":null}}),
        )
        .await;
    assert_eq!(submitted["result"]["registration"], "inserted");
    let history = fixture.wait_for(id, "result").await;
    let (_, stopped) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert_eq!(stopped["result"]["manually_stopped"], true);
    assert!(stopped["result"].get("fresh_start_token").is_none());
    let receipt = fixture
        .home
        .daemon_dir()
        .join(persistence::TEST_ANALYST_STATE_FILE);
    let original = std::fs::read(&receipt).expect("receipt");
    let mut changed: Value = serde_json::from_slice(&original).expect("receipt JSON");
    let old_id = changed["thread_id"]
        .as_str()
        .expect("saved thread")
        .to_owned();
    let workdir = cccc_core::codex_voice_settings::workdir(&fixture.home).expect("workspace");
    std::fs::write(workdir.join("fixture_reject_load"), "").expect("reject every load");
    let frames =
        || std::fs::read_to_string(workdir.join("fixture_requests.jsonl")).expect("frames");
    let status = || async {
        fixture
            .request("GET", "/api/v1/chet/status", json!(null))
            .await
            .1["result"]
            .clone()
    };
    let start = |body| fixture.request("POST", "/api/v1/chet/start", body);

    // Removing the executable does not invalidate the saved conversation.
    // Put it back and a genuine refusal to load still offers a fresh start.
    let program = fixture._temp.path().join("devin");
    let away = fixture._temp.path().join("away");
    std::fs::rename(&program, &away).expect("hide executable");
    let (_, missing) = start(json!({})).await;
    let problem = json!({"code":"command_not_found"});
    assert_eq!(missing["error"]["details"]["start_problem"], problem);
    let current = status().await;
    assert_eq!(current["start_problem"], problem);
    assert_eq!(current["manually_stopped"], true);
    assert!(current.get("fresh_start_token").is_none());
    assert_eq!(std::fs::read(&receipt).expect("receipt"), original);
    std::fs::rename(away, program).expect("restore executable");

    let retry = || async {
        let (_, failed) = start(json!({})).await;
        assert_eq!(failed["error"]["code"], "chet_start_failed");
        let current = status().await;
        assert_eq!(current["manually_stopped"], true);
        assert!(current["generation"].is_null());
        assert!(!current.to_string().contains(&old_id));
        let token = current["fresh_start_token"].as_str().expect("confirmation");
        assert!(uuid::Uuid::parse_str(token).is_ok());
        json!({"new_session_for":token})
    };
    let first = retry().await;
    let confirmation = retry().await;
    assert_eq!(first, confirmation);
    assert_eq!(frames().matches("session/load").count(), 2);
    assert_eq!(frames().matches("session/new").count(), 1);
    assert_eq!(std::fs::read(&receipt).expect("old receipt"), original);

    let stale = || async {
        let (code, response) = start(confirmation.clone()).await;
        assert_eq!(code, axum::http::StatusCode::CONFLICT);
        assert_eq!(response["error"]["code"], "chet_generation_changed");
    };
    let mut other_env = env.clone();
    other_env.insert("FIXTURE_SETTING".into(), "changed".into());
    profiles
        .replace_secrets("ap_chet", other_env)
        .expect("edit profile");
    assert!(status().await.get("fresh_start_token").is_none());
    stale().await;
    profiles
        .replace_secrets("ap_chet", env)
        .expect("restore profile");
    changed["thread_id"] = json!("a-different-thread");
    cccc_core::fs::write_json(&receipt, &changed).expect("other receipt");
    assert!(status().await.get("fresh_start_token").is_none());
    stale().await;
    std::fs::write(&receipt, &original).expect("restore receipt");
    assert_eq!(frames().matches("session/new").count(), 1);
    assert_eq!(frames().matches("session/load").count(), 2);

    // A failed fresh launch consumes the approval but retains both the
    // paused state and the old receipt for another ordinary retry.
    let program = fixture._temp.path().join("devin");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o600))
        .expect("disable fixture");
    let (_, failed) = start(confirmation.clone()).await;
    assert_eq!(failed["error"]["code"], "chet_start_failed");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
        .expect("enable fixture");
    assert_eq!(status().await["manually_stopped"], true);
    assert_eq!(std::fs::read(&receipt).expect("old receipt"), original);
    stale().await;
    let confirmed = retry().await;
    assert_ne!(confirmed, confirmation);
    stale().await;
    let (code, fresh) = start(confirmed.clone()).await;
    assert!(code.is_success());
    assert!(fresh["result"]["generation"].is_string());
    assert_eq!(fresh["result"]["manually_stopped"], false);
    assert!(fresh["result"].get("fresh_start_token").is_none());
    let (_, replay) = start(confirmed).await;
    assert_eq!(replay["error"]["code"], "chet_generation_changed");
    assert_eq!(status().await["generation"], fresh["result"]["generation"]);
    assert_eq!(frames().matches("session/new").count(), 2);
    assert_eq!(frames().matches("session/load").count(), 3);
    assert_eq!(frames().matches("session/prompt").count(), 1);
    let current: Value = cccc_core::fs::read_json(&receipt).expect("new receipt");
    assert_ne!(current["thread_id"], old_id);
    assert_eq!(fixture.wait_for(id, "result").await, history);
    fixture.stop().await;
}

#[tokio::test]
async fn chet_manual_stop_records_a_group_expiry_before_it_can_be_lost() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_manual_stop_records_a_group_expiry_before_it_can_be_lost",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let root = fixture.configure_opencode();
    let sessions = &fixture.state.codex_voice;
    let first = uuid::Uuid::new_v4();
    let second = uuid::Uuid::new_v4();
    let (status, _) = fixture
        .request(
            "POST",
            "/api/v1/chet/inputs",
            json!({
                "id":first,"request":{"text":"FIRST_DELAY_ADMISSION_HOLD_FIRST","context":null},
            }),
        )
        .await;
    assert!(status.is_success());
    wait_opencode_fixture(|| root.join("admission-started").exists()).await;
    let (status, _) = fixture
        .request(
            "POST",
            "/api/v1/chet/inputs",
            json!({
                "id":second,"request":{"text":"SECOND","context":null},
            }),
        )
        .await;
    assert!(status.is_success());
    std::fs::write(root.join("release-admission"), "go").expect("confirm first admission");
    fixture.wait_for(first, "receipt").await;
    fixture.wait_queued(second).await;
    wait_opencode_fixture(|| opencode_fixture_requests(&root).len() == 2).await;

    let group = cccc_core::GroupStore::new(fixture.home.clone())
        .expect("Groups")
        .create("Expiry fixture", "")
        .expect("Group");
    let mut observed_waits = Vec::new();
    for text in ["unclaimed source", "claimed source"] {
        let sent = fixture.client.call(&chet_daemon_request("send", json!({
            "by":"user","group_id":group.group_id,"to":["@chet"],"message_mode":"send","text":text,
        }))).await.expect("seed Group source");
        let input = cccc_contracts::chet::GroupInput {
            group_id: group.group_id.clone(),
            group_generation: cccc_core::connect_groups::generation(&group),
            event_id: sent.result["event"]["id"]
                .as_str()
                .expect("source event")
                .to_owned(),
            sender: cccc_contracts::chet::GroupInputSender::User,
            reply_to: None,
        };
        let registered = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_group_input",
                json!({
                    "by":"user","input":input,
                }),
            ))
            .await
            .expect("register Group source");
        let id = uuid::Uuid::parse_str(registered.result["id"].as_str().expect("input UUID"))
            .expect("UUID");
        let wait = Arc::new(GroupWaitDeadline::new(tokio::time::Instant::now()));
        sessions
            .observe_chet_group_wait(id, &group.group_id, &wait)
            .await;
        assert!(
            wait.expired(),
            "the live private inbox held back the Group source"
        );
        if text == "claimed source" {
            let claim = fixture
                .client
                .call(&chet_daemon_request(
                    "chet_history_claim_group_input",
                    json!({
                        "by":"user","input_id":id,
                    }),
                ))
                .await
                .expect("claim before Stop");
            assert_eq!(claim.result["registration"], "inserted");
            let prepared = sessions
                .prepare_chet_for_group_input(&fixture.home)
                .await
                .expect("prepare owner")
                .expect("owner available");
            sessions
                .submit_chet_group_input(
                    prepared,
                    &fixture.home,
                    id,
                    &cccc_core::chet_history::TextRequest {
                        text: text.into(),
                        context: None,
                    },
                    (&input, &wait),
                )
                .await
                .expect("retain expired input in old inbox");
        }
        observed_waits.push((id, wait));
    }
    let (status, stopped) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert!(status.is_success(), "{stopped}");
    assert_eq!(stopped["result"]["manually_stopped"], true);
    assert!(stopped["result"]["generation"].is_null());
    for (id, wait) in observed_waits {
        assert!(wait.expired());
        let (_, history) = fixture
            .request("GET", &format!("/api/v1/chet/inputs/{id}"), json!(null))
            .await;
        let records = history["result"]["records"]
            .as_array()
            .expect("history after Stop");
        assert!(
            records
                .iter()
                .any(|r| r["kind"] == "not_started" && r["wait_expired"] == true)
        );
        assert!(!records.iter().any(|r| r["kind"] == "receipt"));
        let claim_after_stop = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_claim_group_input",
                json!({
                    "by":"user","input_id":id,
                }),
            ))
            .await
            .expect("new owner attempts claim with only durable facts");
        assert_eq!(claim_after_stop.result["registration"], "existing");
    }
    assert_eq!(
        opencode_fixture_requests(&root).len(),
        2,
        "no Group source reached OpenCode"
    );
    fixture.stop().await;
}

#[tokio::test]
async fn chet_http_reports_a_known_pre_admission_failure() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_http_reports_a_known_pre_admission_failure",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    std::fs::remove_file(fixture._temp.path().join("devin")).expect("remove fake Runtime");
    let id = uuid::Uuid::new_v4();
    let body = json!({"id":id,"request":{"text":"not submitted","context":null}});
    let (status, first) = fixture
        .request("POST", "/api/v1/chet/inputs", body.clone())
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(first["result"]["registration"], "inserted");
    let records = fixture.wait_for(id, "not_started").await;
    assert!(
        records
            .iter()
            .any(|r| r["kind"] == "not_started" && r["reason"] == "assistant_unavailable")
    );
    assert!(
        !records
            .iter()
            .any(|r| matches!(r["kind"].as_str(), Some("receipt" | "result")))
    );
    let (status, live) = fixture
        .request("GET", "/api/v1/chet/status", json!(null))
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(
        live["result"]["start_problem"],
        json!({"code":"command_not_found"})
    );
    assert!(!live.to_string().contains("devin"));
    let (_, retry) = fixture.request("POST", "/api/v1/chet/inputs", body).await;
    assert_eq!(retry["result"]["registration"], "existing");
    fixture.stop().await;
}

#[tokio::test]
async fn chet_start_reports_only_verified_claude_versions() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_start_reports_only_verified_claude_versions",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let program = fixture._temp.path().join("claude");
    cccc_core::codex_voice_settings::save(
        &fixture.home,
        &AgentRuntimeSettings {
            runtime: ActorRuntime::Claude,
            command: vec![program.to_string_lossy().into_owned()],
            ..Default::default()
        },
    )
    .expect("settings");
    for (line, expected) in [
        (
            "2.1.200 (Claude Code)",
            json!({"code":"claude_outdated","installed":"2.1.200","required":"2.1.259"}),
        ),
        ("proxy 1.2.3.4", json!({"code":"start_failed"})),
        ("not a version", json!({"code":"start_failed"})),
    ] {
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho '{line}'\necho '/private/API_SECRET' >&2\n"),
        )
        .expect("fixture");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
            .expect("executable");
        let (_, start) = fixture
            .request("POST", "/api/v1/chet/start", json!({}))
            .await;
        assert_eq!(start["error"]["details"]["start_problem"], expected);
        let (_, status) = fixture
            .request("GET", "/api/v1/chet/status", json!(null))
            .await;
        assert_eq!(status["result"]["start_problem"], expected);
        for response in [&start, &status] {
            let text = response.to_string();
            assert!(!text.contains("API_SECRET") && !text.contains(&*program.to_string_lossy()));
        }
    }
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_text_reuses_an_existing_assistant_voice_owner() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_text_reuses_an_existing_assistant_voice_owner",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let runtime = Arc::new(
        persistence::launch_analyst(&fixture.home)
            .await
            .expect("fake Analyst"),
    );
    runtime.start_monitor(
        fixture.home.clone(),
        Arc::clone(&fixture.state.codex_voice.chet_history_write_failed),
    );
    persistence::persist_analyst(&fixture.home, &runtime, false).expect("persist fixture owner");
    fixture.state.codex_voice.state.lock().await.analyst = Some(Arc::clone(&runtime));
    let call =
        local_assistant_call(&fixture.home, &fixture.state.codex_voice, &runtime, false).await;
    let id = uuid::Uuid::new_v4();
    let body = json!({"id":id,"request":{"text":"text while Voice is active","context":null}});
    assert_eq!(
        fixture.request("POST", "/api/v1/chet/inputs", body).await.0,
        axum::http::StatusCode::OK
    );
    let records = fixture.wait_for(id, "result").await;
    assert!(records.iter().any(|record| {
        record["kind"] == "result"
            && record["outcome"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("text while Voice is active"))
    }));
    let state = fixture.state.codex_voice.state.lock().await;
    assert!(
        state
            .active
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, &call))
    );
    assert!(
        state
            .analyst
            .as_ref()
            .is_some_and(|analyst| Arc::ptr_eq(analyst, &runtime))
    );
    drop(state);
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_cancel_records_runtime_outcome_and_unsent_queue_separately() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_cancel_records_runtime_outcome_and_unsent_queue_separately",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let active = uuid::Uuid::new_v4();
    let queued = uuid::Uuid::new_v4();
    let first = json!({"id":active,"request":{"text":"HOLD active Chet task","context":null}});
    assert_eq!(
        fixture
            .request("POST", "/api/v1/chet/inputs", first)
            .await
            .0,
        axum::http::StatusCode::OK
    );
    fixture.wait_for(active, "receipt").await;
    let second = json!({"id":queued,"request":{"text":"queued Chet task","context":null}});
    assert_eq!(
        fixture
            .request("POST", "/api/v1/chet/inputs", second)
            .await
            .0,
        axum::http::StatusCode::OK
    );
    let generation = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let (_, status) = fixture
                .request("GET", "/api/v1/chet/status", json!(null))
                .await;
            if status["result"]["queued"]
                .as_array()
                .is_some_and(|ids| ids.contains(&json!(queued)))
            {
                break status["result"]["generation"]
                    .as_str()
                    .expect("generation")
                    .to_owned();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("input queued");
    let (status, accepted) = fixture
        .request(
            "POST",
            &format!("/api/v1/codex_voice/analysts/{generation}/cancel"),
            json!(null),
        )
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(accepted["result"]["cancelled"], true);
    let first_facts = fixture.wait_for(active, "result").await;
    assert!(
        first_facts
            .iter()
            .any(|record| record["kind"] == "result" && record["outcome"]["status"] == "cancelled")
    );
    let second_facts = fixture.wait_for(queued, "not_started").await;
    assert!(
        second_facts
            .iter()
            .any(|record| record["kind"] == "not_started" && record["reason"] == "cancelled")
    );
    assert!(
        !second_facts
            .iter()
            .any(|record| matches!(record["kind"].as_str(), Some("receipt" | "result")))
    );
    let requests = cccc_core::codex_voice_settings::workdir(&fixture.home)
        .expect("workdir")
        .join("fixture_requests.jsonl");
    let prompts = std::fs::read_to_string(requests).expect("fixture requests");
    assert!(!prompts.contains("queued Chet task"));
    fixture.stop().await;
}

#[tokio::test]
async fn chet_status_does_not_wait_for_an_analyst_launch() {
    let sessions = CodexVoiceSessions::new();
    let id = uuid::Uuid::new_v4();
    let _preparing = sessions.track_chet_preparation(id);
    let lock = sessions.state.lock().await;
    let status = tokio::time::timeout(Duration::from_millis(100), sessions.chet_status())
        .await
        .expect("status must not wait behind the launching owner");
    assert_eq!(status["owner_busy"], true);
    assert_eq!(status["preparing"], json!([id]));
    drop(lock);
    assert_eq!(sessions.chet_status().await["owner_busy"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_group_owner_recovers_unclaimed_inputs_without_replaying_claims() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_group_owner_recovers_unclaimed_inputs_without_replaying_claims",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let group = cccc_core::GroupStore::new(fixture.home.clone())
        .expect("groups")
        .create("group input fixture", "")
        .expect("group");
    let mut sources = Vec::new();
    for text in [
        "first group input",
        "claimed group input",
        "third group input",
    ] {
        let sent = fixture
            .client
            .call(&chet_daemon_request(
                "send",
                json!({
                    "by":"user","group_id":group.group_id,"to":["@chet"],
                    "message_mode":"send","text":text
                }),
            ))
            .await
            .expect("send");
        assert!(sent.ok, "fixture event was not accepted");
        sources.push(
            sent.result["event"]["id"]
                .as_str()
                .expect("event ID")
                .to_owned(),
        );
    }
    let mut registered = Vec::new();
    for event_id in &sources[..2] {
        let input = cccc_contracts::chet::GroupInput {
            group_id: group.group_id.clone(),
            group_generation: cccc_core::connect_groups::generation(&group),
            event_id: event_id.clone(),
            sender: cccc_contracts::chet::GroupInputSender::User,
            reply_to: None,
        };
        let result = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_group_input",
                json!({"by":"user","input":input}),
            ))
            .await
            .expect("register");
        assert!(result.ok, "fixture registration was rejected");
        registered
            .push(uuid::Uuid::parse_str(result.result["id"].as_str().expect("id")).expect("UUID"));
    }
    let claim = fixture
        .client
        .call(&chet_daemon_request(
            "chet_history_claim_group_input",
            json!({"by":"user","input_id":registered[1]}),
        ))
        .await
        .expect("claim");
    assert_eq!(claim.result["registration"], "inserted");

    // The public history page and per-input reconciliation return the same
    // bounded source view, without a separate request for each Group message.
    let (status, history) = fixture
        .request("GET", "/api/v1/chet/history", json!(null))
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    let first_id = registered[0].to_string();
    assert_eq!(
        history["result"]["sources"][&first_id]["status"],
        "available"
    );
    assert_eq!(
        history["result"]["sources"][&first_id]["text"],
        "first group input"
    );
    let (status, detail) = fixture
        .request(
            "GET",
            &format!("/api/v1/chet/inputs/{first_id}"),
            json!(null),
        )
        .await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(
        detail["result"]["sources"][&first_id],
        history["result"]["sources"][&first_id]
    );

    // While paused, an already registered input and a source only in the
    // Group ledger both wait without a claim. The second was already claimed.
    let (status, _) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert!(status.is_success());
    crate::chet_group_input::spawn_with_interval(fixture.state.clone(), Duration::from_millis(100));
    let third = fixture.group_input(&sources[2]).await;
    for pending in [registered[0], third] {
        let (_, detail) = fixture
            .request(
                "GET",
                &format!("/api/v1/chet/inputs/{pending}"),
                json!(null),
            )
            .await;
        assert_eq!(
            detail["result"]["records"]
                .as_array()
                .expect("pending request")
                .len(),
            1
        );
        assert_eq!(detail["result"]["records"][0]["kind"], "group_input");
    }
    assert!(fixture.state.codex_voice.current().await.analyst.is_none());
    let (status, start) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert!(status.is_success(), "{start}");
    fixture.wait_for(registered[0], "result").await;
    fixture.wait_for(third, "result").await;
    let claimed = fixture
        .client
        .call(&chet_daemon_request(
            "chet_history_find",
            json!({"by":"user","id":registered[1]}),
        ))
        .await
        .expect("claimed history");
    assert!(
        claimed.result["records"]
            .as_array()
            .expect("records")
            .iter()
            .any(|row| row["kind"] == "group_dispatch")
    );
    assert!(
        !claimed.result["records"]
            .as_array()
            .expect("records")
            .iter()
            .any(|row| row["kind"] == "receipt" || row["kind"] == "result")
    );

    let seen = fixture.group_prompts();
    let seen = seen
        .iter()
        .map(|body| &body["event_id"])
        .collect::<Vec<_>>();
    assert_eq!(seen, [&sources[0], &sources[2]]);
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_reads_the_group_with_a_question_first() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_reads_the_group_with_a_question_first",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    cccc_core::settings::update(&fixture.home, |global| {
        global.unattended = cccc_contracts::chet::UnattendedSettings {
            enabled: true,
            since: Some(cccc_contracts::utc_now()),
        };
        Ok(())
    })
    .expect("unattended mode");
    let call = async |op: &str, args: Value| {
        let request = chet_daemon_request(op, args);
        let response = fixture.client.call(&request).await.expect("daemon");
        assert!(response.ok, "{op}: {:?}", response.error);
        Value::Object(response.result)
    };
    let mut groups = Vec::new();
    for title in ["busy", "answered", "plain", "asking"] {
        let created = call("group_create", json!({"by":"user","title":title})).await;
        let id = created["group"]["group_id"]
            .as_str()
            .or(created["group_id"].as_str());
        let id = id.expect("Group ID").to_owned();
        let member = json!({"by":"user","group_id":id,"actor_id":"ann","runtime":"custom"});
        call("actor_add", member).await;
        groups.push(id);
    }
    let [busy, answered, plain, asking] = &groups[..] else {
        unreachable!("four Groups");
    };
    let ops = json!([
        {"op":"coordination.brief.update","objective":"Take orders by Friday","current_focus":"Checkout"},
        {"op":"task.create","title":"Pay page","status":"active","assignee":"ann","outcome":"Works on a phone"},
        {"op":"task.create","title":"Old page","status":"done","assignee":"ann"},
        {"op":"task.create","title":"Someone else's","status":"active"},
    ]);
    call(
        "context_sync",
        json!({"by":"user","group_id":asking,"ops":ops}),
    )
    .await;
    let send = async |by: &str, group: &str, to: &str, mode: &str, text: &str| {
        let message = json!({"by":by,"group_id":group,"to":[to],"message_mode":mode,"text":text});
        let sent = call("send", message).await;
        sent["event"]["id"].as_str().expect("event ID").to_owned()
    };
    crate::chet_group_input::spawn_with_interval(fixture.state.clone(), Duration::from_millis(100));

    // These arrive while Chet is busy with another Group, and the user answers
    // the oldest question before Chet gets to it.
    let held = send("ann", busy, "user", "send", "HOLD").await;
    fixture
        .wait_for(fixture.group_input(&held).await, "receipt")
        .await;
    let old = send("ann", answered, "user", "request_reply", "Blue or green?").await;
    let plain = send("ann", plain, "user", "send", "All checks pass.").await;
    let withdrawn = send("ann", asking, "user", "send", "Not yesterday's build.").await;
    let ask = send(
        "ann",
        asking,
        "user",
        "request_reply",
        "Ship today's build?",
    )
    .await;
    let direct = send("user", asking, "@chet", "send", "What is left here?").await;
    let mut inputs = Vec::new();
    for event in [&old, &plain, &withdrawn, &ask, &direct] {
        inputs.push(fixture.group_input(event).await);
    }
    // Both copies were queued before the brief changed. The direct message
    // from the user in this same Group must still get no unattended context.
    call(
        "context_sync",
        json!({"by":"user","group_id":asking,"ops":[
            {"op":"coordination.brief.update","constraints":["The user publishes."]}
        ]}),
    )
    .await;
    let answer = json!({"by":"user","group_id":answered,"reply_to":old,"text":"Blue."});
    call("reply", answer).await;
    // The last one is registered a moment before it joins the queue.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (_, status) = fixture
        .request("GET", "/api/v1/chet/status", json!(null))
        .await;
    let generation = status["result"]["generation"].as_str().expect("generation");
    let cancel = format!("/api/v1/codex_voice/analysts/{generation}/cancel");
    let (cancelled, _) = fixture.request("POST", &cancel, json!(null)).await;
    assert!(cancelled.is_success());
    for input in inputs {
        fixture.wait_for(input, "result").await;
    }
    let prompts = fixture.group_prompts();
    let read = prompts.iter().map(|body| &body["event_id"]);
    assert_eq!(
        read.collect::<Vec<_>>(),
        [&held, &withdrawn, &ask, &direct, &old, &plain],
        "the Group that asks goes first, in its own order"
    );
    let goal = &prompts[2]["group_goal"];
    assert_eq!(
        prompts[1]["group_goal"]["constraints"],
        json!(["The user publishes."])
    );
    assert_eq!(goal["constraints"], json!(["The user publishes."]));
    assert!(goal.get("constraints_omitted").is_none());
    assert_eq!(goal["objective"], "Take orders by Friday");
    assert_eq!(goal["current_focus"], "Checkout");
    assert!(goal["brief_updated_at"].is_string());
    let tasks = goal["sender_tasks"].as_array().expect("tasks");
    assert_eq!(tasks.len(), 1, "only the sender's open tasks: {tasks:?}");
    assert_eq!(tasks[0]["title"], "Pay page");
    assert_eq!(tasks[0]["outcome"], "Works on a phone");
    assert!(prompts[3].get("group_goal").is_none(), "asked by the user");
    for n in [0, 4, 5] {
        assert_eq!(prompts[n]["group_goal"], json!({"constraints":[]}));
    }
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_failed_group_turn_the_others_wait_until_chet_completes_one() {
    if isolated_child(
        "codex_voice::acp_regression_tests::after_a_failed_group_turn_the_others_wait_until_chet_completes_one",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    cccc_core::settings::update(&fixture.home, |global| {
        global.unattended = cccc_contracts::chet::UnattendedSettings {
            enabled: true,
            since: Some(cccc_contracts::utc_now()),
        };
        Ok(())
    })
    .expect("unattended mode");
    let call = async |op: &str, args: Value| {
        let request = chet_daemon_request(op, args);
        let response = fixture.client.call(&request).await.expect("daemon");
        assert!(response.ok, "{op}: {:?}", response.error);
        Value::Object(response.result)
    };
    // Each in its own Group. A message brings along what its Group said before,
    // so the word that makes the fixture fail would fail the next one too.
    let new_group = async |title: &str| {
        let created = call("group_create", json!({"by":"user","title":title})).await;
        let id = created["group"]["group_id"]
            .as_str()
            .or(created["group_id"].as_str());
        let id = id.expect("Group ID").to_owned();
        let member = json!({"by":"user","group_id":id,"actor_id":"ann","runtime":"custom"});
        call("actor_add", member).await;
        id
    };
    let say = async |group: &str, by: &str, to: &str, mode: &str, text: &str| {
        let message = json!({"by":by,"group_id":group,"to":[to],"message_mode":mode,"text":text});
        let sent = call("send", message).await;
        sent["event"]["id"].as_str().expect("event ID").to_owned()
    };
    let ask = async |by: &str, to: &str, mode: &str, text: &str| {
        say(&new_group(text).await, by, to, mode, text).await
    };
    let send = async |text: &str| ask("ann", "user", "send", text).await;
    let ended = async |event: &str| {
        fixture
            .wait_for(fixture.group_input(event).await, "result")
            .await;
    };
    let private = async |text: &str| {
        let id = uuid::Uuid::new_v4();
        let body = json!({"id":id,"request":{"text":text,"context":null}});
        let (status, _) = fixture.request("POST", "/api/v1/chet/inputs", body).await;
        assert!(status.is_success());
        fixture.wait_for(id, "result").await;
    };
    let read = || {
        let prompts = fixture.group_prompts();
        let ids = prompts.iter().map(|body| body["event_id"].as_str());
        ids.map(|id| id.expect("event ID").to_owned())
            .collect::<Vec<_>>()
    };
    let backoff = async || {
        let (_, status) = fixture
            .request("GET", "/api/v1/chet/status", json!(null))
            .await;
        status["result"]["backoff"].clone()
    };
    let waits = async |count: usize| {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let shown = backoff().await;
                if shown["waiting"] == count {
                    let next = shown["next_try_at"].as_str().expect("time");
                    let next = chrono::DateTime::parse_from_rfc3339(next).expect("RFC 3339");
                    break next.signed_duration_since(chrono::Utc::now()).num_seconds();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("status shows the wait")
    };
    // Only the first pause is short enough to end by itself here.
    let short = Duration::from_secs(3);
    let long = Duration::from_secs(600);
    crate::chet_group_input::spawn_with_pauses(
        fixture.state.clone(),
        Duration::from_millis(100),
        [short, long, 2 * long, 2 * long, 2 * long],
    );

    let refused = send("FAIL_AFTER_RECEIPT one").await;
    ended(&refused).await;
    let question = ask("ann", "user", "request_reply", "Blue or green?").await;
    let risked = send("FAIL_AFTER_RECEIPT two").await;
    let report = send("All checks pass.").await;
    assert!(waits(3).await <= 3);
    assert_eq!(read(), [refused.as_str()], "the others wait");
    ended(&risked).await;
    assert!(waits(2).await > 60, "the second pause is longer");

    // A private message is not held back, and its failure changes nothing.
    private("FAIL_AFTER_RECEIPT private").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    waits(2).await;
    assert_eq!(
        read(),
        [refused.as_str(), &risked],
        "an ordinary message is tried before the older question"
    );

    // Chet completes a turn, so the rest go on at once in the usual order.
    private("Are you back?").await;
    ended(&question).await;
    ended(&report).await;
    assert_eq!(read(), [refused.as_str(), &risked, &question, &report]);
    assert!(backoff().await.is_null());

    // Turned off, unattended mode gives up the copies that wait, but not a request to Chet.
    let unattended = async |enabled: bool| {
        cccc_core::settings::update(&fixture.home, |global| {
            global.unattended.enabled = enabled;
            global.unattended.since = enabled.then(cccc_contracts::utc_now);
            Ok(())
        })
        .expect("unattended mode");
    };
    let fails = send("FAIL_AFTER_RECEIPT again").await;
    ended(&fails).await;
    let tried = send("FAIL_AFTER_RECEIPT and again").await;
    ended(&tried).await;
    let shared = new_group("What is left?").await;
    let request = say(&shared, "ann", "@chet", "send", "What is left?").await;
    let given_up = say(&shared, "ann", "user", "send", "Nobody needs this now.").await;
    assert!(waits(2).await > 60);
    unattended(false).await;
    fixture
        .wait_for(fixture.group_input(&given_up).await, "not_started")
        .await;
    assert!(waits(1).await > 60, "the request still waits");
    assert_eq!(read()[4..], [fails.clone(), tried.clone()]);
    unattended(true).await;

    // What the user asks from a Group does not wait. A failure leaves the next try where it is.
    let due = backoff().await["next_try_at"].clone();
    let early = ask("user", "@chet", "send", "FAIL_AFTER_RECEIPT early").await;
    ended(&early).await;
    waits(1).await;
    assert_eq!(backoff().await["next_try_at"], due);
    // It goes before the others of its Group, also after a copy there was given up, and an
    // answer ends the pause. Chet still sees what a member told the user before.
    let half = say(&shared, "ann", "user", "send", "Half of it is done.").await;
    waits(2).await;
    let asked = say(&shared, "user", "@chet", "send", "And now?").await;
    ended(&half).await;
    assert_eq!(read()[6..], [early, asked.clone(), request, half.clone()]);
    let prompts = fixture.group_prompts();
    let prompt = prompts.iter().find(|body| body["event_id"] == asked);
    let seen = prompt.expect("asked")["visible_history"].as_array();
    assert!(seen.is_some_and(|seen| seen.iter().any(|message| message["id"] == half)));
    let done = read().len();

    // It starts from the first pause again, and a restarted Chet from none.
    let third = send("FAIL_AFTER_RECEIPT three").await;
    ended(&third).await;
    let fourth = send("FAIL_AFTER_RECEIPT four").await;
    assert!(waits(1).await <= 3);
    ended(&fourth).await;
    let after = send("After the restart.").await;
    assert!(waits(1).await > 60);
    let (stopped, _) = fixture
        .request("POST", "/api/v1/chet/stop", json!(null))
        .await;
    assert!(stopped.is_success());
    assert!(backoff().await.is_null(), "a stopped Chet tries nothing");
    let (started, _) = fixture
        .request("POST", "/api/v1/chet/start", json!(null))
        .await;
    assert!(started.is_success());
    ended(&after).await;
    assert_eq!(read()[done..], [third, fourth, after]);
    assert!(backoff().await.is_null());
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_pending_group_sources_reconcile_after_restart() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_pending_group_sources_reconcile_after_restart",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let groups = cccc_core::GroupStore::new(fixture.home.clone()).expect("groups");
    let mut invalid = Vec::new();
    let mut unreadable = Vec::new();
    let mut claimed = None;

    for case in [
        "removed",
        "replaced",
        "new_group",
        "deleted",
        "missing_event",
        "unreadable",
        "transient_missing",
        "removal_in_progress",
        "replacement_in_progress",
        "claimed_removed",
    ] {
        let mut group = groups.create(case, "").expect("group");
        let mut worker = cccc_contracts::Actor::new("worker");
        worker.generation = "original-member".into();
        worker.runtime = cccc_contracts::ActorRuntime::WebModel;
        group.actors.push(worker.clone());
        groups.save(&group).expect("member");
        let original_group = group.clone();
        let mut added = cccc_contracts::Event::new("actor.add", &group.group_id);
        added.data.insert("actor".into(), json!(worker));
        let ledger = groups.ledger_path(&group.group_id).expect("ledger");
        cccc_core::ledger::append(&ledger, &added).expect("member registration");
        let sent = fixture
            .client
            .call(&chet_daemon_request(
                "send",
                json!({"group_id":group.group_id,"by":"worker","to":["@chet"],
                    "message_mode":"send","text":"Please help"}),
            ))
            .await
            .expect("send");
        assert!(sent.ok, "{sent:?}");
        let input = cccc_contracts::chet::GroupInput {
            group_id: group.group_id.clone(),
            group_generation: cccc_core::connect_groups::generation(&group),
            event_id: sent.result["event"]["id"].as_str().expect("id").into(),
            sender: cccc_contracts::chet::GroupInputSender::Actor {
                actor_id: "worker".into(),
                actor_generation: "original-member".into(),
            },
            reply_to: None,
        };
        let registered = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_group_input",
                json!({"by":"user","input":input}),
            ))
            .await
            .expect("register");
        assert!(registered.ok, "{registered:?}");
        let id =
            uuid::Uuid::parse_str(registered.result["id"].as_str().expect("id")).expect("UUID");
        match case {
            "removed" => {
                group.actors.clear();
                groups.save(&group).expect("remove member");
                let mut event = cccc_contracts::Event::new("actor.remove", &group.group_id);
                event.data.insert("actor_id".into(), json!("worker"));
                cccc_core::ledger::append(&ledger, &event).expect("commit removal");
            }
            "replaced" => {
                group.actors[0].generation = "replacement-member".into();
                groups.save(&group).expect("replace member");
                let mut event = cccc_contracts::Event::new("actor.add", &group.group_id);
                event.data.insert("actor".into(), json!(group.actors[0]));
                cccc_core::ledger::append(&ledger, &event).expect("commit replacement");
            }
            "new_group" => {
                group.generation = "replacement-group".into();
                groups.save(&group).expect("replace group");
            }
            "deleted" => assert!(groups.delete(&group.group_id).expect("delete group")),
            "missing_event" => std::fs::write(&ledger, b"").expect("replace fixture ledger"),
            "unreadable" => {
                let path = ledger.parent().expect("group directory").join("group.yaml");
                std::fs::write(&path, "[invalid group document").expect("corrupt fixture");
                unreadable.push((case, id, input.clone(), "io_error", None));
            }
            "transient_missing" => {
                let dir = ledger.parent().expect("group directory");
                let tombstone = dir.with_file_name(format!(".{}.deleting-test", group.group_id));
                std::fs::rename(dir, tombstone).expect("simulate deletion before commit");
                unreadable.push((case, id, input.clone(), "io_error", None));
            }
            "removal_in_progress" => {
                group.actors.clear();
                groups.save(&group).expect("uncommitted removal");
                unreadable.push((
                    case,
                    id,
                    input.clone(),
                    "invalid_chet_source",
                    Some(original_group.clone()),
                ));
            }
            "replacement_in_progress" => {
                group.actors[0].generation = "replacement-member".into();
                groups.save(&group).expect("uncommitted replacement");
                unreadable.push((
                    case,
                    id,
                    input.clone(),
                    "invalid_chet_source",
                    Some(original_group.clone()),
                ));
            }
            "claimed_removed" => {
                let result = fixture
                    .client
                    .call(&chet_daemon_request(
                        "chet_history_claim_group_input",
                        json!({"by":"user","input_id":id}),
                    ))
                    .await
                    .expect("claim");
                assert_eq!(result.result["registration"], "inserted");
                group.actors.clear();
                groups.save(&group).expect("remove member after claim");
                claimed = Some(id);
            }
            _ => unreachable!(),
        }
        if ![
            "unreadable",
            "transient_missing",
            "removal_in_progress",
            "replacement_in_progress",
            "claimed_removed",
        ]
        .contains(&case)
        {
            invalid.push((case, id));
        }
    }

    crate::chet_group_input::spawn(fixture.state.clone());
    for (case, id) in invalid {
        let records =
            tokio::time::timeout(Duration::from_secs(2), fixture.wait_for(id, "not_started"))
                .await
                .unwrap_or_else(|_| panic!("{case} must be surfaced as not started"));
        let fact = records
            .iter()
            .find(|record| {
                record["kind"] == "not_started" && record["reason"] == "source_unavailable"
            })
            .unwrap_or_else(|| panic!("{case}: {records:?}"));
        assert!(
            !records.iter().any(|record| {
                ["group_dispatch", "receipt", "result"]
                    .contains(&record["kind"].as_str().unwrap_or(""))
            }),
            "{case} must never reach the model"
        );
        let retried = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_not_started",
                json!({"by":"user","id":fact["id"],
                "input_id":id,"reason":"source_unavailable"}),
            ))
            .await
            .expect("idempotent retry");
        assert_eq!(retried.result["registration"], "existing", "{case}");
    }
    // The owner cannot register a later feed event until it has finished the
    // initial pending reconciliation. This makes the negative assertions
    // below independent of HashMap iteration order and scheduler timing.
    let barrier = groups.create("reconcile barrier", "").expect("group");
    let sent = fixture
        .client
        .call(&chet_daemon_request(
            "send",
            json!({"group_id":barrier.group_id,"by":"user","to":["@chet"],
                "message_mode":"send","text":"barrier"}),
        ))
        .await
        .expect("barrier event");
    assert!(sent.ok, "{sent:?}");
    let barrier_id = sent.result["event"]["id"].as_str().expect("id");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let page = fixture
                .client
                .call(&chet_daemon_request(
                    "chet_history_list",
                    json!({"by":"user","after":"0","limit":100}),
                ))
                .await
                .expect("history");
            if page.result["records"]
                .as_array()
                .expect("records")
                .iter()
                .any(|record| {
                    record["kind"] == "group_input" && record["input"]["event_id"] == barrier_id
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("owner finished reconciliation");
    for (case, id, input, expected_error, rollback) in unreadable {
        let response = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_group_input",
                json!({"by":"user","input":input}),
            ))
            .await
            .expect("validation response");
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error").code,
            expected_error,
            "{case} is not confirmed source retirement"
        );
        let (_, detail) = fixture
            .request("GET", &format!("/api/v1/chet/inputs/{id}"), json!(null))
            .await;
        assert!(
            !detail["result"]["records"]
                .as_array()
                .expect("facts")
                .iter()
                .any(|record| record["kind"] == "not_started")
        );
        if let Some(original) = rollback {
            groups.save(&original).expect("roll back member mutation");
            let response = fixture
                .client
                .call(&chet_daemon_request(
                    "chet_history_group_input",
                    json!({"by":"user","input":input}),
                ))
                .await
                .expect("validation after rollback");
            assert!(response.ok, "{case}: {response:?}");
            assert_eq!(response.result["registration"], "existing");
            assert_eq!(response.result["id"], id.to_string());
        }
    }
    let id = claimed.expect("claimed input");
    let (_, detail) = fixture
        .request("GET", &format!("/api/v1/chet/inputs/{id}"), json!(null))
        .await;
    let facts = detail["result"]["records"].as_array().expect("facts");
    assert!(
        facts
            .iter()
            .any(|record| record["kind"] == "group_dispatch")
    );
    assert!(
        !facts.iter().any(|record| record["kind"] == "not_started"),
        "a claimed input remains unconfirmed"
    );
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_group_prompt_resolves_only_a_visible_reply_source() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_group_prompt_resolves_only_a_visible_reply_source",
    ) {
        return;
    }
    let fixture = ChetHttpFixture::new().await;
    let groups = cccc_core::GroupStore::new(fixture.home.clone()).expect("groups");
    let mut group = groups.create("source context fixture", "").expect("group");
    let mut worker = cccc_contracts::Actor::new("worker");
    worker.generation = "worker-generation".into();
    worker.runtime = cccc_contracts::ActorRuntime::WebModel;
    let mut other = cccc_contracts::Actor::new("other");
    other.runtime = cccc_contracts::ActorRuntime::WebModel;
    group.actors.extend([worker.clone(), other]);
    groups.save(&group).expect("actors");
    let mut registration = cccc_contracts::Event::new("actor.add", &group.group_id);
    registration.data.insert("actor".into(), json!(worker));
    cccc_core::ledger::append(
        &groups.ledger_path(&group.group_id).expect("ledger"),
        &registration,
    )
    .expect("actor registration");
    let token = "1".repeat(32);
    cccc_core::voice_notifications::register_origin(
        &fixture.home,
        &token,
        "fixture",
        "thread",
        cccc_contracts::ActorRuntime::Codex,
    )
    .expect("Chet origin");
    let client = &fixture.client;
    let send = |op: &'static str, args: Value| async move {
        client.call(&chet_daemon_request(op, args)).await
    };
    let handoff = send(
        "send",
        json!({"group_id":group.group_id,"by":"user",
        "to":["worker"],"message_mode":"send","text":"Old visible handoff",
        "_voice_origin":token}),
    )
    .await
    .expect("handoff");
    assert!(handoff.ok, "{handoff:?}");
    let handoff_id = handoff.result["event"]["id"].as_str().expect("id");
    for index in 0..31 {
        let sent = send(
            "send",
            json!({"group_id":group.group_id,"by":"user",
            "to":["worker"],"message_mode":"send","text":format!("Later context {index}")}),
        )
        .await
        .expect("context");
        assert!(sent.ok, "{sent:?}");
    }
    let visible_reply = send(
        "reply",
        json!({"group_id":group.group_id,"by":"worker",
        "reply_to":handoff_id,"text":"Finished that handoff"}),
    )
    .await
    .expect("reply");
    assert!(visible_reply.ok, "{visible_reply:?}");
    let private = send(
        "send",
        json!({"group_id":group.group_id,"by":"user","to":["other"],
        "message_mode":"send","text":"A private message to someone else"}),
    )
    .await
    .expect("private");
    assert!(private.ok, "{private:?}");
    let private_id = private.result["event"]["id"].as_str().expect("private id");
    let hidden_reply = send(
        "send",
        json!({"group_id":group.group_id,"by":"worker",
        "to":["@chet"],"message_mode":"send","reply_to":private_id,"text":"Question"}),
    )
    .await
    .expect("hidden reply");
    assert!(hidden_reply.ok, "{hidden_reply:?}");

    let mut registered = Vec::new();
    for (response, parent) in [(&visible_reply, handoff_id), (&hidden_reply, private_id)] {
        let input = cccc_contracts::chet::GroupInput {
            group_id: group.group_id.clone(),
            group_generation: cccc_core::connect_groups::generation(&group),
            event_id: response.result["event"]["id"].as_str().expect("id").into(),
            sender: cccc_contracts::chet::GroupInputSender::Actor {
                actor_id: "worker".into(),
                actor_generation: "worker-generation".into(),
            },
            reply_to: Some(parent.into()),
        };
        let result = send(
            "chet_history_group_input",
            json!({"by":"user","input":input}),
        )
        .await
        .expect("register");
        assert!(result.ok, "{result:?}");
        registered
            .push(uuid::Uuid::parse_str(result.result["id"].as_str().expect("id")).expect("UUID"));
    }
    crate::chet_group_input::spawn(fixture.state.clone());
    for id in registered {
        fixture.wait_for(id, "result").await;
    }
    let requests = cccc_core::codex_voice_settings::workdir(&fixture.home)
        .expect("workdir")
        .join("fixture_requests.jsonl");
    let prompts: Vec<Value> = std::fs::read_to_string(requests)
        .expect("fixture requests")
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|request| request["method"] == "session/prompt")
        .filter_map(|request| {
            request["params"]["prompt"][0]["text"]
                .as_str()
                .and_then(|text| text.lines().last())
                .and_then(|line| serde_json::from_str::<Value>(line).ok())
        })
        .collect();
    let visible = prompts
        .iter()
        .find(|body| body["event_id"] == visible_reply.result["event"]["id"])
        .expect("visible reply prompt");
    assert_eq!(visible["replied_message"]["status"], "available");
    assert_eq!(
        visible["replied_message"]["event"]["data"]["text"],
        "Old visible handoff"
    );
    let hidden = prompts
        .iter()
        .find(|body| body["event_id"] == hidden_reply.result["event"]["id"])
        .expect("hidden reply prompt");
    assert_eq!(hidden["replied_message"]["status"], "unavailable");
    assert!(
        !hidden
            .to_string()
            .contains("A private message to someone else")
    );
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_group_result_reuses_voice_output_without_a_second_model_turn() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_group_result_reuses_voice_output_without_a_second_model_turn",
    ) {
        return;
    }
    use cccc_core::{voice_notifications as voice, voice_recording_lease as lease};
    for (already_viewed, live_call) in [(false, false), (true, false), (false, true)] {
        let fixture = ChetHttpFixture::new().await;
        let groups = cccc_core::GroupStore::new(fixture.home.clone()).expect("groups");
        let mut group = groups.create("Voice handoff fixture", "").expect("group");
        let mut worker = cccc_contracts::Actor::new("worker");
        worker.generation = "worker-generation".into();
        worker.runtime = cccc_contracts::ActorRuntime::WebModel;
        group.actors.push(worker.clone());
        groups.save(&group).expect("save");
        let mut added = cccc_contracts::Event::new("actor.add", &group.group_id);
        added.data.insert("actor".into(), json!(worker));
        cccc_core::ledger::append(&groups.ledger_path(&group.group_id).expect("path"), &added)
            .expect("registration");
        let session = if live_call {
            fixture
                .state
                .codex_voice
                .prepare_chet_for_group_input(&fixture.home)
                .await
                .expect("fake Analyst");
            let runtime = fixture
                .state
                .codex_voice
                .state
                .lock()
                .await
                .analyst
                .clone()
                .expect("Analyst");
            Some(
                local_assistant_call(&fixture.home, &fixture.state.codex_voice, &runtime, true)
                    .await,
            )
        } else {
            None
        };
        let token = "6".repeat(32);
        voice::register_origin(
            &fixture.home,
            &token,
            "fixture",
            "thread",
            cccc_contracts::ActorRuntime::Codex,
        )
        .expect("origin");
        let acquired = if live_call {
            None
        } else {
            Some(
                lease::update(
                    &fixture.home,
                    "",
                    "",
                    &json!({"action":"acquire",
                "owner_id":"codex-voice:fixture","capture_mode":"codex_voice",
                "dispatch_target":"codex_voice","by":"user"}),
                )
                .expect("lease"),
            )
        };
        let parent = fixture
            .client
            .call(&chet_daemon_request(
                "send",
                json!({"by":"user",
            "group_id":group.group_id,"to":["worker"],"message_mode":"send",
            "text":"Voice handoff","_voice_origin":token}),
            ))
            .await
            .expect("parent");
        assert!(parent.ok, "{parent:?}");
        if let Some(acquired) = acquired {
            assert!(
                lease::release(
                    &fixture.home,
                    "",
                    "codex-voice:fixture",
                    acquired["lease_id"].as_str().expect("lease id")
                )
                .expect("release")
            );
        }
        if let Some(session) = &session {
            session.start_notifications(
                fixture.home.clone(),
                fixture.state.ledger_events.clone(),
                crate::auth::Principal {
                    user_id: "local".into(),
                    allowed_groups: Vec::new(),
                    is_admin: true,
                    raw_token: String::new(),
                },
            );
        }
        let reply = fixture
            .client
            .call(&chet_daemon_request(
                "reply",
                json!({"by":"worker",
            "group_id":group.group_id,"reply_to":parent.result["event"]["id"],
            "text":"Actor reply after call"}),
            ))
            .await
            .expect("reply");
        assert!(reply.ok, "{reply:?}");
        let source = cccc_contracts::voice_notifications::VoiceMessageRef {
            group_id: group.group_id.clone(),
            event_id: reply.result["event"]["id"].as_str().expect("id").into(),
        };
        if already_viewed {
            voice::mark_viewed(&fixture.home, std::slice::from_ref(&source)).expect("viewed");
        }
        voice::scan(&fixture.home).expect("Voice scan before Group owner");
        assert!(
            voice::reserve(&fixture.home, &source, "other-owner")
                .expect("reserve")
                .is_none()
        );
        if live_call {
            // Give the old consumer a polling interval to encounter the
            // candidate before the Group owner submits it.
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let candidate = voice::snapshot(&fixture.home)
                .expect("state")
                .messages
                .into_iter()
                .find(|item| item.source == source)
                .expect("candidate");
            assert!(
                candidate.handoff.is_none(),
                "Voice must leave Group input to its owner"
            );
        }
        let input = cccc_contracts::chet::GroupInput {
            group_id: group.group_id.clone(),
            group_generation: cccc_core::connect_groups::generation(&group),
            event_id: source.event_id.clone(),
            sender: cccc_contracts::chet::GroupInputSender::Actor {
                actor_id: "worker".into(),
                actor_generation: "worker-generation".into(),
            },
            reply_to: parent.result["event"]["id"].as_str().map(str::to_owned),
        };
        let registered = fixture
            .client
            .call(&chet_daemon_request(
                "chet_history_group_input",
                json!({"by":"user","input":input}),
            ))
            .await
            .expect("register");
        assert!(registered.ok, "{registered:?}");
        let id =
            uuid::Uuid::parse_str(registered.result["id"].as_str().expect("id")).expect("UUID");
        crate::chet_group_input::spawn(fixture.state.clone());
        fixture.wait_for(id, "result").await;
        let result = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(result) = voice::snapshot(&fixture.home)
                    .expect("Voice state")
                    .results
                    .into_iter()
                    .next()
                {
                    break result;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Voice result must be retained");
        assert_eq!(result.sources, vec![source.clone()]);
        let reserved = voice::reserve_output(&fixture.home, &result.id, "next-call")
            .expect("reserve output")
            .expect("result");
        let output =
            voice::prepare_output(&fixture.home, &reserved.id, "next-call").expect("prepare");
        assert_eq!(
            output.is_none(),
            already_viewed,
            "the original viewed policy remains in effect"
        );
        let requests = cccc_core::codex_voice_settings::workdir(&fixture.home)
            .expect("workdir")
            .join("fixture_requests.jsonl");
        let count = std::fs::read_to_string(requests)
            .expect("fixture requests")
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|request| request["method"] == "session/prompt")
            .filter(|request| {
                request["params"]["prompt"][0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(&source.event_id))
            })
            .count();
        assert_eq!(count, 1, "the fixture observed one model submission");
        let _ = fixture.state.shutdown.send(());
        fixture.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_voice_binding_failure_stops_the_current_notification_consumer() {
    if isolated_child(
        "codex_voice::acp_regression_tests::a_group_voice_binding_failure_stops_the_current_notification_consumer",
    ) {
        return;
    }
    use cccc_contracts::voice_notifications::NotificationScope;
    use cccc_core::voice_notifications as voice;

    let fixture = ChetHttpFixture::new().await;
    fixture
        .state
        .codex_voice
        .prepare_chet_for_group_input(&fixture.home)
        .await
        .expect("fake Analyst");
    let runtime = fixture
        .state
        .codex_voice
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    let session =
        local_assistant_call(&fixture.home, &fixture.state.codex_voice, &runtime, true).await;
    let groups = cccc_core::GroupStore::new(fixture.home.clone()).expect("groups");
    let group = groups.create("Notification fixture", "").expect("group");
    let mut preferences = voice::preferences(&fixture.home).expect("preferences");
    preferences
        .groups
        .insert(group.group_id.clone(), NotificationScope::ToUser);
    voice::save_preferences(&fixture.home, preferences).expect("subscribe");
    let mut other = cccc_contracts::Event::new("chat.message", &group.group_id);
    other.by = "worker".into();
    other.data = json!({"text":"Ordinary notification", "to":["user"]})
        .as_object()
        .expect("event")
        .clone();
    cccc_core::ledger::append(&groups.ledger_path(&group.group_id).expect("path"), &other)
        .expect("append");
    voice::scan(&fixture.home).expect("ordinary candidate");
    let state_path = fixture
        .home
        .root()
        .join("state/codex_voice/notifications.json");
    let saved = std::fs::read(&state_path).expect("fixture state");
    std::fs::write(&state_path, "{").expect("inject binding failure");
    let input = cccc_contracts::chet::GroupInput {
        group_id: group.group_id.clone(),
        group_generation: cccc_core::connect_groups::generation(&group),
        event_id: "synthetic-source".into(),
        sender: cccc_contracts::chet::GroupInputSender::Actor {
            actor_id: "worker".into(),
            actor_generation: "generation".into(),
        },
        reply_to: Some("synthetic-parent".into()),
    };
    let request = cccc_core::chet_history::TextRequest {
        text: "fixture input".into(),
        context: None,
    };
    let prepared = fixture
        .state
        .codex_voice
        .prepare_chet_for_group_input(&fixture.home)
        .await
        .expect("prepare fixture Chet")
        .expect("Chet can receive Group work");
    fixture
        .state
        .codex_voice
        .submit_chet_group_input(
            prepared,
            &fixture.home,
            uuid::Uuid::new_v4(),
            &request,
            (
                &input,
                &GroupWaitDeadline::new(tokio::time::Instant::now() + Duration::from_secs(600)),
            ),
        )
        .await
        .expect("Group input is still admitted");
    assert!(
        *session.notification_paused.borrow(),
        "binding failure is visible"
    );
    std::fs::write(&state_path, saved).expect("restore fixture state");
    session.start_notifications(
        fixture.home.clone(),
        fixture.state.ledger_events.clone(),
        crate::auth::Principal {
            user_id: "local".into(),
            allowed_groups: Vec::new(),
            is_admin: true,
            raw_token: String::new(),
        },
    );
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let candidate = voice::snapshot(&fixture.home)
        .expect("snapshot")
        .messages
        .into_iter()
        .find(|item| item.source.event_id == other.id)
        .expect("ordinary notification retained");
    assert!(
        candidate.handoff.is_none(),
        "a paused call must not consume later candidates"
    );
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_history_write_does_not_hold_up_voice_analyst_events() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_history_write_does_not_hold_up_voice_analyst_events",
    ) {
        return;
    }
    let (_temp, home, sessions, _, _) = fixture().await;
    let socket_path = home.daemon_dir().join("chet-test.sock");
    let listener = tokio::net::UnixListener::bind(&socket_path).expect("fake daemon socket");
    let address = json!({"v":1,"transport":"unix","path":socket_path,
        "host":"","port":0,"pid":std::process::id(),"version":"test","ts":"test"});
    std::fs::write(
        home.daemon_dir().join("ccccd.addr.json"),
        address.to_string(),
    )
    .expect("fake daemon address");
    let (accepted, wait_accepted) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (_stream, _) = listener.accept().await.expect("history writer connects");
        let _ = accepted.send(());
        std::future::pending::<()>().await;
    });
    let id = uuid::Uuid::new_v4();
    let request = cccc_core::chet_history::TextRequest {
        text: "nonblocking history fixture".into(),
        context: None,
    };
    sessions
        .submit_chet_input(&home, id, &request, sessions.chet_epoch())
        .await
        .expect("submit");
    tokio::time::timeout(Duration::from_secs(2), wait_accepted)
        .await
        .expect("history writer reached daemon")
        .expect("accept event");
    let analyst = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    tokio::time::timeout(Duration::from_secs(2), async {
        while !analyst
            .info()
            .last_result
            .contains("nonblocking history fixture")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("Voice projection must not wait for stalled history IPC");
    let status = sessions.chet_status().await;
    assert!(
        status["working"]
            .as_array()
            .expect("working IDs")
            .contains(&json!(id)),
        "a completed turn remains visible while its history write is blocked: {status}"
    );
    server.abort();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let status = sessions.chet_status().await;
            if status["history_write_failed"] == true
                && !status["working"]
                    .as_array()
                    .expect("working IDs")
                    .contains(&json!(id))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("failed write must be visible before the input leaves working");
    sessions.shutdown().await.expect("stop fixture Analyst");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_voice_socket_records_observed_transcript_with_acknowledgement() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_voice_socket_records_observed_transcript_with_acknowledgement",
    ) {
        return;
    }
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

    let fixture = ChetHttpFixture::new().await;
    let runtime = Arc::new(
        persistence::launch_analyst(&fixture.home)
            .await
            .expect("fake Analyst"),
    );
    runtime.start_monitor(
        fixture.home.clone(),
        Arc::clone(&fixture.state.codex_voice.chet_history_write_failed),
    );
    persistence::persist_analyst(&fixture.home, &runtime, false).expect("persist fixture owner");
    fixture.state.codex_voice.state.lock().await.analyst = Some(Arc::clone(&runtime));
    let session =
        local_assistant_call(&fixture.home, &fixture.state.codex_voice, &runtime, false).await;
    let generation = session.call.generation().to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Web listener");
    let address = listener.local_addr().expect("address");
    let web_router = fixture.router.clone();
    let web = tokio::spawn(async move {
        axum::serve(listener, web_router).await.expect("serve");
    });
    let mut request = format!("ws://{address}/api/v1/codex_voice/calls/{generation}/events")
        .into_client_request()
        .expect("socket request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", fixture.token).parse().expect("header"),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("Voice socket");
    let id = uuid::Uuid::new_v4();
    let message = json!({"type":"transcript","id":id,"turn_id":"local-1","seq":1,
        "role":"user","text":"an observed transcript","final_update":true,"complete":true});
    for (value, expected) in [
        (message.clone(), "saved"),
        (message.clone(), "saved"),
        (
            json!({"type":"transcript","id":id,"turn_id":"local-1","seq":1,
                 "role":"user","text":"different","final_update":true,"complete":true}),
            "not_saved",
        ),
    ] {
        socket
            .send(Message::Text(value.to_string().into()))
            .await
            .expect("send transcript");
        let receipt = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let Message::Text(text) = socket.next().await.expect("frame").expect("socket")
                else {
                    continue;
                };
                let value: Value = serde_json::from_str(&text).expect("JSON");
                if value["type"] == "transcript_receipt" && value["id"] == id.to_string() {
                    break value;
                }
            }
        })
        .await
        .expect("receipt");
        assert_eq!(receipt["result"], expected);
    }
    let (_, history) = fixture
        .request("GET", "/api/v1/chet/history", json!(null))
        .await;
    let records = history["result"]["records"].as_array().expect("records");
    assert_eq!(
        records
            .iter()
            .filter(|record| record["kind"] == "transcript")
            .count(),
        1
    );
    assert!(
        records
            .iter()
            .any(|record| record["transcript"]["call_id"] == generation
                && record["transcript"]["text"] == "an observed transcript"
                && record["transcript"]["complete"] == true)
    );
    let delegation = json!({"type":"provider_event","event":{"type":"delegation.created","item":{
        "type":"delegation","target":"client","id":"voice-fixture-request",
        "content":[{"type":"input_text","text":"inspect the spoken request"}]}}});
    socket
        .send(Message::Text(delegation.to_string().into()))
        .await
        .expect("send fake Voice delegation");
    let mut last_facts = Vec::new();
    let facts = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (_, history) = fixture
                .request("GET", "/api/v1/chet/history", json!(null))
                .await;
            let records = history["result"]["records"]
                .as_array()
                .cloned()
                .expect("records");
            last_facts = records
                .iter()
                .map(|record| {
                    json!({"kind":record["kind"],"id":record["id"],
                "input_id":record["input_id"],"input_ids":record["input_ids"]})
                })
                .collect();
            let observed = records
                .iter()
                .find(|record| record["kind"] == "voice_delegation");
            if let Some(observed) = observed {
                let id = &observed["id"];
                let receipt = records
                    .iter()
                    .any(|record| record["kind"] == "receipt" && &record["input_id"] == id);
                let result = records.iter().any(|record| {
                    record["kind"] == "result"
                        && record["input_ids"]
                            .as_array()
                            .is_some_and(|ids| ids.contains(id))
                });
                if receipt && result {
                    break records;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let facts = match facts {
        Ok(facts) => facts,
        Err(_) => {
            let mut messages = Vec::new();
            while let Ok(Some(Ok(Message::Text(text)))) =
                tokio::time::timeout(Duration::from_millis(50), socket.next()).await
            {
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    messages.push(json!({"type":value["type"],"code":value["code"]}));
                }
            }
            let info = runtime.info();
            panic!(
                "Voice facts did not converge: {last_facts:?}; socket={messages:?}; phase={} warning={}",
                info.phase, info.warning
            );
        }
    };
    assert!(
        facts
            .iter()
            .any(|record| record["kind"] == "voice_delegation"
                && record["delegation"]["call_id"] == generation
                && record["delegation"]["text"] == "inspect the spoken request")
    );
    assert!(facts.iter().any(|record| {
        record["kind"] == "result"
            && record["outcome"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("inspect the spoken request"))
    }));
    let hold = json!({"type":"provider_event","event":{"type":"delegation.created","item":{
        "type":"delegation","target":"client","id":"voice-fixture-held",
        "content":[{"type":"input_text","text":"HOLD voice status fixture"}]}}});
    socket
        .send(Message::Text(hold.to_string().into()))
        .await
        .expect("send held Voice task");
    let (held_id, analyst_generation) = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (_, history) = fixture
                .request("GET", "/api/v1/chet/history", json!(null))
                .await;
            let records = history["result"]["records"].as_array().expect("records");
            let observed = records.iter().find(|record| {
                record["kind"] == "voice_delegation"
                    && record["delegation"]["delegation_id"] == "voice-fixture-held"
            });
            if let Some(observed) = observed {
                let id = &observed["id"];
                let has_receipt = records
                    .iter()
                    .any(|record| record["kind"] == "receipt" && &record["input_id"] == id);
                let (_, status) = fixture
                    .request("GET", "/api/v1/chet/status", json!(null))
                    .await;
                if has_receipt
                    && status["result"]["working"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(id))
                {
                    break (
                        id.as_str().expect("voice id").to_owned(),
                        status["result"]["generation"]
                            .as_str()
                            .expect("Analyst generation")
                            .to_owned(),
                    );
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("held Voice task is visible as working");
    assert_eq!(
        fixture
            .request(
                "POST",
                &format!("/api/v1/codex_voice/analysts/{analyst_generation}/cancel"),
                json!(null)
            )
            .await
            .0,
        axum::http::StatusCode::OK
    );
    let held_facts = fixture
        .wait_for(uuid::Uuid::parse_str(&held_id).expect("voice id"), "result")
        .await;
    assert!(
        held_facts
            .iter()
            .any(|record| record["kind"] == "result" && record["outcome"]["status"] == "cancelled")
    );
    socket.close(None).await.expect("close socket");
    tokio::time::timeout(Duration::from_secs(5), async {
        while fixture
            .state
            .codex_voice
            .state
            .lock()
            .await
            .active
            .is_some()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("assistant call closed");

    let context = cccc_contracts::codex_voice::VoiceApplicationContext::new_with_mode(
        "persona-fixture".into(),
        "local only".into(),
        cccc_contracts::codex_voice::VoiceCallMode::Persona,
    )
    .expect("persona context");
    let call = Arc::new(
        CodexVoiceCall::start(&fixture.home, None, Some(context))
            .await
            .expect("persona lease"),
    );
    let persona_generation = call.generation().to_owned();
    fixture.state.codex_voice.state.lock().await.active = Some(Arc::new(ActiveSession {
        provider_connection: None,
        verbosity: Default::default(),
        notification_paused: tokio::sync::watch::channel(false).0,
        call,
        analyst: Default::default(),
        client_session_id: "persona".into(),
        offer_digest: [0; 32],
        answer_sdp: String::new(),
        voice: "cove".into(),
        connection_state: AtomicU8::new(CONNECTION_UNATTACHED),
        realtime: None,
    }));
    let mut request =
        format!("ws://{address}/api/v1/codex_voice/calls/{persona_generation}/events")
            .into_client_request()
            .expect("persona request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", fixture.token).parse().expect("header"),
    );
    let (mut persona, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("persona socket");
    let persona_id = uuid::Uuid::new_v4();
    let persona_text = json!({"type":"transcript","id":persona_id,"turn_id":"persona-1","seq":1,
        "role":"user","text":"persona stays separate","final_update":true,"complete":true});
    persona
        .send(Message::Text(persona_text.to_string().into()))
        .await
        .expect("persona transcript");
    let receipt = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let Message::Text(text) = persona.next().await.expect("frame").expect("socket") else {
                continue;
            };
            let value: Value = serde_json::from_str(&text).expect("JSON");
            if value["type"] == "transcript_receipt" && value["id"] == persona_id.to_string() {
                break value;
            }
        }
    })
    .await
    .expect("persona receipt");
    assert_eq!(receipt["result"], "not_saved");
    let (_, history) = fixture
        .request("GET", "/api/v1/chet/history", json!(null))
        .await;
    assert!(
        !history["result"]["records"]
            .as_array()
            .expect("records")
            .iter()
            .any(|r| r["id"] == persona_id.to_string())
    );
    persona.close(None).await.expect("close persona");
    web.abort();
    fixture.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn text_preparation_starts_without_realtime_and_voice_reuses_its_owner() {
    if isolated_child(
        "codex_voice::acp_regression_tests::text_preparation_starts_without_realtime_and_voice_reuses_its_owner",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let (temp, home, sessions, _, _) = cold_fixture_with_source(source);
    let state = Arc::clone(&sessions.state).lock_owned().await;
    let (state, analyst) = sessions
        .prepare_analyst_locked(&home, state, AnalystStart::Automatic)
        .await
        .expect("prepare text Analyst without Realtime credentials");
    assert!(
        state.active.is_none(),
        "text preparation must not open a call"
    );
    assert!(
        state
            .analyst
            .as_ref()
            .is_some_and(|owner| Arc::ptr_eq(owner, &analyst)),
        "the manager must retain the text Analyst"
    );
    drop(state);

    // A missing local credential stops the synthetic call after owner selection;
    // no provider is contacted. The owner chosen for Voice must be the one
    // created for text, even when opening the recording/call fails afterwards.
    let config = RealtimeCallConfig {
        provider: cccc_contracts::codex_voice::VoiceProvider::Codex,
        grok_executable: None,
        auth_path: temp.path().join("missing-auth.json"),
        base_url: "http://127.0.0.1:1".into(),
        voice: "cove".into(),
        preferences: Default::default(),
        application_context: None,
    };
    let error = match sessions
        .start_with_realtime(&home, "text-first", "offer", config)
        .await
    {
        Ok(_) => panic!("the fixture deliberately has no Realtime credentials"),
        Err(error) => error,
    };
    assert!(
        matches!(
            error.downcast_ref::<super::start_error::StartStage>(),
            Some(super::start_error::StartStage::Realtime)
        ),
        "Voice must pass Analyst selection before the fixture fails: {error:#}"
    );
    let state = sessions.state.lock().await;
    assert!(state.active.is_none());
    assert!(
        state
            .analyst
            .as_ref()
            .is_some_and(|owner| Arc::ptr_eq(owner, &analyst)),
        "a later Voice start must reuse the text Analyst"
    );
    drop(state);
    sessions.shutdown().await.expect("stop fixture owner");
}

#[tokio::test(flavor = "current_thread")]
async fn text_input_reaches_the_cold_analyst_without_opening_voice() {
    if isolated_child(
        "codex_voice::acp_regression_tests::text_input_reaches_the_cold_analyst_without_opening_voice",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let (_temp, home, sessions, _, _) = cold_fixture_with_source(source);
    let id = uuid::Uuid::new_v4();
    let request = cccc_core::chet_history::TextRequest {
        text: "inspect the fixture".into(),
        context: None,
    };
    sessions
        .submit_chet_input(&home, id, &request, sessions.chet_epoch())
        .await
        .expect("submit text to isolated Analyst");
    let requests = cccc_core::codex_voice_settings::workdir(&home)
        .expect("workdir")
        .join("fixture_requests.jsonl");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let found = std::fs::read_to_string(&requests)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|message| {
                    message["method"] == "session/prompt"
                        && message["params"]["prompt"][0]["text"]
                            .as_str()
                            .is_some_and(|text| text.contains("inspect the fixture"))
                });
            if found {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the fake Runtime received the input");
    assert!(sessions.state.lock().await.active.is_none());
    sessions.shutdown().await.expect("stop fixture owner");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_input_records_runtime_receipt_and_result_through_daemon() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_input_records_runtime_receipt_and_result_through_daemon",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let (_temp, home, sessions, _, _) = cold_fixture_with_source(source);
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    let client = cccc_client::DaemonClient::new(home.clone()).with_timeout(Duration::from_secs(2));
    let request = |op: &str, args: Value| cccc_contracts::DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().expect("fixture object").clone(),
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        while !client
            .call(&request("ping", json!({})))
            .await
            .is_ok_and(|reply| reply.ok)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("fixture daemon ready");
    let id = uuid::Uuid::new_v4();
    let input = cccc_core::chet_history::TextRequest {
        text: "inspect the fixture".into(),
        context: None,
    };
    let register = request(
        "chet_history_register",
        json!({"by":"user","id":id,"request":input}),
    );
    let registered = client.call(&register).await.expect("register");
    assert_eq!(registered.result["registration"], "inserted");
    sessions
        .submit_chet_input(&home, id, &input, sessions.chet_epoch())
        .await
        .expect("submit");
    let records = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let reply = client
                .call(&request("chet_history_find", json!({"by":"user","id":id})))
                .await
                .expect("history");
            let records = reply.result["records"].as_array().expect("records").clone();
            if records.iter().any(|record| record["kind"] == "result") {
                break records;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("recorded result");
    assert_eq!(
        records
            .iter()
            .filter(|record| record["kind"] == "input")
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|record| record["kind"] == "receipt")
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|record| record["kind"] == "result")
            .count(),
        1
    );
    assert!(records.iter().any(|record| {
        record["kind"] == "result"
            && record["outcome"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("inspect the fixture"))
    }));
    assert_eq!(
        client.call(&register).await.expect("retry").result["registration"],
        "existing"
    );
    assert!(sessions.state.lock().await.active.is_none());
    sessions.shutdown().await.expect("stop Analyst");
    client
        .call(&request("shutdown", json!({})))
        .await
        .expect("stop fixture daemon");
    tokio::time::timeout(Duration::from_secs(10), daemon)
        .await
        .expect("daemon stopped")
        .expect("daemon task")
        .expect("daemon");
}

#[tokio::test(flavor = "current_thread")]
async fn reset_replacement_failures_report_pending_and_keep_owners_recoverable() {
    if isolated_child(
        "codex_voice::acp_regression_tests::reset_replacement_failures_report_pending_and_keep_owners_recoverable",
    ) {
        return;
    }
    for fail_persistence in [false, true] {
        let (temp, home, sessions, _, _) = fixture().await;
        let sessions = Arc::new(sessions);
        let old = sessions
            .state
            .lock()
            .await
            .analyst
            .clone()
            .expect("old owner");
        let generation = old.analyst.generation().to_owned();
        let state_path = home.daemon_dir().join(persistence::TEST_ANALYST_STATE_FILE);
        if fail_persistence {
            std::fs::remove_file(&state_path).expect("remove fixture receipt");
            std::fs::create_dir(&state_path).expect("block fixture receipt write");
        } else {
            // The launcher runs but its outcome is unconfirmed. A known missing
            // executable is rejected earlier and does not require cleanup.
            std::fs::write(temp.path().join("devin"), "#!/bin/sh\nexit 1\n")
                .expect("failing launcher");
        }
        let result = sessions.reset_analyst(&home, &generation).await;
        let pending = match result {
            Err(error) => {
                error.downcast_ref::<super::restart::VoiceGateError>()
                    == Some(&super::restart::VoiceGateError::ResetRecoveryPending)
            }
            Ok(_) => false,
        };
        if fail_persistence {
            let retained = sessions
                .state
                .lock()
                .await
                .analyst
                .clone()
                .expect("new owner retained");
            assert_ne!(retained.analyst.generation(), generation);
            std::fs::remove_dir(&state_path).expect("restore fixture receipt path");
        }
        sessions
            .recover_before_start()
            .await
            .expect("cleanup retry");
        assert!(sessions.state.lock().await.analyst.is_none());
        assert!(pending, "post-admission reset failure must report pending");
        if fail_persistence {
            // Cleanup must finish before a later launch is allowed to own a new process.
            let next = persistence::launch_fresh_analyst(&home, String::new())
                .await
                .expect("new owner after recovery");
            next.analyst.shutdown().await.expect("stop new owner");
        }
    }
}

#[tokio::test]
async fn missing_program_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::missing_program_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    let (temp, home, sessions, _, _) = fixture().await;
    let sessions = Arc::new(sessions);
    let generation = sessions
        .state
        .lock()
        .await
        .analyst
        .as_ref()
        .expect("Analyst")
        .analyst
        .generation()
        .to_owned();
    let file = home.daemon_dir().join(persistence::TEST_ANALYST_STATE_FILE);
    let original = std::fs::read(&file).expect("receipt");
    std::fs::remove_file(temp.path().join("devin")).expect("remove fixture");
    let error = sessions
        .reset_analyst(&home, &generation)
        .await
        .expect_err("rejected");
    assert_eq!(
        super::start_error::replacement_api_error(&error)
            .expect("problem")
            .code(),
        "command_not_found"
    );
    sessions.ensure_open().expect("no uncertain replacement");
    assert!(sessions.state.lock().await.analyst.is_none());
    assert_eq!(std::fs::read(file).expect("receipt remains"), original);
}

#[tokio::test(flavor = "current_thread")]
async fn qoder_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::qoder_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(ActorRuntime::Qoder, "qoder", "qoder_login_required")
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn vibe_credential_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::vibe_credential_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(
        ActorRuntime::Vibe,
        "vibe-acp",
        "vibe_credentials_required",
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn copilot_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::copilot_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(
        ActorRuntime::Copilot,
        "copilot",
        "copilot_login_required",
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn kimi_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::kimi_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(ActorRuntime::Kimi, "kimi", "kimi_login_required")
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn kiro_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::kiro_login_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(
        ActorRuntime::Kiro,
        "kiro-cli",
        "kiro_login_required",
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn droid_authentication_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::droid_authentication_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(ActorRuntime::Droid, "droid", "droid_login_required")
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn auggie_authentication_refusal_during_reset_keeps_the_receipt_and_reopens_admission() {
    if isolated_child(
        "codex_voice::acp_regression_tests::auggie_authentication_refusal_during_reset_keeps_the_receipt_and_reopens_admission",
    ) {
        return;
    }
    check_authentication_refusal_during_reset(
        ActorRuntime::Auggie,
        "auggie",
        "auggie_login_required",
    )
    .await;
}

/// Makes the ACP fixture refuse session setup as its signed-out CLI does.
const NEEDS_LOGIN: &str = "v3_needs_login";

async fn check_authentication_refusal_during_reset(
    runtime: ActorRuntime,
    executable: &str,
    expected_code: &str,
) {
    let source =
        include_str!("../../../cccc-daemon/src/ops/codex_voice_analyst/native_acp/v3_fixture.py");
    let (temp, home, sessions, mut settings, _) = cold_fixture_with_source(source);
    let program = temp.path().join(executable);
    std::fs::rename(&settings.command[0], &program).expect("ACP fixture executable");
    settings.runtime = runtime;
    settings.runtime_mode = RuntimeMode::Acp;
    settings.command = vec![program.to_string_lossy().into_owned()];
    cccc_core::codex_voice_settings::save(&home, &settings).expect("ACP settings");

    let sessions = Arc::new(sessions);
    sessions
        .prepare_chet_for_group_input(&home)
        .await
        .expect("initial ACP session");
    let previous = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("old owner");
    let generation = previous.analyst.generation().to_owned();
    let previous_thread = previous.analyst.thread_id().to_owned();
    previous
        .analyst
        .submit_input("materialize", "saved ACP fixture turn")
        .await
        .expect("fixture input");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !previous
            .info()
            .last_result
            .contains("saved ACP fixture turn")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture turn completed");
    persistence::persist_analyst(&home, &previous, true).expect("materialized fixture receipt");
    let state_path = home.daemon_dir().join(persistence::TEST_ANALYST_STATE_FILE);
    let saved = std::fs::read(&state_path).expect("saved ACP receipt");
    let login = previous.workdir.join(NEEDS_LOGIN);
    std::fs::write(&login, "").expect("require credentials for the next start");

    let failure = sessions
        .reset_analyst(&home, &generation)
        .await
        .expect_err("reset reaches the provider's credential gate");
    assert_eq!(
        start_error::authentication_refused(&failure).map(|reason| reason.code()),
        Some(expected_code)
    );
    assert_eq!(std::fs::read(&state_path).expect("retained receipt"), saved);
    assert!(sessions.state.lock().await.analyst.is_none());
    assert_eq!(
        sessions.restart_phase.load(Ordering::Acquire),
        restart::OPEN
    );

    std::fs::remove_file(login).expect("allow sign-in in the fixture");
    sessions
        .prepare_chet_for_group_input(&home)
        .await
        .expect("next start can run without owner recovery");
    let resumed = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("resumed ACP session");
    assert_eq!(resumed.analyst.thread_id(), previous_thread);
    assert_ne!(resumed.analyst.generation(), generation);
    sessions.shutdown().await.expect("stop resumed owner");
}

#[tokio::test(flavor = "current_thread")]
async fn vibe_settings_and_rollback_refusals_keep_the_original_receipt_and_error() {
    if isolated_child(
        "codex_voice::acp_regression_tests::vibe_settings_and_rollback_refusals_keep_the_original_receipt_and_error",
    ) {
        return;
    }
    let source =
        include_str!("../../../cccc-daemon/src/ops/codex_voice_analyst/native_acp/v3_fixture.py");
    let (temp, home, sessions, mut settings, _) = cold_fixture_with_source(source);
    let program = temp.path().join("vibe-acp");
    std::fs::rename(&settings.command[0], &program).expect("Vibe fixture executable");
    settings.runtime = ActorRuntime::Vibe;
    settings.runtime_mode = RuntimeMode::Acp;
    settings.command = vec![program.to_string_lossy().into_owned()];
    cccc_core::codex_voice_settings::save(&home, &settings).expect("Vibe settings");
    sessions
        .prepare_chet_for_group_input(&home)
        .await
        .expect("started Vibe");
    let previous = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("warm Chet");
    previous
        .analyst
        .submit_input("materialize", "make Vibe fixture materialized")
        .await
        .expect("fixture turn");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !previous
            .info()
            .last_result
            .contains("make Vibe fixture materialized")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture finished");
    persistence::persist_analyst(&home, &previous, true).expect("persist old owner");
    let path = home.daemon_dir().join(persistence::TEST_ANALYST_STATE_FILE);
    let before = std::fs::read(&path).expect("prior receipt");
    std::fs::write(previous.workdir.join(NEEDS_LOGIN), "").expect("require credentials");
    let failure = sessions
        .apply_analyst_settings(
            &home,
            settings,
            BTreeMap::from([(
                "VIBE_HOME".into(),
                temp.path()
                    .join("other-profile")
                    .to_string_lossy()
                    .into_owned(),
            )]),
            Vec::new(),
            false,
            false,
        )
        .await
        .err()
        .expect("both replacement and restore need credentials");
    assert_eq!(
        start_error::authentication_refused(&failure).map(|reason| reason.code()),
        Some("vibe_credentials_required")
    );
    assert!(
        failure
            .downcast_ref::<start_error::PreviousRuntimeStopped>()
            .is_some()
    );
    assert_eq!(std::fs::read(&path).expect("retained receipt"), before);
    assert!(sessions.state.lock().await.analyst.is_none());
    assert!(
        !cccc_core::codex_voice_settings::private_environment(&home)
            .expect("previous environment")
            .contains_key("VIBE_HOME")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn slow_analyst_cleanup_does_not_block_a_single_thread_web_runtime() {
    if isolated_child(
        "codex_voice::acp_regression_tests::slow_analyst_cleanup_does_not_block_a_single_thread_web_runtime",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let marker = "session_id = \"\"";
    assert!(source.contains(marker));
    let injection = r#"
import signal, time
def slow_stop(signum, frame):
    Path(os.environ["HOME"]).joinpath("fixture-term").write_text("term")
    time.sleep(6)
signal.signal(signal.SIGTERM, slow_stop)
"#;
    let source = format!(
        "{}\nimport time\nwhile True:\n    time.sleep(1)\n",
        source.replacen(marker, &format!("{injection}\n{marker}"), 1)
    );
    let (temp, _home, sessions, _, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    let request_sessions = Arc::clone(&sessions);
    let request = tokio::spawn(async move { request_sessions.prepare_web_restart().await });
    let marker_path = temp.path().join("provider/fixture-term");
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let observer = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline {
            if marker_path.exists() {
                let _ = sender.send(std::time::Instant::now());
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let marked_at = tokio::time::timeout(Duration::from_secs(10), receiver)
        .await
        .expect("old Analyst did not receive stop")
        .expect("stop observer");
    let delay = marked_at.elapsed();
    observer.join().expect("stop observer exits");
    request.await.expect("cleanup worker").expect("cleanup");
    assert!(
        delay < Duration::from_secs(1),
        "Web runtime stalled for {delay:?}"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "current_thread")]
async fn timed_out_cleanup_can_target_its_analyst_without_releasing_the_gate() {
    if isolated_child(
        "codex_voice::acp_regression_tests::timed_out_cleanup_can_target_its_analyst_without_releasing_the_gate",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let marker = "session_id = \"\"";
    assert!(source.contains(marker));
    let injection = r#"
import signal, time
Path(os.environ["HOME"]).mkdir(parents=True, exist_ok=True)
Path(os.environ["HOME"]).joinpath("fixture-pid").write_text(str(os.getpid()))
signal.signal(signal.SIGTERM, signal.SIG_IGN)
"#;
    let source = format!(
        "{}\nimport time\nwhile True:\n    time.sleep(1)\n",
        source.replacen(marker, &format!("{injection}\n{marker}"), 1)
    );
    let (temp, home, sessions, _, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    let analyst = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("fixture Analyst");
    let pid: u32 = std::fs::read_to_string(temp.path().join("provider/fixture-pid"))
        .expect("fake PID")
        .parse()
        .expect("PID");

    let context = cccc_contracts::codex_voice::VoiceApplicationContext::new_with_mode(
        "fixture".into(),
        "local test".into(),
        cccc_contracts::codex_voice::VoiceCallMode::Persona,
    )
    .expect("persona");
    let call = Arc::new(
        CodexVoiceCall::start(&home, None, Some(context))
            .await
            .expect("local recording lease"),
    );
    let session = Arc::new(ActiveSession {
        verbosity: Default::default(),
        notification_paused: tokio::sync::watch::channel(false).0,
        call,
        analyst: Default::default(),
        client_session_id: "fixture".into(),
        offer_digest: [0; 32],
        answer_sdp: String::new(),
        provider_connection: None,
        voice: "cove".into(),
        connection_state: AtomicU8::new(CONNECTION_UNATTACHED),
        realtime: None,
    });
    sessions.state.lock().await.active = Some(session);
    let lock_path = home
        .root()
        .join("state/voice_secretary_recording_lease.json.lock");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .expect("fixture lock");
    fs2::FileExt::lock_exclusive(&lock).expect("hold fixture lock");
    let (release, wait) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _ = wait.recv_timeout(Duration::from_secs(8));
        fs2::FileExt::unlock(&lock).expect("unlock fixture");
    });

    sessions.reserve_cleanup(false).expect("reserve cleanup");
    assert_eq!(
        sessions
            .cleanup_reserved_with_timeout(
                super::restart::PREPARED,
                Duration::from_millis(300),
                false,
            )
            .await,
        Err(super::restart::VoiceGateError::RecoveryPending)
    );
    assert!(
        sessions
            .state
            .lock()
            .await
            .analyst
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &analyst)),
        "the old owner remains available for targeted termination"
    );
    assert_eq!(
        sessions.recover_before_start().await,
        Err(super::restart::VoiceGateError::RecoveryPending),
        "the blocking cleanup still holds the gate"
    );
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let exited = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .map(|stat| {
                    stat.rsplit_once(')')
                        .and_then(|(_, tail)| tail.split_whitespace().next())
                        .is_some_and(|state| matches!(state, "Z" | "X"))
                })
                .unwrap_or(true);
            if exited {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("targeted Analyst process did not exit");
    release.send(()).expect("release fixture lock");
    holder.join().expect("lock holder exits");
    let cleanup = tokio::time::timeout(Duration::from_secs(5), sessions.cleanup_gate.lock())
        .await
        .expect("blocking cleanup finishes");
    drop(cleanup);
    sessions
        .recover_before_start()
        .await
        .expect("recovery can finish after cleanup");
}

#[tokio::test]
async fn empty_acp_settings_replacement_and_rollback_do_not_load_unpersisted_sessions() {
    if isolated_child(
        "codex_voice::acp_regression_tests::empty_acp_settings_replacement_and_rollback_do_not_load_unpersisted_sessions",
    ) {
        return;
    }
    let (temp, home, sessions, settings, env) = fixture().await;
    let old_id = sessions
        .state
        .lock()
        .await
        .analyst
        .as_ref()
        .expect("Analyst")
        .analyst
        .thread_id()
        .to_owned();
    let profiles = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profiles");
    profiles.upsert(json!({"id":"ap_fixture", "name":"ACP fixture", "runtime":"devin", "runtime_mode":"acp", "command":settings.command}).as_object().expect("profile").clone(), None).expect("profile");
    profiles
        .replace_secrets("ap_fixture", env)
        .expect("profile env");
    let linked = AgentRuntimeSettings {
        profile_id: "ap_fixture".into(),
        ..Default::default()
    };
    let replaced = sessions
        .apply_analyst_settings(&home, linked.clone(), BTreeMap::new(), vec![], false, false)
        .await
        .expect("empty custom to equivalent Profile");
    assert!(replaced.restarted);
    assert!(!replaced.started_new_session);
    assert_ne!(
        sessions
            .state
            .lock()
            .await
            .analyst
            .as_ref()
            .expect("replacement")
            .analyst
            .thread_id(),
        old_id
    );
    let broken = AgentRuntimeSettings {
        command: vec![
            temp.path()
                .join("missing/devin")
                .to_string_lossy()
                .into_owned(),
        ],
        ..settings.clone()
    };
    assert!(
        sessions
            .apply_analyst_settings(&home, broken, BTreeMap::new(), vec![], false, false)
            .await
            .is_err()
    );
    assert!(
        sessions.state.lock().await.analyst.is_some(),
        "failed replacement restores an empty Analyst"
    );
    assert_eq!(
        cccc_core::codex_voice_settings::load(&home).expect("restored settings"),
        linked
    );
    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    let frames = std::fs::read_to_string(workdir.join("fixture_requests.jsonl")).expect("frames");
    assert!(
        !frames.contains("session/load"),
        "empty sessions are not persisted by the provider"
    );
    assert!(
        !frames.contains("session/prompt"),
        "settings must not materialize through a paid task"
    );
    let runtime = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("restored Analyst");
    runtime
        .analyst
        .submit_input("materialize", "offline materialization fixture")
        .await
        .expect("fixture input");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !runtime
            .info()
            .last_result
            .contains("offline materialization fixture")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture completed");
    let materialized_id = runtime.analyst.thread_id().to_owned();
    let replaced = sessions
        .apply_analyst_settings(&home, settings, BTreeMap::new(), vec![], false, false)
        .await
        .expect("equivalent custom setting resumes materialized session");
    assert!(replaced.restarted);
    assert!(!replaced.started_new_session);
    assert_eq!(
        sessions
            .state
            .lock()
            .await
            .analyst
            .as_ref()
            .expect("resumed Analyst")
            .analyst
            .thread_id(),
        materialized_id
    );
    sessions.shutdown().await.expect("cleanup");
}

#[tokio::test]
async fn warm_acp_console_retains_pre_admission_and_admitted_failure_details() {
    if isolated_child(
        "codex_voice::acp_regression_tests::warm_acp_console_retains_pre_admission_and_admitted_failure_details",
    ) {
        return;
    }
    let (_temp, home, sessions, _settings, _env) = fixture().await;
    let runtime = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    assert!(
        sessions.state.lock().await.active.is_none(),
        "outside a call"
    );
    for (id, text, expected, partial) in [
        (
            "rejected",
            "REJECT_BEFORE_RECEIPT",
            "Synthetic admission failure",
            false,
        ),
        (
            "failed",
            "FAIL_AFTER_RECEIPT",
            "Synthetic provider failure",
            true,
        ),
    ] {
        runtime
            .analyst
            .submit_input(id, text)
            .await
            .expect("host queue accepted");
        tokio::time::timeout(Duration::from_secs(4), async {
            while !runtime.info().last_error.contains(expected) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{id} diagnostic was not projected: {:?}", runtime.info()));
        let info = runtime.info();
        assert_eq!(info.phase, "needs_attention");
        assert_eq!(!info.last_result.is_empty(), partial);
    }
    runtime
        .analyst
        .submit_input("success", "fresh fixture result")
        .await
        .expect("next input");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !runtime.info().last_result.contains("fresh fixture result") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("next success");
    assert!(runtime.info().last_error.is_empty());
    let frames = std::fs::read_to_string(
        cccc_core::codex_voice_settings::workdir(&home)
            .expect("workdir")
            .join("fixture_requests.jsonl"),
    )
    .expect("frames");
    let prompts: Vec<Value> = frames
        .lines()
        .map(|line| serde_json::from_str(line).expect("frame"))
        .filter(|frame: &Value| frame["method"] == "session/prompt")
        .collect();
    assert_eq!(prompts.len(), 3, "failures must not be replayed");
    sessions.shutdown().await.expect("cleanup");
}

async fn local_assistant_call(
    home: &HomeLayout,
    sessions: &CodexVoiceSessions,
    runtime: &Arc<AnalystRuntime>,
    attached: bool,
) -> Arc<ActiveSession> {
    let context = cccc_contracts::codex_voice::VoiceApplicationContext::new(
        "fixture-host".into(),
        "Keep the host's expression policy for this investigation.".into(),
    )
    .expect("host context");
    let call = Arc::new(
        CodexVoiceCall::start(home, Some(runtime.analyst()), Some(context))
            .await
            .expect("fixture lease"),
    );
    let session = Arc::new(ActiveSession {
        provider_connection: None,
        verbosity: Default::default(),
        notification_paused: tokio::sync::watch::channel(false).0,
        call,
        analyst: StdMutex::new(Some(Arc::clone(runtime))),
        client_session_id: "manual-fixture".into(),
        offer_digest: [0; 32],
        answer_sdp: String::new(),
        voice: "cove".into(),
        connection_state: AtomicU8::new(if attached {
            CONNECTION_ATTACHED
        } else {
            CONNECTION_UNATTACHED
        }),
        realtime: None,
    });
    sessions.state.lock().await.active = Some(Arc::clone(&session));
    session
}

async fn input(
    sessions: &CodexVoiceSessions,
    runtime: &AnalystRuntime,
    id: &str,
    text: &str,
    call: Option<&str>,
) -> anyhow::Result<()> {
    sessions
        .structured_control(
            runtime.analyst.generation(),
            "input",
            id,
            call,
            text,
            "",
            false,
            Value::Null,
        )
        .await
}

async fn settled(runtime: &AnalystRuntime, id: &str) -> ManualAnalystTask {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let Some(task) = runtime.info().manual_tasks.into_iter().find(|task| {
                task.id == format!("manual-input:{id}")
                    && !matches!(task.status.as_str(), "queued" | "working")
            }) {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("manual task settled")
}

#[tokio::test]
async fn manual_investigations_keep_exact_call_scope_and_at_most_once_outcomes() {
    if isolated_child(
        "codex_voice::acp_regression_tests::manual_investigations_keep_exact_call_scope_and_at_most_once_outcomes",
    ) {
        return;
    }
    let (_temp, home, sessions, _, _) = fixture().await;
    let runtime = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    input(&sessions, &runtime, "local", "standalone fixture", None)
        .await
        .expect("standalone");
    let standalone = settled(&runtime, "local").await;
    assert!(standalone.call_generation.is_none());
    let first = local_assistant_call(&home, &sessions, &runtime, true).await;
    let gen_a = first.call.generation();
    assert!(runtime.manual_results_for_call(gen_a).is_empty());
    let investigation = format!("original investigation {}", "日本語の調査".repeat(80));
    input(&sessions, &runtime, "one", &investigation, Some(gen_a))
        .await
        .expect("bound input");
    input(&sessions, &runtime, "one", &investigation, Some(gen_a))
        .await
        .expect("same request retry");
    assert!(
        input(
            &sessions,
            &runtime,
            "one",
            "different investigation",
            Some(gen_a)
        )
        .await
        .is_err()
    );
    let task = settled(&runtime, "one").await;
    assert_eq!(task.status, "completed");
    assert!(task.result.contains("Context ID: fixture-host"));
    assert!(
        task.result.contains(&investigation),
        "Analyst receives the full task"
    );
    assert!(!standalone.result.contains("Context ID: fixture-host"));
    let outputs = runtime.manual_results_for_call(gen_a);
    assert_eq!(outputs.len(), 1);
    let command = &outputs[0].1;
    assert_eq!(command["type"], "session.context.append");
    assert!(command.get("delegation_item_id").is_none());
    let data: Value = serde_json::from_str(
        command["content"][0]["text"]
            .as_str()
            .expect("context text")
            .split_once('\n')
            .expect("task data")
            .1,
    )
    .expect("valid Unicode task data");
    assert_eq!(data["task_abridged"], true);
    assert!(data["task"].as_str().expect("bounded label").len() <= 1024);
    assert_eq!(data["result"], task.result);
    assert!(
        command["content"][0]["text"]
            .as_str()
            .expect("context")
            .contains("original investigation")
    );
    runtime.manual_result_projected(&outputs[0].0);
    assert!(runtime.manual_results_for_call(gen_a).is_empty());
    for index in 0..10 {
        let id = format!("unreturned-{index}");
        input(
            &sessions,
            &runtime,
            &id,
            "awaiting original call output",
            Some(gen_a),
        )
        .await
        .expect("bound task");
        settled(&runtime, &id).await;
    }
    let waiting = runtime.manual_results_for_call(gen_a);
    assert_eq!(
        waiting.len(),
        10,
        "UI history limits cannot discard pending call output"
    );
    for (id, _) in waiting {
        runtime.manual_result_projected(&id);
    }
    input(
        &sessions,
        &runtime,
        "late",
        "HOLD original-call task",
        Some(gen_a),
    )
    .await
    .expect("held task");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !runtime
            .info()
            .manual_tasks
            .iter()
            .any(|task| task.id == "manual-input:late" && task.status == "working")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("held task started");
    sessions.stop(gen_a).await.expect("end call A");
    let second = local_assistant_call(&home, &sessions, &runtime, true).await;
    assert!(
        input(
            &sessions,
            &runtime,
            "stale",
            "must not execute",
            Some(gen_a)
        )
        .await
        .is_err()
    );
    assert!(
        input(
            &sessions,
            &runtime,
            "one",
            "original investigation",
            Some(second.call.generation())
        )
        .await
        .is_err()
    );
    input(
        &sessions,
        &runtime,
        "queued",
        "queued behind held task",
        Some(second.call.generation()),
    )
    .await
    .expect("queue");
    assert!(
        runtime
            .analyst
            .cancel_current()
            .await
            .expect("cancel held and queued")
    );
    assert_eq!(settled(&runtime, "late").await.status, "cancelled");
    assert_eq!(settled(&runtime, "queued").await.status, "cancelled");
    let outputs = runtime.manual_results_for_call(second.call.generation());
    assert_eq!(
        outputs.len(),
        1,
        "only this call's queued cancellation returns"
    );
    assert!(
        runtime.manual_results_for_call(gen_a).is_empty(),
        "retired call cannot return late work"
    );
    for (id, text, expected_status) in [
        ("rejected", "REJECT_BEFORE_RECEIPT", "unconfirmed"),
        ("failure", "FAIL_AFTER_RECEIPT", "failed"),
    ] {
        input(
            &sessions,
            &runtime,
            id,
            text,
            Some(second.call.generation()),
        )
        .await
        .expect("queue accepted");
        let task = settled(&runtime, id).await;
        assert_eq!(task.status, expected_status);
        assert!(!task.error.is_empty());
        let outputs = runtime.manual_results_for_call(second.call.generation());
        let output = outputs
            .iter()
            .find(|(key, _)| key == &task.id)
            .expect("failure returned");
        if expected_status == "unconfirmed" {
            assert!(
                output.1["content"][0]["text"]
                    .as_str()
                    .expect("text")
                    .contains("do not assert whether the work occurred")
            );
        }
        assert!(
            !output.1["content"][0]["text"]
                .as_str()
                .expect("text")
                .contains("live:"),
            "partial output is not a finished answer"
        );
        runtime.manual_result_projected(&task.id);
    }
    sessions
        .stop(second.call.generation())
        .await
        .expect("end B");
    // Evict old display rows, then prove lifecycle tombstones still prevent execution.
    for index in 0..10 {
        let id = format!("recent-{index}");
        input(&sessions, &runtime, &id, "recent standalone result", None)
            .await
            .expect("recent");
        settled(&runtime, &id).await;
    }
    assert_eq!(runtime.info().manual_tasks.len(), 8);
    assert!(
        input(&sessions, &runtime, "local", "standalone fixture", None)
            .await
            .is_err()
    );
    let frames = std::fs::read_to_string(
        cccc_core::codex_voice_settings::workdir(&home)
            .expect("workdir")
            .join("fixture_requests.jsonl"),
    )
    .expect("frames");
    let prompts: Vec<Value> = frames
        .lines()
        .map(|line| serde_json::from_str(line).expect("frame"))
        .filter(|frame: &Value| frame["method"] == "session/prompt")
        .collect();
    assert_eq!(
        prompts.len(),
        25,
        "retry, queued cancellation and stale scopes must not execute"
    );
    sessions.shutdown().await.expect("cleanup");
}

#[tokio::test]
async fn manual_result_traverses_the_actual_voice_socket_without_provider_delegation() {
    if isolated_child(
        "codex_voice::acp_regression_tests::manual_result_traverses_the_actual_voice_socket_without_provider_delegation",
    ) {
        return;
    }
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let (_temp, home, sessions, _, _) = fixture().await;
    let runtime = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    let (shutdown, _) = tokio::sync::broadcast::channel(1);
    let (router, _, _, state) = crate::app_with_shutdown(
        home.clone(),
        shutdown.clone(),
        crate::WebMode::Normal,
        None,
        crate::LiveBinding {
            host: "127.0.0.1".into(),
            port: 0,
        },
        "manual-fixture".into(),
    );
    state.codex_voice.state.lock().await.analyst = Some(Arc::clone(&runtime));
    let session = local_assistant_call(&home, &state.codex_voice, &runtime, false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Web listener");
    let address = listener.local_addr().expect("address");
    let web = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("fixture Web");
    });
    let store = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("tokens");
    let owner = store
        .create("fixture owner", vec![], true, None)
        .expect("owner");
    let mut request = format!(
        "ws://{address}/api/v1/codex_voice/calls/{}/events",
        session.call.generation()
    )
    .into_client_request()
    .expect("request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", owner.token).parse().expect("auth"),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("socket");
    let accepted: Value = reqwest::Client::new()
        .post(format!("http://{address}/api/v1/codex_voice/analysts/{}/control", runtime.analyst.generation()))
        .bearer_auth(&owner.token)
        .json(&json!({"action":"input", "input_id":"roundtrip", "text":"offline weather fixture", "call_generation":session.call.generation()}))
        .send().await.expect("control HTTP").json().await.expect("control payload");
    assert_eq!(accepted["ok"], true, "{accepted:?}");
    assert_eq!(accepted["result"]["accepted"], true);
    assert_eq!(
        accepted["result"]["analyst"]["manual_tasks"][0]["text"],
        "offline weather fixture"
    );
    let returned = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(Message::Text(frame))) = socket.next().await {
            let value: Value = serde_json::from_str(&frame).expect("frame");
            if value["type"] == "provider_command"
                && value["message"]["content"][0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("offline weather fixture"))
            {
                return value;
            }
        }
        panic!("missing manual outcome");
    })
    .await
    .expect("roundtrip timeout");
    assert_eq!(returned["message"]["type"], "session.context.append");
    let context = returned["message"]["content"][0]["text"]
        .as_str()
        .expect("context");
    let data: Value =
        serde_json::from_str(context.split_once('\n').expect("context data").1).expect("task data");
    assert_eq!(data["status"], "completed");
    assert!(data["result"].as_str().expect("result").contains("live:"));
    assert!(
        data["result"]
            .as_str()
            .expect("result")
            .contains("offline weather fixture")
    );
    assert!(returned["message"].get("delegation_item_id").is_none());
    assert!(
        runtime
            .manual_results_for_call(session.call.generation())
            .is_empty()
    );
    socket.close(None).await.expect("close");
    state.codex_voice.shutdown().await.expect("cleanup");
    sessions.state.lock().await.analyst = None;
    web.abort();
    let _ = web.await;
}

#[tokio::test]
async fn unknown_manual_outcome_is_not_described_as_failure_to_voice() {
    if isolated_child(
        "codex_voice::acp_regression_tests::unknown_manual_outcome_is_not_described_as_failure_to_voice",
    ) {
        return;
    }
    use cccc_daemon::experimental_codex_voice::AnalystCompletionSource;
    let (_temp, _home, sessions, _, _) = fixture().await;
    let runtime = sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("Analyst");
    let id = "manual-input:unknown";
    runtime
        .register_manual_task(id, "fixture question", Some("call-a"))
        .await
        .expect("task");
    runtime.project_manual_event(&AnalystLifecycleEvent::Completed {
        source: AnalystCompletionSource::HostUnconfirmed,
        turn_id: "unknown-turn".into(),
        delegation_id: id.into(),
        delegation_ids: vec![id.into()],
        status: "failed".into(),
        error: "unconfirmed".into(),
        result: String::new(),
        speakable: false,
    });
    let output = runtime.manual_results_for_call("call-a");
    let text = output[0].1["content"][0]["text"].as_str().expect("text");
    let data: Value = serde_json::from_str(text.split_once('\n').expect("data").1).expect("JSON");
    assert_eq!(data["status"], "unconfirmed");
    assert!(text.contains("do not assert whether the work occurred"));
    sessions.shutdown().await.expect("cleanup");
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_settings_replacement_does_not_let_web_restart_pass_a_live_owner() {
    if isolated_child(
        "codex_voice::acp_regression_tests::cancelled_settings_replacement_does_not_let_web_restart_pass_a_live_owner",
    ) {
        return;
    }
    let source = slow_replacement_source();
    let (temp, home, sessions, mut settings, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    let pid: u32 = std::fs::read_to_string(temp.path().join("provider/fixture-pid"))
        .expect("fixture pid")
        .parse()
        .expect("pid");
    settings
        .command
        .extend(["--permission-mode".into(), "smart".into()]);
    let work_sessions = Arc::clone(&sessions);
    let work_home = home.clone();
    let task = tokio::spawn(async move {
        work_sessions
            .apply_analyst_settings(
                &work_home,
                settings,
                BTreeMap::new(),
                Vec::new(),
                false,
                false,
            )
            .await
    });
    let term = temp.path().join("provider/fixture-term");
    tokio::time::timeout(Duration::from_secs(12), async {
        while !term.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("old process signalled");
    task.abort();
    let _ = task.await;
    let barrier_sessions = Arc::clone(&sessions);
    let mut barrier = tokio::spawn(async move { barrier_sessions.prepare_web_restart().await });
    match tokio::time::timeout(Duration::from_millis(250), &mut barrier).await {
        Ok(Ok(result)) => assert!(
            result.is_err() || !fixture_pid_alive(pid),
            "restart barrier accepted while cancelled settings replacement still had a live fixture Analyst"
        ),
        Ok(Err(error)) => panic!("restart task failed: {error}"),
        Err(_) => {
            let result = tokio::time::timeout(Duration::from_secs(15), barrier)
                .await
                .expect("restart barrier finished")
                .expect("restart task");
            assert!(
                result.is_err() || !fixture_pid_alive(pid),
                "restart barrier completed before the old fixture Analyst exited"
            );
        }
    }
    sessions.shutdown().await.expect("finish fixture cleanup");
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_start_replacement_does_not_let_web_restart_pass_a_live_owner() {
    if isolated_child(
        "codex_voice::acp_regression_tests::cancelled_start_replacement_does_not_let_web_restart_pass_a_live_owner",
    ) {
        return;
    }
    let source = slow_replacement_source();
    let (temp, home, sessions, _, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    let pid: u32 = std::fs::read_to_string(temp.path().join("provider/fixture-pid"))
        .expect("fixture pid")
        .parse()
        .expect("pid");
    {
        let state = sessions.state.lock().await;
        state
            .analyst
            .as_ref()
            .expect("old owner")
            .mark_failed("analyst_disconnected");
    }
    let config = RealtimeCallConfig {
        provider: cccc_contracts::codex_voice::VoiceProvider::Codex,
        grok_executable: None,
        auth_path: temp.path().join("missing-auth.json"),
        base_url: "http://127.0.0.1:1".into(),
        voice: "cove".into(),
        preferences: Default::default(),
        application_context: None,
    };
    let work_sessions = Arc::clone(&sessions);
    let work_home = home.clone();
    let task = tokio::spawn(async move {
        work_sessions
            .start_with_realtime(&work_home, "fixture-retry", "offer", config)
            .await
    });
    let term = temp.path().join("provider/fixture-term");
    tokio::time::timeout(Duration::from_secs(12), async {
        while !term.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("old process signalled");
    task.abort();
    let _ = task.await;
    let barrier_sessions = Arc::clone(&sessions);
    let mut barrier = tokio::spawn(async move { barrier_sessions.prepare_web_restart().await });
    match tokio::time::timeout(Duration::from_millis(250), &mut barrier).await {
        Ok(Ok(result)) => assert!(
            result.is_err() || !fixture_pid_alive(pid),
            "restart barrier accepted while cancelled Start replacement still had a live fixture Analyst"
        ),
        Ok(Err(error)) => panic!("restart task failed: {error}"),
        Err(_) => {
            let result = tokio::time::timeout(Duration::from_secs(15), barrier)
                .await
                .expect("restart barrier finished")
                .expect("restart task");
            assert!(
                result.is_err() || !fixture_pid_alive(pid),
                "restart barrier completed before the old fixture Analyst exited"
            );
        }
    }
    sessions.shutdown().await.expect("finish fixture cleanup");
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retry_after_cancelled_start_reuses_replacement_without_owner_overlap() {
    if isolated_child(
        "codex_voice::acp_regression_tests::retry_after_cancelled_start_reuses_replacement_without_owner_overlap",
    ) {
        return;
    }
    let source = slow_replacement_source();
    let (temp, home, sessions, _, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    {
        let state = sessions.state.lock().await;
        state
            .analyst
            .as_ref()
            .expect("old owner")
            .mark_failed("analyst_disconnected");
    }
    let config = RealtimeCallConfig {
        provider: cccc_contracts::codex_voice::VoiceProvider::Codex,
        grok_executable: None,
        auth_path: temp.path().join("missing-auth.json"),
        base_url: "http://127.0.0.1:1".into(),
        voice: "cove".into(),
        preferences: Default::default(),
        application_context: None,
    };
    let first_sessions = Arc::clone(&sessions);
    let first_home = home.clone();
    let first_config = config.clone();
    let first = tokio::spawn(async move {
        first_sessions
            .start_with_realtime(&first_home, "fixture-first", "offer", first_config)
            .await
    });
    let term = temp.path().join("provider/fixture-term");
    tokio::time::timeout(Duration::from_secs(12), async {
        while !term.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("old process signalled");
    first.abort();
    let _ = first.await;
    let second_sessions = Arc::clone(&sessions);
    let second_home = home.clone();
    let second = tokio::spawn(async move {
        second_sessions
            .start_with_realtime(&second_home, "fixture-second", "offer", config)
            .await
    });
    let retry = tokio::time::timeout(Duration::from_secs(15), second)
        .await
        .expect("retry finished")
        .expect("retry task");
    assert!(
        retry.is_err(),
        "fixture deliberately lacks real-time credentials"
    );
    let overlap = std::fs::read_to_string(temp.path().join("provider/fixture-overlap"))
        .expect("replacement started");
    let spawns =
        std::fs::read_to_string(temp.path().join("provider/fixture-spawns")).expect("spawn record");
    assert_eq!(
        overlap, "0",
        "replacement started while old Analyst was alive"
    );
    assert_eq!(
        spawns.lines().count(),
        2,
        "retry started a second replacement instead of reusing the first"
    );
    sessions.shutdown().await.expect("finish fixture cleanup");
}

#[cfg(target_os = "linux")]
fn fixture_pid_alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .is_some_and(|stat| {
            stat.rsplit_once(')')
                .map(|(_, rest)| !matches!(rest.trim_start().chars().next(), Some('Z' | 'X')))
                .unwrap_or(false)
        })
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_does_not_open_a_call_after_web_restart_was_reserved() {
    if isolated_child(
        "codex_voice::acp_regression_tests::start_does_not_open_a_call_after_web_restart_was_reserved",
    ) {
        return;
    }
    let source = slow_replacement_source();
    let (temp, home, sessions, _, _) = fixture_with_source(&source).await;
    let sessions = Arc::new(sessions);
    {
        let state = sessions.state.lock().await;
        state
            .analyst
            .as_ref()
            .expect("old owner")
            .mark_failed("analyst_disconnected");
    }
    let config = RealtimeCallConfig {
        provider: cccc_contracts::codex_voice::VoiceProvider::Codex,
        grok_executable: None,
        auth_path: temp.path().join("missing-auth.json"),
        base_url: "http://127.0.0.1:1".into(),
        voice: "cove".into(),
        preferences: Default::default(),
        application_context: None,
    };
    let starter = Arc::clone(&sessions);
    let start_home = home.clone();
    let start = tokio::spawn(async move {
        starter
            .start_with_realtime(&start_home, "fixture", "offer", config)
            .await
    });
    let term = temp.path().join("provider/fixture-term");
    tokio::time::timeout(Duration::from_secs(12), async {
        while !term.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("old process signalled");
    let restarter = Arc::clone(&sessions);
    let restart = tokio::spawn(async move { restarter.prepare_web_restart().await });
    tokio::time::timeout(Duration::from_secs(2), async {
        while sessions.restart_phase.load(Ordering::Acquire) == super::restart::OPEN {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("restart reserved");
    let start_result = tokio::time::timeout(Duration::from_secs(15), start)
        .await
        .expect("start finished")
        .expect("start task");
    let rejected = match start_result {
        Err(error) => {
            error.downcast_ref::<super::restart::VoiceGateError>()
                == Some(&super::restart::VoiceGateError::Restarting)
        }
        Ok(_) => false,
    };
    assert!(
        rejected,
        "Start must recheck the restart phase before opening the call"
    );
    assert!(
        sessions.state.lock().await.active.is_none(),
        "no real-time call was created"
    );
    let _ = tokio::time::timeout(Duration::from_secs(15), restart)
        .await
        .expect("restart finished")
        .expect("restart task");
    sessions.shutdown().await.expect("finish fixture cleanup");
}

#[cfg(target_os = "linux")]
fn slow_replacement_source() -> String {
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let marker = "session_id = \"\"";
    assert!(source.contains(marker));
    let injection = r#"
import signal, time
folder=Path(os.environ["HOME"])
folder.mkdir(parents=True, exist_ok=True)
first=folder.joinpath("fixture-first-pid")
if first.exists():
    prior=int(first.read_text())
    try:
        stat=Path(f"/proc/{prior}/stat").read_text()
        alive=stat[stat.rfind(")")+2:].split()[0] not in ("Z", "X")
    except FileNotFoundError:
        alive=False
    folder.joinpath("fixture-overlap").write_text("1" if alive else "0")
else:
    first.write_text(str(os.getpid()))
folder.joinpath("fixture-pid").write_text(str(os.getpid()))
with folder.joinpath("fixture-spawns").open("a") as f:
    f.write(str(os.getpid())+"\n")
def slow_stop(signum, frame):
    folder.joinpath("fixture-term").write_text("term")
    time.sleep(6)
signal.signal(signal.SIGTERM, slow_stop)
"#;
    format!(
        "{}\nimport time\nwhile True:\n    time.sleep(1)\n",
        source.replacen(marker, &format!("{injection}\n{marker}"), 1)
    )
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_settings_receipt_and_rollback_leave_no_untracked_analyst() {
    if isolated_child(
        "codex_voice::acp_regression_tests::failed_settings_receipt_and_rollback_leave_no_untracked_analyst",
    ) {
        return;
    }
    let source = slow_replacement_source();
    let (temp, home, sessions, mut settings, _) = fixture_with_source(&source).await;
    let previous = settings.clone();
    let receipt = home.daemon_dir().join(persistence::TEST_ANALYST_STATE_FILE);
    std::fs::remove_file(&receipt).expect("remove fixture receipt");
    std::fs::create_dir(&receipt).expect("make receipt unwritable");
    settings
        .command
        .extend(["--permission-mode".into(), "smart".into()]);
    let result = sessions
        .apply_analyst_settings(&home, settings, BTreeMap::new(), Vec::new(), false, false)
        .await;
    assert!(result.is_err(), "receipt write must fail");
    assert!(
        sessions.state.lock().await.analyst.is_none(),
        "successfully stopped rollback owner must be removed"
    );
    assert_eq!(
        cccc_core::codex_voice_settings::load(&home).expect("settings"),
        previous
    );
    let spawns =
        std::fs::read_to_string(temp.path().join("provider/fixture-spawns")).expect("spawn record");
    let pids = spawns
        .lines()
        .map(|line| line.parse::<u32>().expect("fixture pid"))
        .collect::<Vec<_>>();
    assert!(pids.len() >= 2, "candidate or rollback was not launched");
    assert!(
        pids.iter().all(|pid| !fixture_pid_alive(*pid)),
        "a failed replacement left a fixture process alive"
    );
    std::fs::remove_dir(&receipt).expect("restore receipt path");
    sessions.shutdown().await.expect("finish fixture cleanup");
}

#[tokio::test(flavor = "current_thread")]
async fn web_shutdown_waits_for_the_active_call_and_analyst() {
    if isolated_child(
        "codex_voice::acp_regression_tests::web_shutdown_waits_for_the_active_call_and_analyst",
    ) {
        return;
    }
    let source = include_str!(
        "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
    );
    let marker = "session_id = \"\"";
    assert!(source.contains(marker));
    let injection = r#"
import signal, time
Path(os.environ["HOME"]).mkdir(parents=True, exist_ok=True)
def slow_stop(signum, frame):
    Path(os.environ["HOME"]).joinpath("fixture-term").write_text("term")
    time.sleep(6)
signal.signal(signal.SIGTERM, slow_stop)
"#;
    let source = format!(
        "{}\nimport time\nwhile True:\n    time.sleep(1)\n",
        source.replacen(marker, &format!("{injection}\n{marker}"), 1)
    );
    let (temp, home, original_sessions, _, _) = fixture_with_source(&source).await;
    let analyst = original_sessions
        .state
        .lock()
        .await
        .analyst
        .clone()
        .expect("fixture Analyst");
    let (shutdown, _) = tokio::sync::broadcast::channel(1);
    let (_router, _workers, _browsers, state, voice_shutdown) =
        crate::app_with_shutdown_and_recovery(
            home.clone(),
            shutdown.clone(),
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "voice-shutdown-fixture".into(),
            None,
        );
    state.codex_voice.state.lock().await.analyst = Some(Arc::clone(&analyst));
    let _active = local_assistant_call(&home, &state.codex_voice, &analyst, true).await;
    shutdown.send(()).expect("shutdown listeners");
    crate::await_codex_voice_shutdown(voice_shutdown, Duration::from_secs(4)).await;
    assert!(temp.path().join("provider/fixture-term").exists());
    let state = state.codex_voice.state.lock().await;
    assert!(state.active.is_none(), "recording lease must be released");
    assert!(state.analyst.is_none(), "Analyst shutdown must finish");
    drop(state);
    original_sessions.state.lock().await.analyst = None;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_restarts_only_the_selected_generation_after_a_profile_change() {
    if isolated_child(
        "codex_voice::acp_regression_tests::chet_restarts_only_the_selected_generation_after_a_profile_change",
    ) {
        return;
    }
    let f = ChetHttpFixture::new().await;
    let (profiles, mut env) = f.link_runtime_profile();
    let (_, start) = f.request("POST", "/api/v1/chet/start", json!({})).await;
    let generation = start["result"]["generation"].as_str().expect("started");
    assert_eq!(start["result"]["runtime"], "devin");
    assert!(start["result"].get("restart_required").is_none());
    let epoch = f.state.codex_voice.chet_epoch();
    assert_eq!(
        profiles.usage("ap_chet").expect("profile usage")[0]["consumer"],
        "chet"
    );
    for force in [false, true] {
        let (_, response) = f
            .request(
                "DELETE",
                &format!("/api/v1/profiles/ap_chet?scope=global&force_detach={force}"),
                json!(null),
            )
            .await;
        assert_eq!(
            response["error"]["code"], "profile_in_use_by_chet",
            "{response}"
        );
    }
    env.insert("CHET_FIXTURE_SETTING".into(), "changed".into());
    profiles
        .replace_secrets("ap_chet", env)
        .expect("update profile environment");
    let (_, status) = f.request("GET", "/api/v1/chet/status", json!(null)).await;
    assert_eq!(status["result"]["runtime"], "devin");
    assert_eq!(status["result"]["restart_required"], true);
    let id = uuid::Uuid::new_v4();
    let (_, refused) = f
        .request(
            "POST",
            "/api/v1/chet/inputs",
            json!({"id":id,"request":{"text":"hold","context":null}}),
        )
        .await;
    assert_eq!(refused["error"]["code"], "chet_restart_required");
    let (_, lookup) = f
        .request("GET", &format!("/api/v1/chet/inputs/{id}"), json!(null))
        .await;
    assert!(lookup["result"]["records"].is_null());
    assert!(matches!(
        f.state
            .codex_voice
            .prepare_chet_for_group_input(&f.home)
            .await,
        Ok(None)
    ));
    let (_, stale) = f
        .request(
            "POST",
            "/api/v1/chet/restart",
            json!({"generation":"stale"}),
        )
        .await;
    assert_eq!(stale["error"]["code"], "chet_generation_changed");
    assert_eq!(f.state.codex_voice.chet_epoch(), epoch);
    let (_, restart) = f
        .request(
            "POST",
            "/api/v1/chet/restart",
            json!({"generation":generation}),
        )
        .await;
    assert_eq!(restart["result"]["restarted"], true, "{restart}");
    assert_eq!(restart["result"]["analyst"]["runtime"], "devin");
    let next = restart["result"]["analyst"]["generation"]
        .as_str()
        .expect("new generation");
    assert_ne!(generation, next);
    assert_ne!(epoch, f.state.codex_voice.chet_epoch());
    let (_, status) = f.request("GET", "/api/v1/chet/status", json!(null)).await;
    assert!(status["result"].get("restart_required").is_none());
    let (_, same) = f
        .request("POST", "/api/v1/chet/restart", json!({"generation":next}))
        .await;
    assert_eq!(same["result"]["restarted"], true);
    assert_ne!(same["result"]["analyst"]["generation"], next);
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hermes_preflight_refuses_conflicts_before_replacing_or_saving() {
    if isolated_child(
        "codex_voice::acp_regression_tests::hermes_preflight_refuses_conflicts_before_replacing_or_saving",
    ) {
        return;
    }
    let f = ChetHttpFixture::new().await;
    let root = f._temp.path();
    let hermes = root.join("hermes");
    let path = root.join("config.yaml");
    let content = r#"{"mcp_servers":{"cccc":{"command":"private-fixture-command"}}}"#;
    std::fs::write(&path, content).expect("write conflicting profile");
    let script = format!(
        r#"#!/bin/sh
case " $* " in
  *' config path '*) echo '{}' ;;
  *' config get '*) echo private-fixture-content ;;
  *) exit 1 ;;
esac
"#,
        path.display()
    );
    std::fs::write(&hermes, script).expect("write Hermes fixture");
    std::fs::set_permissions(&hermes, std::fs::Permissions::from_mode(0o700))
        .expect("make Hermes fixture executable");
    let update = json!({
        "settings": {"runtime": "hermes", "runtime_mode": "acp", "command": [hermes, "--tui"]},
        "environment_set": {"HERMES_HOME": root}
    });
    let (_, start) = f.request("POST", "/api/v1/chet/start", json!({})).await;
    let generation = start["result"]["generation"]
        .as_str()
        .expect("current generation");
    let epoch = f.state.codex_voice.chet_epoch();
    for previous in ["unchanged", "none"] {
        let (_, result) = f
            .request(
                "PUT",
                "/api/v1/codex_voice/analyst-settings",
                update.clone(),
            )
            .await;
        assert_eq!(
            result["error"]["code"], "hermes_mcp_entry_conflict",
            "{result}"
        );
        assert_eq!(
            result["error"]["details"]["previous_runtime_status"],
            previous
        );
        assert!(!result.to_string().contains("private-fixture"));
        assert!(!result.to_string().contains(&root.display().to_string()));
        assert_eq!(
            std::fs::read_to_string(&path).expect("read profile after rejection"),
            content
        );
        assert_eq!(
            cccc_core::codex_voice_settings::load(&f.home)
                .expect("read unchanged Chet settings")
                .runtime,
            ActorRuntime::Devin
        );
        let (_, status) = f.request("GET", "/api/v1/chet/status", json!(null)).await;
        if previous == "unchanged" {
            assert_eq!(status["result"]["generation"], generation);
            assert_eq!(epoch, f.state.codex_voice.chet_epoch());
            f.request("POST", "/api/v1/chet/stop", json!({})).await;
        } else {
            assert_eq!(status["result"]["manually_stopped"], true);
        }
    }
    f.stop().await;
}
