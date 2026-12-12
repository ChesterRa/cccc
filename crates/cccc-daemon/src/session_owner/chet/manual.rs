//! Generation-local manual investigations share the same lifecycle projection
//! on the original Web connection and in the retained Chet session.
use crate::ops::codex_voice_lifecycle::{AnalystCompletionSource, AnalystLifecycleEvent};
use anyhow::{Result, bail, ensure};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ManualAnalystTask {
    pub id: String,
    pub text: String,
    pub call_generation: Option<String>,
    pub status: String,
    pub result: String,
    pub error: String,
    #[serde(skip)]
    turn_id: String,
    #[serde(skip)]
    pub projected: bool,
}

const RECENT_COMPLETED_TASKS: usize = 8;
const MAX_MANUAL_TASK_RECORDS: usize = 64;

pub fn terminal(status: &str) -> bool {
    !matches!(status, "queued" | "working")
}

pub fn prune(tasks: &mut Vec<ManualAnalystTask>) {
    let disposable = |task: &&ManualAnalystTask| {
        terminal(&task.status) && (task.call_generation.is_none() || task.projected)
    };
    while tasks.iter().filter(disposable).count() > RECENT_COMPLETED_TASKS {
        let index = tasks
            .iter()
            .position(|task| disposable(&task))
            .expect("completed row");
        tasks.remove(index);
    }
}

fn bounded(text: &str, limit: usize) -> String {
    text[..text.floor_char_boundary(limit)].to_owned()
}

pub fn existing(
    tasks: &[ManualAnalystTask],
    id: &str,
    text: &str,
    call_generation: Option<&str>,
) -> Result<bool> {
    let Some(task) = tasks.iter().find(|task| task.id == id) else {
        return Ok(false);
    };
    if task.text != text || task.call_generation.as_deref() != call_generation {
        bail!("Investigation ID was reused with different content or call")
    }
    Ok(true)
}

pub fn register(
    tasks: &mut Vec<ManualAnalystTask>,
    id: &str,
    text: &str,
    call_generation: Option<&str>,
) -> Result<()> {
    ensure!(
        id.strip_prefix("manual-input:")
            .is_some_and(|value| !value.is_empty() && value.len() <= 128)
            && call_generation.is_none_or(|value| !value.is_empty() && value.len() <= 128),
        "Invalid investigation scope"
    );
    ensure!(
        !text.trim().is_empty() && text.len() <= 64 * 1024,
        "Invalid investigation text"
    );
    ensure!(
        tasks.len() < MAX_MANUAL_TASK_RECORDS,
        "Wait for pending investigation results before submitting more tasks"
    );
    tasks.push(ManualAnalystTask {
        id: id.into(),
        text: text.into(),
        call_generation: call_generation.map(str::to_owned),
        status: "queued".into(),
        result: String::new(),
        error: String::new(),
        turn_id: String::new(),
        projected: false,
    });
    Ok(())
}

pub fn project(
    tasks: &mut Vec<ManualAnalystTask>,
    task_id: &mut Option<String>,
    event: &AnalystLifecycleEvent,
) {
    if let AnalystLifecycleEvent::Started { receipt, .. } = event {
        *task_id = tasks
            .iter()
            .find(|task| task.id == receipt.delegation_id)
            .map(|task| task.id.clone());
    }
    if let AnalystLifecycleEvent::Completed { delegation_ids, .. } = event {
        *task_id = tasks
            .iter()
            .find(|task| delegation_ids.contains(&task.id))
            .map(|task| task.id.clone());
    }
    for task in tasks.iter_mut() {
        match event {
            AnalystLifecycleEvent::Started { receipt, .. }
            | AnalystLifecycleEvent::Associated { receipt, .. }
                if task.id == receipt.delegation_id =>
            {
                task.turn_id = receipt.turn_id.clone();
                task.status = "working".into();
            }
            AnalystLifecycleEvent::Progress { turn_id, text, .. }
                if task.turn_id == *turn_id && !terminal(&task.status) =>
            {
                if task.result.len().saturating_add(text.len()) <= 32 * 1024 {
                    task.result.push_str(text);
                }
            }
            AnalystLifecycleEvent::Completed {
                source,
                delegation_ids,
                status,
                result,
                error,
                ..
            } if delegation_ids.contains(&task.id) => {
                task.status = if *source == AnalystCompletionSource::HostUnconfirmed {
                    "unconfirmed".into()
                } else if status == "completed" && result.trim().is_empty() {
                    "empty_result".into()
                } else {
                    status.clone()
                };
                task.result = bounded(result, 32 * 1024);
                task.error = bounded(error, 4096);
            }
            // Failure to return a separate Actor result does not invalidate
            // a manual investigation in the same generation.
            AnalystLifecycleEvent::NeedsAttention {
                code: "actor_result_return_failed",
            } => {}
            AnalystLifecycleEvent::Disconnected | AnalystLifecycleEvent::NeedsAttention { .. }
                if !terminal(&task.status) =>
            {
                task.status = "unconfirmed".into();
                task.error = "analyst_disconnected_or_needs_attention".into();
            }
            _ => {}
        }
    }
    // Keep all unsettled work. Only completed rows are disposable UI history.
    prune(tasks);
}

/// Console rows survive a control disconnect within this generation. Only the
/// original Web call can consume speech output, so the retained copy has no
/// pending speech obligations. The live Web copy keeps its own delivery flags.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    #[serde(with = "private_rows")]
    tasks: Vec<ManualAnalystTask>,
    task_id: Option<String>,
}

impl Snapshot {
    pub(super) fn register(
        &mut self,
        id: &str,
        text: &str,
        call_generation: Option<&str>,
    ) -> Result<bool> {
        if existing(&self.tasks, id, text, call_generation)? {
            return Ok(false);
        }
        register(&mut self.tasks, id, text, call_generation)?;
        self.tasks.last_mut().expect("registered task").projected = true;
        Ok(true)
    }

    pub(super) fn remove(&mut self, id: &str) {
        self.tasks.retain(|task| task.id != id);
    }

    pub(super) fn project(&mut self, event: &AnalystLifecycleEvent) {
        project(&mut self.tasks, &mut self.task_id, event)
    }

    pub fn into_console(mut self) -> (Vec<ManualAnalystTask>, Option<String>) {
        for task in &mut self.tasks {
            task.projected = true;
        }
        (self.tasks, self.task_id)
    }
}

// Preserve turn correlation only on the private owner hop. The public
// manual_tasks shape includes neither this ID nor speech bookkeeping.
mod private_rows {
    use super::ManualAnalystTask;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(
        rows: &[ManualAnalystTask],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        rows.iter()
            .map(|task| (task, &task.turn_id))
            .collect::<Vec<_>>()
            .serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<ManualAnalystTask>, D::Error> {
        Ok(Vec::<(ManualAnalystTask, String)>::deserialize(d)?
            .into_iter()
            .map(|(mut task, turn)| {
                task.turn_id = turn;
                task.projected = true;
                task
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{codex_voice_analyst::TurnReceipt, codex_voice_lifecycle::AnalystTurnOrigin};

    fn completed(id: &str, result: &str) -> AnalystLifecycleEvent {
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::Runtime,
            turn_id: "turn".into(),
            delegation_id: id.into(),
            delegation_ids: vec![id.into()],
            status: "completed".into(),
            error: String::new(),
            result: result.into(),
            speakable: false,
        }
    }

    #[test]
    fn retained_rows_restore_turn_correlation_without_replaying_the_original_call() {
        let id = "manual-input:original";
        let mut held = Snapshot::default();
        assert!(
            held.register(id, "actual text", Some("old"))
                .expect("register")
        );
        assert!(
            !held
                .register(id, "actual text", Some("old"))
                .expect("retry")
        );
        assert!(held.register(id, "other", Some("old")).is_err());
        assert!(held.register(id, "actual text", None).is_err());
        held.project(&AnalystLifecycleEvent::Started {
            receipt: TurnReceipt {
                delegation_id: id.into(),
                thread_id: "thread".into(),
                turn_id: "turn".into(),
            },
            origin: AnalystTurnOrigin::Terminal,
        });
        let progress = |text: &str| AnalystLifecycleEvent::Progress {
            turn_id: "turn".into(),
            text: text.into(),
            speakable: false,
        };
        held.project(&progress("before"));
        held.project(&AnalystLifecycleEvent::NeedsAttention {
            code: "actor_result_return_failed",
        });
        let encoded = serde_json::to_vec(&held).expect("private snapshot");
        let restored: Snapshot = serde_json::from_slice(&encoded).expect("decode snapshot");
        let (mut tasks, mut current) = restored.into_console();
        assert_eq!(current.as_deref(), Some(id));
        project(&mut tasks, &mut current, &progress(" after"));
        assert_eq!(tasks[0].result, "before after");
        project(&mut tasks, &mut current, &completed(id, "done"));
        assert_eq!(tasks[0].status, "completed");
        assert_eq!(tasks[0].result, "done");
        assert_eq!(tasks[0].call_generation.as_deref(), Some("old"));
        assert!(tasks[0].projected);
        let public = serde_json::to_value(&tasks[0]).expect("console");
        assert_eq!(public.as_object().expect("object").len(), 6);
        assert!(public.get("turn_id").is_none() && public.get("projected").is_none());
    }

    #[test]
    fn holder_keeps_work_and_recent_finals_while_live_web_keeps_awaiting_output() {
        let mut held = Snapshot::default();
        held.register("manual-input:waiting", "pending", None)
            .expect("pending");
        let mut live = Vec::new();
        let mut current = None;
        for index in 0..64 {
            let id = format!("manual-input:{index}");
            held.register(&id, "task", Some("call")).expect("held");
            register(&mut live, &id, "task", Some("call")).expect("web");
            let event = completed(&id, "done");
            held.project(&event);
            project(&mut live, &mut current, &event);
        }
        assert!(register(&mut live, "manual-input:full", "next", None).is_err());
        assert_eq!(live.len(), 64);
        assert!(live.iter().all(|task| !task.projected));
        let (tasks, current) = held.into_console();
        assert_eq!(tasks.len(), 9);
        assert_eq!(tasks[0].status, "queued");
        assert_eq!(tasks[1].id, "manual-input:56");
        assert_eq!(current.as_deref(), Some("manual-input:63"));
        assert_eq!(bounded("a日", 3), "a");
    }
}
