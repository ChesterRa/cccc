use super::{Event, Value, actor_add_id};
use std::collections::HashSet;
use std::ops::Range;

/// Proven periods of former Foreman service, in ledger order.
#[derive(Default)]
pub struct ForemanTenures {
    former: Vec<(Range<usize>, String)>,
    current: Option<(String, usize)>,
    joined: HashSet<String>,
    roster_may_have_changed: bool,
}

pub(super) fn legacy_visibility_edit(event: &Event) -> bool {
    event.kind == "actor.update"
        && event
            .data
            .get("patch")
            .and_then(|patch| patch.get("internal_kind"))
            .is_some()
}

impl ForemanTenures {
    pub fn from_events(events: &[Event]) -> Self {
        let mut tenures = Self::default();
        for (position, event) in events.iter().enumerate() {
            tenures.note(event, position);
        }
        tenures
    }

    pub(super) fn note(&mut self, event: &Event, position: usize) {
        match event.kind.as_str() {
            "actor.add" => {
                let Some(actor) = actor_add_id(event) else {
                    return;
                };
                self.joined.insert(actor.to_owned());
                if event
                    .data
                    .get("actor")
                    .and_then(|actor| actor.get("role"))
                    .and_then(Value::as_str)
                    == Some("foreman")
                {
                    self.current = Some((actor.to_owned(), position));
                }
            }
            "actor.remove" => {
                let removed = event.data.get("actor_id").and_then(Value::as_str);
                let removed_current = self
                    .current
                    .as_ref()
                    .is_some_and(|(actor, _)| removed == Some(actor.as_str()));
                // An Actor added after a reset or copy cannot precede the
                // initial roster. Removing one does not obscure its Foreman.
                self.roster_may_have_changed |=
                    removed_current || !removed.is_some_and(|actor| self.joined.contains(actor));
                if removed_current {
                    self.close_current(position);
                }
            }
            "actor.update" if legacy_visibility_edit(event) => {
                // A visibility edit could change the Foreman without recording
                // a successor. Keep only the portion established before it.
                self.roster_may_have_changed = true;
                self.close_current(position);
            }
            "group.foreman_change" => {
                let Some(from) = event.data.get("from").and_then(Value::as_str) else {
                    return;
                };
                let to = event.data.get("to").and_then(Value::as_str);
                if from.is_empty() || to == Some(from) {
                    return;
                }
                let start = self
                    .current
                    .take()
                    .filter(|(actor, _)| actor == from)
                    .map(|(_, start)| start)
                    .or_else(|| {
                        // Reset and copy can start with an existing roster
                        // and no Actor-add facts. Without a known join or
                        // intervening change, the first tenure starts here.
                        (!self.roster_may_have_changed && !self.joined.contains(from)).then_some(0)
                    });
                if let Some(start) = start {
                    self.former.push((start..position, from.to_owned()));
                }
                self.current = to
                    .filter(|actor| !actor.is_empty())
                    .map(|actor| (actor.to_owned(), position));
                self.roster_may_have_changed = true;
            }
            _ => {}
        }
    }

    fn close_current(&mut self, position: usize) {
        if let Some((actor, start)) = self.current.take() {
            self.former.push((start..position, actor));
        }
    }

    pub fn former_foreman_at(&self, position: usize) -> Option<&str> {
        let index = self
            .former
            .partition_point(|(range, _)| range.end <= position);
        let (range, actor) = self.former.get(index)?;
        range.contains(&position).then_some(actor.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(kind: &str, data: Value) -> Event {
        let mut event = Event::new(kind, "g_foreman");
        event.data = data.as_object().expect("event data").clone();
        event
    }

    #[test]
    fn reset_roster_retains_its_initial_tenure_when_a_new_peer_leaves() {
        let tenures = ForemanTenures::from_events(&[
            event("group.create", json!({"reset_from":"g_original"})),
            event("chat.message", json!({"to":["@peers"]})),
            event("actor.add", json!({"actor":{"id":"new","role":"peer"}})),
            event("actor.remove", json!({"actor_id":"new"})),
            event("chat.message", json!({"to":["@peers"]})),
            event("group.foreman_change", json!({"from":"lead","to":"peer"})),
        ]);
        assert_eq!(tenures.former_foreman_at(1), Some("lead"));
        assert_eq!(tenures.former_foreman_at(4), Some("lead"));
        assert_eq!(tenures.former_foreman_at(5), None);
    }

    #[test]
    fn missing_old_promotion_does_not_extend_tenure_back_to_join() {
        let tenures = ForemanTenures::from_events(&[
            event("actor.add", json!({"actor":{"id":"lead","role":"foreman"}})),
            event("actor.add", json!({"actor":{"id":"peer","role":"peer"}})),
            event("chat.message", json!({"to":["@peers"]})),
            event("actor.remove", json!({"actor_id":"lead"})),
            // A legacy removal could commit without its succession record.
            event(
                "group.foreman_change",
                json!({"from":"peer","to":"another"}),
            ),
        ]);
        assert_eq!(tenures.former_foreman_at(2), Some("lead"));
        assert_eq!(tenures.former_foreman_at(3), None);
    }
}
