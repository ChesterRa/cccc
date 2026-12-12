use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    routing::{get, post},
};
use cccc_core::chet_history::TextRequest;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    api::{self, ApiError, ApiResult, object, success},
    codex_voice::chet_lifecycle::{self, ChetAdmissionGate},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/chet/history", get(history))
        .route("/api/v1/chet/status", get(status))
        .route("/api/v1/chet/start", post(start))
        .route("/api/v1/chet/stop", post(stop))
        .route("/api/v1/chet/inputs", post(submit))
        .route("/api/v1/chet/inputs/{id}", get(find))
        .route(
            "/api/v1/chet/unattended",
            get(unattended).put(update_unattended),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnattendedUpdate {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    before: Option<String>,
    after: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitInput {
    id: Uuid,
    request: TextRequest,
}

fn require_interactive_web(state: &AppState) -> Result<(), ApiError> {
    if state.web_mode.is_read_only() {
        return Err(ApiError::forbidden_code(
            "read_only",
            "The global assistant is not available in read-only Web mode.",
        ));
    }
    Ok(())
}

async fn history(State(state): State<AppState>, Query(query): Query<HistoryQuery>) -> ApiResult {
    require_interactive_web(&state)?;
    api::call(
        &state,
        "chet_history_list",
        object(json!({"by":"user","before":query.before,"after":query.after,"limit":query.limit,"resolve_sources":true})),
    )
    .await
}

async fn find(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult {
    require_interactive_web(&state)?;
    api::call(
        &state,
        "chet_history_find",
        object(json!({"by":"user","id":id,"resolve_sources":true})),
    )
    .await
}

async fn unattended(State(state): State<AppState>) -> ApiResult {
    require_interactive_web(&state)?;
    api::call(&state, "unattended_get", Default::default()).await
}

async fn update_unattended(
    State(state): State<AppState>,
    Json(update): Json<UnattendedUpdate>,
) -> ApiResult {
    require_interactive_web(&state)?;
    api::call(
        &state,
        "unattended_update",
        object(json!({"by":"user","enabled":update.enabled})),
    )
    .await
}

async fn status(State(state): State<AppState>) -> ApiResult {
    require_interactive_web(&state)?;
    Ok(success(
        state
            .codex_voice
            .chet_user_status(&state.home)
            .map_err(ChetAdmissionGate::api_error)?,
    ))
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum StartRequest {
    Ordinary {},
    Fresh { new_session_for: String },
}

async fn start(State(state): State<AppState>, body: Bytes) -> ApiResult {
    require_interactive_web(&state)?;
    let new_session_for = if body.is_empty() {
        None
    } else {
        match serde_json::from_slice::<Option<StartRequest>>(&body)
            .map_err(|_| ApiError::bad("Invalid Chet start request"))?
        {
            Some(StartRequest::Fresh { new_session_for }) => Some(new_session_for),
            Some(StartRequest::Ordinary {}) | None => None,
        }
    };
    // A broken settings file must not permit process recovery or launch.
    chet_lifecycle::manually_stopped(&state.home).map_err(ChetAdmissionGate::api_error)?;
    super::process_recovery::ensure_voice_start_allowed(&state).await?;
    Ok(success(
        state
            .codex_voice
            .start_chet(&state.home, new_session_for)
            .await?,
    ))
}

async fn stop(State(state): State<AppState>) -> ApiResult {
    require_interactive_web(&state)?;
    Ok(success(state.codex_voice.stop_chet(&state.home).await?))
}

fn unknown_registration() -> ApiError {
    ApiError::unavailable(
        "chet_submission_unknown",
        "The input registration could not be confirmed. Review history before trying again.",
    )
}

async fn register(state: &AppState, input: &SubmitInput) -> ApiResult {
    api::call(
        state,
        "chet_history_register",
        object(json!({"by":"user","id":input.id,"request":input.request})),
    )
    .await
}

/// A retry of a known request keeps its original registration even while
/// Chet is stopped. Confirm an existing record through its original writer.
async fn reconcile_refused(
    state: &AppState,
    input: &SubmitInput,
    gate: ChetAdmissionGate,
) -> ApiResult {
    let found = api::call(
        state,
        "chet_history_find",
        object(json!({"by":"user","id":input.id})),
    )
    .await
    .map_err(|_| unknown_registration())?;
    match found.0["result"].get("records") {
        Some(serde_json::Value::Null) => Err(gate.api_error()),
        Some(serde_json::Value::Array(records)) if !records.is_empty() => {
            let existing = register(state, input).await?;
            if existing.0["result"]["registration"] == "existing" {
                Ok(existing)
            } else {
                Err(unknown_registration())
            }
        }
        _ => Err(unknown_registration()),
    }
}

async fn submit(State(state): State<AppState>, Json(input): Json<SubmitInput>) -> ApiResult {
    require_interactive_web(&state)?;
    if input.id.is_nil()
        || input.request.text.trim().is_empty()
        || input.request.text.len() > 64 * 1024
    {
        return Err(ApiError::bad("A nonempty input and ID are required"));
    }
    let epoch = state.codex_voice.chet_epoch();
    if !chet_lifecycle::manually_stopped(&state.home).map_err(ChetAdmissionGate::api_error)? {
        // Both owners must be reconciled before a new Analyst can be launched.
        super::process_recovery::ensure_voice_start_allowed(&state).await?;
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let registration_gate = state.codex_voice.lock_chet_registration().await;
        match chet_lifecycle::manually_stopped(&state.home) {
            Ok(true) => {
                let _ =
                    send.send(reconcile_refused(&state, &input, ChetAdmissionGate::Stopped).await);
                return;
            }
            Err(gate) => {
                let _ = send.send(Err(gate.api_error()));
                return;
            }
            Ok(false) => {
                if state.codex_voice.chet_needs_restart() {
                    let _ = send.send(
                        reconcile_refused(&state, &input, ChetAdmissionGate::RestartRequired).await,
                    );
                    return;
                }
            }
        }
        let registered = register(&state, &input).await;
        drop(registration_gate);
        let dispatch = match &registered {
            Ok(response) => match response.0["result"]["registration"].as_str() {
                Some("inserted") => true,
                Some("existing") => false,
                _ => {
                    let _ = send.send(Err(unknown_registration()));
                    return;
                }
            },
            Err(_) => false,
        };
        let preparation = dispatch.then(|| state.codex_voice.track_chet_preparation(input.id));
        let _ = send.send(registered);
        if dispatch {
            match state
                .codex_voice
                .submit_chet_input(&state.home, input.id, &input.request, epoch)
                .await
            {
                Ok(()) => {}
                Err(crate::codex_voice::ChetSubmitError::NotStarted) => {
                    let saved = api::call(
                        &state,
                        "chet_history_not_started",
                        object(json!({"by":"user","id":Uuid::new_v4(),
                                      "input_id":input.id,"reason":"assistant_unavailable"})),
                    )
                    .await;
                    let confirmed = saved
                        .as_ref()
                        .ok()
                        .and_then(|response| response.0["result"]["registration"].as_str())
                        .is_some_and(|value| matches!(value, "inserted" | "existing"));
                    if !confirmed {
                        state.codex_voice.mark_chet_history_write_failed();
                    }
                }
                Err(crate::codex_voice::ChetSubmitError::Unconfirmed) => {
                    // Do not log the prompt or replay an uncertain delivery.
                    tracing::warn!("Chet input delivery was not confirmed");
                }
            }
        }
        drop(preparation);
    });
    receive
        .await
        .unwrap_or_else(|_| Err(unknown_registration()))
}
