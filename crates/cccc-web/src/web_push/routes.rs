//! The browser's side of Web Push: read the state, make the key, bind and
//! update or unbind a subscription. Each acts for the signed-in principal
//! only, and endpoints come back only as hashes.

use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cccc_core::access_tokens::{AccessTokenStore, token_id};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

use super::crypto::{CryptoError, ReceiverKeys};
use super::endpoint;
use super::notifier::{COOLDOWN, DELAY, Locale, ScheduleError, SenderState, starting_points};
use super::store::{
    BindError, NewSubscription, NotificationLevel, Owner, PushStore, SetLevelError,
};
use crate::AppState;
use crate::api::{ApiError, ApiResult, success};
use crate::auth::Principal;

// A browser subscription has a 2 KiB endpoint and two short encoded keys.
const MAX_SUBSCRIPTION_BODY: usize = 8 * 1024;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/push/config", get(config))
        .route("/api/v1/push/key", post(key))
        .route("/api/v1/push/test", post(test_notification))
        .route(
            "/api/v1/push/subscription",
            axum::routing::put(bind).patch(set_level).delete(unbind),
        )
        .layer(DefaultBodyLimit::max(MAX_SUBSCRIPTION_BODY))
}

#[derive(Deserialize)]
struct SubscriptionBody {
    endpoint: String,
    keys: SubscriptionKeys,
    application_server_key: String,
    level: Option<NotificationLevel>,
}

#[derive(Deserialize)]
struct SubscriptionKeys {
    p256dh: String,
    auth: String,
}

#[derive(Deserialize)]
struct EndpointBody {
    endpoint: String,
}

#[derive(Deserialize)]
struct LevelBody {
    endpoint: String,
    level: NotificationLevel,
}

fn store(state: &AppState) -> PushStore {
    PushStore::new(state.home.clone())
}

fn unavailable(error: impl std::fmt::Display) -> ApiError {
    tracing::warn!(%error, "Web Push state is unavailable");
    ApiError::unavailable(
        "push_unavailable",
        "notification settings cannot be read or saved",
    )
}

/// The principal a binding belongs to. A token is named by its id and
/// creation time, never stored itself.
fn owner(state: &AppState, principal: &Principal) -> Result<Owner, ApiError> {
    if principal.raw_token.is_empty() {
        return if principal.user_id == "local" {
            Ok(Owner::Local)
        } else {
            Err(ApiError::forbidden("notifications need a signed-in user"))
        };
    }
    let token = AccessTokenStore::new(state.home.clone())
        .and_then(|store| store.lookup(&principal.raw_token))
        .map_err(unavailable)?
        .filter(|token| token.user_id == principal.user_id)
        .ok_or_else(|| ApiError::forbidden("the access token is no longer valid"))?;
    Ok(Owner::Token {
        user_id: token.user_id,
        token_id: token_id(&principal.raw_token),
        created_at: token.created_at,
    })
}

/// The state differs per principal and changes with every bind, so it is
/// never cached.
async fn config(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Response, ApiError> {
    let owner = owner(&state, &principal)?;
    let store = store(&state);
    let vapid_public_key = store.public_key().map_err(unavailable)?;
    let owned = store.owned(&owner).map_err(unavailable)?;
    let subscriptions: Vec<_> = owned.iter().map(|(hash, _)| hash).collect();
    let subscription_levels: BTreeMap<_, _> =
        owned.iter().map(|(hash, level)| (hash, level)).collect();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        success(json!({
            "vapid_public_key": vapid_public_key,
            "subscriptions": subscriptions,
            "subscription_levels": subscription_levels,
            "sender": state.push.state().as_str(),
        })),
    )
        .into_response())
}

/// Make the key the first time a browser asks to subscribe; return it after.
async fn key(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult {
    owner(&state, &principal)?;
    let key = store(&state).ensure_key().map_err(unavailable)?;
    Ok(success(json!({ "vapid_public_key": key })))
}

fn page_origin(state: &AppState, headers: &HeaderMap) -> Result<String, ApiError> {
    // Notification links lead back to the page that subscribed, so its
    // origin must be one this server is reached at.
    crate::request_origin::source_origin(headers)
        .filter(|origin| {
            crate::request_origin::origin_allowed_with_proxy(
                headers,
                origin,
                crate::request_origin::proxy_headers_trusted(state),
            )
        })
        .ok_or_else(|| {
            ApiError::forbidden_code(
                "push_origin_invalid",
                "subscribe from a CCCC page this server is reached at",
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestBody {
    endpoint: String,
    locale: Locale,
}

async fn test_notification(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Json(body): Json<TestBody>,
) -> Result<Response, ApiError> {
    let origin = page_origin(&state, &headers)?;
    let owner = owner(&state, &principal)?;
    let target = store(&state)
        .snapshot()
        .map_err(unavailable)?
        .and_then(|(_, subscriptions)| {
            subscriptions
                .into_iter()
                .find(|s| s.endpoint == body.endpoint && s.owner == owner && s.origin == origin)
        })
        .ok_or_else(subscription_not_found)?;
    let unavailable = || {
        ApiError::unavailable(
            "push_sender_unavailable",
            "a test notification cannot be sent from this server now",
        )
    };
    match state.push.state() {
        SenderState::Here => {}
        SenderState::Elsewhere => {
            return Err(ApiError::unavailable(
                "push_sender_elsewhere",
                "another Web process sends notifications",
            ));
        }
        _ => return Err(unavailable()),
    }
    match state.push.tests.schedule(target, body.locale) {
        Ok(()) => Ok((StatusCode::ACCEPTED, success(json!({
            "accepted":true, "delay_seconds":DELAY.as_secs(), "retry_after_seconds":COOLDOWN.as_secs(),
        }))).into_response()),
        Err(ScheduleError::Unavailable) => Err(unavailable()),
        Err(ScheduleError::Cooldown(seconds)) => Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, seconds.to_string())],
            Json(json!({"ok":false, "error":{
                "code":"push_test_cooldown", "message":"wait before testing this subscription again",
                "details":{"retry_after_seconds":seconds},
            }})),
        ).into_response()),
    }
}

fn subscription_not_found() -> ApiError {
    ApiError::not_found_code(
        "push_subscription_not_found",
        "this browser has no active notification subscription for this account",
    )
}

async fn bind(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Json(body): Json<SubscriptionBody>,
) -> ApiResult {
    let origin = page_origin(&state, &headers)?;
    let owner = owner(&state, &principal)?;
    if state.push.state() == SenderState::Unavailable {
        return Err(ApiError::unavailable(
            "push_sender_unavailable",
            "notifications cannot be sent from this server; see its log",
        ));
    }
    if endpoint::validate(&body.endpoint).is_none() {
        return Err(ApiError::bad_code(
            "push_service_unsupported",
            "this browser's push service is not supported",
            json!({}),
        ));
    }
    let keys = match ReceiverKeys::parse(&body.keys.p256dh, &body.keys.auth) {
        Ok(keys) => keys,
        // This server's own cryptography failing says nothing about the keys.
        Err(CryptoError::Internal) => {
            return Err(ApiError::unavailable(
                "push_sender_unavailable",
                "notifications cannot be prepared on this server right now",
            ));
        }
        Err(_) => {
            return Err(ApiError::bad_code(
                "push_subscription_invalid",
                "the subscription keys are not valid",
                json!({}),
            ));
        }
    };
    // Only what is written after this point is announced to it. A token is
    // read only where it can see, and can still name a deleted Group.
    let visible = (!principal.is_admin).then(|| {
        principal
            .allowed_groups
            .iter()
            .cloned()
            .collect::<HashSet<_>>()
    });
    let since = starting_points(&state.home, visible.as_ref()).map_err(unavailable)?;
    let (p256dh, auth) = keys.encoded();
    let subscription = NewSubscription {
        endpoint: body.endpoint,
        p256dh,
        auth,
        application_server_key: body.application_server_key,
        origin,
        level: body.level,
    };
    match store(&state).bind(subscription, owner, since) {
        Ok(()) => {
            state.push.wake.notify_one();
            Ok(success(json!({ "subscribed": true })))
        }
        Err(BindError::NoKey | BindError::KeyMismatch) => Err(ApiError::conflict(
            "push_key_mismatch",
            "the browser subscribed with a different key; subscribe again",
            json!({}),
        )),
        Err(BindError::Io(error)) => Err(unavailable(error)),
    }
}

async fn set_level(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<LevelBody>,
) -> ApiResult {
    let owner = owner(&state, &principal)?;
    match store(&state).set_level(&body.endpoint, &owner, body.level) {
        Ok(()) => Ok(success(json!({ "updated": true, "level": body.level }))),
        Err(SetLevelError::NotFound) => Err(subscription_not_found()),
        Err(SetLevelError::Io(error)) => Err(unavailable(error)),
    }
}

/// Remove this principal's binding of the endpoint. Whether another
/// principal holds it is not revealed.
async fn unbind(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<EndpointBody>,
) -> ApiResult {
    let owner = owner(&state, &principal)?;
    let removed = store(&state)
        .unbind(&body.endpoint, &owner)
        .map_err(unavailable)?;
    Ok(success(json!({ "removed": removed })))
}

#[cfg(test)]
mod tests;
