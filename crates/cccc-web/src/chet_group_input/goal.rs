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
/// An independent limit so that rules never displace the sender's work.
const CONSTRAINT_BYTES: usize = 4 * 1024;

/// Read the current brief when preparing the copy, not when queueing it.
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
    .await
    .unwrap_or_else(|error| {
        // The overview can still be read when a task file is damaged.
        tracing::warn!(%error, "Chet reads the Group brief without the sender's tasks");
        Map::new()
    });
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
    add_constraints(brief, &mut goal);
    (!goal.is_empty()).then_some(Value::Object(goal))
}

/// An empty brief is a known empty list. An unreadable list is unknown.
fn add_constraints(brief: &Value, goal: &mut Map<String, Value>) {
    let Some(brief) = brief.as_object() else {
        return;
    };
    let rules = match brief.get("constraints") {
        None => &[][..],
        Some(Value::Array(items)) if items.iter().all(Value::is_string) => items.as_slice(),
        _ => return,
    };
    let mut used = r#"{"constraints":[]}"#.len();
    let mut keep = 0;
    for (i, rule) in rules.iter().enumerate() {
        if rule.as_str().is_some_and(|s| s.len() > CONSTRAINT_BYTES) {
            break;
        }
        used += rule.to_string().len() + usize::from(i > 0);
        if used > CONSTRAINT_BYTES {
            break;
        }
        // The full list can fit even when a shorter list plus its count cannot.
        let left = rules.len() - i - 1;
        if left == 0
            || used + r#","constraints_omitted":"#.len() + left.to_string().len()
                <= CONSTRAINT_BYTES
        {
            keep = i + 1;
        }
    }
    goal.insert("constraints".into(), Value::Array(rules[..keep].to_vec()));
    if keep < rules.len() {
        goal.insert("constraints_omitted".into(), (rules.len() - keep).into());
    }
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
    fn a_missing_or_unreadable_list_is_distinct_from_a_known_empty_brief() {
        assert_eq!(goal(Value::Null, json!([])), None);
        for malformed in [json!(null), json!("x"), json!(["x", 5])] {
            let brief = json!({"constraints":malformed, "current_focus":"Draft"});
            assert_eq!(
                goal(brief, json!([])),
                Some(json!({"current_focus":"Draft"}))
            );
        }
        for brief in [json!({}), json!({"constraints":[]})] {
            assert_eq!(goal(brief, json!([])), Some(json!({"constraints":[]})));
        }
        let brief =
            json!({"objective":" ","constraints":["x"],"updated_at":"2026-12-28T00:00:00Z"});
        assert_eq!(goal(brief, json!([])), Some(json!({"constraints":["x"]})));
    }

    #[test]
    fn only_the_fields_shown_to_the_user_are_added() {
        let brief = json!({"objective":"Take orders by Friday","current_focus":"Checkout",
            "constraints":["No spending"],"updated_at":"2026-12-28T00:00:00Z","updated_by":"user",
            "constraint_sources":{"c1":"private"}, "constraint_meta":[{"id":"c1"}]});
        let task = json!({"id":"T12","title":"Pay page","outcome":"Works on a phone",
            "notes":"private detail","assignee":"ann","status":"active"});
        assert_eq!(
            goal(brief, json!([task])),
            Some(
                json!({"objective":"Take orders by Friday","current_focus":"Checkout",
                "brief_updated_at":"2026-12-28T00:00:00Z","constraints":["No spending"],
                "sender_tasks":[{"id":"T12","title":"Pay page","outcome":"Works on a phone"}]})
            )
        );
    }

    #[test]
    fn tasks_alone_carry_no_brief_time() {
        let brief = json!({"updated_at":"2026-12-28T00:00:00Z"});
        assert_eq!(
            goal(brief, json!([{"id":"T1","title":"Pay page"}])),
            Some(json!({"constraints":[],"sender_tasks":[{"id":"T1","title":"Pay page"}]}))
        );
    }

    #[test]
    fn whole_constraints_fit_before_reserving_space_for_an_omission_count() {
        let overhead = json!({"constraints":["","x"]}).to_string().len();
        let first = "a".repeat(CONSTRAINT_BYTES - overhead);
        let exact = json!({"constraints":[first,"x"]});
        assert_eq!(exact.to_string().len(), CONSTRAINT_BYTES);
        assert_eq!(goal(exact.clone(), json!([])), Some(exact));

        // One extra byte. Even the first item plus an omission count won't fit.
        let over = json!({"constraints":[first,"xy"]});
        assert_eq!(over.to_string().len(), CONSTRAINT_BYTES + 1);
        assert_eq!(
            goal(over, json!([])),
            Some(json!({"constraints":[],"constraints_omitted":2}))
        );
    }

    #[test]
    fn the_budget_counts_json_escapes_and_never_skips_a_large_rule() {
        let text = "中文\"\\\n".repeat(300);
        let expected = json!({"constraints":[text],"constraints_omitted":2});
        assert!(expected.to_string().len() <= CONSTRAINT_BYTES);
        let brief = json!({"constraints":[text,"b".repeat(600),"ok"]});
        assert_eq!(goal(brief, json!([])), Some(expected));
        let brief = json!({"constraints":["a".repeat(CONSTRAINT_BYTES + 1),"ok"]});
        assert_eq!(
            goal(brief, json!([])),
            Some(json!({"constraints":[],"constraints_omitted":2}))
        );
    }

    #[test]
    fn long_texts_are_cut_between_characters_and_the_whole_stays_bounded() {
        let long = "目".repeat(2_000);
        let task = |id: usize| json!({"id":format!("T{id}"),"title":long,"outcome":long});
        let brief = json!({"objective":long,"current_focus":"短"});
        let tasks = (1..=9).map(task).collect::<Value>();
        let mut value = goal(brief.clone(), tasks.clone()).expect("goal");
        value
            .as_object_mut()
            .expect("goal object")
            .remove("constraints");
        let mut rules = brief;
        rules["constraints"] = json!(["界".repeat(1300), "字".repeat(800)]);
        let mut with_rules = goal(rules, tasks).expect("also has rules");
        let fields = with_rules.as_object_mut().expect("goal object");
        assert_eq!(
            fields.remove("constraints"),
            Some(json!(["界".repeat(1300)]))
        );
        assert_eq!(fields.remove("constraints_omitted"), Some(json!(1)));
        assert_eq!(with_rules, value);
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
