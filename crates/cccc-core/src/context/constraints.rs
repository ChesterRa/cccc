//! One ordered list in the brief. Its revision and provenance share the
//! atomic context.yaml write, but the source message IDs are never public.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;

const STATE: &str = "constraint_state";
const KEEP: &str = "coordination.constraint.keep";
const DROP: &str = "coordination.constraint.drop";

/// Observations ride on existing reads only. In particular an older daemon
/// must never treat private MCP metadata as part of a message or task.
pub fn observes_constraint_tools(op: &str) -> bool {
    matches!(
        op,
        "capability_state"
            | "context_get"
            | "message_history"
            | "task_list"
            | "inbox_read"
            | "inbox_peek"
    )
}

/// A relayed message can still have "user" as its local author. It is not
/// a direct instruction from the person controlling this Group.
pub fn is_direct_user_message(event: &cccc_contracts::Event) -> bool {
    event.kind == "chat.message"
        && event.by == "user"
        && ![
            "src_group_id",
            "src_event_id",
            "src_instance_id",
            "dst_group_id",
            "transport",
            "origin",
        ]
        .iter()
        .any(|key| {
            event
                .data
                .get(*key)
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty())
        })
}

pub fn is_single_constraint(op: &Map<String, Value>) -> bool {
    matches!(op.get("op").and_then(Value::as_str), Some(KEEP | DROP))
}

pub fn is_constraint_write(op: &Map<String, Value>) -> bool {
    is_single_constraint(op)
        || (op.get("op").and_then(Value::as_str) == Some("coordination.brief.update")
            && op.contains_key("constraints"))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConstraintState {
    revision: u64,
    entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sources: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    retired: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recorded_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recorded_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<Predecessor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Predecessor {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
}

impl Entry {
    fn new(by: &str, now: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            recorded_by: Some(by.to_owned()),
            recorded_at: Some(now.to_owned()),
            ..Self::default()
        }
    }
}

impl ConstraintState {
    pub(super) fn load(
        context: &Map<String, Value>,
        coordination: &Map<String, Value>,
    ) -> io::Result<Self> {
        let count = coordination
            .get("brief")
            .and_then(|brief| brief["constraints"].as_array())
            .map_or(0, Vec::len);
        let Some(stored) = context.get(STATE) else {
            // Before the first edit these slots are stable and cost no write.
            // Subsequent edits persist any that survive and never issue them again.
            return Ok(Self {
                entries: (0..count)
                    .map(|i| Entry {
                        id: format!("original-{i}"),
                        ..Entry::default()
                    })
                    .collect(),
                ..Self::default()
            });
        };
        let state: Self = serde_json::from_value(stored.clone()).map_err(io::Error::other)?;
        let keys = state
            .entries
            .iter()
            .map(|entry| &entry.id)
            .collect::<BTreeSet<_>>();
        if state.entries.len() != count
            || keys.len() != count
            || keys.iter().any(|id| id.is_empty())
            || state.sources.keys().any(|id| !keys.contains(id))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid constraint metadata",
            ));
        }
        Ok(state)
    }

    pub(super) fn store(&self, payload: &mut Value) {
        if self.revision != 0 {
            payload[STATE] = json!(self);
        }
    }

    /// The same constraints and dates, for a Group without the messages they came from.
    pub(super) fn without_messages(self) -> Self {
        Self {
            sources: BTreeMap::new(),
            retired: BTreeSet::new(),
            ..self
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn project(&self, coordination: &mut Map<String, Value>) {
        coordination.insert("constraints_rev".into(), self.revision.into());
        coordination.insert("constraint_meta".into(), json!(self.entries));
    }

    pub fn sources(&self) -> &BTreeMap<String, String> {
        &self.sources
    }

    pub fn retired(&self, event_id: &str) -> bool {
        self.retired.contains(event_id)
    }

    fn check_revision(&self, op: &Map<String, Value>) -> io::Result<()> {
        let expected = op
            .get("constraints_rev")
            .and_then(Value::as_u64)
            .ok_or_else(|| io::Error::other("constraints_rev is required"))?;
        if expected != self.revision {
            return Err(io::Error::other("version_conflict"));
        }
        Ok(())
    }

    fn position(&self, op: &Map<String, Value>, key: &str) -> io::Result<usize> {
        let id = op
            .get(key)
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| io::Error::other(format!("{key} is required")))?;
        self.entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| io::Error::other("version_conflict"))
    }

    pub(super) fn apply(
        &mut self,
        brief: &mut Map<String, Value>,
        op: &Map<String, Value>,
        by: &str,
        now: &str,
    ) -> io::Result<()> {
        let lines = brief
            .entry("constraints")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| io::Error::other("invalid brief"))?;
        let name = op.get("op").and_then(Value::as_str);
        if name == Some(KEEP) {
            let text = op
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| io::Error::other("text is required"))?;
            let mut entry = Entry::new(by, now);
            // Added only after the daemon resolves the message in this Group.
            if let Some(source) = op.get("event_id").and_then(Value::as_str) {
                let time = op
                    .get("_source_at")
                    .and_then(Value::as_str)
                    .ok_or_else(|| io::Error::other("event_id is required"))?;
                entry.source_at = Some(time.to_owned());
                self.sources.insert(entry.id.clone(), source.into());
            }
            if op.contains_key("replaces") {
                if op.contains_key("constraints_rev") {
                    return Err(io::Error::other("invalid_args"));
                }
                let i = self.position(op, "replaces")?;
                let old = &self.entries[i];
                entry.replaces = Some(Predecessor {
                    id: old.id.clone(),
                    date: old.source_at.clone().or_else(|| old.recorded_at.clone()),
                });
                self.entries[i] = entry;
                lines[i] = text.into();
            } else {
                self.check_revision(op)?;
                self.entries.push(entry);
                lines.push(text.into());
            }
        } else if name == Some(DROP) {
            let i = self.position(op, "constraint_id")?;
            self.entries.remove(i);
            lines.remove(i);
        } else {
            // Existing whole-list writers need no new field to edit the brief.
            if op.contains_key("constraints_rev") {
                self.check_revision(op)?;
            }
            let next = op
                .get("constraints")
                .and_then(Value::as_array)
                .filter(|items| items.iter().all(Value::is_string))
                .ok_or_else(|| io::Error::other("invalid brief"))?;
            if lines == next {
                return Ok(());
            }
            // Match duplicate texts in their original order, including whitespace.
            let mut prior = HashMap::<&str, Vec<Entry>>::new();
            for (line, entry) in lines.iter().zip(self.entries.drain(..)).rev() {
                if let Some(line) = line.as_str() {
                    prior.entry(line).or_default().push(entry);
                }
            }
            self.entries = next
                .iter()
                .map(|line| {
                    line.as_str()
                        .and_then(|s| prior.get_mut(s))
                        .and_then(Vec::pop)
                        .unwrap_or_else(|| Entry::new(by, now))
                })
                .collect();
            lines.clone_from(next);
        }
        let current = self
            .entries
            .iter()
            .map(|entry| &entry.id)
            .collect::<BTreeSet<_>>();
        self.sources.retain(|id, source| {
            if current.contains(id) {
                return true;
            }
            if by == "user" || is_single_constraint(op) {
                self.retired.insert(source.clone());
            }
            false
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| io::Error::other("version_conflict"))?;
        Ok(())
    }
}

/// Only source links and withdrawals are local. Preserve the public list and
/// its IDs and dates. Apply this at both ends of a Group copy.
pub(crate) fn without_constraint_sources(data: &mut Vec<u8>) -> io::Result<()> {
    let mut payload: Value = serde_yaml::from_slice(data).map_err(io::Error::other)?;
    if let Some(state) = payload.get_mut(STATE).and_then(Value::as_object_mut) {
        state.remove("sources");
        state.remove("retired");
        *data = serde_yaml::to_string(&payload)
            .map_err(io::Error::other)?
            .into_bytes();
    }
    Ok(())
}
