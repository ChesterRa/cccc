use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiError, call, object};

pub(super) fn note_target<'a>(previous: &Value, body: &'a Value) -> Option<&'a str> {
    if previous["kind"] != "help"
        || previous["source"] != "home"
        || body["editor_mode"] != "structured"
    {
        return None;
    }
    let [block] = body["changed_blocks"].as_array()?.as_slice() else {
        return None;
    };
    let id = block.as_str()?.strip_prefix("actor:")?;
    cccc_core::group_prompts::only_actor_note_changed(
        previous["content"].as_str()?,
        body["content"].as_str()?,
        id,
    )
    .then_some(id)
}

fn recipients<'a>(
    actors: &'a [Value],
    only_actor: Option<&'a str>,
) -> impl Iterator<Item = &'a str> {
    actors.iter().filter_map(move |actor| {
        let id = actor["id"].as_str()?;
        (actor["running"] == true && only_actor.is_none_or(|wanted| wanted == id)).then_some(id)
    })
}

pub(super) async fn notify(
    state: &AppState,
    group_id: &str,
    content_changed: bool,
    only_actor: Option<&str>,
) -> Result<(Vec<String>, Vec<Value>), ApiError> {
    if !content_changed {
        return Ok((Vec::new(), Vec::new()));
    }
    let actors = match call(
        state,
        "actor_list",
        object(json!({
            "group_id":group_id,
            "include_internal":true,
            "by":"user"
        })),
    )
    .await
    {
        Ok(response) => response.0["result"]["actors"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        Err(error) => {
            return Ok((
                Vec::new(),
                vec![json!({"stage":"actor_list","error":error.to_string()})],
            ));
        }
    };
    let mut notified = Vec::new();
    let mut failures = Vec::new();
    for actor_id in recipients(&actors, only_actor) {
        let result = call(
            state,
            "system_notify",
            object(json!({
                "group_id":group_id,
                "by":"system",
                "kind":"info",
                "priority":"normal",
                "title":"Help updated",
                "message":"Group help changed. Run `cccc_help` now to refresh your effective protocol reference.",
                "target_actor_id":actor_id
            })),
        )
        .await;
        match result {
            Ok(_) => notified.push(actor_id.to_owned()),
            Err(error) => failures.push(json!({"actor_id":actor_id,"error":error.to_string()})),
        }
    }
    notified.sort();
    Ok((notified, failures))
}

pub(super) fn annotate(mut value: Value, notified: Vec<String>, failures: Vec<Value>) -> Value {
    value["notified_actor_ids"] = json!(notified);
    value["notification_failures"] = Value::Array(failures);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_only_a_verified_note_edit_in_an_existing_overlay() {
        let old = "## Shared\nHelp\n\n## @actor: b\nB\n\n## @actor: a\nA\n";
        let actors = [
            json!({"id":"a","running":true}),
            json!({"id":"b","running":true}),
        ];
        let mut prev = json!({"kind":"help","source":"home","content":old});
        let mut body = json!({"editor_mode":"structured","changed_blocks":["actor:a"],
            "content":old.replace("a\nA", "a\nNew")});
        let target = note_target(&prev, &body);
        assert!(recipients(&actors, target).eq(["a"]));
        assert!(recipients(&actors[1..], target).next().is_none());
        body["content"] = json!("## Shared\nHelp\n\n## @actor: b\nB\n");
        assert_eq!(note_target(&prev, &body), Some("a"));
        for content in [
            old,
            "## Shared\nEdited",
            "## Shared\nHelp\n\n## @actor: b\nOther",
            // Same parsed fields for b, but a different order in its help.
            "## @actor: b\nB\n\n## Shared\nHelp\n\n## @actor: a\nNew\n",
        ] {
            body["content"] = json!(content);
            assert_eq!(note_target(&prev, &body), None);
        }
        body["content"] = json!(old.replace("a\nA", "a\nNew"));
        let other = json!({"content": body["content"], "editor_mode":"raw"});
        assert_eq!(note_target(&prev, &other), None);
        prev["source"] = json!("builtin");
        assert_eq!(note_target(&prev, &body), None);
        assert!(recipients(&actors, note_target(&prev, &body)).eq(["a", "b"]));
        prev["source"] = json!("home");
        body["changed_blocks"] = json!(["actor:b"]);
        assert_eq!(note_target(&prev, &body), None);
        body["changed_blocks"] = json!(["actor:a", "actor:b"]);
        assert_eq!(note_target(&prev, &body), None);
        assert_eq!(
            note_target(&prev, &json!({"content":body["content"]})),
            None
        );
    }
}
