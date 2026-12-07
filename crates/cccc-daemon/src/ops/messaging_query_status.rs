use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{HomeLayout, ledger};
use serde_json::Value;

use crate::dispatch::{OpError, required_arg};

pub(super) fn decorate(
    home: &HomeLayout,
    request: &DaemonRequest,
    mut events: Vec<Event>,
) -> Result<Vec<Value>, OpError> {
    let restrict = super::messaging_status::browser_delivery_restricted(request);
    if restrict {
        events
            .iter_mut()
            .for_each(ledger::restrict_browser_delivery_event);
    }
    let include = [
        (
            "with_obligation_status",
            "retired_bridge",
            "_retired_bridge",
        ),
        (
            "with_obligation_status",
            "connect_cancellation",
            "_connect_cancellation",
        ),
        (
            "with_obligation_status",
            "connect_delivery",
            "_connect_delivery",
        ),
        ("with_read_status", "read_status", "_read_status"),
        (
            "with_obligation_status",
            "obligation_status",
            "_obligation_status",
        ),
        ("with_obligation_status", "user_request", "_user_request"),
        (
            "with_obligation_status",
            "web_model_delivery_status",
            "_web_model_delivery_status",
        ),
    ];
    if !include.iter().any(|(flag, _, _)| bool_arg(request, flag)) {
        return events
            .into_iter()
            .map(|event| serde_json::to_value(event).map_err(OpError::invalid))
            .collect();
    }
    let group_id = required_arg(request, "group_id")?;
    let ids = events
        .iter()
        .map(|event| event.id.clone())
        .collect::<Vec<_>>();
    let statuses = super::messaging_status::for_events(home, &group_id, &ids, restrict)?;
    events
        .into_iter()
        .map(|event| {
            let status = statuses.get(&event.id).and_then(Value::as_object);
            let mut value = serde_json::to_value(event).map_err(OpError::invalid)?;
            let object = value
                .as_object_mut()
                .ok_or_else(|| OpError::invalid("serialized event must be an object"))?;
            for (flag, source, target) in include {
                if bool_arg(request, flag)
                    && let Some(payload) = status.and_then(|item| item.get(source))
                {
                    object.insert(target.into(), payload.clone());
                }
            }
            Ok(value)
        })
        .collect()
}

fn bool_arg(request: &DaemonRequest, name: &str) -> bool {
    request
        .args
        .get(name)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}
