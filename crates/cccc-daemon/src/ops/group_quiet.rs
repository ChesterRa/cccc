//! Read-only quietness check for a Group.
//!
//! Reports whether any tracked work is currently active, queued, claimed,
//! unread, or indeterminate for a single Group without mutating state. Any
//! source that cannot be determined is reported explicitly as unknown and
//! forces `quiet: false`.

use std::collections::BTreeMap;

use cccc_contracts::{Actor, DaemonRequest};
use cccc_core::{GroupDoc, HomeLayout, actors, inbox, permissions};
use serde_json::{Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, string_arg};

const UNREAD_SCAN_LIMIT: usize = 1000;

const UNRESOLVED_WEB_MODEL_STATUSES: &[&str] = &[
    "submitting",
    "deferred",
    "pending_new_chat_bind",
    "legacy_recovery_submitting",
    "submission_ambiguous",
    "submission_ambiguous_completion_pending",
    "completion_ambiguous",
    "ambiguous",
    "completion_conflict",
    "legacy_submission_unverified",
    "draft_blocked",
    "blocked",
    "failed",
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActorTurnReport {
    actor_id: String,
    state: String,
    reason: String,
    active_task_id: Option<String>,
    outcome: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TurnsReport {
    known: bool,
    in_flight_count: usize,
    indeterminate_count: usize,
    actors: Vec<ActorTurnReport>,
}

impl TurnsReport {
    fn is_quiet(&self) -> bool {
        self.known && self.in_flight_count == 0 && self.indeterminate_count == 0
    }

    fn to_json(&self) -> Value {
        let actors = self
            .actors
            .iter()
            .map(|actor| {
                json!({
                    "actor_id": actor.actor_id,
                    "state": actor.state,
                    "reason": actor.reason,
                    "active_task_id": actor.active_task_id,
                    "status": actor.outcome,
                })
            })
            .collect::<Vec<_>>();
        json!({
            "known": self.known,
            "in_flight_count": self.in_flight_count,
            "indeterminate_count": self.indeterminate_count,
            "actors": actors,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeliveriesReport {
    known: bool,
    reason: Option<String>,
    in_flight: usize,
    queued_completions: usize,
    queued_sender_notices: usize,
    pending_refills: usize,
    group_catchup_pending: bool,
    gap_pending: bool,
    session_recovery_pending: bool,
    unsettled_claims: Option<usize>,
}

impl DeliveriesReport {
    fn pending_total(&self) -> usize {
        self.in_flight
            + self.queued_completions
            + self.queued_sender_notices
            + self.pending_refills
            + usize::from(self.group_catchup_pending)
            + usize::from(self.gap_pending)
            + usize::from(self.session_recovery_pending)
            + self.unsettled_claims.unwrap_or(0)
    }

    fn is_quiet(&self) -> bool {
        self.known && self.pending_total() == 0
    }

    fn to_json(&self) -> Value {
        json!({
            "known": self.known,
            "reason": self.reason,
            "in_flight": self.in_flight,
            "queued_completions": self.queued_completions,
            "queued_sender_notices": self.queued_sender_notices,
            "pending_refills": self.pending_refills,
            "group_catchup_pending": self.group_catchup_pending,
            "gap_pending": self.gap_pending,
            "session_recovery_pending": self.session_recovery_pending,
            "unsettled_claims": self.unsettled_claims,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnreadReport {
    known: bool,
    reason: Option<String>,
    total: Option<usize>,
    truncated: bool,
    per_actor: BTreeMap<String, usize>,
}

impl UnreadReport {
    fn is_quiet(&self) -> bool {
        self.known && !self.truncated && self.total == Some(0)
    }

    fn to_json(&self) -> Value {
        json!({
            "known": self.known,
            "reason": self.reason,
            "total": self.total,
            "truncated": self.truncated,
            "per_actor": self.per_actor,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AutomationReport {
    known: bool,
    running: Option<bool>,
    reason: Option<String>,
}

impl AutomationReport {
    fn is_quiet(&self) -> bool {
        self.known && self.running == Some(false)
    }

    fn to_json(&self) -> Value {
        json!({
            "known": self.known,
            "running": self.running,
            "reason": self.reason,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VoiceSecretaryReport {
    known: bool,
    status: String,
    reason: Option<String>,
    busy: bool,
    pending: bool,
    deferred_sources: u64,
    held_sources: u64,
    invalid_sources: u64,
    unprocessed_document_sources: u64,
}

impl VoiceSecretaryReport {
    fn is_quiet(&self) -> bool {
        self.known
            && !self.busy
            && !self.pending
            && self.deferred_sources == 0
            && self.held_sources == 0
            && self.invalid_sources == 0
            && self.unprocessed_document_sources == 0
    }

    fn to_json(&self) -> Value {
        json!({
            "known": self.known,
            "status": self.status,
            "reason": self.reason,
            "busy": self.busy,
            "pending": self.pending,
            "deferred_sources": self.deferred_sources,
            "held_sources": self.held_sources,
            "invalid_sources": self.invalid_sources,
            "unprocessed_document_sources": self.unprocessed_document_sources,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WebModelReport {
    known: bool,
    reason: Option<String>,
    unresolved_count: usize,
    actors: Vec<Value>,
}

impl WebModelReport {
    fn is_quiet(&self) -> bool {
        self.known && self.unresolved_count == 0
    }

    fn to_json(&self) -> Value {
        json!({
            "known": self.known,
            "reason": self.reason,
            "unresolved_count": self.unresolved_count,
            "actors": self.actors,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct QuietReport {
    turns: TurnsReport,
    deliveries: DeliveriesReport,
    unread: UnreadReport,
    automation: AutomationReport,
    voice_secretary: VoiceSecretaryReport,
    web_model_connectors: WebModelReport,
}

impl QuietReport {
    fn unknown_sources(&self) -> Vec<&'static str> {
        let mut unknown = Vec::new();
        if !self.turns.known {
            unknown.push("turns_in_flight");
        }
        if !self.deliveries.known {
            unknown.push("deliveries_pending");
        }
        if !self.unread.known || self.unread.truncated {
            unknown.push("unread_messages");
        }
        if !self.automation.known {
            unknown.push("automation_running");
        }
        if !self.voice_secretary.known {
            unknown.push("voice_secretary");
        }
        if !self.web_model_connectors.known {
            unknown.push("web_model_connectors");
        }
        unknown
    }

    /// Sources that were read and report work in progress.
    fn busy_sources(&self) -> Vec<&'static str> {
        let mut busy = Vec::new();
        if self.turns.known && !self.turns.is_quiet() {
            busy.push("turns_in_flight");
        }
        if self.deliveries.known && !self.deliveries.is_quiet() {
            busy.push("deliveries_pending");
        }
        if self.unread.known && !self.unread.truncated && !self.unread.is_quiet() {
            busy.push("unread_messages");
        }
        if self.automation.known && !self.automation.is_quiet() {
            busy.push("automation_running");
        }
        if self.voice_secretary.known && !self.voice_secretary.is_quiet() {
            busy.push("voice_secretary");
        }
        if self.web_model_connectors.known && !self.web_model_connectors.is_quiet() {
            busy.push("web_model_connectors");
        }
        busy
    }

    fn is_quiet(&self) -> bool {
        self.turns.is_quiet()
            && self.deliveries.is_quiet()
            && self.unread.is_quiet()
            && self.automation.is_quiet()
            && self.voice_secretary.is_quiet()
            && self.web_model_connectors.is_quiet()
    }

    fn to_json(&self, group: &GroupDoc) -> Value {
        let unknown_sources = self.unknown_sources();
        let quiet = self.is_quiet();
        json!({
            "group_id": group.group_id,
            "state": group.state,
            "running": group.running,
            "quiet": quiet,
            "busy_sources": self.busy_sources(),
            "unknown_sources": unknown_sources,
            "sources": {
                "turns_in_flight": self.turns.to_json(),
                "deliveries_pending": self.deliveries.to_json(),
                "unread_messages": self.unread.to_json(),
                "automation_running": self.automation.to_json(),
                "voice_secretary": self.voice_secretary.to_json(),
                "web_model_connectors": self.web_model_connectors.to_json(),
            },
        })
    }
}

pub(super) fn quiet(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let group = super::context::load_group(home, &group_id)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    permissions::require_group(&group, &by).map_err(OpError::invalid)?;

    let report = crate::session_owner::read_scope(|| collect(home, &group));
    object(report.to_json(&group))
}

fn collect(home: &HomeLayout, group: &GroupDoc) -> QuietReport {
    QuietReport {
        turns: collect_turns(home, group),
        deliveries: collect_deliveries(home, group),
        unread: collect_unread(home, group),
        automation: collect_automation(&group.group_id),
        voice_secretary: collect_voice_secretary(home, &group.group_id),
        web_model_connectors: collect_web_model_connectors(home, group),
    }
}

fn classify_actor_turn(
    actor_id: &str,
    enabled: bool,
    available: bool,
    running: bool,
    working_state: &str,
    working_reason: &str,
    active_task_id: Option<String>,
) -> ActorTurnReport {
    if !available {
        return ActorTurnReport {
            actor_id: actor_id.to_owned(),
            state: "unknown".to_owned(),
            reason: if working_reason.is_empty() {
                "runtime_owner_unavailable".to_owned()
            } else {
                working_reason.to_owned()
            },
            active_task_id,
            outcome: "indeterminate",
        };
    }
    if !enabled && !running {
        return ActorTurnReport {
            actor_id: actor_id.to_owned(),
            state: "stopped".to_owned(),
            reason: "actor_disabled".to_owned(),
            active_task_id,
            outcome: "quiet",
        };
    }
    let outcome = match working_state {
        "working" => "busy",
        "idle" => "quiet",
        "stopped" if !running => "quiet",
        _ => "indeterminate",
    };
    ActorTurnReport {
        actor_id: actor_id.to_owned(),
        state: working_state.to_owned(),
        reason: working_reason.to_owned(),
        active_task_id,
        outcome,
    }
}

fn collect_turns(home: &HomeLayout, group: &GroupDoc) -> TurnsReport {
    let mut actors_out = Vec::new();
    let mut in_flight_count = 0;
    let mut indeterminate_count = 0;

    for actor in actors::visible(group) {
        let status = super::actor_runtime_status::resolve(home, group, actor);
        let fields = super::working_state::runtime_actor_fields(home, actor, group, status.running);
        let working_state = fields
            .get("effective_working_state")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let working_reason = fields
            .get("effective_working_reason")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let active_task_id = fields
            .get("effective_active_task_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let report = classify_actor_turn(
            &actor.id,
            actor.enabled,
            status.available,
            status.running,
            working_state,
            working_reason,
            active_task_id,
        );
        match report.outcome {
            "busy" => in_flight_count += 1,
            "indeterminate" => indeterminate_count += 1,
            _ => {}
        }
        actors_out.push(report);
    }

    TurnsReport {
        known: indeterminate_count == 0,
        in_flight_count,
        indeterminate_count,
        actors: actors_out,
    }
}

fn collect_deliveries(home: &HomeLayout, group: &GroupDoc) -> DeliveriesReport {
    let memory = super::actor_delivery::pending_snapshot(&group.group_id);
    let claims = super::runtime_delivery::unsettled_claims(home, group);
    let (unsettled_claims, claims_known, reason) = match claims {
        Ok(claims) => (Some(claims.len()), true, None),
        Err(error) => (
            None,
            false,
            Some(format!("ledger_read_failed: {}", error.message)),
        ),
    };
    let lock_reason = if memory.lock_error {
        Some("delivery_queue_lock_unavailable".to_owned())
    } else {
        None
    };
    DeliveriesReport {
        known: !memory.lock_error && claims_known,
        reason: lock_reason.or(reason),
        in_flight: memory.in_flight,
        queued_completions: memory.queued_completions,
        queued_sender_notices: memory.queued_sender_notices,
        pending_refills: memory.pending_refills,
        group_catchup_pending: memory.group_catchup_pending,
        gap_pending: memory.gap_pending,
        session_recovery_pending: memory.session_recovery_pending,
        unsettled_claims,
    }
}

fn collect_unread(home: &HomeLayout, group: &GroupDoc) -> UnreadReport {
    let enabled_ids = actors::visible(group)
        .filter(|actor| actor.enabled)
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    if enabled_ids.is_empty() {
        return UnreadReport {
            known: true,
            reason: None,
            total: Some(0),
            truncated: false,
            per_actor: BTreeMap::new(),
        };
    }
    match inbox::unread_counts(home, group, &enabled_ids, UNREAD_SCAN_LIMIT) {
        Ok(counts) => {
            let truncated = counts.values().any(|count| *count >= UNREAD_SCAN_LIMIT);
            let total = counts.values().copied().sum();
            UnreadReport {
                known: true,
                reason: truncated.then(|| "unread_scan_limit_reached".to_owned()),
                total: Some(total),
                truncated,
                per_actor: counts,
            }
        }
        Err(error) => UnreadReport {
            known: false,
            reason: Some(format!("inbox_read_failed: {error}")),
            total: None,
            truncated: false,
            per_actor: BTreeMap::new(),
        },
    }
}

fn collect_automation(group_id: &str) -> AutomationReport {
    match crate::ops::automation_runtime::automation_tick_running(group_id) {
        Some(running) => AutomationReport {
            known: true,
            running: Some(running),
            reason: None,
        },
        None => AutomationReport {
            known: false,
            running: None,
            reason: Some("automation_registry_unavailable".to_owned()),
        },
    }
}

fn interpret_voice_secretary_projection(projection: &Value) -> VoiceSecretaryReport {
    let mut missing: Vec<&'static str> = Vec::new();
    let mut flag = |name: &'static str| match projection.get(name).and_then(Value::as_bool) {
        Some(value) => value,
        None => {
            missing.push(name);
            false
        }
    };
    let busy = flag("busy");
    let pending = flag("pending");
    let mut count = |name: &'static str| match projection.get(name).and_then(Value::as_u64) {
        Some(value) => value,
        None => {
            missing.push(name);
            0
        }
    };
    let deferred_sources = count("deferred_sources");
    let held_sources = count("held_sources");
    let invalid_sources = count("invalid_sources");
    let unprocessed_document_sources = count("unprocessed_document_sources");
    let status = match projection.get("status").and_then(Value::as_str) {
        Some(status) => status.to_owned(),
        None => {
            missing.insert(0, "status");
            "unknown".to_owned()
        }
    };
    let (known, reason) = if !missing.is_empty() {
        (
            false,
            Some(format!(
                "voice_secretary_field_unreadable: {}",
                missing.join(", ")
            )),
        )
    } else if matches!(status.as_str(), "unavailable" | "unknown") {
        (false, Some(format!("voice_secretary_{status}")))
    } else {
        (true, None)
    };
    VoiceSecretaryReport {
        known,
        status,
        reason,
        busy,
        pending,
        deferred_sources,
        held_sources,
        invalid_sources,
        unprocessed_document_sources,
    }
}

fn collect_voice_secretary(home: &HomeLayout, group_id: &str) -> VoiceSecretaryReport {
    match super::voice_secretary::group_projection(home, group_id) {
        Ok(projection) => interpret_voice_secretary_projection(&projection),
        Err(error) => VoiceSecretaryReport {
            known: false,
            status: "unavailable".to_owned(),
            reason: Some(format!("voice_secretary_read_failed: {error}")),
            busy: false,
            pending: false,
            deferred_sources: 0,
            held_sources: 0,
            invalid_sources: 0,
            unprocessed_document_sources: 0,
        },
    }
}

fn is_unresolved_web_model_status(status: &str) -> bool {
    UNRESOLVED_WEB_MODEL_STATUSES.contains(&status)
}

fn collect_web_model_connectors(home: &HomeLayout, group: &GroupDoc) -> WebModelReport {
    let browser_actors: Vec<&Actor> = actors::visible(group)
        .filter(|actor| actor.enabled && actor.runtime.is_browser_web_model())
        .collect();
    if browser_actors.is_empty() {
        return WebModelReport {
            known: true,
            reason: None,
            unresolved_count: 0,
            actors: Vec::new(),
        };
    }

    let mut connectors: Option<Vec<Value>> = None;
    let mut actors_out = Vec::new();
    let mut unresolved_count = 0;

    for actor in browser_actors {
        let Some(target) = actors::web_model_browser_target(group, &actor.id) else {
            continue;
        };
        let status = target
            .get("last_delivery_status")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_unresolved_web_model_status(status) {
            continue;
        }
        if connectors.is_none() {
            match cccc_core::web_model_connectors::snapshot(home) {
                Ok(snapshot) => connectors = Some(snapshot),
                Err(error) => {
                    return WebModelReport {
                        known: false,
                        reason: Some(format!("connector_store_unavailable: {error}")),
                        unresolved_count,
                        actors: actors_out,
                    };
                }
            }
        }
        let snapshot = connectors.as_ref().expect("connector snapshot loaded");
        let Some((_, binding)) =
            cccc_core::web_model_connectors::actor_binding(snapshot, &group.group_id, actor)
        else {
            continue;
        };
        if actors::web_model_target_matches_binding(target, &binding) {
            unresolved_count += 1;
            actors_out.push(json!({
                "actor_id": actor.id,
                "last_delivery_status": status,
            }));
        }
    }

    WebModelReport {
        known: true,
        reason: None,
        unresolved_count,
        actors: actors_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_quiet_report() -> QuietReport {
        QuietReport {
            turns: TurnsReport {
                known: true,
                in_flight_count: 0,
                indeterminate_count: 0,
                actors: vec![],
            },
            deliveries: DeliveriesReport {
                known: true,
                reason: None,
                in_flight: 0,
                queued_completions: 0,
                queued_sender_notices: 0,
                pending_refills: 0,
                group_catchup_pending: false,
                gap_pending: false,
                session_recovery_pending: false,
                unsettled_claims: Some(0),
            },
            unread: UnreadReport {
                known: true,
                reason: None,
                total: Some(0),
                truncated: false,
                per_actor: BTreeMap::new(),
            },
            automation: AutomationReport {
                known: true,
                running: Some(false),
                reason: None,
            },
            voice_secretary: VoiceSecretaryReport {
                known: true,
                status: "unconfigured".to_owned(),
                reason: None,
                busy: false,
                pending: false,
                deferred_sources: 0,
                held_sources: 0,
                invalid_sources: 0,
                unprocessed_document_sources: 0,
            },
            web_model_connectors: WebModelReport {
                known: true,
                reason: None,
                unresolved_count: 0,
                actors: vec![],
            },
        }
    }

    #[test]
    fn all_known_empty_sources_report_quiet_true() {
        let report = all_quiet_report();
        assert!(report.is_quiet());
        assert!(report.unknown_sources().is_empty());
    }

    #[test]
    fn each_active_source_reports_quiet_false() {
        let mut r = all_quiet_report();
        r.turns.in_flight_count = 1;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.deliveries.in_flight = 1;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.deliveries.queued_completions = 1;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.deliveries.unsettled_claims = Some(1);
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.deliveries.group_catchup_pending = true;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.unread.total = Some(2);
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.automation.running = Some(true);
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.voice_secretary.busy = true;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.voice_secretary.deferred_sources = 1;
        assert!(!r.is_quiet());

        let mut r = all_quiet_report();
        r.web_model_connectors.unresolved_count = 1;
        assert!(!r.is_quiet());
    }

    #[test]
    fn automation_reports_known_when_no_tick_runs() {
        let report = collect_automation("group-quiet-no-tick");
        assert!(report.known);
        assert_eq!(report.running, Some(false));
        assert!(report.is_quiet());
    }

    #[test]
    fn busy_sources_name_what_keeps_a_group_from_quiet() {
        let r = all_quiet_report();
        assert!(r.busy_sources().is_empty());

        let mut r = all_quiet_report();
        r.unread.total = Some(2);
        r.automation.running = Some(true);
        assert_eq!(
            r.busy_sources(),
            vec!["unread_messages", "automation_running"]
        );
        assert!(r.unknown_sources().is_empty());

        let mut r = all_quiet_report();
        r.deliveries.known = false;
        assert!(r.busy_sources().is_empty());
        assert_eq!(r.unknown_sources(), vec!["deliveries_pending"]);
    }

    #[test]
    fn unknown_source_fails_closed_to_quiet_false() {
        let mut r = all_quiet_report();
        r.turns.known = false;
        r.turns.indeterminate_count = 1;
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["turns_in_flight"]);

        let mut r = all_quiet_report();
        r.deliveries.known = false;
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["deliveries_pending"]);

        let mut r = all_quiet_report();
        r.unread.known = false;
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["unread_messages"]);

        let mut r = all_quiet_report();
        r.automation = AutomationReport {
            known: false,
            running: None,
            reason: Some("automation_registry_unavailable".to_owned()),
        };
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["automation_running"]);

        let mut r = all_quiet_report();
        r.voice_secretary.known = false;
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["voice_secretary"]);

        let mut r = all_quiet_report();
        r.web_model_connectors.known = false;
        assert!(!r.is_quiet());
        assert_eq!(r.unknown_sources(), vec!["web_model_connectors"]);
    }

    #[test]
    fn actor_turn_classification_fails_closed_on_ambiguous_states() {
        assert_eq!(
            classify_actor_turn("a", true, true, true, "idle", "headless_turn_idle", None).outcome,
            "quiet"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                true,
                true,
                false,
                "stopped",
                "runner_not_running",
                None
            )
            .outcome,
            "quiet"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                false,
                true,
                false,
                "stopped",
                "runner_not_running",
                None
            )
            .outcome,
            "quiet"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                true,
                true,
                true,
                "working",
                "headless_turn_active",
                Some("T1".into())
            )
            .outcome,
            "busy"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                true,
                false,
                false,
                "unknown",
                "runtime_owner_unavailable",
                None
            )
            .outcome,
            "indeterminate"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                true,
                true,
                true,
                "waiting",
                "pty_running_state_unknown",
                None
            )
            .outcome,
            "indeterminate"
        );
        assert_eq!(
            classify_actor_turn(
                "a",
                true,
                true,
                true,
                "unknown",
                "headless_running_state_unknown",
                None
            )
            .outcome,
            "indeterminate"
        );
    }

    #[test]
    fn voice_secretary_projection_maps_unavailable_and_unconfigured() {
        let unavailable = interpret_voice_secretary_projection(&json!({
            "status": "unavailable",
            "busy": false,
            "pending": false,
            "deferred_sources": 0,
            "held_sources": 0,
            "invalid_sources": 0,
            "unprocessed_document_sources": 0
        }));
        assert!(!unavailable.known);
        assert!(!unavailable.is_quiet());

        let unconfigured = interpret_voice_secretary_projection(&json!({
            "status": "unconfigured",
            "busy": false,
            "pending": false,
            "deferred_sources": 0,
            "held_sources": 0,
            "invalid_sources": 0,
            "unprocessed_document_sources": 0
        }));
        assert!(unconfigured.known);
        assert!(unconfigured.is_quiet());
    }

    #[test]
    fn voice_secretary_projection_with_missing_or_ill_typed_fields_is_unknown() {
        let status_only = interpret_voice_secretary_projection(&json!({
            "status": "idle"
        }));
        assert!(!status_only.known);
        assert!(!status_only.is_quiet());
        let reason = status_only.reason.as_deref().expect("reason");
        for field in [
            "busy",
            "pending",
            "deferred_sources",
            "held_sources",
            "invalid_sources",
            "unprocessed_document_sources",
        ] {
            assert!(reason.contains(field), "{field} missing from {reason}");
        }

        let ill_typed = interpret_voice_secretary_projection(&json!({
            "status": "idle",
            "busy": "no",
            "pending": false,
            "deferred_sources": 0,
            "held_sources": -1,
            "invalid_sources": 0,
            "unprocessed_document_sources": 0
        }));
        assert!(!ill_typed.known);
        assert_eq!(
            ill_typed.reason.as_deref(),
            Some("voice_secretary_field_unreadable: busy, held_sources")
        );

        let no_status = interpret_voice_secretary_projection(&json!({
            "busy": false,
            "pending": false,
            "deferred_sources": 0,
            "held_sources": 0,
            "invalid_sources": 0,
            "unprocessed_document_sources": 0
        }));
        assert!(!no_status.known);
        assert_eq!(
            no_status.reason.as_deref(),
            Some("voice_secretary_field_unreadable: status")
        );
    }

    #[test]
    fn unresolved_web_model_statuses_are_detected() {
        for status in [
            "submitting",
            "deferred",
            "submission_ambiguous",
            "completion_conflict",
            "draft_blocked",
            "failed",
        ] {
            assert!(is_unresolved_web_model_status(status), "{status}");
        }
        assert!(!is_unresolved_web_model_status("submitted"));
        assert!(!is_unresolved_web_model_status("resolved"));
        assert!(!is_unresolved_web_model_status(""));
    }
}
