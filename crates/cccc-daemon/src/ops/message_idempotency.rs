use cccc_contracts::Event;
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::dispatch::OpError;

/// `Ok(None)` only after a completed read found no earlier record; a request
/// without a client_id is not checked. A read error is not a missing record:
/// callers stop before writing and choose the text for their step below.
pub fn find(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    args: &Map<String, Value>,
) -> std::io::Result<Option<Event>> {
    let Some(client_id) = args
        .get("client_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    absent_if_deleted(
        home,
        group_id,
        ledger::find_idempotent(&path, kind, by, client_id),
    )
}

/// As `find`, for the copy a local relay wrote of `source_event_id`.
pub fn find_relay(
    home: &HomeLayout,
    group_id: &str,
    source_event_id: &str,
) -> std::io::Result<Option<Event>> {
    if names_no_group(group_id) {
        return Ok(None);
    }
    let path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    absent_if_deleted(home, group_id, ledger::find_relay(&path, source_event_id))
}

/// As `find`, for one event by ID.
pub fn find_event(
    home: &HomeLayout,
    group_id: &str,
    event_id: &str,
) -> std::io::Result<Option<Event>> {
    if names_no_group(group_id) {
        return Ok(None);
    }
    let path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    absent_if_deleted(home, group_id, ledger::find_event(&path, event_id))
}

// An ordinary send keeps a caller-written dst_group_id as message data. An ID
// the group store refuses names no Group, so that Group holds no record.
fn names_no_group(group_id: &str) -> bool {
    cccc_core::group::validate_group_id(group_id).is_err()
}

// A Group that no longer exists holds no record, as before these lookups
// reported errors. Only its missing group document proves that; a segment
// that vanished from a live Group is still a failed read.
fn absent_if_deleted(
    home: &HomeLayout,
    group_id: &str,
    lookup: std::io::Result<Option<Event>>,
) -> std::io::Result<Option<Event>> {
    match lookup {
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && GroupStore::new(home.clone())
                    .and_then(|groups| groups.load(group_id))
                    .is_err_and(|missing| missing.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        lookup => lookup,
    }
}

// Member-facing texts name the step that stopped and never carry paths; the
// read error itself stays in the local log.
fn unavailable(code: &str, message: &str, error: &std::io::Error) -> OpError {
    tracing::warn!(%error, code, "message history could not be checked");
    OpError::new(code, message)
}

/// This attempt did not add a message; a task or stored file may exist.
pub fn not_checked(error: std::io::Error) -> OpError {
    unavailable(
        "idempotency_unavailable",
        "CCCC could not check whether this message was already sent. This attempt did not add a message. If you retry later, use the same retry key and identical parameters.",
        &error,
    )
}

const COPY_UNCONFIRMED: &str = "CCCC recorded the source message but could not verify the destination copy. Delivery is unconfirmed. If you retry later, use the same retry key and identical parameters.";

/// The source record exists, from this attempt or an earlier one.
pub fn copy_unconfirmed(error: std::io::Error) -> OpError {
    unavailable("idempotency_unavailable", COPY_UNCONFIRMED, &error)
}

/// The destination send's own key check failed (and was logged) after the
/// source was recorded; other errors pass through unchanged.
pub fn copy_unconfirmed_after_source(error: OpError) -> OpError {
    if error.code == "idempotency_unavailable" {
        OpError::new(error.code, COPY_UNCONFIRMED)
    } else {
        error
    }
}

/// A missing destination copy of a request is completed only after its
/// source is known not to be cancelled.
pub fn cancellation_unconfirmed(error: std::io::Error) -> OpError {
    unavailable(
        "idempotency_unavailable",
        "CCCC could not verify whether the original request was cancelled. This attempt did not send a copy. If you retry later, use the same retry key and identical parameters.",
        &error,
    )
}

/// The local cancellation stands; only its propagation is unconfirmed.
pub fn propagation_unconfirmed(error: std::io::Error) -> OpError {
    unavailable(
        "idempotency_unavailable",
        "CCCC recorded the cancellation locally but could not verify the destination copy. To retry propagation, cancel the same request again later.",
        &error,
    )
}

/// A cross-group reply whose delivery link could not be read; a link that is
/// read and absent keeps its original rejection.
pub fn relation_unconfirmed(error: std::io::Error) -> OpError {
    unavailable(
        "io_error",
        "CCCC could not verify the link between the original message and its copy. This attempt did not send a reply.",
        &error,
    )
}

/// Keep the first cancellation even when a different authorized sender retries.
pub fn find_cancellation(
    path: &std::path::Path,
    source_event_id: &str,
) -> std::io::Result<Option<Event>> {
    ledger::inspect(path, |events, _| {
        events
            .iter()
            .find(|event| {
                event.kind == "chat.reply_request.cancelled"
                    && event.data.get("source_event_id").and_then(Value::as_str)
                        == Some(source_event_id)
            })
            .cloned()
    })
}

/// `find_cancellation` for completing a pending copy of a request. A
/// malformed record before a match fails the check; only a complete scan can
/// rule out a cancellation. Ordinary sends never take this path.
pub fn find_cancellation_validated(
    path: &std::path::Path,
    source_event_id: &str,
) -> std::io::Result<Option<Event>> {
    ledger::find_validated(path, |event| {
        event.kind == "chat.reply_request.cancelled"
            && event.data.get("source_event_id").and_then(Value::as_str) == Some(source_event_id)
    })
}

pub fn tracked_client_id(group_id: &str, by: &str, key: &str) -> String {
    let digest = Sha256::digest(format!("{group_id}\0{by}\0{key}"));
    format!("tracked-send:{digest:.32x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_lookup_returns_only_the_first_match_for_the_source() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("ledger.jsonl");
        let mut first = None;
        for (kind, source, by) in [
            ("runtime.delivery", "wanted", "system"),
            ("chat.reply_request.cancelled", "other", "peer"),
            ("chat.reply_request.cancelled", "wanted", "peer"),
            ("chat.reply_request.cancelled", "wanted", "user"),
        ] {
            let mut event = Event::new(kind, "g_test");
            event.by = by.into();
            event.data.insert("source_event_id".into(), source.into());
            ledger::append(&path, &event).expect("append");
            if kind == "chat.reply_request.cancelled" && source == "wanted" && by == "peer" {
                first = Some(event);
            }
        }
        assert_eq!(find_cancellation(&path, "wanted").expect("lookup"), first);
        assert_eq!(find_cancellation(&path, "absent").expect("missing"), None);
    }

    #[test]
    fn tracked_client_id_matches_python_shape() {
        let value = tracked_client_id("group", "user", "request");
        assert_eq!(value, "tracked-send:abed96f07487e072ead638feb064bf1a");
    }
}
