// Included by the crate-level integration test harness.
use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::access_tokens::AccessTokenStore;
use cccc_core::context::ContextStore;
use cccc_core::{
    GroupDoc, GroupStore, HomeLayout, Registry, blobs, group_prompts, group_scope, ledger,
    membership, scope, settings,
};
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

fn membership_account_server(responses: Vec<(u16, &'static str)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind account fixture");
    let address = listener.local_addr().expect("account address");
    let origin = format!("http://{address}");
    let response_origin = origin.clone();
    thread::spawn(move || {
        for (status, body) in responses {
            let body = body.replace("$ORIGIN", &response_origin);
            let (mut stream, _) = listener.accept().expect("account request");
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request);
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            write!(
                stream,
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("account response");
        }
    });
    origin
}

#[test]
fn remote_access_requires_admin_token_for_remote_exposure() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    let initial = ok(&home, "remote_access_state", json!({}));
    assert_eq!(initial.result["remote_access"]["provider"], "off");

    let lan = ok(
        &home,
        "remote_access_configure",
        json!({
            "provider":"manual",
            "web_host":"0.0.0.0",
            "web_port":8848,
            "require_access_token":true,
            "by":"user"
        }),
    );
    assert_eq!(lan.result["remote_access"]["status"], "stopped");
    assert_eq!(lan.result["remote_access"]["status_reason"], "stopped");

    let insecure = raw(
        &home,
        "remote_access_configure",
        json!({"provider":"manual","web_public_url":"https://public.example","require_access_token":false,"by":"user"}),
    );
    assert!(!insecure.ok);
    assert_eq!(
        insecure.error.expect("error").code,
        "remote_access_invalid_config"
    );

    ok(
        &home,
        "remote_access_configure",
        json!({"provider":"manual","web_public_url":"https://public.example","web_port":9000,"require_access_token":true,"by":"user"}),
    );
    let missing = raw(&home, "remote_access_start", json!({"by":"user"}));
    assert_eq!(
        missing.error.expect("missing admin error").code,
        "remote_access_admin_token_required"
    );
    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("scoped", vec!["g_test".into()], false, None)
        .expect("scoped token");
    let scoped = raw(&home, "remote_access_start", json!({"by":"user"}));
    assert_eq!(
        scoped.error.expect("scoped token error").code,
        "remote_access_admin_token_required"
    );
    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("token");
    let started = ok(&home, "remote_access_start", json!({"by":"user"}));
    assert_eq!(started.result["remote_access"]["status"], "running");
    assert_eq!(
        started.result["remote_access"]["endpoint"],
        "https://public.example"
    );
    let stopped = ok(&home, "remote_access_stop", json!({"by":"user"}));
    assert_eq!(stopped.result["remote_access"]["enabled"], false);
}

#[test]
fn remote_access_mode_matches_python_contract() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");

    let initial = ok(&home, "remote_access_state", json!({}));
    assert_eq!(initial.result["remote_access"]["mode"], "tailnet_only");

    let configured = ok(
        &home,
        "remote_access_configure",
        json!({"mode":"tailnet_only","by":"user"}),
    );
    assert_eq!(configured.result["remote_access"]["mode"], "tailnet_only");

    let legacy = ok(
        &home,
        "remote_access_configure",
        json!({"mode":"team","by":"user"}),
    );
    assert_eq!(legacy.result["remote_access"]["mode"], "tailnet_only");

    let unsupported = raw(
        &home,
        "remote_access_configure",
        json!({"mode":"public","by":"user"}),
    );
    assert!(!unsupported.ok);
    assert_eq!(
        unsupported.error.expect("error").code,
        "remote_access_invalid_config"
    );
}

#[test]
fn remote_access_start_rejects_loopback_binding() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    ok(
        &home,
        "remote_access_configure",
        json!({"provider":"manual","web_host":"127.0.0.1","by":"user"}),
    );
    let start = raw(&home, "remote_access_start", json!({"by":"user"}));
    assert_eq!(
        start.error.expect("unreachable error").code,
        "remote_access_unreachable"
    );
}

#[test]
fn legacy_remote_access_mode_is_migrated_before_stop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    let mut global = settings::load(&home).expect("settings");
    global
        .remote_access
        .insert("provider".into(), json!("manual"));
    global.remote_access.insert("mode".into(), json!("serve"));
    global.remote_access.insert("enabled".into(), json!(true));
    settings::save(&home, &global).expect("save legacy settings");

    let stopped = ok(&home, "remote_access_stop", json!({"by":"user"}));
    assert_eq!(stopped.result["remote_access"]["mode"], "tailnet_only");
    assert_eq!(stopped.result["remote_access"]["enabled"], false);
    assert_eq!(
        settings::load(&home)
            .expect("migrated settings")
            .remote_access["mode"],
        "tailnet_only"
    );
}

#[test]
fn membership_verbs_fail_closed_when_the_account_plane_rejects_login() {
    let origin = membership_account_server(vec![(500, r#"{"error":{"message":"unavailable"}}"#)]);
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");

    let status = ok(&home, "membership_status", json!({"by":"user"}));
    assert_eq!(status.result["membership"]["logged_in"], false);

    let login = raw(
        &home,
        "membership_login",
        json!({"by":"user","account_origin":origin}),
    );
    assert_eq!(login.error.expect("login error").code, "membership_network");

    let missing_token = raw(&home, "membership_reach_on", json!({"by":"user"}));
    assert_eq!(missing_token.error.expect("gate").code, "membership_gate");

    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("token");
    let missing_login = raw(&home, "membership_reach_on", json!({"by":"user"}));
    assert_eq!(
        missing_login.error.expect("not logged in").code,
        "membership_not_logged_in"
    );

    let rejected = raw(
        &home,
        "remote_access_configure",
        json!({"provider":"reach","by":"user"}),
    );
    assert_eq!(
        rejected.error.expect("configure").code,
        "remote_access_invalid_config"
    );

    let logout = ok(&home, "membership_logout", json!({"by":"user"}));
    assert_eq!(
        logout.result["membership"]["warning"],
        membership::LOGOUT_WARNING
    );
}

#[test]
fn membership_status_is_user_only_and_rust_login_reuses_python_credentials() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    std::fs::create_dir_all(membership::path(&home).parent().expect("parent")).expect("secrets");
    std::fs::write(
        membership::path(&home),
        serde_json::to_vec_pretty(&json!({
            "logged_in": true,
            "device_id": "d-python",
            "device_token": "device-secret",
            "hostname": "https://d-python.example.test",
            "tunnel_token": "tunnel-secret",
            "disabled": false,
            "last_error": null,
            "pending_login": {"device_code":"pending-secret","interval":120}
        }))
        .expect("json"),
    )
    .expect("membership");

    let denied = raw(&home, "membership_status", json!({"by":"peer1"}));
    assert_eq!(denied.error.expect("denied").code, "permission_denied");

    let login = raw(
        &home,
        "membership_login",
        json!({"by":"user","account_origin":"http://127.0.0.1:1"}),
    );
    assert!(
        login.ok,
        "existing membership should be reused: {:?}",
        login.error
    );
    let saved: Value =
        serde_json::from_slice(&std::fs::read(membership::path(&home)).expect("saved membership"))
            .expect("saved json");
    assert_eq!(saved["device_token"], "device-secret");
    assert_eq!(saved["tunnel_token"], "tunnel-secret");
    assert_eq!(saved["pending_login"]["device_code"], "pending-secret");
}

#[test]
fn rust_membership_login_and_poll_complete_the_device_flow() {
    let origin = membership_account_server(vec![
        (
            200,
            r#"{"device_code":"dc-rust","user_code":"RUST-CODE","verification_uri":"$ORIGIN/device","expires_in":600,"interval":120}"#,
        ),
        (
            200,
            r#"{"access_token":"device-token","device_id":"device-rust","hostname":"https://device-rust.example.test"}"#,
        ),
    ]);
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    let started = ok(
        &home,
        "membership_login",
        json!({"by":"user","account_origin":origin}),
    );
    assert_eq!(
        started.result["membership"]["pending"]["user_code"],
        "RUST-CODE"
    );
    assert_eq!(started.result["membership"]["pending"]["interval"], 120);
    let granted = ok(
        &home,
        "membership_login_poll",
        json!({"by":"user","account_origin":origin}),
    );
    assert_eq!(granted.result["membership"]["logged_in"], true);
    assert_eq!(granted.result["membership"]["device_id"], "device-rust");
    let stored = membership::load(&home).expect("membership state");
    assert_eq!(stored.device_token.as_deref(), Some("device-token"));
    assert_eq!(stored.account_origin.as_deref(), Some(origin.as_str()));
    assert!(stored.pending_login.is_none());
}

#[test]
fn rust_membership_status_applies_a_remote_cut() {
    let origin = membership_account_server(vec![(
        403,
        r#"{"error":{"code":"disabled","message":"device disabled"}}"#,
    )]);
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    membership::save(
        &home,
        &membership::MembershipState {
            logged_in: true,
            account_origin: Some(origin.clone()),
            device_id: Some("device-rust".into()),
            device_token: Some("device-token".into()),
            hostname: Some("https://device-rust.example.test".into()),
            ..membership::MembershipState::default()
        },
    )
    .expect("membership");
    settings::update(&home, |global| {
        global
            .remote_access
            .insert("provider".into(), Value::String("reach".into()));
        global
            .remote_access
            .insert("enabled".into(), Value::Bool(true));
        global.remote_access.insert(
            "web_public_url".into(),
            Value::String("https://device-rust.example.test".into()),
        );
        Ok(())
    })
    .expect("settings");
    let status = ok(
        &home,
        "membership_status",
        json!({"by":"user","account_origin":origin}),
    );
    assert_eq!(status.result["membership"]["cut"], true);
    assert_eq!(status.result["membership"]["online"], false);
    let remote = settings::load(&home).expect("settings").remote_access;
    assert_eq!(remote["enabled"], false);
    assert_eq!(remote["web_public_url"], "");
}

#[test]
fn rust_remote_access_does_not_report_reach_running_without_a_live_helper() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, Some("acc_reach_status"))
        .expect("admin token");
    settings::update(&home, |global| {
        global
            .remote_access
            .insert("provider".into(), Value::String("reach".into()));
        global
            .remote_access
            .insert("enabled".into(), Value::Bool(true));
        global.remote_access.insert(
            "web_public_url".into(),
            Value::String("https://device-rust.example.test".into()),
        );
        Ok(())
    })
    .expect("settings");

    let state = ok(&home, "remote_access_state", json!({"by":"user"}));
    assert_eq!(state.result["remote_access"]["status"], "error");
    assert_eq!(state.result["remote_access"]["endpoint"], Value::Null);
    assert_eq!(
        state.result["remote_access"]["diagnostics"]["reach_helper_running"],
        false
    );
    // The Web tells people inside WSL what only Windows can change.
    assert!(state.result["remote_access"]["diagnostics"]["running_in_wsl"].is_boolean());
}

#[test]
fn rust_remote_access_rejects_configuration_while_reach_is_active() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    settings::update(&home, |global| {
        global
            .remote_access
            .insert("provider".into(), Value::String("reach".into()));
        global
            .remote_access
            .insert("enabled".into(), Value::Bool(true));
        Ok(())
    })
    .expect("settings");

    let changed = raw(
        &home,
        "remote_access_configure",
        json!({"provider":"manual","web_port":9000,"by":"user"}),
    );
    assert_eq!(
        changed.error.expect("ownership error").code,
        "remote_access_invalid_config"
    );
    let remote = settings::load(&home).expect("settings").remote_access;
    assert_eq!(remote["provider"], "reach");
    assert_eq!(remote["enabled"], true);
}

#[cfg(unix)]
#[test]
fn rust_reach_off_stops_a_cloudflared_process_started_by_python() {
    use std::os::unix::fs::symlink;
    use std::process::Command;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    let helper_dir = home.root().join("libexec").join("cloudflared");
    std::fs::create_dir_all(&helper_dir).expect("helper dir");
    // Keep the utility name for multicall implementations of /bin/sleep.
    let helper = helper_dir.join("sleep");
    symlink("/bin/sleep", &helper).expect("helper symlink");
    let mut child = Command::new(&helper)
        .arg("30")
        .spawn()
        .expect("cloudflared fixture");
    std::fs::write(
        helper_dir.join("cloudflared.pid"),
        serde_json::to_vec(&json!({
            "schema":1,
            "pid":child.id(),
            "executable":std::fs::canonicalize(&helper).expect("helper executable")
        }))
        .expect("pid marker"),
    )
    .expect("pid");
    std::fs::write(helper_dir.join("cloudflared.token"), "secret").expect("token");
    let mut global = settings::load(&home).expect("settings");
    global
        .remote_access
        .insert("provider".into(), json!("reach"));
    global.remote_access.insert("enabled".into(), json!(true));
    settings::save(&home, &global).expect("settings save");

    let stopped = raw(&home, "membership_reach_off", json!({"by":"user"}));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut exited = false;
    while Instant::now() < deadline {
        if child.try_wait().expect("wait").is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !exited {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert!(stopped.ok, "reach off failed: {:?}", stopped.error);
    assert!(exited, "tracked cloudflared process remained alive");
    assert!(!helper_dir.join("cloudflared.pid").exists());
    assert!(!helper_dir.join("cloudflared.token").exists());
}

#[test]
fn diagnostics_are_developer_gated_and_logs_are_bounded() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    assert!(!raw(&home, "debug_snapshot", json!({})).ok);
    let mut global = settings::load(&home).expect("settings");
    global
        .observability
        .insert("developer_mode".into(), Value::Bool(true));
    settings::save(&home, &global).expect("save");
    let snapshot = ok(&home, "debug_snapshot", json!({}));
    let memory = &snapshot.result["memory"];
    for key in [
        "entries",
        "budget_bytes",
        "budget_limit_bytes",
        "largest_budget_bytes",
        "pinned",
        "hits",
        "entries_created",
        "index_rebuilds",
        "evictions",
        "invalidations",
    ] {
        assert!(memory["ledger_index"][key].is_u64(), "ledger_index.{key}");
    }
    for key in ["vm_rss_kib", "rss_anon_kib", "vm_swap_kib"] {
        let value = &memory["process"][key];
        if cfg!(target_os = "linux") {
            assert!(value.is_u64(), "process.{key}");
        } else {
            assert!(value.is_null() || value.is_u64(), "process.{key}");
        }
    }
    if cfg!(target_os = "linux") {
        assert!(memory["process"]["vm_rss_kib"].as_u64() > Some(0));
    }
    let empty = ok(
        &home,
        "debug_tail_logs",
        json!({"component":"daemon_diagnostics","lines":2}),
    );
    assert_eq!(empty.result["lines"], json!([]));
    assert!(!home.daemon_dir().join("ccccd-diagnostics.lock").exists());
    std::fs::write(home.daemon_dir().join("ccccd.log"), "one\ntwo\nthree\n").expect("log");
    let tail = ok(
        &home,
        "debug_tail_logs",
        json!({"component":"daemon","lines":2}),
    );
    assert_eq!(tail.result["lines"], json!(["two", "three"]));
    ok(
        &home,
        "debug_clear_logs",
        json!({"component":"daemon","by":"user"}),
    );
    assert!(
        std::fs::read_to_string(home.daemon_dir().join("ccccd.log"))
            .expect("log")
            .is_empty()
    );

    let diagnostics = home.daemon_dir().join("ccccd-diagnostics.log");
    let previous = home.daemon_dir().join("ccccd-diagnostics.log.1");
    std::fs::write(&previous, "old-1\nold-2\n").expect("previous diagnostics");
    std::fs::write(&diagnostics, "new-1\nnew-2\n").expect("current diagnostics");
    let tail = ok(
        &home,
        "debug_tail_logs",
        json!({"component":"daemon_diagnostics","lines":3}),
    );
    assert_eq!(tail.result["lines"], json!(["old-2", "new-1", "new-2"]));
    ok(
        &home,
        "debug_clear_logs",
        json!({"component":"daemon_diagnostics","by":"user"}),
    );
    assert!(
        std::fs::read_to_string(diagnostics)
            .expect("current")
            .is_empty()
    );
    assert!(
        std::fs::read_to_string(previous)
            .expect("previous")
            .is_empty()
    );
}

#[test]
fn global_settings_reject_non_user_writes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    home.initialize().expect("home");
    let denied = raw(
        &home,
        "branding_update",
        json!({"by":"peer1","patch":{"product_name":"Denied"}}),
    );
    assert!(!denied.ok);
    assert_eq!(denied.error.expect("error").code, "permission_denied");
}

#[test]
fn group_reset_appends_a_creation_event_for_the_replacement_group() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let created = ok(&home, "group_create", json!({"title":"reset lifecycle"}));
    let old_group_id = created.result["group"]["group_id"]
        .as_str()
        .expect("old group id")
        .to_owned();
    let store = GroupStore::new(home.clone()).expect("store");
    store
        .mutate(&old_group_id, |group| {
            group.automation.insert("version".into(), json!(7));
            Ok(())
        })
        .expect("automation");
    ok(
        &home,
        "actor_add",
        json!({
            "group_id":old_group_id,
            "actor_id":"reset-peer",
            "env_private":{"TOKEN":"secret"},
            "by":"user"
        }),
    );
    store
        .mutate(&old_group_id, |group| {
            group.actors[0].avatar_asset_path = "state/blobs/old-avatar.png".into();
            Ok(())
        })
        .expect("avatar path");
    let project = temp.path().join("reset-project");
    std::fs::create_dir(&project).expect("project");
    let attached_scope = scope::detect(&project).expect("scope");
    group_scope::attach(&store, &old_group_id, attached_scope.clone()).expect("attach scope");
    cccc_core::active::set(&home, &old_group_id).expect("active");
    let missing_confirm = raw(
        &home,
        "group_reset",
        json!({"group_id":old_group_id,"by":"user"}),
    );
    assert_eq!(
        missing_confirm.error.expect("confirm error").code,
        "invalid_args"
    );
    assert!(store.load(&old_group_id).is_ok());
    let reset = ok(
        &home,
        "group_reset",
        json!({"group_id":old_group_id,"confirm":old_group_id,"by":"user"}),
    );
    let new_group_id = reset.result["new_group_id"].as_str().expect("new group id");
    let events = ledger::tail(&store.ledger_path(new_group_id).expect("ledger"), 1).expect("tail");

    assert_eq!(reset.result["group_id"], new_group_id);
    assert_eq!(reset.result["deleted_old"], true);
    assert!(store.load(&old_group_id).is_err());
    let replacement = store.load(new_group_id).expect("replacement");
    assert_eq!(replacement.automation["version"], 7);
    assert_eq!(replacement.actors[0].id, "reset-peer");
    assert!(replacement.actors[0].avatar_asset_path.is_empty());
    assert_eq!(
        Registry::load(&home).expect("registry").defaults[&attached_scope.scope_key],
        new_group_id
    );
    assert_eq!(
        ok(
            &home,
            "actor_env_private_keys",
            json!({"group_id":new_group_id,"actor_id":"reset-peer"})
        )
        .result["keys"],
        json!(["TOKEN"])
    );
    assert_eq!(
        cccc_core::active::get(&home).expect("active").as_deref(),
        Some(new_group_id)
    );
    assert_eq!(events[0].kind, "group.create");
    assert_eq!(events[0].data["reset_from"], old_group_id);
}

#[test]
fn group_reset_keeps_the_agents_and_their_rules_and_drops_what_happened() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let old = store.create("shop", "checkout").expect("group").group_id;
    ok(
        &home,
        "actor_add",
        json!({"group_id":old,"actor_id":"reviewer","by":"user"}),
    );
    let picture = blobs::store(&home, &old, b"picture").expect("picture").path;
    store
        .mutate(&old, |group| {
            group.actors[0].avatar_asset_path.clone_from(&picture);
            Ok(())
        })
        .expect("avatar");
    let help =
        "Shared help\n\n## @actor: reviewer\n\nOnly review src.\n\n## @actor: gone\n\nOld job.\n";
    group_prompts::write_help(&store, &old, help).expect("notes");
    group_prompts::write_preamble(&store, &old, "Say what you did.").expect("start text");
    ok(
        &home,
        "group_settings_update",
        json!({"group_id":old,"by":"user","patch":{
            "default_send_to":"broadcast",
            "terminal_transcript_visibility":"all",
            "mail_notice_after_seconds":600,
            "mail_notice_idle_after_seconds":30,
            "reply_notice_after_seconds":120
        }}),
    );
    let said = ok(
        &home,
        "send",
        json!({"group_id":old,"by":"user","to":["reviewer"],"message_mode":"send","text":"Never push yourself."}),
    );
    let context = |group_id: &str| {
        ok(&home, "context_get", json!({"group_id":group_id})).result["coordination"].clone()
    };
    let sync = |ops: Value| {
        ok(
            &home,
            "context_sync",
            json!({"group_id":old,"by":"user","ops":ops}),
        );
        context(&old)
    };
    let now = sync(json!([
        {"op":"coordination.brief.update","objective":"Ship it","project_brief":"A shop",
         "current_focus":"The slow page","constraints":["Ask before a release","Use the old tool"]},
        {"op":"task.create","title":"Old task"}
    ]));
    // One constraint is replaced and then withdrawn; one comes from the user's message.
    let now = sync(
        json!([{"op":"coordination.constraint.keep","text":"Use the new tool",
        "event_id":said.result["event"]["id"],"replaces":now["constraint_meta"][1]["id"]}]),
    );
    let now = sync(json!([{"op":"coordination.constraint.drop",
        "event_id":said.result["event"]["id"],"constraint_id":now["constraint_meta"][1]["id"]}]));
    let before = sync(
        json!([{"op":"coordination.constraint.keep","text":"The user pushes",
        "event_id":said.result["event"]["id"],"constraints_rev":now["constraints_rev"]}]),
    );
    assert_eq!(
        before["brief"]["constraints"],
        json!(["Ask before a release", "The user pushes"])
    );
    let messages = |group_id: &str| {
        let contexts = ContextStore::new(home.clone()).expect("contexts");
        let context = contexts.load(group_id).expect("context");
        context.constraints.sources().len()
    };
    assert_eq!(messages(&old), 1);
    let sections = |group_id: &str| {
        let group = store.load(group_id).expect("group");
        ["messaging", "delivery", "terminal_transcript"].map(|key| group.extra[key].clone())
    };
    let chosen = sections(&old);
    let skills = home.root().join("state/capabilities/state.json");
    cccc_core::fs::write_json(
        &skills,
        &json!({"v":1,
            "group_enabled":{(old.clone()):["skill:test:on"]},
            "group_blocked":{(old.clone()):{"skill:test:off":{"by":"user","expires_at":""}}},
            "group_removed":{(old.clone()):["skill:test:gone"]},
            "actor_hidden":{(old.clone()):{"reviewer":["skill:test:hidden"]}},
            "default_group_capability_seed_versions":{(old.clone()):2},
            "session_enabled":{(old.clone()):{"reviewer":["skill:test:today"]}}
        }),
    )
    .expect("skills");

    let reset = ok(
        &home,
        "group_reset",
        json!({"group_id":old,"confirm":old,"by":"user"}),
    );
    let new = reset.result["new_group_id"].as_str().expect("new group id");

    let written = group_prompts::read_help(&store, new)
        .expect("notes")
        .content;
    let written = written.expect("saved notes");
    let notes = group_prompts::parse_help_markdown(&written).actor_notes;
    assert_eq!(
        notes.into_iter().collect::<Vec<_>>(),
        [("reviewer".to_owned(), "Only review src.".to_owned())]
    );
    assert!(!written.contains("Shared help"));
    assert!(
        !group_prompts::read_preamble(&store, new)
            .expect("start text")
            .found
    );
    // The first look at a new Group's skills would switch the default ones on.
    ok(
        &home,
        "capability_state",
        json!({"group_id":new,"actor_id":"reviewer","by":"user"}),
    );
    let skills: Value = cccc_core::fs::read_json(&skills).expect("skills");
    for choice in [
        "group_enabled",
        "group_blocked",
        "group_removed",
        "actor_hidden",
        "default_group_capability_seed_versions",
    ] {
        assert!(!skills[choice][&old].is_null(), "{choice}");
        assert_eq!(skills[choice][new], skills[choice][&old], "{choice}");
    }
    assert!(skills["session_enabled"].get(new).is_none());
    let actor = &store.load(new).expect("replacement").actors[0];
    assert_eq!(actor.avatar_asset_path, picture);
    assert!(blobs::resolve(&home, new, &picture).is_ok());
    assert_eq!(sections(new), chosen);
    let after = context(new);
    assert_eq!(
        after["brief"],
        json!({"constraints":["Ask before a release", "The user pushes"]})
    );
    assert_eq!(after["constraint_meta"], before["constraint_meta"]);
    // The message a constraint came from is gone, and so is the link to it.
    assert_eq!(messages(new), 0);
    assert_eq!(
        ok(&home, "task_list", json!({"group_id":new})).result["tasks"],
        json!([])
    );
}

#[test]
fn a_reset_rescues_a_broken_group_but_never_loses_text_it_cannot_read() {
    let too_long = format!(
        "{}\n## @actor: reviewer\n\nCut off.\n",
        "x".repeat(group_prompts::MAX_PROMPT_BYTES)
    );
    for (file, content, done) in [
        // Left behind anyway, and often the reason for the reset.
        ("context/agents.yaml", &b"agent_states: broken"[..], true),
        ("context/version_state.json", b"{", true),
        // Written by a person.
        (
            "context/context.yaml",
            b"coordination: {brief: {constraints: one line}}",
            false,
        ),
        ("prompts/CCCC_HELP.md", b"\xff\xfe#\0", false),
        ("prompts/CCCC_HELP.md", too_long.as_bytes(), false),
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let old = store.create("shop", "").expect("group").group_id;
        ok(
            &home,
            "context_sync",
            json!({"group_id":old,"by":"user","ops":[
                {"op":"coordination.brief.update","constraints":["Ask before a release"]},
                {"op":"task.create","title":"Old task"}
            ]}),
        );
        let path = store.group_dir(&old).expect("directory").join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        std::fs::write(&path, content).expect("damage");

        let reset = raw(
            &home,
            "group_reset",
            json!({"group_id":old,"confirm":old,"by":"user"}),
        );

        assert_eq!(reset.ok, done, "{file}: {:?}", reset.error);
        let left = store.list().expect("groups");
        assert_eq!(left.len(), 1, "{file}: one Group stays");
        assert_eq!(left[0].group_id != old, done, "{file}");
        if done {
            let context = ok(&home, "context_get", json!({"group_id":left[0].group_id}));
            assert_eq!(
                context.result["coordination"]["brief"]["constraints"],
                json!(["Ask before a release"]),
                "{file}"
            );
        }
    }
}

fn reset_group_with_mixed_scope_defaults() -> (tempfile::TempDir, GroupStore, GroupDoc) {
    use cccc_contracts::{Actor, ActorRuntime};

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let store = GroupStore::new(home).expect("store");
    let old = store.create("native direct reset", "").expect("old group");
    let other = store.create("other scope owner", "").expect("other group");
    let scopes = ["owned", "other", "unowned"].map(|name| {
        let path = temp.path().join(name);
        std::fs::create_dir(&path).expect("project");
        scope::detect(&path).expect("scope")
    });
    group_scope::attach(&store, &old.group_id, scopes[0].clone()).expect("owned default");
    group_scope::attach(&store, &other.group_id, scopes[1].clone()).expect("other default");
    let old = store
        .mutate(&old.group_id, |group| {
            group.scopes.extend(scopes.into_iter().skip(1));
            for (id, runtime, source_id) in [
                ("codex", ActorRuntime::Codex, "codex:reset-peer"),
                ("claude", ActorRuntime::Claude, "claude:reset-peer"),
            ] {
                let mut actor = Actor::new(id);
                actor.runtime = runtime;
                actor.external_session_id = source_id.into();
                cccc_core::actors::add(group, actor)?;
            }
            group.extra.insert(
                "local_session_conversation".into(),
                json!({
                    "direct":true,
                    "source_ids":["claude:reset-peer","codex:reset-peer"],
                    "runtime_receiver":{"drop":true}
                }),
            );
            group
                .extra
                .insert("runtime_states".into(), json!({"drop":true}));
            Ok(group.clone())
        })
        .expect("native scopes and configuration");
    (temp, store, old)
}

#[test]
fn group_reset_preserves_actual_scope_default_ownership_and_native_direct_reuse() {
    let (_temp, store, old) = reset_group_with_mixed_scope_defaults();
    let home = store.home();
    let mut expected_defaults = Registry::load(home).expect("original registry").defaults;
    assert_eq!(expected_defaults.len(), 2);

    let reset = ok(
        home,
        "group_reset",
        json!({"group_id":old.group_id,"confirm":old.group_id,"by":"user"}),
    );
    let new_group_id = reset.result["new_group_id"].as_str().expect("new group id");
    for owner in expected_defaults.values_mut() {
        if owner == &old.group_id {
            *owner = new_group_id.into();
        }
    }
    assert_eq!(
        Registry::load(home).expect("replacement registry").defaults,
        expected_defaults,
        "only the old Group's actual defaults may transfer; unowned scopes stay unowned"
    );
    assert_eq!(reset.result["deleted_old"], true);
    let replacement = store.load(new_group_id).expect("replacement");
    assert_eq!(replacement.actors, old.actors);
    assert_eq!(
        serde_json::to_value(&replacement.extra).expect("replacement extra"),
        json!({"local_session_conversation":{
            "direct":true,
            "source_ids":["claude:reset-peer","codex:reset-peer"]
        }}),
        "reset keeps only declared native configuration, never receiver/runtime state"
    );
    let reused = ok(
        home,
        "local_session_conversation",
        json!({"source_ids":["codex:reset-peer","claude:reset-peer"],"direct":true}),
    );
    assert_eq!(reused.result["reused"], true);
    assert_eq!(reused.result["group_id"], new_group_id);
    assert_eq!(store.list().expect("groups after direct reuse").len(), 2);
}

#[test]
fn group_reset_rollback_restores_actual_scope_default_ownership() {
    let (_temp, store, old) = reset_group_with_mixed_scope_defaults();
    let home = store.home();
    let before = Registry::load(home).expect("original registry");
    let source_directory = store.group_dir(&old.group_id).expect("old directory");
    let source_yaml = std::fs::read(source_directory.join("group.yaml")).expect("source yaml");
    let secrets = home.root().join("state/secrets/actors").join(&old.group_id);
    std::fs::create_dir_all(&secrets).expect("source secret directory");
    std::fs::write(secrets.join("broken.json"), b"{invalid json").expect("copy failure fixture");

    let reset = raw(
        home,
        "group_reset",
        json!({"group_id":old.group_id,"confirm":old.group_id,"by":"user"}),
    );

    assert!(
        !reset.ok,
        "invalid secret JSON must fail after replacement preparation"
    );
    assert_eq!(reset.error.expect("copy error").code, "io_error");
    let after = Registry::load(home).expect("rolled back registry");
    assert_eq!(after.defaults, before.defaults);
    assert_eq!(after.groups, before.groups);
    assert_eq!(
        std::fs::read(source_directory.join("group.yaml")).expect("unchanged source yaml"),
        source_yaml
    );
    assert_eq!(
        std::fs::read_dir(home.root().join("state/secrets/actors"))
            .expect("remaining secret directories")
            .count(),
        1,
        "the failed replacement's partial secrets must be removed"
    );
}

fn ok(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = raw(home, op, args);
    assert!(response.ok, "{op}: {:?}", response.error);
    response
}

fn raw(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}
