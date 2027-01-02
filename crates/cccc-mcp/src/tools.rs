use serde_json::{Map, Value};
use std::sync::OnceLock;

const CONTRACT: &str = include_str!("../../../resources/mcp_tools.json");

fn embedded_catalog() -> &'static Vec<Value> {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        serde_json::from_str(CONTRACT)
            .expect("embedded resources/mcp_tools.json must be valid JSON")
    })
}

pub fn catalog() -> Vec<Value> {
    embedded_catalog().clone()
}

pub fn contains(name: &str) -> bool {
    embedded_catalog()
        .iter()
        .any(|tool| tool["name"].as_str() == Some(name))
}

/// Check the caller's keys before adding identity or trimming the operation.
/// A misspelled or newer field must not turn a write into a partial success.
pub(crate) fn validate_task_write(
    name: &str,
    args: &Map<String, Value>,
) -> Result<(), crate::ToolCallError> {
    if name != "cccc_task"
        || !matches!(
            args.get("action").and_then(Value::as_str),
            Some("create" | "update")
        )
    {
        return Ok(());
    }
    let fields = embedded_catalog()
        .iter()
        .find(|tool| tool["name"] == name)
        .and_then(|tool| tool["inputSchema"]["properties"].as_object())
        .expect("cccc_task declares its arguments");
    // task_type predates the public type alias.
    if let Some(key) = args
        .keys()
        .filter(|key| key.as_str() != "task_type" && !fields.contains_key(*key))
        .min()
    {
        let argument = Value::String(key.clone());
        return Err(crate::ToolCallError::new(
            "invalid_args",
            format!(
                "This version of cccc_task does not recognize the argument {argument}. No task was changed. Check the name against this tool's definition. If a CCCC update added this argument, ask the user to reload the CCCC tools after active work finishes."
            ),
            Map::new(),
        ));
    }
    Ok(())
}

/// JSON Schema defaults are annotations: MCP clients need not send them.
/// Normalize the action before routing and message/permission classification.
pub fn apply_default_action(name: &str, args: &mut Map<String, Value>) {
    if args.contains_key("action") {
        return;
    }
    if let Some(action) = embedded_catalog()
        .iter()
        .find(|t| t["name"] == name)
        .and_then(|t| t["inputSchema"]["properties"]["action"]["default"].as_str())
    {
        args.insert("action".into(), Value::String(action.into()));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[test]
    fn every_published_tool_has_an_intended_exposure_path() {
        let ordinary = cccc_core::actor_base_tool_names("peer", None);
        let temp = tempfile::tempdir().expect("temp");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        let packs = cccc_core::capabilities::CapabilityStore::new(home)
            .catalog()
            .expect("built-in catalog")
            .into_iter()
            .flat_map(|p| p.tool_names);
        let reachable = ordinary
            .chain(cccc_core::web_model_tool_names())
            .chain(cccc_core::USER_CONTROL_TOOL_NAMES.iter().copied())
            .chain(cccc_core::LOCAL_SESSION_TOOL_NAMES.iter().copied())
            .chain(cccc_core::VOICE_SECRETARY_TASK_TOOL_NAMES.iter().copied())
            .map(str::to_owned)
            .chain(packs)
            .collect::<BTreeSet<_>>();
        let published = super::catalog()
            .into_iter()
            .map(|t| t["name"].as_str().expect("name").to_owned())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            published, reachable,
            "tool definitions and their intended profiles/packs must evolve together"
        );
    }

    #[test]
    fn catalog_is_unique_and_exposes_complete_contract() {
        let catalog = super::catalog();
        let names = catalog
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect::<BTreeSet<_>>();

        assert_eq!(catalog.len(), 53);
        assert!(names.contains("cccc_voice_secretary_task"));
        for retired in [
            "cccc_voice_secretary_document",
            "cccc_voice_secretary_composer",
            "cccc_voice_secretary_request",
        ] {
            assert!(!names.contains(retired));
        }
        assert!(names.contains("cccc_connect"));
        assert_eq!(names.len(), catalog.len());
        assert!(names.contains("cccc_code_exec"));
        assert!(!names.contains("cccc_memory"));
        assert!(!names.contains("cccc_memory_admin"));
    }

    #[test]
    fn published_input_schemas_use_plain_root_objects() {
        for tool in super::catalog() {
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "{}", tool["name"]);
            // Some providers reject a tool catalog with root-level combinators.
            for keyword in ["oneOf", "anyOf", "allOf"] {
                assert!(schema.get(keyword).is_none(), "{}: {keyword}", tool["name"]);
            }
        }
    }

    #[test]
    fn tool_permissions_are_explicit_and_file_reads_cannot_advertise_sending() {
        let catalog = super::catalog();
        for tool in &catalog {
            for hint in [
                "readOnlyHint",
                "destructiveHint",
                "idempotentHint",
                "openWorldHint",
            ] {
                assert!(
                    tool["annotations"][hint].is_boolean(),
                    "{}: missing {hint}",
                    tool["name"]
                );
            }
            if let Some(insight) = tool["inputSchema"]["properties"].get("insight") {
                assert_eq!(
                    insight["description"],
                    cccc_core::peer_insight::PEER_INSIGHT_FIELD_DESCRIPTION
                );
            }
        }
        for name in ["cccc_file", "cccc_capability_search", "cccc_repo"] {
            let tool = catalog.iter().find(|t| t["name"] == name).expect("tool");
            assert_eq!(tool["annotations"]["readOnlyHint"], true, "{name}");
            assert_eq!(tool["annotations"]["openWorldHint"], false, "{name}");
        }
        let search = catalog
            .iter()
            .find(|tool| tool["name"] == "cccc_capability_search")
            .expect("capability search tool");
        assert_eq!(
            search["inputSchema"]["properties"]["recommended"]["type"],
            "boolean"
        );
        assert_eq!(
            search["inputSchema"]["properties"]["recommended"]["default"],
            false
        );
        for name in [
            "kind",
            "source_id",
            "trust_tier",
            "qualification_status",
            "limit",
            "include_external",
        ] {
            assert!(search["inputSchema"]["properties"].get(name).is_none());
        }
        for name in [
            "cccc_file_send",
            "cccc_message_reply",
            "cccc_inbox_read",
            "cccc_code_exec",
            "cccc_shell",
        ] {
            let tool = catalog.iter().find(|t| t["name"] == name).expect("tool");
            assert_eq!(tool["annotations"]["readOnlyHint"], false, "{name}");
        }
        let read = catalog
            .iter()
            .find(|t| t["name"] == "cccc_file")
            .expect("read");
        assert_eq!(
            read["inputSchema"]["properties"]["action"]["enum"],
            serde_json::json!(["read", "info", "blob_path"])
        );
        assert_eq!(
            read["inputSchema"]["properties"]["action"]["default"],
            "read"
        );
        assert!(read["inputSchema"]["properties"].get("to").is_none());
        let send = catalog
            .iter()
            .find(|t| t["name"] == "cccc_file_send")
            .expect("send");
        assert!(send["inputSchema"]["properties"].get("action").is_none());
        assert_eq!(send["inputSchema"]["required"], serde_json::json!(["path"]));
    }

    #[test]
    fn the_question_schema_states_the_contract_limits() {
        use cccc_contracts::reply_question::{
            MAX_LABEL_CHARS, MAX_NOTE_CHARS, MAX_PROMPT_CHARS, OPTION_IDS,
        };
        let catalog = super::catalog();
        let send = catalog
            .iter()
            .find(|t| t["name"] == "cccc_message_send")
            .expect("send");
        let question = &send["inputSchema"]["properties"]["question"]["properties"];
        let files = &send["inputSchema"]["properties"]["question_files"];
        assert_eq!(files["type"], "array");
        assert_eq!(files["items"]["type"], "string");
        assert_eq!(files["minItems"], 1);
        assert_eq!(files["maxItems"], 10);
        let options = &question["options"];
        assert_eq!(options["maxItems"], OPTION_IDS.len());
        assert_eq!(
            question["recommended"]["properties"]["option_id"]["enum"],
            serde_json::json!(OPTION_IDS)
        );
        assert_eq!(question["prompt"]["maxLength"], MAX_PROMPT_CHARS);
        assert_eq!(
            options["items"]["properties"]["label"]["maxLength"],
            MAX_LABEL_CHARS
        );
        assert_eq!(
            options["items"]["properties"]["consequence"]["maxLength"],
            MAX_NOTE_CHARS
        );
        assert_eq!(
            question["recommended"]["properties"]["reason"]["maxLength"],
            MAX_NOTE_CHARS
        );
    }
}
