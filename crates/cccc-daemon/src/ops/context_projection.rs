use cccc_core::context::{ContextDoc, RECOVERY_NOTES_CHARS, RECOVERY_OUTCOME_CHARS, preview_text};
use serde_json::{Map, Value, json};

pub(super) fn project(
    mut document: ContextDoc,
    version: String,
    detail: &str,
    args: &Map<String, Value>,
) -> Value {
    cccc_core::context::project_task_dependencies(&mut document.tasks);
    match (detail, args.get("read_for").and_then(Value::as_str)) {
        ("summary", Some("bootstrap")) => {
            let by = args.get("by").and_then(Value::as_str);
            document
                .agent_states
                .retain(|id, _| Some(id.as_str()) == by);
            // Recovery ranks all open candidates. Dependencies were resolved
            // above, while completed and archived tasks were still present.
            document.tasks.retain(|task| {
                let status = status(task).trim();
                !status.eq_ignore_ascii_case("done") && !status.eq_ignore_ascii_case("archived")
            });
            for task in &mut document.tasks {
                for (key, limit) in [
                    ("notes", RECOVERY_NOTES_CHARS),
                    ("outcome", RECOVERY_OUTCOME_CHARS),
                ] {
                    // A short byte length guarantees the text fits the character limit.
                    if let Some(Value::String(text)) = task.get_mut(key)
                        && text.len() > limit
                    {
                        *text = preview_text(text, limit);
                    }
                }
            }
            json!({
                "version": version,
                "tasks_version": format!("tasksv:{}", document.tasks_revision),
                "coordination": coordination(&document, false),
                "agent_states": agent_states(document.agent_states),
            })
        }
        ("full", Some("coordination")) => {
            // Attention rows keep the original order and checklist counts.
            // Remove unused long text before a task can enter multiple lists.
            for task in &mut document.tasks {
                task.remove("notes");
                task.remove("outcome");
            }
            let attention = attention(&document.tasks, true);
            json!({
                "version": version,
                "tasks_version": format!("tasksv:{}", document.tasks_revision),
                "coordination": brief(&document),
                "agent_states": [],
                "tasks_summary": task_summary(&document.tasks, &attention),
                "attention": attention,
            })
        }
        _ => project_resolved(document, version, detail),
    }
}

fn project_resolved(mut document: ContextDoc, version: String, detail: &str) -> Value {
    // Only the caller's unpaged bootstrap projection uses these times.
    for state in document.agent_states.values_mut() {
        state.remove("recovery_times");
    }
    if detail == "overview" {
        return context_overview::project(document, version);
    }
    let full = detail == "full";
    let coordination = coordination(&document, full);
    let tasks = document.tasks;
    let tasks_version = format!("tasksv:{}", document.tasks_revision);
    let attention = attention(&tasks, full);
    let mut result = Map::from_iter([
        ("version".into(), Value::String(version)),
        ("tasks_version".into(), Value::String(tasks_version)),
        ("coordination".into(), Value::Object(coordination)),
        ("agent_states".into(), agent_states(document.agent_states)),
        ("actors_runtime".into(), Value::Array(Vec::new())),
        ("attention".into(), attention.clone()),
        ("tasks_summary".into(), task_summary(&tasks, &attention)),
        ("meta".into(), Value::Object(document.meta)),
    ]);
    if detail == "full" {
        result.insert("board".into(), board(&tasks));
    }
    Value::Object(result)
}

/// One bounded page of the task-bearing snapshot.
pub(super) struct Page {
    pub limit: usize,
    /// Tasks numbered at or below this were returned by earlier pages.
    pub after: u64,
    pub max_bytes: Option<usize>,
    pub include_archived: bool,
}

/// `coordination.tasks` (and, in `full`, `board`) hold at most `limit` tasks
/// after the cursor, halved until the whole answer fits `max_bytes`; at least
/// one task is always returned so paging makes progress, its longest text
/// clipped (and marked) while it alone keeps the answer over the bound.
/// `attention` and `tasks_summary` still cover every task, as counts;
/// `task_list` pages the attention tasks themselves. `truncated` and
/// `next_cursor` say how to go on. When even that answer does not fit, the
/// error is the size of the smallest page.
pub(super) fn project_page(
    mut document: ContextDoc,
    version: String,
    detail: &str,
    page: &Page,
) -> Result<Value, usize> {
    cccc_core::context::project_task_dependencies(&mut document.tasks);
    let tasks = std::mem::take(&mut document.tasks);
    let attention = attention(&tasks, false);
    let summary = task_summary(&tasks, &attention);
    let mut candidates = tasks
        .into_iter()
        .filter(|task| page.include_archived || status(task) != "archived")
        .filter(|task| task_number(task) > page.after)
        .collect::<Vec<_>>();
    candidates.sort_by_key(task_number);
    let mut take = page.limit.min(candidates.len());
    loop {
        let mut slice = document.clone();
        slice.tasks = candidates[..take].to_vec();
        let mut value = project_resolved(slice, version.clone(), detail);
        let truncated = take < candidates.len();
        let next_cursor = truncated
            .then(|| {
                take.checked_sub(1)
                    .and_then(|last| candidates[last].get("id"))
            })
            .flatten()
            .cloned();
        if let Some(object) = value.as_object_mut() {
            object.insert("attention".into(), attention.clone());
            object.insert("tasks_summary".into(), summary.clone());
            object.insert("truncated".into(), Value::Bool(truncated));
            object.insert("next_cursor".into(), next_cursor.unwrap_or(Value::Null));
        }
        // Measured as tools render it (pretty JSON), the larger of the two forms.
        let size = serde_json::to_vec_pretty(&value).map_or(usize::MAX, |bytes| bytes.len());
        let Some(limit) = page.max_bytes.filter(|limit| size > *limit) else {
            return Ok(value);
        };
        if take > 1 {
            take /= 2;
        } else if take == 0 || !clip_longest_text(&mut candidates[0], size - limit) {
            return Err(size);
        }
    }
}

/// Shorten the task's longest free text (notes, outcome, title or a checklist
/// item) by at least `over` bytes and mark the cut; `task_list` still returns
/// the whole task. False when that would not make the task any smaller.
fn clip_longest_text(task: &mut Map<String, Value>, over: usize) -> bool {
    const MARK: &str = " … [clipped to fit the page]";
    let mut texts = Vec::new();
    for (key, value) in task.iter_mut() {
        match key.as_str() {
            "notes" | "outcome" | "title" => texts.push(value),
            "checklist" => texts.extend(
                value
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item.get_mut("text")),
            ),
            _ => {}
        }
    }
    let Some(slot) = texts
        .into_iter()
        .max_by_key(|text| text.as_str().map_or(0, str::len))
    else {
        return false;
    };
    let Some(text) = slot.as_str() else {
        return false;
    };
    // Every character dropped is at least one byte, so this drops `over` more
    // bytes than the mark adds.
    let keep = text
        .chars()
        .count()
        .saturating_sub(over.saturating_add(MARK.len()));
    let clipped = text.chars().take(keep).collect::<String>() + MARK;
    if clipped.len() >= text.len() {
        return false;
    }
    *slot = Value::String(clipped);
    true
}

fn brief(document: &ContextDoc) -> Map<String, Value> {
    let mut result = Map::new();
    result.insert(
        "brief".into(),
        document
            .coordination
            .get("brief")
            .cloned()
            .unwrap_or_else(|| json!({})),
    );
    document.constraints.project(&mut result);
    result
}

fn coordination(document: &ContextDoc, full: bool) -> Map<String, Value> {
    let mut result = brief(document);
    result.insert(
        "tasks".into(),
        Value::Array(
            document
                .tasks
                .iter()
                .map(|task| {
                    if full {
                        Value::Object(task.clone())
                    } else {
                        Value::Object(summary_task(task))
                    }
                })
                .collect(),
        ),
    );
    result
}

fn summary_task(task: &Map<String, Value>) -> Map<String, Value> {
    const FIELDS: [&str; 22] = [
        "id",
        "rev",
        "title",
        "outcome",
        "parent_id",
        "status",
        "archived_from",
        "assignee",
        "priority",
        "blocked_by",
        "open_blocked_by",
        "waiting_on",
        "user_instructions",
        "handoff_to",
        "task_type",
        "notes",
        "checklist",
        "created_at",
        "updated_at",
        "progress",
        "is_root",
        "source",
    ];
    FIELDS
        .into_iter()
        .filter_map(|field| {
            task.get(field)
                .filter(|value| !value.is_null())
                .cloned()
                .map(|value| (field.into(), value))
        })
        .collect()
}

fn agent_states(states: std::collections::BTreeMap<String, Map<String, Value>>) -> Value {
    Value::Array(
        states
            .into_iter()
            .map(|(actor_id, mut state)| {
                state.entry("id").or_insert_with(|| Value::String(actor_id));
                Value::Object(state)
            })
            .collect(),
    )
}

fn task_number(task: &Map<String, Value>) -> u64 {
    task.get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix('T'))
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}

fn status(task: &Map<String, Value>) -> &str {
    task.get("status")
        .and_then(Value::as_str)
        .unwrap_or("planned")
}

fn is_blocked(task: &Map<String, Value>) -> bool {
    cccc_core::context::task_is_blocked(task)
}

fn task_summary(tasks: &[Map<String, Value>], attention: &Value) -> Value {
    let count = |wanted| tasks.iter().filter(|task| status(task) == wanted).count();
    let attention = attention.as_object();
    let attention_count = |key| {
        attention
            .and_then(|item| item.get(key))
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_array().map(|items| items.len() as u64))
            })
            .unwrap_or(0)
    };
    json!({
        "total":tasks.iter().filter(|task| status(task) != "archived").count(),
        "planned":count("planned"),
        "active":count("active"),
        "done":count("done"),
        "archived":count("archived"),
        "blocked":attention_count("blocked"),
        "waiting_user":attention_count("waiting_user"),
        "pending_handoffs":attention_count("pending_handoffs"),
    })
}

fn attention(tasks: &[Map<String, Value>], full: bool) -> Value {
    let live = tasks
        .iter()
        .filter(|task| !matches!(status(task), "done" | "archived"));
    let blocked = live.clone().filter(|task| is_blocked(task)).count();
    let waiting_user = live
        .clone()
        .filter(|task| task.get("waiting_on").and_then(Value::as_str) == Some("user"))
        .count();
    let pending_handoffs = live
        .filter(|task| {
            task.get("handoff_to")
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty())
        })
        .count();
    if full {
        let entries = |wanted: &str| {
            tasks
                .iter()
                .filter(|task| status(task) != "done" && status(task) != "archived")
                .filter(|task| match wanted {
                    "blocked" => is_blocked(task),
                    "waiting_user" => {
                        task.get("waiting_on").and_then(Value::as_str) == Some("user")
                    }
                    "pending_handoffs" => task
                        .get("handoff_to")
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.is_empty()),
                    _ => false,
                })
                .cloned()
                .map(Value::Object)
                .collect::<Vec<_>>()
        };
        json!({
            "blocked":entries("blocked"),
            "waiting_user":entries("waiting_user"),
            "pending_handoffs":entries("pending_handoffs"),
        })
    } else {
        json!({
            "blocked":blocked,
            "waiting_user":waiting_user,
            "pending_handoffs":pending_handoffs,
        })
    }
}

fn board(tasks: &[Map<String, Value>]) -> Value {
    let mut result = Map::new();
    for wanted in ["planned", "active", "done", "archived"] {
        result.insert(
            wanted.into(),
            Value::Array(
                tasks
                    .iter()
                    .filter(|task| status(task) == wanted)
                    .cloned()
                    .map(Value::Object)
                    .collect(),
            ),
        );
    }
    Value::Object(result)
}

#[cfg(test)]
mod tests;

#[path = "context_overview.rs"]
mod context_overview;
