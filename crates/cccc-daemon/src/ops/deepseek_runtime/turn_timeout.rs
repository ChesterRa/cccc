use super::RuntimeEntry;
use super::delivery::TurnDelivery;
use super::delivery_projection::{TurnProjection, append_terminal, persist_message_completed};
use super::turn_failure::settle_sent_request;
use cccc_runtime::deepseek_supervisor::DeepSeekSupervisor;
use serde_json::{Map, json};

fn append_timeout_terminal(
    holder: &RuntimeEntry,
    projection: &TurnProjection<'_>,
) -> std::io::Result<()> {
    append_terminal(
        holder,
        projection,
        "headless.turn.failed",
        Map::from_iter([
            ("event_id".into(), json!(projection.event.id)),
            ("turn_id".into(), json!(projection.turn_id)),
            ("stream_id".into(), json!(projection.stream_id)),
            ("session_id".into(), json!(projection.session_id)),
            ("request_id".into(), json!(projection.request_id)),
            ("status".into(), json!("failed")),
            (
                "error".into(),
                json!({
                    "code": "timeout",
                    "message": "DeepSeek ACP turn timed out"
                }),
            ),
        ]),
        &format!(
            "deepseek.turn:headless.turn.failed:{}:{}",
            projection.event.id, projection.attempt_id
        ),
    )
}

pub(super) fn settle_timed_out_request(
    holder: &RuntimeEntry,
    supervisor: &mut DeepSeekSupervisor,
    projection: &TurnProjection<'_>,
) -> TurnDelivery {
    let Ok(Some(_terminal)) = settle_sent_request(
        holder,
        supervisor,
        projection.session_id,
        projection.request_id,
        false,
    ) else {
        holder.settle_turn_observation(projection.turn_id, None);
        return TurnDelivery::Incomplete;
    };
    if persist_message_completed(projection).is_err() {
        holder.settle_turn_observation(projection.turn_id, None);
        return TurnDelivery::Incomplete;
    }
    let _ = append_timeout_terminal(holder, projection);
    TurnDelivery::Failed("DeepSeek ACP turn timed out".into())
}
