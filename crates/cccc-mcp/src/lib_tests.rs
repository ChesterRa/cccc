use std::collections::BTreeSet;

use serde_json::json;

#[tokio::test]
async fn unavailable_process_observation_does_not_break_stdio_initialization() {
    const MARKER: &str = "CCCC_TEST_OPTIONAL_MCP_OBSERVATION";
    if let Some(root) = std::env::var_os(MARKER) {
        let home = cccc_core::HomeLayout::from_path(std::path::PathBuf::from(root)).expect("home");
        crate::run_stdio_loop(&home, None, None)
            .await
            .expect("stdio stays usable");
        return;
    }
    use std::io::Write;
    use std::process::{Command, Stdio};
    let temp = tempfile::tempdir().expect("isolated MCP state");
    let home = temp.path().join("home");
    let provider = temp.path().join("provider");
    std::fs::create_dir(&provider).expect("provider home");
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "lib_tests::unavailable_process_observation_does_not_break_stdio_initialization",
            "--nocapture",
        ])
        .env_clear()
        .env("HOME", &provider)
        .env("CODEX_HOME", provider.join("codex"))
        .env("CLAUDE_CONFIG_DIR", provider.join("claude"))
        .env("CCCC_HOME", &home)
        .env(MARKER, &home)
        .env(
            "CCCC_MCP_BINDING_FILE",
            temp.path().join("missing-binding.json"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("isolated stdio fixture");
    let mut input = child.stdin.take().expect("fixture input");
    for request in [
        json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{"protocolVersion":"2025-11-25", "capabilities":{}, "clientInfo":{"name":"isolated-test","version":"1"}}}),
        json!({"jsonrpc":"2.0", "id":2, "method":"tools/list"}),
    ] {
        writeln!(input, "{request}").expect("write request");
    }
    drop(input);
    let output = child.wait_with_output().expect("fixture output");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    let responses: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|line| {
            line.find("{\"")
                .and_then(|start| serde_json::from_str(&line[start..]).ok())
        })
        .collect();
    assert_eq!(responses.len(), 2, "{stdout}\n{stderr}");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[1]["id"], 2);
    assert!(responses[0]["result"]["serverInfo"].is_object(), "{stdout}");
    assert!(
        !responses[1]["result"]["tools"]
            .as_array()
            .expect("usable tools")
            .is_empty()
    );
    assert!(stderr.contains("tool-process observation unavailable"));
    assert!(!home.join("daemon/ccccd.addr.json").exists());
}

/// An embedded daemon installs a process-wide ownership guard. Run each
/// fixture in a child so its temporary home cannot poison unrelated tests.
pub(crate) fn isolate_embedded_daemon_test(qualified_name: &str) -> bool {
    const MARKER: &str = "CCCC_TEST_MCP_EMBEDDED_DAEMON_CHILD";
    let name = qualified_name
        .split_once("::")
        .map(|(_, name)| name)
        .expect("qualified test name");
    if std::env::var(MARKER).as_deref() == Ok(name) {
        return false;
    }
    let temp = tempfile::tempdir().expect("isolated fixture environment");
    let provider_home = temp.path().join("provider-home");
    std::fs::create_dir_all(&provider_home).expect("provider home");
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(MARKER, name)
        .env("HOME", &provider_home)
        .env("CCCC_HOME", temp.path().join("cccc-home"))
        .env("CODEX_HOME", temp.path().join("codex"))
        .env("CLAUDE_CONFIG_DIR", temp.path().join("claude"))
        .env("GROK_HOME", temp.path().join("grok"))
        .env("XDG_CONFIG_HOME", temp.path().join("config"))
        .env("XDG_DATA_HOME", temp.path().join("data"))
        .env_remove("GROK_AUTH_PATH")
        .env_remove("CCCC_CODEX_AUTH_PATH")
        .env_remove("CCCC_LAUNCHER_PATH")
        .output()
        .expect("run isolated daemon fixture");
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
fn isolated_daemon_fixture_rejects_a_missing_test() {
    let error = std::panic::catch_unwind(|| {
        isolate_embedded_daemon_test("cccc_mcp::a_test_that_does_not_exist")
    })
    .expect_err("an empty child run must not pass");
    let message = error.downcast_ref::<String>().expect("failure message");
    assert!(message.contains("failed or did not run"));
}

#[tokio::test]
async fn secretary_stdio_exposes_only_its_task_tool_and_rejects_target_overrides() {
    const ENV: &str = "CCCC_SECRETARY_MCP_FIXTURE";
    if std::env::var_os(ENV).is_none() {
        let output=std::process::Command::new(std::env::current_exe().expect("test exe"))
            .args(["--exact","lib_tests::secretary_stdio_exposes_only_its_task_tool_and_rejects_target_overrides","--nocapture"])
            .env(ENV,"1").env("CCCC_SECRETARY_TASK_TOKEN","isolated-test-grant")
            .env_remove("CCCC_GROUP_ID").env_remove("CCCC_ACTOR_ID").output().expect("isolated fixture");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::tempdir().expect("temp");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("init");
    let initialized = crate::handle_request(&home, &json!({"id":0,"method":"initialize"})).await;
    assert!(initialized["result"].get("instructions").is_none());
    let tools = crate::handle_request(&home, &json!({"id":1,"method":"tools/list"})).await;
    let list = tools["result"]["tools"].as_array().expect("tools");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "cccc_voice_secretary_task");
    assert!(
        list[0]["inputSchema"]["properties"]
            .get("_cccc_secretary_token")
            .is_none()
    );
    for (name, args) in [
        ("cccc_message_send", json!({})),
        ("cccc_capability_use", json!({})),
        (
            "cccc_voice_secretary_task",
            json!({"action":"context","group_id":"other"}),
        ),
    ] {
        let result = crate::handle_request(
            &home,
            &json!({"id":2,"method":"tools/call","params":{"name":name,"arguments":args}}),
        )
        .await;
        assert_eq!(
            result["result"]["isError"], true,
            "restricted stdio tool call: {name}"
        );
        assert!(!result.to_string().contains("isolated-test-grant"));
    }
}

#[tokio::test]
async fn built_in_tool_schemas_fit_codex_budget() {
    const INPUT_SCHEMA_BUDGET: usize = 4_500;

    let temp = tempfile::tempdir().expect("temporary MCP home");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("cccc")).expect("MCP home");
    home.initialize().expect("initialize MCP home");
    let client = cccc_client::DaemonClient::new(home.clone());
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let ordinary = crate::handle_request(&home, &request).await;
    let native = crate::native_session::Context::new("codex", None)
        .expect("native Codex context")
        .handle(&home, &client, &request)
        .await;
    // The ordinary entry point can filter out tools behind optional capabilities.
    // Those built-in schemas still count against the budget when exposed.
    let catalog = crate::tools::catalog();
    let presentations = [
        ("built-in catalog", catalog.as_slice()),
        (
            "ordinary tools/list",
            ordinary["result"]["tools"]
                .as_array()
                .expect("ordinary tool list")
                .as_slice(),
        ),
        (
            "native tools/list",
            native["result"]["tools"]
                .as_array()
                .expect("native tool list")
                .as_slice(),
        ),
    ];

    let mut oversized = Vec::new();
    for (presentation, tools) in presentations {
        assert!(!tools.is_empty(), "{presentation} must expose tools");
        for tool in tools {
            let name = tool["name"].as_str().expect("tool name");
            if !crate::tools::contains(name) {
                continue;
            }
            let schema = tool["inputSchema"]
                .as_object()
                .expect("object input schema");
            let bytes = serde_json::to_vec(schema)
                .expect("serialize compact input schema")
                .len();
            if bytes > INPUT_SCHEMA_BUDGET {
                oversized.push(format!("{presentation}: {name} ({bytes} bytes)"));
            }
        }
    }
    assert!(
        oversized.is_empty(),
        concat!(
            "The compact input schema budget for built-in CCCC tools is {} bytes. ",
            "Codex 0.174.0 removes all parameter descriptions when the normalized schema ",
            "exceeds 5,000 bytes. External dynamic tools are outside this check.\n{}",
        ),
        INPUT_SCHEMA_BUDGET,
        oversized.join("\n")
    );
}

#[test]
fn paired_catalog_describes_identity_without_changing_management_targets() {
    let mut catalog = crate::tools::catalog();
    let actor_target = catalog
        .iter()
        .find(|tool| tool["name"] == "cccc_actor")
        .expect("actor tool")["inputSchema"]["properties"]["actor_id"]
        .clone();
    let state_target = catalog
        .iter()
        .find(|tool| tool["name"] == "cccc_agent_state")
        .expect("agent state tool")["inputSchema"]["properties"]["actor_id"]
        .clone();
    assert!(
        state_target["description"]
            .as_str()
            .expect("state description")
            .contains("exact member ID")
    );
    crate::describe_paired_identity(&mut catalog);
    for tool in catalog {
        let props = &tool["inputSchema"]["properties"];
        if props.get("group_id").is_some() {
            assert!(
                props["group_id"]["description"]
                    .as_str()
                    .expect("description")
                    .contains("paired CCCC Group")
            );
        }
        if tool["name"] == "cccc_actor" {
            assert_eq!(props["actor_id"], actor_target);
        } else if tool["name"] == "cccc_agent_state" {
            assert_eq!(props["actor_id"], state_target);
        } else if props.get("actor_id").is_some() {
            assert!(
                props["actor_id"]["description"]
                    .as_str()
                    .expect("description")
                    .contains("paired CCCC Actor")
            );
        }
    }
}

#[test]
fn initialize_negotiates_supported_legacy_protocol_versions() {
    for version in crate::SUPPORTED_LEGACY_PROTOCOL_VERSIONS {
        let request = json!({"params":{"protocolVersion":version}});
        assert_eq!(crate::negotiated_protocol_version(&request), *version);
    }
    assert_eq!(
        crate::negotiated_protocol_version(&json!({"params":{"protocolVersion":"2099-01-01"}})),
        crate::DEFAULT_LEGACY_PROTOCOL_VERSION
    );
}

#[test]
fn actor_scoped_catalog_query_marks_the_lock_independent_view() {
    let request = crate::capability_catalog_request("g_one", "peer1");

    assert_eq!(request.op, "capability_state");
    assert_eq!(request.args["group_id"], "g_one");
    assert_eq!(request.args["actor_id"], "peer1");
    assert_eq!(request.args["by"], "peer1");
    assert_eq!(request.args["view"], "mcp_catalog");
}

#[tokio::test]
async fn initialize_truthfully_disables_tool_list_change_notifications() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let response = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0",
            "id":1,
            "method":"initialize",
            "params":{"protocolVersion":"2025-11-25","capabilities":{}}
        }),
    )
    .await;

    assert_eq!(
        response["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    assert_eq!(
        response["result"]["instructions"],
        crate::CAPABILITY_INSTRUCTIONS
    );
    assert!(crate::CAPABILITY_INSTRUCTIONS.chars().count() <= 512);
    assert!(
        response["result"]["_meta"]["cccc/build"]
            .get("source_id")
            .is_none(),
        "library initialize must not invent an executable source identity"
    );
}

#[tokio::test]
async fn protocol_and_tool_execution_errors_use_distinct_envelopes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");

    let unknown_method = crate::handle_request(
        &home,
        &json!({"jsonrpc":"2.0","id":1,"method":"unknown/method","params":{}}),
    )
    .await;
    assert_eq!(unknown_method["error"]["code"], -32601);

    let invalid_request = crate::handle_request(&home, &json!([])).await;
    assert_eq!(invalid_request["error"]["code"], -32600);

    let notification = crate::handle_request(
        &home,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}),
    )
    .await;
    assert_eq!(notification, json!({}));

    let malformed = crate::handle_request(
        &home,
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":[]}),
    )
    .await;
    assert_eq!(malformed["error"]["code"], -32602);

    let unknown_tool = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"not_a_tool","arguments":{}}
        }),
    )
    .await;
    assert_eq!(unknown_tool["error"]["code"], -32602);
    assert!(
        unknown_tool["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("Unknown tool"))
    );

    let omitted_arguments = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"cccc_help"}
        }),
    )
    .await;
    assert!(omitted_arguments["result"]["content"].is_array());
    assert!(omitted_arguments["result"]["structuredContent"].is_object());

    let execution_error = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0","id":6,"method":"tools/call",
            "params":{"name":"cccc_repo","arguments":{"action":"info"}}
        }),
    )
    .await;
    assert_eq!(execution_error["result"]["isError"], true);
    assert_eq!(
        execution_error["result"]["structuredContent"]["error"]["code"],
        "tool_execution_error"
    );
    assert!(execution_error.get("error").is_none());
}

#[tokio::test]
async fn daemon_error_details_survive_the_native_mcp_boundary() {
    if crate::lib_tests::isolate_embedded_daemon_test(concat!(
        module_path!(),
        "::",
        "daemon_error_details_survive_the_native_mcp_boundary"
    )) {
        return;
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("error details", "").expect("group");
    cccc_core::actors::add(&mut group, cccc_contracts::Actor::new("peer1")).expect("add peer");
    store.save(&group).expect("save group");

    let daemon_home = home.clone();
    let daemon_task = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    let client = cccc_client::DaemonClient::new(home.clone());
    for _ in 0..100 {
        if client
            .call(&cccc_contracts::DaemonRequest {
                v: 1,
                op: "group_list".into(),
                args: serde_json::Map::new(),
            })
            .await
            .is_ok()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let response = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0",
            "id":7,
            "method":"tools/call",
            "params":{
                "name":"cccc_message_send",
                "arguments":{
                    "group_id":group.group_id,
                    "by":"user",
                    "to":["peer1"],
                    "text":"review this",
                    "mode":"send"
                }
            }
        }),
    )
    .await;
    let error = &response["result"]["structuredContent"]["error"];
    assert_eq!(response["result"]["isError"], true);
    assert_eq!(error["code"], "peer_insight_required");
    assert_eq!(error["details"]["delivery_state"], "not_sent");
    assert_eq!(error["details"]["new_side_effects"], false);
    assert!(
        error["details"]["recommended_action"]
            .as_str()
            .is_some_and(|value| value.contains("Include insight"))
    );

    let success = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0",
            "id":8,
            "method":"tools/call",
            "params":{
                "name":"cccc_message_send",
                "arguments":{
                    "group_id":group.group_id,
                    "by":"user",
                    "to":["peer1"],
                    "text":"review this later",
                    "insight":"The decision boundary matters more than the local wording.",
                    "mode":"mail"
                }
            }
        }),
    )
    .await;
    assert_ne!(success["result"]["isError"], true);
    assert!(success["result"]["structuredContent"]["event"]["id"].is_string());
    assert!(
        success["result"]["structuredContent"]
            .get("post_message_nudge")
            .is_none()
    );
    daemon_task.abort();
}

#[tokio::test]
async fn automation_run_now_reaches_the_daemon_with_the_bound_actor() {
    if crate::lib_tests::isolate_embedded_daemon_test(concat!(
        module_path!(),
        "::",
        "automation_run_now_reaches_the_daemon_with_the_bound_actor"
    )) {
        return;
    }
    let temp = tempfile::tempdir().expect("isolated automation home");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("automation MCP", "").expect("group");
    group.state = cccc_contracts::GroupState::Idle;
    for id in ["lead", "peer"] {
        let mut actor = cccc_contracts::Actor::new(id);
        // The fake native session prevents the fixture from launching a provider.
        actor.external_session_id = format!("fixture-{id}");
        cccc_core::actors::add(&mut group, actor).expect("add actor");
    }
    group.automation = json!({"version":7,"rules":[{
        "id":"team","enabled":false,"scope":"group","to":["lead"],
        "trigger":{"kind":"interval","every_seconds":3600,"max_runs":1},
        "action":{"kind":"notify","message":"check in"}
    }]})
    .as_object()
    .expect("automation")
    .clone();
    store.save(&group).expect("save group");

    let daemon_home = home.clone();
    let daemon_task = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    let client = cccc_client::DaemonClient::new(home.clone());
    let mut ready = false;
    for _ in 0..100 {
        if client
            .call(&cccc_contracts::DaemonRequest {
                v: 1,
                op: "group_list".into(),
                args: serde_json::Map::new(),
            })
            .await
            .is_ok()
        {
            ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(ready, "isolated daemon did not start");

    let call = |action: &str| {
        json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"cccc_capability_use","arguments":{
                "tool_name":"cccc_automation",
                "tool_arguments":{"action":action,"rule_id":"team","expected_version":7,"by":"user"}
            }}
        })
    };
    let response =
        crate::handle_request_for_actor(&home, &call("run_now"), &group.group_id, "lead").await;
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["tool_called"], true, "{response}");
    assert_eq!(result["tool_result"]["notified"], json!(["lead"]));
    assert!(result["tool_result"]["run_at"].is_string());

    let status =
        crate::handle_request_for_actor(&home, &call("state"), &group.group_id, "lead").await;
    let rules = &status["result"]["structuredContent"]["tool_result"];
    assert_eq!(rules["version"], 7, "{status}");
    assert_eq!(rules["status"]["team"]["last_run_kind"], "manual");
    assert_eq!(rules["status"]["team"]["fired_count"], 0);
    assert_eq!(rules["ruleset"]["rules"][0]["enabled"], false);

    // A peer cannot turn the nested model-supplied `by` into user authority.
    let denied =
        crate::handle_request_for_actor(&home, &call("run_now"), &group.group_id, "peer").await;
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "permission_denied"
    );
    let events = cccc_core::ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
        .expect("events");
    let notifications = events
        .iter()
        .filter(|event| event.kind == "system.notify")
        .collect::<Vec<_>>();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].data["context"]["run_kind"], "manual");
    daemon_task.abort();
}

#[tokio::test]
async fn daemon_error_details_survive_nested_code_mode_calls() {
    if crate::lib_tests::isolate_embedded_daemon_test(concat!(
        module_path!(),
        "::",
        "daemon_error_details_survive_nested_code_mode_calls"
    )) {
        return;
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("code mode error details", "").expect("group");
    let root = temp.path().join("repo");
    std::fs::create_dir_all(&root).expect("root");
    group = cccc_core::group_scope::attach(
        &store,
        &group.group_id,
        cccc_core::Scope {
            scope_key: "s_code_mode".into(),
            url: root.to_string_lossy().into_owned(),
            label: "Code mode".into(),
            git_remote: String::new(),
        },
    )
    .expect("attach root");
    let mut web = cccc_contracts::Actor::new("web1");
    web.runtime = cccc_contracts::ActorRuntime::WebModel;
    cccc_core::actors::add(&mut group, web).expect("add Web Model");
    cccc_core::actors::add(&mut group, cccc_contracts::Actor::new("peer1")).expect("add peer");
    store.save(&group).expect("save group");

    let daemon_home = home.clone();
    let daemon_task = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    let client = cccc_client::DaemonClient::new(home.clone());
    for _ in 0..100 {
        if client
            .call(&cccc_contracts::DaemonRequest {
                v: 1,
                op: "group_list".into(),
                args: serde_json::Map::new(),
            })
            .await
            .is_ok()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let response = crate::handle_request(
        &home,
        &json!({
            "jsonrpc":"2.0",
            "id":9,
            "method":"tools/call",
            "params":{
                "name":"cccc_code_exec",
                "arguments":{
                    "group_id":group.group_id,
                    "by":"web1",
                    "source":"try { await tools.cccc_message_send({to:['peer1'], text:'review this', mode:'send'}); } catch (error) { text(JSON.stringify({code:error.code, delivery_state:error.details?.delivery_state, new_side_effects:error.details?.new_side_effects})); }"
                }
            }
        }),
    )
    .await;
    let output = response["result"]["structuredContent"]["output"]
        .as_str()
        .expect("code mode output");
    let error: serde_json::Value = serde_json::from_str(output).expect("structured nested error");
    assert_eq!(error["code"], "peer_insight_required");
    assert_eq!(error["delivery_state"], "not_sent");
    assert_eq!(error["new_side_effects"], false);
    daemon_task.abort();
}

#[test]
fn unscoped_fallback_includes_the_connect_directory() {
    let names = crate::core_tools(crate::tools::catalog())
        .into_iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let expected = [
        "cccc_agent_state",
        "cccc_backlog",
        "cccc_bootstrap",
        "cccc_capability_search",
        "cccc_capability_use",
        "cccc_connect",
        "cccc_context_get",
        "cccc_coordination",
        "cccc_file",
        "cccc_file_send",
        "cccc_group_terminal",
        "cccc_help",
        "cccc_inbox_read",
        "cccc_message_history",
        "cccc_message_deliver",
        "cccc_message_reply",
        "cccc_message_send",
        "cccc_reply_request_cancel",
        "cccc_task",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<BTreeSet<_>>();

    assert_eq!(names, expected);
}

#[tokio::test]
async fn user_fallback_includes_the_minimal_group_control_plane() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = cccc_core::GroupStore::new(home.clone())
        .and_then(|store| store.create("user tools", ""))
        .expect("group");
    let client = cccc_client::DaemonClient::new(home.clone());

    let names = crate::visible_tools_for_actor(&home, &client, &group.group_id, "user")
        .await
        .into_iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();

    assert!(names.contains("cccc_group"));
    assert!(names.contains("cccc_actor"));
    assert!(!names.contains("cccc_runtime_list"));
}

#[tokio::test]
async fn web_model_schema_stays_fixed_while_daemon_is_unavailable() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("web model schema", "").expect("group");
    let mut actor = cccc_contracts::Actor::new("web1");
    actor.runtime = cccc_contracts::ActorRuntime::WebModel;
    cccc_core::actors::add(&mut group, actor).expect("add actor");
    store.save(&group).expect("save group");

    let client = cccc_client::DaemonClient::new(home.clone());
    let names = crate::visible_tools_for_actor(&home, &client, &group.group_id, "web1")
        .await
        .into_iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let mut expected = cccc_core::web_model_tool_names()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    if !crate::code_mode::enabled() {
        expected.remove("cccc_code_exec");
        expected.remove("cccc_code_wait");
    }

    assert_eq!(names, expected);
}

#[tokio::test]
async fn secretary_profile_without_a_grant_never_falls_back_to_user_tools() {
    const CHILD: &str = "CCCC_TEST_SECRETARY_NO_GRANT";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args([
                "--exact",
                "lib_tests::secretary_profile_without_a_grant_never_falls_back_to_user_tools",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("CCCC_MCP_TOOL_PROFILE", "secretary-task")
            .env_remove("CCCC_SECRETARY_TASK_TOKEN")
            .output()
            .expect("fixture");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let temp = tempfile::tempdir().expect("temp");
    let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("init");
    let initialized = crate::handle_request(&home, &json!({"id":0,"method":"initialize"})).await;
    assert!(initialized["result"].get("instructions").is_none());
    let tools = crate::handle_request(&home, &json!({"id":1,"method":"tools/list"})).await;
    assert!(
        tools["result"]["tools"]
            .as_array()
            .expect("tools")
            .is_empty()
    );
    for name in [
        "cccc_voice_secretary_task",
        "cccc_message_send",
        "cccc_capability_use",
    ] {
        let result = crate::handle_request(
            &home,
            &json!({"id":2,"method":"tools/call","params":{"name":name,"arguments":{}}}),
        )
        .await;
        assert_eq!(result["result"]["isError"], true);
    }
}

#[tokio::test]
async fn secretary_bootstrap_handles_sanitized_env_and_rejects_outside_paths() {
    const ENV: &str = "CCCC_SECRETARY_BOOTSTRAP_FIXTURE";
    if std::env::var_os(ENV).is_none() {
        let temp = tempfile::tempdir().expect("temporary Home");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("Home");
        home.initialize().expect("initialize");
        let file = home.root().join("voice-secretary/session-grant");
        std::fs::create_dir_all(file.parent().expect("directory")).expect("directory");
        std::fs::write(&file, "a".repeat(64)).expect("synthetic grant");
        let outside = temp.path().join("outside");
        std::fs::write(&outside, "a".repeat(64)).expect("outside synthetic grant");
        for variant in ["good", "expired", "outside", "symlink"] {
            if variant == "expired" {
                std::fs::remove_file(&file).expect("revoke");
            }
            if variant == "symlink" {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::symlink;
                    symlink(&outside, &file).expect("symlink");
                }
                #[cfg(not(unix))]
                {
                    continue;
                }
            }
            let path = if variant == "outside" {
                &outside
            } else {
                &file
            };
            let output = std::process::Command::new(
                std::env::current_exe().expect("test executable"),
            )
            .args([
                "--exact",
                "lib_tests::secretary_bootstrap_handles_sanitized_env_and_rejects_outside_paths",
                "--nocapture",
            ])
            .env(ENV, variant)
            .env("CCCC_HOME", home.root())
            .env("CCCC_MCP_TOOL_PROFILE", "secretary-task")
            .env("CCCC_SECRETARY_TASK_TOKEN_FILE", path)
            .env_remove("CCCC_SECRETARY_TASK_TOKEN")
            .env_remove("CCCC_GROUP_ID")
            .env_remove("CCCC_ACTOR_ID")
            .output()
            .expect("isolated child");
            assert!(
                output.status.success(),
                "{variant} bootstrap fixture failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }
    let home =
        cccc_core::HomeLayout::from_path(std::env::var_os("CCCC_HOME").expect("isolated Home"))
            .expect("Home");
    let valid = std::env::var(ENV).expect("case") == "good";
    assert_eq!(crate::secretary_task_token(&home).is_some(), valid);
    let result = crate::handle_request(&home, &json!({"id":1,"method":"tools/list"})).await;
    let tools = result["result"]["tools"].as_array().expect("catalog");
    assert_eq!(tools.len(), usize::from(valid));
    let client = cccc_client::DaemonClient::new(home.clone());
    let actor_tools =
        crate::visible_tools_for_actor(&home, &client, "unrelated-group", "unrelated-actor").await;
    assert_eq!(actor_tools.len(), usize::from(valid));
    if valid {
        assert_eq!(tools[0]["name"], "cccc_voice_secretary_task");
    }
}
