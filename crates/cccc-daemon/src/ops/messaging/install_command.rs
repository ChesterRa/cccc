use cccc_contracts::Event;
use serde_json::{Map, Value};

pub(crate) fn prepare(data: &mut Map<String, Value>) {
    let text = data.get("text").and_then(Value::as_str).unwrap_or_default();
    let Some(command) = cccc_core::install_command::derived_ref(text) else {
        return;
    };
    if !data.get("refs").is_some_and(Value::is_array) {
        data.insert("refs".into(), Value::Array(Vec::new()));
    }
    let refs = data.get_mut("refs").expect("normalized refs");
    let Some(refs) = refs.as_array_mut() else {
        return;
    };
    refs.push(command);
}

pub(crate) fn delivery_text(event: &Event) -> Option<String> {
    let command = event
        .data
        .get("refs")
        .and_then(Value::as_array)?
        .iter()
        .find(|item| {
            item.get("title").and_then(Value::as_str) == Some("slash_command")
                && item.get("command").and_then(Value::as_str) == Some("/install")
        })?;
    let args = command
        .get("args_text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let target = command
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let target_kind = command
        .get("target_kind")
        .and_then(Value::as_str)
        .unwrap_or("unspecified");
    Some(format!(
        "[cccc] Slash command: /install\n\n\
Install the target through the CCCC capability lifecycle.\n\
Default action: cccc_capability_use(tool_name=\"cccc_capability_install\", tool_arguments={{\"target\":\"...\",\"scope\":\"group\"}}). Only the foreman can use group scope; if it is refused, say so.\n\
The install operation must import registry records from capability ids, repos, URLs, or local SKILL.md paths; enable group scope; and return use-ready capability ids.\n\
Any activate, assign, autoload, or use step must operate on the imported CCCC capability record.\n\
Do not bypass the registry by installing into Codex's local skills directory.\n\n\
Request:\n- Raw arguments: {}\n- Primary target: {}\n- Parser target hint: {target_kind}\n\n\
Treat the parser target hint as non-authoritative; classify the request yourself.",
        if args.is_empty() { "(none)" } else { args },
        if target.is_empty() { "(none)" } else { target },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delivery_prompt_matches_python_install_contract() {
        let mut event = Event::new("chat.message", "group");
        event.data = Map::from_iter([(
            "refs".into(),
            json!([{
                "title":"slash_command",
                "command":"/install",
                "args_text":"owner/repo",
                "target":"owner/repo",
                "target_kind":"repo_slug"
            }]),
        )]);
        let text = delivery_text(&event).expect("delivery text");
        assert!(text.contains("enable group scope; and return use-ready capability ids"));
        assert!(text.contains("imported CCCC capability record"));
        assert!(text.contains("Codex's local skills directory"));
        assert!(text.contains("Treat the parser target hint as non-authoritative"));
        assert!(text.contains("tool_name=\"cccc_capability_install\""));
        assert!(
            !text.contains(cccc_core::install_command::CAPABILITY_ID),
            "no such skill exists"
        );
    }
}
