use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use crate::dispatch::{OpError, OpResult, object};
use cccc_contracts::DaemonRequest;
use cccc_contracts::voice_notifications::{VoiceMessageRef, VoicePreferences};
use cccc_core::{HomeLayout, voice_notifications as voice};
use serde::Deserialize;
use serde_json::json;

const MAX_VIEWED_SOURCES: usize = 128;

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "voice_preferences_get" => Operation::new(Read, |home, _request| {
            voice::preferences(home)
                .map_err(OpError::io)
                .and_then(|preferences| object(json!({"preferences":preferences})))
        }),
        "voice_preferences_set" => Operation::new(Write, save),
        "voice_messages_viewed" => Operation::new(Write, viewed),
        "voice_notifications_get" => Operation::new(Read, |home, _request| {
            voice::public_snapshot(home)
                .map_err(OpError::io)
                .and_then(object)
        }),
        _ => return None,
    })
}

fn save(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let value = request.args.get("preferences").cloned().unwrap_or_default();
    let preserve_chet = value.get("chet_enabled").is_none();
    let mut preferences: VoicePreferences =
        serde_json::from_value(value).map_err(OpError::invalid)?;
    if preserve_chet {
        // The revision check below also fences this read against a newer write.
        preferences.chet_enabled = voice::preferences(home).map_err(OpError::io)?.chet_enabled;
    }
    let preferences = voice::save_preferences(home, preferences).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            OpError::new("voice_preferences_conflict", error.to_string())
        } else {
            OpError::io(error)
        }
    })?;
    object(json!({"preferences":preferences}))
}

fn viewed_messages(request: &DaemonRequest) -> Result<Vec<VoiceMessageRef>, OpError> {
    request
        .args
        .get("messages")
        .map(Vec::deserialize)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(OpError::invalid)
}

/// Only narrow the permit for ordinary, bounded batches. Leave all other
/// shapes to the handler, including its original validation order.
pub(crate) fn ordinary_viewed_batch(request: &DaemonRequest) -> Option<Vec<VoiceMessageRef>> {
    for (key, value) in &request.args {
        match key.as_str() {
            "messages" if value.as_array()?.len() <= MAX_VIEWED_SOURCES => {}
            "chet_result_ids" if value.as_array()?.is_empty() => {}
            _ => return None,
        }
    }
    viewed_messages(request).ok()
}

fn viewed(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let messages = viewed_messages(request)?;
    let chet: Vec<uuid::Uuid> = request
        .args
        .get("chet_result_ids")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(OpError::invalid)?
        .unwrap_or_default();
    let count = messages.len() + chet.len();
    if count > MAX_VIEWED_SOURCES || chet.iter().any(uuid::Uuid::is_nil) {
        return Err(OpError::new(
            "invalid_args",
            "Expected at most 128 valid viewed sources",
        ));
    }
    if !chet.is_empty() {
        voice::mark_chet_viewed(home, &chet).map_err(OpError::io)?;
    }
    if !messages.is_empty() {
        voice::mark_viewed(home, &messages).map_err(OpError::io)?;
    }
    object(json!({"observed":count}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updating_other_preferences_does_not_reopen_chet() {
        let directory = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(directory.path()).expect("home");
        let mut preferences = voice::preferences(&home).expect("initial preferences");
        preferences.chet_enabled = false;
        let preferences = voice::save_preferences(&home, preferences).expect("disable Chet");
        let mut legacy = json!(preferences);
        legacy
            .as_object_mut()
            .expect("preferences object")
            .remove("chet_enabled");
        legacy["verbosity"] = json!("detailed");
        let changed = save(
            &home,
            &DaemonRequest {
                v: 1,
                op: "voice_preferences_set".into(),
                args: serde_json::from_value(json!({"preferences":legacy})).expect("request args"),
            },
        )
        .expect("update without changing Chet");
        assert_eq!(changed["preferences"]["chet_enabled"], false);
        assert_eq!(changed["preferences"]["verbosity"], "detailed");
    }
}
