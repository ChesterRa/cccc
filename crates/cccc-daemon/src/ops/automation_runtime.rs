use cccc_contracts::{DaemonRequest, Event};
use cccc_core::automation::{ScheduledAction, TickResult};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, actors, inbox};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::dispatch::dispatch;
use crate::ops::{actor_delivery, actor_runtime, actor_runtime_status, group_runtime};
use crate::session_owner::OwnerObservations;

pub(crate) fn prepare_local_exited(
    home: &HomeLayout,
) -> BTreeMap<String, Vec<cccc_runtime::SessionStatus>> {
    let exited = match actor_runtime::reap_local_exits() {
        Ok(exited) => exited,
        Err(error) => {
            tracing::warn!(diagnostic_action = "runtime_reap", diagnostic_code = %error.code, message = %error.message, "runtime reap failed");
            Vec::new()
        }
    };
    // The daemon also hosts private local terminals such as Voice Secretary.
    // Their exits have no Group member to reconcile in owner mode.
    if crate::session_owner::enabled(home) {
        return BTreeMap::new();
    }
    let mut grouped = BTreeMap::<String, Vec<_>>::new();
    for status in exited
        .into_iter()
        .filter(|status| status.group_id != cccc_runtime::group_terminal::SCOPE)
    {
        grouped
            .entry(status.group_id.clone())
            .or_default()
            .push(status);
    }
    grouped
}

pub fn pending_delivery_group_ids() -> Vec<String> {
    actor_delivery::pending_group_ids()
}

pub(crate) fn maintain_group(
    home: &HomeLayout,
    group_id: &str,
    exited: Vec<cccc_runtime::SessionStatus>,
    observed: &OwnerObservations,
) {
    if let Err(error) = actor_runtime::reconcile_observed_exits(home, group_id, observed) {
        tracing::warn!(diagnostic_action = "managed_exit_reconcile", diagnostic_code = %error.code, %group_id, "managed provider exit reconciliation failed");
    }
    if let Err(error) = actor_runtime::reconcile_exited(home, exited) {
        tracing::warn!(diagnostic_action = "runtime_reconcile", diagnostic_code = %error.code, message = %error.message, %group_id, "runtime reconciliation failed");
    }
}

pub fn group_ids(home: &HomeLayout) -> Vec<String> {
    match cccc_core::automation::group_ids(home) {
        Ok(group_ids) => group_ids,
        Err(error) => {
            tracing::warn!(diagnostic_action = "automation_group_discovery", diagnostic_code = crate::diagnostic_log::io_code(&error), %error, "automation group discovery failed");
            Vec::new()
        }
    }
}

#[derive(Default)]
struct NoticeActors {
    eligible: HashSet<String>,
    idle: HashSet<String>,
    error: HashSet<String>,
}

pub(crate) struct PreparedMaintenance {
    group: GroupDoc,
    drain: actor_delivery::PreparedDrain,
    unread: Option<NoticeActors>,
}

pub(crate) fn prepare_maintenance(
    home: &HomeLayout,
    group_id: &str,
    include_unread: bool,
    observed: &OwnerObservations,
) -> Option<PreparedMaintenance> {
    let group = GroupStore::new(home.clone())
        .and_then(|store| store.load(group_id))
        .ok()?;
    let drain = actor_delivery::prepare_drain(home, &group, observed);
    let unread = include_unread.then(|| {
        observed.with_scope(|| {
            let eligible = actors::visible(&group)
                .filter(|actor| {
                    actor.enabled
                        && actor_runtime_status::resolve(home, &group, actor).running
                        && super::actor_runtime::retirement(home, group_id, actor)
                            .is_ok_and(|state| state.is_none())
                })
                .map(|actor| actor.id.clone())
                .collect::<HashSet<_>>();
            let idle = idle_actor_ids(home, group_id, &eligible);
            let error = eligible
                .iter()
                .filter(|actor| {
                    super::local_headless::status(group_id, actor)
                        .is_some_and(|s| s.status == "error")
                })
                .cloned()
                .collect();
            NoticeActors {
                eligible,
                idle,
                error,
            }
        })
    });
    Some(PreparedMaintenance {
        group,
        drain,
        unread,
    })
}

pub(crate) fn apply_maintenance(
    home: &HomeLayout,
    prepared: PreparedMaintenance,
    observed: &OwnerObservations,
    cancelled: &AtomicBool,
) {
    let group_id = &prepared.group.group_id;
    let Ok(group) = GroupStore::new(home.clone()).and_then(|store| store.load(group_id)) else {
        return;
    };
    if group.generation != prepared.group.generation {
        return;
    }
    let current = group == prepared.group && observed.is_current();
    if current {
        observed.with_scope(|| super::group_terminal::refresh_invitation(home, &group));
    }
    actor_delivery::apply_drain(home, &group, observed, prepared.drain, current);
    run_tick(
        home,
        group_id,
        prepared.unread.filter(|_| current && observed.is_current()),
        observed,
        cancelled,
    );
}

/// Groups whose automation tick is executing right now, with a count per
/// group. Read by `group_quiet`; held for the whole of each Group's automation
/// maintenance task.
static ACTIVE_TICKS: LazyLock<Mutex<BTreeMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

pub(crate) struct ActiveTick(String);

impl ActiveTick {
    pub(crate) fn enter(group_id: &str) -> Self {
        if let Ok(mut active) = ACTIVE_TICKS.lock() {
            *active.entry(group_id.to_owned()).or_default() += 1;
        }
        Self(group_id.to_owned())
    }
}

impl Drop for ActiveTick {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE_TICKS.lock()
            && let Some(count) = active.get_mut(&self.0)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                active.remove(&self.0);
            }
        }
    }
}

/// Whether an automation tick is executing for `group_id`. `None` when the
/// registry cannot be read, so callers can fail closed.
pub(crate) fn automation_tick_running(group_id: &str) -> Option<bool> {
    ACTIVE_TICKS
        .lock()
        .ok()
        .map(|active| active.get(group_id).is_some_and(|count| *count > 0))
}

#[cfg(test)]
pub fn tick_group(home: &HomeLayout, group_id: &str, include_unread: bool, cancelled: &AtomicBool) {
    let _active = ActiveTick::enter(group_id);
    if let Ok(observed) = crate::session_owner::observe_owners_for_maintenance(home)
        && let Some(prepared) = prepare_maintenance(home, group_id, include_unread, &observed)
    {
        run_tick(home, group_id, prepared.unread, &observed, cancelled);
    }
}

fn run_tick(
    home: &HomeLayout,
    group_id: &str,
    unread: Option<NoticeActors>,
    observed: &OwnerObservations,
    cancelled: &AtomicBool,
) {
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let include_unread = unread.is_some();
    let actors = unread.unwrap_or_default();
    match cccc_core::automation::tick_group_with_actor_states(
        home,
        group_id,
        include_unread,
        &actors.eligible,
        &actors.idle,
        &actors.error,
    ) {
        Ok(result) => {
            let unread_success = result.unread_failure.is_none();
            apply_with_observations(home, result, cancelled, Some(observed));
            // Opt-in, payload-free evidence that daemon discovery, runtime
            // eligibility and the periodic unread pass actually participated
            // in an operator's isolated real-group memory replay.
            if include_unread
                && std::env::var_os("CCCC_AUTOMATION_TICK_PROBE").is_some_and(|value| value == "1")
            {
                cccc_runtime::diagnostic(format_args!(
                    "CCCC_UNREAD_TICK {}",
                    json!({
                        "group_id":group_id,
                        "include_unread":include_unread,
                        "eligible_actors":actors.eligible.len(),
                        "success":unread_success && !cancelled.load(Ordering::Acquire),
                    })
                ));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(diagnostic_action = "automation_group_tick", diagnostic_code = crate::diagnostic_log::io_code(&error), %error, %group_id, "automation group tick failed")
        }
    }
}

/// Actors whose managed session or native lifecycle hooks report idle. Waiting
/// Mail reaches them promptly; actors that are working, waiting on approval, or
/// whose state is unknown keep the longer interruption-avoiding delay. Delivery
/// rechecks this at admission, since the Actor may start work in between.
fn idle_actor_ids(
    home: &HomeLayout,
    group_id: &str,
    actor_ids: &HashSet<String>,
) -> HashSet<String> {
    actor_ids
        .iter()
        .filter(|actor_id| super::working_state::ready_for_mail_notice(home, group_id, actor_id))
        .cloned()
        .collect()
}

/// Announce a Mail just written at once to its recipients that are idle, rather
/// than on the next unread tick, up to a minute away. Recipients that work, or
/// whose state is unknown, keep the tick's delays. Runs under the Group write
/// permit of the send, which the tick also takes, so the two never both notify.
pub fn notify_idle_mail_recipients(home: &HomeLayout, group: &GroupDoc, mail: &Event) {
    notify_idle_mail_recipients_with(home, group, mail, |actor| {
        let ready = || {
            super::actor_runtime::retirement(home, &group.group_id, actor)
                .is_ok_and(|state| state.is_none())
                && super::working_state::ready_for_mail_notice(home, &group.group_id, &actor.id)
        };
        if !crate::session_owner::enabled(home) {
            return ready();
        }
        crate::session_owner::running_target(home, &group.group_id, actor)
            .is_ok_and(|target| target.is_some_and(|target| target.observe(ready)))
    });
}

fn notify_idle_mail_recipients_with(
    home: &HomeLayout,
    group: &GroupDoc,
    mail: &Event,
    idle: impl Fn(&cccc_contracts::Actor) -> bool,
) {
    let targets = mail
        .data
        .get("to")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect::<Vec<_>>();
    if targets.is_empty()
        || targets
            .iter()
            .any(|target| matches!(*target, "@all" | "@peers" | "@foreman"))
    {
        return;
    }
    let recipients = actors::visible(group)
        .filter(|actor| {
            actor.enabled
                && actor.id != mail.by
                && inbox::is_for_actor(group, mail, &actor.id)
                && idle(actor)
        })
        .map(|actor| actor.id.clone())
        .collect::<HashSet<_>>();
    if recipients.is_empty() {
        return;
    }
    match cccc_core::automation::notify_idle_mail(home, &group.group_id, &recipients) {
        Ok(result) => apply(home, result, &AtomicBool::new(false)),
        Err(error) => {
            tracing::warn!(%error, group_id = %group.group_id, "idle Mail notice failed");
        }
    }
}

fn apply(home: &HomeLayout, result: TickResult, cancelled: &AtomicBool) {
    apply_with_observations(home, result, cancelled, None)
}

fn apply_with_observations(
    home: &HomeLayout,
    result: TickResult,
    cancelled: &AtomicBool,
    observed: Option<&OwnerObservations>,
) {
    if let Some(error) = &result.rule_failure {
        tracing::warn!(%error, "automation rule pass failed; committed notifications retained for delivery");
    }
    if let Some(error) = &result.unread_failure {
        // An unread discovery or write failure must not discard earlier notices.
        tracing::warn!(%error, "unread notice pass failed; committed notifications retained for delivery");
    }
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    for (group_id, rule_id) in &result.completed_rules {
        call(
            home,
            "group_automation_manage",
            json!({
                "group_id":group_id, "by":"user",
                "actions":[{"type":"set_rule_enabled","rule_id":rule_id,"enabled":false}]
            }),
        );
    }
    let mut completed_notifications = BTreeSet::new();
    for event in &result.notifications {
        let rule_id = event
            .data
            .get("context")
            .and_then(|context| context.get("rule_id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if rule_id.is_empty()
            || event.data.get("kind").and_then(serde_json::Value::as_str) != Some("automation")
        {
            continue;
        }
        let Ok(group) = store.load(&event.group_id) else {
            continue;
        };
        let one_time = group
            .automation
            .get("rules")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .any(|rule| {
                rule.get("id").and_then(serde_json::Value::as_str) == Some(rule_id)
                    && rule
                        .get("trigger")
                        .and_then(|trigger| trigger.get("kind"))
                        .and_then(serde_json::Value::as_str)
                        == Some("at")
            });
        let key = (event.group_id.clone(), rule_id.to_owned());
        if one_time && completed_notifications.insert(key) {
            let fired_at = chrono::DateTime::parse_from_rfc3339(&event.ts)
                .map(|value| value.timestamp())
                .unwrap_or_else(|_| chrono::Utc::now().timestamp());
            complete_rule(home, &event.group_id, rule_id, fired_at, true);
        }
    }
    for event in result.notifications {
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match store.load(&event.group_id) {
            Ok(group) => {
                if let Some(observed) = observed {
                    actor_delivery::dispatch_observed_notice(home, &group, &event, observed);
                } else {
                    actor_delivery::dispatch(home, &group, &event);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    %error,
                    group_id = %event.group_id,
                    event_id = %event.id,
                    "failed to reload group for committed notification delivery"
                );
                actor_delivery::record_group_catchup(&event.group_id);
            }
        }
    }
    for action in result.actions {
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match action {
            ScheduledAction::GroupState {
                group_id,
                state,
                rule_id,
                fired_at,
                one_time,
            } => {
                let op = if state == "stopped" {
                    "group_stop"
                } else {
                    "group_set_state"
                };
                let mut succeeded = true;
                if state == "active" && store.load(&group_id).is_ok_and(|group| {
                    let status = || group_runtime::status(home, &group);
                    observed.map_or_else(status, |observed| observed.with_scope(status))["runtime_running"].as_bool() == Some(false)
                })
                {
                    if cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    succeeded = call(
                        home,
                        "group_start",
                        json!({"group_id":group_id,"by":"user"}),
                    );
                }
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                if succeeded {
                    succeeded = call(
                        home,
                        op,
                        json!({"group_id":group_id,"state":state,"by":"user"}),
                    );
                }
                if succeeded {
                    complete_rule(home, &group_id, &rule_id, fired_at, one_time);
                }
            }
            ScheduledAction::ActorControl {
                group_id,
                operation,
                targets,
                rule_id,
                fired_at,
                one_time,
            } => {
                let Ok(group) = store.load(&group_id) else {
                    continue;
                };
                let op = match operation.as_str() {
                    "start" => "actor_start",
                    "stop" => "actor_stop",
                    "restart" => "actor_restart",
                    _ => continue,
                };
                let Some(handled) =
                    control_actors(home, &group, op, &targets, cancelled, |actor_id| {
                        call(
                            home,
                            op,
                            json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
                        )
                    })
                else {
                    return;
                };
                if handled {
                    complete_rule(home, &group_id, &rule_id, fired_at, one_time);
                }
            }
        }
    }
}

/// Runs a scheduled member operation and reports whether this run is handled,
/// or `None` when it was cancelled. Like Group start, a scheduled start or
/// restart leaves a DeepSeek member paused after a key or context failure for
/// an explicit start of that member. The skip counts as handled, so a one-time
/// rule does not stay due and start the member later at an unplanned time.
fn control_actors(
    home: &HomeLayout,
    group: &GroupDoc,
    op: &str,
    targets: &[String],
    cancelled: &AtomicBool,
    mut call: impl FnMut(&str) -> bool,
) -> Option<bool> {
    let mut handled = false;
    for actor_id in matching_actors(group, targets) {
        if cancelled.load(Ordering::Acquire) {
            return None;
        }
        let paused = op != "actor_stop"
            && group
                .actors
                .iter()
                .find(|actor| actor.id == actor_id)
                .is_some_and(|actor| {
                    super::deepseek_runtime::launch_blocked(home, group, actor)
                        && !actor_runtime::actor_is_running(group, actor)
                });
        if paused {
            handled = true;
            continue;
        }
        handled |= call(&actor_id);
    }
    Some(handled)
}

fn matching_actors(group: &GroupDoc, targets: &[String]) -> Vec<String> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut event = Event::new("chat.message", &group.group_id);
    event.by = "system".into();
    event.data = json!({"to":targets})
        .as_object()
        .cloned()
        .unwrap_or_default();
    actors::visible(group)
        .filter(|actor| inbox::is_for_actor(group, &event, &actor.id))
        .map(|actor| actor.id.clone())
        .collect()
}

fn complete_rule(home: &HomeLayout, group_id: &str, rule_id: &str, fired_at: i64, one_time: bool) {
    if let Err(error) = cccc_core::automation::mark_rule_fired(home, group_id, rule_id, fired_at) {
        tracing::warn!(%error, %group_id, %rule_id, "automation completion state failed");
        return;
    }
    if one_time {
        call(
            home,
            "group_automation_manage",
            json!({
                "group_id":group_id,
                "by":"user",
                "actions":[{"type":"set_rule_enabled","rule_id":rule_id,"enabled":false}]
            }),
        );
    }
}

fn call(home: &HomeLayout, op: &str, value: serde_json::Value) -> bool {
    let mut args = value.as_object().cloned().unwrap_or_default();
    args.insert(actor_runtime::AUTOMATIC_LIFECYCLE.into(), json!(true));
    let request = DaemonRequest {
        v: 1,
        op: op.into(),
        args,
    };
    let response = dispatch(home, &request);
    if !response.ok {
        tracing::warn!(%op, "scheduled automation action failed");
    }
    response.ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::Actor;
    use cccc_core::{GroupStore, HomeLayout, actors};

    #[test]
    fn prepared_gap_is_left_pending_when_group_pauses_before_maintenance_writes() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("stale maintenance", "").expect("group");
        let mut actor = Actor::new("peer");
        actor.runtime = cccc_contracts::ActorRuntime::Custom;
        group.actors.push(actor.clone());
        group.state = cccc_contracts::GroupState::Active;
        store.save(&group).expect("save group");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = json!({"to":[actor.id],"text":"pending", "message_mode":"send"})
            .as_object()
            .expect("message fields")
            .clone();
        cccc_core::ledger::append(&store.ledger_path(&group.group_id).expect("ledger"), &event)
            .expect("record message");
        actor_delivery::record_member_catchup(&group, &actor);
        let observations = OwnerObservations::default();
        let prepared = prepare_maintenance(&home, &group.group_id, false, &observations)
            .expect("prepared group");
        store
            .mutate(&group.group_id, |doc| {
                doc.state = cccc_contracts::GroupState::Paused;
                Ok(())
            })
            .expect("change group while preparing");
        apply_maintenance(&home, prepared, &observations, &AtomicBool::new(false));
        assert!(pending_delivery_group_ids().contains(&group.group_id));
        assert!(
            super::super::runtime_delivery::latest_state(
                &home,
                &group.group_id,
                &actor.id,
                &event.id
            )
            .expect("delivery receipt")
            .is_none()
        );
        actor_delivery::shutdown_group(&group.group_id);
    }

    /// Issue the next unread-tick Mail notice for an idle `peer`, if any.
    fn idle_notice(home: &HomeLayout, group_id: &str) -> Option<Event> {
        let peer = HashSet::from(["peer".to_owned()]);
        cccc_core::automation::tick_group_with_actor_states(
            home,
            group_id,
            true,
            &peer,
            &peer,
            &HashSet::new(),
        )
        .expect("tick")
        .notifications
        .into_iter()
        .find(|event| event.data["kind"] == "mail_notice")
    }

    #[test]
    fn a_withheld_early_notice_survives_a_restart_and_is_reissued_only_while_mail_is_unread() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("withheld notice", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                group.state = cccc_contracts::GroupState::Active;
                actors::add(group, Actor::new("peer"))?;
                group
                    .extra
                    .insert("delivery".into(), json!({"mail_notice_after_seconds":3600}));
                Ok(())
            })
            .expect("group");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.ts = (chrono::Utc::now() - chrono::Duration::seconds(120)).to_rfc3339();
        mail.data = json!({"text":"review","to":["peer"],"message_mode":"mail"})
            .as_object()
            .cloned()
            .expect("mail");
        let ledger = store.ledger_path(&group.group_id).expect("ledger");
        cccc_core::ledger::append(&ledger, &mail).expect("Mail");
        // The unread tick records each notice it issues.
        let first = idle_notice(&home, &group.group_id).expect("early notice");
        let group = store.load(&group.group_id).expect("group");
        let peer = group.actors[0].clone();

        // The worker claims the notice, then withholds it: the peer turned busy.
        let claim =
            crate::ops::runtime_delivery::claim(&home, &group, &peer, &first.id, "pty", false)
                .expect("claim");
        assert_eq!(claim, crate::ops::runtime_delivery::ClaimResult::Claimed);
        let job = super::super::actor_delivery::DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: peer.clone(),
            event: first.clone(),
            claimed: true,
            transport: "pty",
        };
        super::super::actor_delivery::withdraw_jobs(std::slice::from_ref(&job), "held");

        // A restart neither strands it as ambiguous nor redelivers it.
        crate::ops::runtime_delivery::settle_stranded_claims(&home, &group).expect("restart");
        let state =
            crate::ops::runtime_delivery::latest_state(&home, &group.group_id, "peer", &first.id)
                .expect("state")
                .expect("delivery recorded");
        assert_eq!(state.0, "withdrawn");
        let pending = crate::ops::runtime_delivery::pending_sources(&home, &group, &peer, 10)
            .expect("pending");
        assert!(pending.iter().all(|event| event.id != first.id));
        assert_eq!(
            crate::ops::runtime_delivery::claim(&home, &group, &peer, &first.id, "pty", false)
                .expect("claim"),
            crate::ops::runtime_delivery::ClaimResult::Terminal("withdrawn".into()),
            "a withdrawn notice is never dispatched again"
        );

        // The still-unread Mail gets a fresh notice once the peer is idle again.
        let second = idle_notice(&home, &group.group_id).expect("re-issued notice");
        assert_ne!(second.id, first.id);
        assert_eq!(second.data["context"]["source_event_ids"], json!([mail.id]));
        // Re-issuing does not push the deadline back for the same unread Mail.
        assert_eq!(
            second.data["context"]["deliver_by"],
            first.data["context"]["deliver_by"]
        );
        let events = cccc_core::ledger::read_all(&ledger).expect("events");
        for notice in [&first, &second] {
            assert_eq!(
                events.iter().filter(|event| event.id == notice.id).count(),
                1
            );
        }

        // Mail read before that notice is delivered is never announced again.
        let claim =
            crate::ops::runtime_delivery::claim(&home, &group, &peer, &second.id, "pty", false)
                .expect("claim");
        assert_eq!(claim, crate::ops::runtime_delivery::ClaimResult::Claimed);
        cccc_core::inbox::consume_unread(&home, &group, "peer", "peer", 50).expect("read Mail");
        super::super::actor_delivery::withdraw_jobs(
            &[super::super::actor_delivery::DeliveryJob {
                event: second,
                ..job
            }],
            "held",
        );
        assert!(idle_notice(&home, &group.group_id).is_none());
    }

    #[test]
    fn written_mail_is_announced_at_once_only_to_its_idle_recipients() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("Mail now", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                group.state = cccc_contracts::GroupState::Active;
                for id in ["lead", "peer", "busy", "bystander"] {
                    actors::add(group, Actor::new(id))?;
                }
                Ok(())
            })
            .expect("group");
        let group = store.load(&group.group_id).expect("group");
        let ledger = store.ledger_path(&group.group_id).expect("ledger");
        let mail = |to: serde_json::Value| {
            let mut mail = Event::new("chat.message", &group.group_id);
            mail.by = "lead".into();
            mail.data = json!({"text":"review","to":to,"message_mode":"mail"})
                .as_object()
                .cloned()
                .expect("mail");
            cccc_core::ledger::append(&ledger, &mail).expect("Mail");
            mail
        };
        // The bystander has its own fresh unread Mail, still inside its idle delay.
        mail(json!(["bystander"]));
        let written = mail(json!(["peer", "busy"]));

        // Everyone but `busy` is idle, the sender included.
        notify_idle_mail_recipients_with(&home, &group, &written, |actor| actor.id != "busy");

        let notices = cccc_core::ledger::read_all(&ledger)
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "system.notify" && event.data["kind"] == "mail_notice")
            .collect::<Vec<_>>();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].data["context"]["actor_id"], "peer");
        assert_eq!(
            notices[0].data["context"]["source_event_ids"],
            json!([written.id])
        );
    }

    #[test]
    fn broadcast_mail_does_not_announce_existing_concrete_mail_on_write() {
        for audience in [
            json!(["@all"]),
            json!(["@peers"]),
            json!(["@foreman"]),
            json!(["@all", "peer"]),
            json!([]),
        ] {
            let temp = tempfile::tempdir().expect("tempdir");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            let store = GroupStore::new(home.clone()).expect("store");
            let group = store.create("broadcast Mail write", "").expect("group");
            store
                .mutate(&group.group_id, |group| {
                    group.state = cccc_contracts::GroupState::Active;
                    actors::add(group, Actor::new("lead"))?;
                    actors::add(group, Actor::new("peer"))?;
                    Ok(())
                })
                .expect("actors");
            let group = store.load(&group.group_id).expect("group");
            let ledger = store.ledger_path(&group.group_id).expect("ledger");
            let mail = |to: serde_json::Value| {
                let mut mail = Event::new("chat.message", &group.group_id);
                mail.by = "user".into();
                mail.data = json!({"text":"review","to":to,"message_mode":"mail"})
                    .as_object()
                    .cloned()
                    .expect("Mail");
                cccc_core::ledger::append(&ledger, &mail).expect("append Mail");
                mail
            };
            mail(json!(["lead"]));
            let old_peer_mail = mail(json!(["peer"]));
            let broadcast = mail(audience.clone());

            notify_idle_mail_recipients_with(&home, &group, &broadcast, |_| true);
            let notices = || {
                cccc_core::ledger::read_all(&ledger)
                    .expect("events")
                    .into_iter()
                    .filter(|event| {
                        event.kind == "system.notify" && event.data["kind"] == "mail_notice"
                    })
                    .collect::<Vec<_>>()
            };
            assert!(
                notices().is_empty(),
                "broadcast audience {audience} must not trigger an old concrete batch"
            );

            // A later concrete write may announce the peer's whole pending batch,
            // without treating the broadcast as an active-notice source.
            let concrete = mail(json!(["peer"]));
            notify_idle_mail_recipients_with(&home, &group, &concrete, |_| true);
            let notices = notices();
            assert_eq!(notices.len(), 1, "{audience}: {notices:?}");
            assert_eq!(notices[0].data["context"]["actor_id"], "peer");
            assert_eq!(
                notices[0].data["context"]["source_event_ids"],
                json!([old_peer_mail.id, concrete.id])
            );
            assert!(
                inbox::cursors(&home, &group.group_id)
                    .expect("cursors")
                    .is_empty()
            );
            let broadcast_recipient = if audience == json!(["@foreman"]) {
                "lead"
            } else {
                "peer"
            };
            assert!(
                inbox::list_unread(&home, &group, broadcast_recipient, 10)
                    .expect("unread Mail")
                    .iter()
                    .any(|event| event.id == broadcast.id),
                "broadcast Mail remains visible in the Inbox"
            );
        }
    }

    #[test]
    fn actors_without_a_managed_session_are_never_treated_as_idle() {
        // No session reports a finished turn, so Mail keeps the longer delay.
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let actors = HashSet::from(["pty-peer".to_owned(), "stopped-peer".to_owned()]);
        assert!(idle_actor_ids(&home, "g_no_sessions", &actors).is_empty());
    }
    use serde_json::json;

    #[test]
    fn failed_action_is_left_due_for_the_next_tick() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("automation failure", "").expect("group");
        set_rule(
            &store,
            &group.group_id,
            json!({"kind":"actor_control","operation":"start","targets":["missing"]}),
        );

        tick_group(&home, &group.group_id, false, &AtomicBool::new(false));

        assert_eq!(
            cccc_core::automation::tick_group(&home, &group.group_id, false)
                .expect("retry tick")
                .actions
                .len(),
            1
        );
    }

    #[test]
    fn a_scheduled_start_or_restart_leaves_a_paused_deepseek_member_for_an_explicit_start() {
        use cccc_core::deepseek_restart_gate as gate;
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("automation paused member", "").expect("group");
        let mut paused = Actor::new("ds");
        paused.runtime = cccc_contracts::ActorRuntime::Deepseek;
        paused.normalize_runtime_constraints();
        group.actors.push(paused.clone());
        group.actors.push(Actor::new("peer"));
        store.save(&group).expect("save");
        let id = &group.group_id;
        gate::record_running_generation(&home, id, "ds", &paused.created_at, "g1")
            .expect("generation");
        assert!(
            gate::require_manual_restart(
                &home,
                id,
                "ds",
                &paused.created_at,
                "g1",
                "credential_rejected"
            )
            .expect("close gate")
        );
        let run = |op: &str, targets: &[&str]| {
            let targets: Vec<String> = targets.iter().map(|t| (*t).to_owned()).collect();
            let mut called = Vec::new();
            let handled =
                control_actors(&home, &group, op, &targets, &AtomicBool::new(false), |id| {
                    called.push(id.to_owned());
                    true
                });
            (handled, called)
        };

        for op in ["actor_start", "actor_restart"] {
            assert_eq!(
                run(op, &["@all"]),
                (Some(true), vec!["peer".to_owned()]),
                "{op} still reaches the other members"
            );
            assert_eq!(
                run(op, &["ds"]),
                (Some(true), Vec::new()),
                "{op} of only the paused member is handled without starting it"
            );
        }
        assert_eq!(
            run("actor_stop", &["@all"]),
            (Some(true), vec!["ds".to_owned(), "peer".to_owned()])
        );
        assert_eq!(run("actor_start", &["missing"]), (Some(false), Vec::new()));
        assert!(
            crate::ops::deepseek_runtime::launch_blocked(&home, &group, &paused),
            "only an explicit start of the member opens it"
        );
    }

    #[test]
    fn successful_one_time_action_commits_and_disables_the_rule() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("automation success", "").expect("group");
        set_rule(
            &store,
            &group.group_id,
            json!({"kind":"group_state","state":"paused"}),
        );

        tick_group(&home, &group.group_id, false, &AtomicBool::new(false));

        let updated = store.load(&group.group_id).expect("updated group");
        assert_eq!(updated.state, cccc_contracts::GroupState::Paused);
        assert_eq!(updated.automation["rules"][0]["enabled"], false);
        let state: serde_json::Value = cccc_core::fs::read_json(
            &store
                .state_dir(&group.group_id)
                .expect("state dir")
                .join("automation.json"),
        )
        .expect("automation state");
        assert!(state["rules"]["once"]["last_fired_at"].is_string());
    }

    #[test]
    fn successful_one_time_notification_disables_the_rule() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("automation notify", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                actors::add(group, Actor::new("peer"))?;
                Ok(())
            })
            .expect("recipient");
        set_rule(
            &store,
            &group.group_id,
            json!({"kind":"notify","message":"run once"}),
        );

        tick_group(&home, &group.group_id, false, &AtomicBool::new(false));

        let updated = store.load(&group.group_id).expect("updated group");
        assert_eq!(
            updated.automation["rules"][0]["enabled"], false,
            "a durably appended one-time notification is complete and must not survive export/import as enabled"
        );
    }

    #[test]
    fn failed_group_reload_after_committed_notification_records_group_catchup() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("notify reload fail", "").expect("group");
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                actor_delivery::shutdown_group(&self.0);
            }
        }
        let _cleanup = Cleanup(group.group_id.clone());
        store
            .mutate(&group.group_id, |group| {
                group.state = cccc_contracts::GroupState::Active;
                actors::add(group, Actor::new("peer"))?;
                Ok(())
            })
            .expect("recipient");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut notify = Event::new("system.notify", &group.group_id);
        notify.by = "system".into();
        notify.data = json!({
            "kind":"automation",
            "title":"reminder",
            "message":"check status",
            "to":["peer"],
            "target_actor_id":"peer",
        })
        .as_object()
        .cloned()
        .expect("notify data");
        cccc_core::ledger::append(&ledger_path, &notify).expect("append notify");

        // Break group.yaml transiently after the notification was committed.
        let group_file = home.groups_dir().join(&group.group_id).join("group.yaml");
        let saved = std::fs::read(&group_file).expect("saved group yaml");
        std::fs::write(&group_file, b":::not: [valid yaml").expect("corrupt group yaml");

        let result = TickResult {
            notifications: vec![notify.clone()],
            ..TickResult::default()
        };
        apply(&home, result, &AtomicBool::new(false));
        assert!(
            pending_delivery_group_ids().contains(&group.group_id),
            "reload failure must schedule group catch-up"
        );

        // Draining while still unreadable keeps the catch-up pending.
        actor_delivery::drain_group(&home, &group.group_id);
        assert!(pending_delivery_group_ids().contains(&group.group_id));

        // Restoring group.yaml lets maintenance claim and recover the notification.
        std::fs::write(&group_file, saved).expect("restore group yaml");
        actor_delivery::drain_group(&home, &group.group_id);
        let events = cccc_core::ledger::read_all(&ledger_path).expect("ledger events");
        let claimed = events
            .iter()
            .filter(|event| {
                event.kind == "runtime.delivery"
                    && event.data["actor_id"] == "peer"
                    && event.data["source_event_id"] == notify.id
                    && event.data["state"] == "claimed"
            })
            .count();
        assert_eq!(claimed, 1, "committed notification must be claimed once");
        assert!(!pending_delivery_group_ids().contains(&group.group_id));
    }

    fn set_rule(store: &GroupStore, group_id: &str, action: serde_json::Value) {
        store
            .mutate(group_id, |group| {
                group.automation = json!({
                    "version":1,
                    "rules":[{
                        "id":"once","enabled":true,"scope":"group",
                        "trigger":{"kind":"at","at":"2020-01-01T00:00:00Z"},
                        "action":action
                    }]
                })
                .as_object()
                .cloned()
                .expect("automation");
                Ok(())
            })
            .expect("automation rule");
    }
}

#[cfg(all(test, unix))]
mod mail_notice_repeat_tests;

#[cfg(all(test, unix))]
#[path = "automation_mail_tests.rs"]
mod automation_mail_tests;

#[cfg(test)]
#[path = "automation_repeat_tests.rs"]
mod repeat_tests;

#[cfg(test)]
mod active_tick_tests {
    use super::*;

    #[test]
    fn an_active_tick_is_visible_until_it_ends() {
        let group = "active-tick-visibility";
        assert_eq!(automation_tick_running(group), Some(false));
        let outer = ActiveTick::enter(group);
        let inner = ActiveTick::enter(group);
        assert_eq!(automation_tick_running(group), Some(true));
        drop(inner);
        assert_eq!(automation_tick_running(group), Some(true));
        drop(outer);
        assert_eq!(automation_tick_running(group), Some(false));
        assert_eq!(automation_tick_running("another-group"), Some(false));
    }
}
