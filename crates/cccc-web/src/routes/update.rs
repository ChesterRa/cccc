//! Attended update: an administrator confirms a version and a mode, the
//! supervising host prepares that update, and this Web closes so the host can
//! finish it. The Web never replaces files itself.

use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiError, ApiResult};
use crate::codex_voice::CodexVoiceSessions;
use crate::codex_voice::restart::VoiceGateError;
use crate::update_hook::{
    AutomaticUpdateAction, UpdateCheckHook, UpdateCheckScope, UpdateHook, UpdateMode,
    UpdateRejection, UpdateRequest, UpdateSource,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/update/status",
            get(status).layer(axum::middleware::map_response(no_store)),
        )
        .route("/api/v1/update/check", post(check))
        .route("/api/v1/update/start", post(start))
        .route("/api/v1/update/automatic", put(set_automatic))
        .route("/api/v1/update/notice/dismiss", post(dismiss_notice))
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Local facts only. Reading them never uses the network, so a page can read
/// them whenever it opens, including when it reconnects after an update.
async fn status(State(state): State<AppState>) -> ApiResult {
    let (checker, hook) = update_services(&state)?;
    Ok(Json(json!({"ok":true,"result":{
        "status":checker.status(),
        "in_place":hook.as_ref().is_some_and(|hook| hook.release_in_place()),
        "install_dir":hook.as_ref().and_then(|hook| hook.install_dir()),
        "local_restart":hook.as_ref().is_some_and(|hook| hook.local_restart())
    }})))
}

#[derive(serde::Deserialize)]
struct AutomaticPreference {
    enabled: bool,
}

async fn set_automatic(
    State(state): State<AppState>,
    Json(body): Json<AutomaticPreference>,
) -> ApiResult {
    change_automatic(&state, AutomaticUpdateAction::SetEnabled(body.enabled)).await
}

#[derive(serde::Deserialize)]
struct DismissNotice {
    version: String,
}

async fn dismiss_notice(
    State(state): State<AppState>,
    Json(body): Json<DismissNotice>,
) -> ApiResult {
    change_automatic(&state, AutomaticUpdateAction::Dismiss(body.version)).await
}

async fn change_automatic(state: &AppState, action: AutomaticUpdateAction) -> ApiResult {
    let (checker, _) = update_services(state)?;
    let automatic = checker.automatic(action).await.map_err(rejected)?;
    Ok(Json(json!({"ok":true,"result":{"automatic":automatic}})))
}

#[derive(Default, serde::Deserialize)]
struct CheckQuery {
    #[serde(default)]
    source: UpdateCheckScope,
}

/// Checks the requested source once. Only a release check uses the network.
async fn check(State(state): State<AppState>, Query(query): Query<CheckQuery>) -> ApiResult {
    let (checker, hook) = update_services(&state)?;
    let check = checker.check(query.source).await;
    // A release check also settles what the instance's own notice offers.
    let automatic = checker.status().automatic;
    Ok(Json(json!({"ok":true,"result":{
        "check":check,
        "automatic":automatic,
        "in_place":hook.as_ref().is_some_and(|hook| hook.release_in_place()),
        "local_restart":hook.as_ref().is_some_and(|hook| hook.local_restart()),
        "release_keep":hook.as_ref().is_some_and(|hook| hook.release_keep())
    }})))
}

/// The host's checker and, when offered, its in-place maintenance handle.
fn update_services(state: &AppState) -> Result<(UpdateCheckHook, Option<UpdateHook>), ApiError> {
    let restart = state.restart.as_ref();
    let checker = restart
        .and_then(|restart| restart.update_checker())
        .ok_or_else(|| {
            ApiError::conflict(
                "update_unavailable",
                "this CCCC process cannot check for updates; run `cccc update --check`",
                json!({}),
            )
        })?;
    Ok((checker, restart.and_then(|restart| restart.update_hook())))
}

async fn start(
    State(state): State<AppState>,
    Extension(principal): Extension<crate::auth::Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    let source = update_source(&body)?;
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .and_then(UpdateMode::parse)
        .ok_or_else(|| ApiError::bad("mode must be keep or restart"))?;
    let restart = state.restart.as_ref().ok_or_else(unavailable)?;
    let transaction = hand_over(
        restart,
        &state.codex_voice,
        UpdateRequest { source, mode },
        || require_current_admin(&state, &principal),
    )
    .await?;
    Ok(Json(json!({"ok":true,"result":{
        "accepted":true,
        "transaction":transaction,
        "mode":mode.as_str()
    }})))
}

/// A published release by its version, or the local program a check offered,
/// by what that check saw. The path is never taken from the request.
fn update_source(body: &Value) -> Result<UpdateSource, ApiError> {
    let text = |name: &str| {
        body.get(name)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| ApiError::bad(format!("{name} is required")))
    };
    // A start without a source names a release, as before there were two.
    match body.get("source").map(Value::as_str) {
        None | Some(Some("release")) => Ok(UpdateSource::Release {
            version: text("version")?,
        }),
        Some(Some("local")) => Ok(UpdateSource::Local {
            token: text("token")?,
            source_id: text("source_id")?,
        }),
        Some(_) => Err(ApiError::bad("source must be release or local")),
    }
}

fn unavailable() -> ApiError {
    ApiError::conflict(
        "update_unavailable",
        "this CCCC process cannot update itself; update it with `cccc update`",
        json!({}),
    )
}

/// The one handoff of an attended update, for the Web's route and for the
/// host's own interface: the host prepares the update while this Web keeps
/// serving, then this Web closes so the host can finish it. `allowed` is
/// asked again after the preparation and after Voice closes, because a
/// preparation can take minutes. Every way out other than the handoff gives
/// the update up, including the caller going away while the host prepares.
pub(crate) async fn hand_over(
    restart: &crate::RestartHandle,
    voice: &std::sync::Arc<CodexVoiceSessions>,
    request: UpdateRequest,
    allowed: impl Fn() -> Result<(), ApiError>,
) -> Result<String, ApiError> {
    let hook = restart.update_hook().ok_or_else(unavailable)?;
    let preparation = hook.begin(request).map_err(rejected)?;
    let reserved = Reserved(Some((&hook, &preparation.transaction)));
    preparation.ready.await.map_err(rejected)?;
    allowed()?;
    // The Web closes for the update, so Voice stops, as it does for a binding
    // change. It does so only now, so a rejected update leaves Voice running.
    voice
        .prepare_web_restart()
        .await
        .map_err(VoiceGateError::into_api_error)?;
    let reopen = ReopenVoice(Some(voice.as_ref()));
    allowed()?;
    restart.request_update().map_err(|error| {
        ApiError::unavailable(
            "update_handoff_failed",
            format!("failed to close the Web for the update: {error}"),
        )
    })?;
    reopen.keep_closed();
    Ok(reserved.hand_over())
}

fn rejected(rejection: UpdateRejection) -> ApiError {
    ApiError::conflict(rejection.code, rejection.message, json!({}))
}

/// A preparation can take minutes. An administrator whose access was revoked
/// meanwhile does not get the update carried out.
fn require_current_admin(
    state: &AppState,
    principal: &crate::auth::Principal,
) -> Result<(), ApiError> {
    let current = principal
        .current_admin(&state.home)
        .map_err(|error| ApiError::unavailable("access_token_store_error", error.to_string()))?;
    if current {
        Ok(())
    } else {
        Err(ApiError::forbidden("administrator access was revoked"))
    }
}

/// Gives the reserved update up unless it was handed over.
struct Reserved<'a>(Option<(&'a UpdateHook, &'a str)>);

impl Reserved<'_> {
    fn hand_over(mut self) -> String {
        self.0
            .take()
            .map(|(_, transaction)| transaction.to_owned())
            .unwrap_or_default()
    }
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        if let Some((hook, transaction)) = self.0 {
            hook.abandon(transaction);
        }
    }
}

/// Reopens Voice unless the update was handed over.
struct ReopenVoice<'a>(Option<&'a CodexVoiceSessions>);

impl ReopenVoice<'_> {
    fn keep_closed(mut self) {
        self.0 = None;
    }
}

impl Drop for ReopenVoice<'_> {
    fn drop(&mut self) {
        if let Some(voice) = self.0 {
            voice.cancel_prepared_restart();
        }
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
