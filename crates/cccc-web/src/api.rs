use axum::Json;
use axum::extract::multipart::MultipartError;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use cccc_contracts::DaemonRequest;
use serde_json::{Map, Value, json};

use crate::AppState;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: String,
    message: String,
    details: Value,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl ApiError {
    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub fn bad(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "invalid_request".into(),
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found".into(),
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn not_found_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "permission_denied".into(),
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn forbidden_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn conflict(code: impl Into<String>, message: impl Into<String>, details: Value) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: code.into(),
            message: message.into(),
            details,
        }
    }

    pub fn unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn payload_too_large(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn bad_code(code: impl Into<String>, message: impl Into<String>, details: Value) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: code.into(),
            message: message.into(),
            details,
        }
    }

    pub(crate) fn from_multipart(
        error: MultipartError,
        on_too_large: impl FnOnce() -> Self,
    ) -> Self {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            let mut mapped = on_too_large();
            mapped.status = StatusCode::PAYLOAD_TOO_LARGE;
            mapped
        } else {
            Self::bad(error.to_string())
        }
    }
}

pub(crate) fn format_byte_limit(bytes: usize) -> String {
    const MIB: usize = 1024 * 1024;
    const GIB: usize = 1024 * MIB;
    if bytes > 0 && bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else if bytes > 0 && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"ok":false,"error":{"code":self.code,"message":self.message,"details":self.details}})),
        )
            .into_response()
    }
}

pub type ApiResult = Result<Json<Value>, ApiError>;

pub async fn call(state: &AppState, op: &str, args: Map<String, Value>) -> ApiResult {
    let response = state
        .client
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args,
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, op, "CCCC Web could not reach the daemon");
            ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "daemon_unavailable".into(),
                message: "CCCC daemon unavailable".into(),
                details: json!({}),
            }
        })?;
    if response.ok {
        let mut result = response.result;
        if let Some(group) = result.get_mut("group").and_then(Value::as_object_mut) {
            // Group responses from an older daemon may still carry browser diagnostics.
            group.remove(cccc_core::actors::WEB_MODEL_BROWSER_TARGETS_KEY);
        }
        return Ok(Json(json!({"ok":true,"result":result})));
    }
    let error = response.error.map_or_else(
        || {
            (
                "daemon_error".into(),
                "daemon operation failed".into(),
                Map::new(),
            )
        },
        |error| (error.code, error.message, error.details),
    );
    let status = if error.0 == "process_recovery_unavailable" {
        StatusCode::SERVICE_UNAVAILABLE
    } else if matches!(error.0.as_str(), "foreman_not_found" | "foreman_not_unique") {
        StatusCode::BAD_REQUEST
    } else if error.0.contains("not_found") {
        StatusCode::NOT_FOUND
    } else if error.0.contains("permission") {
        StatusCode::FORBIDDEN
    } else if error.0 == "process_recovery_changed"
        || error.0.ends_with("_busy")
        || error.0.ends_with("_conflict")
        || error.0.ends_with("_lease_lost")
    {
        StatusCode::CONFLICT
    } else if error.0.starts_with("session_node_") {
        // Device-session state, gateway or relay that this computer cannot provide right now.
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::BAD_REQUEST
    };
    Err(ApiError {
        status,
        code: error.0,
        message: error.1,
        details: Value::Object(error.2),
    })
}

pub fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}
pub fn success(value: Value) -> Json<Value> {
    Json(json!({"ok":true,"result":value}))
}
pub fn body_object(body: Value) -> Result<Map<String, Value>, ApiError> {
    body.as_object()
        .cloned()
        .ok_or_else(|| ApiError::bad("JSON object body required"))
}
