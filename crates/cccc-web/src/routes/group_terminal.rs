//! Each Group's own terminal: a shell in the Group workspace, owned by the
//! daemon. Only this instance's administrator may open, use or close it, in
//! interactive Web mode and outside the Connect workbench.
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Extension, Path, Query, State};
use axum::response::Response;
use axum::{
    Json, Router,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::terminal_ws_admin::{AdminTerminal, AttachQuery, error, serve};
use crate::api::{ApiError, ApiResult, call, object};
use crate::{AppState, auth::Principal};

const DENIED: &str =
    "The Group terminal requires this instance's administrator in interactive Web mode.";

/// A Connect workbench frame tags its Group requests with this; the
/// workbench has no Group terminal.
#[derive(Deserialize)]
struct FrameQuery {
    connect_frame: Option<String>,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/groups/{group_id}/group-terminal", get(status))
        .route(
            "/api/v1/groups/{group_id}/group-terminal/start",
            post(start),
        )
        .route("/api/v1/groups/{group_id}/group-terminal/stop", post(stop))
        .route("/api/v1/groups/{group_id}/group-terminal/ws", get(upgrade))
        .route(
            "/api/v1/groups/{group_id}/group-terminal/invite",
            post(invite),
        )
        .route(
            "/api/v1/groups/{group_id}/group-terminal/end-collab",
            post(end_collab),
        )
        .route(
            "/api/v1/groups/{group_id}/group-terminal/pause",
            post(pause),
        )
        .route("/api/v1/groups/{group_id}/group-terminal/lock", post(lock))
        .route(
            "/api/v1/groups/{group_id}/group-terminal/unlock",
            post(unlock),
        )
        .route(
            "/api/v1/groups/{group_id}/group-terminal/paste-clear",
            post(paste_clear),
        )
}

fn admitted(state: &AppState, principal: &Principal, frame: &FrameQuery) -> bool {
    !state.web_mode.is_read_only()
        && frame.connect_frame.is_none()
        && principal.current_admin(&state.home).unwrap_or(false)
}

fn args(group_id: String) -> Map<String, Value> {
    object(json!({"group_id":group_id,"by":"user"}))
}

async fn status(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
) -> ApiResult {
    if !admitted(&state, &principal, &frame) {
        return Err(ApiError::forbidden(DENIED));
    }
    call(&state, "group_terminal_status", args(group_id)).await
}

async fn start(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    if !admitted(&state, &principal, &frame) {
        return Err(ApiError::forbidden(DENIED));
    }
    let mut args = args(group_id);
    // The daemon validates the size; an invalid one is refused, not replaced.
    for name in ["cols", "rows"] {
        if let Some(value) = body.get(name) {
            args.insert(name.into(), value.clone());
        }
    }
    call(&state, "group_terminal_start", args).await
}

async fn stop(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    if !admitted(&state, &principal, &frame) {
        return Err(ApiError::forbidden(DENIED));
    }
    let mut args = args(group_id);
    if let Some(generation) = body.get("generation") {
        args.insert("generation".into(), generation.clone());
    }
    call(&state, "group_terminal_stop", args).await
}

/// A change to who may use this terminal with the user. Every change names the
/// terminal generation it was made for, so a late click never reaches a
/// reopened shell; the daemon validates each field and answers with the status.
async fn collaborate(
    state: &AppState,
    group_id: String,
    frame: &FrameQuery,
    principal: &Principal,
    body: &Value,
    op: &str,
    fields: &[&str],
) -> ApiResult {
    if !admitted(state, principal, frame) {
        return Err(ApiError::forbidden(DENIED));
    }
    let mut args = args(group_id);
    for name in ["generation"].iter().chain(fields) {
        if let Some(value) = body.get(*name) {
            args.insert((*name).into(), value.clone());
        }
    }
    call(state, op, args).await
}

async fn invite(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_invite";
    collaborate(
        &state,
        group_id,
        &frame,
        &principal,
        &body,
        op,
        &["invitee"],
    )
    .await
}

async fn end_collab(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_end_collab";
    collaborate(&state, group_id, &frame, &principal, &body, op, &[]).await
}

async fn pause(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_pause";
    collaborate(&state, group_id, &frame, &principal, &body, op, &["paused"]).await
}

async fn lock(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_lock_decide";
    let fields = ["request_id", "approve"];
    collaborate(&state, group_id, &frame, &principal, &body, op, &fields).await
}

async fn unlock(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_unlock";
    collaborate(&state, group_id, &frame, &principal, &body, op, &[]).await
}

async fn paste_clear(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let op = "group_terminal_paste_clear";
    collaborate(
        &state,
        group_id,
        &frame,
        &principal,
        &body,
        op,
        &["paste_id"],
    )
    .await
}

async fn upgrade(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(frame): Query<FrameQuery>,
    Query(query): Query<AttachQuery>,
    Extension(principal): Extension<Principal>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.on_upgrade(move |mut socket| async move {
        if frame.connect_frame.is_some() {
            error(&mut socket, "permission_denied", DENIED).await;
            return;
        }
        let terminal = AdminTerminal {
            attach_op: cccc_contracts::group_terminal::ATTACH_OP,
            attachment_status_op: "group_terminal_attachment_status",
            resize_op: "group_terminal_resize",
            target: args(group_id),
            denied: DENIED,
            // The daemon judges and writes each key or paste of this terminal whole.
            framed_input: true,
        };
        serve(socket, state, query, principal, terminal).await;
    })
}
