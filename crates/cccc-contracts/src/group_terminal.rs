use serde::{Deserialize, Serialize};

/// A CLI selection for one shell. It does not identify an actor or authorize a request.
pub const CLI_SELECTION_ENV: &str = "CCCC_CLI_TERMINAL";
pub const ATTACH_OP: &str = "group_terminal_attach";
pub const CHET_LEASE_OP: &str = "group_terminal_chet_lease";
pub const CHET_INSTANCE_ENV: &str = "CCCC_GROUP_TERMINAL_CHET_INSTANCE";
pub const CHET_INSTANCE_ARG: &str = "_cccc_group_terminal_chet_instance";
pub const MEMBER_GENERATION_ARG: &str = "_cccc_group_terminal_member_generation";
pub const MEMBER_INSTANCE_ARG: &str = "_cccc_group_terminal_member_instance";
pub const MEMBER_INSTANCE_ENV: &str = "CCCC_GROUP_TERMINAL_MEMBER_INSTANCE";
/// Payload limit for the length-prefixed input on a Group terminal attachment.
/// It matches the WebSocket message limit after the input opcode is removed.
pub const MAX_INPUT_FRAME_BYTES: usize = (64 << 20) - 1;

/// The currently running terminal in a Group. Its opaque generation changes on
/// each start and is absent when there is no running terminal to attach to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalStatus {
    pub group_id: String,
    pub running: bool,
    pub generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collaboration: Option<GroupTerminalCollaborationStatus>,
}

/// The terminal status read includes the daemon's current Chet availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalStatusResponse {
    #[serde(flatten)]
    pub terminal: GroupTerminalStatus,
    pub chet_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GroupTerminalInvitee {
    Member { actor_id: String },
    Chet,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalCollaborationStatus {
    pub rev: u64,
    pub invited: Option<GroupTerminalInvitee>,
    pub paused: bool,
    pub lock: Option<GroupTerminalLockStatus>,
    pub recent_writes: Vec<GroupTerminalRecentWrite>,
    pub interrupted_paste_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalLockStatus {
    pub request_id: String,
    pub reason: String,
    pub minutes: u8,
    pub expires_at_ms: Option<u64>,
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTerminalWriteAction {
    Run,
    Keys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTerminalWriteResult {
    NotWritten,
    Written,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalRecentWrite {
    pub at_ms: u64,
    pub action: GroupTerminalWriteAction,
    pub text: String,
    pub result: GroupTerminalWriteResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalScreen {
    pub rows: Vec<String>,
    pub cursor: (u16, u16),
    pub alternate_screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTerminalRejection {
    NotInvited,
    Paused,
    Locked,
    NoVersion,
    InputChanged,
    InputPending,
    UserPasting,
    SecretInput,
    InvalidInput,
    RequestIdReused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalReceipt {
    pub request_id: String,
    pub result: GroupTerminalWriteResult,
    pub reason: Option<GroupTerminalRejection>,
}
