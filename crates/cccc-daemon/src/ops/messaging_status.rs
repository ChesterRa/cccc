use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::reply_question::{self, Stored};
use cccc_contracts::{DaemonRequest, Event, GroupState};
use cccc_core::{GroupDoc, HomeLayout, actors, inbox, ledger, user_requests};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::dispatch::{OpError, OpResult, bool_arg, object, required_arg, store};

const MAX_STATUS_EVENT_IDS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Requester {
    Available,
    /// Removed, or registered again after asking.
    Unavailable,
    /// The ledger cannot prove the registration either way.
    Unknown,
    /// Relayed from another Group or instance, or not an Actor here; answer
    /// through an ordinary reply.
    Unsupported,
}

impl Requester {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Unavailable => "unavailable",
            Self::Unknown => "unknown",
            Self::Unsupported => "unsupported",
        }
    }
}

/// The user's side of one request, read under the caller's Group permit.
pub(super) struct UserRequest {
    pub target: Event,
    /// `None` while open; otherwise `answered` or `cancelled`.
    pub closed: Option<&'static str>,
    pub requester: Requester,
}

/// `Ok(None)` when the event is not a request to the user.
pub(super) fn user_request(
    home: &HomeLayout,
    group_id: &str,
    event_id: &str,
) -> Result<Option<UserRequest>, OpError> {
    let event_ids = [event_id.to_owned()];
    StatusSnapshot::with(home, group_id, &event_ids, |snapshot| {
        let target = snapshot
            .positions
            .get(event_id)
            .and_then(|&position| snapshot.events.get(position))
            .cloned()
            .ok_or_else(|| {
                OpError::new("event_not_found", format!("event not found: {event_id}"))
            })?;
        let requested =
            target.data.get("message_mode").and_then(Value::as_str) == Some("request_reply");
        if !requested || !user_requests::targets_user(&target) {
            return Ok(None);
        }
        let user_reply = snapshot
            .reply_positions
            .get(event_id)
            .and_then(|actors| actors.get("user"))
            .copied();
        let cancellation = snapshot.cancellation_positions.get(event_id).copied();
        let closed = match terminal_outcome(user_reply, cancellation) {
            (true, _) => Some("answered"),
            (_, true) => Some("cancelled"),
            _ => None,
        };
        Ok(Some(UserRequest {
            requester: snapshot.requester(&target),
            target,
            closed,
        }))
    })?
}

/// Whether the sender of `event` is still the one that sent it, as this
/// Group's ledger shows now, for Chet's reply to that sender. An event the
/// ledger does not hold unchanged is `Unknown`, and so is one an import
/// copied: whoever sent it did so in the source Group, even where the copy
/// keeps the same registration.
pub(super) fn requester_for_event(
    home: &HomeLayout,
    group_id: &str,
    event: &Event,
) -> Result<Requester, OpError> {
    let event_ids = [event.id.clone()];
    StatusSnapshot::with(home, group_id, &event_ids, |snapshot| {
        let Some(&position) = snapshot.positions.get(&event.id) else {
            return Requester::Unknown;
        };
        if snapshot.events.get(position) != Some(event) {
            return Requester::Unknown;
        }
        let imported_later = snapshot.events[position + 1..].iter().any(|later| {
            later.kind == "group.create" && later.data.get("imported") == Some(&Value::Bool(true))
        });
        if imported_later {
            return Requester::Unknown;
        }
        snapshot.requester(event)
    })
}

#[derive(Debug)]
struct DeliveryStatus {
    state: String,
    reason: String,
    browser_transport: bool,
    legacy_deepseek: bool,
    reason_code: Option<String>,
    evidence: Option<DeliveryEvidence>,
    retryable: Option<bool>,
}

/// By source event and recipient: the latest durable delivery record.
type DeliveryStatuses = HashMap<String, HashMap<String, DeliveryStatus>>;
type ReplyPositions = HashMap<String, HashMap<String, usize>>;
type CancellationPositions = HashMap<String, usize>;

pub fn statuses(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let event_ids = normalized_event_ids(request);
    if event_ids.is_empty() {
        return object(json!({"statuses": {}}));
    }
    let statuses = for_events(
        home,
        &group_id,
        &event_ids,
        browser_delivery_restricted(request),
    )?;
    object(json!({"statuses": statuses}))
}

pub(super) fn browser_delivery_restricted(request: &DaemonRequest) -> bool {
    bool_arg(request, ledger::RESTRICT_BROWSER_DELIVERY_DETAILS, false)
}

pub(super) fn for_events(
    home: &HomeLayout,
    group_id: &str,
    event_ids: &[String],
    restrict_browser_delivery: bool,
) -> Result<BTreeMap<String, Value>, OpError> {
    StatusSnapshot::with(home, group_id, event_ids, |snapshot| {
        snapshot.for_events(event_ids, restrict_browser_delivery)
    })
}

/// Select requests to close from one ledger read under the Group write permit.
pub(super) fn open_local_requests_by_actor(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> Result<Vec<String>, OpError> {
    let store = store(home)?;
    let group = store.load(group_id).map_err(OpError::not_found)?;
    let path = store.ledger_path(group_id).map_err(OpError::io)?;
    ledger::inspect_status(&path, |events, positions, actor_generations| {
        let mut candidates = Vec::new();
        let (_, replies, cancellations) = collect_message_outcomes_from(
            events
                .iter()
                .enumerate()
                .inspect(|(_, event)| {
                    if event.kind == "chat.message"
                        && event.group_id == group_id
                        && event.by == actor_id
                        && event.data.get("message_mode").and_then(Value::as_str)
                            == Some("request_reply")
                        && !super::message_metadata::is_inbound_copy(event)
                        && !is_cross_group_source(event)
                        && !event.data.contains_key("connect_message")
                    {
                        candidates.push(*event);
                    }
                })
                .filter(|(_, event)| event.kind != "runtime.delivery"),
        );
        candidates
            .into_iter()
            .filter(|event| !cancellations.contains_key(&event.id))
            .filter(|event| {
                let actors = actor_recipients(&group, positions, actor_generations, event, None);
                let answers = replies.get(&event.id);
                obligation_recipients(event, actors)
                    .into_iter()
                    .any(|recipient| {
                        !answers.is_some_and(|answers| answers.contains_key(&recipient))
                    })
            })
            .map(|event| event.id.clone())
            .collect()
    })
    .map_err(OpError::io)
}

pub fn read_status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let event_id = required_arg(request, "event_id")?;
    let event_ids = std::slice::from_ref(&event_id);
    let read_status = StatusSnapshot::with(home, &group_id, event_ids, |snapshot| {
        snapshot
            .for_events(event_ids, false)
            .remove(&event_id)
            .and_then(|value| value.get("read_status").cloned())
            .unwrap_or_else(|| json!({}))
    })?;
    object(json!({"event_id": event_id, "read_status": read_status}))
}

struct StatusSnapshot<'a> {
    group: GroupDoc,
    events: &'a [Event],
    positions: &'a HashMap<String, usize>,
    cursor_positions: HashMap<String, usize>,
    actor_generations: &'a HashMap<String, usize>,
    reply_positions: ReplyPositions,
    delivery_statuses: DeliveryStatuses,
    cancellation_positions: CancellationPositions,
    connect_receipts: HashMap<String, Value>,
    retired_bridge: HashSet<String>,
    web_model_deliveries: HashMap<String, Value>,
    foreman_tenures: std::cell::OnceCell<inbox::ForemanTenures>,
}

impl StatusSnapshot<'_> {
    fn with<T>(
        home: &HomeLayout,
        group_id: &str,
        event_ids: &[String],
        use_snapshot: impl FnOnce(&StatusSnapshot<'_>) -> T,
    ) -> Result<T, OpError> {
        let group = store(home)?
            .load(group_id)
            .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))?;
        let path = store(home)?.ledger_path(group_id).map_err(OpError::io)?;
        let cursors = inbox::cursors(home, group_id).map_err(OpError::io)?;
        ledger::inspect_status(&path, |events, positions, actor_generations| {
            let cursor_positions = cursors
                .into_iter()
                .filter_map(|(actor_id, event_id)| {
                    positions
                        .get(&event_id)
                        .copied()
                        .map(|index| (actor_id, index))
                })
                .collect();
            let scan_start = event_ids
                .iter()
                .filter_map(|event_id| positions.get(event_id.as_str()).copied())
                .filter(|&pos| events.get(pos).is_some_and(|e| e.kind == "chat.message"))
                .min()
                .unwrap_or(events.len());
            let tail_events = events.get(scan_start..).unwrap_or_default();
            // A single old message can have the entire ledger after it. Filter
            // before allocating outcomes, preserving absolute ledger positions.
            let mut requested = event_ids.iter().map(String::as_str).collect::<HashSet<_>>();
            let (delivery_statuses, reply_positions, cancellation_positions) =
                collect_message_outcomes_from(events.iter().enumerate().skip(scan_start).filter(
                    |(_, event)| {
                        let key = match event.kind.as_str() {
                            "chat.message" => "reply_to",
                            "runtime.delivery" | "chat.reply_request.cancelled" => {
                                "source_event_id"
                            }
                            _ => return false,
                        };
                        event
                            .data
                            .get(key)
                            .and_then(Value::as_str)
                            .is_some_and(|id| requested.contains(id))
                    },
                ));
            let retired_bridge = tail_events
                .iter()
                .filter(|event| cccc_core::group_bridge_retirement::is_retired_receipt(event))
                .filter_map(|event| event.data.get("source_event_id")?.as_str())
                .filter(|id| requested.contains(id))
                .map(str::to_owned)
                .collect();
            // The receipt for a propagated cancellation names the cancellation itself.
            requested.extend(
                cancellation_positions
                    .values()
                    .map(|&position| events[position].id.as_str()),
            );
            let connect_receipts = tail_events
                .iter()
                .filter(|event| {
                    event.kind == "chat.cross_group_receipt"
                        && event.by == "system"
                        && event.data.get("transport").and_then(Value::as_str) == Some("connect")
                })
                .filter_map(|event| {
                    let source = event.data.get("source_event_id")?.as_str()?;
                    if !requested.contains(source) {
                        return None;
                    }
                    Some((
                        source.to_owned(),
                        json!({
                            "state": event.data.get("status"),
                            "error": event.data.get("error"),
                            "remote_event_id": event.data.get("remote_event_id"),
                        }),
                    ))
                })
                .collect();
            let web_model_deliveries = web_model_delivery_statuses(&group, tail_events, event_ids);
            use_snapshot(&StatusSnapshot {
                group,
                events,
                positions,
                cursor_positions,
                actor_generations,
                reply_positions,
                delivery_statuses,
                cancellation_positions,
                connect_receipts,
                retired_bridge,
                web_model_deliveries,
                foreman_tenures: std::cell::OnceCell::new(),
            })
        })
        .map_err(OpError::io)
    }

    fn for_events(
        &self,
        event_ids: &[String],
        restrict_browser_delivery: bool,
    ) -> BTreeMap<String, Value> {
        event_ids
            .iter()
            .filter_map(|event_id| {
                let &position = self.positions.get(event_id.as_str())?;
                let event = self.events.get(position)?;
                (event.kind == "chat.message").then(|| {
                    (
                        event.id.clone(),
                        self.status(event, restrict_browser_delivery),
                    )
                })
            })
            .collect()
    }

    fn status(&self, event: &Event, restrict_browser_delivery: bool) -> Value {
        let delivery = self.delivery_statuses.get(&event.id);
        let role_send_receipts = delivery.filter(|_| {
            event.data.get("message_mode").and_then(Value::as_str) == Some("send")
                && event
                    .data
                    .get("to")
                    .and_then(Value::as_array)
                    .is_some_and(|to| {
                        to.iter().any(|recipient| {
                            matches!(recipient.as_str(), Some("@foreman" | "@peers"))
                        })
                    })
        });
        let recipients = actor_recipients(
            &self.group,
            self.positions,
            self.actor_generations,
            event,
            role_send_receipts,
        );
        let mut status = Map::new();
        if self.retired_bridge.contains(&event.id)
            || cccc_core::group_bridge_retirement::is_retired_message(event)
        {
            status.insert("retired_bridge".into(), json!(true));
        }
        if let Some(delivery) = self.web_model_deliveries.get(&event.id) {
            let mut delivery = delivery.clone();
            if restrict_browser_delivery && let Some(delivery) = delivery.as_object_mut() {
                ledger::restrict_browser_delivery_status(delivery);
            }
            status.insert("web_model_delivery_status".into(), delivery);
        }
        if event.data.get("message_mode").and_then(Value::as_str) == Some("mail") {
            let read_status = recipients
                .iter()
                .map(|actor_id| (actor_id.clone(), Value::Bool(self.is_read(event, actor_id))))
                .collect::<Map<_, _>>();
            status.insert("read_status".into(), Value::Object(read_status));
        }
        if event.data.contains_key("connect_message")
            && let Some(position) = self.cancellation_positions.get(&event.id)
            && let Some(cancel) = self.events.get(*position)
            && cancel.data.contains_key("connect_cancel")
        {
            let propagation = if cancel.data.contains_key("connect_cancel_sha256") {
                json!({"state":"sent"})
            } else {
                self.connect_receipts
                    .get(&cancel.id)
                    .cloned()
                    .unwrap_or_else(|| json!({"state":"queued"}))
            };
            status.insert("connect_cancellation".into(), propagation);
        }
        if is_cross_group_source(event) {
            if let Ok(message) = super::connect_messages::stored_message(event) {
                status.insert(
                    "connect_delivery".into(),
                    self.connect_receipts
                        .get(&event.id)
                        .cloned()
                        .unwrap_or_else(|| json!({"state":"queued"})),
                );
                let replies = self.reply_positions.get(&event.id);
                let cancellation = self.cancellation_positions.get(&event.id).copied();
                let reply_requested = message.message_mode == "request_reply";
                let obligations=message.recipients.iter().map(|actor| {
                    let key=connect_reply_author(&message.target.instance_id,actor);
                    let (replied,cancelled)=terminal_outcome(replies.and_then(|actors|actors.get(&key)).copied(),cancellation);
                    (actor.id.clone(),json!({"replied":replied,"reply_requested":reply_requested,"cancelled":reply_requested && cancelled,"delivery_state":""}))
                }).collect::<Map<_,_>>();
                status.insert("obligation_status".into(), Value::Object(obligations));
            }
            return Value::Object(status);
        }

        let mut obligation_recipients = obligation_recipients(event, recipients);
        let reply_requested =
            event.data.get("message_mode").and_then(Value::as_str) == Some("request_reply");
        let replies = self.reply_positions.get(&event.id);
        let cancellation = self.cancellation_positions.get(&event.id).copied();
        obligation_recipients.retain(|actor_id| {
            if delivery.is_some_and(|records| records.contains_key(actor_id))
                || !inbox::is_peer_only_delivery(event, actor_id)
            {
                return true;
            }
            let Some(&position) = self.positions.get(&event.id) else {
                return true;
            };
            self.foreman_tenures
                .get_or_init(|| inbox::ForemanTenures::from_events(self.events))
                .former_foreman_at(position)
                != Some(actor_id.as_str())
        });
        if inbox::is_foreman_only_delivery(event)
            && let Some(delivery) = delivery
            && delivery
                .values()
                .any(|record| inbox::foreman_delivery_closed(&record.state, record.retryable))
        {
            // The current Foreman only has a delivery row if an attempt was
            // made for that member. Mail's per-member read status is separate.
            obligation_recipients.retain(|actor_id| delivery.contains_key(actor_id));
        }
        if reply_requested && obligation_recipients.iter().any(|id| id == "user") {
            let user_reply = replies.and_then(|actors| actors.get("user")).copied();
            status.insert(
                "user_request".into(),
                self.user_request(event, user_reply, cancellation),
            );
        }

        let obligation_status = obligation_recipients
            .into_iter()
            .map(|actor_id| {
                let (replied, cancelled) = terminal_outcome(
                    replies.and_then(|actors| actors.get(&actor_id)).copied(),
                    cancellation,
                );
                let delivery = delivery.and_then(|states| states.get(&actor_id));
                let mut status = json!({
                    "replied": replied,
                    "reply_requested": reply_requested,
                    "cancelled": reply_requested && cancelled,
                    "delivery_state": delivery.map_or("", |record| record.state.as_str()),
                });
                if let Some(record) = delivery {
                    let hide_reason = restrict_browser_delivery && record.browser_transport;
                    if !hide_reason && !record.reason.is_empty() {
                        status["delivery_reason"] = json!(record.reason);
                        if restrict_browser_delivery {
                            status[ledger::BROWSER_DELIVERY_DETAILS_RESTRICTED] = json!(true);
                        }
                    }
                    if let Some(code) = &record.reason_code {
                        status["delivery_reason_code"] = json!(code);
                    }
                    if let Some(evidence) = record.evidence {
                        status["delivery_evidence"] = json!(evidence);
                    }
                }
                if !(replied || reply_requested && cancelled)
                    && let Some(reason) = self.waiting_reason(event, &actor_id, delivery)
                {
                    status["waiting_reason"] = json!(reason);
                }
                (actor_id, status)
            })
            .collect::<Map<_, _>>();
        status.insert("obligation_status".into(), Value::Object(obligation_status));
        Value::Object(status)
    }

    /// Only report a blocker observed in this snapshot or an explicit receipt
    /// proving that the attempt stopped before submission.
    fn waiting_reason(
        &self,
        event: &Event,
        actor_id: &str,
        delivery: Option<&DeliveryStatus>,
    ) -> Option<&'static str> {
        let actor = actors::find(&self.group, actor_id)?;
        let mail = event.data.get("message_mode").and_then(Value::as_str) == Some("mail");
        if mail && self.is_read(event, actor_id) {
            return None;
        }
        let not_submitted = match delivery {
            Some(record) if record.state == "failed" && record.retryable == Some(true) => true,
            Some(_) => return None,
            None if mail => return None,
            None => false,
        };
        match self.group.state {
            GroupState::Paused => Some("group_paused"),
            GroupState::Stopped => Some("group_stopped"),
            _ if !actor.enabled => Some("member_disabled"),
            _ if cccc_core::runtime_switches::pending_for(&self.group, actor).is_some() => {
                Some("runtime_switch")
            }
            _ => not_submitted.then_some("not_submitted"),
        }
    }

    /// What answering this request to the user in place depends on: whether
    /// its question can be trusted and whether its sender is still the Actor
    /// that asked.
    fn user_request(
        &self,
        event: &Event,
        user_reply: Option<usize>,
        cancellation: Option<usize>,
    ) -> Value {
        let question = match reply_question::stored(&event.data) {
            Stored::None => "none",
            Stored::Valid(_) => "valid",
            Stored::Unavailable => "unavailable",
        };
        let requester = self.requester(event);
        let mut status = Map::new();
        status.insert("question".into(), json!(question));
        status.insert("requester".into(), json!(requester.as_str()));
        if requester == Requester::Unsupported {
            status.insert("reply_route".into(), json!("composer"));
        }
        let (replied, cancelled) = terminal_outcome(user_reply, cancellation);
        if replied && let Some(reply) = user_reply.and_then(|position| self.events.get(position)) {
            status.insert("reply_event_id".into(), json!(reply.id));
            status.insert("reply_by".into(), json!(reply.by));
        }
        if cancelled
            && cancellation
                .and_then(|position| self.events.get(position))
                .is_some_and(|cancel| {
                    cancel.by == "system"
                        && cancel.data.get("reason").and_then(Value::as_str)
                            == Some(super::messaging::REQUESTER_REMOVED_REASON)
                })
        {
            status.insert(
                "cancel_reason".into(),
                json!(super::messaging::REQUESTER_REMOVED_REASON),
            );
        }
        Value::Object(status)
    }

    /// The sender is still the Actor that asked only when the ledger proves
    /// it: its latest registration precedes the request and records the
    /// identity the Group holds now. Any missing proof is unknown, never
    /// assumed (a creation time can be supplied by a caller, and an add can
    /// stop between saving the Group and appending its event).
    fn requester(&self, event: &Event) -> Requester {
        let relayed = event.data.contains_key("connect_message")
            || event
                .data
                .get("src_group_id")
                .and_then(Value::as_str)
                .is_some_and(|group| !group.trim().is_empty());
        if relayed {
            return Requester::Unsupported;
        }
        if event.by == actors::CHET_SERVICE_PRINCIPAL {
            // Chet is not a Group Actor: it asked only as this Group's own ledger
            // event with the current generation's host marker. A copied or
            // re-created Group keeps the event, not that identity.
            let stored = self
                .positions
                .get(&event.id)
                .and_then(|&position| self.events.get(position));
            return if stored == Some(event)
                && actors::has_current_chet_provenance(&self.group, event)
            {
                Requester::Available
            } else {
                Requester::Unknown
            };
        }
        let registered = self.actor_generations.get(&event.by).copied();
        let Some(actor) = self.group.actors.iter().find(|actor| actor.id == event.by) else {
            // Without a relay field, a sender the ledger never registered is
            // unproven rather than from elsewhere.
            return if registered.is_some() {
                Requester::Unavailable
            } else {
                Requester::Unknown
            };
        };
        let (Some(registered), Some(&asked)) = (registered, self.positions.get(&event.id)) else {
            return Requester::Unknown;
        };
        if registered > asked {
            return Requester::Unavailable;
        }
        let recorded = self
            .events
            .get(registered)
            .and_then(|add| add.data.get("actor"))
            .and_then(|actor| serde_json::from_value::<cccc_contracts::Actor>(actor.clone()).ok());
        match recorded {
            Some(recorded)
                if recorded.id == actor.id
                    && actors::generation_identity(&recorded)
                        == actors::generation_identity(actor) =>
            {
                Requester::Available
            }
            _ => Requester::Unknown,
        }
    }

    fn is_read(&self, event: &Event, actor_id: &str) -> bool {
        let Some(event_position) = self.positions.get(&event.id) else {
            return false;
        };
        self.cursor_positions
            .get(actor_id)
            .is_some_and(|cursor| cursor >= event_position)
    }
}

const WEB_MODEL_DELIVERY_STATES: [&str; 6] = [
    "submitting",
    "submitted",
    "bound",
    "pending",
    "ambiguous",
    "failed",
];

/// The latest browser delivery record of each requested message, in ledger order: its state, Actor,
/// batch, record time, readable reason and browser evidence. Provider, target and conversation
/// addresses stay in the ledger, and so does a reason or evidence text that quotes an address: a
/// submitted or bound record can keep free text as its evidence.
fn web_model_delivery_statuses(
    group: &GroupDoc,
    events: &[Event],
    event_ids: &[String],
) -> HashMap<String, Value> {
    fn text(value: Option<&Value>) -> &str {
        value.and_then(Value::as_str).unwrap_or("").trim()
    }
    fn without_address(value: &str) -> &str {
        if value.contains("://") { "" } else { value }
    }
    let requested = event_ids.iter().map(String::as_str).collect::<HashSet<_>>();
    let mut statuses = HashMap::new();
    for event in events {
        let Some(state) = event
            .kind
            .strip_prefix("web_model.browser_delivery.")
            .filter(|state| WEB_MODEL_DELIVERY_STATES.contains(state))
        else {
            continue;
        };
        let listed = event
            .data
            .get("event_ids")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .map(|id| text(Some(id)))
                    .filter(|id| !id.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let trigger = text(event.data.get("trigger_event_id"));
        let ids = if listed.is_empty() && !trigger.is_empty() {
            vec![trigger]
        } else {
            listed
        };
        if !ids.iter().any(|id| requested.contains(id)) {
            continue;
        }
        let evidence = Some(text(
            event
                .data
                .get("browser")
                .and_then(|browser| browser.get("submission_evidence")),
        ))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| text(event.data.get("submission_evidence")));
        let error = Some(text(event.data.get("error")))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| text(event.data.get("commit_error")));
        let (evidence, error) = (without_address(evidence), without_address(error));
        // Ambiguous and failed records show their recorded reason first, the others their evidence.
        let detail = if matches!(state, "ambiguous" | "failed") {
            if error.is_empty() { evidence } else { error }
        } else if evidence.is_empty() {
            error
        } else {
            evidence
        };
        let mut status = json!({
            "state": state,
            "actor_id": text(event.data.get("actor_id")),
            "delivery_id": text(event.data.get("delivery_id")),
            "updated_at": event.ts,
            "detail": detail,
        });
        if !evidence.is_empty() {
            status["submission_evidence"] = json!(evidence);
        }
        if state == "ambiguous" && recovery_closed(group, &status) {
            status["recovery_closed"] = json!(true);
        }
        for id in ids.into_iter().filter(|id| requested.contains(id)) {
            statuses.insert(id.to_owned(), status.clone());
        }
    }
    statuses
}

/// An unverified batch stays unverified, but there is nothing left to check and resume once the
/// member's delivery target has moved past it: the target resolved it after review, has since
/// recorded a draft block or a failure under the same batch (which only follow that review), or
/// has moved on to a later batch. Without a target or batch to compare, the batch keeps its
/// recovery.
fn recovery_closed(group: &GroupDoc, status: &Value) -> bool {
    let delivery_id = status["delivery_id"].as_str().unwrap_or("");
    let actor_id = status["actor_id"].as_str().unwrap_or("");
    actors::web_model_browser_target(group, actor_id).is_some_and(|target| {
        let current = target["last_delivery_id"].as_str().unwrap_or("");
        let after_review = matches!(
            target["last_delivery_status"].as_str(),
            Some("resolved" | "draft_blocked" | "failed")
        );
        !delivery_id.is_empty() && !current.is_empty() && (current != delivery_id || after_review)
    })
}

fn actor_recipients(
    group: &GroupDoc,
    positions: &HashMap<String, usize>,
    actor_generations: &HashMap<String, usize>,
    event: &Event,
    role_send_receipts: Option<&HashMap<String, DeliveryStatus>>,
) -> Vec<String> {
    actors::visible(group)
        .filter(|actor| actor.id != event.by)
        .filter(|actor| {
            inbox::actor_generation_contains(actor_generations, positions, &actor.id, event)
                .unwrap_or_else(|| actor.created_at.is_empty() || actor.created_at <= event.ts)
        })
        .filter(|actor| {
            inbox::is_for_actor(group, event, &actor.id)
                || role_send_receipts
                    .and_then(|receipts| receipts.get(&actor.id))
                    .is_some_and(|receipt| receipt.state == "accepted")
        })
        .map(|actor| actor.id.clone())
        .collect()
}

fn obligation_recipients(event: &Event, mut recipients: Vec<String>) -> Vec<String> {
    if user_requests::targets_user(event) {
        recipients.push("user".into());
    }
    if addresses_chet(event) {
        recipients.push(actors::CHET_SERVICE_PRINCIPAL.into());
    }
    recipients
}

#[cfg(test)]
fn collect_message_outcomes(
    events: &[Event],
) -> (DeliveryStatuses, ReplyPositions, CancellationPositions) {
    collect_message_outcomes_from(events.iter().enumerate())
}

fn collect_message_outcomes_from<'a>(
    events: impl Iterator<Item = (usize, &'a Event)>,
) -> (DeliveryStatuses, ReplyPositions, CancellationPositions) {
    let mut deliveries = DeliveryStatuses::new();
    let mut replies = HashMap::<String, HashMap<String, usize>>::new();
    let mut cancellations = HashMap::<String, usize>::new();
    for (position, event) in events {
        if event.kind == "chat.message" {
            if let Some(source_event_id) = event
                .data
                .get("reply_to")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                let author = if user_requests::closes(event).is_some() {
                    "user".into()
                } else {
                    super::connect_messages::stored_message(event)
                        .ok()
                        .filter(|message| {
                            event.by == format!("connect:{}", message.source.instance_id)
                                && message.reply_to.is_some()
                        })
                        .map(|message| {
                            connect_reply_author(&message.source.instance_id, &message.sender)
                        })
                        .unwrap_or_else(|| event.by.clone())
                };
                replies
                    .entry(source_event_id.to_owned())
                    .or_default()
                    .entry(author)
                    .or_insert(position);
            }
            continue;
        }
        if event.kind == "chat.reply_request.cancelled" {
            if let Some(source_event_id) = user_requests::closes(event) {
                cancellations
                    .entry(source_event_id.to_owned())
                    .or_insert(position);
            }
            continue;
        }
        if event.kind != "runtime.delivery" {
            continue;
        }
        if let (Some(source_event_id), Some(actor_id), Some(state)) = (
            event.data.get("source_event_id").and_then(Value::as_str),
            event.data.get("actor_id").and_then(Value::as_str),
            event.data.get("state").and_then(Value::as_str),
        ) {
            let recipients = deliveries.entry(source_event_id.to_owned()).or_default();
            let previous = || {
                recipients
                    .get(actor_id)
                    .filter(|r| r.legacy_deepseek)
                    .and_then(|r| r.retryable)
            };
            let record = DeliveryStatus {
                legacy_deepseek: event.data.get("transport").and_then(Value::as_str)
                    == Some("deepseek"),
                state: state.to_owned(),
                reason: event
                    .data
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                browser_transport: event.data.get("transport").and_then(Value::as_str)
                    == Some(ledger::BROWSER_DELIVERY_TRANSPORT),
                reason_code: event
                    .data
                    .get("reason_code")
                    .and_then(Value::as_str)
                    .filter(|code| !code.is_empty())
                    .map(str::to_owned),
                evidence: if state == "accepted" {
                    event
                        .data
                        .get("delivery_evidence")
                        .and_then(DeliveryEvidence::from_json)
                } else {
                    None
                },
                retryable: inbox::delivery_retryable(event, previous),
            };
            recipients.insert(actor_id.to_owned(), record);
        }
    }
    (deliveries, replies, cancellations)
}

fn terminal_outcome(
    reply_position: Option<usize>,
    cancellation_position: Option<usize>,
) -> (bool, bool) {
    let cancelled = cancellation_position
        .is_some_and(|cancelled| reply_position.is_none_or(|replied| cancelled < replied));
    (reply_position.is_some() && !cancelled, cancelled)
}

fn normalized_event_ids(request: &DaemonRequest) -> Vec<String> {
    let mut seen = HashSet::new();
    request
        .args
        .get("event_ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|event_id| !event_id.is_empty())
        .filter(|event_id| seen.insert((*event_id).to_owned()))
        .take(MAX_STATUS_EVENT_IDS)
        .map(str::to_owned)
        .collect()
}

fn is_cross_group_source(event: &Event) -> bool {
    event
        .data
        .get("dst_group_id")
        .and_then(Value::as_str)
        .is_some_and(|group_id| !group_id.trim().is_empty())
}

/// Only `@chet` stores the service identity as a recipient, and Chet is
/// addressed alone. Its reply, or the sender's cancellation, then closes the
/// request like any recipient's.
fn addresses_chet(event: &Event) -> bool {
    event.by != actors::CHET_SERVICE_PRINCIPAL
        && event
            .data
            .get("to")
            .and_then(Value::as_array)
            .is_some_and(|to| {
                to.iter()
                    .any(|item| item.as_str() == Some(actors::CHET_SERVICE_PRINCIPAL))
            })
}

fn connect_reply_author(instance: &str, actor: &cccc_contracts::connect::ConnectActor) -> String {
    format!("connect:{instance}:{}:{}", actor.id, actor.generation)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser_delivery(state: &str, ts: &str, data: Value) -> Event {
        let mut event = Event::new(format!("web_model.browser_delivery.{state}"), "g_one");
        event.ts = ts.into();
        event.data = data.as_object().cloned().expect("data");
        event
    }

    fn group_with_targets(targets: Value) -> GroupDoc {
        serde_json::from_value(json!({
            "v":1, "group_id":"g_one", "title":"statuses", "created_at":"created",
            "updated_at":"created", "web_model_browser_targets": targets
        }))
        .expect("group")
    }

    #[test]
    fn web_model_delivery_status_keeps_each_requested_messages_latest_record() {
        let ids = ["m1".to_owned(), "m3".to_owned()];
        let no_targets = group_with_targets(json!({}));
        let held = browser_delivery(
            "ambiguous",
            "2026-12-07T03:00:00.123450Z",
            json!({
                "actor_id":"chatgpt","delivery_id":"batch-1","event_ids":["m1","m2"],
                "provider":"chatgpt","target_url":"https://chatgpt.com/c/one",
                "bound_conversation_url":"https://chatgpt.com/c/one",
                "error":"The conversation has a different unsent draft.",
                "submission_evidence":"composer_occupied"
            }),
        );
        let submitted = browser_delivery(
            "submitted",
            "2026-12-07T03:00:00.123456Z",
            json!({
                "actor_id":"chatgpt","delivery_id":"batch-2","event_ids":["m1"],
                "target_url":"https://chatgpt.com/c/one","submission_evidence":"message_echo",
                "commit_error":"completion is still pending"
            }),
        );
        let by_trigger = browser_delivery(
            "failed",
            "2026-12-07T03:00:01.000000Z",
            json!({
                "actor_id":"chatgpt","delivery_id":"batch-3","trigger_event_id":"m3",
                "error":"chatgpt_bound_conversation_unavailable: expected=https://chatgpt.com/c/one observed=https://chatgpt.com/"
            }),
        );

        let statuses =
            web_model_delivery_statuses(&no_targets, &[held.clone(), submitted, by_trigger], &ids);
        // A later record replaces the earlier one; unrequested messages are left out.
        assert_eq!(
            statuses["m1"],
            json!({
                "state":"submitted","actor_id":"chatgpt","delivery_id":"batch-2",
                "updated_at":"2026-12-07T03:00:00.123456Z","detail":"message_echo",
                "submission_evidence":"message_echo"
            })
        );
        assert!(!statuses.contains_key("m2"));
        // A reason that quotes an address stays in the ledger.
        assert_eq!(
            statuses["m3"],
            json!({
                "state":"failed","actor_id":"chatgpt","delivery_id":"batch-3",
                "updated_at":"2026-12-07T03:00:01.000000Z","detail":""
            })
        );
        // Free-text evidence that quotes an address is left out while the reason stays, and a
        // record whose reason and evidence both quote one shows neither.
        let quoted_evidence = browser_delivery(
            "submitted",
            "2026-12-07T03:00:02.000000Z",
            json!({
                "actor_id":"chatgpt","delivery_id":"batch-4","event_ids":["m1"],
                "submission_evidence":"echo seen at https://chatgpt.com/c/one",
                "commit_error":"completion is still pending"
            }),
        );
        let statuses = web_model_delivery_statuses(&no_targets, &[quoted_evidence], &ids);
        assert_eq!(statuses["m1"]["detail"], "completion is still pending");
        assert!(statuses["m1"].get("submission_evidence").is_none());
        let both_quoted = browser_delivery(
            "failed",
            "2026-12-07T03:00:03.000000Z",
            json!({
                "actor_id":"chatgpt","delivery_id":"batch-5","event_ids":["m1"],
                "submission_evidence":"https://chatgpt.com/c/one",
                "error":"expected=https://chatgpt.com/c/one observed=https://chatgpt.com/"
            }),
        );
        let statuses = web_model_delivery_statuses(&no_targets, &[both_quoted], &ids);
        assert_eq!(statuses["m1"]["detail"], "");
        assert!(statuses["m1"].get("submission_evidence").is_none());
        for status in statuses.values() {
            assert!(!status.to_string().contains("://"));
        }
        // An ambiguous record shows its reason first and keeps its evidence apart.
        let statuses = web_model_delivery_statuses(&no_targets, &[held], &ids);
        assert_eq!(statuses["m1"]["state"], "ambiguous");
        assert_eq!(
            statuses["m1"]["detail"],
            "The conversation has a different unsent draft."
        );
        assert_eq!(statuses["m1"]["submission_evidence"], "composer_occupied");
        assert!(!statuses["m1"].to_string().contains("https://"));
    }

    #[test]
    fn web_model_delivery_status_closes_recovery_only_on_target_evidence() {
        let ids = ["a".to_owned(), "b".to_owned()];
        let held = |message: &str, batch: &str, ts: &str| {
            browser_delivery(
                "ambiguous",
                ts,
                json!({"actor_id":"chatgpt","delivery_id":batch,"event_ids":[message],
                    "error":"The submit could not be verified"}),
            )
        };
        let events = [
            held("a", "batch-a", "2026-12-07T03:00:00.000000Z"),
            held("b", "batch-b", "2026-12-07T03:05:00.000000Z"),
        ];
        let closed = |targets: Value| {
            let statuses = web_model_delivery_statuses(&group_with_targets(targets), &events, &ids);
            ["a", "b"].map(|id| {
                assert_eq!(
                    statuses[id]["state"], "ambiguous",
                    "the batch stays unverified"
                );
                statuses[id].get("recovery_closed") == Some(&json!(true))
            })
        };
        // The target moved on to batch B: A has nothing left to resume, B keeps its recovery.
        let moved = json!({"chatgpt":{"last_delivery_id":"batch-b",
            "last_delivery_status":"submission_ambiguous"}});
        assert_eq!(closed(moved), [true, false]);
        // B was resolved after review, and may then be blocked by a later draft or fail to open
        // its conversation under the same batch; none of these offers B a resume.
        for after_review in ["resolved", "draft_blocked", "failed"] {
            let target = json!({"chatgpt":{"last_delivery_id":"batch-b",
                "last_delivery_status":after_review}});
            assert_eq!(closed(target), [true, true], "{after_review}");
        }
        // A completion still pending can turn back into a batch waiting for review.
        let pending = json!({"chatgpt":{"last_delivery_id":"batch-b",
            "last_delivery_status":"submission_ambiguous_completion_pending"}});
        assert_eq!(closed(pending), [true, false]);
        // Without a target or a current batch there is no evidence to close either.
        assert_eq!(closed(json!({})), [false, false]);
        assert_eq!(
            closed(json!({"chatgpt":{"last_delivery_status":"resolved"}})),
            [false, false]
        );
        // Another member's target says nothing about this member's batches.
        let other =
            json!({"grok":{"last_delivery_id":"batch-x","last_delivery_status":"resolved"}});
        assert_eq!(closed(other), [false, false]);
        // A batch that is not ambiguous carries no marker.
        let submitted = browser_delivery(
            "submitted",
            "2026-12-07T03:06:00.000000Z",
            json!({"actor_id":"chatgpt","delivery_id":"batch-a","event_ids":["a"]}),
        );
        let statuses = web_model_delivery_statuses(
            &group_with_targets(json!({"chatgpt":{"last_delivery_id":"batch-b"}})),
            &[submitted],
            &ids,
        );
        assert!(statuses["a"].get("recovery_closed").is_none());
    }

    #[test]
    fn latest_runtime_delivery_state_wins_per_recipient() {
        let mut claimed = Event::new("runtime.delivery", "g_one");
        claimed.data = json!({"source_event_id":"event-1","actor_id":"peer1","state":"claimed"})
            .as_object()
            .cloned()
            .expect("data");
        let mut failed = Event::new("runtime.delivery", "g_one");
        failed.data = json!({
            "source_event_id":"event-1","actor_id":"peer1","state":"failed","reason":"gone",
            "reason_code":"agent_not_running"
        })
        .as_object()
        .cloned()
        .expect("data");
        let mut accepted = Event::new("runtime.delivery", "g_one");
        accepted.data = json!({"source_event_id":"event-1","actor_id":"peer1","state":"accepted"})
            .as_object()
            .cloned()
            .expect("data");
        let mut written = accepted.clone();
        written
            .data
            .insert("delivery_evidence".into(), json!("terminal_written"));
        // A later receipt owns the whole outcome. An accepted receipt without
        // evidence cannot borrow it from an earlier submission.
        let (statuses, _, _) =
            collect_message_outcomes(&[claimed.clone(), failed.clone(), written.clone()]);
        assert_eq!(
            statuses["event-1"]["peer1"].evidence,
            Some(DeliveryEvidence::TerminalWritten)
        );

        let (statuses, _, _) = collect_message_outcomes(&[claimed.clone(), failed.clone()]);
        assert_eq!(statuses["event-1"]["peer1"].state, "failed");
        assert_eq!(statuses["event-1"]["peer1"].reason, "gone");
        assert_eq!(
            statuses["event-1"]["peer1"].reason_code.as_deref(),
            Some("agent_not_running")
        );
        let (statuses, _, _) = collect_message_outcomes(&[claimed, failed, written, accepted]);
        assert_eq!(statuses["event-1"]["peer1"].state, "accepted");
        assert_eq!(statuses["event-1"]["peer1"].reason, "");
        assert_eq!(statuses["event-1"]["peer1"].reason_code, None);
        assert_eq!(statuses["event-1"]["peer1"].evidence, None);
    }

    #[test]
    fn status_retains_only_requested_outcomes_and_their_cancellation_receipts() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = store(&home).expect("store");
        let group = store.create("statuses", "").expect("group");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let append = |kind: &str, data: Value| {
            let mut event = Event::new(kind, &group.group_id);
            event.by = "system".into();
            event.data = data.as_object().expect("data").clone();
            ledger::append(&path, &event).expect("append");
            event.id
        };
        let wanted = append("chat.message", json!({}));
        let other = append("chat.message", json!({}));
        let outcomes = |source: &str| {
            append(
                "runtime.delivery",
                json!({"source_event_id":source,"actor_id":"peer","state":"accepted"}),
            );
            append("chat.message", json!({"reply_to":source}));
            let cancel = append(
                "chat.reply_request.cancelled",
                json!({"source_event_id":source}),
            );
            for id in [source, cancel.as_str()] {
                append(
                    "chat.cross_group_receipt",
                    json!({"transport":"connect","source_event_id":id,"status":"sent"}),
                );
            }
            append(
                "chat.cross_group_receipt",
                json!({"group_bridge_retired":true,"source_event_id":source}),
            );
            cancel
        };
        outcomes(&other);
        let wanted_cancel = outcomes(&wanted);
        StatusSnapshot::with(
            &home,
            &group.group_id,
            std::slice::from_ref(&wanted),
            |snapshot| {
                assert_eq!(snapshot.delivery_statuses.len(), 1);
                assert_eq!(
                    snapshot.delivery_statuses[&wanted]["peer"].state,
                    "accepted"
                );
                assert_eq!(snapshot.reply_positions.len(), 1);
                assert_eq!(snapshot.cancellation_positions.len(), 1);
                let position = snapshot.cancellation_positions[&wanted];
                assert_eq!(snapshot.events[position].id, wanted_cancel);
                assert!(snapshot.reply_positions[&wanted]["system"] < position);
                assert_eq!(snapshot.retired_bridge.len(), 1);
                assert!(snapshot.retired_bridge.contains(&wanted));
                assert_eq!(snapshot.connect_receipts.len(), 2);
                assert_eq!(snapshot.connect_receipts[&wanted]["state"], "sent");
                assert_eq!(snapshot.connect_receipts[&wanted_cancel]["state"], "sent");
            },
        )
        .expect("snapshot");
    }

    #[test]
    fn restricted_browser_status_keeps_state_without_diagnostics() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = store(&home).expect("store");
        let mut group = store.create("delivery views", "").expect("group");
        actors::add(&mut group, cccc_contracts::Actor::new("peer")).expect("actor");
        store.save(&group).expect("save");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let mut ids = Vec::new();
        for transport in [ledger::BROWSER_DELIVERY_TRANSPORT, "pty"] {
            let mut message = Event::new("chat.message", &group.group_id);
            message.by = "user".into();
            message.data = json!({"to":["peer"],"message_mode":"send","text":"hello"})
                .as_object()
                .expect("message")
                .clone();
            ledger::append(&path, &message).expect("append message");
            let mut receipt = Event::new("runtime.delivery", &group.group_id);
            receipt.data = json!({
                "actor_id":"peer","source_event_id":message.id,"state":"ambiguous",
                "transport":transport,"reason":"private-diagnostic-marker"
            })
            .as_object()
            .expect("receipt")
            .clone();
            ledger::append(&path, &receipt).expect("append receipt");
            ids.push(message.id);
        }
        let mut observation = Event::new("web_model.browser_delivery.ambiguous", &group.group_id);
        observation.data = json!({
            "actor_id":"peer","event_ids":[ids[0]],"delivery_id":"batch",
            "error":"private-diagnostic-marker","submission_evidence":"composer_occupied"
        })
        .as_object()
        .expect("observation")
        .clone();
        ledger::append(&path, &observation).expect("append observation");

        let original = for_events(&home, &group.group_id, &ids, false).expect("diagnostics");
        let restricted = for_events(&home, &group.group_id, &ids, true).expect("states");
        assert!(
            original[&ids[0]]
                .to_string()
                .contains("private-diagnostic-marker")
        );
        let browser = &restricted[&ids[0]];
        assert!(!browser.to_string().contains("private-diagnostic-marker"));
        assert_eq!(
            browser["obligation_status"]["peer"]["delivery_state"],
            "ambiguous"
        );
        assert_eq!(
            browser["web_model_delivery_status"]["submission_evidence"],
            "composer_occupied"
        );
        let mut other = restricted[&ids[1]].clone();
        let row = other["obligation_status"]["peer"]
            .as_object_mut()
            .expect("non-browser delivery status");
        assert_eq!(
            row.remove(ledger::BROWSER_DELIVERY_DETAILS_RESTRICTED),
            Some(json!(true))
        );
        assert_eq!(other, original[&ids[1]]);
    }

    #[test]
    fn waiting_reason_uses_current_blockers_only_for_pending_deliveries() {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        let store = store(&home).expect("store");
        let mut group = store.create("waiting", "").expect("group");
        let mut actor = cccc_contracts::Actor::new("peer");
        actor.enabled = false;
        actors::add(&mut group, actor).expect("actor");
        group.state = GroupState::Paused;
        store.save(&group).expect("save");
        let path = store.ledger_path(&group.group_id).expect("ledger");
        let cases = [
            ("send", "", None, Some("group_paused")),
            ("mail", "", None, None),
            ("send", "claimed", None, None),
            ("send", "withdrawn", None, None),
            ("send", "ambiguous", None, None),
            ("send", "failed", Some(true), Some("group_paused")),
            ("send", "failed", Some(false), None),
            ("send", "failed", None, None),
            ("send", "accepted", None, None),
            ("mail", "failed", Some(true), Some("group_paused")),
        ];
        let mut ids = Vec::new();
        for (mode, state, retryable, _) in cases {
            let mut message = Event::new("chat.message", &group.group_id);
            message.by = "user".into();
            message.data = json!({"to":["peer"],"message_mode":mode,"text":"hello"})
                .as_object()
                .expect("message")
                .clone();
            ledger::append(&path, &message).expect("append");
            ids.push(message.id.clone());
            if !state.is_empty() {
                let mut receipt = Event::new("runtime.delivery", &group.group_id);
                receipt.by = "system".into();
                receipt.data = json!({
                    "actor_id":"peer","source_event_id":message.id,"state":state,"transport":"managed_session"
                })
                .as_object()
                .expect("receipt")
                .clone();
                if let Some(retryable) = retryable {
                    receipt.data.insert("retryable".into(), json!(retryable));
                }
                if state == "accepted" {
                    receipt
                        .data
                        .insert("delivery_evidence".into(), json!("channel_accepted"));
                }
                ledger::append(&path, &receipt).expect("append receipt");
            }
        }
        let ledger_before = std::fs::read(&path).expect("ledger bytes");
        let statuses = for_events(&home, &group.group_id, &ids, false).expect("status");
        for (id, (_, state, _, waiting)) in ids.iter().zip(cases) {
            let status = &statuses[id]["obligation_status"]["peer"];
            assert_eq!(status["delivery_state"], state);
            assert_eq!(status["waiting_reason"].as_str(), waiting);
            assert_eq!(
                status["delivery_evidence"].as_str(),
                (state == "accepted").then_some("channel_accepted")
            );
        }
        group.state = GroupState::Active;
        store.save(&group).expect("active");
        let retry = &ids[5];
        let current = || {
            for_events(&home, &group.group_id, std::slice::from_ref(retry), false).expect("status")
        };
        assert_eq!(
            current()[retry]["obligation_status"]["peer"]["waiting_reason"],
            "member_disabled"
        );
        group.actors[0].enabled = true;
        store.save(&group).expect("enable");
        assert_eq!(
            current()[retry]["obligation_status"]["peer"]["waiting_reason"],
            "not_submitted"
        );
        assert_eq!(std::fs::read(&path).expect("ledger bytes"), ledger_before);

        let promoted = ids.last().expect("promoted Mail");
        let statuses = for_events(
            &home,
            &group.group_id,
            std::slice::from_ref(promoted),
            false,
        )
        .expect("before reading Mail");
        assert_eq!(
            statuses[promoted]["obligation_status"]["peer"]["waiting_reason"],
            "not_submitted"
        );
        let consumed = inbox::consume_unread(&home, &group, "peer", "peer", 20).expect("read Mail");
        assert!(
            consumed
                .messages
                .iter()
                .any(|message| &message.id == promoted)
        );
        let statuses = for_events(
            &home,
            &group.group_id,
            std::slice::from_ref(promoted),
            false,
        )
        .expect("after reading Mail");
        let status = &statuses[promoted]["obligation_status"]["peer"];
        assert_eq!(statuses[promoted]["read_status"]["peer"], true);
        assert_eq!(status["delivery_state"], "failed");
        assert!(status.get("waiting_reason").is_none());
    }

    #[test]
    fn first_reply_or_cancellation_is_terminal() {
        assert_eq!(terminal_outcome(Some(1), Some(2)), (true, false));
        assert_eq!(terminal_outcome(Some(2), Some(1)), (false, true));
        assert_eq!(terminal_outcome(Some(1), None), (true, false));
        assert_eq!(terminal_outcome(None, Some(1)), (false, true));
    }
}
