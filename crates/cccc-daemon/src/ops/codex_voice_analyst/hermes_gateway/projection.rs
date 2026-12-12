use serde_json::Value;

pub(super) fn running_execution(snapshot: &Value) -> Option<u64> {
    if snapshot["running"] == true {
        snapshot["execution_generation"].as_u64()
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Completed,
    Cancelled,
    Failed,
    Unconfirmed,
}

impl Outcome {
    pub(super) fn from_gateway(value: Option<&str>) -> Self {
        match value {
            Some("completed") => Self::Completed,
            Some("cancelled" | "interrupted") => Self::Cancelled,
            Some("failed" | "error") => Self::Failed,
            _ => Self::Unconfirmed,
        }
    }

    pub(super) fn status(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Unconfirmed => "unconfirmed",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum TurnEvent<'a> {
    Started(u64),
    Delta(&'a str),
    Completed {
        execution: u64,
        outcome: Outcome,
        text: Option<&'a str>,
    },
    CancelledBeforeStart,
    Approval(&'a Value),
    ToolActivity {
        tool_id: &'a str,
        name: &'a str,
        phase: &'static str,
    },
}

pub(super) fn for_admission<'a>(
    event: &'a Value,
    admission_id: &str,
    authority_epoch: u64,
    execution: Option<u64>,
) -> Option<TurnEvent<'a>> {
    if event["admission_id"] != admission_id
        || event["authority_epoch"].as_u64() != Some(authority_epoch)
    {
        return None;
    }
    let payload = &event["payload"];
    if payload["admission_id"]
        .as_str()
        .is_some_and(|id| id != admission_id)
    {
        return None;
    }
    let kind = event["type"].as_str()?;
    let event_execution = event["execution_generation"].as_u64();
    if kind == "message.complete"
        && event_execution.is_none()
        && execution.is_none()
        && payload["outcome"] == "cancelled"
    {
        return Some(TurnEvent::CancelledBeforeStart);
    }
    let event_execution = event_execution?;
    if execution.is_some_and(|current| current != event_execution) {
        return None;
    }
    if kind == "message.start" {
        return Some(TurnEvent::Started(event_execution));
    }
    if kind == "message.complete" {
        let outcome = Outcome::from_gateway(payload["outcome"].as_str());
        return Some(TurnEvent::Completed {
            execution: event_execution,
            outcome,
            text: (outcome == Outcome::Completed)
                .then(|| payload["text"].as_str())
                .flatten(),
        });
    }
    if execution != Some(event_execution) {
        return None;
    }
    match kind {
        "message.delta" => payload["text"].as_str().map(TurnEvent::Delta),
        "approval.request" if payload["execution_generation"].as_u64() == execution => {
            Some(TurnEvent::Approval(payload))
        }
        "tool.start" | "tool.complete" => Some(TurnEvent::ToolActivity {
            tool_id: payload["tool_id"].as_str()?,
            name: payload["name"].as_str()?,
            phase: if kind == "tool.start" {
                "started"
            } else if payload["is_error"] == true {
                "failed"
            } else {
                "completed"
            },
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_current_admission_and_execution_can_supply_progress() {
        let mut event = json!({
            "type":"message.delta", "admission_id":"cccc-1", "authority_epoch":4,
            "execution_generation":6, "payload":{"text":"same turn"},
        });
        assert_eq!(
            for_admission(&event, "cccc-1", 4, Some(6)),
            Some(TurnEvent::Delta("same turn"))
        );
        assert_eq!(for_admission(&event, "cccc-1", 3, Some(6)), None);
        assert_eq!(for_admission(&event, "cccc-1", 4, Some(7)), None);
        assert_eq!(for_admission(&event, "cccc-1", 4, None), None);
        event["admission_id"] = json!("manual-1");
        assert_eq!(for_admission(&event, "cccc-1", 4, Some(6)), None);
    }

    #[test]
    fn an_unknown_result_and_a_cancelled_queued_prompt_never_supply_text() {
        let unknown = json!({
            "type":"message.complete", "admission_id":"own", "authority_epoch":4,
            "execution_generation":6, "payload":{"status":"error", "outcome":"unknown", "text":"partial"},
        });
        assert_eq!(
            for_admission(&unknown, "own", 4, Some(6)),
            Some(TurnEvent::Completed {
                execution: 6,
                outcome: Outcome::Unconfirmed,
                text: None,
            })
        );
        let queued = json!({
            "type":"message.complete", "admission_id":"own", "authority_epoch":4,
            "payload":{"outcome":"cancelled"},
        });
        assert_eq!(
            for_admission(&queued, "own", 4, None),
            Some(TurnEvent::CancelledBeforeStart)
        );
        assert_eq!(for_admission(&queued, "own", 4, Some(6)), None);
    }
}
