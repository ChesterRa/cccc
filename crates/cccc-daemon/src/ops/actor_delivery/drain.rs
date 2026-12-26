use super::*;
use crate::ops::runtime_delivery::{
    PreparedRetainedClaims, apply_retained_claims, prepare_retained_claims,
};
use crate::session_owner::OwnerObservations;
use cccc_core::{GroupStore, ledger};
use serde_json::json;

pub(crate) fn pending_group_ids() -> Vec<String> {
    let mut groups = completions()
        .lock()
        .map(|queue| {
            queue
                .iter()
                .map(|completion| completion.group_id.clone())
                .collect::<HashSet<_>>()
        })
        .unwrap_or_default();
    if let Ok(notices) = sender_notices().lock() {
        groups.extend(notices.iter().map(|notice| notice.group_id.clone()));
    }
    collect_refill_groups(&mut groups);
    collect_group_catchup_groups(&mut groups);
    gaps::collect_groups(&mut groups);
    groups.extend(crate::session_owner::recovery_groups());
    groups.into_iter().collect()
}

/// Commit queued local receipts before polling any session owners.
pub(crate) fn drain_local_completions(home: &HomeLayout, group_id: &str) {
    if GroupStore::new(home.clone())
        .and_then(|store| store.load(group_id))
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        clear_refills(|(group, _)| group == group_id);
        gaps::clear(|(group, _)| group == group_id);
        clear_group_catchup(group_id);
        if let Ok(mut notices) = sender_notices().lock() {
            notices.retain(|notice| notice.group_id != group_id);
        }
        take_group_completions(group_id);
        clear_in_flight(|item| item.0 == group_id);
        return;
    }
    let pending = take_group_completions(group_id);
    let mut deferred = VecDeque::new();
    for completion in pending {
        match completion.persist(home) {
            Ok(_) => clear_in_flight(|item| {
                item.0 == completion.group_id
                    && item.1 == completion.actor_id
                    && item.2 == completion.event_id
            }),
            Err(error) => {
                tracing::warn!(
                    message = %error.message,
                    event_id = %completion.event_id,
                    "failed to persist runtime delivery result"
                );
                deferred.push_back(completion);
            }
        }
    }
    if let Ok(mut completions) = completions().lock() {
        completions.extend(deferred);
    }
    resolve_group_catchup(home, group_id);
}

pub(crate) struct PreparedDrain {
    retained: PreparedRetainedClaims,
    gaps: Vec<gaps::PreparedGap>,
}

pub(crate) fn prepare_drain(
    home: &HomeLayout,
    group: &GroupDoc,
    observed: &OwnerObservations,
) -> PreparedDrain {
    let retained = prepare_retained_claims(home, &group.group_id).unwrap_or_else(|error| {
        tracing::warn!(code = %error.code, "retained delivery result is not yet settled");
        PreparedRetainedClaims::default()
    });
    PreparedDrain {
        retained,
        gaps: gaps::prepare_group(home, group, observed),
    }
}

pub(crate) fn apply_drain(
    home: &HomeLayout,
    group: &GroupDoc,
    observed: &OwnerObservations,
    prepared: PreparedDrain,
    current: bool,
) {
    let group_id = &group.group_id;
    if let Err(error) = apply_retained_claims(home, group_id, prepared.retained) {
        tracing::warn!(code = %error.code, "retained delivery result is not yet settled");
    }
    if current {
        gaps::apply_group(home, group, prepared.gaps);
    }
    tell_senders(home, group_id, observed);
    let actors = pending_refill_actors(group_id);
    for actor_id in actors {
        // Refills belong to external receivers. A changed route has to use the
        // ordinary, prepared owner catch-up before it can claim this work.
        let member = group.actors.iter().find(|member| member.id == actor_id);
        if member.is_none_or(|member| member.external_session_id.is_empty()) {
            set_refill(group_id, &actor_id, false);
            if let Some(member) = member {
                record_member_catchup(group, member);
            }
            continue;
        }
        // Offline workers keep their bounded slots. Wait for space rather than
        // repeatedly loading the same full page or probing the native provider.
        let has_capacity = in_flight()
            .lock()
            .map(|pending| {
                pending
                    .iter()
                    .filter(|(group, actor, _)| group == group_id && actor == &actor_id)
                    .count()
                    < QUEUE_CAPACITY
            })
            .unwrap_or(false);
        if has_capacity {
            dispatch_unread(home, group, &actor_id);
        }
    }
}

#[cfg(test)]
pub(crate) fn drain_group(home: &HomeLayout, group_id: &str) {
    drain_local_completions(home, group_id);
    let Ok(group) = GroupStore::new(home.clone()).and_then(|store| store.load(group_id)) else {
        return;
    };
    let observed = crate::session_owner::observe_owners_for_maintenance(home)
        .expect("maintenance observation");
    apply_drain(
        home,
        &group,
        &observed,
        prepare_drain(home, &group, &observed),
        true,
    );
}

fn resolve_group_catchup(home: &HomeLayout, group_id: &str) {
    let Some(revision) = active_group_catchup_revision(group_id) else {
        return;
    };
    let group = match cccc_core::GroupStore::new(home.clone())
        .and_then(|store| store.load(group_id))
    {
        Ok(group) => group,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            clear_group_catchup(group_id);
            return;
        }
        Err(error) => {
            tracing::warn!(%error, %group_id, "failed to reload group for pending delivery catch-up");
            return;
        }
    };
    complete_group_catchup(group_id, revision);
    if matches!(group.state, GroupState::Paused | GroupState::Stopped) {
        return;
    }
    for actor in &group.actors {
        record_member_catchup(&group, actor);
    }
}

/// Runs under the Group's write permit, so the member checked here is the one
/// the notice reaches. Best effort: what fails is logged and dropped.
fn tell_senders(home: &HomeLayout, group_id: &str, observed: &OwnerObservations) {
    let notices = sender_notices()
        .lock()
        .map(|mut queue| {
            let (selected, remaining): (Vec<_>, Vec<_>) = std::mem::take(&mut *queue)
                .into_iter()
                .partition(|notice| notice.group_id == group_id);
            *queue = remaining.into();
            selected
        })
        .unwrap_or_default();
    for notice in notices {
        match persist_sender_notice(home, &notice) {
            Ok(Some((group, event))) => dispatch_observed_notice(home, &group, &event, observed),
            Ok(None) => {}
            Err(error) => tracing::warn!(message = %error.message, event_id = %notice.event_id,
                "could not tell the sender how its delivery ended"),
        }
    }
}

pub(super) fn notify_sender(
    home: &HomeLayout,
    notice: &SenderNotice,
) -> Result<(), crate::dispatch::OpError> {
    if let Some((group, event)) = persist_sender_notice(home, notice)? {
        dispatch(home, &group, &event);
    }
    Ok(())
}

fn persist_sender_notice(
    home: &HomeLayout,
    notice: &SenderNotice,
) -> Result<Option<(GroupDoc, Event)>, crate::dispatch::OpError> {
    use crate::dispatch::OpError;
    use crate::ops::messaging_status::{Requester, requester_for_event};
    let (group_id, recipient) = (&notice.group_id, &notice.recipient);
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let group = store.load(group_id).map_err(OpError::io)?;
    let path = store.ledger_path(group_id).map_err(OpError::io)?;
    let Some(source) = ledger::find_event(&path, &notice.event_id).map_err(OpError::io)? else {
        return Ok(None);
    };
    // A member added since under the same name did not send this.
    if !cccc_core::actors::visible(&group).any(|actor| actor.id == source.by)
        || !matches!(
            requester_for_event(home, group_id, &source)?,
            Requester::Available
        )
    {
        return Ok(None);
    }
    let client_id = |state: &str| format!("delivery:{state}:{}", notice.delivery_id);
    // The host proved this one was never sent, so it is final and says so.
    let (title, state, message) = if recipient == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
        (
            "Your request to Chet was not sent".to_owned(),
            "failed",
            format!(
                "Chet could not take it up in time, so it was not sent to Chet and did not \
                 run. Send it again if you still need it. Source event: {}.",
                source.id
            ),
        )
    } else {
        sender_attempt_notice(recipient, notice.uncertain, &source.id)
    };
    let client_id = client_id(state);
    if ledger::find_idempotent(&path, "system.notify", "system", &client_id)
        .map_err(OpError::io)?
        .is_some()
    {
        return Ok(None);
    }
    let data = json!({
        "client_id":client_id,"kind":"error",
        "title":title,
        "message":message,
        "to":[source.by],"target_actor_id":source.by,"im_visibility":"internal",
        "related_event_id":source.id,
        "context":{"delivery_id":notice.delivery_id,"state":state,"actor_id":recipient},
    })
    .as_object()
    .cloned()
    .expect("sender notice");
    let event = crate::ops::messaging::append(home, group_id, "system.notify", "system", data)?;
    Ok(Some((group, event)))
}

/// A notice can arrive late, and a daemon restart can pick failed work up
/// again, so this says what happened, not what holds now. The reason stays
/// out: it can hold another runtime's own text.
fn sender_attempt_notice(
    recipient: &str,
    uncertain: bool,
    source_id: &str,
) -> (String, &'static str, String) {
    let (title, state, advice) = if uncertain {
        (
            format!("Delivery to {recipient} was uncertain"),
            "ambiguous",
            "It may have reached the agent. Check before sending it again.",
        )
    } else {
        (
            format!("Delivery to {recipient} failed"),
            "failed",
            "Check before you wait for a reply.",
        )
    };
    (
        title,
        state,
        format!(
            "This attempt has stopped, and the result may have changed since. {advice} \
             Source event: {source_id}."
        ),
    )
}

fn take_group_completions(group_id: &str) -> Vec<DeliveryCompletion> {
    completions()
        .lock()
        .map(|mut queue| {
            let mut selected = Vec::new();
            let mut remaining = VecDeque::new();
            while let Some(completion) = queue.pop_front() {
                if completion.group_id == group_id {
                    selected.push(completion);
                } else {
                    remaining.push_back(completion);
                }
            }
            *queue = remaining;
            selected
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::{Actor, Event};
    use cccc_core::{GroupStore, ledger};
    use serde_json::json;

    #[test]
    fn completion_records_delivery_without_advancing_read_cursor() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("delivery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        let mut source = Event::new("chat.message", &group.group_id);
        source.by = "user".into();
        source.data = json!({"to":["peer1"],"text":"hello","message_mode":"send"})
            .as_object()
            .cloned()
            .expect("source data");
        ledger::append(
            &store.ledger_path(&group.group_id).expect("ledger"),
            &source,
        )
        .expect("append source");
        record_completion(DeliveryCompletion {
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
            actor_created_at: actor.created_at.clone(),
            event_id: source.id.clone(),
            transport: "pty".into(),
            outcome: CompletedDelivery::Accepted(Some(
                cccc_contracts::event::DeliveryEvidence::TerminalWritten,
            )),
        });

        drain_group(&home, &group.group_id);

        assert!(
            cccc_core::inbox::cursor(&home, &group.group_id, &actor.id)
                .expect("cursor")
                .is_none()
        );
        let events =
            ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger")).expect("events");
        assert!(events.iter().any(|event| {
            event.kind == "runtime.delivery"
                && event.data["source_event_id"] == source.id
                && event.data["state"] == "accepted"
                && event.data["delivery_evidence"] == "terminal_written"
        }));
    }

    #[cfg(unix)]
    #[test]
    fn a_withdrawal_that_cannot_be_recorded_is_retried_as_a_record_only() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("withdrawal retry", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.data = json!({"kind":"mail_notice","target_actor_id":"peer1"})
            .as_object()
            .cloned()
            .expect("notice");
        ledger::append(&ledger_path, &notice).expect("append notice");
        assert_eq!(
            crate::ops::runtime_delivery::claim(&home, &group, &actor, &notice.id, "pty", false)
                .expect("claim"),
            crate::ops::runtime_delivery::ClaimResult::Claimed
        );
        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: notice.clone(),
            claimed: true,
            transport: "pty",
        };
        if let Ok(mut pending) = in_flight().lock() {
            pending.insert((group.group_id.clone(), actor.id.clone(), notice.id.clone()));
        }
        let state = || {
            crate::ops::runtime_delivery::latest_state(&home, &group.group_id, "peer1", &notice.id)
                .expect("state")
                .map(|(state, _)| state)
        };
        let in_flight_now = || {
            in_flight().lock().expect("in flight").contains(&(
                group.group_id.clone(),
                actor.id.clone(),
                notice.id.clone(),
            ))
        };

        // The ledger rejects writes, so the withdrawal cannot be recorded yet.
        let writable = std::fs::metadata(&ledger_path)
            .expect("ledger")
            .permissions();
        std::fs::set_permissions(&ledger_path, std::fs::Permissions::from_mode(0o444))
            .expect("read-only ledger");
        withdraw_jobs(std::slice::from_ref(&job), "held");
        assert_eq!(state().as_deref(), Some("claimed"));
        assert!(in_flight_now(), "the notice keeps its slot until recorded");

        // Once the ledger recovers, only the record is retried.
        std::fs::set_permissions(&ledger_path, writable).expect("restore ledger");
        drain_group(&home, &group.group_id);
        assert_eq!(state().as_deref(), Some("withdrawn"));
        assert!(!in_flight_now());
    }

    #[test]
    fn a_freed_in_flight_slot_wakes_a_refill_waiting_for_room() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let _ = take_drain_pending();
            let temp = tempfile::tempdir().expect("tempdir");
            let home = HomeLayout::from_path(temp.path()).expect("home");
            let store = GroupStore::new(home.clone()).expect("store");
            let mut group = store.create("full table", "").expect("group");
            let mut actor = Actor::new("peer1");
            actor.external_session_id = "ext-session-1".into();
            group.actors.push(actor.clone());
            store.save(&group).expect("save actor");

            // Fill the member's in-flight table: a pending refill cannot
            // dispatch until one of these slots is released.
            let event_id = |index: usize| format!("event-{index}");
            if let Ok(mut pending) = in_flight().lock() {
                for index in 0..QUEUE_CAPACITY {
                    pending.insert((group.group_id.clone(), actor.id.clone(), event_id(index)));
                }
            }
            let job = |index: usize| {
                let mut event = Event::new("chat.message", &group.group_id);
                event.id = event_id(index);
                DeliveryJob {
                    home: home.clone(),
                    group: group.clone(),
                    actor: actor.clone(),
                    event,
                    claimed: false,
                    transport: "pty",
                }
            };

            // Releasing a slot with no refill waiting must not wake the drain.
            release_in_flight(&job(0));
            assert!(
                !has_drain_pending(),
                "a freed slot without a waiting refill must not wake maintenance"
            );

            // The refill's own request wakes once; consume that edge, then a
            // freed slot must wake the drain again for the still-pending refill.
            set_refill(&group.group_id, &actor.id, true);
            let requested = drain_notified();
            tokio::pin!(requested);
            requested.as_mut().enable();
            assert!(
                tokio::time::timeout(std::time::Duration::from_millis(100), requested.as_mut())
                    .await
                    .is_ok(),
                "requesting a refill wakes the drain"
            );
            let _ = take_drain_pending();
            let waiting = drain_notified();
            tokio::pin!(waiting);
            waiting.as_mut().enable();
            release_in_flight(&job(1));
            let woke = tokio::time::timeout(std::time::Duration::from_millis(100), waiting).await;
            assert!(woke.is_ok(), "a freed slot must wake a waiting refill");
            assert!(has_drain_pending());

            // Restore the shared tables for other tests.
            set_refill(&group.group_id, &actor.id, false);
            let _ = take_drain_pending();
            if let Ok(mut pending) = in_flight().lock() {
                pending.retain(|(id, _, _)| id != &group.group_id);
            }
        });
    }
}
