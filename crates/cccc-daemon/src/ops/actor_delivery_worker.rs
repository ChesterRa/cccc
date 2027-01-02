use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, ActorRuntime, GroupState};
use cccc_core::GroupStore;
use cccc_runtime::PtyHandoff;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::ops::actor_delivery::{
    CompletedDelivery, DeliveryJob, append_job_state, complete_job, finish_job, return_claim,
    tell_sender,
};
use crate::ops::actor_runtime;
use crate::ops::runtime_delivery::{DeliveryReason, OwnerAcknowledgement};
use crate::ops::runtime_session::decision::Conflict;

const PREAMBLE_DELAY: Duration = Duration::from_millis(500);
const INPUT_MODE_TIMEOUT: Duration = Duration::from_secs(5);
const ANTIGRAVITY_STARTUP_SETTLE: Duration = Duration::from_millis(1_500);
/// Automatic starts one batch may use. A program that cannot stay up would
/// otherwise restart for as long as its work waits, with nothing to show why.
/// The work stays recoverable: Start, Retry or a new message tries again.
const WAKES_PER_BATCH: u32 = 6;

#[cfg(all(test, unix))]
#[path = "actor_delivery_startup_tests.rs"]
mod startup_tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BatchOutcome {
    Delivered,
    Retry,
    /// The job can never succeed in the current configuration (e.g. the group
    /// has no attached scope); the delivery must be settled Failed instead of
    /// retried.
    Terminal(DeliveryReason),
}

/// Scope-resolution errors match `actor_new_session`: without an attached scope
/// no runtime can ever start, so the delivery must fail fast rather than loop
/// claimed/stalled.
fn terminal_reason(error: &crate::dispatch::OpError) -> Option<DeliveryReason> {
    matches!(
        error.code.as_str(),
        "missing_project_root" | "scope_not_attached" | "invalid_project_root"
    )
    .then(|| DeliveryReason::coded(error.message.clone(), error.code.clone()))
}

fn resume_refusal(error: &crate::dispatch::OpError) -> Option<DeliveryReason> {
    if error.code != Conflict::CODE {
        return None;
    }
    let reason = error
        .details
        .get("reason")
        .and_then(serde_json::Value::as_str)
        .and_then(Conflict::from_reason)?;
    Some(DeliveryReason::coded(
        error.message.clone(),
        reason.reason(),
    ))
}

/// No native submission occurred. Both terminal and managed launches can
/// be refused, leaving the messages available for a later explicit start.
fn release_unsubmitted(jobs: &[DeliveryJob], reason: &DeliveryReason) -> BatchOutcome {
    if reason
        .code
        .as_deref()
        .and_then(Conflict::from_reason)
        .is_some()
        && let Some(job) = jobs.first()
    {
        super::actor_delivery::pause_after_resume_refusal(&job.group.group_id, &job.actor);
    }
    for job in jobs {
        finish_job(job, CompletedDelivery::Unsubmitted(reason.clone()));
    }
    BatchOutcome::Delivered
}

/// Deliver `jobs`. Jobs settled here for good (stale Mail notices) are removed
/// from `jobs`, so a caller that retries the batch never offers them again.
#[cfg(test)]
pub(super) fn process_batch(
    jobs: &mut Vec<DeliveryJob>,
    preamble_session: &mut String,
    cancelled: &AtomicBool,
) -> BatchOutcome {
    process_batch_tracked(
        jobs,
        preamble_session,
        cancelled,
        &mut HashSet::new(),
        &mut WakeBudget::default(),
    )
}

/// As [`process_batch`], adding to `attempted` the event ids of managed work
/// right before its submission can begin: a PTY payload write or a managed
/// session's input. A runtime replacement records work
/// that stays unconfirmed as ambiguous instead of offering it again. `wakes`
/// holds the automatic starts this batch has used, across retries.
pub(super) fn process_batch_tracked(
    jobs: &mut Vec<DeliveryJob>,
    preamble_session: &mut String,
    cancelled: &AtomicBool,
    attempted: &mut HashSet<String>,
    wakes: &mut WakeBudget,
) -> BatchOutcome {
    let Some(job) = jobs.first().cloned() else {
        return BatchOutcome::Retry;
    };
    if cancelled.load(Ordering::Acquire) {
        return BatchOutcome::Retry;
    }
    let Ok(current_group) =
        GroupStore::new(job.home.clone()).and_then(|store| store.load(&job.group.group_id))
    else {
        return BatchOutcome::Retry;
    };
    if matches!(
        current_group.state,
        GroupState::Paused | GroupState::Stopped
    ) {
        return BatchOutcome::Retry;
    }
    let Some(current_actor) = current_group
        .actors
        .iter()
        .find(|actor| actor.id == job.actor.id)
        .cloned()
    else {
        return BatchOutcome::Retry;
    };
    if !current_actor.enabled || current_actor.created_at != job.actor.created_at {
        return BatchOutcome::Retry;
    }
    // A job queued from an older snapshot can outlive a switch's fence. Until
    // the switch has written its handoff, nothing reaches the new owner: the
    // work goes back unsubmitted and follows the handoff once it is written.
    if cccc_core::runtime_switches::pending_for(&current_group, &current_actor).is_some() {
        return give_back(jobs, |job| {
            job.claimed.then(|| {
                CompletedDelivery::Unsubmitted(
                    "held until the member's runtime switch is completed".into(),
                )
            })
        });
    }
    // A later Mail read cannot turn a DeepSeek attempt into "never sent";
    // retain it for fact settlement before considering another submission.
    withdraw_stale_mail_notices(jobs, &job.home, &current_group, &current_actor, attempted);
    if jobs.is_empty() {
        return BatchOutcome::Delivered;
    }
    if !current_actor.external_session_id.is_empty() {
        return process_external_batch(
            jobs,
            &current_group,
            &current_actor,
            preamble_session,
            cancelled,
        );
    }
    if job.transport == "deepseek"
        && let Some(outcome) =
            settle_deepseek_attempts(jobs, &job.home, &current_group, &current_actor, attempted)
    {
        return outcome;
    }
    let target = match crate::session_owner::running_target(
        &job.home,
        &current_group.group_id,
        &current_actor,
    ) {
        Ok(target) => target,
        Err(_) => return BatchOutcome::Retry,
    };
    let retired = || actor_runtime::retirement(&job.home, &current_group.group_id, &current_actor);
    match target
        .as_ref()
        .map_or_else(retired, |target| target.observe(retired))
    {
        Ok(Some(_)) => {
            jobs.retain(|job| {
                if job.claimed || attempted.contains(&job.event.id) {
                    true
                } else {
                    super::actor_delivery::release_in_flight(job);
                    false
                }
            });
            return return_to_queue(jobs, attempted, "its runtime was retired");
        }
        Ok(None) => {}
        Err(_) => return BatchOutcome::Retry,
    }
    if let Some(target) = &target
        && target
            .observe(|| {
                actor_runtime::confirmation_pause_applies(
                    &job.home,
                    &current_group.group_id,
                    &current_actor,
                )
            })
            .unwrap_or(true)
    {
        return BatchOutcome::Retry;
    }
    // What runs now takes the work, whatever was saved for the next launch.
    let observe_owner = || actor_runtime::delivery_owner(&current_group.group_id, &current_actor);
    let owner = match target
        .as_ref()
        .map_or_else(observe_owner, |target| target.observe(observe_owner))
    {
        Ok(owner) => owner,
        Err(error) => {
            tracing::warn!(
                %error,
                group_id = %current_group.group_id,
                actor_id = %current_actor.id,
                "failed to read the Actor's runtime owner"
            );
            return BatchOutcome::Retry;
        }
    };
    // A claim names the channel it was made for. When that is no longer what
    // takes the work, the work goes back for the current owner to claim.
    let transport = super::actor_delivery::owner_transport(
        &job.home,
        &current_group,
        &current_actor,
        owner.as_ref(),
    );
    if jobs.iter().any(|job| job.transport != transport) {
        if return_to_queue(jobs, attempted, "its owner stopped") == BatchOutcome::Retry {
            return BatchOutcome::Retry;
        }
        refill_released_jobs(&job.home, &current_group, &current_actor);
        return BatchOutcome::Delivered;
    }
    if transport == "managed_session"
        && attempted.is_empty()
        && target.is_none()
        && owner
            .as_ref()
            .is_none_or(|o| o.state != actor_runtime::OwnerState::Running)
        && super::deepseek_runtime::launch_blocked(&job.home, &current_group, &current_actor)
    {
        // Leave the unsent sources in order without claiming them on every
        // tick or exhausting the automatic start budget.
        for waiting in jobs.iter_mut().filter(|job| job.claimed) {
            use super::runtime_delivery::{DeliveryOutcome, OwnerAcknowledgement};
            if super::actor_delivery::write_job_state(
                waiting,
                DeliveryOutcome::Unsubmitted("Waiting for manual start"),
                OwnerAcknowledgement::NotOffered,
            )
            .is_ok()
            {
                waiting.claimed = false;
            }
        }
        return BatchOutcome::Retry;
    }
    // A retry can acquire more sources while it waits, even for a runtime
    // that never merges fresh jobs. DeepSeek binds one source to each turn.
    // Check the live holder before the saved settings for its next launch.
    let single = jobs.len() > 1
        && match transport {
            "deepseek" => true,
            "managed_session" => {
                let read = || {
                    super::local_headless::structured_state(
                        &current_group.group_id,
                        &current_actor.id,
                    )
                };
                match target.as_ref().map_or_else(read, |t| t.observe(read)) {
                    Some(state) => state["runtime"] == "deepseek",
                    None => {
                        super::actor_profile_runtime::configured_runtime(&job.home, &current_actor)
                            .is_ok_and(|runtime| runtime == ActorRuntime::Deepseek)
                    }
                }
            }
            _ => false,
        };
    let lane = (transport == "managed_session").then(|| {
        let observe = || Lane::observe(&current_group.group_id, &current_actor.id, owner.as_ref());
        target
            .as_ref()
            .map_or_else(observe, |target| target.observe(observe))
    });
    if let Some(lane) = lane.as_ref().filter(|_| attempted.is_empty()) {
        let jobs = if single {
            &mut jobs[..1]
        } else {
            jobs.as_mut_slice()
        };
        let waiting = || {
            managed_waiting(
                &current_group.group_id,
                &current_actor.id,
                owner.as_ref(),
                jobs,
            )
        };
        let blocked = match &target {
            Some(target) => target.observe(waiting),
            None => !crate::session_owner::enabled(&job.home) && waiting(),
        };
        // An early Mail notice still goes through admission, which withdraws it.
        let refused = !super::local_headless::held_batch(
            jobs.iter().map(|job| &job.event),
            chrono::Utc::now(),
        ) && wakes.refusals.hold(lane, std::time::Instant::now());
        if (blocked || refused) && pause_unsubmitted(jobs, &current_group, &current_actor) {
            return BatchOutcome::Retry;
        }
    }
    if !refresh_claims(jobs, &current_group, &current_actor, single) {
        return BatchOutcome::Retry;
    }
    if jobs.is_empty() {
        return BatchOutcome::Delivered;
    }
    if matches!(transport, "managed_session" | "deepseek") {
        let result = process_managed_batch(
            if single { &mut jobs[..1] } else { jobs },
            &job.home,
            &current_group,
            &current_actor,
            cancelled,
            attempted,
            wakes,
            target.as_ref(),
        );
        if single && jobs.len() > 1 && matches!(result, BatchOutcome::Delivered) {
            attempted.remove(&jobs.remove(0).event.id);
            *wakes = WakeBudget::default();
            return BatchOutcome::Retry;
        }
        if matches!(result, BatchOutcome::Retry)
            && attempted.is_empty()
            && let Some(lane) = lane.filter(Lane::running)
        {
            wakes.refusals.note(lane, std::time::Instant::now());
        }
        return result;
    }
    let jobs = jobs.as_slice();
    if owner.is_none()
        && target.is_none()
        && let Ok(resolved) = super::actor_profile_runtime::resolve(&job.home, &current_actor)
        && let Some(pause) = super::runtime_session::resume_failure::terminal_pause(
            &job.home,
            &current_group.group_id,
            &resolved,
        )
    {
        return release_unsubmitted(
            jobs,
            &DeliveryReason::coded(pause.to_string(), "resume_paused"),
        );
    }
    let observed = if let Some(target) = &target {
        target.observe(|| {
            Ok(
                cccc_runtime::status(&current_group.group_id, &current_actor.id)
                    .ok()
                    .filter(|status| status.running),
            )
        })
    } else {
        ensure_running(&job.home, &current_group, &current_actor, wakes)
    };
    let status = match observed {
        Ok(Some(status)) => status,
        Ok(None) => return BatchOutcome::Retry,
        Err(reason)
            if reason
                .code
                .as_deref()
                .and_then(Conflict::from_reason)
                .is_some() =>
        {
            return release_unsubmitted(jobs, &reason);
        }
        Err(reason) => return BatchOutcome::Terminal(reason),
    };
    // Input follows the terminal that runs. It may predate the saved settings.
    let current_actor = status.launch.map_or(current_actor.clone(), |launch| {
        actor_runtime::as_launched(&current_actor, launch)
    });
    if crate::session_owner::enabled(&job.home) {
        return process_owned_pty_batch(
            jobs,
            &job.home,
            &current_group,
            &current_actor,
            &status,
            cancelled,
            attempted,
            target.as_ref(),
        );
    }
    let events = jobs.iter().map(|job| job.event.clone()).collect::<Vec<_>>();
    if crate::ops::local_headless::held_batch(&events, chrono::Utc::now())
        && !crate::ops::working_state::antigravity_hook_idle_for_status(
            &job.home,
            &current_group.group_id,
            &current_actor.id,
            &status,
        )
    {
        super::actor_delivery::withdraw_jobs(
            jobs,
            "early Mail notice withheld while the Actor works; the unread tick re-issues it",
        );
        return BatchOutcome::Delivered;
    }
    if status.startup_input_pending {
        return BatchOutcome::Retry;
    }
    let first_delivery = *preamble_session != status.started_at;
    if first_delivery {
        if current_actor.runtime != ActorRuntime::Custom
            && !wait_for_input_mode(&current_group.group_id, &current_actor.id, cancelled)
        {
            return BatchOutcome::Retry;
        }
        // agy can enable paste mode before its conversation input is mounted.
        // The ordinary submit delay comes AFTER writing and cannot protect the
        // first payload. Allow this observed startup transition to settle before
        // writing anything. This is bounded PTY pacing, not a provider handshake.
        if current_actor.runtime == ActorRuntime::Antigravity
            && !interruptible_sleep(ANTIGRAVITY_STARTUP_SETTLE, cancelled)
        {
            return BatchOutcome::Retry;
        }
        // Custom terminal programs retain their line-oriented preamble contract.
        // Native agents receive their startup context and task in one submission.
        if current_actor.runtime == ActorRuntime::Custom {
            if !matches!(
                submit_text(
                    &current_group.group_id,
                    &current_actor,
                    &status,
                    &super::actor_delivery_preamble::render(
                        &job.home,
                        &current_group,
                        &current_actor
                    ),
                    cancelled,
                ),
                PtyHandoff::Accepted
            ) {
                return BatchOutcome::Retry;
            }
            preamble_session.clone_from(&status.started_at);
            if !interruptible_sleep(PREAMBLE_DELAY, cancelled) {
                return BatchOutcome::Retry;
            }
        }
    }

    let Some(mut payload) = super::actor_delivery_render::render_batch_with_mail_context(
        &job.home,
        &current_group,
        &current_actor.id,
        &events,
    ) else {
        return BatchOutcome::Retry;
    };
    if first_delivery && current_actor.runtime != ActorRuntime::Custom {
        payload = format!(
            "{}\n\n{payload}",
            super::actor_delivery_preamble::render(&job.home, &current_group, &current_actor)
                .trim_end()
        );
    } else if current_actor.runtime == ActorRuntime::Antigravity {
        payload = format!(
            "[CCCC] If this conversation has not completed CCCC initialization, call cccc_bootstrap before handling this task. Otherwise continue without repeating bootstrap.\n\n{payload}"
        );
    }
    let instructions = super::instruction_files::check(
        &job.home,
        &current_group.group_id,
        &current_actor,
        &actor_runtime::pty_instruction_session(&status),
        &status.cwd,
    );
    if let Some(pending) = &instructions {
        payload = format!("{payload}\n\n{}", pending.delivery_line());
    }
    if super::team_rules::preference_applies(&current_group, &current_actor, &events)
        && super::team_rules::member_mcp(
            &job.home,
            &current_group.group_id,
            &current_actor,
            &status.started_at,
        )
        .is_some()
    {
        payload.push_str("\n\n");
        payload.push_str(super::team_rules::RECORD_PREFERENCE);
    }
    // Recheck immediately before writing: startup input-mode / settle waits can
    // span seconds during which PreInvocation may transition the Actor to working.
    if crate::ops::local_headless::held_batch(&events, chrono::Utc::now())
        && !crate::ops::working_state::antigravity_hook_idle_for_status(
            &job.home,
            &current_group.group_id,
            &current_actor.id,
            &status,
        )
    {
        super::actor_delivery::withdraw_jobs(
            jobs,
            "early Mail notice withheld while the Actor works; the unread tick re-issues it",
        );
        return BatchOutcome::Delivered;
    }
    attempted.extend(jobs.iter().map(|job| job.event.id.clone()));
    match submit_text(
        &current_group.group_id,
        &current_actor,
        &status,
        &payload,
        cancelled,
    ) {
        PtyHandoff::Accepted => {
            if let Some(pending) = instructions {
                pending.delivered();
            }
            preamble_session.clone_from(&status.started_at);
            finish_jobs(jobs, Some(DeliveryEvidence::TerminalWritten));
            BatchOutcome::Delivered
        }
        PtyHandoff::NotWritten(_) => {
            for job in jobs {
                attempted.remove(&job.event.id);
            }
            BatchOutcome::Retry
        }
        // Writing it again could leave the terminal with two copies.
        PtyHandoff::Uncertain(reason) => {
            let reason = format!("the terminal may hold part of this delivery: {reason}");
            for job in jobs.iter() {
                finish_job(job, CompletedDelivery::Ambiguous(reason.clone().into()));
                tell_sender(job, true);
            }
            BatchOutcome::Delivered
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_owned_pty_batch(
    jobs: &[DeliveryJob],
    home: &cccc_core::HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    status: &cccc_runtime::SessionStatus,
    cancelled: &AtomicBool,
    attempted: &mut HashSet<String>,
    target: Option<&crate::session_owner::OwnedTarget>,
) -> BatchOutcome {
    let events = jobs.iter().map(|job| job.event.clone()).collect::<Vec<_>>();
    if crate::ops::local_headless::held_batch(&events, chrono::Utc::now())
        && !crate::ops::working_state::antigravity_hook_idle_for_status(
            home,
            &group.group_id,
            &actor.id,
            status,
        )
    {
        super::actor_delivery::withdraw_jobs(
            jobs,
            "early Mail notice withheld while the Actor works; the unread tick re-issues it",
        );
        return BatchOutcome::Delivered;
    }
    let Some(mut payload) = super::actor_delivery_render::render_batch_with_mail_context(
        home, group, &actor.id, &events,
    ) else {
        return BatchOutcome::Retry;
    };
    let instructions = super::instruction_files::check(
        home,
        &group.group_id,
        actor,
        &actor_runtime::pty_instruction_session(status),
        &status.cwd,
    );
    if let Some(notice) = &instructions {
        payload.push_str(&format!("\n\n{}", notice.delivery_line()));
    }
    let started = AtomicBool::new(false);
    let result = crate::session_owner::submit_pty(
        home, group, actor, &events, &payload, cancelled, &started, target, status,
    );
    if started.load(Ordering::Acquire) {
        attempted.extend(events.iter().map(|event| event.id.clone()));
    }
    match result {
        Ok(result)
            if result.get("outcome").and_then(serde_json::Value::as_str) == Some("accepted") =>
        {
            if let Some(notice) = instructions {
                notice.delivered();
            }
            finish_jobs(
                jobs,
                DeliveryEvidence::from_json(&result["delivery_evidence"]),
            );
            BatchOutcome::Delivered
        }
        Ok(result)
            if result.get("outcome").and_then(serde_json::Value::as_str) == Some("withheld") =>
        {
            for event in &events {
                attempted.remove(&event.id);
            }
            super::actor_delivery::withdraw_jobs(
                jobs,
                "early Mail notice withheld while the Actor works; the unread tick re-issues it",
            );
            BatchOutcome::Delivered
        }
        Ok(result)
            if result.get("outcome").and_then(serde_json::Value::as_str) == Some("not_written") =>
        {
            for event in &events {
                attempted.remove(&event.id);
            }
            BatchOutcome::Retry
        }
        Err(error)
            if !started.load(Ordering::Acquire)
                || (error.kind() == std::io::ErrorKind::Interrupted
                    && crate::session_owner::maintenance_selected(home)) =>
        {
            BatchOutcome::Retry
        }
        _ => {
            for job in jobs {
                finish_job(
                    job,
                    CompletedDelivery::Ambiguous(
                        "retained terminal input outcome is unconfirmed".into(),
                    ),
                );
                tell_sender(job, true);
            }
            BatchOutcome::Delivered
        }
    }
}

/// Leave only the jobs whose current claim could not be checked for retry.
fn give_back(
    jobs: &mut Vec<DeliveryJob>,
    outcome: impl Fn(&DeliveryJob) -> Option<CompletedDelivery>,
) -> BatchOutcome {
    jobs.retain(|job| {
        let Some(result) = outcome(job) else {
            super::actor_delivery::release_in_flight(job);
            return false;
        };
        if let Err(error) = return_claim(job, result, OwnerAcknowledgement::KnownAttempt) {
            tracing::warn!(%error, event_id = %job.event.id, "cannot verify deferred delivery claim");
            return true;
        }
        false
    });
    if jobs.is_empty() {
        BatchOutcome::Delivered
    } else {
        BatchOutcome::Retry
    }
}

/// Give back only work known never written. An uncertain handoff stays for review.
fn return_to_queue(
    jobs: &mut Vec<DeliveryJob>,
    attempted: &HashSet<String>,
    reason: &str,
) -> BatchOutcome {
    give_back(jobs, |job| {
        Some(if attempted.contains(&job.event.id) {
            CompletedDelivery::Ambiguous(
                format!("{reason} while this delivery was being submitted").into(),
            )
        } else {
            CompletedDelivery::Unsubmitted(
                format!("{reason} before this delivery was submitted").into(),
            )
        })
    })
}

fn refill_released_jobs(home: &cccc_core::HomeLayout, group: &cccc_core::GroupDoc, actor: &Actor) {
    if crate::session_owner::enabled(home) && actor.external_session_id.is_empty() {
        super::actor_delivery::record_member_catchup(group, actor);
    } else {
        super::actor_delivery::dispatch_unread(home, group, &actor.id);
    }
}

fn process_external_batch(
    jobs: &mut Vec<DeliveryJob>,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    preamble_session: &mut String,
    cancelled: &AtomicBool,
) -> BatchOutcome {
    use super::local_sessions::DeliveryOutcome;
    while let Some(job) = jobs.first_mut() {
        if cancelled.load(Ordering::Acquire) {
            return BatchOutcome::Retry;
        }
        let Ok(group) =
            GroupStore::new(job.home.clone()).and_then(|store| store.load(&group.group_id))
        else {
            return BatchOutcome::Retry;
        };
        let Some(actor) = group.actors.iter().find(|current| {
            current.id == actor.id
                && cccc_core::actors::generation_identity(current)
                    == cccc_core::actors::generation_identity(&job.actor)
                && current.external_session_id == job.actor.external_session_id
                && current.enabled
        }) else {
            return BatchOutcome::Retry;
        };
        if matches!(group.state, GroupState::Paused | GroupState::Stopped) {
            return BatchOutcome::Retry;
        }
        let Some(session) =
            super::local_sessions::session_marker(&job.home, &actor.external_session_id)
        else {
            return defer_external_job(job);
        };
        if !super::local_sessions::connected(&job.home, &actor.external_session_id) {
            return defer_external_job(job);
        }
        let events = std::slice::from_ref(&job.event);
        let Some(mut text) = super::actor_delivery_render::render_batch_with_mail_context(
            &job.home, &group, &actor.id, events,
        ) else {
            return BatchOutcome::Terminal("Native delivery could not be rendered".into());
        };
        let preamble = super::actor_delivery_preamble::render(&job.home, &group, actor);
        let marker = preamble_marker(&session, chrono::Utc::now().timestamp(), &preamble);
        let complete_preamble =
            super::actor_delivery_preamble::NativeStamp::new(&job.home, &group, actor, &marker);
        let first_delivery = *preamble_session != marker && complete_preamble.is_due();
        let includes_preamble = first_delivery && actor.runtime != ActorRuntime::Claude;
        let mut instructions = super::local_sessions::instruction_session(&job.home, actor)
            .and_then(|(session, root)| {
                super::instruction_files::check(&job.home, &group.group_id, actor, &session, &root)
            });
        let mut rules =
            super::local_sessions::rules_session(&job.home, actor).and_then(|session| {
                super::team_rules::check(&job.home, &group.group_id, actor, &session)
            });
        if actor.runtime == ActorRuntime::Claude {
            let short = instructions
                .as_ref()
                .map(super::instruction_files::Pending::short_line);
            let rules_short = rules.as_ref().map(super::team_rules::Pending::short_line);
            let Some(notice) = super::actor_delivery_render::claude_notice_with_rules(
                &group,
                actor,
                &job.event,
                short.as_deref(),
                rules_short.as_deref(),
                &text,
                first_delivery,
            ) else {
                return BatchOutcome::Terminal(
                    "Native notification routing context exceeds the Claude Monitor budget".into(),
                );
            };
            if !notice.instructions {
                instructions = None;
            }
            if !notice.rules {
                rules = None;
            }
            text = notice.text;
        } else if first_delivery {
            text = format!("{preamble}\n\n{text}");
        } else {
            // One native session may serve several Groups. Later messages
            // still identify their receiving member without repeating startup.
            let context = super::actor_delivery_preamble::receiving_context(&group, actor);
            text = format!("{context}\n\n{text}");
        }
        if actor.runtime != ActorRuntime::Claude
            && let Some(pending) = &instructions
        {
            let noticed = format!("{text}\n\n{}", pending.delivery_line());
            // The notice is never why a message cannot be delivered.
            if matches!(
                super::local_sessions::preflight(&job.home, actor, &noticed),
                Err(super::local_sessions::PreflightError::Rejected(_))
            ) {
                instructions = None;
            } else {
                text = noticed;
            }
        }
        // Added after the instruction-file line, so it never pushes that line out.
        if actor.runtime != ActorRuntime::Claude
            && let Some(pending) = &rules
        {
            let noticed = format!("{text}\n\n{}", pending.delivery_line());
            if matches!(
                super::local_sessions::preflight(&job.home, actor, &noticed),
                Err(super::local_sessions::PreflightError::Rejected(_))
            ) {
                rules = None;
            } else {
                text = noticed;
            }
        }
        match super::local_sessions::preflight_event(actor, &job.event)
            .and_then(|()| super::local_sessions::preflight(&job.home, actor, &text))
        {
            Ok(()) => {}
            Err(super::local_sessions::PreflightError::Unavailable) => {
                return defer_external_job(job);
            }
            Err(super::local_sessions::PreflightError::Rejected(reason)) => {
                match super::actor_delivery::finish_native_before_submit_failure(
                    job,
                    &group,
                    reason.into(),
                ) {
                    Ok(true) => tell_sender(job, false),
                    Ok(false) => {}
                    Err(_) => return BatchOutcome::Retry,
                }
                jobs.remove(0);
                continue;
            }
        }
        if !job.claimed {
            match super::runtime_delivery::claim_pending(
                &job.home,
                &group,
                actor,
                &job.event,
                "local_session",
                false,
            ) {
                Ok(super::runtime_delivery::ClaimResult::Claimed) => job.claimed = true,
                Ok(super::runtime_delivery::ClaimResult::Terminal(_)) => {
                    super::actor_delivery::release_in_flight(job);
                    jobs.remove(0);
                    continue;
                }
                Err(error) => {
                    tracing::warn!(message = %error.message, "failed to claim native handoff");
                    return BatchOutcome::Retry;
                }
            }
        }
        let pending_read = actor.runtime == ActorRuntime::Claude
            && super::team_rules::preference_applies(&group, actor, events)
            && super::team_rules::expect_read(&job.home, &group.group_id, actor, &job.event.id);
        let outcome =
            super::local_sessions::submit(&job.home, &group, actor, events, text, cancelled);
        if pending_read && !matches!(outcome, DeliveryOutcome::Accepted) {
            super::team_rules::take_read(&job.home, &group.group_id, actor, &job.event.id);
        }
        match outcome {
            DeliveryOutcome::Unavailable => return defer_external_job(job),
            DeliveryOutcome::Accepted => {
                if includes_preamble {
                    complete_preamble.given();
                }
                complete_job(job, Some(DeliveryEvidence::ChannelAccepted));
                *preamble_session = marker;
                if let Some(pending) = instructions {
                    pending.delivered();
                }
                if let Some(pending) = rules {
                    pending.delivered();
                }
            }
            DeliveryOutcome::Rejected(reason) => {
                finish_job(job, CompletedDelivery::Failed(reason.into()));
                tell_sender(job, false);
            }
            DeliveryOutcome::Ambiguous(reason) => {
                finish_job(
                    job,
                    CompletedDelivery::Ambiguous(DeliveryReason::coded(
                        reason,
                        "native_receiver_unconfirmed",
                    )),
                );
                tell_sender(job, true);
            }
        }
        // A rejected or uncertain handoff never holds the remaining jobs hostage.
        jobs.remove(0);
    }
    BatchOutcome::Delivered
}

/// A delivery owes the Preamble when this differs from the last one accepted: in
/// a new conversation, after a reported compaction and when its text changes.
/// The hour gives a compaction nobody reported one more chance, since a missed
/// signal looks just like none.
fn preamble_marker(session: &str, now: i64, preamble: &str) -> String {
    super::actor_delivery_preamble::native_marker(session, now, preamble)
}

fn defer_external_job(job: &mut DeliveryJob) -> BatchOutcome {
    if job.claimed {
        // Unavailable proves this attempt never crossed the native handoff
        // boundary. Keep the in-memory slot, but not an uncertain durable claim.
        match super::runtime_delivery::append_state(
            &job.home,
            &job.group.group_id,
            &job.actor.id,
            &job.actor.created_at,
            &job.event.id,
            "local_session",
            super::runtime_delivery::DeliveryOutcome::Unsubmitted(
                "Native receive channel unavailable before submission",
            )
            .with_reason_code(Some("native_receiver_unavailable")),
        ) {
            Ok(_) => job.claimed = false,
            Err(error) => {
                tracing::warn!(message = %error.message, "failed to release unsubmitted native claim");
            }
        }
    }
    BatchOutcome::Retry
}

/// A reason to wait is not evidence that a previous submission wrote nothing.
fn managed_waiting(
    group: &str,
    actor: &str,
    owner: Option<&actor_runtime::RegisteredOwner>,
    jobs: &[DeliveryJob],
) -> bool {
    use actor_runtime::{OwnerIdentity, OwnerState, RegisteredOwner};
    let Some(RegisteredOwner {
        identity: OwnerIdentity::Managed {
            generation: Some(generation),
        },
        state: OwnerState::Running,
    }) = owner
    else {
        return false;
    };
    let Some(state) = super::local_headless::structured_state(group, actor) else {
        return false;
    };
    if state["generation"].as_str() != Some(generation.as_str()) || state["running"] != true {
        return false;
    }
    if state["runtime"] == "codex" {
        return cccc_runtime::status(group, actor).is_ok_and(|viewer| {
            viewer.running && viewer.launch.is_none() && viewer.startup_input_pending
        });
    }
    busy_single_turn(&state, jobs)
}

fn busy_single_turn(state: &serde_json::Value, jobs: &[DeliveryJob]) -> bool {
    // The structured working flag excludes turns typed in a shared Hermes terminal.
    // Early notices still go through admission so the owner can withdraw them.
    state["working"] == true
        && serde_json::from_value(state["runtime"].clone())
            .is_ok_and(super::codex_voice_analyst::AnalystSession::structured_runtime)
        && !super::local_headless::held_batch(jobs.iter().map(|j| &j.event), chrono::Utc::now())
}

/// Keep the in-memory slots and order without another attempt. The session must
/// have refused at least one source of this batch. A source that joined later
/// was never offered to it, so its claim is released with a receipt of its own.
fn pause_unsubmitted(jobs: &mut [DeliveryJob], group: &cccc_core::GroupDoc, actor: &Actor) -> bool {
    use super::runtime_delivery::{DeliveryOutcome, OwnerAcknowledgement, latest_state};
    let released = jobs
        .iter()
        .map(|job| {
            cccc_core::inbox::delivery_is_unsubmitted(&job.home, group, &actor.id, &job.event.id)
                .unwrap_or(false)
        })
        .collect::<Vec<_>>();
    if !released.contains(&true) {
        return false;
    }
    let joined = |job: &DeliveryJob| {
        job.claimed
            && latest_state(&job.home, &group.group_id, &actor.id, &job.event.id)
                .is_ok_and(|state| state.is_some_and(|(state, _)| state == "claimed"))
    };
    if !jobs
        .iter()
        .zip(&released)
        .all(|(job, released)| *released || joined(job))
    {
        return false;
    }
    for (job, released) in jobs.iter_mut().zip(released) {
        if !released
            && let Err(error) = super::actor_delivery::write_job_state(
                job,
                DeliveryOutcome::Unsubmitted("Waiting for the agent to take earlier messages"),
                OwnerAcknowledgement::NotOffered,
            )
        {
            tracing::warn!(message = %error.message, "failed to release a waiting claim");
            return false;
        }
        job.claimed = false;
    }
    true
}

/// An in-memory job can outlive an Unsubmitted or Failed settlement. Reclaim
/// before the next native attempt rather than trusting its old `claimed` flag.
fn refresh_claims(
    jobs: &mut Vec<DeliveryJob>,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    single: bool,
) -> bool {
    let mut index = 0;
    while index < jobs.len() && (!single || index == 0) {
        let job = &mut jobs[index];
        let state = match super::runtime_delivery::latest_state(
            &job.home,
            &group.group_id,
            &actor.id,
            &job.event.id,
        ) {
            Ok(state) => state,
            Err(_) => return false,
        };
        if state
            .as_ref()
            .is_some_and(|(state, channel)| state == "claimed" && channel == job.transport)
            && job.claimed
        {
            index += 1;
            continue;
        }
        job.claimed = false;
        use super::runtime_delivery::{ClaimResult, claim_current_attempt};
        let result = claim_current_attempt(&job.home, group, actor, &job.event.id, job.transport);
        match result {
            Ok(ClaimResult::Claimed) => {
                job.claimed = true;
                index += 1;
            }
            Ok(ClaimResult::Terminal(_)) => {
                super::actor_delivery::release_in_flight(job);
                jobs.remove(index);
            }
            Err(_) => return false,
        }
    }
    true
}

/// Unknown ownership cannot spend an automatic wake or be treated as stopped.
fn push_owner_running(group: &str, actor: &str) -> std::io::Result<bool> {
    use actor_runtime::{OwnerIdentity, OwnerState};
    let Some(owner) = actor_runtime::registered_owner(group, actor)? else {
        return Ok(false);
    };
    if !matches!(
        owner.identity,
        OwnerIdentity::DeepSeek { .. } | OwnerIdentity::Managed { .. }
    ) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "delivery owner changed",
        ));
    }
    Ok(owner.state == OwnerState::Running)
}

fn settle_deepseek_attempts(
    jobs: &mut Vec<DeliveryJob>,
    home: &cccc_core::HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    attempted: &mut HashSet<String>,
) -> Option<BatchOutcome> {
    // A finished or disconnected native turn is not permission to wake a new
    // generation and repeat its input. Observe the original source first,
    // including when its holder is no longer running.
    while let Some(job) = jobs.first()
        && attempted.contains(&job.event.id)
    {
        use crate::session_owner::RetainedDelivery;
        let fact = crate::session_owner::observe_attempt(
            home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            &job.event.id,
            false,
        );
        match fact {
            Ok(RetainedDelivery::Pending) => return Some(BatchOutcome::Retry),
            Ok(RetainedDelivery::Failed(reason)) => {
                let job = jobs.remove(0);
                attempted.remove(&job.event.id);
                super::actor_delivery::close_rejected(&job, &reason);
                tell_sender(&job, false);
            }
            Ok(RetainedDelivery::Accepted(evidence)) => complete_job(&jobs.remove(0), evidence),
            Ok(RetainedDelivery::Unsubmitted) => {
                attempted.remove(&job.event.id);
                if return_to_queue(jobs, attempted, "its owner stopped") == BatchOutcome::Retry {
                    return Some(BatchOutcome::Retry);
                }
                refill_released_jobs(home, group, actor);
                return Some(BatchOutcome::Delivered);
            }
            _ => {
                let job = jobs.remove(0);
                attempted.remove(&job.event.id);
                finish_job(
                    &job,
                    CompletedDelivery::Ambiguous(
                        "native turn ended without a confirmed result after submission".into(),
                    ),
                );
            }
        }
    }
    if jobs.is_empty() {
        return Some(BatchOutcome::Delivered);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn process_managed_batch(
    jobs: &mut [DeliveryJob],
    home: &cccc_core::HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    cancelled: &AtomicBool,
    attempted: &mut HashSet<String>,
    wakes: &mut WakeBudget,
    target: Option<&crate::session_owner::OwnedTarget>,
) -> BatchOutcome {
    let running = match target.map_or_else(
        || push_owner_running(&group.group_id, &actor.id),
        |_| Ok(true),
    ) {
        Ok(running) => running,
        Err(_) => return BatchOutcome::Retry,
    };
    if !running {
        if super::deepseek_runtime::launch_blocked(home, group, actor) {
            return BatchOutcome::Retry;
        }
        // While the user answers a confirmation nothing is started, so nothing
        // is spent: the wait can outlast every start this batch has.
        if !actor_runtime::confirmation_required(&group.group_id, &actor.id) {
            match wakes.spend(&group.group_id, &actor.id) {
                Ok(true) => {}
                Ok(false) => return BatchOutcome::Retry,
                Err(reason) => return BatchOutcome::Terminal(reason),
            }
        }
        match actor_runtime::apply(home, group, &actor.id, "actor.start") {
            Ok(None) if matches!(push_owner_running(&group.group_id, &actor.id), Ok(true)) => {}
            Ok(_) => return BatchOutcome::Retry,
            Err(error) => {
                if let Some(reason) = terminal_reason(&error) {
                    return BatchOutcome::Terminal(reason);
                }
                if let Some(reason) = resume_refusal(&error) {
                    return release_unsubmitted(jobs, &reason);
                }
                let command_pause = actor_runtime::command_pause_reason(&error);
                if error.code == actor_runtime::RUNTIME_CONFIRMATION_PAUSED
                    || command_pause.is_some()
                    || super::codex_voice_analyst::AcpAuthenticationRequired::from_code(&error.code)
                        .is_some()
                {
                    let reason = DeliveryReason::coded(
                        error.message.clone(),
                        command_pause.unwrap_or(&error.code),
                    );
                    return release_unsubmitted(jobs, &reason);
                }
                if matches!(
                    error.code.as_str(),
                    actor_runtime::CLAUDE_RESUME_FAILED | actor_runtime::RUNTIME_RESUME_FAILED
                ) {
                    super::actor_delivery::return_paused_jobs(jobs, error.message);
                    return BatchOutcome::Delivered;
                }
                tracing::warn!(
                    group_id = %group.group_id,
                    actor_id = %actor.id,
                    message = %error.message,
                    "failed to auto-wake managed actor for message delivery"
                );
                return BatchOutcome::Retry;
            }
        }
    }
    let events = jobs.iter().map(|job| job.event.clone()).collect::<Vec<_>>();
    let started = AtomicBool::new(false);
    let outcome = crate::ops::local_headless::submit_batch_marked(
        home, group, actor, &events, cancelled, &started, target,
    );
    // A refusal by this owner cannot settle an earlier, uncertain handoff.
    if outcome == super::local_headless::BatchSubmission::PiRejected && !attempted.is_empty() {
        return settle_managed_batch(jobs, super::local_headless::BatchSubmission::Unconfirmed);
    }
    if started.load(Ordering::Acquire) {
        attempted.extend(jobs.iter().map(|job| job.event.id.clone()));
    }
    if outcome == super::local_headless::BatchSubmission::ViewerHeld && !attempted.is_empty() {
        return BatchOutcome::Retry;
    }
    settle_managed_batch(jobs, outcome)
}

/// Withdraw stale notices, preserving attempted DeepSeek input for settlement.
fn withdraw_stale_mail_notices(
    jobs: &mut Vec<DeliveryJob>,
    home: &cccc_core::HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    attempted: &HashSet<String>,
) {
    let (stale, live): (Vec<_>, Vec<_>) = std::mem::take(jobs).into_iter().partition(|job| {
        !(job.transport == "deepseek" && attempted.contains(&job.event.id))
            && crate::ops::runtime_delivery::is_stale_mail_notice(
                home, group, &actor.id, &job.event,
            )
    });
    *jobs = live;
    if !stale.is_empty() {
        super::actor_delivery::withdraw_jobs(
            &stale,
            crate::ops::runtime_delivery::STALE_MAIL_NOTICE,
        );
    }
}

/// Keep deferred work on the same worker, including a locally held viewer.
fn settle_managed_batch(
    jobs: &mut [DeliveryJob],
    outcome: crate::ops::local_headless::BatchSubmission,
) -> BatchOutcome {
    match outcome {
        crate::ops::local_headless::BatchSubmission::Accepted(evidence) => {
            finish_jobs(jobs, evidence);
        }
        crate::ops::local_headless::BatchSubmission::LegacyFailed
        | crate::ops::local_headless::BatchSubmission::PiRejected => {
            let reason = if outcome == crate::ops::local_headless::BatchSubmission::PiRejected {
                DeliveryReason::pi_prompt_rejected()
            } else {
                DeliveryReason::from("DeepSeek ACP turn failed")
            };
            for job in jobs {
                super::actor_delivery::close_rejected(job, &reason);
                tell_sender(job, false);
            }
        }
        crate::ops::local_headless::BatchSubmission::ViewerHeld => {
            // An independent owner records this at the controller. Only the
            // local viewer returns ViewerHeld directly to the worker.
            use super::runtime_delivery::{DeliveryOutcome, OwnerAcknowledgement};
            for job in jobs.iter_mut().filter(|job| job.claimed) {
                match super::actor_delivery::write_job_state(
                    job,
                    DeliveryOutcome::Unsubmitted("Waiting for terminal startup input"),
                    OwnerAcknowledgement::NotOffered,
                ) {
                    Ok(_) => job.claimed = false,
                    Err(error) => {
                        tracing::warn!(message = %error.message, "failed to release unsubmitted viewer claim")
                    }
                }
            }
            return BatchOutcome::Retry;
        }
        crate::ops::local_headless::BatchSubmission::Deferred => return BatchOutcome::Retry,
        crate::ops::local_headless::BatchSubmission::Withheld => {
            super::actor_delivery::withdraw_jobs(
                jobs,
                "early Mail notice withheld while the Actor works; the unread tick re-issues it",
            );
        }
        crate::ops::local_headless::BatchSubmission::Unconfirmed => {
            let reason = "Managed input receipt was not confirmed; inspect the Actor before an explicit retry";
            for job in jobs {
                if let Err(error) = append_job_state(
                    job,
                    crate::ops::runtime_delivery::DeliveryOutcome::Ambiguous(reason),
                ) {
                    // The original durable claim remains unretryable and is
                    // reconciled as ambiguous on daemon restart.
                    tracing::error!(message=%error.message, event_id=%job.event.id, "failed to persist unconfirmed managed delivery");
                }
                super::actor_delivery::release_in_flight(job);
                tell_sender(job, true);
            }
        }
    }
    // Terminal handling includes uncertainty; only Deferred enters automatic retry.
    BatchOutcome::Delivered
}

/// Terminal programs other than Custom take a batch as one submission. Managed
/// sessions take their messages one turn at a time.
pub(super) fn merges_batches(job: &DeliveryJob) -> bool {
    use actor_runtime::{OwnerIdentity, RegisteredOwner};
    if !job.actor.external_session_id.is_empty() {
        return false;
    }
    let observe = || actor_runtime::delivery_owner(&job.group.group_id, &job.actor);
    let owner = crate::session_owner::running_target(&job.home, &job.group.group_id, &job.actor)
        .and_then(|target| {
            target
                .as_ref()
                .map_or_else(observe, |target| target.observe(observe))
        });
    let actor = match owner {
        Ok(None) => job.actor.clone(),
        Ok(Some(RegisteredOwner {
            identity: OwnerIdentity::Pty { launch, .. },
            ..
        })) => actor_runtime::as_launched(&job.actor, launch),
        Ok(Some(_)) | Err(_) => return false,
    };
    actor.runtime != ActorRuntime::Custom && !crate::ops::local_headless::supports(&actor)
}

fn finish_jobs(jobs: &[DeliveryJob], evidence: Option<DeliveryEvidence>) {
    for job in jobs {
        complete_job(job, evidence);
    }
}

/// The automatic starts a batch has used. The spacing is real time: every new
/// message ends a deferred wait early, so a count alone would be spent at once
/// and a program that is only being replaced would never get its few seconds.
#[derive(Default)]
pub struct WakeBudget {
    spent: u32,
    next: Option<std::time::Instant>,
    refusals: Refusals,
}

/// What decides whether a refused submission is worth repeating.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Lane {
    owner: Option<actor_runtime::RegisteredOwner>,
    working: bool,
    ready: bool,
    /// The terminal waits for sign-in or another startup step.
    held: bool,
}

impl Lane {
    fn observe(group: &str, actor: &str, owner: Option<&actor_runtime::RegisteredOwner>) -> Self {
        let state = super::local_headless::structured_state(group, actor).unwrap_or_default();
        Self {
            owner: owner.cloned(),
            working: state["working"] == true,
            ready: super::local_headless::ready_for_mail_notice(group, actor),
            held: cccc_runtime::status(group, actor)
                .is_ok_and(|status| status.running && status.startup_input_pending),
        }
    }

    fn running(&self) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|owner| owner.state == actor_runtime::OwnerState::Running)
    }
}

/// Every submission a session refuses leaves two receipts in the ledger, so the
/// pause between them doubles up to a minute. The end of a turn or another
/// session ends the pause at the worker's next poll; a new message does not.
#[derive(Default)]
struct Refusals {
    count: u32,
    lane: Option<Lane>,
    until: Option<std::time::Instant>,
}

impl Refusals {
    const MAX_PAUSE: Duration = Duration::from_secs(60);

    fn hold(&mut self, lane: &Lane, now: std::time::Instant) -> bool {
        if self.lane.as_ref() != Some(lane) {
            *self = Self::default();
        }
        self.until.is_some_and(|until| now < until)
    }

    fn note(&mut self, lane: Lane, now: std::time::Instant) {
        let pause = Duration::from_millis(250 << self.count.min(8));
        self.count = self.count.saturating_add(1);
        self.until = Some(now + pause.min(Self::MAX_PAUSE));
        self.lane = Some(lane);
    }
}

impl WakeBudget {
    /// Skip the wait before the next start, as if it had passed.
    #[cfg(test)]
    pub(super) fn elapse(&mut self) {
        self.next = None;
    }

    /// Whether to start now. `Err` says why there will be no other start.
    fn spend(&mut self, group_id: &str, actor_id: &str) -> Result<bool, DeliveryReason> {
        if self.spent >= WAKES_PER_BATCH {
            return Err(DeliveryReason::coded(
                stopped_reason(group_id, actor_id),
                "agent_not_running",
            ));
        }
        let now = std::time::Instant::now();
        if self.next.is_some_and(|next| now < next) {
            return Ok(false);
        }
        self.spent += 1;
        self.next = Some(now + super::actor_delivery::deferred_retry_delay(self.spent));
        Ok(true)
    }
}

/// Only the exit code: what the program printed stays in its terminal.
fn stopped_reason(group_id: &str, actor_id: &str) -> String {
    match cccc_runtime::status(group_id, actor_id)
        .ok()
        .and_then(|status| status.exit_code)
    {
        Some(code) => format!("The agent exited (code {code}); check its terminal, then retry"),
        None => "The agent could not be kept running; check its command and terminal, then retry"
            .to_owned(),
    }
}

fn ensure_running(
    home: &cccc_core::HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &Actor,
    wakes: &mut WakeBudget,
) -> Result<Option<cccc_runtime::SessionStatus>, DeliveryReason> {
    if actor_runtime::confirmation_pause_applies(home, &group.group_id, actor).unwrap_or(true) {
        return Ok(None);
    }
    if let Ok(status) = cccc_runtime::status(&group.group_id, &actor.id)
        && status.running
    {
        return Ok(Some(status));
    }
    if !wakes.spend(&group.group_id, &actor.id)? {
        return Ok(None);
    }
    let status = match actor_runtime::apply(home, group, &actor.id, "actor.start") {
        Ok(Some(status)) if status.running => status,
        Ok(_) => return Ok(None),
        Err(error) => {
            if let Ok(status) = cccc_runtime::status(&group.group_id, &actor.id)
                && status.running
            {
                status
            } else if let Some(reason) = terminal_reason(&error).or_else(|| resume_refusal(&error))
            {
                return Err(reason);
            } else {
                tracing::warn!(
                    group_id = %group.group_id,
                    actor_id = %actor.id,
                    message = %error.message,
                    "failed to auto-wake actor for message delivery"
                );
                return Ok(None);
            }
        }
    };
    Ok(Some(status))
}

fn submit_text(
    group_id: &str,
    actor: &Actor,
    expected: &cccc_runtime::SessionStatus,
    text: &str,
    cancelled: &AtomicBool,
) -> PtyHandoff {
    // Configuration and terminal ownership can change while this batch is waiting.
    // Reclassify before each preamble/payload, then pin the observed PTY at the writer.
    if super::local_headless::uses_managed_delivery(group_id, actor) {
        return PtyHandoff::NotWritten(cccc_runtime::PtyHandoffReason::SessionChanged);
    }
    super::actor_delivery::submit_terminal_text_for_session(expected, actor, text, cancelled)
}

#[cfg(test)]
fn submit_sequence(actor: &Actor) -> &'static [&'static [u8]] {
    super::actor_delivery::terminal_submit_sequence(actor)
}

pub(crate) fn wait_for_input_mode(group_id: &str, actor_id: &str, cancelled: &AtomicBool) -> bool {
    let deadline = std::time::Instant::now() + INPUT_MODE_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if cccc_runtime::bracketed_paste_enabled(group_id, actor_id).unwrap_or(false) {
            return true;
        }
        if !cccc_runtime::status(group_id, actor_id).is_ok_and(|status| status.running) {
            return false;
        }
        if !interruptible_sleep(Duration::from_millis(50), cancelled) {
            return false;
        }
    }
    !cancelled.load(Ordering::Acquire)
}

pub(crate) fn interruptible_sleep(duration: Duration, cancelled: &AtomicBool) -> bool {
    let deadline = std::time::Instant::now().checked_add(duration);
    while !cancelled.load(Ordering::Acquire) {
        let remaining = deadline.map_or(Duration::from_millis(50), |deadline| {
            deadline.saturating_duration_since(std::time::Instant::now())
        });
        if remaining.is_zero() {
            return true;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_new_message_cannot_hurry_the_next_start() {
        let mut wakes = WakeBudget::default();
        assert_eq!(wakes.spend("group", "peer1"), Ok(true));
        assert!(wakes.next.is_some());
        // Far enough that a paused test run cannot reach it.
        wakes.next = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        for _ in 0..100 {
            assert_eq!(wakes.spend("group", "peer1"), Ok(false));
        }
        assert_eq!(wakes.spent, 1);
    }

    #[test]
    fn the_last_start_is_followed_by_the_reason() {
        let mut wakes = WakeBudget::default();
        for _ in 0..WAKES_PER_BATCH {
            wakes.next = None;
            assert_eq!(wakes.spend("group", "peer1"), Ok(true));
        }
        assert!(wakes.spend("group", "peer1").is_err_and(|reason| {
            reason.text.contains("then retry")
                && reason.code.as_deref() == Some("agent_not_running")
        }));
    }

    use super::*;
    use cccc_contracts::{Actor, ActorRuntime, ActorSubmit, Event};

    #[test]
    fn a_gated_deepseek_member_keeps_its_queue_without_using_the_wake_budget() {
        use crate::ops::runtime_delivery;
        use cccc_core::deepseek_restart_gate as gate;
        let temp = tempfile::tempdir().expect("temporary group directory");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home layout");
        let store = GroupStore::new(home.clone()).expect("open group store");
        let mut group = store
            .create("manual start", "")
            .expect("create gated group");
        let mut actor = Actor::new("ds");
        actor.runtime = ActorRuntime::Deepseek;
        actor.command = vec!["not-a-provider".into()];
        actor.normalize_runtime_constraints();
        group.actors.push(actor.clone());
        group.running = true;
        group.state = GroupState::Active;
        store.save(&group).expect("save running group");
        let id = &group.group_id;
        gate::record_running_generation(&home, id, &actor.id, &actor.created_at, "g1")
            .expect("record current generation");
        assert!(
            gate::require_manual_restart(
                &home,
                id,
                &actor.id,
                &actor.created_at,
                "g1",
                "credential_rejected"
            )
            .expect("set manual start gate")
        );
        let mut event = Event::new("chat.message", id);
        event.by = "user".into();
        event.data = serde_json::json!({"text":"queued","to":["ds"],"message_mode":"send"})
            .as_object()
            .expect("message data")
            .clone();
        let ledger = store.ledger_path(id).expect("group ledger path");
        cccc_core::ledger::append(&ledger, &event).expect("append queued message");
        let transport = "managed_session";
        runtime_delivery::claim(&home, &group, &actor, &event.id, transport, false)
            .expect("claim queued message");
        let mut jobs = vec![DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed: true,
            transport,
        }];
        let mut wakes = WakeBudget::default();
        let mut attempted = HashSet::new();
        for _ in 0..=WAKES_PER_BATCH {
            assert_eq!(
                process_batch_tracked(
                    &mut jobs,
                    &mut String::new(),
                    &AtomicBool::new(false),
                    &mut attempted,
                    &mut wakes
                ),
                BatchOutcome::Retry
            );
        }
        assert_eq!(wakes.spent, 0);
        assert!(attempted.is_empty());
        assert!(
            cccc_core::inbox::delivery_is_unsubmitted(&home, &group, &actor.id, &event.id)
                .expect("read unsubmitted state")
        );
        assert_eq!(
            cccc_core::ledger::read_all(&ledger)
                .expect("read delivery receipts")
                .iter()
                .filter(|e| e.kind == "runtime.delivery")
                .count(),
            2
        );
        assert!(
            gate::manual_restart_required(&home, id, &actor.id, &actor.created_at)
                .expect("read manual start gate")
        );
    }

    fn lane(generation: &str, working: bool, ready: bool) -> Lane {
        Lane {
            owner: Some(actor_runtime::RegisteredOwner {
                identity: actor_runtime::OwnerIdentity::Managed {
                    generation: Some(generation.into()),
                },
                state: actor_runtime::OwnerState::Running,
            }),
            working,
            ready,
            held: false,
        }
    }

    /// Polls every four seconds, as the worker does, and counts submissions.
    fn refused_attempts(refusals: &mut Refusals, lane: &Lane, polls: u64) -> u64 {
        let start = std::time::Instant::now();
        (0..polls)
            .filter(|poll| {
                let now = start + Duration::from_secs(4 * poll);
                let attempt = !refusals.hold(lane, now);
                if attempt {
                    refusals.note(lane.clone(), now);
                }
                attempt
            })
            .count() as u64
    }

    #[test]
    fn refusals_pause_up_to_a_minute_until_the_lane_changes() {
        let now = std::time::Instant::now();
        let (busy, idle) = (lane("one", true, false), lane("one", false, true));
        let mut refusals = Refusals::default();
        assert_eq!(refused_attempts(&mut refusals, &busy, 1_000), 74);

        // The end of the turn and a new session each allow the next attempt.
        for changed in [
            idle.clone(),
            lane("one", false, false),
            lane("two", true, false),
        ] {
            let mut refusals = Refusals::default();
            refusals.note(busy.clone(), now);
            assert!(refusals.hold(&busy, now));
            assert!(!refusals.hold(&changed, now));
        }

        let mut refusals = Refusals::default();
        let pauses = (0..12)
            .map(|_| {
                refusals.note(idle.clone(), now);
                refusals.until.expect("pause") - now
            })
            .collect::<Vec<_>>();
        assert_eq!(pauses[0], Duration::from_millis(250));
        assert!(
            pauses
                .windows(2)
                .all(|pair| pair[1] == (pair[0] * 2).min(Refusals::MAX_PAUSE))
        );
        assert_eq!(pauses[11], Refusals::MAX_PAUSE);
    }

    #[test]
    fn waiting_requires_a_refusal_and_gives_each_later_source_one_receipt() {
        use crate::ops::local_headless::BatchSubmission;
        use crate::ops::runtime_delivery::{self, DeliveryOutcome, OwnerAcknowledgement};
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("pending delivery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save fixture group");
        let ledger = store.ledger_path(&group.group_id).expect("ledger");
        let claim = || {
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = "user".into();
            event.data = serde_json::json!({"text":"work","to":["peer1"],"message_mode":"send"})
                .as_object()
                .expect("message fields")
                .clone();
            cccc_core::ledger::append(&ledger, &event).expect("source");
            runtime_delivery::claim(&home, &group, &actor, &event.id, "managed_session", false)
                .expect("first attempt");
            DeliveryJob {
                home: home.clone(),
                group: group.clone(),
                actor: actor.clone(),
                event,
                claimed: true,
                transport: "managed_session",
            }
        };
        let count = || {
            cccc_core::ledger::read_all(&ledger)
                .expect("read receipts")
                .len()
        };
        let mut jobs = vec![claim()];
        assert!(!pause_unsubmitted(&mut jobs, &group, &actor));
        assert_eq!(
            settle_managed_batch(&mut jobs, BatchSubmission::ViewerHeld),
            BatchOutcome::Retry
        );
        assert!(!jobs[0].claimed);
        let settled = count();
        for _ in 0..3 {
            assert!(pause_unsubmitted(&mut jobs, &group, &actor));
        }
        assert_eq!(count(), settled);
        // A source that joins a refused batch waits with one receipt of its own.
        jobs.push(claim());
        let joined = count();
        for _ in 0..1_000 {
            assert!(pause_unsubmitted(&mut jobs, &group, &actor));
        }
        assert!(jobs.iter().all(|job| !job.claimed));
        assert_eq!(count(), joined + 1);
        assert!(refresh_claims(&mut jobs, &group, &actor, false));
        assert_eq!(jobs.len(), 2);
        for job in &jobs {
            assert!(job.claimed);
            super::super::actor_delivery::write_job_state(
                job,
                DeliveryOutcome::Unsubmitted("busy"),
                OwnerAcknowledgement::NotOffered,
            )
            .expect("owner settlement");
        }
        assert!(pause_unsubmitted(&mut jobs, &group, &actor));
        assert!(jobs.iter().all(|job| !job.claimed));
        let busy = |runtime: &str, working: bool| serde_json::json!({"runtime":runtime, "working": working});
        for runtime in ["antigravity", "pi", "hermes", "deepseek"] {
            assert!(busy_single_turn(&busy(runtime, true), &jobs));
            assert!(!busy_single_turn(&busy(runtime, false), &jobs));
        }
        for runtime in ["codex", "claude", "opencode", "kilo", "other"] {
            assert!(!busy_single_turn(&busy(runtime, true), &jobs));
        }
        let state = busy("antigravity", true);
        let notice = &mut jobs[0].event;
        notice.kind = "system.notify".into();
        notice.by = "system".into();
        notice.data = serde_json::json!({"kind":"mail_notice","target_actor_id":"peer1","context":{"deliver_by":"2099-01-01T00:00:00Z"}})
            .as_object().expect("notice fields").clone();
        assert!(
            !busy_single_turn(&state, &jobs[..1]),
            "early Mail reaches withdrawal"
        );
        assert!(
            busy_single_turn(&state, &jobs),
            "ordinary work remains in a mixed batch"
        );
    }

    #[test]
    fn the_preamble_comes_due_with_a_new_session_hour_or_text() {
        let marker = preamble_marker("revision:0", 7_200, "rules");
        assert_eq!(marker, preamble_marker("revision:0", 10_799, "rules"));
        assert_ne!(marker, preamble_marker("revision:0", 10_800, "rules"));
        assert_ne!(marker, preamble_marker("revision:1", 7_200, "rules"));
        assert_ne!(marker, preamble_marker("revision:0", 7_200, "new rules"));
    }

    #[test]
    fn repeats_enter_only_for_tuis_that_can_drop_the_first_submit() {
        let mut actor = Actor::new("peer1");
        actor.submit = ActorSubmit::Enter;

        actor.runtime = ActorRuntime::Codex;
        // On Windows, End first: see CODEX_SUBMIT.
        let first: &[u8] = if cfg!(windows) { b"\x1b[F\r" } else { b"\r" };
        assert_eq!(submit_sequence(&actor), &[first, b"\r".as_slice()]);

        actor.runtime = ActorRuntime::Copilot;
        assert_eq!(
            submit_sequence(&actor),
            &[b"\r".as_slice(), b"\r".as_slice()]
        );

        actor.runtime = ActorRuntime::Claude;
        assert_eq!(submit_sequence(&actor), &[b"\r".as_slice()]);

        actor.submit = ActorSubmit::Newline;
        assert_eq!(submit_sequence(&actor), &[b"\n".as_slice()]);

        actor.submit = ActorSubmit::None;
        assert!(submit_sequence(&actor).is_empty());
    }

    #[test]
    fn a_retried_mail_notice_is_withdrawn_once_its_mail_was_read() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("stale notice", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = serde_json::json!({"to":["peer1"],"text":"review","message_mode":"mail"})
            .as_object()
            .cloned()
            .expect("mail");
        cccc_core::ledger::append(&ledger_path, &mail).expect("Mail");
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.by = "system".into();
        notice.data = serde_json::json!({
            "kind":"mail_notice","target_actor_id":"peer1",
            "context":{"actor_id":"peer1","source_event_ids":[mail.id]}
        })
        .as_object()
        .cloned()
        .expect("notice");
        cccc_core::ledger::append(&ledger_path, &notice).expect("notice");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &notice.id, "pty", false)
            .expect("claim");
        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: notice.clone(),
            claimed: true,
            transport: "pty",
        };
        let state = || {
            crate::ops::runtime_delivery::latest_state(&home, &group.group_id, "peer1", &notice.id)
                .expect("state")
                .map(|(state, _)| state)
        };

        // The first attempt was deferred; the Mail is still unread, so it stays.
        let mut live = vec![job.clone()];
        withdraw_stale_mail_notices(&mut live, &home, &group, &actor, &HashSet::new());
        assert_eq!(live.len(), 1);
        assert_eq!(state().as_deref(), Some("claimed"));

        // The actor reads the Mail before the retry: the notice is withdrawn and
        // the retry finishes without starting or writing to the actor.
        cccc_core::inbox::consume_unread(&home, &group, "peer1", "peer1", 50).expect("read");
        let mut ordinary = notice.clone();
        ordinary.by = "user".into();
        assert!(!crate::ops::runtime_delivery::is_stale_mail_notice(
            &home, &group, &actor.id, &ordinary
        ));
        let mut batch = vec![job.clone()];
        assert_eq!(
            process_batch(&mut batch, &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Delivered
        );
        assert!(batch.is_empty(), "the withdrawn notice left the batch");
        assert_eq!(state().as_deref(), Some("withdrawn"));
        assert!(
            cccc_runtime::status(&group.group_id, "peer1").is_err(),
            "no runtime was started for a stale notice"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_withdrawn_notice_never_rejoins_a_batch_kept_for_retry() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("mixed batch", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let event = |kind: &str, by: &str, data: serde_json::Value| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = by.into();
            event.data = data.as_object().cloned().expect("data");
            cccc_core::ledger::append(&ledger_path, &event).expect("append");
            event
        };
        let mail = event(
            "chat.message",
            "user",
            serde_json::json!({"to":["peer1"],"text":"review","message_mode":"mail"}),
        );
        let notice = event(
            "system.notify",
            "system",
            serde_json::json!({"kind":"mail_notice","target_actor_id":"peer1",
                "context":{"source_event_ids":[mail.id]}}),
        );
        let send = event(
            "chat.message",
            "user",
            serde_json::json!({"to":["peer1"],"text":"work","message_mode":"send"}),
        );
        cccc_core::inbox::consume_unread(&home, &group, "peer1", "peer1", 50).expect("read");
        let job = |event: &Event| DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed: true,
            transport: "pty",
        };
        let mut batch = vec![job(&notice), job(&send)];

        withdraw_stale_mail_notices(&mut batch, &home, &group, &actor, &HashSet::new());
        assert_eq!(
            batch
                .iter()
                .map(|job| job.event.id.clone())
                .collect::<Vec<_>>(),
            vec![send.id.clone()],
            "only the Send stays for a retry"
        );

        // The next attempt cannot check Mail (the ledger is unreadable); the
        // withdrawn notice is simply no longer part of the batch.
        let readable = std::fs::metadata(&ledger_path)
            .expect("ledger")
            .permissions();
        std::fs::set_permissions(&ledger_path, std::fs::Permissions::from_mode(0o000))
            .expect("unreadable ledger");
        withdraw_stale_mail_notices(&mut batch, &home, &group, &actor, &HashSet::new());
        std::fs::set_permissions(&ledger_path, readable).expect("restore ledger");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].event.id, send.id);
    }

    #[test]
    fn an_attempted_stale_deepseek_notice_is_settled_instead_of_withdrawn() {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home"))
            .expect("resolve isolated home");
        let store = GroupStore::new(home.clone()).expect("open isolated group store");
        let mut group = store
            .create("attempted notice", "")
            .expect("create fixture group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Deepseek;
        group.actors.push(actor.clone());
        store.save(&group).expect("save fixture group");
        let ledger_path = store
            .ledger_path(&group.group_id)
            .expect("resolve group ledger");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = serde_json::json!({"to":["peer1"],"text":"review","message_mode":"mail"})
            .as_object()
            .expect("object result")
            .clone();
        cccc_core::ledger::append(&ledger_path, &mail).expect("append fixture event");
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.by = "system".into();
        notice.data = serde_json::json!({"kind":"mail_notice","target_actor_id":"peer1",
            "context":{"source_event_ids":[mail.id]}})
        .as_object()
        .expect("object result")
        .clone();
        cccc_core::ledger::append(&ledger_path, &notice).expect("append fixture event");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &notice.id, "deepseek", false)
            .expect("claim fixture delivery");
        cccc_core::inbox::consume_unread(&home, &group, &actor.id, &actor.id, 50)
            .expect("consume notice before retry");
        let mut jobs = vec![DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: notice.clone(),
            claimed: true,
            transport: "deepseek",
        }];
        let mut attempted = HashSet::from([notice.id.clone()]);
        let mut wakes = WakeBudget::default();
        assert_eq!(
            process_batch_tracked(
                &mut jobs,
                &mut String::new(),
                &AtomicBool::new(false),
                &mut attempted,
                &mut wakes
            ),
            BatchOutcome::Delivered
        );
        assert!(jobs.is_empty());
        assert!(attempted.is_empty());
        assert_eq!(
            wakes.spent, 0,
            "an unknown attempted notice must not wake a new generation"
        );
        let states = cccc_core::ledger::read_all(&ledger_path)
            .expect("read resulting ledger")
            .into_iter()
            .filter(|event| {
                event.kind == "runtime.delivery"
                    && event
                        .data
                        .get("source_event_id")
                        .and_then(serde_json::Value::as_str)
                        == Some(notice.id.as_str())
            })
            .map(|event| {
                event.data["state"]
                    .as_str()
                    .expect("string result")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(states, ["claimed", "ambiguous"]);
    }

    #[test]
    fn withheld_notices_are_withdrawn_instead_of_retried() {
        use crate::ops::local_headless::BatchSubmission;
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("withheld delivery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let notice = |kind: &str| {
            let mut event = Event::new("system.notify", &group.group_id);
            event.data = serde_json::json!({"kind":kind,"target_actor_id":"peer1"})
                .as_object()
                .cloned()
                .expect("notice");
            DeliveryJob {
                home: home.clone(),
                group: group.clone(),
                actor: actor.clone(),
                event,
                claimed: true,
                transport: "pty",
            }
        };
        let state = |job: &DeliveryJob| {
            crate::ops::runtime_delivery::latest_state(
                &home,
                &group.group_id,
                "peer1",
                &job.event.id,
            )
            .expect("state")
            .map(|(state, _)| state)
        };

        let mut held = notice("mail_notice");
        assert_eq!(
            settle_managed_batch(std::slice::from_mut(&mut held), BatchSubmission::Withheld),
            BatchOutcome::Delivered,
            "a withheld notice leaves the retry lane"
        );
        assert_eq!(state(&held).as_deref(), Some("withdrawn"));

        let mut deferred = notice("mail_notice");
        assert_eq!(
            settle_managed_batch(
                std::slice::from_mut(&mut deferred),
                BatchSubmission::Deferred
            ),
            BatchOutcome::Retry,
            "Deferred still retries"
        );
        assert_eq!(state(&deferred), None);
    }

    #[test]
    fn disabled_actor_batch_does_not_start_or_change_its_lifecycle() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("disabled delivery", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.enabled = false;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({"to":["peer1"],"text":"do not wake"})
            .as_object()
            .cloned()
            .expect("event data");
        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event,
            claimed: true,
            transport: "pty",
        };

        assert_eq!(
            process_batch(&mut vec![job], &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Retry
        );
        let saved = store.load(&group.group_id).expect("reload group");
        assert!(!saved.actors[0].enabled);
        assert!(cccc_runtime::status(&group.group_id, &actor.id).is_err());
    }

    #[test]
    fn work_claimed_for_a_gone_terminal_moves_to_the_saved_push_owner() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("saved push", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Deepseek;
        actor.command = vec!["sh".into(), "-c".into(), "exit 1".into()];
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({"to":["peer1"],"text":"left","message_mode":"send"})
            .as_object()
            .cloned()
            .expect("event data");
        cccc_core::ledger::append(&ledger_path, &event).expect("event");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &event.id, "pty", false)
            .expect("claim");
        let mut jobs = vec![DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed: true,
            transport: "pty",
        }];

        assert_eq!(
            process_batch_tracked(
                &mut jobs,
                &mut String::new(),
                &AtomicBool::new(false),
                &mut HashSet::new(),
                &mut WakeBudget::default(),
            ),
            BatchOutcome::Delivered
        );

        // The old claim is settled on its channel, and only then does the owner
        // that takes the work claim it on its own.
        assert!(jobs.is_empty());
        let settled = cccc_core::ledger::read_all(&ledger_path)
            .expect("ledger")
            .into_iter()
            .filter(|record| {
                record.kind == "runtime.delivery" && record.data["source_event_id"] == event.id
            })
            .map(|record| {
                (
                    record.data["state"].as_str().expect("state").to_owned(),
                    record.data["transport"]
                        .as_str()
                        .expect("transport")
                        .to_owned(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(settled[0], ("claimed".to_owned(), "pty".to_owned()));
        assert_eq!(settled[1], ("failed".to_owned(), "pty".to_owned()));
        assert_eq!(
            settled[2],
            ("claimed".to_owned(), "managed_session".to_owned())
        );
        super::super::actor_delivery::shutdown_actor(&group.group_id, &actor.id);
    }

    #[test]
    fn work_left_by_a_terminal_returns_to_a_saved_pull_on_its_own_channel() {
        work_left_for_pull("pty", true);
    }

    #[test]
    fn a_managed_handoff_only_returns_work_known_never_submitted() {
        work_left_for_pull("managed_session", true);
    }

    #[test]
    fn a_late_terminal_worker_cannot_block_completion_of_a_pulled_turn() {
        work_left_for_pull("pty", false);
    }

    #[test]
    fn a_late_managed_worker_cannot_block_completion_of_a_pulled_turn() {
        work_left_for_pull("managed_session", false);
    }

    fn work_left_for_pull(transport: &'static str, complete_first: bool) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("saved pull", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::WebModel;
        actor.runner = cccc_contracts::RunnerKind::Headless;
        group.running = true;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger path");
        let job = |text: &str| {
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = "user".into();
            event.data = serde_json::json!({"to":["peer1"],"text":text,"message_mode":"send"})
                .as_object()
                .cloned()
                .expect("event data");
            cccc_core::ledger::append(&ledger_path, &event).expect("event");
            crate::ops::runtime_delivery::claim(&home, &group, &actor, &event.id, transport, false)
                .expect("claim");
            DeliveryJob {
                home: home.clone(),
                group: group.clone(),
                actor: actor.clone(),
                event,
                claimed: true,
                transport,
            }
        };
        let request = |op: &str, extra: serde_json::Value| {
            let mut args = serde_json::json!({
                "group_id": group.group_id, "actor_id": actor.id, "by": actor.id,
            });
            args.as_object_mut()
                .expect("args")
                .extend(extra.as_object().expect("fields").clone());
            let response = crate::handle_request(
                &home,
                &cccc_contracts::DaemonRequest {
                    v: 1,
                    op: op.into(),
                    args: args.as_object().expect("args").clone(),
                },
            );
            assert!(response.ok, "{response:?}");
            response.result
        };
        let pull = || {
            request(
                "runtime_wait_next_turn",
                serde_json::json!({"transport":"web_model_pull"}),
            )
        };

        // The controller can prove non-submission while the worker still
        // holds the job for retry. Wake it either side of turn completion.
        let deferred_job = || {
            let late = job("deferred before input");
            crate::ops::runtime_delivery::append_state(
                &home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &late.event.id,
                transport,
                crate::ops::runtime_delivery::DeliveryOutcome::Unsubmitted("waiting for input"),
            )
            .expect("deferred");
            late
        };
        let late = deferred_job();
        let taken = pull();
        assert_eq!(taken["status"], "work_available");
        assert_eq!(
            taken["turn"]["event_ids"],
            serde_json::json!([late.event.id])
        );
        let complete = || {
            request(
                "runtime_complete_turn",
                serde_json::json!({
                    "turn_id": taken["turn"]["turn_id"], "event_ids": taken["turn"]["event_ids"],
                }),
            )
        };
        if complete_first {
            complete();
        }
        let mut deferred = vec![late.clone()];
        assert_eq!(
            process_batch(&mut deferred, &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Delivered
        );
        assert!(deferred.is_empty());
        if !complete_first {
            complete();
        }
        let next = pull();
        assert_eq!(
            next["status"],
            "idle",
            "same event offered twice: {}",
            next["turn"]["event_ids"] == taken["turn"]["event_ids"]
        );

        if !complete_first && transport == "managed_session" {
            // A browser claims before it submits. The old job must not
            // replace even that intermediate receipt on another channel.
            let staged = job("waiting for viewer");
            let mut held = vec![staged.clone()];
            assert_eq!(
                settle_managed_batch(
                    &mut held,
                    crate::ops::local_headless::BatchSubmission::ViewerHeld
                ),
                BatchOutcome::Retry
            );
            assert!(!held[0].claimed);
            let browser = request(
                "runtime_wait_next_turn",
                serde_json::json!({"transport":"web_model_browser"}),
            );
            assert_eq!(
                browser["turn"]["event_ids"],
                serde_json::json!([staged.event.id])
            );
            let mut stale = vec![staged.clone()];
            assert!(refresh_claims(&mut stale, &group, &actor, true));
            assert!(
                stale.is_empty(),
                "a browser claim is not the worker's claim"
            );
            assert_eq!(
                process_batch(&mut held, &mut String::new(), &AtomicBool::new(false)),
                BatchOutcome::Delivered
            );
            assert_eq!(
                crate::ops::runtime_delivery::latest_state(
                    &home,
                    &group.group_id,
                    &actor.id,
                    &staged.event.id
                )
                .expect("browser claim"),
                Some(("claimed".into(), "web_model_browser".into()))
            );
            return;
        }

        // If no pull beat the worker, the existing retryable failure
        // already puts the source back in the queue. Do not append another.
        let unclaimed = deferred_job();
        let mut queued = vec![unclaimed.clone()];
        assert_eq!(
            process_batch(&mut queued, &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Delivered
        );
        assert!(queued.is_empty());
        let never_written = job("never written");
        let maybe_written = job("maybe written");
        let mut attempted = HashSet::from([maybe_written.event.id.clone()]);
        let mut jobs = vec![never_written.clone(), maybe_written.clone()];

        assert_eq!(
            process_batch_tracked(
                &mut jobs,
                &mut String::new(),
                &AtomicBool::new(false),
                &mut attempted,
                &mut WakeBudget::default(),
            ),
            BatchOutcome::Delivered
        );

        assert!(jobs.is_empty());
        let settled = |job: &DeliveryJob| {
            crate::ops::runtime_delivery::latest_state(
                &home,
                &group.group_id,
                &actor.id,
                &job.event.id,
            )
            .expect("delivery state")
            .expect("settled")
        };
        assert_eq!(
            settled(&never_written),
            ("failed".to_owned(), transport.to_owned())
        );
        assert_eq!(
            settled(&maybe_written),
            ("ambiguous".to_owned(), transport.to_owned())
        );
        // Only what was never written is offered to the next pull.
        let pending = crate::ops::runtime_delivery::pending_sources(&home, &group, &actor, 10)
            .expect("pending work");
        assert_eq!(
            pending.iter().map(|event| &event.id).collect::<Vec<_>>(),
            [&unclaimed.event.id, &never_written.event.id]
        );

        let first = pull();
        assert_eq!(first["status"], "work_available");
        assert_eq!(
            first["turn"]["event_ids"],
            serde_json::json!([unclaimed.event.id, never_written.event.id])
        );
        assert_eq!(pull()["status"], "turn_in_progress");
        let ledger = cccc_core::ledger::read_all(&ledger_path).expect("receipts");
        let history = |job: &DeliveryJob| {
            ledger
                .iter()
                .filter(|event| {
                    event.kind == "runtime.delivery"
                        && event.data["source_event_id"] == job.event.id
                })
                .map(|event| {
                    (
                        event.data["transport"]
                            .as_str()
                            .expect("delivery transport"),
                        event.data["state"].as_str().expect("delivery state"),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(history(&late), history(&never_written));
        assert_eq!(history(&unclaimed), history(&never_written));
        assert_eq!(
            history(&never_written),
            [
                (transport, "claimed"),
                (transport, "failed"),
                ("web_model_pull", "claimed"),
                ("web_model_pull", "accepted")
            ]
        );
        assert_eq!(
            history(&maybe_written),
            [(transport, "claimed"), (transport, "ambiguous")]
        );
    }

    #[test]
    fn scopeless_group_delivery_is_terminal_not_deferred() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        // No active scope and no actor default_scope_key: runtime can never
        // start, matching actor_new_session's missing_project_root.
        let mut group = store.create("scopeless delivery", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({"to":["peer1"],"text":"work"})
            .as_object()
            .cloned()
            .expect("event data");
        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor,
            event,
            claimed: true,
            transport: "managed_session",
        };

        match process_batch(&mut vec![job], &mut String::new(), &AtomicBool::new(false)) {
            BatchOutcome::Terminal(reason) => {
                assert!(
                    reason.text.contains("project root") || reason.text.contains("scope"),
                    "terminal reason should name the missing scope: {}",
                    reason.text
                );
                assert_eq!(reason.code.as_deref(), Some("missing_project_root"));
            }
            other => panic!("expected Terminal, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn early_mail_notice_is_withheld_when_antigravity_pty_becomes_working() {
        use ::cccc_runtime::{ActorLaunch, HistoryConfig, LaunchSpec};
        use cccc_contracts::RunnerKind;

        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("agy held notice", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Antigravity;
        actor.runner = RunnerKind::Pty;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");

        let status = ::cccc_runtime::start_actor_with_history(
            LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec!["/bin/sh".into(), "-c".into(), "exec sleep 30".into()],
                cwd: temp.path().to_path_buf(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            HistoryConfig {
                path: temp.path().join("terminal.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            ActorLaunch {
                runtime: ActorRuntime::Antigravity,
                submit: actor.submit,
            },
        )
        .expect("start pty");
        struct StopPty(String, String);
        impl Drop for StopPty {
            fn drop(&mut self) {
                let _ = ::cccc_runtime::stop(&self.0, &self.1);
            }
        }
        let _stop = StopPty(group.group_id.clone(), actor.id.clone());

        let launch_id = "agy-working-launch";
        let state_file = cccc_core::antigravity_hook::state_file_path(
            &home,
            &group.group_id,
            &actor.id,
            launch_id,
        );
        cccc_core::antigravity_hook::record_launch(
            &home,
            &group.group_id,
            &actor.id,
            launch_id,
            status.pid,
            &status.started_at,
        )
        .expect("record launch");
        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            &group.group_id,
            &actor.id,
            &serde_json::json!({"hookEventName":"PreInvocation","conversationId":"c1"}),
        )
        .expect("mark working");

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = serde_json::json!({"to":["peer1"],"text":"review","message_mode":"mail"})
            .as_object()
            .cloned()
            .expect("mail");
        cccc_core::ledger::append(&ledger_path, &mail).expect("append mail");

        let deliver_by = (chrono::Utc::now() + chrono::Duration::minutes(30)).to_rfc3339();
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.by = "system".into();
        notice.data = serde_json::json!({
            "kind":"mail_notice","target_actor_id":"peer1","title":"Mail waiting",
            "message":"Unread Mail is waiting in your Inbox.",
            "context":{"actor_id":"peer1","source_event_ids":[mail.id],"deliver_by":deliver_by}
        })
        .as_object()
        .cloned()
        .expect("notice");
        cccc_core::ledger::append(&ledger_path, &notice).expect("append notice");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &notice.id, "pty", false)
            .expect("claim notice");

        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: notice.clone(),
            claimed: true,
            transport: "pty",
        };
        let mut jobs = vec![job];
        assert_eq!(
            process_batch(&mut jobs, &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Delivered
        );
        let state = crate::ops::runtime_delivery::latest_state(
            &home,
            &group.group_id,
            &actor.id,
            &notice.id,
        )
        .expect("delivery state")
        .map(|(state, _)| state);
        assert_eq!(state.as_deref(), Some("withdrawn"));
    }

    /// An Antigravity HOME whose first-run onboarding is complete, as its launch environment.
    #[cfg(unix)]
    fn finished_antigravity_home(
        root: &std::path::Path,
    ) -> std::collections::BTreeMap<String, String> {
        let home = root.join("agy-home");
        let cache = home.join(".gemini").join("antigravity-cli").join("cache");
        std::fs::create_dir_all(&cache).expect("onboarding cache");
        std::fs::write(
            cache.join("onboarding.json"),
            r#"{"onboardingComplete":true}"#,
        )
        .expect("finished onboarding");
        [("HOME".to_owned(), home.to_string_lossy().into_owned())].into()
    }

    #[cfg(unix)]
    #[test]
    fn early_mail_notice_is_withheld_when_antigravity_pty_flips_working_during_startup_settle() {
        use ::cccc_runtime::{ActorLaunch, HistoryConfig, LaunchSpec};
        use cccc_contracts::RunnerKind;

        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("agy settle flip", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Antigravity;
        actor.runner = RunnerKind::Pty;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");

        let received = temp.path().join("received");
        // Enable bracketed paste immediately so wait_for_input_mode returns quickly,
        // then sit in the 1.5s ANTIGRAVITY_STARTUP_SETTLE window.
        let status = ::cccc_runtime::start_actor_with_history(
            LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        "stty raw -echo; printf '\\033[?2004hAntigravity CLI 1.5.16\\r\\n──────────\\r\\n>\\r\\n──────────\\r\\n? for shortcuts\\r\\n'; exec cat > {}",
                        received.display()
                    ),
                ],
                cwd: temp.path().to_path_buf(),
                // The member's own HOME has finished Antigravity's first run, so the
                // startup gate opens whatever the machine running the test holds.
                env: finished_antigravity_home(temp.path()),
                cols: 80,
                rows: 24,
            },
            HistoryConfig {
                path: temp.path().join("terminal.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            ActorLaunch {
                runtime: ActorRuntime::Antigravity,
                submit: actor.submit,
            },
        )
        .expect("start pty");
        struct StopPty(String, String);
        impl Drop for StopPty {
            fn drop(&mut self) {
                let _ = ::cccc_runtime::stop(&self.0, &self.1);
            }
        }
        let _stop = StopPty(group.group_id.clone(), actor.id.clone());
        let gate_deadline = std::time::Instant::now() + Duration::from_secs(5);
        while ::cccc_runtime::status(&group.group_id, &actor.id)
            .expect("pty status")
            .startup_input_pending
        {
            assert!(
                std::time::Instant::now() < gate_deadline,
                "bordered Antigravity input did not release the startup gate"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let launch_id = "agy-settle-launch";
        let state_file = cccc_core::antigravity_hook::state_file_path(
            &home,
            &group.group_id,
            &actor.id,
            launch_id,
        );
        cccc_core::antigravity_hook::record_launch(
            &home,
            &group.group_id,
            &actor.id,
            launch_id,
            status.pid,
            &status.started_at,
        )
        .expect("record launch");
        // Start idle so the pre-wait check passes and enters the 1.5s settle wait.
        cccc_core::antigravity_hook::apply_hook_payload(
            &state_file,
            launch_id,
            &group.group_id,
            &actor.id,
            &serde_json::json!({"hookEventName":"SessionStart","conversationId":"c1"}),
        )
        .expect("mark idle");

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut mail = Event::new("chat.message", &group.group_id);
        mail.by = "user".into();
        mail.data = serde_json::json!({"to":["peer1"],"text":"review","message_mode":"mail"})
            .as_object()
            .cloned()
            .expect("mail");
        cccc_core::ledger::append(&ledger_path, &mail).expect("append mail");

        let deliver_by = (chrono::Utc::now() + chrono::Duration::minutes(30)).to_rfc3339();
        let mut notice = Event::new("system.notify", &group.group_id);
        notice.by = "system".into();
        notice.data = serde_json::json!({
            "kind":"mail_notice","target_actor_id":"peer1","title":"Mail waiting",
            "message":"Unread Mail is waiting in your Inbox.",
            "context":{"actor_id":"peer1","source_event_ids":[mail.id],"deliver_by":deliver_by}
        })
        .as_object()
        .cloned()
        .expect("notice");
        cccc_core::ledger::append(&ledger_path, &notice).expect("append notice");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &notice.id, "pty", false)
            .expect("claim notice");

        let flip_file = state_file.clone();
        let flip_group = group.group_id.clone();
        let flip_actor = actor.id.clone();
        let flipper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            cccc_core::antigravity_hook::apply_hook_payload(
                &flip_file,
                launch_id,
                &flip_group,
                &flip_actor,
                &serde_json::json!({"hookEventName":"PreInvocation","conversationId":"c1"}),
            )
            .expect("flip working during settle");
        });

        let job = DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: notice.clone(),
            claimed: true,
            transport: "pty",
        };
        let mut jobs = vec![job];
        assert_eq!(
            process_batch(&mut jobs, &mut String::new(), &AtomicBool::new(false)),
            BatchOutcome::Delivered
        );
        flipper.join().expect("flipper joined");

        let state = crate::ops::runtime_delivery::latest_state(
            &home,
            &group.group_id,
            &actor.id,
            &notice.id,
        )
        .expect("delivery state")
        .map(|(state, _)| state);
        assert_eq!(state.as_deref(), Some("withdrawn"));
        assert!(
            std::fs::read(&received).unwrap_or_default().is_empty(),
            "withheld early notice must not write anything to the PTY"
        );
    }

    #[cfg(unix)]
    #[test]
    fn owned_pty_batch_refuses_to_write_into_a_replaced_session_generation() {
        if !crate::session_owner::platform_supported() {
            return;
        }
        use ::cccc_runtime::{ActorLaunch, HistoryConfig, LaunchSpec};
        use cccc_contracts::RunnerKind;

        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let _home_lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("home lock")
            .expect("isolated home lock");
        crate::session_owner::initialize(&home).expect("init session owner");
        struct OwnerCleanup(cccc_core::HomeLayout);
        impl Drop for OwnerCleanup {
            fn drop(&mut self) {
                let _ = crate::session_owner::finish(
                    &self.0,
                    crate::session_owner::ShutdownMode::Stop,
                    "stale-pty-test-cleanup".into(),
                );
            }
        }
        let _owner_cleanup = OwnerCleanup(home.clone());

        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("stale pty delivery", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Custom;
        actor.runner = RunnerKind::Pty;
        actor.submit = ActorSubmit::Newline;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");

        let launch_pty = |name: &str| {
            let output = temp.path().join(name);
            let ready = temp.path().join(format!("{name}.ready"));
            let status = crate::session_owner::launch_pty(
                &home,
                &group,
                &actor,
                LaunchSpec {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    runner: RunnerKind::Pty,
                    command: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        format!(
                            "stty raw -echo; touch {}; exec cat > {}",
                            ready.display(),
                            output.display()
                        ),
                    ],
                    cwd: temp.path().to_path_buf(),
                    env: Default::default(),
                    cols: 80,
                    rows: 24,
                },
                HistoryConfig {
                    path: temp.path().join(format!("{name}.pty")),
                    max_bytes: 65536,
                    hot_bytes: 8192,
                    persist: false,
                },
                ActorLaunch {
                    runtime: ActorRuntime::Custom,
                    submit: actor.submit,
                },
            )
            .expect("launch pty");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "PTY fixture {name} did not become ready"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            (status, output)
        };

        // Start generation 1 (the session the delivery is addressed to),
        // then replace it with generation 2 before submitting the batch.
        let (first_status, _first_output) = launch_pty("gen1");
        crate::session_owner::stop_actor(&group.group_id, &actor.id)
            .expect("stop first generation");
        let (second_status, second_output) = launch_pty("gen2");
        assert_ne!(first_status.started_at, second_status.started_at);
        assert_ne!(first_status.pid, second_status.pid);

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({
            "to": ["peer1"],
            "text": "stale-generation-payload",
            "message_mode": "send",
        })
        .as_object()
        .cloned()
        .expect("event data");
        cccc_core::ledger::append(&ledger_path, &event).expect("append event");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &event.id, "pty", false)
            .expect("claim delivery");

        let jobs = vec![DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed: true,
            transport: "pty",
        }];
        let mut attempted = HashSet::new();
        let outcome = process_owned_pty_batch(
            &jobs,
            &home,
            &group,
            &actor,
            &first_status,
            &AtomicBool::new(false),
            &mut attempted,
            None,
        );

        assert_eq!(outcome, BatchOutcome::Retry);
        assert!(attempted.is_empty());
        assert!(
            std::fs::read_to_string(&second_output)
                .unwrap_or_default()
                .is_empty(),
            "stale delivery must not write into the replacement PTY generation"
        );

        // Control: addressing the current generation still delivers cleanly.
        let control_outcome = process_owned_pty_batch(
            &jobs,
            &home,
            &group,
            &actor,
            &second_status,
            &AtomicBool::new(false),
            &mut attempted,
            None,
        );
        assert_eq!(control_outcome, BatchOutcome::Delivered);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let received = std::fs::read_to_string(&second_output).unwrap_or_default();
            if received.contains("stale-generation-payload") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "current generation did not receive the control delivery"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn owned_pty_delivery_succeeds_for_owner_without_source_id() {
        if !crate::session_owner::platform_supported() {
            return;
        }
        use ::cccc_runtime::{ActorLaunch, HistoryConfig, LaunchSpec};
        use cccc_contracts::RunnerKind;

        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let _home_lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("home lock")
            .expect("isolated home lock");
        crate::session_owner::initialize(&home).expect("init session owner");
        struct OwnerCleanup(cccc_core::HomeLayout);
        impl Drop for OwnerCleanup {
            fn drop(&mut self) {
                let _ = crate::session_owner::finish(
                    &self.0,
                    crate::session_owner::ShutdownMode::Stop,
                    "untargeted-pty-test-cleanup".into(),
                );
            }
        }
        let _owner_cleanup = OwnerCleanup(home.clone());

        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("owner without source id", "").expect("group");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Custom;
        actor.runner = RunnerKind::Pty;
        actor.submit = ActorSubmit::Newline;
        group.actors.push(actor.clone());
        store.save(&group).expect("save group");

        let output = temp.path().join("live");
        let ready = temp.path().join("live.ready");
        let status = crate::session_owner::launch_pty(
            &home,
            &group,
            &actor,
            LaunchSpec {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                runner: RunnerKind::Pty,
                command: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        "stty raw -echo; touch {}; exec cat > {}",
                        ready.display(),
                        output.display()
                    ),
                ],
                cwd: temp.path().to_path_buf(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            HistoryConfig {
                path: temp.path().join("live.pty"),
                max_bytes: 65536,
                hot_bytes: 8192,
                persist: false,
            },
            ActorLaunch {
                runtime: ActorRuntime::Custom,
                submit: actor.submit,
            },
        )
        .expect("launch pty");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !ready.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "PTY fixture did not become ready"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            crate::session_owner::running_target(&home, &group.group_id, &actor)
                .expect("running target")
                .is_none(),
            "owner without source_id uses untargeted observation"
        );

        // A change between Start and the very first message must be visible.
        crate::ops::team_rules::changed(&home, &group.group_id);
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.data = serde_json::json!({
            "to": ["peer1"],
            "text": "untargeted-owner-payload",
            "message_mode": "send",
        })
        .as_object()
        .cloned()
        .expect("event data");
        cccc_core::ledger::append(&ledger_path, &event).expect("append event");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, &event.id, "pty", false)
            .expect("claim delivery");

        let jobs = vec![DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed: true,
            transport: "pty",
        }];
        let mut attempted = HashSet::new();
        let outcome = process_owned_pty_batch(
            &jobs,
            &home,
            &group,
            &actor,
            &status,
            &AtomicBool::new(false),
            &mut attempted,
            None,
        );
        assert_eq!(outcome, BatchOutcome::Delivered);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let received = std::fs::read_to_string(&output).unwrap_or_default();
            if received.contains("untargeted-owner-payload")
                && received.contains(&crate::ops::team_rules::delivery_line(&group.group_id))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "owner without source_id did not deliver to live PTY"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
