use cccc_contracts::Event;
use serde_json::{Map, Value, json};

pub const BROWSER_DELIVERY_TRANSPORT: &str = "web_model_browser";
pub const RESTRICT_BROWSER_DELIVERY_DETAILS: &str = "restrict_browser_delivery_details";
pub const BROWSER_DELIVERY_DETAILS_RESTRICTED: &str = "browser_delivery_details_restricted";

const BROWSER_DELIVERY_PREFIX: &str = "web_model.browser_delivery.";

/// Persisted submission evidence can be a code or free-form diagnostic text.
pub fn browser_submission_code(value: &str) -> Option<&str> {
    let code = value.trim();
    matches!(
        code,
        "composer_occupied"
            | "message_echo"
            | "conversation_url_changed"
            | "composer_cleared"
            | "generation_started"
            | "staged_draft_changed"
            | "deferred_retry_budget_exhausted"
            | "interrupted_dispatch"
            | "interrupted_browser_turn"
            | "browser_error_after_dispatch_fence"
            | "submit_unverified"
            | "click_dispatch_unknown"
            | "running_without_echo"
    )
    .then_some(code)
}

/// Project a copy of an event for Web readers who may see delivery state.
pub fn restrict_browser_delivery_event(event: &mut Event) {
    restrict_browser_delivery_data(&event.kind, &mut event.data);
}

pub fn has_browser_delivery_diagnostics(event: &Event) -> bool {
    event.kind.starts_with(BROWSER_DELIVERY_PREFIX)
        || (is_browser_receipt(&event.kind, &event.data) && event.data.contains_key("reason"))
}

fn is_browser_receipt(kind: &str, data: &Map<String, Value>) -> bool {
    kind == "runtime.delivery"
        && data.get("transport").and_then(Value::as_str) == Some(BROWSER_DELIVERY_TRANSPORT)
}

pub fn restrict_browser_delivery_data(kind: &str, data: &mut Map<String, Value>) {
    if kind.starts_with(BROWSER_DELIVERY_PREFIX) {
        let evidence = data
            .get("browser")
            .and_then(|browser| browser.get("submission_evidence"))
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| data.get("submission_evidence").and_then(Value::as_str))
            .and_then(browser_submission_code)
            .map(|code| json!(code));
        data.retain(|key, _| {
            matches!(
                key.as_str(),
                "actor_id"
                    | "turn_id"
                    | "event_ids"
                    | "latest_event_id"
                    | "trigger_event_id"
                    | "delivery_id"
                    | "delivery_transport"
            )
        });
        if let Some(evidence) = evidence {
            data.insert("submission_evidence".into(), evidence);
        }
    } else if is_browser_receipt(kind, data) {
        data.remove("reason");
    }
}

pub fn restrict_browser_delivery_status(status: &mut Map<String, Value>) {
    let detail = status
        .remove("submission_evidence")
        .as_ref()
        .and_then(Value::as_str)
        .and_then(browser_submission_code)
        .unwrap_or_default()
        .to_owned();
    status.retain(|key, _| {
        matches!(
            key.as_str(),
            "state" | "actor_id" | "delivery_id" | "updated_at" | "recovery_closed"
        )
    });
    if !detail.is_empty() {
        status.insert("submission_evidence".into(), json!(detail));
    }
    status.insert("detail".into(), json!(detail));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_event_keeps_its_identity_and_a_known_legacy_evidence_code() {
        let mut event = Event::new("web_model.browser_delivery.ambiguous", "g_test");
        event.data = json!({
            "actor_id": "browser",
            "trigger_event_id": "message",
            "delivery_id": "batch",
            "target_url": "https://example.invalid/session-marker",
            "error": "private-diagnostic-marker",
            "browser": {"submission_evidence": "composer_occupied", "url": "private-nested-marker"}
        })
        .as_object()
        .expect("event data")
        .clone();
        let id = event.id.clone();
        restrict_browser_delivery_event(&mut event);
        assert_eq!(event.id, id);
        assert_eq!(
            json!(event.data),
            json!({"actor_id":"browser","trigger_event_id":"message","delivery_id":"batch","submission_evidence":"composer_occupied"})
        );
        event
            .data
            .insert("submission_evidence".into(), json!("private-detail-marker"));
        restrict_browser_delivery_event(&mut event);
        assert!(!event.data.contains_key("submission_evidence"));
    }

    #[test]
    fn only_browser_delivery_receipts_lose_their_diagnostic_reason() {
        for transport in [BROWSER_DELIVERY_TRANSPORT, "pty"] {
            let mut event = Event::new("runtime.delivery", "g_test");
            event.data.insert("transport".into(), json!(transport));
            event
                .data
                .insert("reason".into(), json!("diagnostic-marker"));
            event.data.insert("state".into(), json!("failed"));
            restrict_browser_delivery_event(&mut event);
            assert_eq!(event.data.contains_key("reason"), transport == "pty");
            assert_eq!(event.data.get("state"), Some(&json!("failed")));
        }
    }
}
