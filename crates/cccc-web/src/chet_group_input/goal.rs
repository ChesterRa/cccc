//! What a Group works toward, added to a message that Chet judges for the user.

use anyhow::Result;
use serde_json::{Map, Value, json};

use super::call;
use crate::AppState;

const MAX_TASKS: usize = 5;
/// The longest goal or focus, and the longest task title or outcome.
const GOAL_CHARS: usize = 500;
const TASK_CHARS: usize = 200;
/// About the most to add. Tasks that would go past it are left out.
const BUDGET_BYTES: usize = 4 * 1024;

/// The Group's goal and the sender's open tasks, or None when it has neither.
pub(super) async fn load(state: &AppState, group_id: &str, sender: &str) -> Result<Option<Value>> {
    let context = call(
        state,
        "context_get",
        json!({"by":"user","group_id":group_id,"detail":"overview"}),
    )
    .await?;
    let tasks = call(
        state,
        "task_list",
        json!({"by":"user","group_id":group_id,"assignee":sender,
            "statuses":"active,planned","limit":MAX_TASKS}),
    )
    .await?;
    let context = Value::Object(context);
    let tasks = Value::Object(tasks);
    let open = ["active", "planned"]
        .into_iter()
        .filter_map(|status| tasks["pages"][status]["tasks"].as_array())
        .flatten();
    Ok(project(&context["coordination"]["brief"], open))
}

fn project<'a>(brief: &Value, tasks: impl Iterator<Item = &'a Value>) -> Option<Value> {
    let mut goal = Map::new();
    for field in ["objective", "current_focus"] {
        if let Some(text) = shorten(&brief[field], GOAL_CHARS) {
            goal.insert(field.into(), text.into());
        }
    }
    if !goal.is_empty()
        && let Some(updated_at) = brief["updated_at"].as_str()
    {
        goal.insert("brief_updated_at".into(), updated_at.into());
    }
    let mut used = json!(goal).to_string().len();
    let mut sender_tasks = Vec::new();
    for task in tasks.take(MAX_TASKS) {
        let mut item = Map::from_iter([("id".to_owned(), task["id"].clone())]);
        for field in ["title", "outcome"] {
            if let Some(text) = shorten(&task[field], TASK_CHARS) {
                item.insert(field.into(), text.into());
            }
        }
        let item = Value::Object(item);
        used += item.to_string().len();
        if used > BUDGET_BYTES {
            break;
        }
        sender_tasks.push(item);
    }
    if !sender_tasks.is_empty() {
        goal.insert("sender_tasks".into(), sender_tasks.into());
    }
    (!goal.is_empty()).then_some(Value::Object(goal))
}

/// A text without its surrounding space, cut to a length, or None when empty.
fn shorten(value: &Value, limit: usize) -> Option<String> {
    let text = value.as_str()?.trim();
    match text.char_indices().nth(limit) {
        Some((end, _)) => Some(format!("{}…", &text[..end])),
        None => (!text.is_empty()).then(|| text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal(brief: Value, tasks: Value) -> Option<Value> {
        project(&brief, tasks.as_array().expect("tasks").iter())
    }

    #[test]
    fn a_group_without_a_goal_or_tasks_adds_nothing() {
        assert_eq!(goal(Value::Null, json!([])), None);
        // A brief can hold constraints only, or fields that were emptied.
        let brief =
            json!({"objective":" ","constraints":["x"],"updated_at":"2026-12-28T00:00:00Z"});
        assert_eq!(goal(brief, json!([])), None);
    }

    #[test]
    fn only_the_fields_shown_to_the_user_are_added() {
        let brief = json!({"objective":"Take orders by Friday","current_focus":"Checkout",
            "constraints":["No spending"],"updated_at":"2026-12-28T00:00:00Z","updated_by":"user"});
        let task = json!({"id":"T12","title":"Pay page","outcome":"Works on a phone",
            "notes":"private detail","assignee":"ann","status":"active"});
        assert_eq!(
            goal(brief, json!([task])),
            Some(
                json!({"objective":"Take orders by Friday","current_focus":"Checkout",
                "brief_updated_at":"2026-12-28T00:00:00Z",
                "sender_tasks":[{"id":"T12","title":"Pay page","outcome":"Works on a phone"}]})
            )
        );
    }

    #[test]
    fn tasks_alone_carry_no_brief_time() {
        let brief = json!({"updated_at":"2026-12-28T00:00:00Z"});
        assert_eq!(
            goal(brief, json!([{"id":"T1","title":"Pay page"}])),
            Some(json!({"sender_tasks":[{"id":"T1","title":"Pay page"}]}))
        );
    }

    #[test]
    fn long_texts_are_cut_between_characters_and_the_whole_stays_bounded() {
        let long = "目".repeat(2_000);
        let task = |id: usize| json!({"id":format!("T{id}"),"title":long,"outcome":long});
        let brief = json!({"objective":long,"current_focus":"短"});
        let value = goal(brief, (1..=9).map(task).collect()).expect("goal");
        assert_eq!(value["objective"], format!("{}…", "目".repeat(GOAL_CHARS)));
        assert_eq!(value["current_focus"], "短");
        assert_eq!(value["sender_tasks"][0]["id"], "T1");
        assert!(
            value.to_string().len() <= BUDGET_BYTES + 64,
            "{}",
            value.to_string().len()
        );
        // Short ones all fit, up to the number of tasks.
        let short = (1..=9)
            .map(|id| json!({"id":format!("T{id}"),"title":"a"}))
            .collect();
        let value = goal(Value::Null, short).expect("goal");
        assert_eq!(
            value["sender_tasks"].as_array().map(Vec::len),
            Some(MAX_TASKS)
        );
    }
}
