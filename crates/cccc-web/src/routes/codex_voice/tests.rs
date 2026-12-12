use super::payload::{analyst_info_value, info_value};
use super::terminal::{parsed_terminal_size, valid_terminal_size};
use crate::codex_voice::{AnalystInfo, SessionInfo};
use crate::{WebMode, app_with_mode};
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cccc_core::HomeLayout;
use cccc_core::access_tokens::AccessTokenStore;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn grok_voice_reports_unsupported_login_and_refuses_every_start_mode() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", vec![], true, None)
        .expect("admin");
    let router = app_with_mode(home.clone(), WebMode::Normal);
    let authorization = format!("Bearer {}", token.token);

    for params in [
        json!({"provider":"grok", "client_session_id":"ordinary"}),
        json!({"provider":"grok", "client_session_id":"selected-chet", "target":{"kind":"chet"}}),
        json!({"provider":"grok", "client_session_id":"selected-member",
            "target":{"kind":"member","group_id":"g_relay","actor_id":"review"}}),
        json!({"provider":"grok", "client_session_id":"persona",
            "application_context":{"id":"voice-fixture", "mode":"persona", "instructions":"Listen quietly."}}),
        json!({"provider":"grok", "client_session_id":"relay", "relay_group_id":"fixture-group"}),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::post("/api/v1/codex_voice/calls")
                    .header(header::AUTHORIZATION, authorization.as_str())
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(params.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
            .await
            .expect("body");
        let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(body["error"]["code"], "grok_voice_build_login_unsupported");
    }

    let response = router
        .oneshot(
            Request::get("/api/v1/codex_voice/calls/active")
                .header(header::AUTHORIZATION, authorization.as_str())
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
        .await
        .expect("body");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let provider = |id: &str| {
        body["result"]["providers"]
            .as_array()
            .expect("providers")
            .iter()
            .find(|provider| provider["id"] == id)
            .expect("provider metadata")
    };
    let grok = provider("grok");
    assert_eq!(
        grok["unavailable_reason"],
        "grok_voice_build_login_unsupported"
    );
    assert_eq!(grok["credentials_available"], false);
    assert!(provider("codex").get("unavailable_reason").is_none());
    assert!(body["result"]["call"].is_null());
    assert!(body["result"]["analyst"].is_null());
    assert_eq!(
        cccc_core::voice_recording_lease::current(&home).expect("voice lease state"),
        json!({})
    );
}

#[tokio::test]
async fn invalid_or_unavailable_voice_target_does_not_start_a_call() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", vec![], true, None)
        .expect("admin");
    let router = app_with_mode(home.clone(), WebMode::Normal);
    let authorization = format!("Bearer {}", token.token);
    for (params, status, code) in [
        (
            json!({"target":null}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"chet","name":"fake identity"}}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"member","group_id":"g_relay"}}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"member","group_id":"g_relay","actor_id":" review "}}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"chet"}, "relay_group_id":"g_relay"}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"chet"}, "application_context":{
                "mode":"persona","id":"test","instructions":"Listen."}}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"target":{"kind":"member","group_id":"g_relay","actor_id":"review"}}),
            StatusCode::SERVICE_UNAVAILABLE,
            "target_unavailable",
        ),
    ] {
        let mut request = json!({"client_session_id":"selected-target", "offer_sdp":"fixture"});
        request
            .as_object_mut()
            .expect("start request")
            .extend(params.as_object().expect("target fields").clone());
        let response = router
            .clone()
            .oneshot(
                Request::post("/api/v1/codex_voice/calls")
                    .header(header::AUTHORIZATION, authorization.as_str())
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(request.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), status, "{params}");
        let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
            .await
            .expect("body");
        let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(body["error"]["code"], code);
    }
    assert_eq!(
        cccc_core::voice_recording_lease::current(&home).expect("voice lease state"),
        json!({})
    );
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_voice_readiness_finds_agy_without_starting_it_or_creating_state() {
    use std::os::unix::fs::PermissionsExt;
    for (linked_profile, agy_present) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
        home.initialize().expect("initialize");
        // Only this directory is on the profile's PATH, so a real agy is never found.
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).expect("fixture PATH");
        let agy = bin.join("agy");
        if agy_present {
            std::fs::write(
                &agy,
                b"#!/bin/sh\nprintf invoked > \"$0.invoked\"\nexit 99\n",
            )
            .expect("agy fixture");
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o700))
                .expect("executable fixture");
        }
        cccc_core::codex_voice_settings::replace_private_environment(
            &home,
            &std::collections::BTreeMap::from([(
                "PATH".into(),
                bin.to_string_lossy().into_owned(),
            )]),
        )
        .expect("isolated PATH");
        let settings = if linked_profile {
            cccc_core::profiles::ProfileStore::new(home.clone())
                .expect("profiles")
                .upsert(
                    json!({"id":"agy-acp","runtime":"antigravity","runtime_mode":"acp","command":["agy"],
                        "env":{"PATH":bin.to_string_lossy()}})
                        .as_object().expect("profile").clone(),
                    None,
                )
                .expect("save profile");
            cccc_contracts::AgentRuntimeSettings {
                profile_id: "agy-acp".into(),
                ..Default::default()
            }
        } else {
            cccc_contracts::AgentRuntimeSettings {
                runtime: cccc_contracts::ActorRuntime::Antigravity,
                runtime_mode: cccc_contracts::RuntimeMode::Acp,
                command: vec!["agy".into()],
                ..Default::default()
            }
        };
        cccc_core::codex_voice_settings::save(&home, &settings).expect("settings");
        let token = AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", vec![], true, None)
            .expect("admin");
        let router = app_with_mode(home.clone(), WebMode::Normal);
        for _ in 0..2 {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/v1/codex_voice/calls/active")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body");
            let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
            assert_eq!(
                body["result"]["readiness"]["analyst_runtime"],
                "antigravity"
            );
            assert_eq!(
                body["result"]["readiness"]["analyst_runtime_available"],
                agy_present
            );
            assert!(
                body["result"]["readiness"]
                    .get("analyst_runtime_setup_required")
                    .is_none()
            );
            assert!(body["result"]["analyst"].is_null());
            assert!(body["result"]["call"].is_null());
        }
        assert!(
            !agy.with_extension("invoked").exists(),
            "readiness GET must not run agy"
        );
        assert!(!home.root().join("runtimes/antigravity-acp").exists());
        assert!(!home.root().join("state/antigravity-acp").exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn optional_acp_voice_readiness_uses_the_selected_cli_for_empty_commands() {
    use cccc_contracts::{ActorRuntime, AgentRuntimeSettings, RuntimeMode};
    use std::{collections::BTreeMap, os::unix::fs::PermissionsExt};

    for (runtime, name, program) in [
        (ActorRuntime::Kiro, "kiro", "kiro-cli"),
        (ActorRuntime::Hermes, "hermes", "hermes"),
        (ActorRuntime::Droid, "droid", "droid"),
    ] {
        for selected_cli_available in [true, false] {
            let temp = tempfile::tempdir().expect("isolated readiness fixture");
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
            home.initialize().expect("initialize");
            let provider_home = temp.path().join("provider");
            let bin = provider_home.join("bin");
            std::fs::create_dir_all(&bin).expect("fixture PATH");
            let executable = bin.join(if selected_cli_available {
                program
            } else {
                "codex"
            });
            std::fs::write(
                &executable,
                b"#!/bin/sh\nprintf invoked > \"$0.invoked\"\nexit 99\n",
            )
            .expect("owned CLI fixture");
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
                .expect("executable fixture");
            let settings = AgentRuntimeSettings {
                runtime,
                runtime_mode: RuntimeMode::Acp,
                command: vec![],
                ..Default::default()
            };
            cccc_core::codex_voice_settings::save(&home, &settings).expect("settings");
            let environment = BTreeMap::from([
                ("PATH".into(), bin.to_string_lossy().into_owned()),
                ("HOME".into(), provider_home.to_string_lossy().into_owned()),
                (
                    "USERPROFILE".into(),
                    provider_home.to_string_lossy().into_owned(),
                ),
                (
                    "CODEX_HOME".into(),
                    provider_home.join("codex").to_string_lossy().into_owned(),
                ),
                (
                    "KIRO_HOME".into(),
                    provider_home.join("kiro").to_string_lossy().into_owned(),
                ),
                (
                    "HERMES_HOME".into(),
                    provider_home.join("hermes").to_string_lossy().into_owned(),
                ),
            ]);
            cccc_core::codex_voice_settings::replace_private_environment(&home, &environment)
                .expect("isolated provider environment");
            let settings_path = home.root().join("settings.yaml");
            let environment_path = home.root().join("state/secrets/codex_voice_analyst.json");
            let saved_settings = std::fs::read(&settings_path).expect("saved settings");
            let saved_environment = std::fs::read(&environment_path).expect("saved environment");
            let token = AccessTokenStore::new(home.clone())
                .expect("tokens")
                .create("admin", vec![], true, None)
                .expect("admin");
            let router = app_with_mode(home.clone(), WebMode::Normal);
            for _ in 0..2 {
                let response = router
                    .clone()
                    .oneshot(
                        Request::builder()
                            .uri("/api/v1/codex_voice/calls/active")
                            .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                            .body(Body::empty())
                            .expect("readiness request"),
                    )
                    .await
                    .expect("readiness response");
                assert_eq!(response.status(), StatusCode::OK);
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .expect("response body");
                let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
                assert_eq!(body["result"]["readiness"]["analyst_runtime"], name);
                assert_eq!(
                    body["result"]["readiness"]["analyst_runtime_available"],
                    selected_cli_available,
                    "{name}: availability must use the selected Runtime, not Codex"
                );
                assert!(body["result"]["analyst"].is_null());
                assert!(body["result"]["call"].is_null());
            }
            assert!(
                !executable.with_extension("invoked").exists(),
                "readiness GET must not run any CLI"
            );
            assert!(std::fs::read(&settings_path).expect("retained settings") == saved_settings);
            assert!(
                std::fs::read(&environment_path).expect("retained environment")
                    == saved_environment
            );
            assert!(
                !home
                    .root()
                    .join("state/codex_voice/analyst-workdir")
                    .exists()
            );
        }
    }
}

#[test]
fn connected_voice_principal_loses_authority_when_its_token_is_revoked() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    let store = AccessTokenStore::new(home.clone()).expect("tokens");
    let token = store.create("admin", vec![], true, None).expect("admin");
    store
        .create("remaining-admin", vec![], true, None)
        .expect("retain another administrator");
    let principal = crate::auth::Principal {
        user_id: token.user_id.clone(),
        allowed_groups: vec![],
        is_admin: true,
        raw_token: token.token.clone(),
    };
    assert!(principal.current_admin(&home).expect("current"));
    store.delete(&token.token_id()).expect("revoke");
    assert!(!principal.current_admin(&home).expect("revoked"));
    assert!(
        principal.is_admin,
        "the initial WebSocket identity alone is insufficient"
    );
}

#[tokio::test]
async fn exhibit_cannot_read_or_mutate_voice_notification_state_even_as_admin() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", vec![], true, None)
        .expect("admin");
    let router = app_with_mode(home.clone(), WebMode::Exhibit);
    for (method, path) in [
        ("GET", "preferences"),
        ("PUT", "preferences"),
        ("GET", "notifications"),
        ("POST", "messages/viewed"),
        ("POST", "calls/fake/notification-output"),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/codex_voice/{path}"))
                    .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert!(
        !home
            .root()
            .join("state/codex_voice/notifications.json")
            .exists()
    );
}

#[tokio::test]
async fn scoped_users_cannot_read_or_mutate_global_voice_notification_state() {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("home");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("scoped", vec!["g_one".into()], false, None)
        .expect("token");
    let router = app_with_mode(home.clone(), WebMode::Normal);
    for (method, path) in [
        ("GET", "preferences"),
        ("PUT", "preferences"),
        ("GET", "notifications"),
        ("POST", "messages/viewed"),
        ("POST", "calls/fake/notification-output"),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/codex_voice/{path}"))
                    .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert!(
        !home
            .root()
            .join("state/codex_voice/notifications.json")
            .exists()
    );
}

#[test]
fn public_voice_payloads_do_not_expose_local_paths_or_codex_commands() {
    let value = info_value(SessionInfo {
        provider: cccc_contracts::codex_voice::VoiceProvider::Codex,
        generation: "voice-1".into(),
        analyst_generation: Some("analyst-1".into()),
        mode: Default::default(),
        voice: "cove".into(),
        connected: true,
        target: Some((
            cccc_contracts::codex_voice::relay::VoiceTargetView::chet(),
            1,
        )),
    });
    let analyst = analyst_info_value(AnalystInfo {
        runtime: cccc_contracts::ActorRuntime::Codex,
        structured: false,
        queued_inputs: 0,
        permissions: vec![],
        progress: String::new(),
        last_error: String::new(),
        manual_task_id: None,
        manual_tasks: vec![],
        generation: "analyst-1".into(),
        tui_ready: true,
        phase: "ready".into(),
        last_result: "done".into(),
        warning: String::new(),
    });

    assert!(value.get("group_id").is_none());
    assert_eq!(value["target"], json!({"kind":"chet","name":"Chet"}));
    assert_eq!(value["target_revision"], 1);
    assert_eq!(analyst["tui_ready"], true);
    for forbidden in ["root", "analyst_thread_id", "analyst_tui_command"] {
        assert!(value.get(forbidden).is_none());
        assert!(analyst.get(forbidden).is_none());
    }
}

#[test]
fn voice_terminal_sizes_are_bounded() {
    assert_eq!(valid_terminal_size(120, 32), Some((120, 32)));
    assert_eq!(valid_terminal_size(9, 32), None);
    assert_eq!(
        parsed_terminal_size(&json!({"cols":144,"rows":40})),
        Some((144, 40))
    );
    assert_eq!(parsed_terminal_size(&json!({"cols":144,"rows":1})), None);
}

#[tokio::test]
async fn admin_can_update_voice_analyst_launch_settings_without_secret_echo() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let authorization = format!("Bearer {}", token.token);
    let router = app_with_mode(home.clone(), WebMode::Normal);
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/codex_voice/analyst-settings")
                .header(header::AUTHORIZATION, &authorization)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "settings":{
                            "runtime":"codex",
                            "command":"codex --profile voice -c 'model=\"gpt-test\"'"
                        },
                        "environment_set":{"OPENAI_API_KEY":"private-value"}
                    })
                    .to_string(),
                ))
                .expect("update request"),
        )
        .await
        .expect("update response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        cccc_core::codex_voice_settings::load(&home)
            .expect("saved settings")
            .command,
        ["codex", "--profile", "voice", "-c", "model=\"gpt-test\""]
    );
    assert_eq!(
        cccc_core::codex_voice_settings::private_environment(&home)
            .expect("saved private environment")
            .get("OPENAI_API_KEY")
            .map(String::as_str),
        Some("private-value")
    );

    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/codex_voice/analyst-settings")
                .header(header::AUTHORIZATION, &authorization)
                .body(Body::empty())
                .expect("settings request"),
        )
        .await
        .expect("settings response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("settings body");
    let text = String::from_utf8(body.to_vec()).expect("UTF-8 settings body");
    assert!(text.contains("OPENAI_API_KEY"));
    assert!(!text.contains("private-value"));

    let response = router
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/codex_voice/analyst-settings")
                .header(header::AUTHORIZATION, authorization)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "settings":{
                            "runtime":"codex",
                            "command":["codex","--profile","voice","-c","model=\"gpt-test\""]
                        },
                        "environment_clear":true
                    })
                    .to_string(),
                ))
                .expect("clear request"),
        )
        .await
        .expect("clear response");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        cccc_core::codex_voice_settings::private_environment(&home)
            .expect("cleared private environment")
            .is_empty()
    );
}

#[tokio::test]
async fn admin_can_recover_from_a_deleted_runtime_profile_binding() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    cccc_core::codex_voice_settings::save(
        &home,
        &cccc_contracts::AgentRuntimeSettings {
            profile_id: "deleted-profile".into(),
            ..Default::default()
        },
    )
    .expect("dangling settings");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let response = app_with_mode(home.clone(), WebMode::Normal)
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/codex_voice/analyst-settings")
                .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "settings":{"runtime":"codex","command":[]}
                    })
                    .to_string(),
                ))
                .expect("recovery request"),
        )
        .await
        .expect("recovery response");
    assert_eq!(response.status(), StatusCode::OK);
    let saved = cccc_core::codex_voice_settings::load(&home).expect("saved settings");
    assert!(saved.profile_id.is_empty());
}
