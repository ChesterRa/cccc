use serde::{Deserialize, Serialize};

pub const ATTACH_OP: &str = "group_terminal_attach";

/// The currently running terminal in a Group. Its opaque generation changes on
/// each start and is absent when there is no running terminal to attach to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalStatus {
    pub group_id: String,
    pub running: bool,
    pub generation: Option<String>,
}
