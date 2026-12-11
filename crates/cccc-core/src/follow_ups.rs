//! Follow-up sequences in one Group: a projection of the append-only ledger,
//! in the pattern of `user_requests`, with no state file of its own.
//!
//! A sequence starts with a `chat.message` whose data carries `follow_ups`,
//! the later parts. That message is part 1. A later part exists in the ledger
//! only once it is released: a `chat.message` from the same sender with
//! `follow_up_of` (the first message's id) and `part`. So a part that is in
//! the ledger has been released, and replaying the ledger after a restart
//! cannot release it a second time.
//!
//! Part `k + 1` is releasable when all of these hold:
//! - the recipient's part `k` is in `delivered` (a runtime fact the caller
//!   supplies; it is not a ledger event);
//! - the recipient replied to part `k` (`reply_to`) and the first qualifying
//!   reply passed the next part's `stop_if` and `only_if`;
//! - the sequence was not stopped or cancelled.
//!
//! Replies from anyone but the recipient, replies to an older part and
//! replies after the first qualifying one are ignored, so a redelivered or
//! duplicated reply never releases twice. A reply that fails `only_if` leaves
//! the sequence paused: a later reply may still qualify. A reply that matches
//! `stop_if` ends it. A cancellation of any part ends it.
//!
//! The functions here are pure: `now` and `delivered` are arguments.

use cccc_contracts::Event;
use cccc_contracts::follow_ups::FollowUpPart;
use cccc_contracts::message::MessageMode;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The latest part has not been delivered, so the barrier is closed.
    Held,
    /// Delivered, and no reply to it yet.
    WaitReply,
    /// Replied, but no reply passed `only_if` yet.
    Paused,
    /// A qualifying reply arrived and the next part is due for release.
    Ready,
    /// The final part was released.
    Completed,
    Stopped,
    Cancelled,
}

/// A part that is due: the caller appends it to the ledger as a `chat.message`
/// from `by` to `to`, with `follow_up_of = sequence_id` and `part`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub sequence_id: String,
    pub part: u32,
    pub text: String,
    pub by: String,
    pub to: String,
    /// The final part carries the sender's requested mode; earlier parts do not.
    pub message_mode: MessageMode,
    /// The recipient's reply that released it.
    pub after_reply: String,
}

/// A sequence still waiting for a reply past the deadline of its next part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stall {
    pub sequence_id: String,
    /// The part whose reply is overdue.
    pub waiting_on_part: u32,
    pub sender: String,
}

struct Sequence {
    sender: String,
    recipient: String,
    /// Parts 2..=N: `later[k - 2]` is part `k`.
    later: Vec<FollowUpPart>,
    final_mode: MessageMode,
    /// Event id and release time of each part that is in the ledger, by part.
    released: Vec<(String, Option<DateTime<Utc>>)>,
    qualified: Option<String>,
    replied: bool,
    stopped: bool,
    cancelled: bool,
}

impl Sequence {
    fn current(&self) -> u32 {
        u32::try_from(self.released.len()).unwrap_or(u32::MAX)
    }

    fn total(&self) -> u32 {
        u32::try_from(self.later.len() + 1).unwrap_or(u32::MAX)
    }

    fn open(&self) -> bool {
        !self.stopped && !self.cancelled && self.current() < self.total()
    }

    /// The definition of the part that follows the current one.
    fn next_definition(&self) -> Option<&FollowUpPart> {
        self.later.get(self.released.len().checked_sub(1)?)
    }

    fn current_id(&self) -> Option<&str> {
        self.released.last().map(|(id, _)| id.as_str())
    }
}

#[derive(Default)]
pub struct FollowUps {
    sequences: HashMap<String, Sequence>,
    /// Every part's event id, to its sequence and part.
    part_of: HashMap<String, (String, u32)>,
}

fn parse_time(ts: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

fn text_of(event: &Event) -> &str {
    event.data.get("text").and_then(Value::as_str).unwrap_or("")
}

fn contains(reply: &str, needle: &str) -> bool {
    reply.to_lowercase().contains(&needle.to_lowercase())
}

impl FollowUps {
    /// Rebuild from a ledger, oldest first. The same events always give the
    /// same projection.
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a Event>) -> Self {
        let mut projection = Self::default();
        for event in events {
            projection.note(event);
        }
        projection
    }

    /// Fold one ledger event, in ledger order.
    pub fn note(&mut self, event: &Event) {
        match event.kind.as_str() {
            "chat.message" => self.note_message(event),
            "chat.reply_request.cancelled" => {
                let named = event
                    .data
                    .get("source_event_id")
                    .and_then(Value::as_str)
                    .and_then(|id| self.part_of.get(id));
                if let Some((sequence, _)) = named.cloned()
                    && let Some(sequence) = self.sequences.get_mut(&sequence)
                {
                    sequence.cancelled = true;
                }
            }
            _ => {}
        }
    }

    fn note_message(&mut self, event: &Event) {
        if let Some(later) = event
            .data
            .get("follow_ups")
            .filter(|value| value.is_array())
        {
            self.start(event, later);
            return;
        }
        if let (Some(sequence), Some(part)) = (
            event.data.get("follow_up_of").and_then(Value::as_str),
            event.data.get("part").and_then(Value::as_u64),
        ) {
            self.release(event, sequence, part);
            return;
        }
        if let Some(parent) = event.data.get("reply_to").and_then(Value::as_str) {
            self.reply(event, parent);
        }
    }

    fn start(&mut self, event: &Event, later: &Value) {
        let Ok(later) = cccc_contracts::follow_ups::parse(Some(later)) else {
            return;
        };
        let recipient = match event
            .data
            .get("to")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
        {
            Some([Value::String(one)]) => one.clone(),
            _ => return,
        };
        if later.is_empty() || self.sequences.contains_key(&event.id) {
            return;
        }
        let final_mode = event
            .data
            .get("follow_up_final_mode")
            .and_then(|mode| serde_json::from_value(mode.clone()).ok())
            .unwrap_or(MessageMode::Send);
        self.part_of.insert(event.id.clone(), (event.id.clone(), 1));
        self.sequences.insert(
            event.id.clone(),
            Sequence {
                sender: event.by.clone(),
                recipient,
                later,
                final_mode,
                released: vec![(event.id.clone(), parse_time(&event.ts))],
                qualified: None,
                replied: false,
                stopped: false,
                cancelled: false,
            },
        );
    }

    fn release(&mut self, event: &Event, sequence: &str, part: u64) {
        let Some(found) = self.sequences.get_mut(sequence) else {
            return;
        };
        // Only the sender releases, only the next part, and only once.
        if event.by != found.sender
            || part != u64::from(found.current()) + 1
            || !found.open()
            || found.qualified.is_none()
        {
            return;
        }
        found
            .released
            .push((event.id.clone(), parse_time(&event.ts)));
        found.qualified = None;
        found.replied = false;
        self.part_of
            .insert(event.id.clone(), (sequence.to_owned(), found.current()));
    }

    fn reply(&mut self, event: &Event, parent: &str) {
        let Some((sequence, part)) = self.part_of.get(parent).cloned() else {
            return;
        };
        let Some(found) = self.sequences.get_mut(&sequence) else {
            return;
        };
        if event.by != found.recipient
            || part != found.current()
            || !found.open()
            || found.qualified.is_some()
        {
            return;
        }
        found.replied = true;
        let Some(next) = found.next_definition() else {
            return;
        };
        let reply = text_of(event);
        let stop = next
            .stop_if
            .as_deref()
            .is_some_and(|needle| contains(reply, needle));
        let pass = next
            .only_if
            .as_deref()
            .is_none_or(|needle| contains(reply, needle));
        if stop {
            found.stopped = true;
        } else if pass {
            found.qualified = Some(event.id.clone());
        }
    }

    pub fn status(&self, sequence_id: &str, delivered: &HashSet<String>) -> Option<Status> {
        let found = self.sequences.get(sequence_id)?;
        Some(if found.cancelled {
            Status::Cancelled
        } else if found.stopped {
            Status::Stopped
        } else if found.current() >= found.total() {
            Status::Completed
        } else if !found.current_id().is_some_and(|id| delivered.contains(id)) {
            Status::Held
        } else if found.qualified.is_some() {
            Status::Ready
        } else if found.replied {
            Status::Paused
        } else {
            Status::WaitReply
        })
    }

    /// The parts due now, at most one per sequence, in no particular order.
    pub fn next_release(&self, delivered: &HashSet<String>) -> Vec<Release> {
        let mut due = Vec::new();
        for (id, found) in &self.sequences {
            let (Some(after), Some(next)) = (&found.qualified, found.next_definition()) else {
                continue;
            };
            if !found.open()
                || !found
                    .current_id()
                    .is_some_and(|part| delivered.contains(part))
            {
                continue;
            }
            let part = found.current() + 1;
            due.push(Release {
                sequence_id: id.clone(),
                part,
                text: next.text.clone(),
                by: found.sender.clone(),
                to: found.recipient.clone(),
                message_mode: if part == found.total() {
                    found.final_mode
                } else {
                    MessageMode::Send
                },
                after_reply: after.clone(),
            });
        }
        due
    }

    /// Sequences whose awaited reply is past the next part's `timeout_secs`,
    /// counted from the release of the part being answered. A caller wakes the
    /// sender once per (`sequence_id`, `waiting_on_part`).
    pub fn stalled(&self, now: DateTime<Utc>) -> Vec<Stall> {
        let mut out = Vec::new();
        for (id, found) in &self.sequences {
            if !found.open() || found.qualified.is_some() {
                continue;
            }
            let Some(secs) = found.next_definition().and_then(|next| next.timeout_secs) else {
                continue;
            };
            let Some(Some(at)) = found.released.last().map(|(_, at)| *at) else {
                continue;
            };
            let Ok(secs) = i64::try_from(secs) else {
                continue;
            };
            if now >= at + Duration::seconds(secs) {
                out.push(Stall {
                    sequence_id: id.clone(),
                    waiting_on_part: found.current(),
                    sender: found.sender.clone(),
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: &str = "2030-01-01T00:00:00Z";

    fn message(id: &str, by: &str, ts: &str, data: Value) -> Event {
        let mut event = Event::new("chat.message", "g_test");
        event.id = id.into();
        event.ts = ts.into();
        event.by = by.into();
        event.data = data.as_object().cloned().unwrap_or_default();
        event
    }

    fn first(parts: Value) -> Event {
        message(
            "p1",
            "alice",
            T0,
            json!({"text": "one", "to": ["bob"], "message_mode": "send", "follow_ups": parts,
                   "follow_up_final_mode": "request_reply"}),
        )
    }

    fn reply(id: &str, by: &str, to: &str, text: &str) -> Event {
        message(
            id,
            by,
            T0,
            json!({"text": text, "to": ["alice"], "reply_to": to}),
        )
    }

    fn released(id: &str, part: u32) -> Event {
        message(
            id,
            "alice",
            T0,
            json!({"text": "later", "to": ["bob"], "follow_up_of": "p1", "part": part}),
        )
    }

    fn delivered(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn fold(events: &[Event]) -> FollowUps {
        FollowUps::from_events(events)
    }

    #[test]
    fn nothing_is_due_until_part_one_is_delivered_and_answered() {
        let events = [first(json!(["two"])), reply("r1", "bob", "p1", "done")];
        let projection = fold(&events);
        assert!(projection.next_release(&delivered(&[])).is_empty());
        assert_eq!(projection.status("p1", &delivered(&[])), Some(Status::Held));
        let due = projection.next_release(&delivered(&["p1"]));
        assert_eq!(due.len(), 1);
        assert_eq!((due[0].part, due[0].text.as_str()), (2, "two"));
        assert_eq!(due[0].after_reply, "r1");
        assert_eq!(
            projection.status("p1", &delivered(&["p1"])),
            Some(Status::Ready)
        );
    }

    #[test]
    fn no_reply_waits() {
        let projection = fold(&[first(json!(["two"]))]);
        assert!(projection.next_release(&delivered(&["p1"])).is_empty());
        assert_eq!(
            projection.status("p1", &delivered(&["p1"])),
            Some(Status::WaitReply)
        );
    }

    #[test]
    fn wrong_replier_wrong_parent_and_early_reply_do_not_release() {
        let events = [
            first(json!(["two"])),
            reply("r1", "carol", "p1", "done"),
            reply("r2", "bob", "other", "done"),
        ];
        assert!(fold(&events).next_release(&delivered(&["p1"])).is_empty());
        // A reply that lands before delivery is kept and releases at delivery.
        let events = [first(json!(["two"])), reply("r3", "bob", "p1", "done")];
        let projection = fold(&events);
        assert!(projection.next_release(&delivered(&[])).is_empty());
        assert_eq!(projection.next_release(&delivered(&["p1"])).len(), 1);
    }

    #[test]
    fn a_duplicate_reply_and_a_replayed_release_never_double_fire() {
        let events = [
            first(json!(["two", "three"])),
            reply("r1", "bob", "p1", "done"),
            reply("r1b", "bob", "p1", "done again"),
            released("p2", 2),
            released("p2-again", 2),
        ];
        let projection = fold(&events);
        let ids = delivered(&["p1", "p2"]);
        assert!(projection.next_release(&ids).is_empty());
        assert_eq!(projection.status("p1", &ids), Some(Status::WaitReply));
        // The second reply to part 2 releases part 3, the final part.
        let mut events = events.to_vec();
        events.push(reply("r2", "bob", "p2", "ok"));
        let due = fold(&events).next_release(&ids);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].part, 3);
        assert_eq!(due[0].message_mode, MessageMode::RequestReply);
    }

    #[test]
    fn a_release_without_a_qualifying_reply_is_ignored() {
        let projection = fold(&[first(json!(["two"])), released("p2", 2)]);
        assert_eq!(
            projection.status("p1", &delivered(&["p1"])),
            Some(Status::WaitReply)
        );
    }

    #[test]
    fn only_the_final_part_carries_the_requested_mode() {
        let events = [
            first(json!(["two", "three"])),
            reply("r1", "bob", "p1", "go"),
        ];
        let due = fold(&events).next_release(&delivered(&["p1"]));
        assert_eq!(due[0].message_mode, MessageMode::Send);
    }

    #[test]
    fn only_if_pauses_until_a_reply_qualifies() {
        let events = [
            first(json!([{"text": "two", "only_if": "GREEN"}])),
            reply("r1", "bob", "p1", "still red"),
        ];
        let ids = delivered(&["p1"]);
        let projection = fold(&events);
        assert_eq!(projection.status("p1", &ids), Some(Status::Paused));
        assert!(projection.next_release(&ids).is_empty());
        let mut events = events.to_vec();
        events.push(reply("r2", "bob", "p1", "now green"));
        let projection = fold(&events);
        assert_eq!(projection.next_release(&ids)[0].after_reply, "r2");
    }

    #[test]
    fn stop_if_ends_the_sequence() {
        let events = [
            first(json!([{"text": "two", "stop_if": "abort"}])),
            reply("r1", "bob", "p1", "please ABORT"),
            reply("r2", "bob", "p1", "fine"),
        ];
        let ids = delivered(&["p1"]);
        let projection = fold(&events);
        assert_eq!(projection.status("p1", &ids), Some(Status::Stopped));
        assert!(projection.next_release(&ids).is_empty());
    }

    #[test]
    fn cancel_fences_every_later_part() {
        let mut cancel = Event::new("chat.reply_request.cancelled", "g_test");
        cancel.data = json!({"source_event_id": "p1"})
            .as_object()
            .cloned()
            .unwrap_or_default();
        let events = [
            first(json!(["two"])),
            reply("r1", "bob", "p1", "go"),
            cancel,
        ];
        let ids = delivered(&["p1"]);
        let projection = fold(&events);
        assert_eq!(projection.status("p1", &ids), Some(Status::Cancelled));
        assert!(projection.next_release(&ids).is_empty());
    }

    #[test]
    fn the_last_released_part_completes_the_sequence() {
        let events = [
            first(json!(["two"])),
            reply("r1", "bob", "p1", "go"),
            released("p2", 2),
        ];
        let ids = delivered(&["p1", "p2"]);
        let projection = fold(&events);
        assert_eq!(projection.status("p1", &ids), Some(Status::Completed));
        assert!(projection.next_release(&ids).is_empty());
    }

    #[test]
    fn a_timeout_wakes_the_sender_until_the_reply_arrives() {
        let events = [first(json!([{"text": "two", "timeout_secs": 60}]))];
        let projection = fold(&events);
        let early = parse_time("2030-01-01T00:00:59Z").expect("time");
        let late = parse_time("2030-01-01T00:01:00Z").expect("time");
        assert!(projection.stalled(early).is_empty());
        let stalls = projection.stalled(late);
        assert_eq!(stalls.len(), 1);
        assert_eq!(
            (stalls[0].waiting_on_part, stalls[0].sender.as_str()),
            (1, "alice")
        );
        let mut events = events.to_vec();
        events.push(reply("r1", "bob", "p1", "go"));
        assert!(fold(&events).stalled(late).is_empty());
    }

    #[test]
    fn rebuilding_from_the_same_ledger_gives_the_same_projection() {
        let events = [
            first(json!(["two", "three"])),
            reply("r1", "bob", "p1", "go"),
            released("p2", 2),
        ];
        let ids = delivered(&["p1", "p2"]);
        let a = fold(&events);
        let b = fold(&events);
        assert_eq!(a.status("p1", &ids), b.status("p1", &ids));
        assert_eq!(a.next_release(&ids), b.next_release(&ids));
    }

    #[test]
    fn malformed_or_multi_recipient_starts_are_ignored() {
        let mut two = first(json!(["x"]));
        two.data.insert("to".into(), json!(["bob", "carol"]));
        let mut bad = first(json!([{"text": "x", "unknown": 1}]));
        bad.id = "p9".into();
        let projection = fold(&[two, bad]);
        assert!(projection.status("p1", &delivered(&[])).is_none());
        assert!(projection.status("p9", &delivered(&[])).is_none());
    }
}
