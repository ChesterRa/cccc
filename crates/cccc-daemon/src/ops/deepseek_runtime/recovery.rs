use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};

// One source can have multiple recipients. The same member keeps its
// completion across process restarts, but a replacement with its name does not.
pub(super) fn completion_key(group: &GroupDoc, actor: &Actor, event_id: &str) -> String {
    let delivery = crate::ops::runtime_delivery::delivery_id(
        &group.group_id,
        &actor.id,
        &actor.created_at,
        event_id,
    );
    format!("deepseek.completed:{delivery}")
}

pub(crate) fn has_completed_event(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event_id: &str,
) -> bool {
    crate::ops::local_headless::contains_event_dedupe(
        home,
        &group.group_id,
        &completion_key(group, actor, event_id),
    )
    .unwrap_or(false)
}

#[cfg(unix)]
use crate::ops::runtime_delivery::DeliveryReason;
#[cfg(unix)]
use serde_json::Value;
// An older session owner can survive an update. Decode its results only.
#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TurnDelivery {
    /// The turn completed, now or in an earlier attempt.
    Completed,
    /// The provider ran the turn and reported it failed, or it timed out.
    Failed(DeliveryReason),
    /// Nothing conclusive: not sent, cancelled, or the session broke.
    Incomplete,
}

// The session owner can survive a daemon update. Keep the outcome understood
// by the previous owner and daemon, with the optional code beside it.
#[cfg(unix)]
#[derive(serde::Serialize, serde::Deserialize)]
enum OwnerOutcome {
    Completed,
    Failed(String),
    Incomplete,
}

#[cfg(unix)]
impl TurnDelivery {
    pub(crate) fn from_owner_result(result: &Value) -> Option<Self> {
        match serde_json::from_value(result.get("outcome")?.clone()).ok()? {
            OwnerOutcome::Completed => Some(Self::Completed),
            OwnerOutcome::Failed(text) => {
                let code = result.get("reason_code").and_then(Value::as_str);
                Some(Self::Failed(DeliveryReason {
                    text,
                    code: code.map(str::to_owned),
                }))
            }
            OwnerOutcome::Incomplete => Some(Self::Incomplete),
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn owner_failure_keeps_the_same_wire_outcome_and_carries_an_optional_code() {
    let expected = TurnDelivery::Failed(DeliveryReason::coded(
        "provider refused",
        "credential_rejected",
    ));
    let mut result = serde_json::json!({"outcome":{"Failed":"provider refused"},"reason_code":"credential_rejected"});
    assert_eq!(
        result["outcome"],
        serde_json::json!({"Failed":"provider refused"})
    );
    assert_eq!(TurnDelivery::from_owner_result(&result), Some(expected));

    result
        .as_object_mut()
        .expect("owner result")
        .remove("reason_code");
    assert_eq!(
        TurnDelivery::from_owner_result(&result),
        Some(TurnDelivery::Failed("provider refused".into()))
    );
}
