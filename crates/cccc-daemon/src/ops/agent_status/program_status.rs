//! OSC 7501 Program Status Protocol: the program in the PTY reports its own
//! state in its terminal output. Any runtime that speaks it is covered.

use super::{AgentState, AgentStatus, StatusSource};
use crate::session_owner::runtime as cccc_runtime;
use cccc_runtime::{ProgramBlockedKind, ProgramState, ProgramStatus};

pub(super) fn project(report: ProgramStatus) -> AgentStatus {
    let (state, turn_ended) = match report.state {
        ProgramState::Working => (AgentState::Working, false),
        ProgramState::Blocked => (AgentState::Blocked, false),
        // `done` ends the turn exactly like `idle`; the vocabulary has no
        // separate state for it.
        ProgramState::Idle | ProgramState::Done => (AgentState::Idle, true),
        ProgramState::Error => (AgentState::Error, true),
    };
    let mut status = AgentStatus::new(state, "program_status", StatusSource::ProgramStatus);
    status.turn_ended = turn_ended;
    status.updated_at = Some(
        chrono::DateTime::<chrono::Utc>::from(report.reported_at)
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
    );
    status.blocked_kind = report.kind.map(|kind| {
        match kind {
            ProgramBlockedKind::Permission => "permission",
            ProgramBlockedKind::Question => "question",
            ProgramBlockedKind::Auth => "auth",
        }
        .to_owned()
    });
    status.message = report.message;
    status.progress = report.progress;
    status
}

/// The live PTY program's latest report. An owner that predates this read
/// rejects it, and the Actor then has no program status.
pub(super) fn status(group_id: &str, actor_id: &str) -> Option<AgentStatus> {
    cccc_runtime::program_status(group_id, actor_id)
        .ok()
        .flatten()
        .map(project)
}

/// Whether that exact launch still reports that its turn ended.
pub(super) fn turn_ended_for_session(
    group_id: &str,
    actor_id: &str,
    session: &cccc_runtime::SessionStatus,
) -> bool {
    let same_launch = cccc_runtime::status(group_id, actor_id).is_ok_and(|current| {
        current.running && current.pid == session.pid && current.started_at == session.started_at
    });
    same_launch && status(group_id, actor_id).is_some_and(|status| status.turn_ended)
}
