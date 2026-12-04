use super::{
    hub::Hub,
    protocol::{self, Request},
};
use anyhow::{Context, Result};
use cccc_contracts::{DaemonRequest, session_node::*};
use cccc_core::session_nodes;
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{sync::Mutex, task::JoinHandle};

#[cfg(test)]
#[path = "hub_delivery_tests.rs"]
mod tests;

pub(crate) async fn daemon(hub: &Hub, op: &str, args: Value) -> Result<Value> {
    let response = hub
        .daemon
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args: args
                .as_object()
                .cloned()
                .context("Expected an argument object")?,
        })
        .await?;
    anyhow::ensure!(response.ok, "Native receive channel is unavailable");
    Ok(Value::Object(response.result))
}

pub(crate) async fn sync_receivers(
    hub: Arc<Hub>,
    node_id: &str,
    epoch: &str,
    connection: &Connection,
    receivers: Arc<Mutex<HashMap<String, JoinHandle<()>>>>,
    sources: Vec<RemoteSessionSource>,
) {
    let mut receivers = receivers.lock().await;
    receivers.retain(|_, task| !task.is_finished());
    for source in sources
        .into_iter()
        .filter(|source| source.alive && source.source.connected)
    {
        if receivers.contains_key(&source.source.source_id) {
            continue;
        }
        let key = source.source.source_id.clone();
        let connection = connection.clone();
        let hub = Arc::clone(&hub);
        let node_id = node_id.to_owned();
        let epoch = epoch.to_owned();
        receivers.insert(
            key,
            tokio::spawn(async move {
                receiver(hub, source, node_id, epoch, connection).await;
            }),
        );
    }
}

async fn receiver(
    hub: Arc<Hub>,
    source: RemoteSessionSource,
    node_id: String,
    epoch: String,
    connection: Connection,
) {
    let id = format!("{}:{}", epoch, uuid::Uuid::new_v4());
    let args = json!({"source_id":source.source.source_id,"connection_id":id});
    let mut attached = false;
    let mut heartbeat = tokio::time::Instant::now() - Duration::from_secs(10);
    loop {
        tokio::select! { _ = connection.closed() => break, _ = tokio::time::sleep(Duration::from_millis(400)) => {} }
        if !hub.current(&node_id, &epoch).await
            || session_nodes::source(&hub.home, &source.source.source_id).is_err()
        {
            break;
        }
        if !attached || heartbeat.elapsed() >= Duration::from_secs(5) {
            let op = if attached {
                "local_session_receiver_heartbeat"
            } else {
                "local_session_receiver_attach"
            };
            if daemon(&hub, op, args.clone()).await.is_err() {
                attached = false;
                continue;
            }
            attached = true;
            heartbeat = tokio::time::Instant::now();
        }
        let next = match daemon(&hub, "local_session_receiver_next", args.clone()).await {
            Ok(next) => next,
            Err(_) => {
                attached = false;
                continue;
            }
        };
        if next["handoff"].is_null() {
            continue;
        }
        let handoff = &next["handoff"];
        let outcome = transfer(&hub, &node_id, &connection, &source, handoff).await;
        let (state, reason) = match outcome {
            SessionNodeDeliveryOutcome::Accepted => ("accepted", String::new()),
            SessionNodeDeliveryOutcome::Rejected { reason } => ("failed", reason),
            SessionNodeDeliveryOutcome::Ambiguous { reason } => ("ambiguous", reason),
            // A definite, pre-submission negative result can use the normal
            // local transport unavailable state; never infer it from a timeout.
            SessionNodeDeliveryOutcome::Unavailable => ("unavailable", String::new()),
        };
        let mut ack = args.clone();
        ack["handoff_id"] = handoff["handoff_id"].clone();
        ack["state"] = json!(state);
        ack["reason"] = json!(reason);
        let _ = daemon(&hub, "local_session_receiver_ack", ack).await;
    }
    let _ = daemon(&hub, "local_session_receiver_detach", args).await;
}

/// Offers one handoff to the device. Everything before the device call runs on
/// the hub and sends nothing, so its failures are definite; only a failure of
/// the call itself leaves the outcome unknown.
async fn transfer(
    hub: &Hub,
    node_id: &str,
    connection: &Connection,
    source: &RemoteSessionSource,
    handoff: &Value,
) -> SessionNodeDeliveryOutcome {
    match prepare(&hub.home, node_id, source, handoff) {
        Ok(delivery) => send(connection, delivery).await.unwrap_or_else(|_| {
            SessionNodeDeliveryOutcome::Ambiguous {
                reason: "Remote native handoff was offered but its result is unknown; automatic replay is blocked".into(),
            }
        }),
        Err(NotSent::Retry) => SessionNodeDeliveryOutcome::Unavailable,
        Err(NotSent::Failed(reason)) => SessionNodeDeliveryOutcome::Rejected { reason },
    }
}

/// Why a handoff never left the hub. Nothing reached the device in either case.
enum NotSent {
    /// The member was paused, switched or added again after the offer, or its
    /// source is at another revision. The daemon checks the member again before
    /// any new offer, so trying again cannot repeat without end.
    Retry,
    /// Another offer would fail the same way, and every unavailable result
    /// costs a delivery record, so this one ends as a failure the sender sees.
    Failed(String),
}

fn prepare(
    home: &cccc_core::HomeLayout,
    node_id: &str,
    source: &RemoteSessionSource,
    handoff: &Value,
) -> std::result::Result<RemoteSessionDelivery, NotSent> {
    let field = |name: &str, missing: &str| {
        handoff[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| NotSent::Failed(missing.into()))
    };
    let group_id = field("group_id", "Handoff Group missing")?;
    let source_revision = field("source_revision", "Handoff source revision missing")?;
    let handoff_id = field("handoff_id", "Handoff ID missing")?;
    let actor_id = field("actor_id", "Handoff Actor missing")?;
    let actor_generation = field("actor_generation", "Handoff Actor generation missing")?;
    let body = field("text", "Handoff text missing")?;
    let event_ids = serde_json::from_value(handoff["event_ids"].clone())
        .map_err(|_| NotSent::Failed("Handoff event IDs missing".into()))?;
    // Reading the memberships loads every Group; one that does not read fails
    // them all until it is repaired, so it is not worth retrying.
    let membership = session_nodes::memberships(home, node_id)
        .map_err(|_| {
            NotSent::Failed(
                "The hub could not read its Group memberships; nothing was sent to the device"
                    .into(),
            )
        })?
        .into_iter()
        .find(|membership| {
            membership.group_id == group_id
                && membership.source_id == source.native_source_id
                && membership.actor_id == actor_id
                && membership.actor_generation == actor_generation
                && membership.enabled
        })
        .ok_or(NotSent::Retry)?;
    if membership.source_revision != source_revision {
        return Err(NotSent::Retry);
    }
    let text = format!(
        "[CCCC remote session · hub_id={}]\nUse this hub_id and the explicit group_id for CCCC tools. Work in your original native session on this machine; files, commands, credentials and approvals remain here.\n\n{body}",
        membership.hub_id
    );
    Ok(RemoteSessionDelivery {
        handoff_id,
        source_id: source.native_source_id.clone(),
        source_revision,
        membership,
        event_ids,
        text,
    })
}

/// The device call. Once the request may have been written, an error leaves
/// the outcome unknown.
async fn send(
    connection: &Connection,
    delivery: RemoteSessionDelivery,
) -> Result<SessionNodeDeliveryOutcome> {
    let response = protocol::call(
        connection,
        &Request::Deliver {
            delivery: Box::new(delivery),
        },
    )
    .await?;
    Ok(serde_json::from_value(response["outcome"].clone())?)
}
