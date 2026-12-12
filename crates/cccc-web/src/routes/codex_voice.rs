use axum::Router;
use axum::routing::{delete, get, post};
use serde::Deserialize;

use crate::AppState;

mod delegation_diagnostics;
mod handlers;
mod payload;
mod realtime;
mod targets;
mod terminal;
#[cfg(test)]
mod tests;
mod turn_binding;
mod voice_relay;
mod voice_socket;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/codex_voice/preferences",
            get(handlers::notifications::preferences)
                .put(handlers::notifications::save_preferences),
        )
        .route(
            "/api/v1/codex_voice/messages/viewed",
            post(handlers::notifications::viewed),
        )
        .route(
            "/api/v1/codex_voice/notifications",
            get(handlers::notifications::notifications),
        )
        .route(
            "/api/v1/codex_voice/calls/{generation}/notification-output",
            post(handlers::notifications::prepare_output),
        )
        .route("/api/v1/chet/restart", post(handlers::restart_chet))
        .route("/api/v1/codex_voice/targets", get(handlers::targets))
        .route("/api/v1/codex_voice/calls/active", get(handlers::active))
        .route("/api/v1/codex_voice/calls", post(handlers::start))
        .route(
            "/api/v1/codex_voice/calls/{generation}",
            delete(handlers::stop),
        )
        .route(
            "/api/v1/codex_voice/calls/{generation}/events",
            get(handlers::upgrade),
        )
        .route(
            "/api/v1/codex_voice/analysts/{generation}/terminal",
            get(handlers::upgrade_terminal),
        )
        .route(
            "/api/v1/codex_voice/analysts/{generation}/reset",
            post(handlers::reset_analyst),
        )
        .route(
            "/api/v1/codex_voice/analysts/{generation}/cancel",
            post(handlers::cancel_analyst),
        )
        .route(
            "/api/v1/codex_voice/analysts/{generation}/control",
            post(handlers::structured_control),
        )
        .route(
            "/api/v1/codex_voice/analyst-settings",
            get(handlers::analyst_settings).put(handlers::update_analyst_settings),
        )
}

#[derive(Debug, Deserialize)]
struct TerminalQuery {
    #[serde(default = "terminal_control")]
    mode: String,
    since: Option<u64>,
    #[serde(default)]
    takeover: bool,
    output_flow: Option<String>,
    bootstrap: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

fn terminal_control() -> String {
    "control".into()
}
