use cccc_contracts::{ActorRuntime, RuntimeMode};
use cccc_core::HomeLayout;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::broadcast;

mod acp;
pub(crate) use acp::{sanitize_diagnostic, sanitize_multiline as sanitize_multiline_diagnostic};
mod antigravity;
mod claude;
pub(crate) use claude::capture_host_environment as claude_host_environment;
pub(super) use claude::config_dir as claude_config_dir;
pub(super) use claude::{
    validate_arguments as validate_claude_arguments,
    validate_model_flag as validate_claude_model_flag,
};
mod control;
mod grok;
pub(crate) use grok::accepts_session_id as grok_accepts_session_id;
mod grok_voice_auth;
mod hermes_gateway;
pub(crate) use grok_voice_auth::{grok_voice_bearer, grok_voice_credentials_available};
mod kilo_input;
mod launch;
pub(crate) use launch::ANALYST_INSTRUCTIONS;
pub(crate) use launch_secretary::{
    INSTRUCTIONS as SECRETARY_INSTRUCTIONS, cleanup_secretary_runtime, secretary_cleanup_pending,
};
mod launch_antigravity;
mod native_acp;
pub(super) fn validate_omp_acp_command(command: &[String]) -> io::Result<()> {
    native_acp::options(ActorRuntime::Omp, command).map(drop)
}
pub(crate) use native_acp::{
    hermes_profile, hermes_setup, name as native_acp_name, valid_id as valid_native_acp_id,
};
mod launch_claude;
mod launch_codex;
mod launch_command;
pub(super) use launch_command::{
    codex_app_server_command, codex_member_arguments, is_bare_runtime_program,
};
mod launch_deepseek;
mod launch_limits;
pub(super) use launch_limits::CodexLimits;
pub(crate) use launch_limits::UnkeptLimit;
mod launch_grok;
mod launch_native_acp;
mod launch_opencode;
mod launch_pi;
mod launch_secretary;
pub(crate) mod lifecycle_timing;
mod native_input;
mod opencode;
pub(super) use opencode::{matches_opencode_auto_switch, validate_kilo_member_command};
mod pi_rpc;
pub(super) use pi_rpc::PiPromptRejected;
#[cfg(test)]
pub(crate) use pi_rpc::{
    CAPTURED_LENGTH_STOP as CAPTURED_PI_LENGTH_STOP, CAPTURED_TOOL_TURN as CAPTURED_PI_TOOL_TURN,
    replay_captured_turn as replay_captured_pi_turn,
};
mod process;
mod protocol;
#[cfg(test)]
mod tests;
mod turns;

/// Only positive evidence about the selected program may cross the Chet owner
/// boundary. No provider output, command line or filesystem path is carried.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(tag = "failure", rename_all = "snake_case")]
pub enum ProgramProblem {
    CommandNotFound,
    ClaudeOutdated {
        installed: (u64, u64, u64),
        required: (u64, u64, u64),
    },
}

impl ProgramProblem {
    /// The Web can host the launch itself or receive the owner's typed reply.
    pub fn from_error(error: &anyhow::Error) -> Option<Self> {
        if let Some(problem) = error.downcast_ref::<Self>() {
            return Some(*problem);
        }
        let cause = error.downcast_ref::<io::Error>()?;
        if super::not_started::from_io(cause) == Some(cccc_contracts::NotStarted::Command) {
            return Some(Self::CommandNotFound);
        }
        cause.get_ref()?.downcast_ref::<Self>().copied()
    }
}

impl std::fmt::Display for ProgramProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CommandNotFound => {
                f.write_str("The configured runtime command could not be found.")
            }
            Self::ClaudeOutdated {
                installed: (a, b, c),
                required: (x, y, z),
            } => write!(
                f,
                "The Claude Code launcher reported {a}.{b}.{c}. CCCC requires {x}.{y}.{z} or newer."
            ),
        }
    }
}

impl std::error::Error for ProgramProblem {}

pub(crate) fn managed_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            // Unoptimized Claude launch/resume paths exceed the default 2 MiB.
            // Reserve bounded headroom for this runtime's worker/pool threads.
            .thread_stack_size(4 * 1024 * 1024)
            .thread_name("cccc-managed-agent")
            .enable_all()
            .build()
            .expect("build shared managed Agent runtime")
    })
}

/// Starts a launch on the runtime's own threads, which last as long as the
/// process. `block_on` would run it on the caller instead, with a smaller stack,
/// and Grok on Linux exits when the thread that started it does.
pub(crate) fn spawn_launch<F>(launch: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future<Output: Send> + Send + 'static,
{
    managed_runtime().spawn(launch)
}

pub(crate) fn claude_confirmation_launch(error: &io::Error) -> Option<&claude::ConfirmationLaunch> {
    claude::confirmation_launch(error)
}

/// The workspace Claude Code refused to launch in because its trust prompt was never accepted.
pub fn untrusted_claude_workspace(error: &io::Error) -> Option<&std::path::Path> {
    claude::untrusted_workspace(error)
}

/// Whether Hermes refused to launch because its initial interactive setup has not been completed.
pub fn hermes_setup_required(error: &io::Error) -> bool {
    hermes_setup(error).is_some()
}

/// An observed provider authentication refusal before an ACP session is admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcpAuthenticationRequired {
    OmpSetup,
    AntigravitySignIn,
    QoderSignIn,
    VibeCredentials,
    CopilotSignIn,
    KimiSignIn,
    KiroSignIn,
    DroidSignIn,
    GrokSignIn,
    AuggieSignIn,
}

impl AcpAuthenticationRequired {
    const ALL: [Self; 10] = [
        Self::OmpSetup,
        Self::AntigravitySignIn,
        Self::QoderSignIn,
        Self::VibeCredentials,
        Self::CopilotSignIn,
        Self::KimiSignIn,
        Self::KiroSignIn,
        Self::DroidSignIn,
        Self::GrokSignIn,
        Self::AuggieSignIn,
    ];

    pub const fn runtime(self) -> ActorRuntime {
        match self {
            Self::AntigravitySignIn => ActorRuntime::Antigravity,
            Self::QoderSignIn => ActorRuntime::Qoder,
            Self::OmpSetup => ActorRuntime::Omp,
            Self::VibeCredentials => ActorRuntime::Vibe,
            Self::CopilotSignIn => ActorRuntime::Copilot,
            Self::KimiSignIn => ActorRuntime::Kimi,
            Self::KiroSignIn => ActorRuntime::Kiro,
            Self::DroidSignIn => ActorRuntime::Droid,
            Self::GrokSignIn => ActorRuntime::Grok,
            Self::AuggieSignIn => ActorRuntime::Auggie,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::AntigravitySignIn => "antigravity_login_required",
            Self::QoderSignIn => "qoder_login_required",
            Self::OmpSetup => "omp_setup_required",
            Self::VibeCredentials => "vibe_credentials_required",
            Self::CopilotSignIn => "copilot_login_required",
            Self::KimiSignIn => "kimi_login_required",
            Self::KiroSignIn => "kiro_login_required",
            Self::DroidSignIn => "droid_login_required",
            Self::GrokSignIn => "grok_login_required",
            Self::AuggieSignIn => "auggie_login_required",
        }
    }

    pub const fn guidance(self) -> &'static str {
        match self {
            // Single-command sign-ins also have a copy button in web/src/utils/commandError.ts.
            Self::AntigravitySignIn => {
                "Sign in to Antigravity on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again."
            }
            Self::QoderSignIn => {
                "Sign in to Qoder on the CCCC host with `qoder login` (or `qodercli login` when using that command), then start it again."
            }
            Self::OmpSetup => {
                "On the CCCC host, open omp, sign in with /login or configure a provider, select a model with /model, then restart this agent."
            }
            Self::VibeCredentials => {
                "On the CCCC host, run `vibe-acp --setup` or set `MISTRAL_API_KEY` in Vibe's environment, then start it again."
            }
            Self::CopilotSignIn => {
                "Sign in to GitHub Copilot on the CCCC host with `copilot login`, then start it again."
            }
            Self::KimiSignIn => {
                "Sign in to Kimi Code on the CCCC host with `kimi login`, then start it again."
            }
            Self::KiroSignIn => {
                "Sign in to Kiro on the CCCC host with `kiro-cli login` (or set `KIRO_API_KEY` in Kiro's environment), then start it again."
            }
            Self::DroidSignIn => {
                "Set a valid `FACTORY_API_KEY` in Droid's environment on the CCCC host, then start it again."
            }
            Self::GrokSignIn => {
                "Sign in to Grok on the CCCC host with `grok login`, then start it again."
            }
            Self::AuggieSignIn => {
                "Sign in to Auggie on the CCCC host with `auggie auth login`, then start it again."
            }
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.code() == code)
    }

    pub fn from_io(error: &io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref::<Self>().copied()
    }

    pub(crate) fn into_io(self) -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, self)
    }
}

impl std::fmt::Display for AcpAuthenticationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.guidance())
    }
}

impl std::error::Error for AcpAuthenticationRequired {}

#[cfg(test)]
pub(crate) fn claude_workspace_refusal(
    detail: &str,
    workspace: &std::path::Path,
) -> Option<io::Error> {
    claude::workspace_refusal(detail, workspace)
}

pub(crate) fn remove_claude_actor_settings(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> io::Result<()> {
    claude::remove_actor_settings(home, group_id, actor_id)
}

use acp::AcpClient;
use claude::ClaudeClient;
pub(super) use hermes_gateway::CancelledBeforeStart as HermesCancelledBeforeStart;
use pi_rpc::PiRpcClient;
use process::ChildOwner;
use protocol::ProtocolClient;

pub(crate) const MANAGED_RESUMED_INBOX_DRAINED_METHOD: &str =
    "cccc/managedAgent/resumedInboxDrained";
pub(crate) const MANAGED_INBOX_CANCELLED_METHOD: &str = "cccc/managedAgent/inboxCancelled";
pub(crate) const MANAGED_AGENT_DISCONNECTED_METHOD: &str = "cccc/managedAgent/disconnected";
pub(crate) const MANAGED_AGENT_DELEGATION_ATTACHED_METHOD: &str =
    "cccc/managedAgent/delegationAttached";
const CODEX_TURN_CORRELATION_KEY: &str = "cccc_turn_correlation_id";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LaunchConfig {
    pub workdir: PathBuf,
    pub runtime: ActorRuntime,
    pub runtime_mode: RuntimeMode,
    pub command: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub resume_thread_id: Option<String>,
    /// The separately recorded cwd spelling for a saved Grok thread.
    pub grok_resume_workspace_path: Option<Value>,
}

#[derive(Debug, Clone)]
pub(crate) struct ActorLaunchConfig {
    pub(crate) workdir: PathBuf,
    pub(crate) group_id: String,
    pub(crate) actor_id: String,
    pub(crate) runtime: ActorRuntime,
    pub(crate) runtime_mode: RuntimeMode,
    pub(crate) command: Vec<String>,
    pub(crate) environment: BTreeMap<String, String>,
    /// What the member's own configuration sets, before the controller's host
    /// environment is added. Resume decisions compare only these variables
    /// and the provider's named ones, so a daemon started from another shell
    /// still resumes.
    pub(crate) member_environment: BTreeMap<String, String>,
}

#[derive(Clone, Copy)]
struct ManagedActorLaunch<'a> {
    member_environment: &'a BTreeMap<String, String>,
    ids: (&'a str, &'a str),
    diagnostic_values: &'a [String],
    preferred_executable: Option<&'a Path>,
}

fn nonempty_environment_values(environment: &BTreeMap<String, String>) -> Vec<String> {
    environment
        .values()
        .filter(|value| !value.is_empty())
        .cloned()
        .collect()
}

impl LaunchConfig {
    pub fn new(workdir: impl Into<PathBuf>) -> Self {
        Self {
            workdir: workdir.into(),
            runtime: ActorRuntime::Codex,
            runtime_mode: RuntimeMode::Default,
            command: Vec::new(),
            environment: BTreeMap::new(),
            resume_thread_id: None,
            grok_resume_workspace_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspaceBinding {
    pub root: PathBuf,
}

#[derive(Debug, Clone)]
pub struct AnalystEvent {
    pub generation: String,
    pub message: Value,
    pub requested_delegation_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionPurpose {
    VoiceAnalyst,
    Actor,
    VoiceSecretary,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TurnReceipt {
    pub delegation_id: String,
    pub thread_id: String,
    pub turn_id: String,
}

#[derive(Debug)]
enum DelegationState {
    Started(TurnReceipt),
    /// OpenCode accepted this input without assigning it a turn yet.
    InboxAccepted,
    Unresolved(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAction {
    Accept,
    Decline,
}

impl ElicitationAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Decline => "decline",
        }
    }
}

pub(crate) struct AnalystSession {
    #[cfg(test)]
    binding: WorkspaceBinding,
    generation: String,
    runtime: ActorRuntime,
    endpoint: String,
    thread_id: String,
    remote_tui_prefix: Vec<String>,
    environment: BTreeMap<String, String>,
    protocol: ManagedProtocol,
    process: Option<Arc<ChildOwner>>,
    auxiliary_processes: Vec<Arc<ChildOwner>>,
    native_tui_command: Option<Vec<String>>,
    cleanup_paths: Vec<PathBuf>,
    thread_resumed: bool,
    delegations: tokio::sync::Mutex<HashMap<String, DelegationState>>,
}

/// Failed startup still owns its process until cleanup is confirmed. Keeping
/// this error alive lets the caller retain capacity and retry cleanup at stop.
#[derive(Clone)]
pub(crate) struct PendingManagedStartup(Arc<ChildOwner>);

impl PendingManagedStartup {
    /// A launch whose cleanup failed still owns its process and capacity.
    fn stop_after_failure(owner: &Arc<ChildOwner>, startup: io::Error) -> io::Error {
        match owner.stop() {
            Ok(()) => startup,
            Err(cleanup) => io::Error::other(StartupCleanupFailure {
                owner: Self(Arc::clone(owner)),
                startup,
                cleanup,
            }),
        }
    }

    pub(crate) fn from_error(error: &io::Error) -> Option<Self> {
        error
            .get_ref()?
            .downcast_ref::<StartupCleanupFailure>()
            .map(|failure| failure.owner.clone())
    }
    pub(crate) fn stop(&self) -> io::Result<()> {
        self.0.stop()
    }
    pub(crate) fn with_startup_diagnostic(
        mut error: io::Error,
        diagnostic: io::Error,
    ) -> io::Error {
        if let Some(failure) = error
            .get_mut()
            .and_then(|inner| inner.downcast_mut::<StartupCleanupFailure>())
        {
            failure.startup = diagnostic;
        }
        error
    }
}

struct StartupCleanupFailure {
    owner: PendingManagedStartup,
    startup: io::Error,
    cleanup: io::Error,
}
impl std::fmt::Debug for StartupCleanupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for StartupCleanupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}; provider cleanup is unresolved: {}",
            self.startup, self.cleanup
        )
    }
}
impl std::error::Error for StartupCleanupFailure {}

enum ManagedProtocol {
    Codex(ProtocolClient),
    Acp(AcpClient),
    Hermes(hermes_gateway::HermesGateway),
    OpenCode(opencode::v2::OpenCodeClient),
    Claude(ClaudeClient),
    Pi(PiRpcClient),
}

/// Select the task authority surface without putting grants in MCP descriptors.
fn task_tool_profile(purpose: SessionPurpose, ordinary: Option<&str>) -> Option<&str> {
    if purpose == SessionPurpose::VoiceSecretary {
        Some("secretary-task")
    } else {
        ordinary
    }
}

fn acp_mcp_server(
    home: &HomeLayout,
    executable: &std::path::Path,
    group_id: &str,
    actor_id: &str,
    tool_profile: Option<&str>,
) -> Value {
    let mut environment = vec![
        serde_json::json!({"name":"CCCC_HOME","value":home.root().to_string_lossy()}),
        serde_json::json!({"name":"CCCC_GROUP_ID","value":group_id}),
        serde_json::json!({"name":"CCCC_ACTOR_ID","value":actor_id}),
    ];
    if let Some(tool_profile) = tool_profile {
        environment.push(serde_json::json!({"name":"CCCC_MCP_TOOL_PROFILE","value":tool_profile}));
    }
    serde_json::json!({
        "name":"cccc",
        "command":executable.to_string_lossy(),
        "args":["mcp"],
        "env":environment,
    })
}

fn add_mcp_session_identity(
    server: &mut Value,
    environment: &BTreeMap<String, String>,
    purpose: SessionPurpose,
    generation: &str,
) {
    if purpose == SessionPurpose::VoiceSecretary
        && let Some(path) = environment.get("CCCC_SECRETARY_TASK_TOKEN_FILE")
        && let Some(env) = server["env"].as_array_mut()
    {
        env.push(serde_json::json!({"name":"CCCC_SECRETARY_TASK_TOKEN_FILE","value":path}));
    }
    if purpose == SessionPurpose::VoiceAnalyst
        && let Some(env) = server["env"].as_array_mut()
    {
        for name in [
            cccc_core::voice_notifications::ORIGIN_ENV,
            cccc_contracts::group_terminal::CHET_INSTANCE_ENV,
        ] {
            if let Some(value) = environment.get(name) {
                env.push(serde_json::json!({"name":name,"value":value}));
            }
        }
    }
    if purpose == SessionPurpose::Actor
        && let Some(env) = server["env"].as_array_mut()
    {
        env.push(serde_json::json!({
            "name":cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV,
            "value":generation
        }));
    }
}

impl ManagedProtocol {
    fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        match self {
            Self::Codex(protocol) => protocol.subscribe(),
            Self::Acp(protocol) => protocol.subscribe(),
            Self::Hermes(protocol) => protocol.subscribe(),
            Self::OpenCode(protocol) => protocol.subscribe(),
            Self::Claude(protocol) => protocol.subscribe(),
            Self::Pi(protocol) => protocol.subscribe(),
        }
    }

    async fn respond(&self, id: Value, result: Value) -> io::Result<()> {
        match self {
            Self::Codex(protocol) => protocol.respond(id, result).await,
            Self::Acp(protocol) => protocol.respond(id, result).await,
            Self::Claude(_) | Self::Pi(_) | Self::OpenCode(_) | Self::Hermes(_) => {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "This managed Runtime does not expose generic JSON-RPC responses",
                ))
            }
        }
    }

    async fn respond_error(&self, id: Value, error: Value) -> io::Result<()> {
        match self {
            Self::Codex(protocol) => protocol.respond_error(id, error).await,
            Self::Acp(protocol) => protocol.respond_error(id, error).await,
            Self::Claude(_) | Self::Pi(_) | Self::OpenCode(_) | Self::Hermes(_) => {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "This managed Runtime does not expose generic JSON-RPC responses",
                ))
            }
        }
    }

    async fn close(&self) -> io::Result<()> {
        match self {
            Self::Codex(protocol) => {
                protocol.close().await;
                Ok(())
            }
            Self::Acp(protocol) => {
                if !protocol.close().await {
                    tracing::warn!("managed ACP client did not close in time and was aborted");
                }
                Ok(())
            }
            Self::Hermes(protocol) => {
                protocol.close().await;
                Ok(())
            }
            Self::Claude(protocol) => protocol.close().await,
            Self::OpenCode(protocol) => {
                protocol.close().await;
                Ok(())
            }
            Self::Pi(protocol) => {
                protocol.close().await;
                Ok(())
            }
        }
    }

    /// Best-effort stop request for sessions that are not owned process trees.
    /// Process-backed providers are children and die with this process.
    async fn kill_request(&self) -> io::Result<()> {
        match self {
            Self::Codex(_) | Self::Acp(_) | Self::Pi(_) | Self::OpenCode(_) | Self::Hermes(_) => {
                Ok(())
            }
            Self::Claude(protocol) => protocol.kill_request().await,
        }
    }

    async fn register_native_input(&self, delegation_id: &str, text: &str) -> io::Result<()> {
        match self {
            // Codex uses exact turn/steer whenever an active turn id exists. The only native-input
            // fallback is the short thread-start admission window, whose next turn is correlated
            // by the lifecycle owner.
            Self::Codex(_) => Ok(()),
            Self::Acp(protocol) => protocol.register_native_input(delegation_id, text).await,
            Self::OpenCode(protocol) => protocol.register_native_input(delegation_id, text).await,
            Self::Claude(protocol) => protocol.register_native_input(delegation_id, text).await,
            Self::Pi(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Pi RPC has no native terminal attachment",
            )),
            Self::Hermes(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Hermes host prompts use the Gateway",
            )),
        }
    }

    async fn forget_native_input(&self, delegation_id: &str) -> io::Result<()> {
        match self {
            Self::Codex(_) => Ok(()),
            Self::Acp(protocol) => protocol.forget_native_input(delegation_id).await,
            Self::OpenCode(protocol) => protocol.forget_native_input(delegation_id).await,
            Self::Claude(protocol) => protocol.forget_native_input(delegation_id).await,
            Self::Pi(_) | Self::Hermes(_) => Ok(()),
        }
    }

    fn running(&self) -> bool {
        match self {
            Self::Claude(protocol) => protocol.running(),
            Self::Pi(protocol) => protocol.running(),
            Self::Hermes(protocol) => protocol.running(),
            Self::OpenCode(protocol) => protocol.running(),
            Self::Codex(_) | Self::Acp(_) => true,
        }
    }

    #[cfg(test)]
    fn publish_for_test(&self, event: AnalystEvent) {
        match self {
            Self::Codex(protocol) => {
                let _ = protocol.events.send(event);
            }
            Self::Acp(protocol) => {
                let _ = protocol.events.send(event);
            }
            Self::Claude(protocol) => {
                let _ = protocol.events.send(event);
            }
            Self::Pi(protocol) => protocol.publish_for_test(event),
            Self::Hermes(protocol) => protocol.publish_for_test(event),
            Self::OpenCode(protocol) => protocol.publish_for_test(event),
        }
    }
}

struct ConnectConfig {
    binding: WorkspaceBinding,
    generation: String,
    endpoint: String,
    remote_tui_prefix: Vec<String>,
    environment: BTreeMap<String, String>,
    sandbox: Option<&'static str>,
    resume_thread_id: Option<String>,
    /// A model or reasoning change the resumed thread must report back.
    expected: Option<crate::ops::runtime_session::decision::Change>,
    process: Option<Arc<ChildOwner>>,
    delegations: HashMap<String, DelegationState>,
    purpose: SessionPurpose,
}

fn required_value<'a>(value: &'a str, name: &str) -> io::Result<&'a str> {
    let value = value.trim();
    if value.is_empty() {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} is required"),
        ))
    } else {
        Ok(value)
    }
}

#[cfg(test)]
impl AnalystSession {
    pub(crate) fn into_opencode_lifecycle_fixture(mut self) -> Self {
        self.runtime = ActorRuntime::Opencode;
        self
    }

    #[cfg(unix)]
    /// Exercise Actor output using the existing inert shutdown transport. The
    /// selected runtime only chooses the actual structured projection branch.
    pub(crate) fn for_output_test(
        config: &std::path::Path,
        structured: bool,
        private: &str,
    ) -> Self {
        let mut session = Self::claude_for_shutdown_test(config, "abcdef01", Vec::new(), true);
        if structured {
            session.runtime = ActorRuntime::Antigravity;
        }
        session
            .environment
            .insert("OUTPUT_FIXTURE_PRIVATE".into(), private.into());
        session
    }
}
