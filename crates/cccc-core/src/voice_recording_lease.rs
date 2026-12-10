use cccc_contracts::codex_voice::relay::VoiceRelayPrincipal;
use chrono::Utc;
use serde_json::{Map, Value, json};
use std::io;

use crate::{HomeLayout, fs};

const DEFAULT_TTL_SECONDS: i64 = 30;
const MIN_TTL_SECONDS: i64 = 5;
const MAX_TTL_SECONDS: i64 = 120;
const STATE_FILE: &str = "state/voice_secretary_recording_lease.json";
const RELAY_PRIVATE_FIELDS: &[&str] = &[
    // Keep the previous Group lease metadata private until its owner releases it or it expires.
    "relay_group_generation",
    "relay_scope_key",
    "relay_principal",
    "relay_target_revision",
    "relay_superseded",
];

#[derive(Debug, Clone)]
pub struct LeaseError {
    pub code: &'static str,
    pub message: String,
    pub details: Map<String, Value>,
}

impl std::fmt::Display for LeaseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LeaseError {}

impl LeaseError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: Map::new(),
        }
    }

    fn with_details(mut self, details: Value) -> Self {
        self.details = details.as_object().cloned().unwrap_or_default();
        self
    }
}

impl From<io::Error> for LeaseError {
    fn from(error: io::Error) -> Self {
        Self::new("assistant_voice_recording_lease_failed", error.to_string())
    }
}

pub fn update(
    home: &HomeLayout,
    group_id: &str,
    group_title: &str,
    body: &Value,
) -> Result<Value, LeaseError> {
    if body["dispatch_target"] == "voice_relay" {
        return Err(LeaseError::new(
            "permission_denied",
            "Voice relay recording is owned by the Voice host",
        ));
    }
    update_inner(home, group_id, group_title, body, None)
}

pub fn acquire_realtime_voice(
    home: &HomeLayout,
    principal: &VoiceRelayPrincipal,
    owner_id: &str,
    ttl_seconds: i64,
) -> Result<Value, LeaseError> {
    update_inner(
        home,
        "",
        "",
        &json!({
            "action":"acquire", "owner_id":owner_id, "ttl_seconds":ttl_seconds,
            "capture_mode":"codex_voice", "recognition_backend":"codex_realtime",
            "dispatch_target":"voice_relay", "by":"user",
        }),
        Some(principal),
    )
}

fn update_inner(
    home: &HomeLayout,
    group_id: &str,
    group_title: &str,
    body: &Value,
    relay_principal: Option<&VoiceRelayPrincipal>,
) -> Result<Value, LeaseError> {
    let action = body["action"].as_str().unwrap_or("status").trim();
    let owner_id = body["owner_id"].as_str().unwrap_or("").trim();
    let lease_id = body["lease_id"].as_str().unwrap_or("").trim();
    if !matches!(action, "acquire" | "heartbeat" | "release" | "status") {
        return Err(LeaseError::new(
            "invalid_voice_recording_lease_action",
            "action must be acquire|heartbeat|release|status",
        ));
    }
    if action != "status" && owner_id.is_empty() {
        return Err(LeaseError::new("missing_owner_id", "missing owner_id"));
    }
    if matches!(action, "heartbeat" | "release") && lease_id.is_empty() {
        return Err(LeaseError::new("missing_lease_id", "missing lease_id"));
    }

    let ttl_seconds = body["ttl_seconds"]
        .as_i64()
        .unwrap_or(DEFAULT_TTL_SECONDS)
        .clamp(MIN_TTL_SECONDS, MAX_TTL_SECONDS);
    with_lock(home, || {
        let now_ms = Utc::now().timestamp_millis();
        let mut active = active_lease_locked(home, now_ms)?;
        let mut acquired = false;
        let mut released = false;
        let mut lost = false;

        match action {
            "status" => {}
            "release" => {
                if matches_lease(active.as_ref(), group_id, owner_id, lease_id) {
                    active = None;
                    released = true;
                    save(home, active.as_ref())?;
                } else {
                    lost = true;
                }
            }
            "acquire" => {
                if active.as_ref().is_some_and(|lease| {
                    (lease["dispatch_target"] == "voice_relay" && relay_principal.is_none())
                        || lease["owner_id"] != owner_id
                        || lease["group_id"] != group_id
                }) {
                    return Err(LeaseError::new(
                        "assistant_voice_recording_busy",
                        "voice secretary recording is already active",
                    )
                    .with_details(json!({
                        "active_lease": active.as_ref().map(public_lease).unwrap_or_else(||json!({}))
                    })));
                }
                active = Some(next_lease(
                    active.as_ref(),
                    group_id,
                    group_title,
                    owner_id,
                    body,
                    ttl_seconds,
                    now_ms,
                ));
                let preferences = crate::settings::load(home)?.voice_secretary.config;
                active.as_mut().expect("new lease")["recognition_config"] = json!({
                    "recognition_backend": preferences.recognition_backend,
                    "external_asr_provider": preferences.external_asr_provider,
                    "service_model_id": preferences.service_model_id,
                    "service_diarization_model_id": preferences.service_diarization_model_id,
                });
                if let Some(principal) = relay_principal {
                    let lease = active.as_mut().expect("new lease");
                    lease["relay_principal"] = json!(principal);
                    lease["relay_target_revision"] = json!(1);
                    with_relay_administrator(home, principal, || save(home, Some(lease)))??;
                } else {
                    save(home, active.as_ref())?;
                }
                acquired = true;
            }
            "heartbeat" => {
                if active
                    .as_ref()
                    .is_some_and(|lease| lease["owner_id"] != owner_id)
                {
                    return Err(LeaseError::new(
                        "assistant_voice_recording_busy",
                        "voice secretary recording is already active",
                    )
                    .with_details(json!({
                        "active_lease": active.as_ref().map(public_lease).unwrap_or_else(||json!({}))
                    })));
                }
                if !matches_lease(active.as_ref(), group_id, owner_id, lease_id) {
                    lost = true;
                } else {
                    active = Some(next_lease(
                        active.as_ref(),
                        group_id,
                        group_title,
                        owner_id,
                        body,
                        ttl_seconds,
                        now_ms,
                    ));
                    acquired = true;
                    save(home, active.as_ref())?;
                }
            }
            _ => unreachable!("action validated above"),
        }

        let public = active
            .as_ref()
            .map(public_lease)
            .unwrap_or_else(|| json!({}));
        let response_lease_id = if acquired {
            active
                .as_ref()
                .and_then(|lease| lease["lease_id"].as_str())
                .unwrap_or("")
        } else {
            ""
        };
        let mut result = json!({
            "group_id": group_id,
            "action": action,
            "acquired": acquired,
            "released": released,
            "lost": lost,
            "lease": public,
        });
        if !response_lease_id.is_empty() {
            result["lease_id"] = json!(response_lease_id);
        }
        Ok(result)
    })
}

pub fn current(home: &HomeLayout) -> Result<Value, LeaseError> {
    with_lock(home, || {
        Ok(active_lease_locked(home, Utc::now().timestamp_millis())?
            .as_ref()
            .map(public_lease)
            .unwrap_or_else(|| json!({})))
    })
}

pub fn validate(
    home: &HomeLayout,
    group_id: &str,
    owner_id: &str,
    lease_id: &str,
) -> Result<Value, LeaseError> {
    with_valid_lease(home, group_id, owner_id, lease_id, public_lease)
}

/// Perform a local admission while release, replacement and heartbeat wait.
/// The callback must not renew the lease or run an external side effect.
pub fn with_valid_lease<T>(
    home: &HomeLayout,
    group_id: &str,
    owner_id: &str,
    lease_id: &str,
    operation: impl FnOnce(&Value) -> T,
) -> Result<T, LeaseError> {
    with_lock(home, || {
        let active = active_lease_locked(home, Utc::now().timestamp_millis())?;
        if let Some(lease) = active.as_ref().filter(|lease| {
            lease["group_id"] == group_id
                && lease["owner_id"] == owner_id
                && lease["lease_id"] == lease_id
        }) {
            return Ok(operation(lease));
        }
        Err(LeaseError::new(
            "assistant_voice_recording_lease_lost",
            "voice secretary recording lease is missing, expired, or owned by another client",
        )
        .with_details(json!({
            "active_lease": active.as_ref().map(public_lease).unwrap_or_else(||json!({}))
        })))
    })
}

fn with_relay_administrator<T>(
    home: &HomeLayout,
    principal: &VoiceRelayPrincipal,
    operation: impl FnOnce() -> T,
) -> Result<T, LeaseError> {
    match principal {
        VoiceRelayPrincipal::Local => Ok(operation()),
        VoiceRelayPrincipal::Administrator { user_id, token_id } => {
            crate::access_tokens::AccessTokenStore::new(home.clone())?
                .with_administrator(token_id, user_id, operation)?
                .ok_or_else(|| {
                    LeaseError::new(
                        "permission_denied",
                        "The Voice relay administrator no longer has access",
                    )
                })
        }
    }
}

/// Run a local admission against the same lease and administrator locks used to switch targets.
/// The callback must not renew the lease or run an external side effect.
pub fn with_realtime_voice_lease<T>(
    home: &HomeLayout,
    owner_id: &str,
    lease_id: &str,
    operation: impl FnOnce(&Value, u64) -> T,
) -> Result<T, LeaseError> {
    with_valid_lease(home, "", owner_id, lease_id, |lease| {
        let lost = || {
            LeaseError::new(
                "assistant_voice_recording_lease_lost",
                "No active Voice relay recording belongs to this call",
            )
        };
        let revision = lease["relay_target_revision"]
            .as_u64()
            .filter(|revision| *revision > 0 && lease["dispatch_target"] == "voice_relay")
            .ok_or_else(lost)?;
        let principal =
            serde_json::from_value(lease["relay_principal"].clone()).map_err(|_| lost())?;
        with_relay_administrator(home, &principal, || operation(lease, revision))
    })?
}

pub fn advance_voice_target(
    home: &HomeLayout,
    owner_id: &str,
    lease_id: &str,
    expected_revision: u64,
    next_revision: u64,
    deadline: std::time::Instant,
) -> Result<(), LeaseError> {
    if expected_revision.checked_add(1) != Some(next_revision) {
        return Err(LeaseError::new(
            "invalid_args",
            "A Voice target can only advance by one revision",
        ));
    }
    with_realtime_voice_lease(home, owner_id, lease_id, |lease, revision| {
        if std::time::Instant::now() >= deadline {
            return Err(LeaseError::new(
                "target_switch_unconfirmed",
                "Voice switch confirmation expired",
            ));
        }
        require_target_revision(revision, expected_revision)?;
        let mut lease = lease.clone();
        lease["relay_target_revision"] = json!(next_revision);
        // Pending corrections from the old target cannot admit new records after a switch.
        lease
            .as_object_mut()
            .expect("valid lease")
            .remove("relay_superseded");
        save(home, Some(&lease))
    })?
}

fn require_target_revision(actual: u64, expected: u64) -> Result<(), LeaseError> {
    if actual != expected {
        return Err(LeaseError::new(
            "previous_target_superseded",
            "The Voice target has changed",
        ));
    }
    Ok(())
}

/// An explicit correction can replace an admission still waiting for the
/// Group permit. If admission has already appended, the correction writer
/// inspects that record under the same lease and Group permit.
pub fn supersede_realtime_voice(
    home: &HomeLayout,
    owner_id: &str,
    lease_id: &str,
    target_revision: u64,
    proposal_ids: &[String],
    targets: &[String],
) -> Result<(), LeaseError> {
    with_realtime_voice_lease(home, owner_id, lease_id, |lease, revision| {
        require_target_revision(revision, target_revision)?;
        let mut lease = lease.clone();
        let mut superseded = lease["relay_superseded"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for proposal_id in proposal_ids {
            let mut replaced = superseded
                .get(proposal_id)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for id in targets {
                if !replaced.iter().any(|member| member == id) {
                    replaced.push(json!(id));
                }
            }
            superseded.insert(proposal_id.clone(), Value::Array(replaced));
        }
        lease["relay_superseded"] = Value::Object(superseded);
        save(home, Some(&lease))
    })?
}

pub fn renew(
    home: &HomeLayout,
    group_id: &str,
    group_title: &str,
    owner_id: &str,
    lease_id: &str,
) -> Result<bool, LeaseError> {
    let result = update(
        home,
        group_id,
        group_title,
        &json!({
            "action": "heartbeat",
            "owner_id": owner_id,
            "lease_id": lease_id,
            "ttl_seconds": DEFAULT_TTL_SECONDS,
        }),
    )?;
    Ok(!result["lost"].as_bool().unwrap_or(true))
}

/// Release the lease owned by a completed recording connection.
///
/// The group, owner, and private lease ID must all still match, so cleanup from
/// an old connection cannot release a newer recorder's lease.
pub fn release(
    home: &HomeLayout,
    group_id: &str,
    owner_id: &str,
    lease_id: &str,
) -> Result<bool, LeaseError> {
    let result = update(
        home,
        group_id,
        "",
        &json!({
            "action": "release",
            "owner_id": owner_id,
            "lease_id": lease_id,
        }),
    )?;
    Ok(result["released"].as_bool().unwrap_or(false))
}

fn next_lease(
    active: Option<&Value>,
    group_id: &str,
    group_title: &str,
    owner_id: &str,
    body: &Value,
    ttl_seconds: i64,
    now_ms: i64,
) -> Value {
    let generation = active.filter(|_| body["action"] == "heartbeat");
    let created_at = generation
        .and_then(|lease| lease["created_at"].as_str())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(cccc_contracts::utc_now);
    let lease_id = generation
        .and_then(|lease| lease["lease_id"].as_str())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("vrl_{}", uuid::Uuid::new_v4().simple()));
    let expires_at_ms = now_ms + ttl_seconds * 1000;
    let capture_mode = lease_field(active, body, "capture_mode");
    let recognition_backend = lease_field(active, body, "recognition_backend");
    let dispatch_target = lease_field(active, body, "dispatch_target");
    let by = body
        .get("by")
        .and_then(Value::as_str)
        .or_else(|| active.and_then(|lease| lease["by"].as_str()))
        .unwrap_or("user");
    let mut lease = json!({
        "lease_id": lease_id,
        "owner_id": owner_id,
        "group_id": group_id,
        "group_title": group_title,
        "capture_mode": capture_mode,
        "recognition_backend": recognition_backend,
        "recognition_config": generation.and_then(|lease| lease.get("recognition_config")),
        "dispatch_target": dispatch_target,
        "by": by,
        "created_at": created_at,
        "updated_at": cccc_contracts::utc_now(),
        "expires_at": iso_from_millis(expires_at_ms),
        "expires_at_ms": expires_at_ms,
    });
    for &field in RELAY_PRIVATE_FIELDS {
        if let Some(value) = generation.and_then(|current| current.get(field)) {
            lease[field] = value.clone();
        }
    }
    lease
}

fn lease_field(active: Option<&Value>, body: &Value, key: &str) -> Value {
    body.get(key)
        .cloned()
        .or_else(|| active.and_then(|lease| lease.get(key)).cloned())
        .unwrap_or(Value::Null)
}

fn matches_lease(active: Option<&Value>, group_id: &str, owner_id: &str, lease_id: &str) -> bool {
    active.is_some_and(|lease| {
        lease["group_id"] == group_id
            && lease["owner_id"] == owner_id
            && lease["lease_id"]
                .as_str()
                .map_or(lease_id.is_empty(), |active_id| active_id == lease_id)
    })
}

fn public_lease(lease: &Value) -> Value {
    let mut public = lease.clone();
    if let Some(value) = public.as_object_mut() {
        value.remove("lease_id");
        value.remove("expires_at_ms");
        for &field in RELAY_PRIVATE_FIELDS {
            value.remove(field);
        }
        value.retain(|_, item| !item.is_null() && item.as_str() != Some(""));
    }
    public
}

fn active_lease_locked(home: &HomeLayout, now_ms: i64) -> Result<Option<Value>, LeaseError> {
    let active = load(home);
    if active.as_ref().is_some_and(|lease| {
        lease["expires_at_ms"]
            .as_i64()
            .is_some_and(|expiry| expiry > now_ms)
    }) {
        return Ok(active);
    }
    if active.is_some() {
        save(home, None)?;
    }
    Ok(None)
}

fn load(home: &HomeLayout) -> Option<Value> {
    let payload = fs::read_json::<Value>(&state_path(home)).ok()?;
    (payload["schema"].as_u64() == Some(1))
        .then(|| payload["lease"].clone())
        .filter(Value::is_object)
        .filter(|lease| !lease.as_object().is_none_or(Map::is_empty))
}

fn save(home: &HomeLayout, lease: Option<&Value>) -> Result<(), LeaseError> {
    fs::write_secret_json(
        &state_path(home),
        &json!({
            "schema": 1,
            "kind": "voice_secretary_recording_lease",
            "lease": lease.cloned().unwrap_or_else(|| json!({})),
        }),
    )?;
    Ok(())
}

fn with_lock<T>(
    home: &HomeLayout,
    operation: impl FnOnce() -> Result<T, LeaseError>,
) -> Result<T, LeaseError> {
    let mut result = None;
    fs::with_exclusive_lock(&state_path(home).with_extension("json.lock"), || {
        result = Some(operation());
        Ok(())
    })?;
    result.expect("lease operation always runs while the lock is held")
}

fn state_path(home: &HomeLayout) -> std::path::PathBuf {
    home.root().join(STATE_FILE)
}

fn iso_from_millis(value: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(value)
        .map_or_else(cccc_contracts::utc_now, |value| value.to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_is_global_redacted_and_token_guarded() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let acquired = update(
            &home,
            "g_one",
            "One",
            &json!({
                "action":"acquire",
                "owner_id":"tab-1",
                "ttl_seconds":30,
                "capture_mode":"push_to_talk",
                "recognition_backend":"browser",
                "dispatch_target":{"kind":"composer"},
                "by":"peer1"
            }),
        )
        .expect("acquire");
        let lease_id = acquired["lease_id"].as_str().expect("lease id");
        assert!(acquired["lease"].get("lease_id").is_none());
        assert_eq!(current(&home).expect("current")["owner_id"], "tab-1");
        assert!(
            update(
                &home,
                "g_two",
                "Two",
                &json!({"action":"acquire","owner_id":"tab-2"}),
            )
            .is_err()
        );
        assert!(validate(&home, "g_one", "tab-1", lease_id).is_ok());
        assert!(validate(&home, "g_one", "tab-2", lease_id).is_err());
        assert!(renew(&home, "g_one", "One", "tab-1", lease_id).expect("renew"));
        let renewed = current(&home).expect("renewed");
        assert_eq!(renewed["capture_mode"], "push_to_talk");
        assert_eq!(renewed["recognition_backend"], "browser");
        assert_eq!(renewed["dispatch_target"], json!({"kind":"composer"}));
        assert_eq!(renewed["by"], "peer1");
        assert!(!release(&home, "g_two", "tab-1", lease_id).expect("wrong group"));
        assert_eq!(current(&home).expect("still active")["owner_id"], "tab-1");
        assert!(release(&home, "g_one", "tab-1", lease_id).expect("release"));
        assert!(!release(&home, "g_one", "tab-1", lease_id).expect("idempotent release"));
        assert_eq!(current(&home).expect("empty"), json!({}));
    }

    #[test]
    fn same_owner_reacquire_fences_the_old_connection() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let first = update(
            &home,
            "g_one",
            "One",
            &json!({
                "action":"acquire",
                "owner_id":"tab-1",
                "capture_mode":"document",
            }),
        )
        .expect("first acquire");
        let first_id = first["lease_id"]
            .as_str()
            .expect("first lease id")
            .to_owned();

        let second = update(
            &home,
            "g_one",
            "One",
            &json!({"action":"acquire","owner_id":"tab-1"}),
        )
        .expect("replacement acquire");
        let second_id = second["lease_id"]
            .as_str()
            .expect("second lease id")
            .to_owned();
        assert_ne!(second_id, first_id);
        assert_eq!(second["lease"]["capture_mode"], "document");
        assert!(!release(&home, "g_one", "tab-1", &first_id).expect("stale release"));
        assert!(validate(&home, "g_one", "tab-1", &second_id).is_ok());
        assert!(release(&home, "g_one", "tab-1", &second_id).expect("active release"));
    }

    #[test]
    fn realtime_heartbeat_keeps_the_private_target_revision_and_initiating_administrator() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let credentials = crate::access_tokens::AccessTokenStore::new(home.clone()).expect("store");
        credentials
            .ensure_administrator()
            .expect("other administrator");
        let credential = credentials
            .create("Voice administrator", Vec::new(), true, None)
            .expect("initiating administrator");
        let principal = VoiceRelayPrincipal::Administrator {
            user_id: credential.user_id.clone(),
            token_id: credential.token_id(),
        };
        let owner = "codex-voice:call-1";
        let acquired = acquire_realtime_voice(&home, &principal, owner, 30).expect("acquire");
        let lease_id = acquired["lease_id"].as_str().expect("private lease ID");
        assert_eq!(acquired["group_id"], "");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        assert!(advance_voice_target(&home, owner, "wrong-lease", 1, 2, deadline).is_err());
        let expired = advance_voice_target(&home, owner, lease_id, 1, 2, std::time::Instant::now())
            .expect_err("expired acknowledgement must not advance the lease");
        assert_eq!(expired.code, "target_switch_unconfirmed");
        advance_voice_target(&home, owner, lease_id, 1, 2, deadline).expect("switch target");
        assert!(renew(&home, "", "", owner, lease_id).expect("heartbeat"));
        let public = current(&home).expect("public lease");
        assert!(public.get("relay_target_revision").is_none());
        assert!(public.get("relay_principal").is_none());
        assert_eq!(
            advance_voice_target(&home, owner, lease_id, 1, 2, deadline)
                .expect_err("stale revision")
                .code,
            "previous_target_superseded",
        );
        credentials
            .delete(&credential.token_id())
            .expect("revoke")
            .expect("removed credential");
        assert_eq!(
            advance_voice_target(&home, owner, lease_id, 2, 3, deadline)
                .expect_err("initiating administrator was revoked")
                .code,
            "permission_denied",
        );
        assert!(release(&home, "", owner, lease_id).expect("release revoked call"));
    }

    #[test]
    fn a_persisted_group_relay_lease_can_still_be_released_by_its_exact_owner() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let group = "g_previous";
        let owner = "codex-voice:previous";
        let mut lease = next_lease(
            None,
            group,
            "Previous Group",
            owner,
            &json!({"action":"acquire", "dispatch_target":"voice_relay"}),
            DEFAULT_TTL_SECONDS,
            Utc::now().timestamp_millis(),
        );
        lease["relay_group_generation"] = json!("previous-generation");
        lease["relay_scope_key"] = json!("previous-scope");
        lease["relay_principal"] = json!(VoiceRelayPrincipal::Local);
        let lease_id = lease["lease_id"].as_str().expect("private lease ID");
        save(&home, Some(&lease)).expect("persist previous lease format");

        let public = current(&home).expect("status");
        for &field in RELAY_PRIVATE_FIELDS {
            assert!(public.get(field).is_none());
        }
        assert!(with_realtime_voice_lease(&home, owner, lease_id, |_, _| ()).is_err());
        assert_eq!(
            update(
                &home,
                group,
                "Previous Group",
                &json!({"action":"acquire", "owner_id":owner})
            )
            .expect_err("a generic recorder cannot replace the earlier Voice lease")
            .code,
            "assistant_voice_recording_busy",
        );
        assert!(renew(&home, group, "Previous Group", owner, lease_id).expect("heartbeat"));
        assert!(!release(&home, "", owner, lease_id).expect("wrong group"));
        assert!(release(&home, group, owner, lease_id).expect("exact release"));
        assert_eq!(current(&home).expect("released lease"), json!({}));
    }
}
