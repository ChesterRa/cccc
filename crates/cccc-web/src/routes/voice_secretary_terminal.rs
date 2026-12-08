//! Resident Secretary terminal. Process and task ownership stay in the daemon.
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Extension, Query, State};
use axum::response::Response;
use axum::{Router, routing::get};
use serde_json::json;

use super::terminal_ws_admin::{AdminTerminal, AttachQuery, serve};
use crate::{AppState, api::object, auth::Principal};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/voice-secretary/term", get(upgrade))
}

async fn upgrade(
    State(state): State<AppState>,
    Query(query): Query<AttachQuery>,
    Extension(principal): Extension<Principal>,
    ws: WebSocketUpgrade,
) -> Response {
    let terminal = AdminTerminal {
        attach_op: "voice_secretary_terminal_attach",
        attachment_status_op: "voice_secretary_terminal_attachment_status",
        resize_op: "voice_secretary_terminal_resize",
        target: object(json!({"by":"user"})),
        denied: "The Secretary terminal requires an administrator in interactive Web mode.",
        framed_input: false,
    };
    ws.on_upgrade(move |socket| serve(socket, state, query, principal, terminal))
}
