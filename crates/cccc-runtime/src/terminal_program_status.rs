//! Root state reported by a terminal program using OSC 7501.
//! Protocol: https://www.superlogical.com/rex/docs/build/program-status

use serde::{Deserialize, Serialize};

pub(crate) const QUERY_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalProgramWait {
    Permission,
    Question,
    Auth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalProgramReport {
    pub state: TerminalProgramState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<TerminalProgramWait>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalProgramObservation {
    pub report: Option<TerminalProgramReport>,
    pub revision: u64,
}

impl TerminalProgramObservation {
    pub(crate) fn update(&mut self, report: Option<TerminalProgramReport>) {
        if self.report != report {
            self.report = report;
            self.revision = self.revision.saturating_add(1);
        }
    }
}

pub(crate) enum Update {
    Query,
    Clear,
    Report(TerminalProgramReport, bool),
}

// Reserve nine bytes of the 4096-byte frame budget for framing and the OSC number.
pub(crate) fn parse(body: &[u8]) -> Option<Update> {
    if body.len() > 4087 {
        return None;
    }
    let body = std::str::from_utf8(body).ok()?.trim_ascii();
    if body == "?" {
        return Some(Update::Query);
    }
    let mut codex = false;
    let mut state = None;
    let mut waiting_for = None;
    for field in body.split(':') {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        let value = value.trim_ascii();
        match key.trim_ascii() {
            // A named record describes a child task.
            "id" => return None,
            "app" => codex = value == "codex",
            "state" => state = Some(value),
            "kind" => {
                waiting_for = match value {
                    "permission" => Some(TerminalProgramWait::Permission),
                    "question" => Some(TerminalProgramWait::Question),
                    "auth" => Some(TerminalProgramWait::Auth),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    let state = match state? {
        "clear" => return Some(Update::Clear),
        "idle" => TerminalProgramState::Idle,
        "working" => TerminalProgramState::Working,
        "done" => TerminalProgramState::Done,
        "blocked" => TerminalProgramState::Blocked,
        "error" => TerminalProgramState::Error,
        _ => return None,
    };
    Some(Update::Report(
        TerminalProgramReport {
            state,
            waiting_for: waiting_for.filter(|_| state == TerminalProgramState::Blocked),
        },
        codex,
    ))
}
