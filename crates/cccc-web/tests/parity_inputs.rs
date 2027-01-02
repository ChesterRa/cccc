#![cfg(unix)]
mod auth_support;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cccc_core::{GroupStore, HomeLayout};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn runtime_switch_and_completion_require_an_administrator_and_writable_web() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home layout");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .create("runtime switch authority", "")
        .expect("group");
    let member = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("token store")
        .create("member", vec![group.group_id.clone()], false, None)
        .expect("member token");
    let path = format!(
        "/api/v1/groups/{}/actors/old/runtime_switch",
        group.group_id
    );
    let body = json!({
        "expected_actor_generation":"generation-1",
        "expected_actor_updated_at":"2026-01-01T00:00:00Z",
        "target":{"kind":"native","source_id":"codex:new","expected_native_session_id":"new"},
        "is_admin":true,
        "by":"user"
    })
    .to_string();
    for suffix in ["", "/complete"] {
        let response = auth_support::authenticated_app(home.clone())
            .oneshot(
                Request::post(format!("{path}{suffix}"))
                    .header(header::AUTHORIZATION, format!("Bearer {}", member.token))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.clone()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            response_json(response).await["error"]["code"],
            "permission_denied"
        );

        let response =
            auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit)
                .oneshot(
                    Request::post(format!("{path}{suffix}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body.clone()))
                        .expect("request"),
                )
                .await
                .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response_json(response).await["error"]["code"], "read_only");
    }
}

#[tokio::test]
async fn runtime_switch_web_route_applies_the_confirmed_target_to_the_daemon() {
    let (_temp, home, group_id, daemon) = running_home("runtime switch route").await;
    let actor = cccc_contracts::Actor::new("worker");
    let expected_generation = cccc_core::actors::generation_identity(&actor);
    let expected_updated_at = actor.updated_at.clone();
    GroupStore::new(home.clone())
        .expect("groups")
        .mutate(&group_id, |group| {
            group.actors.push(actor);
            Ok(())
        })
        .expect("add fixture actor");
    let path = format!("/api/v1/groups/{group_id}/actors/worker/runtime_switch");
    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(&path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "expected_actor_generation":expected_generation,
                        "expected_actor_updated_at":expected_updated_at,
                        "target":{
                            "kind":"managed",
                            "patch":{"runtime":"custom","command":"printf 'hello world'"},
                            "start":false
                        }
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let payload = response_json(response).await;
    assert_eq!(payload["result"]["switched"], true);
    assert_eq!(payload["result"]["completion"], "done");
    assert_eq!(payload["result"]["start"], "stopped");
    let group = GroupStore::new(home.clone())
        .expect("groups")
        .load(&group_id)
        .expect("group");
    assert_eq!(
        group.actors[0].runtime,
        cccc_contracts::ActorRuntime::Custom
    );
    assert_eq!(group.actors[0].command, ["printf", "hello world"]);
    assert!(!group.actors[0].enabled);

    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(format!("{path}/complete"))
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let completion = response_json(response).await;
    assert_eq!(completion["result"]["switched"], false);
    assert_eq!(completion["result"]["completion"], "done");
    shutdown(home, daemon).await;
}

#[tokio::test]
async fn terminal_clear_accepts_actor_id_from_query_without_json_body() {
    let (_temp, home, group_id, daemon) = running_home("terminal clear").await;
    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(format!(
                "/api/v1/groups/{group_id}/terminal/clear?actor_id=missing"
            ))
            .body(Body::empty())
            .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    shutdown(home, daemon).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let payload: Value = serde_json::from_slice(&body).expect("json error response");
    assert_eq!(payload["error"]["code"], "actor_not_found");
}

#[tokio::test]
async fn invalid_refs_json_is_rejected_before_upload_commit() {
    let (_temp, home, group_id, daemon) = running_home("invalid refs").await;
    let boundary = "cccc-invalid-refs";
    let multipart = format!(
        concat!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nhello\r\n",
            "--{boundary}\r\nContent-Disposition: form-data; name=\"refs_json\"\r\n\r\nnot-json\r\n",
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"x.txt\"\r\n",
            "Content-Type: text/plain\r\n\r\npayload\r\n",
            "--{boundary}--\r\n"
        ),
        boundary = boundary,
    );
    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/send_upload"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(multipart))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let payload = response_json(response).await;
    let blob_root = home
        .groups_dir()
        .join(&group_id)
        .join("state")
        .join("blobs");
    let blobs_empty = !blob_root.exists()
        || std::fs::read_dir(blob_root)
            .expect("blob directory")
            .next()
            .is_none();
    shutdown(home, daemon).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(payload["error"]["code"], "invalid_refs");
    assert!(blobs_empty);
}

#[tokio::test]
async fn group_update_http_surface_returns_the_standard_receipt() {
    let (_temp, home, group_id, daemon) = running_home("group update").await;
    let app = auth_support::authenticated_app(home.clone());
    let response = app
        .clone()
        .oneshot(
            Request::put(format!("/api/v1/groups/{group_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"title":"updated title","topic":"updated topic","by":"user"})
                        .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let payload = response_json(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(payload["result"]["group_id"], group_id);
    assert_eq!(payload["result"]["group"]["title"], "updated title");
    assert_eq!(
        payload["result"]["event"]["data"]["patch"],
        json!({"title":"updated title","topic":"updated topic"})
    );

    let no_change = app
        .oneshot(
            Request::put(format!("/api/v1/groups/{group_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"title":null,"by":"user"}"#))
                .expect("request"),
        )
        .await
        .expect("no-change response");
    let no_change_status = no_change.status();
    let no_change = response_json(no_change).await;
    shutdown(home, daemon).await;
    assert_eq!(no_change_status, StatusCode::OK);
    assert_eq!(no_change["result"]["message"], "no changes");
}

#[tokio::test]
async fn capability_install_http_surface_uses_the_canonical_daemon_operation() {
    let (_temp, home, group_id, daemon) = running_home("capability install").await;
    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/capabilities/install"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let payload = response_json(response).await;
    shutdown(home, daemon).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(payload["error"]["code"], "missing_install_target");
}

#[tokio::test]
async fn message_control_http_routes_use_existing_event_operations() {
    let (_temp, home, group_id, daemon) = running_home("message controls").await;
    let app = auth_support::authenticated_app(home.clone());
    let deliver = app
        .clone()
        .oneshot(
            Request::post(format!(
                "/api/v1/groups/{group_id}/messages/missing-event/deliver"
            ))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"actor_ids":["peer-1"]}"#))
            .expect("request"),
        )
        .await
        .expect("response");
    let deliver_status = deliver.status();
    let deliver = response_json(deliver).await;
    let cancel = app
        .oneshot(
            Request::post(format!(
                "/api/v1/groups/{group_id}/messages/missing-event/reply-request/cancel"
            ))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .expect("request"),
        )
        .await
        .expect("response");
    let cancel_status = cancel.status();
    let cancel = response_json(cancel).await;
    shutdown(home, daemon).await;

    assert_eq!(deliver_status, StatusCode::NOT_FOUND);
    assert_eq!(deliver["error"]["code"], "event_not_found");
    assert_eq!(cancel_status, StatusCode::NOT_FOUND);
    assert_eq!(cancel["error"]["code"], "event_not_found");
}

#[tokio::test]
async fn actor_command_uses_shell_quoting_like_python() {
    let (_temp, home, group_id, daemon) = running_home("quoted command").await;
    let response = auth_support::authenticated_app(home.clone())
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/actors"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "actor_id":"quoted",
                        "runtime":"claude",
                        "role":"peer",
                        "command":"claude --model \"model with spaces\""
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let payload = response_json(response).await;
    shutdown(home, daemon).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        payload["result"]["actor"]["command"],
        json!(["claude", "--model", "model with spaces"])
    );
}

#[tokio::test]
async fn actor_profile_links_use_the_authenticated_web_principal() {
    let (_temp, home, group_id, daemon) = running_home("profile link authority").await;
    let profiles = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profiles");
    for (profile_id, owner_id) in [("private", "alice"), ("owned", "bob")] {
        profiles
            .upsert(
                json!({
                    "id":profile_id,
                    "name":profile_id,
                    "scope":"user",
                    "owner_id":owner_id,
                    "runtime":"custom",
                    "command":["/bin/true"]
                })
                .as_object()
                .expect("profile")
                .clone(),
                None,
            )
            .expect("save profile");
    }
    let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create(
            "bob",
            vec![group_id.clone()],
            false,
            Some("profile-link-member-token"),
        )
        .expect("member token");
    let app = cccc_web::app(home.clone());

    let forbidden = app
        .clone()
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/actors"))
                .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "actor_id":"stolen",
                        "profile_id":"private",
                        "profile_scope":"user",
                        "profile_owner":"alice",
                        "enabled":false,
                        "by":"user",
                        "caller_id":"alice",
                        "is_admin":true,
                        "allowed_groups":[]
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let forbidden_status = forbidden.status();
    let forbidden = response_json(forbidden).await;
    assert_eq!(forbidden_status, StatusCode::FORBIDDEN);
    assert_eq!(forbidden["error"]["code"], "permission_denied");

    let owned = app
        .clone()
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/actors"))
                .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "actor_id":"owned",
                        "profile_id":"owned",
                        "profile_scope":"user",
                        "profile_owner":"bob",
                        "enabled":false,
                        "by":"another-actor",
                        "caller_id":"alice",
                        "is_admin":true
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let owned_status = owned.status();
    let owned = response_json(owned).await;
    let relink = app
        .oneshot(
            Request::post(format!("/api/v1/groups/{group_id}/actors/owned"))
                .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "profile_id":"private",
                        "profile_scope":"user",
                        "profile_owner":"alice",
                        "by":"user",
                        "caller_id":"alice",
                        "is_admin":true
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    let relink_status = relink.status();
    let relink = response_json(relink).await;
    shutdown(home, daemon).await;

    assert_eq!(owned_status, StatusCode::OK);
    assert_eq!(owned["result"]["actor"]["profile_owner"], "bob");
    assert_eq!(owned["result"]["event"]["by"], "user");
    assert_eq!(relink_status, StatusCode::FORBIDDEN);
    assert_eq!(relink["error"]["code"], "permission_denied");
}

#[tokio::test]
async fn reply_request_routes_act_as_the_user_within_the_principals_groups() {
    let (_temp, home, group_id, daemon) = running_home("reply requests").await;
    let other = GroupStore::new(home.clone())
        .expect("store")
        .create("another group", "")
        .expect("group");
    cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create(
            "member",
            vec![group_id.clone()],
            false,
            Some("member-token"),
        )
        .expect("member token");
    let app = auth_support::authenticated_app(home.clone());
    let get = |path: String, token: Option<&'static str>| {
        let app = app.clone();
        async move {
            let mut request = Request::get(path);
            if let Some(token) = token {
                request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
            }
            let response = app
                .oneshot(request.body(Body::empty()).expect("request"))
                .await
                .expect("response");
            (response.status(), response_json(response).await)
        }
    };
    let (pending_status, pending) = get(
        format!("/api/v1/groups/{group_id}/reply-requests/pending?limit=10"),
        None,
    )
    .await;
    let (_, admin_summary) = get("/api/v1/reply-requests/summary".into(), None).await;
    let (member_status, member_summary) = get(
        "/api/v1/reply-requests/summary".into(),
        Some("member-token"),
    )
    .await;
    let answer = app
        .clone()
        .oneshot(
            Request::post(format!(
                "/api/v1/groups/{group_id}/messages/missing-event/reply-request/answer"
            ))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"client_id":"c1","answer":{"v":1,"text":"yes"},"by":"lead"}"#,
            ))
            .expect("request"),
        )
        .await
        .expect("response");
    let answer_status = answer.status();
    let exhibit =
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit)
            .oneshot(
                Request::get("/api/v1/reply-requests/summary")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
    let exhibit_status = exhibit.status();
    shutdown(home, daemon).await;

    assert_eq!(pending_status, StatusCode::OK);
    assert_eq!(pending["result"]["total"], 0);
    let groups = |summary: &Value| {
        summary["result"]["groups"]
            .as_array()
            .expect("groups")
            .iter()
            .map(|group| group["group_id"].as_str().expect("id").to_owned())
            .collect::<Vec<_>>()
    };
    assert!(groups(&admin_summary).contains(&other.group_id));
    assert_eq!(member_status, StatusCode::OK);
    assert_eq!(groups(&member_summary), [group_id]);
    assert_eq!(member_summary["result"]["groups"][0]["state"], "fresh");
    // The body cannot choose who answers.
    assert_eq!(answer_status, StatusCode::BAD_REQUEST);
    assert_eq!(exhibit_status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn only_the_displayed_message_is_seen_and_only_for_that_web_reader() {
    let (_temp, home, group, daemon) = running_home("new messages").await;
    let store = GroupStore::new(home.clone()).expect("groups");
    let ledger = store.ledger_path(&group).expect("ledger");
    let other = store.create("unrelated", "").expect("group");
    let tokens = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("tokens");
    let app = auth_support::authenticated_app(home.clone());
    let admin = tokens.create("admin", vec![], true, None).expect("admin");
    let send = |old: bool| {
        let mut event = cccc_contracts::Event::new("chat.message", &group);
        event.by = "worker".into();
        event.data = json!({"message_mode":"send", "to":["user"], "text":"ready"})
            .as_object()
            .expect("data")
            .clone();
        if old {
            event.ts = "2000-01-01T00:00:00Z".into();
        }
        cccc_core::ledger::append(&ledger, &event).expect("message");
        event.id
    };
    let summary = async |token: &str| {
        let request = Request::get("/api/v1/reply-requests/summary")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = response_json(response).await;
        let rows = body["result"]["groups"].as_array().expect("groups");
        rows.iter()
            .find(|row| row["group_id"] == group)
            .expect("visible group")
            .clone()
    };
    let seen = async |token: &str, dest: &str, id: &str| {
        let request = Request::post(format!("/api/v1/groups/{dest}/messages/seen"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"event_id":id,"web_reader":"admin","by":"lead"}).to_string(),
            ))
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("response");
        (response.status(), response_json(response).await)
    };

    send(true);
    assert_eq!(
        summary(&admin.token).await.get("new_message_id"),
        Some(&Value::Null)
    );
    let first = send(false);
    assert_eq!(summary(&admin.token).await["new_message_id"], first);
    let limited = || {
        tokens
            .create("same label", vec![group.clone()], false, None)
            .expect("member")
            .token
    };
    let alice = limited();
    let bob = limited();
    assert_eq!(
        summary(&alice).await.get("new_message_id"),
        Some(&Value::Null)
    );
    let last = send(false);
    assert_eq!(summary(&alice).await["new_message_id"], last);
    assert_eq!(
        seen(&alice, &other.group_id, &last).await.0,
        StatusCode::FORBIDDEN
    );
    let before = std::fs::read(&ledger).expect("ledger");
    assert_eq!(seen(&alice, &group, &last).await.1["result"]["seen"], true);
    assert_eq!(
        summary(&alice).await.get("new_message_id"),
        Some(&Value::Null)
    );
    assert_eq!(summary(&bob).await["new_message_id"], last);
    assert_eq!(
        seen(&admin.token, &group, &first).await.1["result"]["seen"],
        false
    );
    assert_eq!(summary(&admin.token).await["new_message_id"], last);
    assert_eq!(
        seen(&admin.token, &group, &last).await.1["result"]["seen"],
        true
    );
    assert_eq!(
        summary(auth_support::TEST_ADMIN_TOKEN)
            .await
            .get("new_message_id"),
        Some(&Value::Null)
    );
    assert_eq!(std::fs::read(&ledger).expect("ledger"), before);

    let exhibit =
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit);
    let response = exhibit
        .oneshot(
            Request::post(format!("/api/v1/groups/{group}/messages/seen"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"event_id":last}).to_string()))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    // A damaged indicator store must neither hide questions nor be replaced by a write.
    let file = home.root().join("state/user_messages.json");
    std::fs::write(&file, b"{").expect("damage fixture");
    let row = summary(&admin.token).await;
    assert_eq!(row["state"], "fresh");
    assert_eq!(row["pending"], 0);
    assert!(row.get("new_message_id").is_none());
    assert!(!seen(&admin.token, &group, &last).await.0.is_success());
    assert_eq!(std::fs::read(&file).expect("damaged state"), b"{");
    shutdown(home, daemon).await;
}

async fn running_home(
    title: &str,
) -> (
    tempfile::TempDir,
    HomeLayout,
    String,
    tokio::task::JoinHandle<()>,
) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("store")
        .create(title, "")
        .expect("group");
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move {
        cccc_daemon::run(daemon_home).await.expect("daemon");
    });
    for _ in 0..100 {
        if home.daemon_dir().join("ccccd.addr.json").is_file() {
            return (temp, home, group.group_id, daemon);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("daemon did not start");
}

async fn response_json(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&body).expect("json")
}

async fn shutdown(_home: HomeLayout, daemon: tokio::task::JoinHandle<()>) {
    daemon.abort();
    let _ = daemon.await;
}

cccc_daemon::session_owner_test_entry!();

#[tokio::test]
async fn user_steps_are_scoped_and_the_user_can_only_confirm_the_seen_revision() {
    let (_temp, home, group_id, daemon) = running_home("user steps").await;
    let store = GroupStore::new(home.clone()).expect("groups");
    let other = store.create("another", "").expect("other group");
    let mut instruction = cccc_contracts::Event::new("chat.message", &group_id);
    instruction.by = "worker".into();
    instruction.data =
        json!({"message_mode":"send","to":["user"],"text":"Read this on the detail page"})
            .as_object()
            .expect("instruction data")
            .clone();
    cccc_core::ledger::append(
        &store.ledger_path(&group_id).expect("ledger path"),
        &instruction,
    )
    .expect("append instruction");
    cccc_core::context::ContextStore::new(home.clone()).expect("context").sync(&group_id,&[json!({
        "op":"task.create","title":"one step","waiting_on":"user","user_instructions":[instruction.id]
    }).as_object().expect("create operation").clone()],None,"user",false).expect("create task");
    let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("member", vec![group_id.clone()], false, None)
        .expect("scoped token");
    let app = auth_support::authenticated_app(home.clone());
    let auth = format!("Bearer {}", token.token);
    let summary = app
        .clone()
        .oneshot(
            Request::get("/api/v1/reply-requests/summary")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .expect("summary request"),
        )
        .await
        .expect("summary response");
    assert_eq!(summary.status(), StatusCode::OK);
    let data = response_json(summary).await;
    let groups = data["result"]["groups"].as_array().expect("group rows");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["group_id"], group_id);
    assert_eq!(groups[0]["pending"], 0);
    assert_eq!(groups[0]["user_tasks"]["count"], 1);
    assert_eq!(
        groups[0]["user_tasks"]["items"][0]["user_instructions"],
        json!([instruction.id])
    );
    assert!(!data.to_string().contains("detail page"));
    let post = |g: &str, body: Value| {
        Request::post(format!("/api/v1/groups/{g}/tasks/T001/user-step-done"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, &auth)
            .body(Body::from(body.to_string()))
            .expect("confirm request")
    };
    let valid = json!({"if_task_rev":1});
    let other_group = app
        .clone()
        .oneshot(post(&other.group_id, valid.clone()))
        .await
        .expect("other group response");
    assert_eq!(other_group.status(), StatusCode::FORBIDDEN);
    let exhibit =
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit)
            .oneshot(post(&group_id, valid.clone()))
            .await
            .expect("exhibit response");
    assert_eq!(exhibit.status(), StatusCode::FORBIDDEN);
    for invalid in [
        json!({}),
        json!({"if_task_rev":1,"by":"worker"}),
        json!({"if_task_rev":-1}),
    ] {
        let rejected = app
            .clone()
            .oneshot(post(&group_id, invalid))
            .await
            .expect("malformed request response");
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response_json(rejected).await["error"]["code"],
            "invalid_args"
        );
    }
    let ack = app
        .clone()
        .oneshot(post(&group_id, valid.clone()))
        .await
        .expect("confirm response");
    assert_eq!(ack.status(), StatusCode::OK);
    assert_eq!(
        response_json(ack).await["result"],
        json!({"task_id":"T001","rev":2,"notification":"failed"})
    );
    let stale = app
        .oneshot(post(&group_id, valid))
        .await
        .expect("stale response");
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert_eq!(response_json(stale).await["error"]["code"], "task_conflict");
    shutdown(home, daemon).await;
}

#[tokio::test]
async fn snoozes_are_shared_only_inside_the_permitted_group() {
    let (_temp, home, g, daemon) = running_home("snoozes").await;
    let store = GroupStore::new(home.clone()).expect("store");
    let other = store.create("private", "").expect("other group").group_id;
    let app = auth_support::authenticated_app(home.clone());
    let member = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("member", vec![g.clone()], false, None)
        .expect("member");
    let admin = auth_support::TEST_ADMIN_TOKEN;
    let mut event = cccc_contracts::Event::new("chat.message", &g);
    event.by = "peer".into();
    event.data = json!({"to":["user"],"message_mode":"request_reply","text":"Question\nextra",
        "sender_title":"Writer"})
    .as_object()
    .expect("message data")
    .clone();
    cccc_core::ledger::append(&store.ledger_path(&g).expect("ledger path"), &event)
        .expect("append request");
    let send = async |token: &str, group: &str, body: Value| {
        let req = Request::post(format!("/api/v1/groups/{group}/snooze"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .expect("write request");
        let response = app.clone().oneshot(req).await.expect("write response");
        (response.status(), response_json(response).await)
    };
    let read = async |token: &str, path: &str| {
        let req = Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .expect("read request");
        let response = app.clone().oneshot(req).await.expect("read response");
        (response.status(), response_json(response).await)
    };
    let summary = "/api/v1/reply-requests/summary";
    let page = format!("/api/v1/groups/{g}/reply-requests/pending");
    let mut body = json!({"kind":"request","id":event.id,"duration_seconds":10800,"if_until":null});
    let scoped = &member.token;
    assert_eq!(
        send(scoped, &other, body.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        read(
            scoped,
            &format!("/api/v1/groups/{other}/reply-requests/pending?view=now")
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for key in ["web_reader", "by", "group_id", "_cccc_web_binding"] {
        let mut forged = body.clone();
        forged[key] = json!("admin");
        assert_eq!(send(scoped, &g, forged).await.0, StatusCode::BAD_REQUEST);
    }
    let (status, saved) = send(scoped, &g, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(send(admin, &g, body.clone()).await.0, StatusCode::CONFLICT);
    for token in [admin, scoped] {
        let (_, data) = read(token, summary).await;
        let rows = data["result"]["groups"].as_array().expect("visible groups");
        assert_eq!(rows.len(), if token == admin { 2 } else { 1 });
        let row = rows
            .iter()
            .find(|r| r["group_id"] == g)
            .expect("requested group");
        assert_eq!(row["pending"], 1);
        assert_eq!(row["snooze"]["pending"], 0);
        let item = &row["snooze"]["items"][0];
        assert_eq!(item["by_title"], "Writer");
        assert_eq!(item["preview"], "Question");
        assert_eq!(item["until"], saved["result"]["until"]);
        assert_eq!(read(token, &page).await.1["result"]["total"], 1);
        assert_eq!(
            read(token, &format!("{page}?view=now")).await.1["result"]["total"],
            0
        );
    }
    body["if_until"] = saved["result"]["until"].clone();
    body["duration_seconds"] = Value::Null;
    let exhibit =
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit);
    let denied = exhibit
        .oneshot(
            Request::post(format!("/api/v1/groups/{g}/snooze"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .expect("exhibit request"),
        )
        .await
        .expect("exhibit denial");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let (status, wake) = send(admin, &g, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(wake["result"]["until"], Value::Null);
    assert_eq!(
        read(scoped, &format!("{page}?view=now")).await.1["result"]["total"],
        1
    );
    shutdown(home, daemon).await;
}
