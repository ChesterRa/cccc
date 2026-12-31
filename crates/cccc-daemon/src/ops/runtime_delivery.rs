use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, Event};
use cccc_core::fs::with_exclusive_lock;
use cccc_core::{GroupDoc, GroupStore, HomeLayout, inbox, ledger};
#[cfg(test)]
use serde_json::Map;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::dispatch::OpError;

#[cfg(test)]
mod legacy_read_watermark;
mod stranded_claims;

#[cfg(test)]
use legacy_read_watermark::LegacyReadWatermark;
use stranded_claims::read_stranded_claims;

#[cfg(test)]
pub(super) fn reduced_stranded_claim_events() -> usize {
    stranded_claims::reduced_events()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimResult {
    Claimed,
    Terminal(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome<'a> {
    Claimed,
    Accepted(Option<DeliveryEvidence>),
    Failed(&'a str),
    /// This attempt stopped before any native transport submission.
    Unsubmitted(&'a str),
    /// A definitive failure requiring an explicit delivery request.
    RetriesExhausted(&'a str),
    Ambiguous(&'a str),
    /// Never sent and not to be retried: a newer event supersedes it.
    Withdrawn(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeliveryReason {
    pub(crate) text: String,
    pub(crate) code: Option<String>,
}

impl DeliveryReason {
    pub(crate) fn pi_prompt_rejected() -> Self {
        Self::coded(
            super::codex_voice_analyst::PiPromptRejected.to_string(),
            "pi_prompt_rejected",
        )
    }

    pub(crate) fn coded(text: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            code: Some(code.into()),
        }
    }
}

impl From<String> for DeliveryReason {
    fn from(text: String) -> Self {
        Self { text, code: None }
    }
}

impl From<&str> for DeliveryReason {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

#[derive(Clone, Copy)]
pub struct DeliveryRecord<'a> {
    outcome: DeliveryOutcome<'a>,
    reason_code: Option<&'a str>,
}

impl<'a> From<DeliveryOutcome<'a>> for DeliveryRecord<'a> {
    fn from(outcome: DeliveryOutcome<'a>) -> Self {
        outcome.with_reason_code(None)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum OwnerAcknowledgement {
    Retained,
    KnownAttempt,
    AfterWritePermit { known_only: bool },
    NotOffered,
}

impl<'a> DeliveryOutcome<'a> {
    pub(super) fn with_reason_code(self, reason_code: Option<&'a str>) -> DeliveryRecord<'a> {
        DeliveryRecord {
            outcome: self,
            reason_code,
        }
    }

    fn parts(self) -> (&'static str, &'a str) {
        match self {
            Self::Claimed => ("claimed", ""),
            Self::Accepted(_) => ("accepted", ""),
            Self::Failed(reason) | Self::Unsubmitted(reason) | Self::RetriesExhausted(reason) => {
                ("failed", reason)
            }
            Self::Ambiguous(reason) => ("ambiguous", reason),
            Self::Withdrawn(reason) => ("withdrawn", reason),
        }
    }
}

pub fn delivery_id(
    group_id: &str,
    actor_id: &str,
    actor_created_at: &str,
    source_event_id: &str,
) -> String {
    let seed = [group_id, actor_id, actor_created_at, source_event_id].join("\0");
    let digest = format!("{:x}", Sha256::digest(seed.as_bytes()));
    format!("delivery:{actor_id}:{}", &digest[..24])
}

pub fn append_state<'a>(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_created_at: &str,
    source_event_id: &str,
    transport: &str,
    record: impl Into<DeliveryRecord<'a>>,
) -> Result<Event, OpError> {
    append_state_with_owner(
        home,
        group_id,
        actor_id,
        actor_created_at,
        source_event_id,
        transport,
        record,
        OwnerAcknowledgement::Retained,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append_state_with_owner<'a>(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_created_at: &str,
    source_event_id: &str,
    transport: &str,
    record: impl Into<DeliveryRecord<'a>>,
    owner: OwnerAcknowledgement,
) -> Result<Event, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let DeliveryRecord {
        outcome,
        reason_code,
    } = record.into();
    let (state, reason) = outcome.parts();
    let mut event = Event::new("runtime.delivery", group_id);
    event.by = "system".into();
    event.data = json!({
        "actor_id":actor_id,
        "source_event_id":source_event_id,
        "delivery_id":delivery_id(group_id, actor_id, actor_created_at, source_event_id),
        "state":state,
        "transport":transport,
        "reason":if reason.is_empty() { Value::Null } else { Value::String(reason.into()) },
    })
    .as_object()
    .cloned()
    .expect("runtime delivery data");
    if matches!(state, "failed" | "ambiguous")
        && let Some(code) = reason_code
    {
        event.data.insert("reason_code".into(), json!(code));
    }
    match outcome {
        DeliveryOutcome::Accepted(Some(evidence)) => {
            event
                .data
                .insert("delivery_evidence".into(), json!(evidence));
        }
        DeliveryOutcome::Unsubmitted(_) => {
            event.data.insert("retryable".into(), json!(true));
        }
        DeliveryOutcome::RetriesExhausted(_) => {
            event.data.insert("retryable".into(), json!(false));
        }
        _ => {}
    }
    ledger::append(&store.ledger_path(group_id).map_err(OpError::io)?, &event)
        .map_err(OpError::io)?;
    if !matches!(outcome, DeliveryOutcome::Claimed) {
        use crate::session_owner::{
            acknowledge_event, acknowledge_known_event, track_acknowledgement,
        };
        let acknowledged = match owner {
            OwnerAcknowledgement::Retained => {
                acknowledge_event(home, group_id, actor_id, actor_created_at, source_event_id)
            }
            OwnerAcknowledgement::KnownAttempt => {
                acknowledge_known_event(home, group_id, actor_id, actor_created_at, source_event_id)
            }
            OwnerAcknowledgement::AfterWritePermit { known_only } => track_acknowledgement(
                home,
                group_id,
                actor_id,
                actor_created_at,
                source_event_id,
                transport,
                known_only,
            ),
            OwnerAcknowledgement::NotOffered => Ok(()),
        };
        if let Err(error) = acknowledged {
            // The ledger is committed. An unavailable owner receipt must not
            // invalidate it or invite another native submission.
            tracing::debug!(kind = ?error.kind(), "session owner result acknowledgement is pending");
            if matches!(owner, OwnerAcknowledgement::KnownAttempt) {
                let _ = track_acknowledgement(
                    home,
                    group_id,
                    actor_id,
                    actor_created_at,
                    source_event_id,
                    transport,
                    true,
                );
            }
        }
    }
    Ok(event)
}

/// Records that the host never handed a source to a service principal. There
/// was no external I/O to claim, so this one `failed` fact is the whole
/// delivery. A fact already recorded for this source is kept. Returns the
/// delivery ID and whether this call appended it.
pub(super) fn record_unsent_service_delivery(
    home: &HomeLayout,
    group: &GroupDoc,
    principal: &str,
    principal_generation: &str,
    source_event_id: &str,
    transport: &str,
    reason: &DeliveryReason,
) -> Result<(String, bool), OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    let delivery_id = delivery_id(
        &group.group_id,
        principal,
        principal_generation,
        source_event_id,
    );
    let appended = with_exclusive_lock(&delivery_lock_path(&ledger_path), || {
        let principals = [principal.to_owned()];
        if inbox::delivery_states(home, group, &principals, source_event_id)?
            .contains_key(principal)
        {
            return Ok(false);
        }
        let mut event = Event::new("runtime.delivery", &group.group_id);
        event.by = "system".into();
        event.data = json!({
            "actor_id":principal,
            "source_event_id":source_event_id,
            "delivery_id":delivery_id,
            "state":"failed",
            "transport":transport,
            "reason":reason.text,
            "retryable":false,
        })
        .as_object()
        .cloned()
        .expect("runtime delivery data");
        if let Some(code) = &reason.code {
            event.data.insert("reason_code".into(), json!(code));
        }
        ledger::append(&ledger_path, &event)?;
        Ok(true)
    })
    .map_err(OpError::io)?;
    Ok((delivery_id, appended))
}

pub fn latest_state(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    source_event_id: &str,
) -> Result<Option<(String, String)>, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let group = store.load(group_id).map_err(OpError::io)?;
    Ok(
        inbox::delivery_states(home, &group, &[actor_id.to_owned()], source_event_id)
            .map_err(OpError::io)?
            .remove(actor_id),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClaimPolicy<'a> {
    Automatic,
    CurrentAttempt,
    Explicit,
    GapCatchup(Option<&'a str>),
}

#[derive(Clone, Copy)]
enum ClaimSource<'a> {
    ById(&'a str),
    Pending(&'a Event),
}

pub(super) struct PreparedGapClaim(Option<String>);

pub(super) fn prepare_gap_claim(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_event_id: &str,
) -> Result<Option<PreparedGapClaim>, OpError> {
    let Some(receipt) = inbox::latest_delivery_receipt(home, group, &actor.id, source_event_id)
        .map_err(OpError::io)?
    else {
        return Ok(Some(PreparedGapClaim(None)));
    };
    if receipt.data.get("state").and_then(Value::as_str) != Some("failed")
        || !inbox::delivery_is_unsubmitted(home, group, &actor.id, source_event_id)
            .map_err(OpError::io)?
    {
        return Ok(None);
    }
    crate::session_owner::acknowledge_retryable_event(
        home,
        &group.group_id,
        &actor.id,
        &actor.created_at,
        source_event_id,
    )
    .map_err(OpError::io)?;
    Ok(Some(PreparedGapClaim(Some(receipt.id))))
}

/// Used by gap catch-up to claim a source that either has no delivery record
/// yet or ended with a confirmed pre-submission failure (`failed`, `retryable: true`).
/// Accepted, claimed, ambiguous, withdrawn, retry-exhausted, and legacy unflagged
/// failed records are never claimed here.
pub(super) fn apply_gap_claim(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source: &Event,
    transport: &str,
    prepared: PreparedGapClaim,
) -> Result<bool, OpError> {
    claim_with(
        home,
        group,
        &[(actor, transport)],
        ClaimSource::Pending(source),
        false,
        ClaimPolicy::GapCatchup(prepared.0.as_deref()),
    )
    .map(|(claimed, _)| claimed)
}

#[cfg(test)]
pub(super) fn claim_unclaimed_or_unsubmitted(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source: &Event,
    transport: &str,
) -> Result<bool, OpError> {
    let Some(prepared) = prepare_gap_claim(home, group, actor, &source.id)? else {
        return Ok(false);
    };
    apply_gap_claim(home, group, actor, source, transport, prepared)
}

/// Claims an existing source selected for automatic delivery.
pub(super) fn claim_pending(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source: &Event,
    transport: &str,
    force_ambiguous: bool,
) -> Result<ClaimResult, OpError> {
    claim_one(
        home,
        group,
        actor,
        ClaimSource::Pending(source),
        transport,
        force_ambiguous,
        ClaimPolicy::Automatic,
    )
}

#[cfg(test)]
pub fn claim(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_event_id: &str,
    transport: &str,
    force_ambiguous: bool,
) -> Result<ClaimResult, OpError> {
    claim_one(
        home,
        group,
        actor,
        ClaimSource::ById(source_event_id),
        transport,
        force_ambiguous,
        ClaimPolicy::Automatic,
    )
}

pub(super) fn claim_current_attempt(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_event_id: &str,
    transport: &str,
) -> Result<ClaimResult, OpError> {
    claim_one(
        home,
        group,
        actor,
        ClaimSource::ById(source_event_id),
        transport,
        false,
        ClaimPolicy::CurrentAttempt,
    )
}

pub(super) fn claim_new_source(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_event_id: &str,
    transport: &str,
) -> Result<ClaimResult, OpError> {
    claim_one(
        home,
        group,
        actor,
        ClaimSource::ById(source_event_id),
        transport,
        false,
        ClaimPolicy::GapCatchup(None),
    )
}

fn claim_one(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source: ClaimSource<'_>,
    transport: &str,
    force_ambiguous: bool,
    policy: ClaimPolicy<'_>,
) -> Result<ClaimResult, OpError> {
    let deliveries = [(actor, transport)];
    let (claimed, states) = claim_with(home, group, &deliveries, source, force_ambiguous, policy)?;
    if claimed {
        Ok(ClaimResult::Claimed)
    } else {
        Ok(ClaimResult::Terminal(
            states.get(&actor.id).cloned().unwrap_or_default(),
        ))
    }
}

/// Claims deliveries for an explicit delivery request, which may also retry a
/// delivery whose automatic retries are used up.
pub fn claim_deliveries(
    home: &HomeLayout,
    group: &GroupDoc,
    deliveries: &[(&Actor, &str)],
    source_event_id: &str,
    force_ambiguous: bool,
) -> Result<(bool, HashMap<String, String>), OpError> {
    claim_with(
        home,
        group,
        deliveries,
        ClaimSource::ById(source_event_id),
        force_ambiguous,
        ClaimPolicy::Explicit,
    )
}

fn claim_with(
    home: &HomeLayout,
    group: &GroupDoc,
    deliveries: &[(&Actor, &str)],
    source: ClaimSource<'_>,
    force_ambiguous: bool,
    policy: ClaimPolicy<'_>,
) -> Result<(bool, HashMap<String, String>), OpError> {
    let source_event_id = match source {
        ClaimSource::ById(id) => id,
        ClaimSource::Pending(event) => &event.id,
    };
    if std::env::var_os("CCCC_DELIVERY_QUERY_PROBE").is_some_and(|value| value == "1") {
        cccc_runtime::diagnostic(format_args!(
            "CCCC_DELIVERY_STATE_QUERY {}",
            json!({"group_id":group.group_id,"actors":deliveries.len()})
        ));
    }
    with_delivery_lock(home, &group.group_id, || {
        let actors = deliveries
            .iter()
            .map(|(actor, _)| actor.id.clone())
            .collect::<Vec<_>>();
        let latest = inbox::delivery_states(home, group, &actors, source_event_id)?;
        let (claimable, mut states) = {
            let mut states = HashMap::new();
            let mut claimable = true;
            for (actor, _transport) in deliveries {
                let state = latest
                    .get(&actor.id)
                    .map(|state| state.0.clone())
                    .unwrap_or_default();
                states.insert(actor.id.clone(), state.clone());
                // Checked under the claim lock: a worker may have used up the
                // retries or finalized the source after the caller read its snapshot.
                let gap_blocked = matches!(policy, ClaimPolicy::GapCatchup(_))
                    && latest.contains_key(&actor.id)
                    && !(state == "failed"
                        && inbox::delivery_is_unsubmitted(
                            home,
                            group,
                            &actor.id,
                            source_event_id,
                        )?);
                if gap_blocked
                    || matches!(state.as_str(), "claimed" | "accepted" | "withdrawn")
                    || (state == "ambiguous" && !force_ambiguous)
                    || (matches!(policy, ClaimPolicy::Automatic | ClaimPolicy::CurrentAttempt)
                        && state == "failed"
                        && inbox::delivery_retry_closed(home, group, &actor.id, source_event_id)?)
                {
                    claimable = false;
                    break;
                }
            }
            (claimable, states)
        };
        if !claimable {
            return Ok((false, states));
        }
        if let ClaimPolicy::GapCatchup(expected) = policy {
            let actual =
                inbox::latest_delivery_receipt(home, group, &deliveries[0].0.id, source_event_id)?;
            if actual.as_ref().map(|receipt| receipt.id.as_str()) != expected {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "delivery receipt changed during catch-up preparation",
                ));
            }
        }
        // A terminal append may have succeeded while its owner's Ack exchange
        // failed. Finish that reclamation under the claim lock, before this
        // claim hides the terminal proof.
        for (actor, _) in deliveries {
            if matches!(policy, ClaimPolicy::GapCatchup(_))
                || !actor.external_session_id.is_empty()
                || !states
                    .get(&actor.id)
                    .is_some_and(|state| matches!(state.as_str(), "failed" | "ambiguous"))
            {
                continue;
            }
            let acknowledge = if policy == ClaimPolicy::CurrentAttempt {
                crate::session_owner::acknowledge_known_event
            } else {
                crate::session_owner::acknowledge_event
            };
            acknowledge(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                source_event_id,
            )
            .map_err(std::io::Error::other)?;
        }
        // A previous Foreman's terminal receipt can arrive after catch-up
        // selected this source. Recheck before writing the first new claim.
        if let ClaimSource::Pending(event) = source
            && latest.is_empty()
            && inbox::foreman_delivery_closed_elsewhere(home, group, &deliveries[0].0.id, event)?
        {
            return Ok((false, states));
        }
        for (actor, transport) in deliveries {
            append_state(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                source_event_id,
                transport,
                DeliveryOutcome::Claimed,
            )
            .map_err(|error| std::io::Error::other(error.message))?;
            states.insert(actor.id.clone(), "claimed".into());
        }
        Ok((true, states))
    })
    .map_err(OpError::io)
}

pub fn settle_stranded_claims(home: &HomeLayout, group: &GroupDoc) -> Result<usize, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    with_exclusive_lock(&delivery_lock_path(&ledger_path), || {
        let pending = read_stranded_claims(&ledger_path)?;
        // No outcome is appended unless the complete snapshot was read.
        let mut settled = 0;
        for ((actor_id, source_event_id), transport) in pending {
            let Some(actor) = group.actors.iter().find(|actor| actor.id == actor_id) else {
                continue;
            };
            let retained = crate::session_owner::delivery_fact(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &source_event_id,
                &transport,
            )?;
            if matches!(retained, crate::session_owner::RetainedDelivery::Pending) {
                continue;
            }
            let retained = if transport == "deepseek"
                && matches!(retained, crate::session_owner::RetainedDelivery::Unknown)
                && super::deepseek_runtime::has_completed_event(
                    home,
                    group,
                    actor,
                    &source_event_id,
                ) {
                crate::session_owner::RetainedDelivery::Accepted(Some(
                    cccc_contracts::event::DeliveryEvidence::ChannelAccepted,
                ))
            } else {
                retained
            };
            append_state(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &source_event_id,
                &transport,
                retained_outcome(&retained, Some("daemon_restarted_unconfirmed")),
            )
            .map_err(|error| std::io::Error::other(error.message))?;
            settled += 1;
        }
        Ok(settled)
    })
    .map_err(OpError::io)
}

fn retained_outcome<'a>(
    fact: &'a crate::session_owner::RetainedDelivery,
    unconfirmed_code: Option<&'static str>,
) -> DeliveryRecord<'a> {
    use crate::session_owner::RetainedDelivery;
    match fact {
        RetainedDelivery::Accepted(evidence) => DeliveryOutcome::Accepted(*evidence),
        RetainedDelivery::Unsubmitted => {
            DeliveryOutcome::Unsubmitted("retained operation ended before native input")
        }
        RetainedDelivery::Failed(reason) => {
            return DeliveryOutcome::RetriesExhausted(&reason.text)
                .with_reason_code(reason.code.as_deref());
        }
        RetainedDelivery::Withdrawn => {
            DeliveryOutcome::Withdrawn("retained early Mail notice was withheld")
        }
        RetainedDelivery::Pending | RetainedDelivery::Unknown => {
            return DeliveryOutcome::Ambiguous(
                "daemon restarted before the claimed handoff recorded a verifiable outcome",
            )
            .with_reason_code(unconfirmed_code);
        }
    }
    .into()
}

struct RetainedClaim {
    actor_id: String,
    created: String,
    event_id: String,
    transport: String,
    receipt: Option<String>,
    fact: Option<crate::session_owner::RetainedDelivery>,
    known_only: bool,
}

#[derive(Default)]
pub(crate) struct PreparedRetainedClaims(Vec<RetainedClaim>);

/// Read the original executions without a Group write permit. A failed
/// observation leaves this claim for the next pass and preserves other facts.
pub(crate) fn prepare_retained_claims(
    home: &HomeLayout,
    group_id: &str,
) -> Result<PreparedRetainedClaims, OpError> {
    use crate::session_owner::{
        RetainedDelivery, acknowledge_event, acknowledge_known_event, observe_attempt,
    };
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let group = store.load(group_id).map_err(OpError::io)?;
    let mut prepared = Vec::new();
    for (actor_id, created, event_id, transport, known_only) in
        crate::session_owner::recoveries(home, group_id).map_err(OpError::io)?
    {
        let present = group
            .actors
            .iter()
            .any(|actor| actor.id == actor_id && actor.created_at == created);
        let receipt = inbox::latest_delivery_receipt(home, &group, &actor_id, &event_id)
            .map_err(OpError::io)?;
        let observation = if !present {
            Ok(None)
        } else if receipt.as_ref().is_some_and(|receipt| {
            receipt.data.get("state").and_then(Value::as_str) == Some("claimed")
        }) {
            observe_attempt(home, group_id, &actor_id, &created, &event_id, !known_only).map(Some)
        } else {
            let acknowledge = if known_only {
                acknowledge_known_event
            } else {
                acknowledge_event
            };
            acknowledge(home, group_id, &actor_id, &created, &event_id).map(|()| None)
        };
        match observation {
            Ok(Some(RetainedDelivery::Pending)) => {}
            Ok(fact) => prepared.push(RetainedClaim {
                actor_id,
                created,
                event_id,
                transport,
                receipt: receipt.map(|receipt| receipt.id),
                fact,
                known_only,
            }),
            Err(error) => {
                tracing::debug!(kind = ?error.kind(), %actor_id, "retained delivery is still unconfirmed")
            }
        }
    }
    Ok(PreparedRetainedClaims(prepared))
}

pub(crate) fn apply_retained_claims(
    home: &HomeLayout,
    group_id: &str,
    prepared: PreparedRetainedClaims,
) -> Result<(), OpError> {
    if prepared.0.is_empty() {
        return Ok(());
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let group = store.load(group_id).map_err(OpError::io)?;
    let path = store.ledger_path(group_id).map_err(OpError::io)?;
    with_exclusive_lock(&delivery_lock_path(&path), || {
        for claim in prepared.0 {
            let actor = group
                .actors
                .iter()
                .find(|actor| actor.id == claim.actor_id && actor.created_at == claim.created);
            let Some(actor) = actor else {
                crate::session_owner::forget_recovery(
                    home,
                    group_id,
                    &claim.actor_id,
                    &claim.created,
                    &claim.event_id,
                )?;
                continue;
            };
            let receipt =
                inbox::latest_delivery_receipt(home, &group, &claim.actor_id, &claim.event_id)?;
            if receipt.as_ref().map(|receipt| receipt.id.as_str()) != claim.receipt.as_deref() {
                continue;
            }
            if let Some(fact) = claim.fact {
                if receipt.is_some_and(|receipt| {
                    receipt.data.get("state").and_then(Value::as_str) == Some("claimed")
                        && receipt.data.get("transport").and_then(Value::as_str)
                            == Some(claim.transport.as_str())
                }) {
                    append_state_with_owner(
                        home,
                        group_id,
                        &claim.actor_id,
                        &claim.created,
                        &claim.event_id,
                        &claim.transport,
                        // Live reconciliation can also follow a worker stop,
                        // so the observation alone cannot prove a restart.
                        retained_outcome(&fact, None),
                        OwnerAcknowledgement::AfterWritePermit {
                            known_only: claim.known_only,
                        },
                    )
                    .map_err(|error| std::io::Error::other(error.message))?;
                    super::actor_delivery::record_member_catchup(&group, actor);
                }
            } else {
                crate::session_owner::forget_recovery(
                    home,
                    group_id,
                    &claim.actor_id,
                    &claim.created,
                    &claim.event_id,
                )?;
            }
        }
        Ok(())
    })
    .map_err(OpError::io)
}

/// The caller has retired the previous transport and verified no active turn.
/// A preclaimed handoff is uncertain, never proof that it is safe to resubmit.
pub(super) fn settle_replaced_transport_claims(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    transport: &str,
) -> Result<usize, OpError> {
    settle_claims(
        home,
        group,
        Some((actor_id, transport)),
        "delivery mode changed before the claimed handoff recorded an outcome",
    )
}

/// After an Actor's runtime owner was stopped and its delivery worker joined:
/// record every handoff still claimed, through any transport, as ambiguous, and
/// return all of the Actor's unconfirmed handoffs, oldest first.
///
/// The caller must keep new delivery away from the Actor. A worker can itself
/// record an ambiguous result while it is being stopped, so returning only the
/// claims settled here would omit work the new owner needs to review. Earlier
/// ambiguous handoffs of this member generation are returned as well, and a
/// repeated call appends nothing.
pub(super) fn settle_replaced_owner_claims(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> Result<Vec<String>, OpError> {
    let actor = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", "actor not found"))?;
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    with_exclusive_lock(&delivery_lock_path(&ledger_path), || {
        // The last receipt wins, including a receipt from a different
        // transport. Keep its position so the handoffs stay in ledger order.
        let mut unresolved = HashMap::<String, (Option<String>, usize)>::new();
        let mut position = 0_usize;
        ledger::visit_snapshot_oldest_first(&ledger_path, |event| {
            position += 1;
            if event.kind == "actor.add" {
                let added = event
                    .data
                    .get("actor")
                    .and_then(Value::as_object)
                    .and_then(|actor| actor.get("id"))
                    .and_then(Value::as_str);
                if added == Some(actor_id) {
                    unresolved.clear();
                }
            } else if event.kind == "runtime.delivery"
                && event.data.get("actor_id").and_then(Value::as_str) == Some(actor_id)
                && let Some(source) = event
                    .data
                    .get("source_event_id")
                    .and_then(Value::as_str)
                    .filter(|source| !source.is_empty())
            {
                let transport = event
                    .data
                    .get("transport")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match event.data.get("state").and_then(Value::as_str) {
                    Some("claimed") => {
                        unresolved
                            .insert(source.to_owned(), (Some(transport.to_owned()), position));
                    }
                    Some("ambiguous") => {
                        unresolved.insert(source.to_owned(), (None, position));
                    }
                    _ => {
                        unresolved.remove(source);
                    }
                }
            }
            std::ops::ControlFlow::Continue(())
        })?;
        let mut unresolved = unresolved.into_iter().collect::<Vec<_>>();
        unresolved.sort_by_key(|(_, (_, position))| *position);
        for (source, (claimed_transport, _)) in &unresolved {
            if let Some(transport) = claimed_transport {
                append_state(
                    home,
                    &group.group_id,
                    actor_id,
                    &actor.created_at,
                    source,
                    transport,
                    DeliveryOutcome::Ambiguous(
                        "runtime replaced before the claimed handoff recorded an outcome",
                    ),
                )
                .map_err(|error| std::io::Error::other(error.message))?;
            }
        }
        Ok(unresolved.into_iter().map(|(source, _)| source).collect())
    })
    .map_err(OpError::io)
}

fn settle_claims(
    home: &HomeLayout,
    group: &GroupDoc,
    replacement: Option<(&str, &str)>,
    reason: &str,
) -> Result<usize, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    with_exclusive_lock(&delivery_lock_path(&ledger_path), || {
        let pending = read_stranded_claims(&ledger_path)?;
        let mut settled = 0;
        for ((actor_id, source_event_id), transport) in pending {
            let Some(actor) = group.actors.iter().find(|actor| actor.id == actor_id) else {
                continue;
            };
            if replacement.is_some_and(|(id, current)| actor_id != id || transport == current) {
                continue;
            }
            append_state(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &source_event_id,
                &transport,
                DeliveryOutcome::Ambiguous(reason),
            )
            .map_err(|error| std::io::Error::other(error.message))?;
            settled += 1;
        }
        Ok(settled)
    })
    .map_err(OpError::io)
}

/// Why a stale Mail notice is withdrawn instead of delivered.
pub const STALE_MAIL_NOTICE: &str =
    "Mail notice withdrawn: its Mail was read, answered, or delivered";

/// A Mail notice none of whose Mail still awaits `actor_id`. Every transport
/// checks this right before handing a notice over, retries included. A failed
/// check keeps the notice: a redundant reminder is safer than a lost one.
pub fn is_stale_mail_notice(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    event: &Event,
) -> bool {
    if inbox::targeted_prompt_kind(event) != Some("mail_notice") {
        return false;
    }
    let mail = event
        .data
        .get("context")
        .and_then(|context| context.get("source_event_ids"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    cccc_core::mail_pending::still_awaited(home, group, actor_id, &mail)
        .is_ok_and(|awaited| awaited.is_empty())
}

fn delivery_lock_path(ledger_path: &Path) -> PathBuf {
    ledger_path
        .parent()
        .expect("group ledger has a parent")
        .join("state/ledger/runtime_delivery.lock")
}

pub(super) fn with_delivery_lock<T>(
    home: &HomeLayout,
    group_id: &str,
    operation: impl FnOnce() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let path = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    with_exclusive_lock(&delivery_lock_path(&path), operation)
}

pub fn pending_sources(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    limit: usize,
) -> Result<Vec<Event>, OpError> {
    inbox::pending_deliveries(home, group, &actor.id, limit).map_err(OpError::io)
}

/// Read unsettled `claimed` deliveries from the Group ledger without mutating
/// state or creating a lock file. The runtime delivery lock that
/// `read_stranded_claims` expects is not needed here: callers run as Group
/// reads, which exclude daemon writers, and a torn line returns an error.
pub(super) fn unsettled_claims(
    home: &HomeLayout,
    group: &GroupDoc,
) -> Result<Vec<(String, String, String)>, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    let pending = read_stranded_claims(&ledger_path).map_err(OpError::io)?;
    Ok(pending
        .into_iter()
        .map(|((actor_id, source_event_id), transport)| (actor_id, source_event_id, transport))
        .collect())
}

#[cfg(test)]
fn legacy_pending_sources(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    limit: usize,
) -> Result<Vec<Event>, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    ledger::inspect(&path, |events, _| {
        let generation = events
            .iter()
            .rposition(|event| {
                event.kind == "actor.add"
                    && event
                        .data
                        .get("actor")
                        .and_then(Value::as_object)
                        .and_then(|value| value.get("id"))
                        .and_then(Value::as_str)
                        == Some(actor.id.as_str())
            })
            .map(|index| index + 1)
            .unwrap_or(0);
        let generation_events = &events[generation..];
        let legacy_read_watermark = LegacyReadWatermark::from_events(generation_events, &actor.id);
        let mut latest = Map::<String, Value>::new();
        for event in generation_events {
            if event.kind != "runtime.delivery"
                || event.data.get("actor_id").and_then(Value::as_str) != Some(actor.id.as_str())
            {
                continue;
            }
            if let (Some(source), Some(state)) = (
                event.data.get("source_event_id").and_then(Value::as_str),
                event.data.get("state").and_then(Value::as_str),
            ) {
                latest.insert(
                    source.to_owned(),
                    json!({"state":state,"retryable":event.data.get("retryable")}),
                );
            }
        }
        let mut pending = Vec::new();
        for event in generation_events {
            if event.by == actor.id {
                continue;
            }
            let state = latest
                .get(&event.id)
                .and_then(|value| value["state"].as_str())
                .unwrap_or_default();
            let retryable = state == "failed"
                && latest
                    .get(&event.id)
                    .is_some_and(|value| value["retryable"] == true);
            let addressed = if event.kind == "chat.message" {
                let mode = event
                    .data
                    .get("message_mode")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                (matches!(mode, "send" | "request_reply")
                    || (mode == "mail" && (state == "claimed" || retryable)))
                    && inbox::is_for_actor(group, event, &actor.id)
            } else if event.kind == "system.notify" {
                if legacy_read_watermark.covers_notification(event) {
                    continue;
                }
                super::actor_delivery::event_targets_actor(group, event, &actor.id)
            } else {
                false
            };
            if !addressed {
                continue;
            }
            let exhausted = state == "failed"
                && latest
                    .get(&event.id)
                    .is_some_and(|value| value["retryable"] == false);
            // Native transport rejections are explicit failures, not an
            // automatic retry loop that can starve subsequent messages; nor is a
            // delivery whose automatic retries are used up.
            // message_deliver still allows an operator to retry them.
            if !matches!(state, "accepted" | "ambiguous" | "withdrawn")
                && !exhausted
                && (state != "failed" || actor.external_session_id.is_empty() || retryable)
            {
                pending.push(event.clone());
                if pending.len() >= limit.max(1) {
                    break;
                }
            }
        }
        pending
    })
    .map_err(OpError::io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn prepared_gap_claim_cannot_hide_a_later_receipt_with_the_same_state() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("gap claim proof", "").expect("group");
        let actor = Actor::new("peer");
        group.actors.push(actor.clone());
        store.save(&group).expect("save");
        let source = Event::new("chat.message", &group.group_id);
        let append = |outcome| {
            append_state(
                &home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &source.id,
                "pty",
                outcome,
            )
            .expect("receipt")
        };
        append(DeliveryOutcome::Unsubmitted("first refusal"));
        let prepared = prepare_gap_claim(&home, &group, &actor, &source.id)
            .expect("prepare")
            .expect("eligible");
        append(DeliveryOutcome::Claimed);
        let latest = append(DeliveryOutcome::Unsubmitted("second refusal"));
        assert!(apply_gap_claim(&home, &group, &actor, &source, "pty", prepared).is_err());
        let observed = inbox::latest_delivery_receipt(&home, &group, &actor.id, &source.id)
            .expect("observe")
            .expect("receipt");
        assert_eq!(observed.id, latest.id);
        let current = prepare_gap_claim(&home, &group, &actor, &source.id)
            .expect("prepare current")
            .expect("eligible");
        assert!(apply_gap_claim(&home, &group, &actor, &source, "pty", current).expect("claim"));
    }

    #[test]
    fn foreman_role_automatic_claim_rechecks_a_prepared_candidate() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("Foreman catch-up", "").expect("group");
        let former = Actor::new("former");
        let successor = Actor::new("successor");
        group.actors.push(successor.clone());
        store.save(&group).expect("save successor");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let mut source = Event::new("chat.message", &group.group_id);
        source.by = "user".into();
        source.data = json!({"to":["@foreman"],"text":"old send","message_mode":"send"})
            .as_object()
            .expect("message data")
            .clone();
        ledger::append(&path, &source).expect("append message");

        let candidates = pending_sources(&home, &group, &successor, 10).expect("pending");
        assert_eq!(
            candidates.iter().map(|event| &event.id).collect::<Vec<_>>(),
            [&source.id]
        );
        let prepared = prepare_gap_claim(&home, &group, &successor, &source.id)
            .expect("prepare gap")
            .expect("pending gap");
        append_state_with_owner(
            &home,
            &group.group_id,
            &former.id,
            &former.created_at,
            &source.id,
            "pty",
            DeliveryOutcome::Accepted(None),
            OwnerAcknowledgement::NotOffered,
        )
        .expect("settle former delivery after preparing the gap");

        assert!(
            !apply_gap_claim(&home, &group, &successor, &source, "pty", prepared)
                .expect("skip settled gap")
        );
        assert!(matches!(
            claim_pending(
                &home,
                &group,
                &successor,
                &candidates[0],
                "local_session",
                false
            )
            .expect("recheck delayed automatic claim"),
            ClaimResult::Terminal(_)
        ));
        assert!(
            inbox::latest_delivery_receipt(&home, &group, &successor.id, &source.id)
                .expect("current receipt")
                .is_none()
        );
    }

    #[test]
    fn replaced_owner_keeps_all_unconfirmed_handoffs_without_replaying_them() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("native replacement", "").expect("group");
        let actor = Actor::new("old");
        let other = Actor::new("other");
        group.actors.extend([actor.clone(), other.clone()]);
        store.save(&group).expect("save group");

        let receipt = |who: &Actor, source: &str, transport: &str, outcome: DeliveryOutcome<'_>| {
            append_state(
                &home,
                &group.group_id,
                &who.id,
                &who.created_at,
                source,
                transport,
                outcome,
            )
            .expect("delivery receipt");
        };
        receipt(
            &actor,
            "older-ambiguous",
            "local_session",
            DeliveryOutcome::Ambiguous("unknown"),
        );
        receipt(
            &actor,
            "claimed-z",
            "local_session",
            DeliveryOutcome::Claimed,
        );
        receipt(
            &actor,
            "claimed-a",
            "local_session",
            DeliveryOutcome::Claimed,
        );
        receipt(
            &actor,
            "accepted",
            "local_session",
            DeliveryOutcome::Claimed,
        );
        receipt(
            &actor,
            "accepted",
            "local_session",
            DeliveryOutcome::Accepted(None),
        );
        receipt(
            &actor,
            "unsubmitted",
            "local_session",
            DeliveryOutcome::Claimed,
        );
        receipt(
            &actor,
            "unsubmitted",
            "local_session",
            DeliveryOutcome::Unsubmitted("receiver unavailable"),
        );
        receipt(&actor, "pty-claim", "pty", DeliveryOutcome::Claimed);
        receipt(
            &other,
            "other-claim",
            "local_session",
            DeliveryOutcome::Claimed,
        );
        receipt(
            &actor,
            "changed-transport",
            "local_session",
            DeliveryOutcome::Ambiguous("old"),
        );
        receipt(
            &actor,
            "changed-transport",
            "pty",
            DeliveryOutcome::Accepted(None),
        );

        // Every transport's open claim may have reached the replaced owner.
        let expected = vec!["older-ambiguous", "claimed-z", "claimed-a", "pty-claim"];
        assert_eq!(
            settle_replaced_owner_claims(&home, &group, &actor.id).expect("settle"),
            expected
        );
        assert_eq!(
            settle_replaced_owner_claims(&home, &group, &actor.id).expect("settle again"),
            expected
        );
        for source in ["older-ambiguous", "claimed-z", "claimed-a"] {
            assert_eq!(
                claim(&home, &group, &actor, source, "local_session", false).expect("retry"),
                ClaimResult::Terminal("ambiguous".into())
            );
        }
        assert_eq!(
            claim(&home, &group, &actor, "pty-claim", "pty", false).expect("retry"),
            ClaimResult::Terminal("ambiguous".into())
        );
        assert_eq!(
            latest_state(&home, &group.group_id, &actor.id, "accepted").expect("accepted"),
            Some(("accepted".into(), "local_session".into()))
        );
        assert_eq!(
            latest_state(&home, &group.group_id, &actor.id, "unsubmitted").expect("unsubmitted"),
            Some(("failed".into(), "local_session".into()))
        );
        assert_eq!(
            latest_state(&home, &group.group_id, &actor.id, "pty-claim").expect("pty"),
            Some(("ambiguous".into(), "pty".into()))
        );
        assert_eq!(
            latest_state(&home, &group.group_id, &other.id, "other-claim").expect("other"),
            Some(("claimed".into(), "local_session".into()))
        );
        let events =
            ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger")).expect("events");
        assert_eq!(
            events
                .iter()
                .filter(|event| {
                    event.kind == "runtime.delivery"
                        && event.data["actor_id"] == actor.id
                        && event.data["source_event_id"] == "claimed-z"
                        && event.data["state"] == "ambiguous"
                })
                .count(),
            1,
            "repeating the operation must not append another uncertainty receipt"
        );
    }

    #[test]
    fn native_replacement_ignores_claims_from_an_earlier_actor_registration() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("actor generation", "").expect("group");
        let actor = Actor::new("peer");
        group.actors.push(actor.clone());
        store.save(&group).expect("group");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        append_state(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "earlier",
            "local_session",
            DeliveryOutcome::Claimed,
        )
        .expect("previous claim");
        let mut added = Event::new("actor.add", &group.group_id);
        added.data = json!({"actor":{"id":actor.id}})
            .as_object()
            .expect("actor data")
            .clone();
        ledger::append(&path, &added).expect("new actor registration");
        append_state(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "current",
            "local_session",
            DeliveryOutcome::Claimed,
        )
        .expect("current claim");

        assert_eq!(
            settle_replaced_owner_claims(&home, &group, &actor.id).expect("settle"),
            ["current"]
        );
    }

    #[test]
    #[ignore = "operator-supplied copied real groups only"]
    fn real_group_delivery_queries_match_history() {
        let root = std::env::var_os("CCCC_REAL_REPLAY_HOME").expect("real copied home required");
        let home = HomeLayout::from_path(root).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let groups = store.list().expect("registered groups");
        assert!(
            !groups.is_empty(),
            "empty replay cannot prove delivery parity"
        );
        for meta in groups {
            let group = store.load(&meta.group_id).expect("group");
            let check = |stage: &str| {
                let mut queried = 0;
                for actor in &group.actors {
                    for limit in [1, 20, 256] {
                        let expected = legacy_pending_sources(&home, &group, actor, limit)
                            .expect("legacy pending");
                        let actual = pending_sources(&home, &group, actor, limit)
                            .expect("projected pending");
                        assert_eq!(
                            serde_json::to_value(actual).expect("actual"),
                            serde_json::to_value(expected).expect("expected"),
                            "pending delivery differs from history"
                        );
                        queried += 1;
                    }
                }
                let latest = ledger::inspect(
                    &store.ledger_path(&group.group_id).expect("ledger"),
                    |events, _| {
                        let mut latest = std::collections::BTreeMap::new();
                        for event in events
                            .iter()
                            .filter(|event| event.kind == "runtime.delivery")
                        {
                            if let (Some(actor), Some(source)) = (
                                event.data.get("actor_id").and_then(Value::as_str),
                                event.data.get("source_event_id").and_then(Value::as_str),
                            ) {
                                latest.insert(
                                    (actor.to_owned(), source.to_owned()),
                                    (
                                        event
                                            .data
                                            .get("state")
                                            .and_then(Value::as_str)
                                            .unwrap_or_default()
                                            .to_owned(),
                                        event
                                            .data
                                            .get("transport")
                                            .and_then(Value::as_str)
                                            .unwrap_or_default()
                                            .to_owned(),
                                    ),
                                );
                            }
                        }
                        latest
                    },
                )
                .expect("legacy latest");
                let mut checked = 0;
                for ((actor, source), state) in latest.iter().take(256) {
                    assert_eq!(
                        latest_state(&home, &group.group_id, actor, source)
                            .expect("projected latest"),
                        Some(state.clone())
                    );
                    checked += 1;
                }
                println!(
                    "{}",
                    json!({"group_id":group.group_id,"pending_queries":queried,"latest_queries":checked,"stage":stage})
                );
            };
            check("cold");
            // Replay actual captured records, never padding or generated bodies.
            let path = store.ledger_path(&group.group_id).expect("ledger");
            let mut seeds = std::collections::BTreeMap::new();
            ledger::visit_snapshot_oldest_first(&path, |event| {
                let mode = event
                    .data
                    .get("message_mode")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if matches!(
                    event.kind.as_str(),
                    "actor.add" | "chat.read" | "runtime.delivery" | "system.notify"
                ) || (event.kind == "chat.message"
                    && matches!(mode, "mail" | "send" | "request_reply"))
                {
                    seeds.insert((event.kind.clone(), mode.to_owned()), event);
                }
                std::ops::ControlFlow::Continue(())
            })
            .expect("captured replay seeds");
            assert!(!seeds.is_empty(), "real delivery records required");
            for seed in seeds.values() {
                let mut replay = Event::new(&seed.kind, &group.group_id);
                replay.by = seed.by.clone();
                replay.scope_key = seed.scope_key.clone();
                replay.data = seed.data.clone();
                ledger::append(&path, &replay).expect("replay actual event");
            }
            check("append");
            if let Some(actor) = group.actors.iter().find(|actor| actor.enabled) {
                inbox::consume_unread(&home, &group, &actor.id, "user", 1)
                    .expect("durable real Mail cursor");
            }
            check("cursor");
            let seed = seeds.values().next().expect("seed");
            let mut external = Event::new(&seed.kind, &group.group_id);
            external.by = seed.by.clone();
            external.scope_key = seed.scope_key.clone();
            external.data = seed.data.clone();
            let mut bytes = serde_json::to_vec(&external).expect("external event");
            bytes.push(b'\n');
            use std::io::Write;
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .expect("external writer")
                .write_all(&bytes)
                .expect("external growth without callback");
            check("external-growth");
            cccc_core::ledger_archive::compact(
                &home,
                &group.group_id,
                "real delivery parity replay",
            )
            .expect("real-history rotation");
            check("rotation");
        }
    }

    #[test]
    #[ignore = "operator-supplied copied real groups only"]
    fn real_group_startup_claims_match_history() {
        let root = std::env::var_os("CCCC_REAL_REPLAY_HOME").expect("real copied home required");
        let home = HomeLayout::from_path(root).expect("home");
        let store = GroupStore::new(home).expect("store");
        let groups = store.list().expect("registered real groups");
        assert!(
            !groups.is_empty(),
            "empty replay cannot prove claim recovery"
        );
        for group in groups {
            let path = store.ledger_path(&group.group_id).expect("ledger");
            // Preserve the old indexed reducer as a private-data oracle. It
            // deliberately retains terminal states before selecting claims.
            let expected = ledger::inspect(&path, |events, _| {
                let mut latest = HashMap::<(String, String), (String, String)>::new();
                for event in events {
                    if event.kind == "actor.add" {
                        let actor = event
                            .data
                            .get("actor")
                            .and_then(Value::as_object)
                            .and_then(|actor| actor.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if !actor.is_empty() {
                            latest.retain(|(id, _), _| id != actor);
                        }
                    } else if event.kind == "runtime.delivery" {
                        let actor = event
                            .data
                            .get("actor_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let source = event
                            .data
                            .get("source_event_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if !actor.is_empty() && !source.is_empty() {
                            latest.insert(
                                (actor.to_owned(), source.to_owned()),
                                (
                                    event
                                        .data
                                        .get("state")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_owned(),
                                    event
                                        .data
                                        .get("transport")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_owned(),
                                ),
                            );
                        }
                    }
                }
                latest
                    .into_iter()
                    .filter_map(|(key, (state, transport))| {
                        (state == "claimed").then_some((key, transport))
                    })
                    .collect::<HashMap<_, _>>()
            })
            .expect("legacy claim reducer");
            let actual = read_stranded_claims(&path).expect("streamed claims");
            assert_eq!(
                actual, expected,
                "startup claim reducer differs from history"
            );
            println!(
                "{}",
                json!({"group_id":group.group_id,"stranded_claims":actual.len()})
            );
        }
    }

    #[test]
    fn concurrent_claims_are_unique_and_restart_settles_the_stranded_claim() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("runtime delivery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");

        let barrier = Arc::new(Barrier::new(2));
        let results = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..2 {
                let barrier = barrier.clone();
                let home = &home;
                let group = &group;
                let actor = &actor;
                handles.push(scope.spawn(move || {
                    barrier.wait();
                    claim(home, group, actor, "source-1", "pty", false).expect("claim")
                }));
            }
            handles
                .into_iter()
                .map(|handle| handle.join().expect("claim thread"))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == ClaimResult::Claimed)
                .count(),
            1
        );
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == ClaimResult::Terminal("claimed".into()))
                .count(),
            1
        );

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let states = ledger::read_all(&ledger_path)
            .expect("ledger")
            .into_iter()
            .filter(|event| event.kind == "runtime.delivery")
            .map(|event| {
                event
                    .data
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(states, ["claimed"]);

        assert_eq!(settle_stranded_claims(&home, &group).expect("settle"), 1);
        let settled = inbox::latest_delivery_receipt(&home, &group, &actor.id, "source-1")
            .expect("receipt")
            .expect("settled receipt");
        assert_eq!(settled.data["reason_code"], "daemon_restarted_unconfirmed");
        assert_eq!(
            latest_state(&home, &group.group_id, &actor.id, "source-1")
                .expect("latest")
                .expect("state")
                .0,
            "ambiguous"
        );
        assert_eq!(
            claim(&home, &group, &actor, "source-1", "pty", false).expect("blocked retry"),
            ClaimResult::Terminal("ambiguous".into())
        );
        assert_eq!(
            claim(&home, &group, &actor, "source-1", "pty", true).expect("forced retry"),
            ClaimResult::Claimed
        );
    }

    #[test]
    fn pending_sources_apply_legacy_read_watermark_to_notification_prefix() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("legacy read recovery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");

        let mut old_message = Event::new("chat.message", &group.group_id);
        old_message.by = "user".into();
        old_message.data = json!({"to":["peer1"],"text":"already read"})
            .as_object()
            .cloned()
            .expect("message data");
        ledger::append(&ledger_path, &old_message).expect("old message");
        let mut first_notice = Event::new("system.notify", &group.group_id);
        first_notice.by = "system".into();
        first_notice.data = json!({
            "to":["peer1"],
            "kind":"info",
            "context":{"event_id":old_message.id}
        })
        .as_object()
        .cloned()
        .expect("notice data");
        ledger::append(&ledger_path, &first_notice).expect("first notice");
        let mut watermark_notice = Event::new("system.notify", &group.group_id);
        watermark_notice.by = "system".into();
        watermark_notice.data = json!({"to":["peer1"],"kind":"unread_nudge"})
            .as_object()
            .cloned()
            .expect("notice data");
        ledger::append(&ledger_path, &watermark_notice).expect("watermark notice");
        let mut read = Event::new("chat.read", &group.group_id);
        read.by = actor.id.clone();
        read.data = json!({"actor_id":actor.id,"event_id":watermark_notice.id})
            .as_object()
            .cloned()
            .expect("read data");
        ledger::append(&ledger_path, &read).expect("legacy read watermark");
        let mut late_linked_notice = Event::new("system.notify", &group.group_id);
        late_linked_notice.by = "system".into();
        late_linked_notice.data = json!({
            "to":["peer1"],
            "kind":"unread_nudge",
            "context":{"event_id":old_message.id}
        })
        .as_object()
        .cloned()
        .expect("late linked notice data");
        ledger::append(&ledger_path, &late_linked_notice).expect("late linked notice");
        let mut current_notice = Event::new("system.notify", &group.group_id);
        current_notice.by = "system".into();
        current_notice.data = json!({"to":["peer1"],"kind":"info"})
            .as_object()
            .cloned()
            .expect("current notice data");
        ledger::append(&ledger_path, &current_notice).expect("current notice");
        let mut current = Event::new("chat.message", &group.group_id);
        current.by = "user".into();
        current.data = json!({"to":["peer1"],"text":"current","message_mode":"send"})
            .as_object()
            .cloned()
            .expect("current data");
        ledger::append(&ledger_path, &current).expect("current message");

        let pending = pending_sources(&home, &group, &actor, 10).expect("pending sources");

        assert_eq!(
            pending
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>(),
            [current_notice.id.as_str(), current.id.as_str()]
        );
    }

    #[test]
    fn batch_claim_rejects_a_conflict_before_claiming_other_recipients() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("runtime delivery batch", "").expect("group");
        let first = Actor::new("peer1");
        let second = Actor::new("peer2");
        group.actors.extend([first.clone(), second.clone()]);
        store.save(&group).expect("save actors");

        assert_eq!(
            claim(&home, &group, &second, "source-1", "pty", false).expect("reserve second"),
            ClaimResult::Claimed
        );
        let requests = [(&first, "pty"), (&second, "pty")];
        let (claimed, states) =
            claim_deliveries(&home, &group, &requests, "source-1", false).expect("batch claim");

        assert!(!claimed);
        assert_eq!(states.get("peer2").map(String::as_str), Some("claimed"));
        assert_eq!(
            latest_state(&home, &group.group_id, "peer1", "source-1").expect("first state"),
            None
        );
    }

    #[test]
    fn old_deepseek_failures_and_never_submitted_work_survive_an_update_differently() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("deepseek upgrade", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save");
        let path = store.ledger_path(&group.group_id).expect("path");
        for (scenario, automatic) in [
            ("stopped", true),
            ("handoff", false),
            ("provider", false),
            ("retained", false),
            ("timeout", false),
            ("unknown", true),
            ("other runtime", true),
        ] {
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = "user".into();
            event.data = json!({"message_mode":"send","text":scenario,"to":["peer1"]})
                .as_object()
                .expect("message data")
                .clone();
            ledger::append(&path, &event).expect("append");
            let transport = if scenario == "other runtime" {
                "managed_session"
            } else {
                "deepseek"
            };
            let write = |outcome: DeliveryOutcome<'_>, code: Option<&str>| {
                append_state(
                    &home,
                    &group.group_id,
                    &actor.id,
                    &actor.created_at,
                    &event.id,
                    transport,
                    outcome.with_reason_code(code),
                )
                .expect("receipt");
            };
            write(DeliveryOutcome::Claimed, None);
            match scenario {
                "stopped" => write(
                    DeliveryOutcome::Failed("delivery worker stopped before runtime acceptance"),
                    None,
                ),
                "handoff" => {
                    write(
                        DeliveryOutcome::Failed("API credential rejected"),
                        Some("credential_rejected"),
                    );
                    write(DeliveryOutcome::Claimed, None);
                    write(
                        DeliveryOutcome::Unsubmitted(
                            "delivery worker stopped before runtime acceptance",
                        ),
                        None,
                    );
                }
                "provider" | "other runtime" => write(
                    DeliveryOutcome::Failed("Internal error: turn failed: Server busy in progress"),
                    None,
                ),
                "timeout" => write(DeliveryOutcome::Failed("DeepSeek ACP turn timed out"), None),
                "retained" => write(DeliveryOutcome::Accepted(None), None),
                _ => write(DeliveryOutcome::Failed("launch error"), None),
            }
            assert_eq!(
                pending_sources(&home, &group, &actor, 100)
                    .expect("read pending deliveries")
                    .iter()
                    .any(|item| item.id == event.id),
                automatic,
                "{scenario}"
            );
            if scenario == "handoff" {
                assert!(
                    !inbox::delivery_is_unsubmitted(&home, &group, &actor.id, &event.id)
                        .expect("read unsubmitted state")
                );
            }
            assert_eq!(
                claim(&home, &group, &actor, &event.id, "managed_session", false)
                    .expect("claim delivery")
                    == ClaimResult::Claimed,
                automatic,
                "{scenario}"
            );
            if !automatic {
                let (ok, _) = claim_deliveries(
                    &home,
                    &group,
                    &[(&actor, "managed_session")],
                    &event.id,
                    false,
                )
                .expect("explicit");
                assert_eq!(ok, scenario != "retained", "{scenario}");
            }
        }
    }

    #[test]
    fn a_delivery_that_used_up_its_retries_leaves_automatic_delivery_only() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("used-up retries", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut sources = Vec::new();
        for text in ["used up", "plain failure"] {
            let mut source = Event::new("chat.message", &group.group_id);
            source.by = "user".into();
            source.data = json!({"to":["peer1"],"text":text,"message_mode":"send"})
                .as_object()
                .cloned()
                .expect("source data");
            ledger::append(&ledger_path, &source).expect("source");
            assert_eq!(
                claim(&home, &group, &actor, &source.id, "deepseek", false).expect("claim"),
                ClaimResult::Claimed
            );
            sources.push(source);
        }
        let (used_up, plain) = (&sources[0], &sources[1]);
        let record = append_state(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            &used_up.id,
            "deepseek",
            DeliveryOutcome::RetriesExhausted("turn failed: upstream stream ended"),
        )
        .expect("used-up failure");
        assert_eq!(record.data.get("state"), Some(&json!("failed")));
        assert_eq!(record.data.get("retryable"), Some(&json!(false)));
        append_state(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            &plain.id,
            "deepseek",
            DeliveryOutcome::Failed("delivery worker stopped before runtime acceptance"),
        )
        .expect("plain failure");

        // A plain managed failure keeps its automatic recovery; a used-up one
        // does not, in the projection and in the legacy replay alike.
        let pending = pending_sources(&home, &group, &actor, 10).expect("pending sources");
        assert_eq!(
            pending
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>(),
            [plain.id.as_str()]
        );
        let legacy = legacy_pending_sources(&home, &group, &actor, 10).expect("legacy pending");
        assert_eq!(
            legacy
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>(),
            [plain.id.as_str()]
        );
        assert_eq!(
            claim(&home, &group, &actor, &used_up.id, "deepseek", false).expect("automatic claim"),
            ClaimResult::Terminal("failed".into())
        );
        assert_eq!(
            latest_state(&home, &group.group_id, &actor.id, &used_up.id)
                .expect("state")
                .map(|state| state.0),
            Some("failed".into())
        );
        // An explicit delivery request may still retry it.
        let (claimed, _) =
            claim_deliveries(&home, &group, &[(&actor, "deepseek")], &used_up.id, false)
                .expect("explicit claim");
        assert!(claimed);
    }
}
