use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use cccc_core::access_tokens::{AccessToken, AccessTokenStore};
use percent_encoding::percent_decode_str;
use serde_json::json;

use crate::AppState;
use crate::routes::access_token_support::{cookie, cookie_name};

#[derive(Debug, Clone)]
pub struct Principal {
    pub user_id: String,
    pub allowed_groups: Vec<String>,
    pub is_admin: bool,
    pub raw_token: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenSource {
    None,
    Bearer,
    Cookie,
    Local,
}

impl Principal {
    /// The user of this computer, without an access token.
    fn local() -> Self {
        Self {
            user_id: "local".into(),
            allowed_groups: Vec::new(),
            is_admin: true,
            raw_token: String::new(),
        }
    }

    fn from_token(token: AccessToken) -> Self {
        Self {
            user_id: token.user_id,
            allowed_groups: token.allowed_groups,
            is_admin: token.is_admin,
            raw_token: token.token,
        }
    }

    pub fn allows(&self, group_id: &str) -> bool {
        self.is_admin || self.allowed_groups.iter().any(|item| item == group_id)
    }

    /// Long-lived administrator work must not outlive a revoked remote token.
    pub(crate) fn current_admin(&self, home: &cccc_core::HomeLayout) -> std::io::Result<bool> {
        if !self.is_admin {
            return Ok(false);
        }
        Ok(self
            .current(home)?
            .is_some_and(|principal| principal.is_admin))
    }

    pub(crate) fn current(&self, home: &cccc_core::HomeLayout) -> std::io::Result<Option<Self>> {
        if self.raw_token.is_empty() {
            return Ok((self.user_id == "local").then(|| self.clone()));
        }
        Ok(AccessTokenStore::new(home.clone())?
            .lookup(&self.raw_token)?
            .filter(|token| token.user_id == self.user_id)
            .map(Self::from_token))
    }

    pub(crate) fn voice_relay_principal(
        &self,
    ) -> cccc_contracts::codex_voice::relay::VoiceRelayPrincipal {
        use cccc_contracts::codex_voice::relay::VoiceRelayPrincipal;
        if self.raw_token.is_empty() {
            VoiceRelayPrincipal::Local
        } else {
            VoiceRelayPrincipal::Administrator {
                user_id: self.user_id.clone(),
                token_id: cccc_core::access_tokens::token_id(&self.raw_token),
            }
        }
    }
}

pub async fn authorize(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    // Explicit bearer clients may connect through host-rewriting proxies.
    // Browser cookies still require source validation, including WebSocket GETs.
    let store = match AccessTokenStore::new(state.home.clone()) {
        Ok(store) => store,
        Err(error) => return auth_store_failure(error),
    };
    let tokens = match store.list() {
        Ok(tokens) => tokens,
        Err(error) => return auth_store_failure(error),
    };
    let has_admin = tokens.iter().any(|token| token.is_admin);
    if is_first_admin_bootstrap(request.method(), request.uri().path())
        && !has_admin
        && !crate::local_browser_auth::allowed(&request)
    {
        return next.run(request).await;
    }
    let secure_cookie = crate::request_origin::is_https(&state, request.headers());
    let session_cookie_name = cookie_name(&state, request.headers());
    let (raw, mut token_source) = request_token(&request, &session_cookie_name);
    let mut principal = match store.lookup(&raw) {
        Ok(Some(token)) => Some(Principal::from_token(token)),
        Ok(None) => None,
        Err(error) => return auth_store_failure(error),
    };
    if principal.is_none()
        && accepts_local_principal(request.method(), request.uri().path())
        && crate::local_browser_auth::allowed(&request)
    {
        token_source = TokenSource::Local;
        principal = Some(Principal::local());
    }
    // Only while the instance has no access tokens: with any, a command uses an administrator's.
    // It comes in the Authorization header alone, so no browser ever sends it by itself.
    if principal.is_none()
        && tokens.is_empty()
        && matches!(token_source, TokenSource::Bearer)
        && !state.web_mode.is_read_only()
        && crate::local_browser_auth::local_command(&request, &raw, &state.runtime_client_key)
    {
        principal = Some(Principal::local());
    }
    if tokens.is_empty() && principal.is_none() {
        if is_public(request.method(), request.uri().path()) {
            return next.run(request).await;
        }
        return failure_text(
            StatusCode::UNAUTHORIZED,
            "bootstrap_required",
            if crate::local_browser_auth::loopback_script_write(&request) {
                "local API writes from scripts require an administrator access token; \
                 agents should use their CCCC MCP or CLI tools"
            } else {
                "remote Web access requires an administrator access token"
            },
        );
    }
    if principal.is_some()
        && !is_public(request.method(), request.uri().path())
        && matches!(token_source, TokenSource::Cookie | TokenSource::Local)
        && (is_unsafe_method(request.method()) || is_websocket_upgrade(&request))
        && !crate::request_origin::cookie_csrf_allowed(&state, request.headers())
    {
        return failure_text(
            StatusCode::FORBIDDEN,
            "csrf_origin_invalid",
            "Cookie-authenticated writes and WebSockets require an allowed Origin or Referer",
        );
    }
    let bootstrap_cookie = principal.as_ref().and_then(|principal| {
        (request.uri().path() == "/api/v1/web_access/session" && !principal.raw_token.is_empty())
            .then(|| cookie(&principal.raw_token, secure_cookie, &session_cookie_name))
    });
    if is_public(request.method(), request.uri().path()) {
        if let Some(principal) = principal {
            request.extensions_mut().insert(principal);
        }
        return with_bootstrap_cookie(next.run(request).await, bootstrap_cookie.as_deref());
    }
    let Some(principal) = principal else {
        return failure_text(
            StatusCode::UNAUTHORIZED,
            "auth_required",
            "valid access token required",
        );
    };
    if requires_admin(request.method(), request.uri().path()) && !principal.is_admin {
        return failure_text(
            StatusCode::FORBIDDEN,
            "admin_required",
            "administrator access required",
        );
    }
    if let Some(group_id) = group_from_path(request.uri().path())
        && !principal.allows(&group_id)
    {
        return failure_text(
            StatusCode::FORBIDDEN,
            "permission_denied",
            "group access denied",
        );
    }
    let query_group = group_from_query(&request);
    if !principal.is_admin
        && (query_group
            .as_ref()
            .is_some_and(|group_id| !principal.allows(group_id))
            || (request.uri().path() == "/api/v1/debug/snapshot" && query_group.is_none()))
    {
        return failure_text(
            StatusCode::FORBIDDEN,
            "permission_denied",
            "group access denied",
        );
    }
    request.extensions_mut().insert(principal);
    with_bootstrap_cookie(next.run(request).await, bootstrap_cookie.as_deref())
}

fn is_websocket_upgrade(request: &Request) -> bool {
    request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

fn with_bootstrap_cookie(mut response: Response, cookie: Option<&str>) -> Response {
    if let Some(cookie) = cookie
        && let Ok(value) = HeaderValue::from_str(cookie)
    {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

fn request_token(request: &Request, cookie_name: &str) -> (String, TokenSource) {
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .unwrap_or("");
    if !bearer.is_empty() {
        return (bearer.into(), TokenSource::Bearer);
    }
    let cookie_prefix = format!("{cookie_name}=");
    let cookie = request
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookies| {
            cookies
                .split(';')
                .find_map(|cookie| cookie.trim().strip_prefix(&cookie_prefix).map(decode_token))
        });
    cookie.map_or_else(
        || (String::new(), TokenSource::None),
        |token| (token, TokenSource::Cookie),
    )
}

fn is_unsafe_method(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn is_first_admin_bootstrap(method: &Method, path: &str) -> bool {
    *method == Method::POST && path == "/api/v1/access-tokens"
}

fn decode_token(value: &str) -> String {
    percent_decode_str(value).decode_utf8_lossy().into_owned()
}

fn is_public(method: &Method, path: &str) -> bool {
    (*method == Method::GET && path == "/api/v1/connect/identity")
        || (*method == Method::POST && path == "/api/v1/connect/frame")
        || (*method == Method::POST && path == "/api/v1/connect/peer")
        || (*method == Method::POST && path == "/api/v1/connect/group-check")
        || matches!(
            path,
            "/api/v1/ping"
                | "/api/v1/health"
                | "/api/v1/ready"
                | "/api/v1/web_access/session"
                | "/api/v1/web_access/exchange"
        )
        || (*method == Method::GET && path == "/api/v1/branding")
        || (matches!(*method, Method::GET | Method::HEAD)
            && path.starts_with("/api/v1/branding/assets/"))
        || !path.starts_with("/api/")
}

fn accepts_local_principal(method: &Method, path: &str) -> bool {
    !is_public(method, path)
        || (matches!(*method, Method::GET | Method::HEAD)
            && matches!(path, "/api/v1/ping" | "/api/v1/web_access/session"))
}

fn requires_admin(method: &Method, path: &str) -> bool {
    path.starts_with("/api/v1/session_nodes")
        || path.starts_with("/api/v1/local_sessions")
        || path.starts_with("/api/v1/chet/")
        || path.starts_with("/api/v1/process-recovery/")
        || path.starts_with("/api/v1/voice/asr/providers")
        || path.starts_with("/api/v1/voice/asr/models")
        || (path.contains("/assistants/voice_secretary/models/") && *method != Method::GET)
        || path.starts_with("/api/v1/voice-secretary/")
        || (path.contains("/assistants/voice_secretary/tasks/") && path.ends_with("/term"))
        || is_group_terminal_path(path)
        || path.starts_with("/api/v1/access-tokens")
        || path.starts_with("/api/v1/actor_profiles")
        || path.starts_with("/api/v1/nomcp/")
        || path.starts_with("/api/v1/web-model/")
        || is_codex_voice_path(path)
        || path.starts_with("/api/v1/space/providers/")
        || path == "/api/v1/mcp"
        || path == "/api/v1/host-status"
        || path.starts_with("/api/v1/observability")
        || path.starts_with("/api/v1/branding")
        || path.starts_with("/api/v1/fs/")
        || path.starts_with("/api/v1/registry/")
        || path.starts_with("/api/v1/membership")
        || path == "/api/v1/connect"
        || path.starts_with("/api/v1/connect/")
        || path.ends_with("/connect/catalog")
        || path.starts_with("/api/v1/remote_access")
        || path.starts_with("/api/v1/update/")
        || path == "/api/v1/debug/tail_logs"
        || path == "/api/v1/debug/clear_logs"
        || path.starts_with("/api/v1/capabilities/allowlist")
        || path == "/api/v1/capabilities/block"
        || path == "/api/v1/capabilities/update"
        || (path == "/api/v1/groups" && *method == Method::POST)
        // Resetting an avatar is the same member edit a Group token may already make by
        // setting one, not a removal.
        || (*method == Method::DELETE
            && group_from_path(path).is_some()
            && !is_actor_avatar_path(path))
        || path.ends_with("/reset")
}

/// `/api/v1/groups/{group}/actors/{actor}/avatar`, and nothing else ending in `/avatar`
/// (a member may be named `avatar`).
fn is_actor_avatar_path(path: &str) -> bool {
    let Some(tail) = path.strip_prefix("/api/v1/groups/") else {
        return false;
    };
    matches!(
        tail.split('/').collect::<Vec<_>>().as_slice(),
        [group, "actors", actor, "avatar"] if !group.is_empty() && !actor.is_empty()
    )
}

/// A Group's own shell runs with this instance's account, so a Group token never reaches it.
fn is_group_terminal_path(path: &str) -> bool {
    path.strip_prefix("/api/v1/groups/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(group, tail)| {
            !group.is_empty() && (tail == "group-terminal" || tail.starts_with("group-terminal/"))
        })
}

fn is_codex_voice_path(path: &str) -> bool {
    path.starts_with("/api/v1/codex_voice/")
}

fn group_from_query(request: &Request) -> Option<String> {
    if !matches!(
        request.uri().path(),
        "/api/v1/debug/snapshot" | "/api/v1/capabilities/overview"
    ) {
        return None;
    }
    request
        .uri()
        .query()?
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (decode_token(key) == "group_id").then(|| decode_token(value))
        })
        .next_back()
        .filter(|group_id| !group_id.is_empty())
}

fn group_from_path(path: &str) -> Option<String> {
    let tail = path.strip_prefix("/api/v1/groups/")?;
    // Axum decodes captured route parameters before the handler sees them.
    // Authorization must compare the same Group identity with the principal.
    let group_id = decode_token(tail.split('/').next()?);
    group_id.starts_with("g_").then_some(group_id)
}

fn auth_store_failure(error: impl std::fmt::Display) -> Response {
    tracing::error!(%error, "failed to read CCCC access token store");
    failure_text(
        StatusCode::INTERNAL_SERVER_ERROR,
        "auth_store_error",
        "access token store is unavailable",
    )
}

fn failure_text(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({"ok":false,"error":{"code":code,"message":message,"details":{}}})),
    )
        .into_response()
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

#[cfg(test)]
mod local_session_access_tests {
    #[test]
    fn local_session_directory_and_creation_require_admin() {
        for path in [
            "/api/v1/local_sessions",
            "/api/v1/local_sessions/conversations",
            "/api/v1/local_sessions/join",
        ] {
            assert!(super::requires_admin(&axum::http::Method::GET, path));
            assert!(super::requires_admin(&axum::http::Method::POST, path));
        }
    }
}
