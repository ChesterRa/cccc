//! A task can refer to instructions already sent to the user. Only the daemon
//! resolves message IDs. The context store owns their lifetime across task edits.
use super::yaml_storage::{ContextPaths, VersionState};
use super::{project_task_dependencies, task_has_open_dependencies, yaml_files};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

pub fn awaits_user(task: &Map<String, Value>) -> bool {
    matches!(
        task.get("status").and_then(Value::as_str),
        Some("planned" | "active")
    ) && task.get("waiting_on").and_then(Value::as_str) == Some("user")
}

/// Call only after projecting dependencies from the whole snapshot.
pub fn ready_for_user(task: &Map<String, Value>) -> bool {
    awaits_user(task)
        && task
            .get("user_instructions")
            .and_then(Value::as_array)
            .is_some_and(|ids| !ids.is_empty())
        && !task_has_open_dependencies(task)
}

pub(super) fn apply(
    task: &mut Map<String, Value>,
    operation: &Map<String, Value>,
) -> io::Result<()> {
    if let Some(input) = operation.get("user_instructions") {
        let ids = input
            .as_array()
            .filter(|ids| {
                ids.iter()
                    .all(|id| id.as_str().is_some_and(|s| !s.is_empty()))
            })
            .ok_or_else(|| io::Error::other("user_instructions"))?;
        if ids.is_empty() {
            task.remove("user_instructions");
        } else if awaits_user(task) {
            task.insert("user_instructions".into(), input.clone());
        } else {
            return Err(io::Error::other("user_instructions"));
        }
    } else if !awaits_user(task) {
        task.remove("user_instructions");
    }
    Ok(())
}

// One compact projection per recently read Group, never message contents.
// A new directory at the same path (e.g. an import) can reuse a task revision.
struct Cached {
    revision: u64,
    directory: SystemTime,
    items: Vec<Value>,
}
static CACHE: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(Mutex::default);

/// The context lock spans the version check and the read. Never hold the cache
/// mutex while reading files. A failed read is not a confirmed empty inbox.
pub(super) fn items(paths: &ContextPaths) -> io::Result<Vec<Value>> {
    let revision = VersionState::load(paths)?.tasks_rev;
    let directory = paths.tasks_dir.metadata()?.modified()?;
    let cache = || {
        CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if let Some(hit) = cache().get(&paths.tasks_dir)
        && hit.revision == revision
        && hit.directory == directory
    {
        return Ok(hit.items.clone());
    }
    let mut tasks = yaml_files::load_tasks(&paths.tasks_dir)?;
    project_task_dependencies(&mut tasks);
    tasks.retain(ready_for_user);
    tasks.sort_by(|a, b| {
        b.get("updated_at")
            .and_then(Value::as_str)
            .cmp(&a.get("updated_at").and_then(Value::as_str))
    });
    let items:Vec<_> = tasks.into_iter().map(|mut t|json!({
        "task_id":t.remove("id"), "title":t.remove("title"),
        "assignee":t.remove("assignee").filter(|a| a.as_str().is_some_and(|s| !s.is_empty())),
        "rev":t.remove("rev"),"user_instructions":t.remove("user_instructions")
    })).collect();
    let mut entries = cache();
    if entries.len() >= 256
        && !entries.contains_key(&paths.tasks_dir)
        && let Some(key) = entries.keys().next().cloned()
    {
        entries.remove(&key);
    }
    entries.insert(
        paths.tasks_dir.clone(),
        Cached {
            revision,
            directory,
            items: items.clone(),
        },
    );
    Ok(items)
}
