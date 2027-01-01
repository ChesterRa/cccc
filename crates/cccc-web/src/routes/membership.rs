use axum::Router;
use axum::extract::{Extension, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::json;
use std::collections::HashMap;

use crate::AppState;
use crate::api::{ApiError, ApiResult, call, object, success};
use crate::auth::Principal;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/membership", get(state))
        .route("/api/v1/membership/login", post(login))
        .route("/api/v1/membership/login/poll", post(login_poll))
        .route("/api/v1/membership/logout", post(logout))
        .route("/api/v1/membership/reach/on", post(reach_on))
        .route("/api/v1/membership/reach/off", post(reach_off))
        .route("/api/v1/membership/reach/web-login", post(reach_web_login))
}

async fn state(State(state): State<AppState>) -> ApiResult {
    call(&state, "membership_status", object(json!({"by": "user"}))).await
}

async fn login(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    call(
        &state,
        "membership_login",
        object(json!({"by": query.get("by").map(String::as_str).unwrap_or("user")})),
    )
    .await
}

async fn login_poll(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let result = call(
        &state,
        "membership_login_poll",
        object(json!({"by": query.get("by").map(String::as_str).unwrap_or("user")})),
    )
    .await?;
    if result.0["result"]["membership"]["logged_in"] == true {
        let cookie = initialize_local_administrator(&state, &principal, &headers)?;
        return Ok(with_setup_cookie(result, cookie));
    }
    Ok(result.into_response())
}

async fn logout(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    call(
        &state,
        "membership_logout",
        object(json!({"by": query.get("by").map(String::as_str).unwrap_or("user")})),
    )
    .await
}

async fn reach_on(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let cookie = initialize_local_administrator(&state, &principal, &headers)?;
    let result = call(
        &state,
        "membership_reach_on",
        object(json!({"by": query.get("by").map(String::as_str).unwrap_or("user")})),
    )
    .await?;
    Ok(with_setup_cookie(result, cookie))
}

fn initialize_local_administrator(
    state: &AppState,
    principal: &Principal,
    headers: &HeaderMap,
) -> Result<Option<String>, ApiError> {
    if !principal.is_admin || !principal.raw_token.is_empty() || principal.user_id != "local" {
        return Ok(None);
    }
    let membership = cccc_core::membership::load(&state.home)
        .map_err(|error| ApiError::bad(error.to_string()))?;
    if !membership.logged_in
        || membership.disabled
        || membership.device_token.as_deref().unwrap_or("").is_empty()
    {
        return Ok(None);
    }
    let store = cccc_core::access_tokens::AccessTokenStore::new(state.home.clone())
        .map_err(|error| ApiError::bad(error.to_string()))?;
    let token = store
        .ensure_administrator()
        .map_err(|error| ApiError::bad(error.to_string()))?;
    cccc_core::web_bootstrap::ensure_web_bootstrap_token(&state.home)
        .map_err(|error| ApiError::bad(error.to_string()))?;
    Ok(Some(super::access_token_support::cookie(
        &token.token,
        crate::request_origin::is_https(state, headers),
        &super::access_token_support::cookie_name(state, headers),
    )))
}

fn with_setup_cookie(result: axum::Json<serde_json::Value>, cookie: Option<String>) -> Response {
    match cookie {
        Some(cookie) => ([(header::SET_COOKIE, cookie)], result).into_response(),
        None => result.into_response(),
    }
}

async fn reach_off(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    call(
        &state,
        "membership_reach_off",
        object(json!({"by": query.get("by").map(String::as_str).unwrap_or("user")})),
    )
    .await
}

async fn reach_web_login(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult {
    let status = call(&state, "membership_status", object(json!({"by": "user"}))).await?;
    let result = issue_reach_web_login(&state.home, &status.0["result"]["membership"], &principal)?;
    Ok(success(result))
}

fn issue_reach_web_login(
    home: &cccc_core::HomeLayout,
    membership: &serde_json::Value,
    principal: &Principal,
) -> Result<serde_json::Value, ApiError> {
    if !principal.is_admin {
        return Err(ApiError::forbidden("administrator access is required"));
    }
    if membership
        .get("online")
        .and_then(serde_json::Value::as_bool)
        != Some(true)
    {
        return Err(ApiError::unavailable(
            "membership_reach_offline",
            "membership reach is not online",
        ));
    }
    let origin = membership
        .get("hostname")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let store = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .map_err(|error| ApiError::bad(error.to_string()))?;
    let token = if principal.raw_token.is_empty() && principal.user_id == "local" {
        // A direct localhost administrator has no bearer to exchange. Reuse an
        // existing administrator credential; never mint a new long-lived token.
        store
            .list()
            .map_err(|error| ApiError::bad(error.to_string()))?
            .into_iter()
            .find(|token| token.is_admin)
    } else {
        // A remote administrator remains bound to their own credential, even if
        // it was revoked while checking the tunnel. Do not fall back to another.
        store
            .lookup(&principal.raw_token)
            .map_err(|error| ApiError::bad(error.to_string()))?
            .filter(|token| token.is_admin)
    }
    .ok_or_else(|| ApiError::forbidden("an active administrator access token is required"))?;
    let grant = cccc_core::web_login_grants::issue(
        home,
        origin,
        &token.token_id(),
        cccc_core::web_login_grants::DEFAULT_TTL_SECONDS,
    )
    .map_err(|error| ApiError::bad(error.to_string()))?;
    let web_url = format!("{}/ui/#login={}", grant.origin, grant.code);
    Ok(json!({
        "web_url":web_url,
        "expires_at_epoch":grant.expires_at_epoch
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login_code(url: &url::Url) -> &str {
        assert_eq!(url.path(), "/ui/");
        assert!(url.query().is_none());
        let code = url
            .fragment()
            .and_then(|hash| hash.strip_prefix("login="))
            .expect("login fragment");
        assert!(code.starts_with("wlg_") && code.len() == 36);
        code
    }

    #[tokio::test]
    async fn reach_login_from_local_admin_resolves_an_existing_admin_credential() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        let store = cccc_core::access_tokens::AccessTokenStore::new(home.clone()).expect("store");
        let token = store
            .create("owner", Vec::new(), true, None)
            .expect("admin token");
        let principal = Principal {
            user_id: "local".into(),
            allowed_groups: Vec::new(),
            is_admin: true,
            raw_token: String::new(),
        };
        let result = issue_reach_web_login(
            &home,
            &json!({"online":true,"hostname":"https://reach.example"}),
            &principal,
        )
        .expect("login link");
        let url = url::Url::parse(result["web_url"].as_str().expect("URL")).expect("URL");
        let token_id =
            cccc_core::web_login_grants::consume(&home, login_code(&url), "https://reach.example")
                .expect("consume")
                .expect("grant");
        assert_eq!(token_id, token.token_id());
        assert_eq!(store.list().expect("tokens").len(), 1);

        // A supervised loopback Web instance serves the public HTTPS origin through Reach.
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let origin = "https://reach.example";
        let result =
            issue_reach_web_login(&home, &json!({"online":true,"hostname":origin}), &principal)
                .expect("second link");
        let url = url::Url::parse(result["web_url"].as_str().expect("URL")).expect("URL");
        let code = login_code(&url);
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let restart = crate::RestartHandle::new(shutdown.clone(), Default::default());
        let app = crate::app_with_shutdown(
            home,
            shutdown,
            crate::WebMode::Normal,
            Some(std::sync::Arc::new(restart)),
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 8848,
            },
            crate::new_web_runtime_id(),
        )
        .0;
        let request = |source: &str| {
            Request::post("/api/v1/web_access/exchange")
                .header(header::HOST, "127.0.0.1:8848")
                .header("x-forwarded-host", "reach.example")
                .header("x-forwarded-proto", "https")
                .header(header::ORIGIN, source)
                .header(header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(json!({"code":code}).to_string()))
                .expect("request")
        };
        let downgraded = app
            .clone()
            .oneshot(request("http://reach.example"))
            .await
            .expect("response");
        assert_eq!(downgraded.status(), StatusCode::FORBIDDEN);
        assert!(!downgraded.headers().contains_key(header::SET_COOKIE));
        let accepted = app.oneshot(request(origin)).await.expect("response");
        assert_eq!(accepted.status(), StatusCode::OK);
        let cookie = accepted.headers()[header::SET_COOKIE]
            .to_str()
            .expect("cookie");
        assert!(
            cookie.contains(&token.token)
                && cookie.contains("Secure")
                && cookie.contains("HttpOnly")
        );
    }

    #[test]
    fn reach_login_link_contains_only_a_short_lived_exchange_code() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("store")
            .create("admin", Vec::new(), true, Some("acc_admin_secret"))
            .expect("admin");
        let principal = Principal {
            user_id: "admin".into(),
            allowed_groups: Vec::new(),
            is_admin: true,
            raw_token: "acc_admin_secret".into(),
        };
        let result = issue_reach_web_login(
            &home,
            &json!({"online":true,"hostname":"https://reach.example"}),
            &principal,
        )
        .expect("login link");
        let web_url = result["web_url"].as_str().expect("web URL");
        assert!(!web_url.contains(&principal.raw_token));
        let url = url::Url::parse(web_url).expect("URL");
        assert_eq!(url.origin().ascii_serialization(), "https://reach.example");
        let code = login_code(&url);
        assert_eq!(
            cccc_core::web_login_grants::consume(&home, code, "https://reach.example")
                .expect("consume"),
            Some(cccc_core::access_tokens::token_id(&principal.raw_token))
        );
    }

    #[test]
    fn reach_login_never_substitutes_another_token_for_a_revoked_remote_admin() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("store")
            .create("other-admin", Vec::new(), true, None)
            .expect("other admin");
        let principal = Principal {
            user_id: "revoked-admin".into(),
            allowed_groups: Vec::new(),
            is_admin: true,
            raw_token: "acc_revoked".into(),
        };
        let result = issue_reach_web_login(
            &home,
            &json!({"online":true,"hostname":"https://reach.example"}),
            &principal,
        );
        assert!(result.is_err());
        assert!(!home.root().join("web_login_grants.json").exists());
    }
}
