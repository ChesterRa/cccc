use super::delivery_projection::{
    TurnProjection, activity_detail, agent_message_text, persist_terminal,
};
use super::turn_failure::fail_sent_request;
use super::turn_timeout::settle_timed_out_request;
use super::{cancellation_requested, sessions};
use crate::ops::runtime_delivery::DeliveryReason;
#[cfg(unix)]
use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, Event};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What became of one delivery attempt.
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
    pub(crate) fn owner_result(self, started: bool) -> Value {
        let (outcome, reason_code) = match self {
            Self::Completed => (OwnerOutcome::Completed, None),
            Self::Failed(reason) => (OwnerOutcome::Failed(reason.text), reason.code),
            Self::Incomplete => (OwnerOutcome::Incomplete, None),
        };
        let mut result = json!({"backend":"deepseek","outcome":outcome,"started":started});
        if let Some(code) = reason_code {
            result["reason_code"] = json!(code);
        }
        if matches!(outcome, OwnerOutcome::Completed) {
            result["delivery_evidence"] = json!(DeliveryEvidence::ChannelAccepted);
        }
        result
    }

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
    let mut result = expected.clone().owner_result(true);
    assert_eq!(result["outcome"], json!({"Failed":"provider refused"}));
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

/// Deliver one DeepSeek ACP prompt and persist provider output before the
/// caller records a cursor completion. Anything but `Completed` leaves the
/// source event unread; permanent deployment/context failures also block
/// automatic restart until the actor is explicitly started again.
#[cfg(test)]
pub fn deliver(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
) -> TurnDelivery {
    deliver_marked(
        home,
        group,
        actor,
        event,
        cancelled,
        &AtomicBool::new(false),
        None,
    )
}

/// As [`deliver`], setting `started` right before the request is handed to
/// the provider. A started request may have reached DeepSeek even when the
/// delivery ends incomplete.
pub(crate) fn deliver_marked(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
    started: &AtomicBool,
    target: Option<&crate::session_owner::OwnedTarget>,
) -> TurnDelivery {
    #[cfg(not(unix))]
    let _ = target;
    #[cfg(unix)]
    if crate::session_owner::enabled(home) {
        let Some(text) = crate::ops::actor_delivery_render::render_batch_with_mail_context(
            home,
            group,
            &actor.id,
            std::slice::from_ref(event),
        ) else {
            return TurnDelivery::Incomplete;
        };
        return match crate::session_owner::submit(
            home,
            group,
            actor,
            std::slice::from_ref(event),
            &text,
            cancelled,
            started,
            target,
        ) {
            Ok(result) => {
                started.store(
                    result
                        .get("started")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    Ordering::Release,
                );
                TurnDelivery::from_owner_result(&result).unwrap_or(TurnDelivery::Incomplete)
            }
            Err(_) => TurnDelivery::Incomplete,
        };
    }
    deliver_with_timeout_marked(
        home,
        group,
        actor,
        event,
        cancelled,
        Duration::from_secs(cccc_contracts::DEEPSEEK_TURN_TIMEOUT_SECONDS),
        started,
    )
}

#[cfg(test)]
pub(super) fn deliver_with_timeout(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
    turn_timeout: Duration,
) -> TurnDelivery {
    deliver_with_timeout_marked(
        home,
        group,
        actor,
        event,
        cancelled,
        turn_timeout,
        &AtomicBool::new(false),
    )
}

fn deliver_with_timeout_marked(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    cancelled: &AtomicBool,
    turn_timeout: Duration,
    started: &AtomicBool,
) -> TurnDelivery {
    let Some(payload) = crate::ops::actor_delivery_render::render_batch_with_mail_context(
        home,
        group,
        &actor.id,
        std::slice::from_ref(event),
    ) else {
        return TurnDelivery::Incomplete;
    };
    deliver_prepared_with_timeout(
        home,
        group,
        actor,
        None,
        event,
        &payload,
        cancelled,
        turn_timeout,
        started,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn deliver_prepared(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    generation: &str,
    event: &Event,
    payload: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> TurnDelivery {
    deliver_prepared_with_timeout(
        home,
        group,
        actor,
        Some(generation),
        event,
        payload,
        cancelled,
        Duration::from_secs(cccc_contracts::DEEPSEEK_TURN_TIMEOUT_SECONDS),
        started,
    )
}

#[allow(clippy::too_many_arguments)]
fn deliver_prepared_with_timeout(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    generation: Option<&str>,
    event: &Event,
    payload: &str,
    cancelled: &AtomicBool,
    turn_timeout: Duration,
    started: &AtomicBool,
) -> TurnDelivery {
    if cancelled.load(Ordering::Acquire) {
        return TurnDelivery::Incomplete;
    }
    let key = (group.group_id.clone(), actor.id.clone());
    let holder = sessions().read().ok().and_then(|map| {
        map.get(&key)
            .filter(|entry| generation.is_none_or(|wanted| entry.generation == wanted))
            .cloned()
    });
    let Some(holder) = holder else {
        return TurnDelivery::Incomplete;
    };
    if super::recovery::has_completed_event(home, group, actor, &event.id) {
        return TurnDelivery::Completed;
    }
    let mut payload = payload.to_owned();
    if event.kind == "chat.message" {
        payload.push_str("\n\n[cccc] ");
        payload.push_str(cccc_core::system_prompt::NEW_MESSAGE_MODE_GUIDANCE);
    }
    let instruction_notice = holder.workspace.clone().for_actor(actor).and_then(|scope| {
        crate::ops::instruction_files::check(
            home,
            &group.group_id,
            actor,
            &format!("deepseek:{}", holder.generation),
            &scope.path,
        )
    });
    if let Some(notice) = &instruction_notice {
        payload.push_str("\n\n");
        payload.push_str(&notice.delivery_line());
    }
    if !holder.running.load(Ordering::Acquire) {
        return TurnDelivery::Incomplete;
    }
    let Ok(mut supervisor) = holder.supervisor.lock() else {
        return TurnDelivery::Incomplete;
    };
    if cancelled.load(Ordering::Acquire) || !holder.running.load(Ordering::Acquire) {
        return TurnDelivery::Incomplete;
    }
    let Some(session_id) = supervisor.session_id().map(str::to_owned) else {
        return TurnDelivery::Incomplete;
    };
    started.store(true, Ordering::Release);
    let request_id = match supervisor.enqueue(payload).and_then(|_| {
        supervisor
            .flush_one(&session_id)
            .map(|value| value.unwrap_or_default())
    }) {
        Ok(id) if id > 0 => id,
        _ => return TurnDelivery::Incomplete,
    };
    // The deadline is a silence window: provider progress below moves it.
    let mut turn_deadline = Instant::now() + turn_timeout;
    let attempt_id = format!("{session_id}:{request_id}");
    let turn_id = format!("deepseek:{}:{attempt_id}", event.id);
    let stream_id = format!("{turn_id}:message");
    macro_rules! fail {
        () => {{
            fail_sent_request(&holder, &mut supervisor, &session_id, request_id, false);
            let _ = super::turn_state::append(
                home,
                group,
                actor,
                "headless.turn.failed",
                Map::from_iter([
                    ("event_id".into(), json!(event.id)),
                    ("turn_id".into(), json!(turn_id)),
                    ("session_id".into(), json!(session_id)),
                    ("request_id".into(), json!(request_id)),
                    ("status".into(), json!("failed")),
                    (
                        "error".into(),
                        json!({
                            "code": "delivery_incomplete",
                            "message": "DeepSeek ACP turn ended without a terminal frame"
                        }),
                    ),
                ]),
                Some(&format!(
                    "deepseek.turn:headless.turn.failed:{}:{attempt_id}",
                    event.id
                )),
            );
            return TurnDelivery::Incomplete;
        }};
    }
    if super::turn_state::append(
        home,
        group,
        actor,
        "headless.turn.started",
        Map::from_iter([
            ("event_id".into(), json!(event.id)),
            ("turn_id".into(), json!(turn_id)),
            ("session_id".into(), json!(session_id)),
            ("request_id".into(), json!(request_id)),
            ("status".into(), json!("started")),
        ]),
        Some(&format!("deepseek.turn.started:{}:{attempt_id}", event.id)),
    )
    .is_err()
    {
        fail!();
    }
    let mut update_ordinal = 0_u64;
    let mut message_text = String::new();
    macro_rules! projection {
        () => {
            TurnProjection {
                home,
                group,
                actor,
                event,
                turn_id: &turn_id,
                stream_id: &stream_id,
                session_id: &session_id,
                request_id,
                attempt_id: &attempt_id,
                message_text: &message_text,
            }
        };
    }
    macro_rules! timeout {
        () => {{
            let projection = projection!();
            return settle_timed_out_request(&holder, &mut supervisor, &projection);
        }};
    }
    loop {
        if cancelled.load(Ordering::Acquire) || cancellation_requested(&group.group_id, &actor.id) {
            fail!();
        }
        let remaining = turn_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            timeout!();
        }
        let frame = match supervisor.next_frame(remaining.min(Duration::from_millis(200))) {
            Ok(frame) => frame,
            Err(cccc_runtime::deepseek_supervisor::SupervisorError::Timeout) => {
                if cancelled.load(Ordering::Acquire)
                    || cancellation_requested(&group.group_id, &actor.id)
                {
                    fail!();
                }
                if Instant::now() >= turn_deadline {
                    timeout!();
                }
                continue;
            }
            Err(_) => {
                fail!();
            }
        };
        if frame.get("method") == Some(&Value::String("session/update".into())) {
            let Some(params) = frame.get("params") else {
                fail!();
            };
            if cccc_runtime::deepseek_acp::validate_session_update(&frame, &session_id).is_err() {
                fail!();
            }
            let update = &params["update"];
            let ordinal = update_ordinal;
            update_ordinal = update_ordinal.saturating_add(1);
            let update_key = format!("deepseek.update:{}:{attempt_id}:{ordinal}", event.id);
            let (kind, data) = if let Some(delta) = agent_message_text(update) {
                message_text.push_str(delta);
                (
                    "headless.message.delta",
                    Map::from_iter([
                        ("event_id".into(), json!(event.id)),
                        ("turn_id".into(), json!(turn_id)),
                        ("stream_id".into(), json!(stream_id)),
                        ("delta".into(), json!(delta)),
                    ]),
                )
            } else {
                let update_kind = update
                    .get("sessionUpdate")
                    .and_then(Value::as_str)
                    .unwrap_or("ACP update");
                (
                    "headless.activity.updated",
                    Map::from_iter([
                        ("event_id".into(), json!(event.id)),
                        ("turn_id".into(), json!(turn_id)),
                        (
                            "activity_id".into(),
                            json!(format!("{turn_id}:update:{ordinal}")),
                        ),
                        ("kind".into(), json!("thinking")),
                        ("status".into(), json!("updated")),
                        ("summary".into(), json!(update_kind)),
                        (
                            "detail".into(),
                            json!(activity_detail(update, &holder.private_values)),
                        ),
                        ("raw_item_type".into(), json!(update_kind)),
                    ]),
                )
            };
            if crate::ops::local_headless::append_event_with_dedupe(
                home,
                &group.group_id,
                &actor.id,
                kind,
                data,
                Some(&update_key),
            )
            .is_err()
            {
                fail!();
            }
            turn_deadline = Instant::now() + turn_timeout;
            continue;
        }
        if frame.get("method") == Some(&Value::String("session/request_permission".into())) {
            let Some(params) = frame.get("params").and_then(Value::as_object) else {
                fail!();
            };
            let Ok(permission_id) =
                cccc_runtime::deepseek_acp::permission_request_id(&frame, &session_id)
            else {
                fail!();
            };
            let options = params.get("options").cloned().unwrap_or(Value::Null);
            if supervisor
                .respond_permission(permission_id, &options, false)
                .is_err()
            {
                fail!();
            }
            if crate::ops::local_headless::append_event(
                home,
                &group.group_id,
                &actor.id,
                "headless.permission.responded",
                Map::from_iter([
                    ("event_id".into(), json!(event.id)),
                    ("turn_id".into(), json!(turn_id)),
                    ("session_id".into(), json!(session_id)),
                ]),
            )
            .is_err()
            {
                fail!();
            }
            turn_deadline = Instant::now() + turn_timeout;
            continue;
        }
        if frame.get("id") == Some(&json!(request_id)) {
            let projection = projection!();
            let outcome = persist_terminal(&holder, &mut supervisor, &projection, &frame);
            if outcome == TurnDelivery::Completed
                && let Some(notice) = instruction_notice
            {
                notice.delivered();
            }
            return outcome;
        }
        // A response for an unknown id is rejected by the strict parser. A
        // notification with an unknown method is ignored only after protocol
        // validation, preserving forward-compatible ACP notifications.
    }
}
