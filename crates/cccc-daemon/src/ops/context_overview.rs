use cccc_core::context::ContextDoc;
use serde_json::{Value, json};

pub(super) fn project(document: ContextDoc, version: String) -> Value {
    let tasks_version = format!("tasksv:{}", document.tasks_revision);
    let coordination = super::brief(&document);
    json!({
        "version":version,
        "tasks_version":tasks_version,
        "coordination":coordination,
        "agent_states":super::agent_states(document.agent_states),
        "actors_runtime":[],
        "meta":document.meta,
    })
}
