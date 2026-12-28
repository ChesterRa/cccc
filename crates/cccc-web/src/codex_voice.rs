use cccc_contracts::codex_voice::relay::{VoiceRelayPrincipal, VoiceTarget, VoiceTargetView};
use cccc_core::HomeLayout;
use cccc_core::codex_voice_settings::ResolvedAgentRuntime;
use cccc_daemon::experimental_codex_voice::{
    AnalystLifecycleEvent, CodexVoiceAnalyst, CodexVoiceCall, GrokRealtimeConnection,
    GroupWaitDeadline, LaunchConfig, RealtimeCallConfig, create_grok_connection,
    create_realtime_answer_with_instructions,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::ledger_event_hub::LedgerEventHub;

#[cfg(all(test, unix))]
mod acp_regression_tests;
mod active_session;
mod analyst_events;
mod analyst_runtime;
mod analyst_settings;
mod analyst_tasks;
mod analyst_terminal;
mod chet_events;
pub(crate) mod chet_lifecycle;
#[cfg(all(test, unix))]
mod grok_tests;
mod held;
mod notifications;
pub(crate) use notifications::notification_result_text;
mod persistence;
#[cfg(test)]
mod persona_tests;
pub(crate) mod realtime;
#[cfg(test)]
mod realtime_tests;
pub(crate) mod restart;
mod sessions_lifecycle;
mod sessions_start;
#[cfg(all(test, unix))]
mod socket_tests;
pub(crate) mod start_error;
#[cfg(test)]
mod tests;

const CONNECTION_UNATTACHED: u8 = 0;
const CONNECTION_ATTACHED: u8 = 1;
const CONNECTION_CLOSING: u8 = 2;

#[derive(Debug, Clone)]
pub(crate) struct SessionInfo {
    pub provider: cccc_contracts::codex_voice::VoiceProvider,
    pub generation: String,
    pub analyst_generation: Option<String>,
    pub mode: cccc_contracts::codex_voice::VoiceCallMode,
    pub voice: String,
    pub connected: bool,
    pub target: Option<(VoiceTargetView, u64)>,
}

#[derive(Debug, Clone)]
pub(crate) struct AnalystInfo {
    pub runtime: cccc_contracts::ActorRuntime,
    pub generation: String,
    pub tui_ready: bool,
    pub phase: String,
    pub last_result: String,
    pub warning: String,
    pub structured: bool,
    pub queued_inputs: usize,
    pub permissions: Vec<serde_json::Value>,
    pub progress: String,
    pub last_error: String,
    pub manual_tasks: Vec<ManualAnalystTask>,
    pub manual_task_id: Option<String>,
}

use cccc_daemon::session_owner::chet::manual::ManualAnalystTask;

#[derive(Debug, Clone)]
pub(crate) struct VoiceState {
    pub call: Option<SessionInfo>,
    pub analyst: Option<AnalystInfo>,
}

pub(crate) struct StartedSession {
    pub session: Arc<ActiveSession>,
    pub answer_sdp: String,
    pub provider_connection: Option<GrokRealtimeConnection>,
    pub newly_created: bool,
}

pub(crate) enum StartOutcome {
    Started(StartedSession),
    Busy(SessionInfo),
}

#[derive(Debug, Default)]
struct AnalystSnapshot {
    phase: String,
    last_result: String,
    warning: String,
    progress: String,
    last_error: String,
    manual_tasks: Vec<ManualAnalystTask>,
    manual_task_id: Option<String>,
}

pub(crate) struct AnalystRuntime {
    profile_home: Option<HomeLayout>,
    workdir: PathBuf,
    analyst: Arc<CodexVoiceAnalyst>,
    launch_runtime: ResolvedAgentRuntime,
    provider_workspace_path: Option<serde_json::Value>,
    terminal: cccc_daemon::session_owner::chet::terminal::Terminal,
    terminal_retired: AtomicBool,
    chet_live: StdMutex<std::collections::HashMap<uuid::Uuid, chet_events::LivePhase>>,
    chet_voice: StdMutex<std::collections::HashMap<String, uuid::Uuid>>,
    chet_writer: StdMutex<Option<tokio::sync::mpsc::Sender<chet_events::HistoryCommand>>>,
    chet_history_task: StdMutex<Option<JoinHandle<()>>>,
    snapshot: StdMutex<AnalystSnapshot>,
    monitor: StdMutex<Option<JoinHandle<()>>>,
}

pub(crate) struct ActiveSession {
    verbosity: cccc_contracts::voice_notifications::VoiceVerbosity,
    notification_paused: tokio::sync::watch::Sender<bool>,
    call: Arc<CodexVoiceCall>,
    analyst: StdMutex<Option<Arc<AnalystRuntime>>>,
    client_session_id: String,
    offer_digest: [u8; 32],
    answer_sdp: String,
    provider_connection: Option<GrokRealtimeConnection>,
    voice: String,
    connection_state: AtomicU8,
    realtime: Option<RealtimeTarget>,
}

pub(crate) struct RealtimeTarget {
    pub principal: VoiceRelayPrincipal,
    pub admission: Mutex<()>,
    pub cancelled: Arc<AtomicBool>,
    initial: VoiceTarget,
    current: StdMutex<(SelectedVoiceTarget, u64)>,
    group_context: AtomicBool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SelectedVoiceTarget {
    pub view: VoiceTargetView,
    pub member: Option<VoiceMemberBinding>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct VoiceMemberBinding {
    pub group_generation: String,
    pub scope_key: String,
    pub member_generation: String,
}

pub(crate) struct SessionAttachment {
    session: Arc<ActiveSession>,
}

#[derive(Default)]
struct ManagedState {
    active: Option<Arc<ActiveSession>>,
    analyst: Option<Arc<AnalystRuntime>>,
    fresh_start: Option<chet_lifecycle::FreshStart>,
    /// Deadlines of Group work waiting for admission, including through a pause.
    group_waits: Vec<ChetGroupWait>,
}

enum AnalystStart {
    Automatic,
    Explicit,
    Fresh {
        workdir: PathBuf,
        runtime: ResolvedAgentRuntime,
    },
}

struct ChetGroupWait {
    input_id: uuid::Uuid,
    group_id: String,
    wait: Weak<GroupWaitDeadline>,
}

pub(crate) struct PreparedChet {
    state: tokio::sync::OwnedMutexGuard<ManagedState>,
    analyst: Arc<AnalystRuntime>,
}

pub(crate) struct AnalystSettingsOutcome {
    pub analyst: Option<AnalystInfo>,
    pub restarted: bool,
    pub started_new_session: bool,
    pub discarded_work: bool,
}

#[derive(Clone)]
pub(crate) struct CodexVoiceSessions {
    state: Arc<Mutex<ManagedState>>,
    // Registration must see the current owner even while an earlier input
    // holds state awaiting a provider receipt. Updated by set_chet_owner.
    daemon_owned: Arc<AtomicBool>,
    registration_owner: Arc<StdMutex<Weak<AnalystRuntime>>>,
    restart_phase: Arc<AtomicU8>,
    cleanup_gate: Arc<Mutex<()>>,
    /// Keep input order while waiting for a Runtime outside the manager lock.
    /// Stop and registration must not wait on this gate.
    chet_input_gate: Arc<Mutex<()>>,
    chet_preparing: Arc<StdMutex<std::collections::HashSet<uuid::Uuid>>>,
    chet_history_write_failed: Arc<AtomicBool>,
    /// True once this Web process owns `chet-group-input.lock` and finished `load_known`.
    chet_group_input_active: Arc<AtomicBool>,
    /// Advances when Chet's admission of an input ends without confirmation.
    /// Inputs already waiting for Chet are then not started, rather than
    /// handed to the Chet that replaces the one in doubt.
    chet_admission_epoch: Arc<AtomicU64>,
    /// A recognized reason the last Chet start failed, shown until Chet runs.
    chet_start_problem: Arc<StdMutex<Option<serde_json::Value>>>,
    /// How many Group messages wait after Chet's turn failed, and until when.
    chet_backoff: Arc<StdMutex<Option<serde_json::Value>>>,
    process_recovery: Option<crate::VoiceProcessRecovery>,
}

#[derive(Debug)]
pub(crate) enum ChetSubmitError {
    NotStarted,
    Unconfirmed,
}

#[derive(Debug)]
pub(crate) enum RealtimeChetSubmitError {
    NotStarted {
        reason: &'static str,
        error: anyhow::Error,
    },
    Unconfirmed {
        input_id: uuid::Uuid,
        error: anyhow::Error,
    },
}

impl CodexVoiceSessions {
    pub(crate) fn process_recovery(&self) -> Option<crate::VoiceProcessRecovery> {
        self.process_recovery.clone()
    }
}
