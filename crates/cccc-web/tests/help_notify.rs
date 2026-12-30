#![cfg(unix)]
mod auth_support;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use http_body_util::BodyExt;
use serde_json::{Map, Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn changed_help_notifies_only_running_actors() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let created = call(
        &home,
        "group_create_with_scope",
        json!({"title":"help notify","path":project}),
    );
    let group_id = created["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    for actor_id in ["running", "other", "stopped"] {
        call(
            &home,
            "actor_add",
            json!({"group_id":group_id,"actor_id":actor_id,"runtime":"custom","command":["sh"],"role":"peer","by":"user"}),
        );
    }
    for id in ["running", "other"] {
        call(
            &home,
            "actor_start",
            json!({"group_id":group_id,"actor_id":id,"by":"user"}),
        );
    }
    call(
        &home,
        "actor_stop",
        json!({"group_id":group_id,"actor_id":"stopped","by":"user"}),
    );
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    wait_for_daemon(&home).await;
    let app = auth_support::authenticated_app(home.clone());
    let save = async |body: Value| {
        let response = app
            .clone()
            .oneshot(
                Request::put(format!("/api/v1/groups/{group_id}/prompts/help"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let payload: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(payload["result"]["notification_failures"], json!([]));
        payload["result"]["notified_actor_ids"].clone()
    };
    let all = json!(["other", "running"]);
    assert_eq!(
        save(json!({"content":"updated help","by":"user"})).await,
        all
    );
    let note = |actor: &str, text: &str| {
        json!({"by":"user","content":text,"editor_mode":"structured",
            "changed_blocks":[format!("actor:{actor}")]})
    };
    let one = "updated help\n\n## @actor: running\nReview\n";
    assert_eq!(save(note("running", one)).await, json!(["running"]));
    assert_eq!(save(note("running", one)).await, json!([]));
    let both = format!("{one}\n## @actor: stopped\nWait\n");
    assert_eq!(save(note("stopped", &both)).await, json!([]));
    // A stale or inaccurate block hint must not hide a shared change.
    let mixed = both
        .replace("updated help", "new help")
        .replace("Review", "Check");
    assert_eq!(save(note("running", &mixed)).await, all);
    daemon.abort();
    let _ = daemon.await;
    for id in ["running", "other"] {
        call(
            &home,
            "actor_stop",
            json!({"group_id":group_id,"actor_id":id,"by":"user"}),
        );
    }
}

fn call(home: &HomeLayout, op: &str, args: Value) -> Value {
    let response = cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    );
    assert!(response.ok, "{:?}", response.error);
    Value::Object(response.result)
}

async fn wait_for_daemon(home: &HomeLayout) {
    for _ in 0..100 {
        if home.daemon_dir().join("ccccd.addr.json").is_file() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("daemon did not start");
}

cccc_daemon::session_owner_test_entry!();
