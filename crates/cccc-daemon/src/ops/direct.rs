use super::operation::{Operation, Policy};
use crate::dispatch::{OpError, OpResult, object, required_arg};
use cccc_contracts::{DaemonRequest, direct::*};
use cccc_core::{HomeLayout, direct};
use serde_json::{Value, json};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "connect_direct_status" => Operation::new(Policy::Read, status),
        "connect_direct_configure" => Operation::new(Policy::ResourceOwned, configure),
        "connect_direct_invite"
        | "connect_direct_join"
        | "connect_direct_approve"
        | "connect_direct_revoke"
        | "connect_direct_remove" => Operation::new(Policy::Write, mutate),
        "connect_direct_copy_invite" | "connect_direct_delete_invite" => {
            Operation::new(Policy::Write, mutate)
        }
        _ => return None,
    })
}
fn user(request: &DaemonRequest) -> Result<(), OpError> {
    if request
        .args
        .get("by")
        .and_then(Value::as_str)
        .unwrap_or("user")
        != "user"
    {
        return Err(OpError::new(
            "permission_denied",
            "Only the local administrator can manage direct connections",
        ));
    }
    Ok(())
}
#[cfg(test)]
#[path = "direct_shared_tests.rs"]
mod shared_tests;
#[cfg(test)]
#[path = "direct_tests.rs"]
mod tests;

// Administrator cleanup remains possible for records left by an interrupted
// deletion. New grants and approvals always require an existing Group.
fn management_group(home: &HomeLayout, request: &DaemonRequest) -> Result<String, OpError> {
    let group_id = required_arg(request, "group_id")?;
    match cccc_core::GroupStore::open_readonly(home.clone()).load(&group_id) {
        Ok(group) => cccc_core::permissions::require_group_member(&group, "user")
            .map_err(|error| OpError::new("permission_denied", error.to_string()))?,
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && matches!(
                    request.op.as_str(),
                    "connect_direct_status"
                        | "connect_direct_revoke"
                        | "connect_direct_remove"
                        | "connect_direct_delete_invite"
                ) => {}
        Err(error) => return Err(OpError::not_found(error)),
    }
    Ok(group_id)
}

const DIRECT_HEARTBEAT_STALE_SECONDS: i64 = 25;

pub(super) struct DirectRuntimeSnapshot {
    pub(super) raw: Value,
    pub(super) fresh: bool,
}

pub(super) struct DirectRelationDiagnostics {
    pub(super) online: bool,
    pub(super) health_state: &'static str,
    pub(super) connect_health: &'static str,
    pub(super) invitation_expired: bool,
    pub(super) expired: bool,
    pub(super) channel_error: Option<String>,
    pub(super) connected_at: Option<String>,
    pub(super) last_rx_at: Option<String>,
    pub(super) last_tx_at: Option<String>,
    pub(super) last_exchange_ok_at: Option<String>,
    pub(super) last_exchange_error: Option<String>,
    pub(super) last_exchange_error_at: Option<String>,
    pub(super) heartbeat_stale: bool,
    pub(super) remote_live_version: Option<String>,
    pub(super) catalog_fresh: bool,
    pub(super) catalog_checked_at: Option<String>,
    pub(super) pending_deliveries: Option<usize>,
    pub(super) last_delivery_error: Option<String>,
    pub(super) last_delivery_error_at: Option<String>,
}

impl DirectRelationDiagnostics {
    pub(super) fn effective_last_error(&self) -> Option<String> {
        if self.online {
            self.last_delivery_error
                .clone()
                .or_else(|| self.last_exchange_error.clone())
                .or_else(|| {
                    self.heartbeat_stale
                        .then(|| "Direct peer heartbeat is stale".to_owned())
                })
        } else {
            self.channel_error
                .clone()
                .or_else(|| self.last_delivery_error.clone())
                .or_else(|| self.last_exchange_error.clone())
        }
    }

    pub(super) fn health_json(&self) -> Value {
        json!({
            "state": self.health_state,
            "connected_at": self.connected_at,
            "last_rx_at": self.last_rx_at,
            "last_tx_at": self.last_tx_at,
            "heartbeat_stale": self.heartbeat_stale,
            "catalog_fresh": self.catalog_fresh,
            "catalog_checked_at": self.catalog_checked_at,
            "last_exchange_ok_at": self.last_exchange_ok_at,
            "last_exchange_error": self.last_exchange_error,
            "last_exchange_error_at": self.last_exchange_error_at,
            "pending_deliveries": self.pending_deliveries,
            "last_delivery_error": self.last_delivery_error,
            "last_delivery_error_at": self.last_delivery_error_at,
        })
    }
}

#[derive(Default)]
struct OutboxRelationSummary {
    pending: usize,
    last_error: Option<String>,
    last_error_at: Option<String>,
    last_error_sort_ts: Option<chrono::DateTime<chrono::Utc>>,
    last_error_created_at: String,
}

#[derive(Default)]
pub(super) struct OutboxSummaryIndex {
    unreadable_peers: std::collections::HashSet<String>,
    by_connection: std::collections::HashMap<(String, String), OutboxRelationSummary>,
}

impl OutboxSummaryIndex {
    fn summary(
        &self,
        remote_instance_id: &str,
        connection_id: &str,
    ) -> (Option<usize>, Option<String>, Option<String>) {
        let count_unknown = self.unreadable_peers.contains(remote_instance_id);
        match self
            .by_connection
            .get(&(remote_instance_id.to_owned(), connection_id.to_owned()))
        {
            Some(entry) => (
                (!count_unknown).then_some(entry.pending),
                entry.last_error.clone(),
                entry.last_error_at.clone(),
            ),
            None => ((!count_unknown).then_some(0), None, None),
        }
    }
}

pub(super) fn load_outbox_summary(
    home: &HomeLayout,
    target_peers: &std::collections::HashSet<&str>,
) -> OutboxSummaryIndex {
    if target_peers.is_empty() {
        return OutboxSummaryIndex::default();
    }
    let mut index = OutboxSummaryIndex::default();
    for peer in target_peers {
        let delivery_ids = match cccc_core::connect_delivery::pending_ids_for_peer(home, peer) {
            Ok(ids) => ids,
            Err(_) => {
                index.unreadable_peers.insert((*peer).to_owned());
                continue;
            }
        };
        for delivery_id in delivery_ids {
            let entry = match cccc_core::connect_delivery::load(home, peer, &delivery_id) {
                Ok(Some(entry)) => entry,
                Ok(None) => continue,
                Err(_) => {
                    index.unreadable_peers.insert((*peer).to_owned());
                    continue;
                }
            };
            let Some(connection_id) = entry.work.connection_id() else {
                continue;
            };
            let slot = index
                .by_connection
                .entry(((*peer).to_owned(), connection_id.to_owned()))
                .or_default();
            slot.pending = slot.pending.saturating_add(1);
            if let Some(error) = entry
                .progress
                .last_error
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                // Cancellation normal waiting (`connect_original_pending`) rewrites `next_attempt_at`
                // to now+5s while clearing `needs_receipt=false`, leaving historical `attempts`/`last_error`
                // intact. Only infer failure time when `next_attempt_at` provably reflects failure backoff.
                let from_failure_backoff = entry.progress.attempts > 0
                    && (!matches!(
                        entry.work,
                        cccc_contracts::connect_message::ConnectWork::Cancel(_)
                    ) || entry.progress.needs_receipt);
                let inferred_at = if from_failure_backoff {
                    entry
                        .progress
                        .next_attempt_at
                        .as_deref()
                        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                        .map(|next| {
                            next.with_timezone(&chrono::Utc)
                                - chrono::Duration::seconds(
                                    cccc_core::connect_delivery::retry_backoff_seconds(
                                        entry.progress.attempts,
                                    ),
                                )
                        })
                } else {
                    None
                };
                let observed_at = inferred_at.map(|ts| ts.to_rfc3339());
                let created_at = entry.work.created_at().to_owned();
                let replace = slot.last_error.is_none()
                    || (inferred_at, &created_at)
                        >= (slot.last_error_sort_ts, &slot.last_error_created_at);
                if replace {
                    slot.last_error = Some(error.to_owned());
                    slot.last_error_at = observed_at;
                    slot.last_error_sort_ts = inferred_at;
                    slot.last_error_created_at = created_at;
                }
            }
        }
    }
    index
}

pub(super) fn load_runtime(
    home: &HomeLayout,
    listener: Option<&DirectListener>,
) -> DirectRuntimeSnapshot {
    let mut raw: Value =
        cccc_core::fs::read_json(&home.root().join("state/connect/direct_status.json"))
            .unwrap_or(Value::Null);
    if raw["bind"].as_str() != listener.map(|l| l.bind.as_str()) {
        raw["listener"] = json!(false);
        raw["error"] = Value::Null;
    }
    let fresh = raw["checked_at"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|t| t + chrono::Duration::seconds(10) > chrono::Utc::now());
    DirectRuntimeSnapshot { raw, fresh }
}

fn str_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn diagnose_relation(
    home: &HomeLayout,
    relation: &DirectRelation,
    current: bool,
    runtime: &DirectRuntimeSnapshot,
    outbox: &OutboxSummaryIndex,
) -> DirectRelationDiagnostics {
    let initiated = relation.invitation.is_some();
    let invitation_expired = !direct::unexpired(&relation.expires_at);
    let expired = relation.state == DirectState::Expired
        || (relation.state != DirectState::Active && invitation_expired);
    let online = runtime.fresh
        && current
        && relation.state == DirectState::Active
        && runtime.raw["online"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == &relation.id));
    let channel_error = runtime
        .fresh
        .then(|| str_field(&runtime.raw["errors"], &relation.id))
        .flatten();
    let channel = if runtime.fresh {
        runtime
            .raw
            .get("channels")
            .and_then(|channels| channels.get(&relation.id))
            .unwrap_or(&Value::Null)
    } else {
        &Value::Null
    };
    let connected_at = str_field(channel, "connected_at");
    let last_rx_at = str_field(channel, "last_rx_at");
    let last_tx_at = str_field(channel, "last_tx_at");
    let last_exchange_ok_at = str_field(channel, "last_exchange_ok_at");
    let last_exchange_error = str_field(channel, "last_exchange_error");
    let last_exchange_error_at = str_field(channel, "last_exchange_error_at");
    let heartbeat_stale = online
        && last_rx_at
            .as_deref()
            .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
            .is_some_and(|ts| {
                ts + chrono::Duration::seconds(DIRECT_HEARTBEAT_STALE_SECONDS) < chrono::Utc::now()
            });

    let (
        remote_live_version,
        catalog_fresh,
        catalog_checked_at,
        pending_deliveries,
        last_delivery_error,
        last_delivery_error_at,
    ) = if let Some(remote) = &relation.remote {
        let catalog =
            cccc_core::connect_catalog::load_scoped(home, &remote.instance_id, Some(&relation.id))
                .ok()
                .flatten();
        let live_version = catalog
            .as_ref()
            .and_then(|c| c.remote_client_version.clone());
        let fresh = catalog
            .as_ref()
            .is_some_and(cccc_core::connect_catalog::is_fresh);
        let checked_at = catalog.map(|c| c.checked_at);
        let (pending, delivery_error, delivery_error_at) =
            outbox.summary(&remote.instance_id, &relation.id);
        (
            live_version,
            fresh,
            checked_at,
            pending,
            delivery_error,
            delivery_error_at,
        )
    } else {
        (None, false, None, Some(0), None, None)
    };

    let degraded = online
        && (last_exchange_error.is_some() || last_delivery_error.is_some() || heartbeat_stale);

    let health_state = if !current {
        "replaced"
    } else if relation.state == DirectState::Revoked {
        "revoked"
    } else if relation.state == DirectState::Expired {
        "expired"
    } else if relation.state != DirectState::Active && invitation_expired {
        if initiated {
            "checking_approval"
        } else {
            "expired"
        }
    } else if online && degraded {
        "degraded"
    } else if online {
        "online"
    } else if relation.state == DirectState::Active {
        if channel_error.is_some() {
            "connection_failed"
        } else {
            "active_offline"
        }
    } else if relation.state == DirectState::Pending {
        if channel_error.is_some() {
            "connection_failed"
        } else if initiated {
            "pending"
        } else {
            "needs_approval"
        }
    } else {
        "invited"
    };

    let connect_health = if online && degraded {
        "degraded"
    } else if online {
        "online"
    } else {
        "offline"
    };

    DirectRelationDiagnostics {
        online,
        health_state,
        connect_health,
        invitation_expired,
        expired,
        channel_error,
        connected_at,
        last_rx_at,
        last_tx_at,
        last_exchange_ok_at,
        last_exchange_error,
        last_exchange_error_at,
        heartbeat_stale,
        remote_live_version,
        catalog_fresh,
        catalog_checked_at,
        pending_deliveries,
        last_delivery_error,
        last_delivery_error_at,
    }
}

fn endpoint_json(
    endpoint: &DirectEndpoint,
    live_version: Option<&str>,
    version_observed_at: Option<&str>,
) -> Value {
    let effective_version = live_version.unwrap_or(&endpoint.client_version);
    json!({
        "instance_id": endpoint.instance_id,
        "public_key": endpoint.public_key,
        "client_version": effective_version,
        "live_version": live_version,
        "paired_client_version": endpoint.client_version,
        "version_observed_at": version_observed_at,
        "name": endpoint.name,
        "group_id": endpoint.group_id,
        "generation": endpoint.generation,
        "title": endpoint.title,
    })
}

pub(super) fn connect_instance_json(
    remote: &DirectEndpoint,
    created_at: &str,
    diag: &DirectRelationDiagnostics,
) -> Value {
    let mut value =
        serde_json::to_value(direct::instance(remote, created_at)).expect("ConnectInstance JSON");
    if let Some(obj) = value.as_object_mut() {
        let effective_version = diag
            .remote_live_version
            .as_deref()
            .unwrap_or(&remote.client_version);
        obj.insert("client_version".into(), json!(effective_version));
        obj.insert("live_version".into(), json!(diag.remote_live_version));
        obj.insert("paired_client_version".into(), json!(remote.client_version));
        obj.insert(
            "version_observed_at".into(),
            json!(
                diag.remote_live_version
                    .as_ref()
                    .and(diag.catalog_checked_at.as_ref())
            ),
        );
    }
    value
}

fn status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    let group = management_group(home, request)?;
    let store = direct::load(home).map_err(OpError::io)?;
    let port = store
        .listener
        .as_ref()
        .and_then(|l| l.bind.parse::<std::net::SocketAddr>().ok())
        .map_or(8847, |a| a.port());
    let addresses = cccc_core::local_network::addresses()
        .unwrap_or_default()
        .into_iter()
        .map(|a| DirectAddress {
            interface: a.interface,
            address: std::net::SocketAddr::new(a.ip, port).to_string(),
            bind: std::net::SocketAddr::new(cccc_core::local_network::wildcard(a.ip), port)
                .to_string(),
        })
        .collect::<Vec<_>>();
    let runtime = load_runtime(home, store.listener.as_ref());
    let group_relations: Vec<&DirectRelation> = store
        .relations
        .iter()
        .filter(|r| r.local.group_id == group)
        .collect();
    let target_peers: std::collections::HashSet<&str> = group_relations
        .iter()
        .filter_map(|r| r.remote.as_ref().map(|rem| rem.instance_id.as_str()))
        .collect();
    let outbox = load_outbox_summary(home, &target_peers);
    let local_version = env!("CARGO_PKG_VERSION");
    let relations = group_relations
        .into_iter()
        .map(|r| {
            let current = direct::current(home, &r.local).unwrap_or(false);
            let diag = diagnose_relation(home, r, current, &runtime, &outbox);
            let local = endpoint_json(&r.local, Some(local_version), None);
            let remote = r.remote.as_ref().map(|remote| {
                endpoint_json(
                    remote,
                    diag.remote_live_version.as_deref(),
                    diag.remote_live_version
                        .as_ref()
                        .and(diag.catalog_checked_at.as_deref()),
                )
            });
            json!({
                "id": r.id,
                "local": local,
                "remote": remote,
                "state": r.state,
                "health_state": diag.health_state,
                "initiated": r.invitation.is_some(),
                "current": current,
                "expired": diag.expired,
                "expires_at": r.expires_at,
                "invitation_expired": diag.invitation_expired,
                "invitation_expires_at": r.expires_at,
                "online": diag.online,
                "error": if diag.online { Value::Null } else { diag.channel_error.clone().map_or(Value::Null, Value::String) },
                "health": diag.health_json(),
            })
        })
        .collect::<Vec<_>>();
    object(
        json!({"listener":store.listener,"display_name":store.display_name,"local_client_version":local_version,"addresses":addresses,"runtime":if runtime.fresh{runtime.raw}else{Value::Null},"relations":relations,
        "capabilities":{"reusable_invitations":true,"permanent_invitations":true,"invitation_revocation":true},
        "shared_invitations":store.shared_invitations.iter().filter(|link|link.invitation.host.group_id==group).map(|link|json!({
            "id":link.invitation.id,"address":link.invitation.address,"created_at":link.created_at,"expires_at":link.invitation.expires_at,"uses":link.uses,
            "current":link.invitation.permanent() && direct::current(home,&link.invitation.host).unwrap_or(false),"expired":!direct::unexpired(&link.invitation.expires_at)
        })).collect::<Vec<_>>() }),
    )
}
fn configure(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    let listener: Option<DirectListener> =
        serde_json::from_value(request.args.get("listener").cloned().unwrap_or(Value::Null))
            .map_err(OpError::invalid)?;
    let name = request.args.get("display_name").and_then(Value::as_str);
    let expected: Option<Option<DirectListener>> = request
        .args
        .get("expected_listener")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(OpError::invalid)?;
    direct::configure_checked(home, listener, name, expected.as_ref()).map_err(OpError::io)?;
    object(json!({"configured":true}))
}
fn mutate(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    let group = management_group(home, request)?;
    if matches!(
        request.op.as_str(),
        "connect_direct_invite" | "connect_direct_join"
    ) && direct::load(home)
        .map_err(OpError::io)?
        .display_name
        .is_empty()
    {
        let name = cccc_core::connect::load(home)
            .ok()
            .flatten()
            .and_then(|s| {
                s.directory.and_then(|d| {
                    d.instances
                        .into_iter()
                        .find(|i| i.instance_id == s.instance_id)
                        .map(|i| i.display_name)
                })
            })
            .filter(|s| !s.is_empty())
            .or_else(super::membership::initial_instance_name);
        if let Some(name) = name {
            direct::update(home, |store| {
                if store.display_name.is_empty() {
                    store.display_name = name;
                }
                Ok(())
            })
            .map_err(OpError::io)?;
        }
    }
    let result = match request.op.as_str() {
        "connect_direct_invite" => {
            let expected: Option<DirectListener> = request
                .args
                .get("expected_listener")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(OpError::invalid)?;
            let text = match request.args.get("reusable") {
                Some(Value::Bool(true)) => {
                    if request
                        .args
                        .get("expires_in_seconds")
                        .is_some_and(|value| value.as_i64() != Some(0))
                    {
                        return Err(OpError::invalid(
                            "Reusable invitations are permanent. Omit expires_in_seconds or set it to 0.",
                        ));
                    }
                    direct::shared::create(home, &group, expected.as_ref())
                }
                Some(Value::Bool(false)) | None => {
                    direct::invite_checked(home, &group, expected.as_ref())
                }
                _ => return Err(OpError::invalid("reusable must be a boolean")),
            }
            .map_err(OpError::io)?;
            json!({"invitation":text})
        }
        "connect_direct_copy_invite" => {
            json!({"invitation":direct::shared::copy(home,&group,&required_arg(request,"id")?).map_err(OpError::io)?})
        }
        "connect_direct_delete_invite" => {
            direct::shared::revoke(home, &group, &required_arg(request, "id")?)
                .map_err(OpError::io)?;
            json!({"removed":true})
        }
        "connect_direct_join" => {
            json!({"id":direct::join(home,&group,&required_arg(request,"invitation")?).map_err(OpError::io)?})
        }
        "connect_direct_remove" => {
            direct::remove(home, &group, &required_arg(request, "id")?).map_err(OpError::io)?;
            json!({"removed":true})
        }
        op => {
            direct::set_state(
                home,
                &group,
                &required_arg(request, "id")?,
                op == "connect_direct_approve",
            )
            .map_err(OpError::io)?;
            json!({"updated":true})
        }
    };
    object(result)
}
