#[cfg(test)]
use super::codex_voice_analyst::AnalystEvent;
use super::codex_voice_analyst::{AnalystSession, LaunchConfig, TurnReceipt};
use super::codex_voice_lifecycle::{
    AnalystLifecycle, AnalystLifecycleEvent, AnalystTurnOrigin, VoiceDelegationAdmission,
};
use cccc_core::HomeLayout;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

mod analyst;
mod call;
mod delegation;
mod handle;
mod lease;
mod projection;
mod provider;
#[cfg(test)]
mod tests;

pub use delegation::{
    ProviderDelegation, parse_provider_delegation, parse_provider_delegation_for,
};
use lease::CallLease;
use projection::CallState;
pub use projection::FinalProjection;
pub use provider::{
    DEFAULT_REALTIME_VOICE, GrokRealtimeConnection, REALTIME_VOICES, RealtimeCallConfig,
    RealtimeCallError, create_grok_connection, create_realtime_answer,
    create_realtime_answer_with_instructions, default_realtime_voice, grok_credentials_available,
    realtime_greeting_commands, realtime_notice_commands, realtime_voices, validate_provider_voice,
    validate_realtime_voice,
};

/// A handle to Chet's execution. Calls and Web connections can come and go
/// while the original owner retains the process, queue and approvals.
pub struct CodexVoiceAnalyst(Binding);

enum Binding {
    Local(LocalAnalyst),
    Managed(Arc<crate::session_owner::chet::Remote>),
}

struct LocalAnalyst {
    instance: String,
    session: Arc<AnalystSession>,
    lifecycle: Arc<AnalystLifecycle>,
    group_terminal_lease: std::sync::Mutex<Option<cccc_client::DaemonStream>>,
}

/// Internal owner for one live Codex Voice audio call.
///
/// Media transport remains outside this type. It owns only the existing global
/// microphone lease, call-generation fencing, and at-most-once local context
/// projection. Stopping it never stops the shared warm Analyst.
pub struct CodexVoiceCall {
    provider: cccc_contracts::codex_voice::VoiceProvider,
    generation: String,
    application_context: Option<cccc_contracts::codex_voice::VoiceApplicationContext>,
    analyst: Mutex<Option<Arc<CodexVoiceAnalyst>>>,
    realtime: bool,
    lease: CallLease,
    state: tokio::sync::Mutex<CallState>,
}
