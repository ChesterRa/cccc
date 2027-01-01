use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cccc_core::access_tokens::{AccessTokenStore, is_last_admin_required};
use serde::Deserialize;
use serde_json::{Value, json};

use super::access_token_support::{
    clean_groups, cookie, cookie_name, error, expired_cookie, mask, server_error, store, valid_id,
};
use crate::AppState;
use crate::auth::Principal;

#[derive(Debug, Deserialize)]
struct CreateBody {
    user_id: String,
    #[serde(default)]
    allowed_groups: Vec<String>,
    #[serde(default)]
    is_admin: bool,
    custom_token: Option<String>,
    bootstrap_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UpdateBody {
    allowed_groups: Option<Vec<String>>,
    is_admin: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ExchangeBody {
    #[serde(default)]
    code: String,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/access-tokens", get(list).post(create))
        .route(
            "/api/v1/access-tokens/{token_id}",
            axum::routing::patch(update).delete(remove),
        )
        .route("/api/v1/access-tokens/{token_id}/reveal", get(reveal))
        .route("/api/v1/web_access/session", get(web_session))
        .route("/api/v1/web_access/exchange", post(exchange))
        .route("/api/v1/web_access/logout", post(logout))
}

async fn list(State(state): State<AppState>) -> Response {
    let store = match store(&state) {
        Ok(store) => store,
        Err(error_value) => return server_error(error_value),
    };
    match store.list() {
        Ok(items) => Json(json!({"ok":true,"result":{"access_tokens":items.iter().map(mask).collect::<Vec<_>>()}})).into_response(),
        Err(error) => server_error(error),
    }
}

async fn create(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    headers: HeaderMap,
    Json(body): Json<CreateBody>,
) -> Response {
    let store = match store(&state) {
        Ok(store) => store,
        Err(error_value) => return server_error(error_value),
    };
    let existing = match store.list() {
        Ok(items) => items,
        Err(error) => return server_error(error),
    };
    let first_admin = !existing.iter().any(|token| token.is_admin);
    if first_admin {
        if !body.is_admin {
            return error(
                StatusCode::BAD_REQUEST,
                "admin_required_first",
                "the first access token must be an administrator",
            );
        }
        let local = principal.as_ref().is_some_and(|value| {
            value.is_admin && value.raw_token.is_empty() && value.user_id == "local"
        });
        let supplied = body.bootstrap_token.as_deref().unwrap_or_default();
        match if local {
            Ok(true)
        } else {
            cccc_core::web_bootstrap::consume_web_bootstrap_token(&state.home, supplied)
        } {
            Ok(true) => {}
            Ok(false) => {
                return error(
                    StatusCode::UNAUTHORIZED,
                    "bootstrap_required",
                    "a valid local Web bootstrap code is required",
                );
            }
            Err(error_value) => return server_error(error_value),
        }
    }
    let groups = clean_groups(body.allowed_groups);
    if !body.is_admin && groups.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "scoped access tokens require at least one group",
        );
    }
    match store.create(
        &body.user_id,
        groups,
        body.is_admin,
        body.custom_token.as_deref(),
    ) {
        Ok(token) => {
            let body = Json(json!({"ok":true,"result":{"access_token":token}}));
            if first_admin {
                let _ = cccc_core::web_bootstrap::ensure_web_bootstrap_token(&state.home);
                let secure = crate::request_origin::is_https(&state, &headers);
                return (
                    [(
                        header::SET_COOKIE,
                        cookie(&token.token, secure, &cookie_name(&state, &headers)),
                    )],
                    body,
                )
                    .into_response();
            }
            body.into_response()
        }
        Err(error_value) => {
            if first_admin {
                let _ = cccc_core::web_bootstrap::ensure_web_bootstrap_token(&state.home);
            }
            error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &error_value.to_string(),
            )
        }
    }
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Response {
    if !valid_id(&id) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid token_id",
        );
    }
    let groups = body.allowed_groups.map(clean_groups);
    let store = match store(&state) {
        Ok(store) => store,
        Err(error_value) => return server_error(error_value),
    };
    let current = match store.list() {
        Ok(tokens) => tokens.into_iter().find(|token| token.token_id() == id),
        Err(error_value) => return server_error(error_value),
    };
    let Some(current) = current else {
        return error(StatusCode::NOT_FOUND, "not_found", "access token not found");
    };
    let next_admin = body.is_admin.unwrap_or(current.is_admin);
    let effective_groups = groups.clone().unwrap_or(current.allowed_groups);
    if !next_admin && effective_groups.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "scoped access tokens require at least one group",
        );
    }
    match store.update(&id, Some(effective_groups), body.is_admin) {
        Ok(Some(token)) => {
            Json(json!({"ok":true,"result":{"access_token":mask(&token)}})).into_response()
        }
        Ok(None) => error(StatusCode::NOT_FOUND, "not_found", "access token not found"),
        Err(error_value) if is_last_admin_required(&error_value) => error(
            StatusCode::BAD_REQUEST,
            "last_admin_required",
            error_value
                .to_string()
                .strip_prefix("last_admin_required: ")
                .unwrap_or("an administrator access token is required"),
        ),
        Err(error_value) => server_error(error_value),
    }
}

async fn remove(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Response {
    if !valid_id(&id) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid token_id",
        );
    }
    let store = match store(&state) {
        Ok(store) => store,
        Err(error_value) => return server_error(error_value),
    };
    match store.delete(&id) {
        Ok(Some(token)) => {
            let remain = store.list().map_or(true, |items| !items.is_empty());
            Json(json!({"ok":true,"result":{"deleted":true,"access_tokens_remain":remain,"deleted_current_session":token.token==principal.raw_token}})).into_response()
        }
        Ok(None) => error(StatusCode::NOT_FOUND, "not_found", "access token not found"),
        Err(error_value) if is_last_admin_required(&error_value) => error(
            StatusCode::BAD_REQUEST,
            "last_admin_required",
            error_value
                .to_string()
                .strip_prefix("last_admin_required: ")
                .unwrap_or("an administrator access token is required"),
        ),
        Err(error_value) => server_error(error_value),
    }
}

async fn reveal(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    if !valid_id(&id) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid token_id",
        );
    }
    let store = match store(&state) {
        Ok(store) => store,
        Err(error_value) => return server_error(error_value),
    };
    match store.list() {
        Ok(tokens) => tokens
            .into_iter()
            .find(|token| token.token_id() == id)
            .map_or_else(
                || error(StatusCode::NOT_FOUND, "not_found", "access token not found"),
                |token| Json(json!({"ok":true,"result":{"token":token.token}})).into_response(),
            ),
        Err(error_value) => server_error(error_value),
    }
}

async fn web_session(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Json<Value> {
    let principal = principal.map(|value| value.0);
    let access_tokens = AccessTokenStore::new(state.home.clone())
        .and_then(|store| store.list())
        .unwrap_or_default();
    let access_token_count = access_tokens.len();
    let bootstrap_required = !access_tokens.iter().any(|token| token.is_admin);
    if bootstrap_required {
        let _ = cccc_core::web_bootstrap::ensure_web_bootstrap_token(&state.home);
    }
    let runtime_visibility = runtime_visibility(&state.home);
    let authenticated = principal.is_some();
    let disclose_details = principal.as_ref().is_some_and(|item| item.is_admin);
    // A user_id is a label that several tokens may share; the token's public ID tells this
    // browser which credential it holds, so page-local state can stay with that credential.
    let token_id = principal
        .as_ref()
        .filter(|item| !item.raw_token.is_empty())
        .map(|item| cccc_core::access_tokens::token_id(&item.raw_token));
    Json(json!({"ok":true,"result":{"web_access_session":{
        "login_active": access_token_count > 0,
        "current_browser_signed_in":authenticated,
        "is_admin":principal.as_ref().is_some_and(|item| item.is_admin),
        "principal_kind":principal.as_ref().map(|item| if item.raw_token.is_empty() {"local"} else {"token"}).unwrap_or("anonymous"),
        "token_id":token_id,
        "access_token_count":if disclose_details {access_token_count}else{0},
        "bootstrap_required":bootstrap_required,
        "can_access_global_settings":bootstrap_required || principal.as_ref().is_some_and(|item| item.is_admin),
        "user_id":principal.map(|item| item.user_id).unwrap_or_default(),
        "runtime_visibility":if authenticated {runtime_visibility}else{json!({})}
    }}}))
}

async fn exchange(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<ExchangeBody>, JsonRejection>,
) -> Response {
    // This public route establishes a session. Require one exact Origin, even
    // when a Referer or an allowed CORS origin would suffice for other writes.
    let Some(origin) = crate::request_origin::served_origin(&state, &headers).filter(|served| {
        headers
            .get_all(header::ORIGIN)
            .iter()
            .map(|value| value.as_bytes())
            .eq([served.as_bytes()])
    }) else {
        return error(
            StatusCode::FORBIDDEN,
            "csrf_origin_invalid",
            "Web login requires a matching Origin",
        );
    };
    let Json(body) = match body {
        Ok(body) => body,
        Err(rejection) => return rejection.into_response(),
    };
    let token_id = match cccc_core::web_login_grants::consume(&state.home, &body.code, &origin) {
        Ok(Some(token_id)) => token_id,
        Ok(None) => {
            return error(
                StatusCode::UNAUTHORIZED,
                "web_login_grant_invalid",
                "Web login link is invalid or expired",
            );
        }
        Err(error_value) => return server_error(error_value),
    };
    let token = match AccessTokenStore::new(state.home.clone()).and_then(|store| store.list()) {
        Ok(tokens) => tokens
            .into_iter()
            .find(|token| token.is_admin && token.token_id() == token_id),
        Err(error_value) => return server_error(error_value),
    };
    let Some(token) = token else {
        return error(
            StatusCode::UNAUTHORIZED,
            "web_login_grant_invalid",
            "Web login link is invalid or expired",
        );
    };
    let session_cookie = cookie(
        &token.token,
        crate::request_origin::is_https(&state, &headers),
        &cookie_name(&state, &headers),
    );
    (
        [
            (header::SET_COOKIE, session_cookie.as_str()),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        crate::api::success(json!({})),
    )
        .into_response()
}

fn runtime_visibility(home: &cccc_core::HomeLayout) -> Value {
    let settings = cccc_core::settings::load(home).unwrap_or_default();
    let visibility = settings
        .observability
        .get("runtime_visibility")
        .and_then(Value::as_object);
    json!({
        "peer_runtime": visibility
            .and_then(|value| value.get("peer_runtime"))
            .and_then(Value::as_str)
            .unwrap_or("visible"),
        "assistant_runtime": visibility
            .and_then(|value| value.get("assistant_runtime"))
            .and_then(Value::as_str)
            .unwrap_or("hidden")
    })
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let cookie = expired_cookie(
        crate::request_origin::is_https(&state, &headers),
        &cookie_name(&state, &headers),
    );
    (
        [(header::SET_COOKIE, cookie)],
        Json(json!({"ok":true,"result":{"signed_out":true}})),
    )
        .into_response()
}
