use cccc_contracts::Event;
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub fn find(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    args: &Map<String, Value>,
) -> Option<Event> {
    let client_id = args
        .get("client_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let path = GroupStore::new(home.clone())
        .ok()?
        .ledger_path(group_id)
        .ok()?;
    ledger::find_idempotent(&path, kind, by, client_id)
        .ok()
        .flatten()
}

pub fn find_relay(home: &HomeLayout, group_id: &str, source_event_id: &str) -> Option<Event> {
    let path = GroupStore::new(home.clone())
        .ok()?
        .ledger_path(group_id)
        .ok()?;
    ledger::find_relay(&path, source_event_id).ok().flatten()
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
