//! Payload-free runtime delivery facts. These share the inbox snapshot cache,
//! but keep delivery and legacy chat.read rules separate from notice policy.
//! Like NoticeState, this metadata is O(history); Event bodies are not retained.
use super::*;
use crate::ledger::snapshot::Location;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingFilter {
    AllPending,
    UnclaimedOrUnsubmitted,
}

#[derive(Default)]
pub(super) struct DeliveryState {
    positions: HashMap<String, usize>,
    references: HashSet<String>,
    next_position: usize,
    sources: Vec<Source>,
    actors: HashMap<String, usize>,
    generations: HashMap<String, usize>,
    reads: HashMap<String, Vec<(usize, String)>>,
    latest: HashMap<String, HashMap<String, State>>,
    pub(super) foreman_tenures: ForemanTenures,
}
struct Source {
    id: String,
    position: usize,
    location: Location,
    recipients: Vec<usize>,
    mail: bool,
    notification: bool,
    foreman_only: bool,
    former_foreman_excluded: bool,
    related: Vec<String>,
}
struct State {
    state: String,
    transport: String,
    location: Location,
    // pending_sources skips malformed state records; latest_state does not.
    // The retry decision folded for this source in the current membership.
    pending: Option<(String, usize, Option<bool>)>,
}

/// Older DeepSeek workers could claim an already failed turn again, then
/// release that later claim without sending anything. Such a release does not
/// erase evidence that the original input ran. Ordinary launch or worker
/// failures remain recoverable. A new transport follows its own receipts.
pub fn delivery_retryable(event: &Event, previous: impl FnOnce() -> Option<bool>) -> Option<bool> {
    let get = |key: &str| {
        event
            .data
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let flag = event.data.get("retryable").and_then(Value::as_bool);
    if get("transport") != "deepseek" {
        return flag;
    }
    let state = get("state");
    let reason = get("reason");
    let ran = matches!(
        get("reason_code"),
        "credential_rejected" | "credential_unavailable" | "context_window_exceeded"
    ) || reason.starts_with("Internal error: turn failed: ")
        || matches!(
            reason,
            "DeepSeek ACP turn timed out" | "DeepSeek ACP turn failed"
        );
    if (state == "failed" && ran)
        || (matches!(state, "failed" | "claimed") && previous() == Some(false))
    {
        return Some(false);
    }
    flag
}

impl DeliveryState {
    fn reference_ids(event: &Event) -> Vec<String> {
        match event.kind.as_str() {
            "chat.read" => event
                .data
                .get("event_id")
                .and_then(Value::as_str)
                .map(|id| vec![id.to_owned()])
                .unwrap_or_default(),
            "system.notify" => [
                event.data.get("event_id"),
                event.data.get("related_event_id"),
                event.data.get("context").and_then(|v| v.get("event_id")),
            ]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
            _ => Vec::new(),
        }
    }
    pub fn remember_references(&mut self, event: &Event) {
        self.references.extend(Self::reference_ids(event));
    }
    pub fn can_append(&self, event: &Event) -> bool {
        // Multiple changes can restore the same roster before the next read.
        // Rebuild the historical role decisions even if current routing matches.
        !matches!(event.kind.as_str(), "actor.remove" | "group.foreman_change")
            && !foreman::legacy_visibility_edit(event)
            && Self::reference_ids(event)
                .iter()
                .all(|id| self.positions.contains_key(id) || self.references.contains(id))
    }
    pub fn note(&mut self, group: &GroupDoc, event: &Event, location: Location) {
        let position = self.next_position;
        self.next_position += 1;
        let mode = event.data.get("message_mode").and_then(Value::as_str);
        let notification = event.kind == "system.notify";
        let source = notification
            || (event.kind == "chat.message"
                && matches!(mode, Some("mail" | "send" | "request_reply")));
        if self.references.contains(&event.id) {
            self.positions.entry(event.id.clone()).or_insert(position);
        }
        if let Some(actor) = actor_add_id(event) {
            self.generations.insert(actor.to_owned(), position);
        }
        if source {
            if self.actors.is_empty() {
                self.actors.extend(
                    group
                        .actors
                        .iter()
                        .enumerate()
                        .map(|(index, actor)| (actor.id.clone(), index)),
                );
            }
            let targeted_notice = is_targeted_prompt(event);
            let recipients = group
                .actors
                .iter()
                .enumerate()
                .filter(|(_, actor)| {
                    event.by != actor.id
                        && if targeted_notice {
                            event.data.get("target_actor_id").and_then(Value::as_str)
                                == Some(actor.id.as_str())
                        } else {
                            is_for_actor(group, event, &actor.id)
                        }
                })
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            if !recipients.is_empty() {
                self.sources.push(Source {
                    id: event.id.clone(),
                    position,
                    location,
                    recipients,
                    mail: !notification && mode == Some("mail"),
                    notification,
                    foreman_only: is_foreman_only_delivery(event),
                    former_foreman_excluded: self
                        .foreman_tenures
                        .former_foreman_at(position)
                        .is_some_and(|foreman| is_peer_only_delivery(event, foreman)),
                    related: if notification {
                        Self::reference_ids(event)
                    } else {
                        Vec::new()
                    },
                });
            }
        }
        if event.kind == "chat.read" {
            if let (Some(actor), Some(target)) = (
                event.data.get("actor_id").and_then(Value::as_str),
                event.data.get("event_id").and_then(Value::as_str),
            ) {
                self.reads
                    .entry(actor.to_owned())
                    .or_default()
                    .push((position, target.to_owned()));
            }
        } else if event.kind == "runtime.delivery"
            && let (Some(actor), Some(source)) = (
                event.data.get("actor_id").and_then(Value::as_str),
                event.data.get("source_event_id").and_then(Value::as_str),
            )
        {
            // latest_state/claim historically include pre-readd delivery facts.
            // pending() applies the actor generation boundary separately.
            let states = self.latest.entry(actor.to_owned()).or_default();
            let previous = || {
                states
                    .get(source)
                    .filter(|s| s.transport == "deepseek")
                    .and_then(|s| s.pending.as_ref())
                    .filter(|(_, pos, _)| {
                        self.generations
                            .get(actor)
                            .is_none_or(|boundary| pos > boundary)
                    })
                    .and_then(|(_, _, flag)| *flag)
            };
            let pending = event
                .data
                .get("state")
                .and_then(Value::as_str)
                .map(|state| {
                    (
                        state.to_owned(),
                        position,
                        delivery_retryable(event, previous),
                    )
                })
                .or_else(|| states.get(source).and_then(|state| state.pending.clone()));
            states.insert(
                source.to_owned(),
                State {
                    state: event
                        .data
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    transport: event
                        .data
                        .get("transport")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    location,
                    pending,
                },
            );
        }
    }
    pub fn latest(&self, actor: &str, source: &str) -> Option<(String, String)> {
        self.latest
            .get(actor)
            .and_then(|states| states.get(source))
            .map(|state| (state.state.clone(), state.transport.clone()))
    }
    pub fn latest_location(&self, actor: &str, source: &str) -> Option<Location> {
        self.latest
            .get(actor)?
            .get(source)
            .map(|state| state.location)
    }
    pub fn foreman_closed_elsewhere(&self, actor: &str, source: &str) -> bool {
        // An existing attempt for this recipient, including an explicit
        // handoff, keeps its normal delivery rules.
        if self
            .latest
            .get(actor)
            .and_then(|states| states.get(source))
            .is_some_and(|state| state.pending.is_some())
        {
            return false;
        }
        self.latest.iter().any(|(other, states)| {
            other != actor
                && states
                    .get(source)
                    .and_then(|state| state.pending.as_ref())
                    .is_some_and(|(state, _, retryable)| foreman_delivery_closed(state, *retryable))
        })
    }
    /// Whether the actor's current delivery of this source failed after using
    /// up its automatic retries, so that only an explicit request may retry it.
    pub fn retry_closed(&self, actor: &str, source: &str) -> bool {
        let generation = self.generations.get(actor).copied();
        self.latest
            .get(actor)
            .and_then(|states| states.get(source))
            .and_then(|state| state.pending.as_ref())
            .is_some_and(|(state, position, retryable)| {
                state == "failed"
                    && *retryable == Some(false)
                    && generation.is_none_or(|generation| *position > generation)
            })
    }
    /// Whether the actor's current delivery of this source ended with a
    /// confirmed pre-submission failure (`failed` with `retryable: true`).
    pub fn is_unsubmitted(&self, actor: &str, source: &str) -> bool {
        let generation = self.generations.get(actor).copied();
        self.latest
            .get(actor)
            .and_then(|states| states.get(source))
            .and_then(|state| state.pending.as_ref())
            .is_some_and(|(state, position, retryable)| {
                state == "failed"
                    && *retryable == Some(true)
                    && generation.is_none_or(|generation| *position > generation)
            })
    }
    pub fn source_position(&self, id: &str) -> Option<usize> {
        self.sources
            .iter()
            .find(|source| source.id == id)
            .map(|source| source.position)
    }
    pub fn pending(
        &self,
        group: &GroupDoc,
        actor: &str,
        limit: usize,
        filter: PendingFilter,
        range: std::ops::RangeInclusive<usize>,
    ) -> Vec<Location> {
        let Some(actor_index) = self.actors.get(actor) else {
            return Vec::new();
        };
        let external_session =
            find(group, actor).is_some_and(|actor| !actor.external_session_id.is_empty());
        let states = self.latest.get(actor);
        let generation = self.generations.get(actor).copied();
        let current = |position: usize| generation.is_none_or(|generation| position > generation);
        let watermark = self
            .reads
            .get(actor)
            .into_iter()
            .flatten()
            .filter(|(position, _)| current(*position))
            .filter_map(|(read, target)| {
                self.positions
                    .get(target)
                    .copied()
                    .filter(|target| current(*target) && target <= read)
            })
            .max();
        let start = self
            .sources
            .partition_point(|source| source.position < *range.start());
        self.sources[start..]
            .iter()
            .take_while(|source| source.position <= *range.end())
            .filter(|source| current(source.position) && source.recipients.contains(actor_index))
            .filter(|source| {
                let has_record = states.is_some_and(|states| states.contains_key(&source.id));
                let (state, retryable) = states
                    .and_then(|states| states.get(&source.id))
                    .and_then(|state| state.pending.as_ref())
                    .filter(|(_, position, _)| current(*position))
                    .map(|(state, _, retryable)| (state.as_str(), *retryable))
                    .unwrap_or(("", None));
                let failed = state == "failed";
                let retry = failed && retryable == Some(true);
                if filter == PendingFilter::UnclaimedOrUnsubmitted && has_record && !retry {
                    return false;
                }
                if matches!(state, "accepted" | "ambiguous" | "withdrawn")
                    || (failed && retryable == Some(false))
                    || (external_session && failed && !retry)
                    || (source.mail && state != "claimed" && !retry)
                {
                    return false;
                }
                if state.is_empty()
                    && source.former_foreman_excluded
                    && self.foreman_tenures.former_foreman_at(source.position) == Some(actor)
                {
                    return false;
                }
                if source.notification
                    && let Some(watermark) = watermark
                    && (source.position <= watermark
                        || source.related.iter().any(|id| {
                            self.positions.get(id).is_some_and(|position| {
                                current(*position) && *position <= watermark
                            })
                        }))
                {
                    return false;
                }
                !source.foreman_only || !self.foreman_closed_elsewhere(actor, &source.id)
            })
            .take(limit.max(1))
            .map(|source| source.location)
            .collect()
    }
}
