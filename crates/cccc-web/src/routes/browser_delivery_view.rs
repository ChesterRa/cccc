use cccc_core::ledger::{
    BROWSER_DELIVERY_DETAILS_RESTRICTED, RESTRICT_BROWSER_DELIVERY_DETAILS,
    restrict_browser_delivery_data, restrict_browser_delivery_status,
};
use serde_json::{Map, Value};

use crate::{AppState, api, auth::Principal, connect_frames::live_access};

pub(super) fn restricted(state: &AppState, principal: &Principal) -> bool {
    state.web_mode.is_read_only() || !principal.is_admin
}

pub(super) fn may_send_diagnostics(
    state: &AppState,
    principal: &Principal,
    frame_id: Option<&str>,
) -> bool {
    live_access(state, principal, frame_id).is_some_and(|current| !restricted(state, &current))
}

pub(super) async fn call(
    state: &AppState,
    principal: &Principal,
    op: &str,
    mut args: Map<String, Value>,
) -> api::ApiResult {
    let restrict = restricted(state, principal);
    args.insert(
        RESTRICT_BROWSER_DELIVERY_DETAILS.into(),
        Value::Bool(restrict),
    );
    let mut response = api::call(state, op, args).await?;
    if restrict {
        restrict_result(&mut response.0["result"]);
    }
    Ok(response)
}

// Web can attach to a daemon that predates the projection flag. Apply the same
// restriction at the HTTP boundary to the known response shapes.
fn restrict_result(result: &mut Value) {
    if let Some(events) = result.get_mut("events").and_then(Value::as_array_mut) {
        for event in events {
            restrict_event(event);
        }
    }
    if let Some(pins) = result.get_mut("pins").and_then(Value::as_array_mut) {
        for pin in pins {
            if let Some(event) = pin.get_mut("event") {
                restrict_event(event);
            }
        }
    }
    if let Some(statuses) = result.get_mut("statuses").and_then(Value::as_object_mut) {
        for status in statuses.values_mut() {
            restrict_status(status, "obligation_status", "web_model_delivery_status");
        }
    }
}

fn restrict_event(event: &mut Value) {
    if let Some(kind) = event.get("kind").and_then(Value::as_str).map(str::to_owned)
        && let Some(data) = event.get_mut("data").and_then(Value::as_object_mut)
    {
        restrict_browser_delivery_data(&kind, data);
    }
    restrict_status(event, "_obligation_status", "_web_model_delivery_status");
}

fn restrict_status(status: &mut Value, obligations_key: &str, browser_key: &str) {
    if let Some(browser) = status.get_mut(browser_key).and_then(Value::as_object_mut) {
        restrict_browser_delivery_status(browser);
    }
    if let Some(obligations) = status
        .get_mut(obligations_key)
        .and_then(Value::as_object_mut)
    {
        for row in obligations.values_mut().filter_map(Value::as_object_mut) {
            // Older receipts do not tell Web which transport wrote their reason.
            if row.remove(BROWSER_DELIVERY_DETAILS_RESTRICTED) != Some(Value::Bool(true)) {
                row.remove("delivery_reason");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use cccc_client::DaemonClient;
    use cccc_contracts::{Actor, DaemonRequest, Event};
    use cccc_core::{GroupStore, HomeLayout, access_tokens::AccessTokenStore, actors, ledger};
    use serde_json::json;
    use tower::ServiceExt;

    #[test]
    fn the_http_boundary_projects_older_daemon_results_without_changing_chat() {
        let receipt = json!({
            "kind":"runtime.delivery",
            "data":{"transport":"web_model_browser","state":"failed","reason":"private-marker"}
        });
        let browser_status = json!({
            "state":"failed","detail":"private-marker","submission_evidence":"message_echo"
        });
        let obligations = json!({
            "old":{"delivery_state":"failed","delivery_reason":"private-marker"},
            "current":{
                "delivery_state":"failed", "delivery_reason":"terminal disconnected",
                (BROWSER_DELIVERY_DETAILS_RESTRICTED):true
            }
        });
        let mut result = json!({
            "events":[receipt, {
                "kind":"web_model.browser_delivery.failed",
                "data":{"target_url":"https://example.invalid/private-marker","actor_id":"peer"}
            }],
            "pins":[{"event":{
                "kind":"chat.message", "data":{"text":"https://example.invalid/user-link"},
                "_web_model_delivery_status":browser_status, "_obligation_status":obligations
            }}],
            "statuses":{"message":{
                "web_model_delivery_status":browser_status, "obligation_status":obligations
            }}
        });
        restrict_result(&mut result);
        let serialized = result.to_string();
        assert!(!serialized.contains("private-marker"));
        assert!(!serialized.contains(BROWSER_DELIVERY_DETAILS_RESTRICTED));
        assert_eq!(result["events"][0]["data"]["state"], "failed");
        assert_eq!(result["events"][1]["data"]["actor_id"], "peer");
        let pinned = &result["pins"][0]["event"];
        assert_eq!(pinned["data"]["text"], "https://example.invalid/user-link");
        assert_eq!(
            pinned["_web_model_delivery_status"]["detail"],
            "message_echo"
        );
        assert_eq!(
            pinned["_obligation_status"]["current"]["delivery_reason"],
            "terminal disconnected"
        );
        assert_eq!(
            result["statuses"]["message"]["obligation_status"]["old"]["delivery_state"],
            "failed"
        );
    }

    #[tokio::test]
    async fn a_cold_exhibit_ledger_status_read_uses_the_restricted_view() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("delivery view", "").expect("group");
        actors::add(&mut group, Actor::new("browser")).expect("actor");
        store.save(&group).expect("save");
        let tokens = AccessTokenStore::new(home.clone()).expect("tokens");
        let admin = tokens
            .create("admin", Vec::new(), true, None)
            .expect("admin");
        let guest = tokens
            .create("guest", vec![group.group_id.clone()], false, None)
            .expect("guest");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let mut message = Event::new("chat.message", &group.group_id);
        message.by = "user".into();
        message.data = api::object(json!({"to":["browser"],"message_mode":"send","text":"hello"}));
        ledger::append(&path, &message).expect("message");
        let mut delivery = Event::new("web_model.browser_delivery.ambiguous", &group.group_id);
        delivery.data = api::object(json!({
            "actor_id":"browser","event_ids":[message.id],"delivery_id":"batch",
            "error":"private-diagnostic-marker","submission_evidence":"composer_occupied"
        }));
        ledger::append(&path, &delivery).expect("delivery");

        let daemon = tokio::spawn(cccc_daemon::run(home.clone()));
        let client = DaemonClient::new(home.clone());
        let ping = DaemonRequest {
            v: 1,
            op: "ping".into(),
            args: Map::new(),
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while !client.call(&ping).await.is_ok_and(|reply| reply.ok) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("daemon ready");

        for (mode, token, may_read_diagnostics) in [
            (crate::WebMode::Normal, &admin, true),
            (crate::WebMode::Normal, &guest, false),
            (crate::WebMode::Exhibit, &admin, false),
        ] {
            let response = crate::app_with_mode(home.clone(), mode)
                .oneshot(
                    Request::post(format!("/api/v1/groups/{}/ledger/statuses", group.group_id))
                        .header("authorization", format!("Bearer {}", token.token))
                        .header("content-type", "application/json")
                        .body(Body::from(json!({"event_ids":[message.id]}).to_string()))
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = to_bytes(response.into_body(), 1024 * 1024)
                .await
                .expect("body");
            let result: Value = serde_json::from_slice(&bytes).expect("JSON");
            let status = &result["result"]["statuses"][&message.id]["web_model_delivery_status"];
            assert_eq!(status["state"], "ambiguous");
            assert_eq!(status["submission_evidence"], "composer_occupied");
            assert_eq!(
                result.to_string().contains("private-diagnostic-marker"),
                may_read_diagnostics
            );
        }
        daemon.abort();
        let _ = daemon.await;
    }
}
