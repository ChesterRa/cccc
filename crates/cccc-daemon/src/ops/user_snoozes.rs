//! A shared Web view of the user's open work. The source of truth for
//! membership stays in the ledger and task snapshot, never in this file.

use super::{messaging, user_messages, user_steps};
use crate::dispatch::{OpError, OpResult, object, required_arg};
use cccc_contracts::DaemonRequest;
use cccc_core::{
    HomeLayout,
    context::ContextStore,
    fs,
    user_requests::{self, OpenRequestFact},
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::PathBuf};

#[derive(Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Snoozes {
    groups: BTreeMap<String, Group>,
}

#[derive(Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    requests: BTreeMap<String, DateTime<Utc>>,
    tasks: BTreeMap<String, Step>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Step {
    until: DateTime<Utc>,
    instructions: Vec<String>,
}

fn path(home: &HomeLayout) -> PathBuf {
    home.root().join("state/user_snoozes.json")
}

impl Snoozes {
    // Expire on read, persist the pruning on the next successful write only.
    pub(super) fn read(home: &HomeLayout, now: DateTime<Utc>) -> io::Result<Self> {
        let mut data: Self = match fs::read_json(&path(home)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        data.groups.retain(|_, group| {
            group.requests.retain(|_, until| *until > now);
            group.tasks.retain(|_, step| step.until > now);
            !group.requests.is_empty() || !group.tasks.is_empty()
        });
        Ok(data)
    }

    pub(super) fn group(&self, id: &str) -> Option<&Group> {
        self.groups.get(id)
    }
}

impl Group {
    pub(super) fn has_requests(&self) -> bool {
        !self.requests.is_empty()
    }

    pub(super) fn hides(&self, id: &str) -> bool {
        self.requests.contains_key(id)
    }

    // Reuse the same open facts, in ledger order, for the Now breakdown.
    pub(super) fn project(&self, row: &Value, facts: &mut Vec<OpenRequestFact>) -> Value {
        let mut items = Vec::new();
        facts.retain(|fact| {
            let Some(until) = self.requests.get(&fact.id) else {
                return true;
            };
            let mut item = json!({"kind":"request","id":fact.id,"until":until,
                "by":fact.by,"ts":fact.ts,"preview":fact.preview});
            if let Some(title) = &fact.by_title {
                item["by_title"] = json!(title);
            }
            items.push(item);
            false
        });
        let pending = row["pending"].as_u64().map(|n| n - items.len() as u64);
        let task_count = row["user_tasks"]["items"].as_array().map(|tasks| {
            let before = items.len();
            for task in tasks {
                if let Some(id) = task["task_id"].as_str()
                    && let Some(step) = self.tasks.get(id)
                    && task["user_instructions"]
                        .as_array()
                        .is_some_and(|ids| *ids == step.instructions)
                {
                    items.push(json!({"kind":"task","id":id,"until":step.until}));
                }
            }
            tasks.len() - (items.len() - before)
        });
        json!({"state":"fresh","pending":pending,"task_count":task_count,"items":items})
    }
}

pub(super) fn authorize(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &str,
) -> Result<(), OpError> {
    user_steps::require_user(request)?;
    if !user_messages::resolve(home, request)?.allows(group) {
        return Err(OpError::new("permission_denied", "group access denied"));
    }
    Ok(())
}

fn conflict() -> OpError {
    OpError::new("snooze_conflict", "This item or its snooze has changed.")
}

pub(super) fn set(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    authorize(home, request, &group_id)?;
    let id = required_arg(request, "id")?;
    let kind = required_arg(request, "kind")?;
    if request.args.keys().any(|k| {
        !matches!(
            k.as_str(),
            "group_id"
                | "by"
                | "web_reader"
                | "kind"
                | "id"
                | "duration_seconds"
                | "if_until"
                | "if_task_rev"
        )
    }) {
        return Err(OpError::invalid("user_snooze_set"));
    }
    let duration = match request.args.get("duration_seconds") {
        Some(Value::Null) => None,
        Some(v) if matches!(v.as_i64(), Some(10800 | 86400 | 172800 | 259200 | 604800)) => {
            v.as_i64().map(TimeDelta::seconds)
        }
        _ => return Err(OpError::invalid("duration_seconds")),
    };
    let expected = match request.args.get("if_until") {
        Some(Value::Null) if duration.is_some() => None,
        Some(Value::String(s)) => Some(
            s.parse::<DateTime<Utc>>()
                .map_err(|_| OpError::invalid("if_until"))?,
        ),
        _ => return Err(OpError::invalid("if_until")),
    };
    // The dispatcher's Group write keeps the target steady during the check
    // and write. No task update, answer, receipt or notification is issued.
    messaging::load(home, request)?;
    let instructions = match kind.as_str() {
        "request" if !request.args.contains_key("if_task_rev") => {
            let (_, facts) =
                user_requests::summary_with_open_facts(home, &group_id).map_err(OpError::io)?;
            if !facts.iter().any(|fact| fact.id == id) {
                return Err(conflict());
            }
            None
        }
        "task" => {
            let rev = request
                .args
                .get("if_task_rev")
                .and_then(Value::as_u64)
                .ok_or_else(|| OpError::invalid("if_task_rev"))?;
            let mut task = ContextStore::new(home.clone())
                .and_then(|s| s.user_task_items(&group_id))
                .map_err(OpError::io)?
                .into_iter()
                .find(|item| item["task_id"] == id)
                .ok_or_else(conflict)?;
            if task["rev"] != rev {
                return Err(OpError::new(
                    "task_conflict",
                    "The task revision has changed.",
                ));
            }
            Some(
                serde_json::from_value::<Vec<String>>(task["user_instructions"].take())
                    .map_err(OpError::invalid)?,
            )
        }
        _ => return Err(OpError::invalid("kind or if_task_rev")),
    };
    // Different Groups may write concurrently. Compare against the current
    // deadline under the shared file lock, including a change from another phone.
    let file = path(home);
    fs::with_exclusive_lock(&file.with_extension("lock"), || {
        let now = Utc::now();
        let mut data = Snoozes::read(home, now)?;
        let group = data.groups.entry(group_id.clone()).or_default();
        let until = duration.map(|d| now + d);
        let previous = if let Some(instructions) = instructions {
            let old = group
                .tasks
                .remove(&id)
                .filter(|step| step.instructions == instructions);
            if let Some(until) = until {
                group.tasks.insert(
                    id.clone(),
                    Step {
                        until,
                        instructions,
                    },
                );
            }
            old.map(|step| step.until)
        } else {
            let old = group.requests.remove(&id);
            if let Some(until) = until {
                group.requests.insert(id.clone(), until);
            }
            old
        };
        if previous != expected {
            return Ok(Err(conflict()));
        }
        fs::write_json_committed(&file, &data)?;
        Ok(object(
            json!({"group_id":group_id,"kind":kind,"id":id,"until":until}),
        ))
    })
    .map_err(OpError::io)?
}
