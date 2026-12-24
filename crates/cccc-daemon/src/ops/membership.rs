use super::operation::{Operation, Policy::RemoteAccess};
use cccc_contracts::DaemonRequest;
use cccc_core::access_tokens::AccessTokenStore;
use cccc_core::{HomeLayout, cloudflared, membership, settings};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use super::membership_account::{
    AccountClient, AccountError, DeviceConnection, canonical_reach_hostname,
};
use super::membership_cloudflared::{self, RuntimeError};
use crate::dispatch::{OpError, OpResult, bool_arg, object, string_arg};

#[path = "membership/web_runtime.rs"]
mod web_runtime;
pub(crate) use web_runtime::validated_live_web_binding;
pub use web_runtime::web_bearer;
#[path = "membership/restore.rs"]
mod restore;
pub(crate) use restore::ReachRestore;

struct PublicUrls {
    hostname: Option<String>,
    web: Option<String>,
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "membership_status" => Operation::new(RemoteAccess, status),
        "membership_login" => Operation::new(RemoteAccess, login),
        "membership_login_poll" => Operation::new(RemoteAccess, login_poll),
        "membership_logout" => Operation::new(RemoteAccess, logout),
        "membership_reach_install" => Operation::new(RemoteAccess, reach_install),
        "membership_reach_on" => Operation::new(RemoteAccess, reach_on),
        "membership_reach_off" => Operation::new(RemoteAccess, reach_off),
        _ => return None,
    })
}

fn status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    let (connection, account_reachable) = refresh_cut_from_account(home)?;
    let mut payload = status_payload(home)?;
    let body = &mut payload["membership"];
    if body["reach_status"] == "unknown" && body["reach_enabled"] == true {
        let status = match connection {
            Some(DeviceConnection::Online) => "online",
            Some(DeviceConnection::Offline | DeviceConnection::NotStarted) => "offline",
            Some(DeviceConnection::Unknown) | None => "unknown",
        };
        body["reach_status"] = json!(status);
        body["online"] = json!(status == "online");
    }
    if let Some(account_reachable) = account_reachable {
        body["account_reachable"] = Value::Bool(account_reachable);
    }
    body["checked_at"] = json!(cccc_contracts::utc_now());
    object(payload)
}

fn login(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    let existing = membership::load(home).map_err(OpError::io)?;
    if existing.logged_in && existing.device_token.is_some() {
        return object(status_payload(home)?);
    }
    if existing
        .pending_login
        .as_ref()
        .and_then(Value::as_object)
        .is_some_and(|pending| !pending_expired(pending))
    {
        return object(status_payload(home)?);
    }
    let origin = requested_account_origin(request).map_err(|error| account_fail(home, error))?;
    let client = AccountClient::new(&origin).map_err(|error| account_fail(home, error))?;
    let started = client
        .start_device_login()
        .map_err(|error| account_fail(home, error))?;
    let expires_at = Utc::now() + chrono::Duration::seconds(started.expires_in as i64);
    membership::update(home, |state| {
        state.account_origin = Some(origin.clone());
        state.pending_login = Some(json!({
            "device_code":started.device_code,
            "user_code":started.user_code,
            "verification_uri":started.verification_uri,
            "verification_uri_complete":started.verification_uri_complete,
            "interval":started.interval,
            "expires_at":expires_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            "account_origin":origin,
        }));
        state.last_error = None;
        Ok(())
    })
    .map_err(OpError::io)?;
    object(status_payload(home)?)
}

fn login_poll(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    let state = membership::load(home).map_err(OpError::io)?;
    if state.logged_in && state.device_token.is_some() {
        if !state.disabled
            && state
                .device_token
                .as_ref()
                .is_some_and(|token| !token.is_empty())
        {
            prepare_administrator_access(home)?;
        }
        return object(status_payload(home)?);
    }
    let pending = state.pending_login.as_ref().and_then(Value::as_object);
    if pending.is_none_or(pending_expired) {
        return fail(
            home,
            "membership_network",
            "device code expired; run `cccc login` again",
        );
    }
    let pending = pending.expect("pending login was checked");
    let device_code = text(pending, "device_code", "");
    let origin = bound_account_origin(&state).map_err(|error| account_fail(home, error))?;
    let client = AccountClient::new(&origin).map_err(|error| account_fail(home, error))?;
    match client.poll_device_login(&device_code) {
        Ok(grant) => {
            let device_token = grant.device_token.clone();
            membership::update(home, |state| {
                state.logged_in = true;
                state.account_label = None;
                state.account_origin = Some(origin.clone());
                state.device_id = Some(grant.device_id);
                state.device_token = Some(grant.device_token);
                if grant.hostname.is_some() {
                    state.hostname = grant.hostname;
                }
                state.pending_login = None;
                state.disabled = false;
                state.last_error = None;
                Ok(())
            })
            .map_err(OpError::io)?;
            // Only a newly granted device receives an initial name. Repeated
            // polling and reconnects must preserve the account's chosen name.
            if let Some(name) = initial_instance_name()
                && let Err(error) = client.rename_device(&device_token, &name)
            {
                tracing::warn!(code = %error.code, "Initial instance name was not saved; it can be edited in Account settings");
            }
            prepare_administrator_access(home)?;
        }
        Err(error) if error.retryable => {
            if error.retry_after_delta > 0 {
                membership::update(home, |state| {
                    if let Some(pending) =
                        state.pending_login.as_mut().and_then(Value::as_object_mut)
                    {
                        let interval = integer(pending, "interval", 5).max(1);
                        pending.insert(
                            "interval".into(),
                            Value::from(interval + error.retry_after_delta),
                        );
                    }
                    state.last_error = None;
                    Ok(())
                })
                .map_err(OpError::io)?;
            }
        }
        Err(error) => {
            if error.terminal_authorization {
                membership::update(home, |state| {
                    let matches_attempt = state
                        .pending_login
                        .as_ref()
                        .and_then(Value::as_object)
                        .is_some_and(|current| text(current, "device_code", "") == device_code);
                    if matches_attempt {
                        state.pending_login = None;
                    }
                    Ok(())
                })
                .map_err(OpError::io)?;
            }
            return Err(account_fail(home, error));
        }
    }
    object(status_payload(home)?)
}

pub(super) fn initial_instance_name() -> Option<String> {
    #[cfg(unix)]
    let hostname = nix::unistd::gethostname()
        .ok()?
        .to_string_lossy()
        .into_owned();
    #[cfg(not(unix))]
    let hostname = std::env::var("COMPUTERNAME").ok()?;
    let name = hostname.trim();
    if name.is_empty()
        || name.encode_utf16().count() > 60
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    Some(name.to_owned())
}

// This runs only after an explicit user login grant/replay, including the CLI.
// Status and background directory refresh never initialize Web credentials.
fn prepare_administrator_access(home: &HomeLayout) -> Result<(), OpError> {
    AccessTokenStore::new(home.clone())
        .and_then(|store| store.ensure_administrator())
        .map_err(OpError::io)?;
    cccc_core::web_bootstrap::ensure_web_bootstrap_token(home).map_err(OpError::io)?;
    Ok(())
}

fn logout(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    let state = membership::load(home).map_err(OpError::io)?;
    let remote = settings::load(home).map_err(OpError::io)?.remote_access;
    membership_cloudflared::stop(home).map_err(runtime_error)?;
    let remote_url = text(&remote, "web_public_url", "");
    let retires_reach = text(&remote, "provider", "off") == "reach"
        || state.hostname.as_deref().is_some_and(|hostname| {
            !remote_url.is_empty()
                && hostname.trim_end_matches('/') == remote_url.trim_end_matches('/')
        });
    // A failed remote retirement keeps its credentials for retry, but must not
    // let background recovery undo the local stop the user just requested.
    if retires_reach && boolean(&remote, "enabled", false) {
        save_reach_disabled(home)?;
    }
    if let (Some(origin), Some(token)) = (
        bound_account_origin(&state).ok(),
        state
            .device_token
            .as_deref()
            .filter(|token| !token.is_empty()),
    ) {
        let client = AccountClient::new(&origin).map_err(|error| account_fail(home, error))?;
        if let Err(error) = client.disable_device(token)
            && !matches!(
                error.code,
                "membership_not_logged_in" | "membership_disabled"
            )
        {
            return Err(account_fail(home, error));
        }
    }
    if retires_reach {
        settings::update(home, |global| {
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(false));
            global
                .remote_access
                .insert("web_public_url".into(), Value::String(String::new()));
            global.remote_access.insert(
                "updated_at".into(),
                Value::String(cccc_contracts::utc_now()),
            );
            Ok(())
        })
        .map_err(OpError::io)?;
        crate::session_node_host::remote_access_changed(home);
    }
    membership::clear(home).map_err(OpError::io)?;
    let mut payload = status_payload(home)?;
    payload["membership"]["warning"] = Value::String(membership::LOGOUT_WARNING.into());
    object(payload)
}

fn reach_install(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    membership_cloudflared::ensure(home, bool_arg(request, "upgrade", false))
        .map_err(|error| remember_runtime_error(home, error))?;
    object(status_payload(home)?)
}

pub(super) fn reach_on(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reach_on_with(
        home,
        request,
        web_runtime::live_web_port,
        |home| membership_cloudflared::ensure(home, false).map(|_| ()),
        |home, token| membership_cloudflared::start(home, token).map(|_| ()),
    )
}

fn reach_on_with(
    home: &HomeLayout,
    request: &DaemonRequest,
    resolve_origin_port: impl FnOnce(&HomeLayout) -> Result<u16, OpError>,
    ensure_helper: impl FnOnce(&HomeLayout) -> Result<(), RuntimeError>,
    start_helper: impl FnOnce(&HomeLayout, &str) -> Result<(), RuntimeError>,
) -> OpResult {
    require_user(request)?;
    if let Err(error) = validate_reach_access(home) {
        return fail(home, &error.code, &error.message);
    }
    let remote = settings::load(home).map_err(OpError::io)?.remote_access;
    let provider = text(&remote, "provider", "off");
    let enabled = boolean(&remote, "enabled", false);
    if provider == "tailscale" && enabled {
        return fail(
            home,
            "membership_gate",
            &format!(
                "remote access is already using {provider}; turn it off before `cccc reach on`"
            ),
        );
    }
    let state = membership::load(home).map_err(OpError::io)?;
    let Some(device_token) = state.device_token.filter(|token| !token.is_empty()) else {
        return fail(
            home,
            "membership_not_logged_in",
            "not logged in; run `cccc login`",
        );
    };
    if !state.logged_in {
        return fail(
            home,
            "membership_not_logged_in",
            "not logged in; run `cccc login`",
        );
    }
    let (_connection, _account_reachable) = refresh_cut_from_account(home)?;
    let state = membership::load(home).map_err(OpError::io)?;
    if state.disabled {
        return fail(home, "membership_disabled", "this device has been disabled");
    }
    let origin = bound_account_origin(&state).map_err(|error| account_fail(home, error))?;
    let client = AccountClient::new(&origin).map_err(|error| account_fail(home, error))?;
    ensure_helper(home).map_err(|error| remember_runtime_error(home, error))?;
    let origin_port = resolve_origin_port(home)?;
    let credentials = match client.issue_reach(&device_token, origin_port) {
        Ok(credentials) => credentials,
        Err(error)
            if matches!(
                error.code,
                "membership_disabled" | "membership_not_logged_in"
            ) =>
        {
            mark_cut(home, None, None)?;
            if error.code == "membership_not_logged_in" {
                return fail(
                    home,
                    "membership_disabled",
                    "this linked device no longer exists; relink this installation",
                );
            }
            return Err(account_fail(home, error));
        }
        Err(error) => return Err(account_fail(home, error)),
    };
    commit_reach_start(home, &credentials, start_helper)?;
    let mut payload = status_payload(home)?;
    // Process creation is acceptance of the start request, not evidence that
    // Cloudflare has connected. Clients confirm via bounded status checks.
    payload["membership"]["reach_status"] = json!("connecting");
    object(payload)
}

fn validate_reach_access(home: &HomeLayout) -> Result<(), OpError> {
    if environment_flag("CCCC_WEB_ALLOW_UNAUTHENTICATED") {
        return Err(OpError::new(
            "membership_gate",
            "CCCC_WEB_ALLOW_UNAUTHENTICATED is incompatible with reach",
        ));
    }
    if admin_token_count(home) == 0 {
        return Err(OpError::new(
            "membership_gate",
            "an administrator access token is required before reach can start",
        ));
    }
    Ok(())
}

fn commit_reach_start(
    home: &HomeLayout,
    credentials: &super::membership_account::ReachCredentials,
    start_helper: impl FnOnce(&HomeLayout, &str) -> Result<(), RuntimeError>,
) -> Result<(), OpError> {
    membership::update(home, |state| {
        state.hostname = Some(credentials.hostname.clone());
        state.tunnel_token = Some(credentials.tunnel_token.clone());
        state.last_error = None;
        Ok(())
    })
    .map_err(OpError::io)?;
    start_helper(home, &credentials.tunnel_token)
        .map_err(|error| remember_runtime_error(home, error))?;
    let settings_result = settings::update(home, |global| {
        global
            .remote_access
            .insert("provider".into(), Value::String("reach".into()));
        global
            .remote_access
            .insert("enabled".into(), Value::Bool(true));
        global
            .remote_access
            .insert("require_access_token".into(), Value::Bool(true));
        global.remote_access.insert(
            "web_public_url".into(),
            Value::String(credentials.hostname.clone()),
        );
        global.remote_access.insert(
            "updated_at".into(),
            Value::String(cccc_contracts::utc_now()),
        );
        Ok(())
    });
    if let Err(error) = settings_result {
        if let Err(stop_error) = membership_cloudflared::stop(home) {
            let _ = remember_error(
                home,
                &format!(
                    "failed to persist reach state and failed to stop cloudflared: {}",
                    stop_error.message
                ),
            );
        }
        return Err(OpError::io(error));
    }
    crate::session_node_host::remote_access_changed(home);
    Ok(())
}

pub(super) fn reach_off(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    require_user(request)?;
    let remote = settings::load(home).map_err(OpError::io)?.remote_access;
    if text(&remote, "provider", "off") != "reach" {
        return Err(OpError::new(
            "membership_not_in_reach",
            "reach is not the active remote access provider",
        ));
    }
    membership_cloudflared::stop(home).map_err(runtime_error)?;
    if boolean(&remote, "enabled", false) {
        save_reach_disabled(home)?;
    }
    object(status_payload(home)?)
}

fn save_reach_disabled(home: &HomeLayout) -> Result<(), OpError> {
    let saved = settings::update(home, |global| {
        global
            .remote_access
            .insert("enabled".into(), Value::Bool(false));
        global.remote_access.insert(
            "updated_at".into(),
            Value::String(cccc_contracts::utc_now()),
        );
        Ok(())
    })
    .map_err(OpError::io);
    crate::session_node_host::remote_access_changed(home);
    saved
}

fn status_payload(home: &HomeLayout) -> Result<Value, OpError> {
    let state = membership::load(home).map_err(OpError::io)?;
    let remote = settings::load(home).map_err(OpError::io)?.remote_access;
    let provider = text(&remote, "provider", "off");
    let helper = membership_cloudflared::status(home);
    let installed = cloudflared::inspect(home).map_err(OpError::io)?;
    let url_source = state.logged_in.then(|| {
        state
            .hostname
            .clone()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| text(&remote, "web_public_url", ""))
    });
    let urls = public_urls(home, url_source.as_deref())?;
    let cut = state.disabled;
    let enabled = provider == "reach" && boolean(&remote, "enabled", false);
    let reach_status = if !state.logged_in || cut || (!enabled && !helper.running) {
        "off"
    } else if !helper.running {
        "offline"
    } else {
        "unknown"
    };
    let pending = state
        .pending_login
        .as_ref()
        .and_then(Value::as_object)
        .filter(|pending| !pending_expired(pending));
    let mut body = json!({
        "logged_in":state.logged_in,
        "account_label":state.account_label.as_ref().filter(|_| state.logged_in && !state.disabled),
        "device_id":state.device_id,
        "hostname":urls.hostname,
        "web_url":urls.web,
        "online":false,
        "reach_enabled":enabled,
        "reach_status":reach_status,
        "cut":cut,
        "disabled":cut,
        "in_reach":provider == "reach",
        "reach_supported":installed.supported,
        "account_origin":bound_account_origin(&state).ok().or_else(|| {
            (!state.logged_in).then(membership::account_origin).flatten()
        }),
        "last_error":state.last_error,
        "cloudflared":{
            "installed":installed.installed,
            "matches_pin":installed.matches_pin,
            "version":installed.version,
            "pinned_version":installed.pinned_version,
            "running":helper.running,
        }
    });
    if !state.logged_in
        && let Some(pending) = pending
    {
        body["pending"] = json!({
            "user_code":pending.get("user_code").cloned().unwrap_or(Value::Null),
            "verification_uri":pending.get("verification_uri").cloned().unwrap_or(Value::Null),
            "verification_uri_complete":pending.get("verification_uri_complete").cloned().unwrap_or(Value::Null),
            "interval":pending.get("interval").cloned().unwrap_or(Value::Null),
            "expires_at":pending.get("expires_at").cloned().unwrap_or(Value::Null),
        });
    }
    Ok(json!({"membership":body}))
}

fn refresh_cut_from_account(
    home: &HomeLayout,
) -> Result<(Option<DeviceConnection>, Option<bool>), OpError> {
    let Ok(state) = membership::load(home) else {
        return Ok((None, None));
    };
    let Some(token) = state.device_token.as_deref().filter(|_| state.logged_in) else {
        return Ok((None, None));
    };
    let origin = match bound_account_origin(&state) {
        Ok(origin) => origin,
        Err(_) => return Ok((None, None)),
    };
    let client = match AccountClient::with_timeout(&origin, Some(2.0)) {
        Ok(client) => client,
        Err(_) => return Ok((None, None)),
    };
    let remote = match client.fetch_device(token) {
        Ok(remote) => remote,
        Err(error)
            if matches!(
                error.code,
                "membership_disabled" | "membership_not_logged_in"
            ) =>
        {
            mark_cut(home, None, None)?;
            return Ok((None, Some(true)));
        }
        Err(_) => return Ok((None, Some(false))),
    };
    if remote.disabled {
        mark_cut(home, remote.device_id, remote.hostname)?;
        return Ok((None, Some(true)));
    }
    if state.account_label != remote.account_label {
        membership::update(home, |current| {
            if current.device_token == state.device_token
                && current.account_origin == state.account_origin
            {
                current.account_label = remote.account_label;
            }
            Ok(())
        })
        .map_err(OpError::io)?;
    }
    Ok((remote.connection, Some(true)))
}

fn mark_cut(
    home: &HomeLayout,
    device_id: Option<String>,
    hostname: Option<String>,
) -> Result<(), OpError> {
    membership::update(home, |state| {
        state.disabled = true;
        if device_id.is_some() {
            state.device_id = device_id;
        }
        if hostname.is_some() {
            state.hostname = hostname;
        }
        Ok(())
    })
    .map_err(OpError::io)?;
    membership_cloudflared::stop(home).map_err(|error| {
        let message = format!(
            "failed to stop cloudflared after membership cut: {}",
            error.message
        );
        let _ = remember_error(home, &message);
        OpError::new("membership_subprocess", message)
    })?;
    let remote = settings::load(home).map_err(OpError::io)?.remote_access;
    if text(&remote, "provider", "off") == "reach" {
        settings::update(home, |global| {
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(false));
            global
                .remote_access
                .insert("web_public_url".into(), Value::String(String::new()));
            global.remote_access.insert(
                "updated_at".into(),
                Value::String(cccc_contracts::utc_now()),
            );
            Ok(())
        })
        .map_err(OpError::io)?;
        crate::session_node_host::remote_access_changed(home);
    }
    Ok(())
}

fn public_urls(_home: &HomeLayout, hostname: Option<&str>) -> Result<PublicUrls, OpError> {
    let hostname = hostname.and_then(canonical_reach_hostname);
    let Some(origin) = hostname else {
        return Ok(PublicUrls {
            hostname: None,
            web: None,
        });
    };
    Ok(PublicUrls {
        web: Some(format!("{origin}/ui/")),
        hostname: Some(origin),
    })
}

fn requested_account_origin(request: &DaemonRequest) -> Result<String, AccountError> {
    if request.args.contains_key("account_origin") {
        string_arg(request, "account_origin")
            .map(|value| membership::canonical_account_origin(value.trim()))
            .filter(|value| !value.is_empty())
    } else {
        membership::account_origin()
    }
    .ok_or_else(|| AccountError {
        code: "membership_unavailable",
        message: "membership account service is not configured".into(),
        retryable: false,
        retry_after_delta: 0,
        terminal_authorization: false,
    })
}

fn bound_account_origin(state: &membership::MembershipState) -> Result<String, AccountError> {
    state
        .account_origin
        .as_deref()
        .or_else(|| {
            state
                .pending_login
                .as_ref()
                .and_then(Value::as_object)
                .and_then(|pending| pending.get("account_origin"))
                .and_then(Value::as_str)
        })
        .map(membership::canonical_account_origin)
        .filter(|origin| !origin.is_empty())
        .ok_or_else(|| AccountError {
            code: "membership_unavailable",
            message: "membership issuer is missing; run `cccc logout` and `cccc login` again"
                .into(),
            retryable: false,
            retry_after_delta: 0,
            terminal_authorization: false,
        })
}

fn pending_expired(pending: &Map<String, Value>) -> bool {
    pending
        .get("expires_at")
        .and_then(Value::as_str)
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .is_none_or(|expires| expires <= Utc::now())
}

fn account_fail(home: &HomeLayout, error: AccountError) -> OpError {
    let _ = remember_error(home, &error.message);
    OpError::new(error.code, error.message)
}

fn remember_runtime_error(home: &HomeLayout, error: RuntimeError) -> OpError {
    let _ = remember_error(home, &error.message);
    runtime_error(error)
}

fn runtime_error(error: RuntimeError) -> OpError {
    OpError::new(error.code, error.message)
}

fn fail(home: &HomeLayout, code: &str, message: &str) -> OpResult {
    remember_error(home, message).map_err(OpError::io)?;
    Err(OpError::new(code, message))
}

fn remember_error(home: &HomeLayout, message: &str) -> std::io::Result<()> {
    membership::update(home, |state| {
        state.last_error = Some(message.to_owned());
        Ok(())
    })
}

fn require_user(request: &DaemonRequest) -> Result<(), OpError> {
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if by.is_empty() || by == "user" {
        Ok(())
    } else {
        Err(OpError::new(
            "permission_denied",
            "only user can manage membership",
        ))
    }
}

fn admin_token_count(home: &HomeLayout) -> usize {
    AccessTokenStore::new(home.clone())
        .and_then(|store| store.list())
        .map_or(0, |tokens| {
            tokens.iter().filter(|token| token.is_admin).count()
        })
}

fn environment_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn text(config: &Map<String, Value>, key: &str, default: &str) -> String {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default)
        .into()
}

fn integer(config: &Map<String, Value>, key: &str, default: u64) -> u64 {
    config
        .get(key)
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        })
        .unwrap_or(default)
}

fn boolean(config: &Map<String, Value>, key: &str, default: bool) -> bool {
    config.get(key).and_then(Value::as_bool).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    fn account_server(responses: Vec<(u16, &'static str)>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let origin = format!("http://{address}");
        let response_origin = origin.clone();
        let (sent, received) = mpsc::channel();
        thread::spawn(move || {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut request = [0_u8; 4096];
                let count = stream.read(&mut request).expect("request");
                sent.send(String::from_utf8_lossy(&request[..count]).into_owned())
                    .expect("capture");
                let body = body.replace("$ORIGIN", &response_origin);
                write!(
                    stream,
                    "HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .expect("response");
            }
        });
        (origin, received)
    }

    #[test]
    fn disabled_login_replay_does_not_initialize_administrator_access() {
        let temp = tempfile::tempdir().expect("fixture operation");
        let home = HomeLayout::from_path(temp.path()).expect("fixture operation");
        home.initialize().expect("initialize fixture home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                disabled: true,
                device_id: Some("retired".into()),
                device_token: Some("retired-token".into()),
                ..Default::default()
            },
        )
        .expect("fixture operation");
        let request = DaemonRequest {
            v: 1,
            op: "membership_login_poll".into(),
            args: json!({"by":"user"})
                .as_object()
                .expect("fixture operation")
                .clone(),
        };
        login_poll(&home, &request).expect("fixture operation");
        assert!(
            AccessTokenStore::new(home)
                .expect("fixture operation")
                .list()
                .expect("fixture operation")
                .is_empty()
        );
    }

    #[test]
    fn login_poll_remains_bound_to_the_issuing_account_origin() {
        let (origin, requests) = account_server(vec![
            (
                200,
                r#"{"device_code":"code-rust","user_code":"USER-RUST","verification_uri":"$ORIGIN/device","expires_in":900,"interval":1}"#,
            ),
            (
                200,
                r#"{"access_token":"device-token-rust","device_id":"device-rust"}"#,
            ),
            (200, r#"{"display_name":"Named device"}"#),
        ]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        let login_request = DaemonRequest {
            v: 1,
            op: "membership_login".into(),
            args: json!({"by":"user","account_origin":origin})
                .as_object()
                .cloned()
                .expect("args"),
        };
        login(&home, &login_request).expect("start login");
        let poll_request = DaemonRequest {
            v: 1,
            op: "membership_login_poll".into(),
            args: json!({"by":"user","account_origin":"https://wrong.example.test"})
                .as_object()
                .cloned()
                .expect("args"),
        };
        login_poll(&home, &poll_request).expect("poll login");

        let first = requests.recv().expect("device-code request");
        let second = requests.recv().expect("device-token request");
        assert!(first.starts_with("POST /v1/device/code "));
        assert!(second.starts_with("POST /v1/device/token "));
        if let Some(name) = initial_instance_name() {
            let rename = requests.recv().expect("initial name request");
            assert!(rename.starts_with("POST /v1/device/name "));
            let body: Value =
                serde_json::from_str(rename.split("\r\n\r\n").nth(1).expect("body")).expect("json");
            assert_eq!(body["display_name"], name);
        }
        let state = membership::load(&home).expect("membership");
        assert_eq!(state.account_origin.as_deref(), Some(origin.as_str()));
        assert_eq!(state.device_token.as_deref(), Some("device-token-rust"));
        let replayed = login_poll(&home, &poll_request).expect("replay committed login");
        assert_eq!(replayed["membership"]["logged_in"], true);
        assert!(
            requests.try_recv().is_err(),
            "repeated polling must not rename a device"
        );
    }

    #[test]
    fn optional_initial_name_failure_does_not_undo_login_or_retry_a_rename() {
        let (origin, requests) = account_server(vec![
            (
                200,
                r#"{"access_token":"fixture-grant","device_id":"fixture-device"}"#,
            ),
            (503, r#"{"error":"temporarily_unavailable"}"#),
        ]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::update(&home, |state| {
            state.account_origin = Some(origin.clone());
            state.pending_login = Some(
                json!({"device_code":"fixture-code", "account_origin":origin,
                "expires_at": (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339()}),
            );
            Ok(())
        })
        .expect("pending login");
        let request = DaemonRequest {
            v: 1,
            op: "membership_login_poll".into(),
            args: Map::new(),
        };
        let result = login_poll(&home, &request).expect("grant remains successful");
        assert_eq!(result["membership"]["logged_in"], true);
        assert!(
            membership::load(&home)
                .expect("state")
                .pending_login
                .is_none()
        );
        assert!(
            requests
                .recv()
                .expect("grant request")
                .starts_with("POST /v1/device/token ")
        );
        if initial_instance_name().is_some() {
            assert!(
                requests
                    .recv()
                    .expect("name request")
                    .starts_with("POST /v1/device/name ")
            );
        }
        login_poll(&home, &request).expect("committed login replay");
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn login_replays_an_unexpired_pending_grant() {
        let (origin, requests) = account_server(vec![(
            200,
            r#"{"device_code":"code-rust","user_code":"USER-RUST","verification_uri":"$ORIGIN/device","expires_in":900,"interval":1}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        let request = DaemonRequest {
            v: 1,
            op: "membership_login".into(),
            args: json!({"by":"user","account_origin":origin})
                .as_object()
                .cloned()
                .expect("args"),
        };

        let started = login(&home, &request).expect("start login");
        let replayed = login(&home, &request).expect("replay login");

        assert_eq!(
            replayed["membership"]["pending"],
            started["membership"]["pending"]
        );
        assert!(
            requests
                .recv()
                .expect("device-code request")
                .starts_with("POST /v1/device/code ")
        );
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn terminal_login_results_allow_a_fresh_grant() {
        for (response, expected_code) in [
            (r#"{"error":"access_denied"}"#, "membership_gate"),
            (r#"{"error":"expired_token"}"#, "membership_network"),
        ] {
            let (origin, requests) = account_server(vec![
                (
                    200,
                    r#"{"device_code":"code-rust","user_code":"USER-RUST","verification_uri":"$ORIGIN/device","expires_in":900,"interval":1}"#,
                ),
                (400, response),
                (
                    200,
                    r#"{"device_code":"fresh-rust","user_code":"FRESH-RUST","verification_uri":"$ORIGIN/device","expires_in":900,"interval":1}"#,
                ),
            ]);
            let temp = tempfile::tempdir().expect("tempdir");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            home.initialize().expect("home");
            let request = DaemonRequest {
                v: 1,
                op: "membership_login".into(),
                args: json!({"by":"user","account_origin":origin})
                    .as_object()
                    .cloned()
                    .expect("args"),
            };

            login(&home, &request).expect("start login");
            let error = login_poll(&home, &request).expect_err("terminal login result");
            assert_eq!(error.code, expected_code);
            assert!(
                membership::load(&home)
                    .expect("membership")
                    .pending_login
                    .is_none()
            );

            let restarted = login(&home, &request).expect("restart login");
            assert_eq!(
                restarted["membership"]["pending"]["user_code"],
                "FRESH-RUST"
            );
            for _ in 0..3 {
                requests.recv().expect("account request");
            }
            assert!(requests.try_recv().is_err());
        }
    }

    #[test]
    fn logout_retires_the_remote_device_before_clearing_local_identity() {
        let (origin, requests) = account_server(vec![(
            200,
            r#"{"device_id":"device-rust","disabled":true}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token-rust".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        let request = DaemonRequest {
            v: 1,
            op: "membership_logout".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let result = logout(&home, &request).expect("logout");

        assert_eq!(result["membership"]["logged_in"], false);
        assert!(
            requests
                .recv()
                .expect("disable request")
                .starts_with("POST /v1/device/disable ")
        );
        assert!(!membership::load(&home).expect("membership").logged_in);
    }

    #[test]
    fn logout_preserves_local_identity_when_remote_retirement_fails() {
        let (origin, _requests) = account_server(vec![(
            500,
            r#"{"error":{"code":"network","message":"offline"}}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token-rust".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        let request = DaemonRequest {
            v: 1,
            op: "membership_logout".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let error = logout(&home, &request).expect_err("remote retirement should fail");

        assert_eq!(error.code, "membership_network");
        assert!(membership::load(&home).expect("membership").logged_in);
    }

    #[test]
    fn reach_on_uses_the_account_port_and_commits_shared_state() {
        let (origin, requests) = account_server(vec![
            (
                200,
                r#"{"device_id":"device-rust","hostname":"https://device-rust.example.test","disabled":false,"online":false}"#,
            ),
            (
                200,
                r#"{"hostname":"https://device-rust.example.test","tunnel_token":"tunnel-rust"}"#,
            ),
        ]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", Vec::new(), true, Some("acc_rust_fixture"))
            .expect("admin token");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin.clone()),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("manual".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            global.remote_access.insert(
                "web_public_url".into(),
                Value::String("https://manual.example.test".into()),
            );
            global
                .remote_access
                .insert("web_port".into(), Value::from(9000));
            Ok(())
        })
        .expect("settings");
        let request = DaemonRequest {
            v: 1,
            op: "membership_reach_on".into(),
            args: json!({"by":"user","account_origin":origin})
                .as_object()
                .cloned()
                .expect("args"),
        };
        let started_token = Arc::new(Mutex::new(None::<String>));
        let captured = Arc::clone(&started_token);
        let result = reach_on_with(
            &home,
            &request,
            |_home| Ok(9000),
            |_home| Ok(()),
            move |_home, token| {
                *captured.lock().expect("capture token") = Some(token.into());
                Ok(())
            },
        )
        .expect("reach on");
        assert_eq!(result["membership"]["online"], false);
        assert_eq!(result["membership"]["reach_status"], "connecting");
        assert_eq!(result["membership"]["reach_enabled"], true);
        assert_eq!(
            result["membership"]["hostname"],
            "https://device-rust.example.test"
        );
        assert_eq!(
            started_token.lock().expect("started token").as_deref(),
            Some("tunnel-rust")
        );
        let _device_request = requests.recv().expect("device request");
        let reach_request = requests.recv().expect("reach request");
        assert!(reach_request.contains(r#""origin_port":9000"#));
        let state = membership::load(&home).expect("saved state");
        assert_eq!(state.tunnel_token.as_deref(), Some("tunnel-rust"));
        let remote = settings::load(&home).expect("saved settings").remote_access;
        assert_eq!(remote["provider"], "reach");
        assert_eq!(remote["enabled"], true);
        assert_eq!(remote["web_public_url"], "https://device-rust.example.test");
    }

    #[test]
    fn reach_on_rejects_an_enabled_tailscale_provider() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", Vec::new(), true, Some("acc_rust_fixture"))
            .expect("admin token");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("tailscale".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            Ok(())
        })
        .expect("settings");
        let request = DaemonRequest {
            v: 1,
            op: "membership_reach_on".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let error = reach_on_with(
            &home,
            &request,
            |_home| panic!("tailscale conflict must fail before port resolution"),
            |_home| panic!("tailscale conflict must fail before helper setup"),
            |_home, _token| panic!("tailscale conflict must fail before helper start"),
        )
        .expect_err("tailscale must remain explicit");

        assert_eq!(error.code, "membership_gate");
    }

    #[test]
    fn public_urls_never_include_a_local_admin_credential() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", Vec::new(), true, Some("acc_secret"))
            .expect("admin token");
        let urls = public_urls(&home, Some("d-fixture.example.test/")).expect("urls");
        assert_eq!(
            urls.hostname.as_deref(),
            Some("https://d-fixture.example.test")
        );
        assert_eq!(
            urls.web.as_deref(),
            Some("https://d-fixture.example.test/ui/")
        );
        assert!(
            !urls
                .web
                .as_deref()
                .unwrap_or_default()
                .contains("acc_secret")
        );
    }

    #[test]
    fn public_urls_never_embed_local_credentials_in_an_unsafe_hostname() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", Vec::new(), true, Some("acc_admin_must_not_escape"))
            .expect("admin token");

        let urls = public_urls(&home, Some("http://attacker.example.test")).expect("urls");

        assert!(urls.hostname.is_none());
        assert!(urls.web.is_none());
    }

    #[test]
    fn reach_issuance_disabled_applies_cut_before_returning() {
        let (origin, _requests) = account_server(vec![
            (
                200,
                r#"{"device_id":"device-rust","hostname":"https://device-rust.example.test","disabled":false,"online":true}"#,
            ),
            (
                403,
                r#"{"error":{"code":"disabled","message":"device disabled"}}"#,
            ),
        ]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", Vec::new(), true, None)
            .expect("admin token");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("reach".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            global.remote_access.insert(
                "web_public_url".into(),
                Value::String("https://old.example.test".into()),
            );
            Ok(())
        })
        .expect("settings");
        let request = DaemonRequest {
            v: 1,
            op: "membership_reach_on".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let error = reach_on_with(
            &home,
            &request,
            |_home| Ok(8848),
            |_home| Ok(()),
            |_home, _token| panic!("disabled reach must not start the helper"),
        )
        .expect_err("reach must be cut");
        assert_eq!(error.code, "membership_disabled");
        assert!(membership::load(&home).expect("membership").disabled);
        let remote = settings::load(&home).expect("settings").remote_access;
        assert_eq!(remote["enabled"], false);
        assert_eq!(remote["web_public_url"], "");
    }

    #[test]
    fn status_fails_closed_when_cut_cannot_stop_the_tracked_helper() {
        let (origin, _requests) = account_server(vec![(
            403,
            r#"{"error":{"code":"disabled","message":"device disabled"}}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("reach".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            global.remote_access.insert(
                "web_public_url".into(),
                Value::String("https://old.example.test".into()),
            );
            Ok(())
        })
        .expect("settings");
        let helper_dir = home.root().join("libexec").join("cloudflared");
        std::fs::create_dir_all(&helper_dir).expect("helper dir");
        std::fs::write(helper_dir.join("cloudflared.pid"), "malformed").expect("pid marker");
        let request = DaemonRequest {
            v: 1,
            op: "membership_status".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let error = status(&home, &request).expect_err("cut cleanup must fail closed");
        assert_eq!(error.code, "membership_subprocess");
        assert!(membership::load(&home).expect("membership").disabled);
        let remote = settings::load(&home).expect("settings").remote_access;
        assert_eq!(remote["enabled"], true);
        assert_eq!(remote["web_public_url"], "https://old.example.test");
    }

    #[test]
    fn status_treats_a_missing_linked_device_as_terminal() {
        let (origin, _requests) = account_server(vec![(
            401,
            r#"{"error":{"code":"unauthorized","message":"not logged in"}}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("deleted-device".into()),
                device_token: Some("deleted-token".into()),
                hostname: Some("https://deleted.example.test".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("reach".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            global.remote_access.insert(
                "web_public_url".into(),
                Value::String("https://deleted.example.test".into()),
            );
            Ok(())
        })
        .expect("settings");
        let request = DaemonRequest {
            v: 1,
            op: "membership_status".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let result = status(&home, &request).expect("status");

        assert_eq!(result["membership"]["cut"], true);
        let remote = settings::load(&home).expect("settings").remote_access;
        assert_eq!(remote["enabled"], false);
        assert_eq!(remote["web_public_url"], "");
    }

    #[test]
    fn status_preserves_binding_on_transient_account_failure() {
        let (origin, _requests) = account_server(vec![(
            503,
            r#"{"error":{"code":"network","message":"try later"}}"#,
        )]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("transient-device".into()),
                device_token: Some("transient-token".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        let request = DaemonRequest {
            v: 1,
            op: "membership_status".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let result = status(&home, &request).expect("status");

        assert_eq!(result["membership"]["logged_in"], true);
        assert_eq!(result["membership"]["cut"], false);
        assert_eq!(result["membership"]["account_reachable"], false);
        assert_eq!(
            membership::load(&home)
                .expect("membership")
                .device_token
                .as_deref(),
            Some("transient-token")
        );
    }

    #[test]
    fn membership_status_requires_the_account_tunnel_to_be_online() {
        let (origin, _requests) = account_server(vec![
            (
                200,
                r#"{"device_id":"device-rust","hostname":"https://device-rust.example.test","disabled":false,"online":false}"#,
            ),
            (200, r#"{"online":true,"connection":"online"}"#),
            (200, r#"{"online":false,"connection":"unknown"}"#),
            (503, r#"{"error":"temporarily unavailable"}"#),
            (200, r#"{"online":true,"connection":"online"}"#),
            (200, r#"{"online":true,"connection":"online"}"#),
        ]);
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                account_origin: Some(origin),
                device_id: Some("device-rust".into()),
                device_token: Some("device-token".into()),
                hostname: Some("https://device-rust.example.test".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("reach".into()));
            global
                .remote_access
                .insert("enabled".into(), Value::Bool(true));
            Ok(())
        })
        .expect("settings");
        let executable = std::env::current_exe()
            .expect("current exe")
            .canonicalize()
            .expect("canonical current exe");
        let helper_dir = home.root().join("libexec").join("cloudflared");
        std::fs::create_dir_all(&helper_dir).expect("helper dir");
        fs::write_json(
            &helper_dir.join("cloudflared.pid"),
            &json!({"schema":1,"pid":std::process::id(),"executable":executable}),
        )
        .expect("helper marker");
        let request = DaemonRequest {
            v: 1,
            op: "membership_status".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        // A live helper alone must never advertise a usable connection.
        let local = status_payload(&home).expect("local status");
        assert_eq!(local["membership"]["online"], false);
        assert_eq!(local["membership"]["reach_status"], "unknown");
        for expected in ["offline", "online", "unknown", "unknown"] {
            let result = status(&home, &request).expect("status");
            assert_eq!(result["membership"]["reach_status"], expected);
            assert_eq!(result["membership"]["online"], expected == "online");
            assert_eq!(result["membership"]["reach_enabled"], true);
            assert!(result["membership"]["checked_at"].is_string());
        }
        assert!(!membership::load(&home).expect("binding retained").disabled);

        std::fs::remove_file(helper_dir.join("cloudflared.pid")).expect("helper exited");
        let result = status(&home, &request).expect("status after helper exit");
        assert_eq!(result["membership"]["online"], false);
        assert_eq!(result["membership"]["reach_status"], "offline");

        settings::update(&home, |global| {
            global.remote_access.insert("enabled".into(), json!(false));
            Ok(())
        })
        .expect("turn off");
        let result = status(&home, &request).expect("status after stop");
        assert_eq!(result["membership"]["reach_status"], "off");
        assert_eq!(result["membership"]["online"], false);
    }

    #[test]
    fn logout_fails_closed_on_unretired_tracking_after_provider_drift() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        membership::save(
            &home,
            &membership::MembershipState {
                logged_in: true,
                device_id: Some("device-rust".into()),
                hostname: Some("https://device-rust.example.test".into()),
                ..membership::MembershipState::default()
            },
        )
        .expect("membership");
        settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), Value::String("manual".into()));
            global.remote_access.insert(
                "web_public_url".into(),
                Value::String("https://manual.example.test".into()),
            );
            Ok(())
        })
        .expect("settings");
        let helper_dir = home.root().join("libexec").join("cloudflared");
        std::fs::create_dir_all(&helper_dir).expect("helper dir");
        std::fs::write(helper_dir.join("cloudflared.pid"), "malformed").expect("pid marker");
        let request = DaemonRequest {
            v: 1,
            op: "membership_logout".into(),
            args: json!({"by":"user"}).as_object().cloned().expect("args"),
        };

        let error = logout(&home, &request).expect_err("tracking must be retired first");
        assert_eq!(error.code, "membership_subprocess");
        assert!(membership::load(&home).expect("membership").logged_in);
        assert_eq!(
            settings::load(&home).expect("settings").remote_access["web_public_url"],
            "https://manual.example.test"
        );
    }
}
