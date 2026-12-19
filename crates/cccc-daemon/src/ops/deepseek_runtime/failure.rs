use crate::ops::codex_voice_analyst::sanitize_diagnostic;
use serde_json::{Value, json};

pub(crate) fn normalize_turn_error(error: &Value, private_values: &[String]) -> (Value, bool) {
    let searchable = error.to_string().to_ascii_lowercase();
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let lower = message.to_ascii_lowercase();
    let gateway_unauthorized = lower
        .strip_prefix("internal error: ")
        .unwrap_or(&lower)
        .strip_prefix("turn failed: ")
        .is_some_and(|reason| reason == "unauthorized" || reason.starts_with("401:"));
    if gateway_unauthorized
        || [
            "invalid token",
            "invalid api key",
            "invalid_api_key",
            "incorrect api key",
            "authentication failed",
            "authentication fails",
            "authentication_error",
        ]
        .into_iter()
        .any(|message| searchable.contains(message))
    {
        return (
            json!({
                "code": "credential_rejected",
                "category": "environment",
                "message": "DeepSeek API credential was rejected; update the saved API key and restart the actor"
            }),
            true,
        );
    }
    if searchable.contains("no api key") || searchable.contains("deepseek_api_key") {
        return (
            json!({
                "code": "credential_unavailable",
                "category": "environment",
                "message": "DeepSeek API credential is not configured"
            }),
            true,
        );
    }
    if [
        "context_length_exceeded",
        "context_window_exceeded",
        "context length exceeded",
        "maximum context length",
    ]
    .into_iter()
    .any(|token| searchable.contains(token))
    {
        return (
            json!({
                "code": "context_window_exceeded",
                "category": "context",
                "message": "DeepSeek request exceeded the model context window; restart the actor to create a fresh session"
            }),
            true,
        );
    }
    // Classify nested data above, but publish only a bounded, redacted
    // diagnostic. Opaque provider details can include credentials.
    let diagnostic = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("DeepSeek ACP turn failed");
    (
        json!({"message":sanitize_diagnostic(diagnostic,private_values)}),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::normalize_turn_error;
    use serde_json::json;

    #[test]
    fn only_the_sanitized_message_survives_a_provider_error() {
        let private = vec![
            "long-value".to_owned(),
            "value".to_owned(),
            "12345".to_owned(),
        ];
        let (result, restart) = normalize_turn_error(
            &json!({
                "code": -32603,
                "message": "HTTP 404 from long-value: model not found",
                "data": {"value": ["long-value", 12345]}
            }),
            &private,
        );
        assert!(!restart);
        assert_eq!(
            result["message"],
            "HTTP 404 from [redacted]: model not found"
        );
        assert!(result.get("data").is_none());
        assert!(result.get("code").is_none());
        let (_, restart) = normalize_turn_error(
            &json!({"message":"Internal error: turn failed: Unauthorized tool action"}),
            &[],
        );
        assert!(!restart);
    }

    #[test]
    fn published_failure_diagnostic_redacts_overlapping_credentials_before_bounding() {
        let (error, restart) = normalize_turn_error(
            &json!({"message": format!("Proxy refused Bearer prefix-private-piece-suffix {}", "字".repeat(2000))}),
            &["private-piece".into()],
        );
        assert!(!restart);
        let message = error["message"].as_str().expect("published message");
        assert!(message.starts_with("Proxy refused [redacted] "));
        assert_eq!(message.chars().count(), 1600);
    }
}
