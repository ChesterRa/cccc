#![cfg(unix)]
mod auth_support;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cccc_contracts::Actor;
use cccc_core::{GroupStore, HomeLayout};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn foreman_route_acts_as_the_user_on_the_group_in_its_path() {
    let (_temp, home, group_id, daemon) = running_home().await;
    let (status, stopped) = post(
        &home,
        format!("/api/v1/groups/{group_id}/stop?by=user"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stopped}");

    // The body cannot name another caller or Group: the path and the user decide.
    let (status, changed) = post(
        &home,
        format!("/api/v1/groups/{group_id}/foreman"),
        Some(json!({"actor_id":"peer","by":"peer","group_id":"g_other"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["result"]["group_id"], group_id);
    assert_eq!(changed["result"]["previous_foreman_id"], "lead");
    assert_eq!(changed["result"]["foreman_id"], "peer");
    assert_eq!(changed["result"]["changed"], true);

    let (status, refused) = post(
        &home,
        format!("/api/v1/groups/{group_id}/foreman"),
        Some(json!({"actor_id":"missing"})),
    )
    .await;
    daemon.0.abort();
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(refused["error"]["code"], "invalid_foreman_target");
}

async fn running_home() -> (tempfile::TempDir, HomeLayout, String, DaemonGuard) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("foreman route", "").expect("group");
    store
        .mutate(&group.group_id, |group| {
            group.actors.push(Actor::new("lead"));
            group.actors.push(Actor::new("peer"));
            Ok(())
        })
        .expect("add members");
    let daemon_home = home.clone();
    let daemon = tokio::spawn(async move {
        cccc_daemon::run(daemon_home).await.expect("daemon");
    });
    for _ in 0..100 {
        if home.daemon_dir().join("ccccd.addr.json").is_file() {
            return (temp, home, group.group_id, DaemonGuard(daemon));
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("daemon did not start");
}

struct DaemonGuard(tokio::task::JoinHandle<()>);

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn post(home: &HomeLayout, path: String, body: Option<Value>) -> (StatusCode, Value) {
    let request = Request::post(&path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .expect("request");
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        auth_support::authenticated_app(home.clone()).oneshot(request),
    )
    .await
    .unwrap_or_else(|_| panic!("request timed out: {path}"))
    .expect("response");
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (status, serde_json::from_slice(&body).expect("json"))
}
