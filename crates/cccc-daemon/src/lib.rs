#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
pub mod antigravity_acp_setup;
mod connect_transport;
pub mod deepseek_setup;
mod diagnostic_log;
mod direct_channel;
mod direct_tls;
mod dispatch;
mod dispatch_concurrency;
mod dispatch_timing;
mod host_status;
mod ops;
mod paths;
mod process;
mod process_tree;
mod runtime_start_gate;
mod server;
mod server_actor_activity;
mod server_automation;
mod server_connection;
mod server_connections;
mod server_events_stream;
mod server_lifecycle;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod server_memory;
mod server_terminal_attach;
pub mod session_node_host;
pub mod session_owner;

pub use dispatch::dispatch as handle_request;
pub use paths::DaemonPaths;
pub use process::{DetachedDaemon, StartOutcome};
pub use server::{run, run_with_diagnostics, run_with_diagnostics_resuming};
pub use server_lifecycle::stop_every_runtime;

/// Best-effort provider stop requests for managed Actor sessions registered in
/// this process (Claude Agent View). This does not address a detached daemon
/// or Voice Analyst, and never waits for provider job disappearance.
pub async fn request_managed_session_stop() {
    ops::local_headless::kill_all_requests().await;
}

/// Return the recorded Web binding only when its process and signed readiness
/// endpoint still match the persisted runtime identity.
pub fn live_web_binding(home: &cccc_core::HomeLayout) -> Option<(String, u16)> {
    crate::ops::validated_live_web_binding(home)
        .ok()
        .map(|binding| (binding.host, binding.port))
}

pub use crate::ops::web_bearer;

/// Opt-in, compatibility-pinned Codex Realtime Voice building blocks.
///
/// This API is intentionally experimental. It owns no ledger schema or roster
/// identity and may change when the upstream private Voice protocol changes.
pub mod experimental_codex_voice {
    pub use crate::ops::codex_voice_analyst::{
        AcpAuthenticationRequired, LaunchConfig, TurnReceipt, hermes_setup_required,
        untrusted_claude_workspace,
    };
    pub use crate::ops::codex_voice_controller::{
        CodexVoiceAnalyst, CodexVoiceCall, DEFAULT_REALTIME_VOICE, FinalProjection,
        GrokRealtimeConnection, ProviderDelegation, REALTIME_VOICES, RealtimeCallConfig,
        RealtimeCallError, create_grok_connection, create_realtime_answer,
        create_realtime_answer_with_instructions, default_realtime_voice,
        grok_credentials_available, parse_provider_delegation, parse_provider_delegation_for,
        realtime_greeting_commands, realtime_notice_commands, realtime_voices,
        validate_provider_voice, validate_realtime_voice,
    };
    pub use crate::ops::codex_voice_lifecycle::{
        AnalystCompletionSource, AnalystLifecycleEvent, AnalystTurnOrigin, GroupWaitDeadline,
        VoiceDelegationAdmission,
    };
    pub use crate::ops::hermes_runtime::{
        HermesLaunchFailure, check_hermes_profile,
        request_terminal_interrupt as request_hermes_terminal_interrupt,
    };
    pub use crate::ops::{GrokWorkspaceKey, grok_provider_cwd};
}
