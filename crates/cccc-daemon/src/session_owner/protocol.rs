use cccc_contracts::{Actor, Event};
use cccc_core::GroupDoc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(super) const CONTRACT: u32 = 3;
pub(super) const ACCEPTED_CONTRACTS: &[u32] = &[1, 2, CONTRACT];
pub(super) const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// An operation belongs to one live owner instance and one control stream.
/// A sequence is allocated when that stream writes, never by a worker in advance.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) struct OperationId {
    pub instance: String,
    pub epoch: u64,
    pub sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct ActorRef {
    pub group_id: String,
    pub actor_id: String,
    pub actor_created_at: String,
    pub generation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct OperationSource {
    pub actor: ActorRef,
    pub event_ids: Vec<String>,
    /// Detect a caller accidentally reusing source references for other input.
    pub input_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum OperationState {
    Pending,
    Finished {
        result: Result<Value, Failure>,
    },
    /// Terminal: this closed epoch can no longer admit this sequence.
    NotAdmitted,
    /// Missing detail is never permission to submit the input again.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Failure {
    pub code: String,
    pub message: String,
    /// Evidence that a launch never started the member. Owners from before it
    /// existed omit it, and their launch failures stay unproven.
    #[serde(
        default,
        deserialize_with = "cccc_contracts::not_started::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub not_started: Option<cccc_contracts::NotStarted>,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Failure {}

impl Failure {
    pub(super) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            not_started: None,
        }
    }

    pub(super) fn never_started(mut self, reason: Option<cccc_contracts::NotStarted>) -> Self {
        self.not_started = reason;
        self
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum PreparedLaunch {
    Managed {
        group: GroupDoc,
        actor: Actor,
        host_environment: std::collections::BTreeMap<String, String>,
        /// The controller's global resume setting (`CCCC_RUNTIME_RESUME`).
        /// Claude's host snapshot is filtered, so it travels on its own and
        /// never enters a provider environment or launch fingerprint. Older
        /// controllers omit it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<bool>,
    },
    Pty {
        spec: cccc_runtime::LaunchSpec,
        history: cccc_runtime::HistoryConfig,
        launch: cccc_runtime::ActorLaunch,
        preamble: String,
    },
    DeepSeek {
        group: GroupDoc,
        actor: Actor,
        cwd: std::path::PathBuf,
        private_values: Vec<String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Mutation {
    Chet {
        command: Value,
    },
    BrowserEnsure {
        spec: super::browser::BrowserLaunchSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        programs: Option<super::browser::BrowserPrograms>,
    },
    BrowserPagesSet {
        resource_id: String,
        instance: String,
        sessions: Vec<super::browser::BrowserPage>,
    },
    BrowserClose {
        resource_id: String,
        instance: String,
    },
    Start {
        actor: ActorRef,
        launch: Box<PreparedLaunch>,
    },
    Stop {
        actor: ActorRef,
    },
    StopAll,
    Submit {
        source: OperationSource,
        group: Box<GroupDoc>,
        actor: Box<Actor>,
        events: Vec<Event>,
        text: String,
    },
    Permission {
        actor: ActorRef,
        request_id: String,
        allow: bool,
    },
    Interaction {
        actor: ActorRef,
        request_id: String,
        reply: Value,
    },
    CancelTurn {
        actor: ActorRef,
    },
    EnsureViewer {
        actor: ActorRef,
    },
    DetachViewer {
        actor: ActorRef,
    },
    PauseConfirmation {
        actor: ActorRef,
    },
    RetryConfirmation {
        actor: ActorRef,
    },
    Acknowledge {
        operation: OperationId,
    },
    Terminal {
        actor: ActorRef,
        action: TerminalAction,
    },
    GroupTerminal {
        target: GroupTerminalRef,
        action: GroupTerminalAction,
    },
    Retire,
    Recovery {
        action: super::RecoveryAction,
    },
}

impl Mutation {
    pub(super) fn source(&self) -> Option<&OperationSource> {
        match self {
            Self::Submit { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Request {
    ChetReply {
        epoch: u64,
        ticket: uuid::Uuid,
    },
    BrowserResources,
    McpRegister {
        report: cccc_core::owned_mcp::Registration,
    },
    Hello {
        contract: u32,
    },
    Acquire {
        contract: u32,
        instance: String,
    },
    Mutate {
        epoch: u64,
        sequence: u64,
        mutation: Box<Mutation>,
    },
    Snapshot,
    RecoveryList,
    Query {
        operation: OperationId,
    },
    Find {
        source: OperationSource,
    },
    FindEvent {
        group_id: String,
        actor_id: String,
        actor_created_at: String,
        event_id: String,
    },
    TerminalRead {
        actor: ActorRef,
        read: TerminalRead,
    },
    GroupTerminalRead {
        target: GroupTerminalRef,
        read: GroupTerminalRead,
    },
    GroupTerminalStream {
        target: GroupTerminalRef,
        epoch: u64,
        request: cccc_contracts::DaemonRequest,
    },
    TerminalStream {
        actor: ActorRef,
        epoch: u64,
        request: cccc_contracts::DaemonRequest,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub(super) enum Response {
    ChetAdmitted {
        epoch: u64,
        ticket: uuid::Uuid,
    },
    ChetReply {
        value: Value,
        occupied: bool,
    },
    BrowserResources {
        resources: Vec<super::browser::BrowserResource>,
    },
    Hello {
        contract: u32,
        instance: String,
        pid: u32,
        build: Value,
        accepting_starts: bool,
        #[serde(default)]
        mcp_registration: u32,
    },
    McpRegistered {
        registration: u32,
        instance: String,
        launch_id: String,
    },
    Acquired {
        epoch: u64,
    },
    Admitted {
        operation: OperationId,
    },
    Snapshot {
        #[serde(flatten)]
        snapshot: OwnerSnapshot,
    },
    Operation {
        state: OperationState,
    },
    Found {
        operations: Vec<OperationId>,
    },
    FoundEvent {
        operations: Vec<ExecutionFact>,
    },
    Acknowledged,
    Retired,
    Recovery {
        value: Value,
    },
    Terminal {
        value: Value,
    },
    Failed {
        error: Failure,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum TerminalRead {
    History {
        before: Option<u64>,
        limit: usize,
    },
    Retained,
    RetainedTail {
        limit: usize,
    },
    Since {
        after: u64,
        limit: usize,
    },
    Replay {
        after: u64,
        end: Option<u64>,
        limit: usize,
    },
    LastOutput,
    BracketedPaste,
    Writable {
        attachment_id: u64,
    },
    /// The PTY's `(cols, rows)`, which every attachment shows. An older owner
    /// rejects it, and callers then report no size.
    Size,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum TerminalAction {
    ReleaseStartupInput {
        generation: String,
    },
    Write {
        data: Vec<u8>,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    ResizeAttachment {
        attachment_id: u64,
        cols: u16,
        rows: u16,
    },
    Clear,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct GroupTerminalRef {
    pub group_id: String,
    pub generation: String,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum GroupTerminalState {
    Starting,
    Running,
    Exited,
    Unconfirmed,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct GroupTerminalSnapshot {
    pub target: GroupTerminalRef,
    pub state: GroupTerminalState,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum GroupTerminalRead {
    Status,
    CurrentAgent,
    Attachment { attachment_id: u64 },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum GroupTerminalAction {
    Start {
        launch: cccc_runtime::group_terminal::GroupTerminalLaunch,
    },
    Stop,
    Control {
        control: cccc_runtime::group_terminal::GroupTerminalControl,
    },
    Revoke {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
    },
    Resize {
        attachment_id: u64,
        cols: u16,
        rows: u16,
    },
    Read {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
        cursor: Option<u64>,
        wait_ms: u64,
        limit: usize,
        version: String,
    },
    Write {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
        input: cccc_runtime::group_terminal::GroupTerminalInput,
        version: String,
        request_id: String,
    },
    Receipt {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
        request_id: String,
    },
    Lock {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
        request_id: String,
        reason: String,
        minutes: u8,
    },
    Release {
        agent: cccc_runtime::group_terminal::GroupTerminalAgent,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ExecutionFact {
    pub operation: OperationId,
    pub source: OperationSource,
    pub state: OperationState,
}

/// Deliberately omit private session IDs, inputs, approvals, and outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ChetState {
    Empty,
    Starting,
    Held,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct OwnerSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chet: Option<ChetState>,
    pub actors: Vec<ActorSnapshot>,
    pub browsers: Vec<BrowserSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_terminals: Option<Vec<GroupTerminalSnapshot>>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct BrowserSnapshot {
    pub resource: super::browser::BrowserResource,
    /// A complete page mapping was published in the current control epoch.
    /// Native browser liveness alone does not establish Web reattachment.
    pub reattached: bool,
}

impl BrowserSnapshot {
    pub(super) fn identities(&self) -> impl Iterator<Item = super::receipt::AgentIdentity> + '_ {
        self.resource.sessions.iter().filter_map(|page| {
            page.actor
                .as_ref()
                .map(|actor| super::receipt::AgentIdentity {
                    group_id: actor.group_id.clone(),
                    actor_id: actor.actor_id.clone(),
                    actor_created_at: actor.actor_created_at.clone(),
                    generation: Some(format!(
                        "browser:{}:{}",
                        self.resource.resource_id, page.target_id
                    )),
                    owner_id: Some(self.resource.owner_id.clone()),
                })
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ActorSnapshot {
    pub actor: ActorRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<super::mcp::Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) observation_error: Option<Failure>,
    pub owner: Option<crate::ops::actor_runtime::RegisteredOwner>,
    pub terminal: Option<cccc_runtime::SessionStatus>,
    // SessionStatus's public encoding deliberately omits the private launch.
    pub terminal_launch: Option<cccc_runtime::ActorLaunch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_program_status: Option<cccc_runtime::TerminalProgramObservation>,
    pub managed_status: Option<crate::ops::local_headless::HeadlessStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deepseek_turn: Option<crate::ops::local_headless::HeadlessStatus>,
    pub provider_exited: bool,
    pub workspace: Option<crate::ops::actor_runtime::LaunchWorkspace>,
    pub structured: Option<Value>,
    pub ready_for_mail_notice: bool,
    pub waiting_for_workspace_trust: bool,
    pub confirmation_terminal: bool,
    pub confirmation_pending: bool,
    pub confirmation_paused: bool,
}
