//! Explicit capabilities of an update candidate. Missing declarations do not
//! establish compatibility with retained owners or their managed MCPs.

use serde::{Deserialize, Serialize};

/// This response is emitted only before a shutdown is selected. Other failures
/// do not authorize withdrawing an update's startup fence.
pub const PRESERVATION_REFUSED: &str = "keep_preflight_refused";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateCapabilities {
    pub local_restart: bool,
    pub preserve_agents: bool,
    pub intent_schemas: Vec<u32>,
    pub owner_contracts: Vec<u32>,
    pub mcp_registration_apis: Vec<u32>,
    pub mcp_daemon_contracts: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentIdentity {
    pub group_id: String,
    pub actor_id: String,
    pub actor_created_at: String,
    pub generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
}

/// A Group terminal's shell as a session owner holds it: its Group, the shell's
/// generation and the owner. It carries no environment value or terminal content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GroupTerminalIdentity {
    pub group_id: String,
    pub generation: String,
    pub owner_id: String,
}

/// The Group terminals the live session owners hold, as a check found them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalObservations {
    pub running: Vec<GroupTerminalIdentity>,
    pub unconfirmed: Vec<GroupTerminalIdentity>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentObservations {
    pub running: Vec<AgentIdentity>,
    pub unconfirmed: Vec<AgentIdentity>,
    pub unavailable_owners: Vec<String>,
    pub group_terminals: GroupTerminalObservations,
}

/// Keep the declaration with the image that produced it. A final stop must
/// not use another check's capabilities for the intent's selected build.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateCandidate {
    pub build: crate::attended_update::BuildIdentity,
    pub capabilities: UpdateCapabilities,
}

/// A preview is not authority to stop: the daemon repeats this decision at
/// its final shutdown boundary against the current owner observations.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeepDecision {
    pub allowed: bool,
    pub refusals: Vec<KeepRefusal>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeepRefusal {
    pub code: String,
    pub group_id: Option<String>,
    pub actor_id: Option<String>,
    pub owner_id: Option<String>,
    pub display_name: Option<String>,
    pub message: String,
}

impl KeepDecision {
    pub fn unsupported() -> Self {
        Self::refused(
            "keep_not_supported",
            "This host or candidate cannot keep agents running through a restart.",
        )
    }

    pub fn unavailable() -> Self {
        Self::refused(
            "owner_unreachable",
            "CCCC could not read the current session holders; preservation is unconfirmed.",
        )
    }

    fn refused(code: &str, message: &str) -> Self {
        Self {
            allowed: false,
            refusals: vec![KeepRefusal {
                code: code.into(),
                message: message.into(),
                group_id: None,
                actor_id: None,
                owner_id: None,
                display_name: None,
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_declaration_leaves_every_missing_capability_unknown() {
        let partial: UpdateCapabilities = serde_json::from_value(serde_json::json!({
            "mcp_daemon_contracts": [2],
            "additional_capability": {"revision": 3}
        }))
        .expect("read only the declarations this build understands");
        assert_eq!(partial.mcp_daemon_contracts, vec![2]);
        assert!(!partial.local_restart);
        assert!(!partial.preserve_agents);
        assert!(partial.intent_schemas.is_empty());
        assert!(partial.owner_contracts.is_empty());
        assert!(partial.mcp_registration_apis.is_empty());
        let absent: UpdateCapabilities = serde_json::from_value(serde_json::json!({}))
            .expect("no declarations is not a parse error");
        assert_eq!(absent, UpdateCapabilities::default());
    }
}
