use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::utc_now;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ActorRole {
    Foreman,
    Peer,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ActorSubmit {
    #[default]
    Enter,
    Newline,
    None,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum RunnerKind {
    #[default]
    Pty,
    Headless,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStateSource {
    #[default]
    Terminal,
    #[serde(rename = "managed_session", alias = "app_server")]
    ManagedSession,
    ExternalSession,
}

/// Provider-supported execution path. Default preserves each Runtime's
/// existing surface; ACP is an explicit headless execution path.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    #[default]
    Default,
    Acp,
}

impl RuntimeMode {
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    pub fn validate(self, runtime: ActorRuntime) -> Result<(), &'static str> {
        if self == Self::Acp && !runtime.supports_acp_mode() {
            return Err(
                "runtime_mode=acp requires Antigravity, Auggie, Copilot, Devin, Grok Build, Kimi Code, Kiro, Hermes, Droid, OMP, Qoder CLI or Mistral Vibe",
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActorRuntime {
    Amp,
    Antigravity,
    Auggie,
    Claude,
    Cline,
    #[default]
    Codex,
    Deepseek,
    Copilot,
    Cursor,
    Devin,
    Kiro,
    Kilo,
    Droid,
    Grok,
    Hermes,
    Kimi,
    Omp,
    Opencode,
    Pi,
    Qoder,
    Vibe,
    WebModel,
    ChatgptDots,
    GrokWebModel,
    Custom,
}

impl ActorRuntime {
    /// Retired runtimes remain readable in stored configuration and history.
    #[must_use]
    pub const fn is_retired(self) -> bool {
        matches!(self, Self::Cursor)
    }

    pub fn require_active(self) -> Result<(), RetiredRuntime> {
        if self.is_retired() {
            Err(RetiredRuntime(self))
        } else {
            Ok(())
        }
    }

    /// The wire name: the same string serde uses for this runtime.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Amp => "amp",
            Self::Antigravity => "antigravity",
            Self::Auggie => "auggie",
            Self::Claude => "claude",
            Self::Cline => "cline",
            Self::Codex => "codex",
            Self::Deepseek => "deepseek",
            Self::Copilot => "copilot",
            Self::Cursor => "cursor",
            Self::Devin => "devin",
            Self::Kiro => "kiro",
            Self::Kilo => "kilo",
            Self::Droid => "droid",
            Self::Grok => "grok",
            Self::Hermes => "hermes",
            Self::Kimi => "kimi",
            Self::Omp => "omp",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
            Self::Qoder => "qoder",
            Self::Vibe => "vibe",
            Self::WebModel => "web_model",
            Self::ChatgptDots => "chatgpt_dots",
            Self::GrokWebModel => "grok_web_model",
            Self::Custom => "custom",
        }
    }

    #[must_use]
    pub const fn supports_acp_mode(self) -> bool {
        // Keep the runner and mode of previously saved ACP Actors readable.
        matches!(
            self,
            Self::Antigravity
                | Self::Auggie
                | Self::Copilot
                | Self::Devin
                | Self::Cursor
                | Self::Grok
                | Self::Kimi
                | Self::Kiro
                | Self::Hermes
                | Self::Droid
                | Self::Omp
                | Self::Qoder
                | Self::Vibe
        )
    }

    #[must_use]
    pub const fn is_headless_acp(self, mode: RuntimeMode) -> bool {
        self.supports_acp_mode() && matches!(mode, RuntimeMode::Acp)
    }

    #[must_use]
    pub const fn runner_for(self, mode: RuntimeMode) -> RunnerKind {
        if self.is_headless_acp(mode) {
            RunnerKind::Headless
        } else {
            self.runner()
        }
    }

    #[must_use]
    pub const fn state_source_for(self, mode: RuntimeMode) -> RuntimeStateSource {
        if self.is_headless_acp(mode) {
            RuntimeStateSource::ManagedSession
        } else {
            self.state_source()
        }
    }

    #[must_use]
    pub const fn web_model_provider(self) -> Option<&'static str> {
        match self {
            Self::WebModel | Self::ChatgptDots => Some("chatgpt_web"),
            Self::GrokWebModel => Some("grok_web"),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_web_model(self) -> bool {
        self.web_model_provider().is_some()
    }

    #[must_use]
    pub const fn is_browser_web_model(self) -> bool {
        matches!(self, Self::WebModel)
    }

    /// The runner is an implementation detail derived from the Runtime, not a
    /// user-selectable runner. Pi uses official RPC without a native attach;
    /// optional ACP providers derive their headless surface in `runner_for`.
    #[must_use]
    pub const fn runner(self) -> RunnerKind {
        match self {
            Self::Deepseek | Self::Pi | Self::WebModel | Self::ChatgptDots | Self::GrokWebModel => {
                RunnerKind::Headless
            }
            _ => RunnerKind::Pty,
        }
    }

    /// Runtime state authority is derived from the Runtime adapter. It is not
    /// a user-selectable execution mode. Hermes's terminal is a viewer of the
    /// member's ACP session, which CCCC drives.
    #[must_use]
    pub const fn state_source(self) -> RuntimeStateSource {
        match self {
            Self::Claude | Self::Codex | Self::Opencode | Self::Kilo | Self::Pi | Self::Hermes => {
                RuntimeStateSource::ManagedSession
            }
            _ => RuntimeStateSource::Terminal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetiredRuntime(ActorRuntime);

impl RetiredRuntime {
    pub const CODE: &str = "runtime_retired";

    pub const fn runtime(self) -> ActorRuntime {
        self.0
    }

    pub fn from_io(error: &std::io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref::<Self>().copied()
    }
}

impl std::fmt::Display for RetiredRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The {} runtime has been retired. Choose another runtime in Settings.",
            self.0.wire_name()
        )
    }
}

impl std::error::Error for RetiredRuntime {}

impl From<RetiredRuntime> for std::io::Error {
    fn from(error: RetiredRuntime) -> Self {
        Self::new(std::io::ErrorKind::InvalidInput, error)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum GroupState {
    #[default]
    Active,
    Idle,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Actor {
    #[serde(default = "version")]
    pub v: u8,
    pub id: String,
    #[serde(default)]
    pub role: Option<ActorRole>,
    #[serde(default)]
    pub title: String,
    /// Optional operator-maintained model declaration, not a launch setting
    /// or a verified serving model. Empty means undeclared.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_label: String,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub default_scope_key: String,
    #[serde(default)]
    pub submit: ActorSubmit,
    #[serde(default)]
    pub capability_autoload: Vec<String>,
    #[serde(default)]
    pub capability_hidden: Vec<String>,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub runner: RunnerKind,
    #[serde(default)]
    pub runtime: ActorRuntime,
    #[serde(default, skip_serializing_if = "RuntimeMode::is_default")]
    pub runtime_mode: RuntimeMode,
    #[serde(default)]
    pub runtime_state_source: RuntimeStateSource,
    /// User-owned native receiver; CCCC must never launch or stop its runtime.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub external_session_id: String,
    #[serde(default)]
    pub internal_kind: Option<String>,
    #[serde(default)]
    pub avatar_asset_path: String,
    /// Initials on a palette colour, shown instead of the runtime icon. Never set together with
    /// `avatar_asset_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_badge: Option<ActorAvatarBadge>,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default = "global_scope")]
    pub profile_scope: String,
    #[serde(default)]
    pub profile_owner: String,
    #[serde(default)]
    pub profile_revision_applied: u64,
    #[serde(default)]
    pub created_at: String,
    /// Stable for one Actor registration, replaced when that Actor is recreated.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub generation: String,
    #[serde(default)]
    pub updated_at: String,
}

/// One or two characters on one of the palette colours (`ACTOR_AVATAR_COLORS`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorAvatarBadge {
    pub text: String,
    pub color: String,
}

/// The palette an avatar badge may use; the Web defines each colour for light and dark.
pub const ACTOR_AVATAR_COLORS: &[&str] = &[
    "slate", "rust", "amber", "olive", "teal", "cobalt", "plum", "rose",
];

impl Actor {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        let now = utc_now();
        Self {
            v: 1,
            id: id.into(),
            role: None,
            title: String::new(),
            model_label: String::new(),
            command: Vec::new(),
            env: BTreeMap::new(),
            default_scope_key: String::new(),
            submit: ActorSubmit::default(),
            capability_autoload: Vec::new(),
            capability_hidden: Vec::new(),
            enabled: true,
            runner: RunnerKind::default(),
            runtime: ActorRuntime::default(),
            runtime_mode: RuntimeMode::default(),
            runtime_state_source: RuntimeStateSource::default(),
            external_session_id: String::new(),
            internal_kind: None,
            avatar_asset_path: String::new(),
            avatar_badge: None,
            profile_id: String::new(),
            profile_scope: global_scope(),
            profile_owner: String::new(),
            profile_revision_applied: 0,
            created_at: now.clone(),
            generation: String::new(),
            updated_at: now,
        }
    }

    pub fn normalize_runtime_constraints(&mut self) {
        if !self.external_session_id.is_empty() {
            self.runner = RunnerKind::Headless;
            self.runtime_state_source = RuntimeStateSource::ExternalSession;
            self.command.clear();
            return;
        }
        self.runner = self.runtime.runner_for(self.runtime_mode);
        self.runtime_state_source = self.runtime.state_source_for(self.runtime_mode);
        if self.runtime.is_web_model() {
            self.command.clear();
        }
    }
}

const fn version() -> u8 {
    1
}
const fn enabled() -> bool {
    true
}
fn global_scope() -> String {
    "global".into()
}

#[cfg(test)]
mod tests {
    use super::{Actor, ActorRuntime, RunnerKind, RuntimeMode, RuntimeStateSource};

    #[test]
    fn dots_is_an_event_runtime_with_shared_chatgpt_provider() {
        let runtime: ActorRuntime = serde_json::from_str(r#""chatgpt_dots""#).expect("runtime");
        assert_eq!(runtime, ActorRuntime::ChatgptDots);
        assert_eq!(
            serde_json::to_string(&runtime).expect("serialize"),
            r#""chatgpt_dots""#
        );
        assert_eq!(runtime.web_model_provider(), Some("chatgpt_web"));
        assert!(runtime.is_web_model());
        assert!(!runtime.is_browser_web_model());
        assert_eq!(runtime.runner(), RunnerKind::Headless);
        assert!(RuntimeMode::Acp.validate(runtime).is_err());
        let mut actor = Actor::new("dots");
        actor.runtime = runtime;
        actor.command = vec!["must-not-launch".into()];
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Headless);
        assert!(actor.command.is_empty());
        assert!(ActorRuntime::WebModel.is_browser_web_model());
    }

    const ALL_RUNTIMES: [ActorRuntime; 25] = [
        ActorRuntime::Amp,
        ActorRuntime::Antigravity,
        ActorRuntime::Auggie,
        ActorRuntime::Claude,
        ActorRuntime::Cline,
        ActorRuntime::Codex,
        ActorRuntime::Deepseek,
        ActorRuntime::Copilot,
        ActorRuntime::Cursor,
        ActorRuntime::Devin,
        ActorRuntime::Kiro,
        ActorRuntime::Kilo,
        ActorRuntime::Droid,
        ActorRuntime::Grok,
        ActorRuntime::Hermes,
        ActorRuntime::Kimi,
        ActorRuntime::Omp,
        ActorRuntime::Opencode,
        ActorRuntime::Pi,
        ActorRuntime::Qoder,
        ActorRuntime::Vibe,
        ActorRuntime::WebModel,
        ActorRuntime::ChatgptDots,
        ActorRuntime::GrokWebModel,
        ActorRuntime::Custom,
    ];

    #[test]
    fn wire_name_matches_serde_for_every_runtime() {
        for runtime in ALL_RUNTIMES {
            let wire = serde_json::to_value(runtime).expect("serialize");
            assert_eq!(wire.as_str(), Some(runtime.wire_name()), "{runtime:?}");
            let parsed: ActorRuntime = serde_json::from_value(wire).expect("deserialize");
            assert_eq!(parsed, runtime);
        }
    }

    #[test]
    fn grok_bot_uses_native_delivery_with_its_own_connector() {
        let runtime = ActorRuntime::GrokWebModel;
        assert!(runtime.is_web_model());
        assert!(!runtime.is_browser_web_model());
        assert_eq!(runtime.web_model_provider(), Some("grok_web"));
        assert_eq!(runtime.runner(), RunnerKind::Headless);
    }

    #[test]
    fn cline_runtime_round_trips_through_the_shared_contract() {
        let runtime: ActorRuntime = serde_json::from_str(r#""cline""#).expect("deserialize");
        assert_eq!(runtime, ActorRuntime::Cline);
        assert_eq!(
            serde_json::to_string(&runtime).expect("serialize"),
            r#""cline""#
        );
    }

    #[test]
    fn deepseek_runtime_round_trips_through_the_shared_contract() {
        let runtime: ActorRuntime = serde_json::from_str(r#""deepseek""#).expect("deserialize");
        assert_eq!(runtime, ActorRuntime::Deepseek);
        assert_eq!(
            serde_json::to_string(&runtime).expect("serialize"),
            r#""deepseek""#
        );
    }

    #[test]
    fn execution_surface_is_derived_from_runtime_at_the_contract_boundary() {
        let mut actor = Actor::new("deepseek");
        actor.runtime = ActorRuntime::Deepseek;
        actor.runner = RunnerKind::Pty;
        actor.runtime_state_source = RuntimeStateSource::ManagedSession;
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Headless);
        assert_eq!(actor.runtime_state_source, RuntimeStateSource::Terminal);

        actor.runtime = ActorRuntime::Codex;
        actor.runner = RunnerKind::Headless;
        actor.runtime_state_source = RuntimeStateSource::Terminal;
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Pty);
        assert_eq!(
            actor.runtime_state_source,
            RuntimeStateSource::ManagedSession
        );

        actor.runtime = ActorRuntime::Custom;
        actor.runner = RunnerKind::Headless;
        actor.runtime_state_source = RuntimeStateSource::ManagedSession;
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Pty);
        assert_eq!(actor.runtime_state_source, RuntimeStateSource::Terminal);
    }

    #[test]
    fn legacy_app_server_state_upgrades_to_managed_session() {
        let state: RuntimeStateSource =
            serde_json::from_str(r#""app_server""#).expect("legacy state");
        assert_eq!(state, RuntimeStateSource::ManagedSession);
        assert_eq!(
            serde_json::to_string(&state).expect("managed state"),
            r#""managed_session""#
        );
    }

    #[test]
    fn antigravity_mode_is_explicit_and_derives_its_surface() {
        let mut actor = Actor::new("agy");
        actor.runtime = ActorRuntime::Antigravity;
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Pty);
        assert!(
            serde_json::to_value(&actor)
                .expect("serialize Actor")
                .get("runtime_mode")
                .is_none()
        );
        actor.runtime_mode = RuntimeMode::Acp;
        actor.normalize_runtime_constraints();
        assert_eq!(actor.runner, RunnerKind::Headless);
        assert_eq!(
            actor.runtime_state_source,
            RuntimeStateSource::ManagedSession
        );
        assert!(actor.runtime_mode.validate(ActorRuntime::Codex).is_err());
    }

    #[test]
    fn official_native_acp_is_optional_and_keeps_tui_as_default() {
        for runtime in [
            ActorRuntime::Auggie,
            ActorRuntime::Kimi,
            ActorRuntime::Kiro,
            ActorRuntime::Hermes,
            ActorRuntime::Droid,
            ActorRuntime::Copilot,
            ActorRuntime::Devin,
            ActorRuntime::Cursor,
            ActorRuntime::Omp,
            ActorRuntime::Qoder,
            ActorRuntime::Vibe,
        ] {
            assert_eq!(runtime.runner_for(RuntimeMode::Default), RunnerKind::Pty);
            assert_eq!(
                runtime.state_source_for(RuntimeMode::Default),
                if runtime == ActorRuntime::Hermes {
                    // The terminal views the member's ACP session.
                    RuntimeStateSource::ManagedSession
                } else {
                    RuntimeStateSource::Terminal
                }
            );
            assert!(RuntimeMode::Acp.validate(runtime).is_ok());
            assert_eq!(runtime.runner_for(RuntimeMode::Acp), RunnerKind::Headless);
            assert_eq!(
                runtime.state_source_for(RuntimeMode::Acp),
                RuntimeStateSource::ManagedSession
            );
        }
        for runtime in [
            ActorRuntime::Codex,
            ActorRuntime::Claude,
            ActorRuntime::Opencode,
            ActorRuntime::Pi,
            ActorRuntime::Custom,
        ] {
            assert!(
                RuntimeMode::Acp.validate(runtime).is_err(),
                "existing native managed surfaces keep their own lifecycle"
            );
        }
    }

    #[test]
    fn pi_uses_official_rpc_without_an_acp_mode_or_native_terminal() {
        assert_eq!(ActorRuntime::Pi.runner(), RunnerKind::Headless);
        assert_eq!(
            ActorRuntime::Pi.state_source(),
            RuntimeStateSource::ManagedSession
        );
        assert!(!ActorRuntime::Pi.supports_acp_mode());
        assert!(RuntimeMode::Acp.validate(ActorRuntime::Pi).is_err());
        let actor: Actor = serde_json::from_value(serde_json::json!({
            "id":"pi-1", "runtime":"pi"
        }))
        .expect("deserialize Pi Actor");
        assert_eq!(actor.runtime, ActorRuntime::Pi);
    }
}
