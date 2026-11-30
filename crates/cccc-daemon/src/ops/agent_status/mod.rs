//! One runtime-agnostic agent status model.
//!
//! Each source of structured state is a provider that knows its runtime and
//! returns `Option<AgentStatus>`. [`resolve`] applies the precedence in one
//! place: managed session > Antigravity lifecycle hook > OSC 7501 program
//! status > fallbacks. Callers above the resolver read only [`AgentStatus`]
//! and never branch on the Actor's runtime.

mod antigravity_hook;
mod dots;
mod managed;
mod program_status;
#[cfg(test)]
mod tests;

use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::Actor;
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};

/// The working state vocabulary of `effective_working_state`. A provider's
/// own spelling that is not listed here is kept verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentState {
    Stopped,
    Idle,
    Working,
    Waiting,
    Blocked,
    Error,
    Unknown,
    Other(String),
}

impl AgentState {
    pub(crate) fn parse(value: &str) -> Self {
        match value {
            "stopped" => Self::Stopped,
            "idle" => Self::Idle,
            "working" => Self::Working,
            "waiting" => Self::Waiting,
            "blocked" => Self::Blocked,
            "error" => Self::Error,
            "unknown" => Self::Unknown,
            other => Self::Other(other.to_owned()),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Stopped => "stopped",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Blocked => "blocked",
            Self::Error => "error",
            Self::Unknown => "unknown",
            Self::Other(value) => value,
        }
    }
}

/// Which source established the status (`effective_status_source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusSource {
    ManagedSession,
    AntigravityHook,
    ProgramStatus,
    Dots,
    /// No structured source: the state is a conservative fallback.
    None,
}

impl StatusSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ManagedSession => "managed_session",
            Self::AntigravityHook => "antigravity_hook",
            Self::ProgramStatus => "program_status",
            Self::Dots => "dots",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentStatus {
    pub state: AgentState,
    /// `effective_working_reason`: the source's detail for this state.
    pub reason: String,
    pub source: StatusSource,
    pub updated_at: Option<String>,
    pub active_task_id: Option<String>,
    /// `permission`, `question` or `auth`, only while blocked.
    pub blocked_kind: Option<String>,
    pub message: Option<String>,
    pub progress: Option<u8>,
    /// The source positively reports that the current turn ended, so an early
    /// Mail notice cannot interrupt work.
    pub turn_ended: bool,
}

impl AgentStatus {
    fn new(state: AgentState, reason: &str, source: StatusSource) -> Self {
        Self {
            state,
            reason: reason.to_owned(),
            source,
            updated_at: None,
            active_task_id: None,
            blocked_kind: None,
            message: None,
            progress: None,
            turn_ended: false,
        }
    }

    /// The `effective_*` fields of an Actor projection.
    pub(crate) fn fields(&self) -> Map<String, Value> {
        Map::from_iter([
            ("effective_working_state".into(), json!(self.state.as_str())),
            ("effective_working_reason".into(), json!(self.reason)),
            (
                "effective_working_updated_at".into(),
                json!(self.updated_at),
            ),
            (
                "effective_active_task_id".into(),
                json!(self.active_task_id),
            ),
            (
                "effective_status_source".into(),
                json!(self.source.as_str()),
            ),
            ("effective_blocked_kind".into(), json!(self.blocked_kind)),
            ("effective_status_message".into(), json!(self.message)),
            ("effective_progress".into(), json!(self.progress)),
        ])
    }
}

/// What the resolver knows about the Actor being projected.
pub(crate) struct StatusQuery<'a> {
    pub home: &'a HomeLayout,
    pub actor: &'a Actor,
    pub group_id: &'a str,
    pub running: bool,
    /// `pty` or `headless`: the surface actually running.
    pub runner_effective: &'a str,
}

/// The one precedence rule for an Actor's working state.
pub(crate) fn resolve(query: &StatusQuery<'_>) -> AgentStatus {
    if !query.running {
        return AgentStatus::new(
            AgentState::Stopped,
            "runner_not_running",
            StatusSource::None,
        );
    }
    let pty = query.runner_effective == "pty";
    let actor_id = query.actor.id.as_str();
    managed::live(query.group_id, actor_id, pty)
        .or_else(|| {
            pty.then(|| {
                antigravity_hook::status(
                    query.home,
                    query.group_id,
                    actor_id,
                    Some(query.actor.runtime),
                )
            })
            .flatten()
        })
        .or_else(|| {
            pty.then(|| program_status::status(query.group_id, actor_id))
                .flatten()
        })
        .or_else(|| managed::configured_pending(query.actor))
        .or_else(|| dots::status(query.home, query.group_id, query.actor))
        .unwrap_or_else(|| {
            if pty {
                AgentStatus::new(
                    AgentState::Waiting,
                    "pty_running_state_unknown",
                    StatusSource::None,
                )
            } else {
                // A running process alone proves neither an idle turn nor its age.
                AgentStatus::new(
                    AgentState::Unknown,
                    "headless_running_state_unknown",
                    StatusSource::None,
                )
            }
        })
}

/// True when a running Actor positively reports that its turn ended, which
/// admits early Mail notices without interrupting active work. A managed
/// session decides through its own notice gate; it outranks terminal reports.
pub(crate) fn ready_for_mail_notice(home: &HomeLayout, group_id: &str, actor_id: &str) -> bool {
    if super::local_headless::ready_for_mail_notice(group_id, actor_id) {
        return true;
    }
    if managed::live(group_id, actor_id, true).is_some() {
        return false;
    }
    terminal_status(home, group_id, actor_id).is_some_and(|status| status.turn_ended)
}

/// The terminal-reported status of a live PTY whose Actor is not loaded.
fn terminal_status(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<AgentStatus> {
    if !cccc_runtime::status(group_id, actor_id).is_ok_and(|status| status.running) {
        return None;
    }
    antigravity_hook::status(home, group_id, actor_id, None)
        .or_else(|| program_status::status(group_id, actor_id))
}

/// Recheck before handing an early Mail notice to one specific PTY launch:
/// true only when that launch still reports that its turn ended.
pub(crate) fn turn_ended_for_session(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    session: &cccc_runtime::SessionStatus,
) -> bool {
    if !session.running {
        return false;
    }
    if let Some(ended) = antigravity_hook::turn_ended_for_session(home, group_id, actor_id, session)
    {
        return ended;
    }
    program_status::turn_ended_for_session(group_id, actor_id, session)
}
