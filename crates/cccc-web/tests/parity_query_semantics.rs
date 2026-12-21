#![cfg(unix)]
mod auth_support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use cccc_contracts::{Actor, Event};
use cccc_core::{GroupStore, HomeLayout, context::ContextStore, ledger};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn query_flags_change_final_actor_ledger_and_context_responses() {
    let (_temp, home, group_id, daemon) = running_home().await;
    let store = GroupStore::new(home.clone()).expect("store");
    store
        .mutate(&group_id, |group| {
            let mut internal = Actor::new("internal-helper");
            internal.internal_kind = Some("helper".into());
            group.actors.push(internal);
            Ok(())
        })
        .expect("add internal actor");
    let mut message = Event::new("chat.message", &group_id);
    message.id = "query-message".into();
    message.by = "user".into();
    message.data.insert("to".into(), json!(["internal-helper"]));
    message.data.insert("text".into(), json!("hello"));
    message.data.insert("message_mode".into(), json!("mail"));
    ledger::append(&store.ledger_path(&group_id).expect("ledger"), &message).expect("append");

    let plain_actors = get(&home, format!("/api/v1/groups/{group_id}/actors")).await;
    let detailed_actors = get(
        &home,
        format!("/api/v1/groups/{group_id}/actors?include_internal=true&include_unread=true"),
    )
    .await;
    let plain_tail = get(
        &home,
        format!("/api/v1/groups/{group_id}/ledger/tail?kind=chat"),
    )
    .await;
    let status_tail = get(
        &home,
        format!(
            "/api/v1/groups/{group_id}/ledger/tail?kind=chat&with_read_status=true&with_obligation_status=true"
        ),
    )
    .await;
    let summary = get(
        &home,
        format!("/api/v1/groups/{group_id}/context?detail=summary&fresh=true"),
    )
    .await;
    let overview = get(
        &home,
        format!("/api/v1/groups/{group_id}/context?detail=overview"),
    )
    .await;
    let task_pages = get(
        &home,
        format!(
            "/api/v1/groups/{group_id}/tasks?statuses=planned,active,done&limit=30&include_index=true"
        ),
    )
    .await;
    let full = get(
        &home,
        format!("/api/v1/groups/{group_id}/context?detail=full&fresh=true"),
    )
    .await;
    let invalid = get(
        &home,
        format!("/api/v1/groups/{group_id}/context?fresh=perhaps"),
    )
    .await;
    daemon.0.abort();

    assert!(actor(&plain_actors, "internal-helper").is_none());
    assert_eq!(
        actor(&detailed_actors, "internal-helper").expect("internal actor")["unread_count"],
        1
    );
    assert!(
        plain_tail["result"]["events"][0]
            .get("_read_status")
            .is_none()
    );
    assert!(status_tail["result"]["events"][0]["_read_status"].is_object());
    assert!(status_tail["result"]["events"][0]["_obligation_status"].is_object());
    assert!(summary["result"].get("board").is_none());
    assert!(overview["result"]["coordination"].get("tasks").is_none());
    assert!(overview["result"].get("tasks_summary").is_none());
    assert_eq!(overview["result"]["tasks_version"], "tasksv:1");
    assert_eq!(task_pages["result"]["pages"]["planned"]["count"], 1);
    assert_eq!(task_pages["result"]["task_index"][0]["id"], "T001");
    assert!(full["result"]["board"].is_object());
    assert_eq!(invalid["status"], 400);
    assert_eq!(invalid["body"]["error"]["code"], "invalid_boolean");
}

#[tokio::test]
async fn missing_group_reads_return_a_resource_error_instead_of_empty_state() {
    let (_temp, home, _group_id, daemon) = running_home().await;
    for path in [
        "/api/v1/groups/g_missing/ledger/tail?kind=chat",
        "/api/v1/groups/g_missing/ledger/search?kind=chat&q=x",
        "/api/v1/groups/g_missing/ledger/window?kind=chat&center=event-missing",
        "/api/v1/groups/g_missing/events/event-missing/read_status",
        "/api/v1/groups/g_missing/context?detail=summary",
        "/api/v1/groups/g_missing/context?detail=overview",
        "/api/v1/groups/g_missing/context?detail=full",
        "/api/v1/groups/g_missing/tasks",
    ] {
        let response = get(&home, path.into()).await;
        assert_eq!(response["status"], 404, "{path}");
        assert_eq!(
            response["body"]["error"]["code"], "group_not_found",
            "{path}"
        );
    }
    daemon.0.abort();
}

#[tokio::test]
async fn only_the_private_member_list_carries_the_manual_start_hint() {
    use cccc_core::deepseek_restart_gate as gate;

    let (_temp, home, group_id, daemon) = running_home().await;
    let member = GroupStore::new(home.clone())
        .expect("store")
        .mutate(&group_id, |group| {
            let mut member = Actor::new("deepseek-peer");
            member.runtime = cccc_contracts::ActorRuntime::Deepseek;
            group.actors.push(member.clone());
            Ok(member)
        })
        .expect("add DeepSeek member");
    gate::record_running_generation(&home, &group_id, &member.id, &member.created_at, "launch")
        .expect("record launch");
    gate::require_manual_restart(
        &home,
        &group_id,
        &member.id,
        &member.created_at,
        "launch",
        "credential_rejected",
    )
    .expect("close gate");

    let path = format!("/api/v1/groups/{group_id}/actors");
    let private = get(&home, path.clone()).await;
    let exhibit = get_from(
        auth_support::authenticated_app_with_mode(home.clone(), cccc_web::WebMode::Exhibit),
        path,
    )
    .await;
    daemon.0.abort();

    let private = actor(&private, "deepseek-peer").expect("private listing");
    assert_eq!(private["running"], false);
    assert_eq!(private["runtime_manual_start_required"], true);
    let exhibit = actor(&exhibit, "deepseek-peer").expect("exhibit listing");
    assert_eq!(exhibit["running"], false);
    assert!(exhibit.get("runtime_manual_start_required").is_none());
}

fn actor<'a>(payload: &'a Value, id: &str) -> Option<&'a Value> {
    payload["result"]["actors"]
        .as_array()?
        .iter()
        .find(|actor| actor["id"] == id)
}

async fn get(home: &HomeLayout, path: String) -> Value {
    get_from(auth_support::authenticated_app(home.clone()), path).await
}

async fn get_from(app: axum::Router, path: String) -> Value {
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        app.oneshot(Request::get(&path).body(Body::empty()).expect("request")),
    )
    .await
    .unwrap_or_else(|_| panic!("request timed out: {path}"))
    .expect("response");
    let status = response.status();
    let body: Value = serde_json::from_slice(
        &response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes(),
    )
    .expect("json");
    if status == StatusCode::OK {
        body
    } else {
        json!({"status":status.as_u16(),"body":body})
    }
}

async fn running_home() -> (tempfile::TempDir, HomeLayout, String, DaemonGuard) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("store")
        .create("query semantics", "")
        .expect("group");
    ContextStore::new(home.clone())
        .expect("contexts")
        .sync(
            &group.group_id,
            &[json!({"op":"task.create","title":"route task"})
                .as_object()
                .cloned()
                .expect("task op")],
            None,
            "user",
            false,
        )
        .expect("seed task");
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

#[tokio::test]
async fn ledger_search_http_forwards_recorded_recipient_and_time_filters() {
    let (_temp, home, group_id, daemon) = running_home().await;
    let store = GroupStore::new(home.clone()).expect("store");
    let mut events: Vec<Event> = serde_json::from_str(include_str!(
        "../../cccc-daemon/tests/fixtures/ledger-search/events.json"
    ))
    .expect("recorded events");
    for event in &mut events {
        event.group_id = group_id.clone();
        ledger::append(&store.ledger_path(&group_id).expect("ledger"), event).expect("append");
    }
    let selected = events
        .iter()
        .filter(|event| {
            event
                .data
                .get("to")
                .and_then(Value::as_array)
                .is_some_and(|to| to.contains(&json!("actor-03")))
        })
        .collect::<Vec<_>>();
    let since = &selected[1].ts;
    let until = &selected[selected.len() - 2].ts;
    let expected = selected
        .iter()
        .filter(|event| event.ts >= *since && event.ts <= *until)
        .map(|event| json!(event.id))
        .collect::<Vec<_>>();
    let response=get(&home,format!("/api/v1/groups/{group_id}/ledger/search?kind=chat&to=actor-03&since_ts={since}&until_ts={until}&limit=200")).await;
    daemon.0.abort();
    assert_eq!(
        response["result"]["events"]
            .as_array()
            .expect("events")
            .iter()
            .map(|e| e["id"].clone())
            .collect::<Vec<_>>(),
        expected
    );
}

#[tokio::test]
async fn ledger_search_http_forwards_exact_task_filter() {
    let (_temp, home, group_id, daemon) = running_home().await;
    let store = GroupStore::new(home.clone()).expect("store");
    let path = store.ledger_path(&group_id).expect("ledger");
    for (id, text) in [("yes", "see (t7)"), ("prefix", "T701")] {
        let mut event = Event::new("chat.message", &group_id);
        event.id = id.into();
        event.by = "user".into();
        event.data.insert("text".into(), json!(text));
        ledger::append(&path, &event).expect("append");
    }
    let mut reply = Event::new("chat.message", &group_id);
    reply.id = "revision".into();
    reply.by = "user".into();
    reply.data.insert("text".into(), json!("new file"));
    reply.data.insert("reply_to".into(), json!("yes"));
    ledger::append(&path, &reply).expect("append reply");
    let url = format!("/api/v1/groups/{group_id}/ledger/search?kind=chat&task_id=T7&limit=1");
    let response = get(&home, url.clone()).await;
    let thread = format!("{url}&q=&include_task_replies=true");
    let latest = get(&home, thread.clone()).await;
    let older = get(&home, format!("{thread}&before=revision")).await;
    let filtered = get(&home, format!("{thread}&by=user")).await;
    let invalid = get(&home, format!("{url}&include_task_replies=maybe")).await;
    daemon.0.abort();
    assert_eq!(response["result"]["events"][0]["id"], "yes");
    assert_eq!(response["result"]["has_more"], false);
    assert!(response["result"].get("include_task_replies").is_none());
    assert_eq!(latest["result"]["include_task_replies"], true);
    assert_eq!(latest["result"]["events"][0]["id"], "revision");
    assert_eq!(latest["result"]["has_more"], true);
    assert_eq!(older["result"]["include_task_replies"], true);
    assert_eq!(older["result"]["events"][0]["id"], "yes");
    assert_eq!(older["result"]["has_more"], false);
    assert_eq!(filtered["status"], 400);
    assert_eq!(invalid["status"], 400);
}

#[tokio::test]
async fn ledger_search_http_forwards_attachment_filter() {
    let (_temp, home, group_id, daemon) = running_home().await;
    let store = GroupStore::new(home.clone()).expect("store");
    let path = store.ledger_path(&group_id).expect("ledger");
    for (id, attachments) in [
        (
            "file",
            json!([{"path":"state/blobs/0123","title":"report.pdf"}]),
        ),
        ("plain", json!([])),
    ] {
        let mut event = Event::new("chat.message", &group_id);
        event.id = id.into();
        event.by = "user".into();
        event.data.insert("text".into(), json!("text"));
        event.data.insert("attachments".into(), attachments);
        ledger::append(&path, &event).expect("append");
    }
    let filtered = get(
        &home,
        format!("/api/v1/groups/{group_id}/ledger/search?kind=chat&has_attachments=true"),
    )
    .await;
    let invalid = get(
        &home,
        format!("/api/v1/groups/{group_id}/ledger/search?kind=chat&has_attachments=maybe"),
    )
    .await;
    daemon.0.abort();
    let ids = filtered["result"]["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| event["id"].clone())
        .collect::<Vec<_>>();
    assert_eq!(ids, [json!("file")]);
    assert_eq!(invalid["status"], 400);
}

cccc_daemon::session_owner_test_entry!();
