use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cccc_contracts::group_terminal::{
    GroupTerminalCollaborationStatus, GroupTerminalInvitee, GroupTerminalLockStatus,
    GroupTerminalReceipt, GroupTerminalRecentWrite,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::RuntimeError;

use super::input::{InputObservation, paste_body, printable_input, terminal_report};

/// An invite binds the displayed participant to the instance checked by the
/// daemon. The instance identifier is never part of the pane status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalAgent {
    pub invitee: GroupTerminalInvitee,
    pub instance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authority: Option<GroupTerminalAuthority>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalAuthority {
    pub generation: String,
    pub epoch: u64,
}

#[derive(Serialize, Deserialize)]
pub enum GroupTerminalControl {
    Invite(GroupTerminalAgent),
    End,
    Pause(bool),
    DecideLock { request_id: String, approve: bool },
    Unlock,
    ClearInterruptedPaste(String),
}

pub(crate) struct Collaboration {
    state: Mutex<CollaborationState>,
    changes: watch::Sender<()>,
}

#[derive(Default)]
pub(super) struct CollaborationState {
    pub(super) closed: bool,
    pub(super) invited: Option<GroupTerminalAgent>,
    pub(super) invite_cursor: u64,
    pub(super) invite_revision: u64,
    pub(super) paused: bool,
    pub(super) lock: Option<ExclusiveLock>,
    pub(super) interrupted_paste_id: Option<u64>,
    pub(super) input_sequence: u64,
    pub(super) last_input: Option<(Instant, Option<GroupTerminalAgent>)>,
    pub(super) typed: bool,
    pub(super) foreground: Option<u32>,
    pub(super) revision: u64,
    pub(super) latest_read: Option<ReadTicket>,
    pub(super) reads: u64,
    pub(super) receipts: VecDeque<StoredReceipt>,
}

pub(super) struct ReadTicket {
    pub(super) token: String,
    pub(super) input_sequence: u64,
    pub(super) revision: u64,
}

pub(super) struct StoredReceipt {
    pub(super) receipt: GroupTerminalReceipt,
    pub(super) input: super::GroupTerminalInput,
    pub(super) version: String,
    pub(super) displayed: Option<GroupTerminalRecentWrite>,
}

pub(super) struct ExclusiveLock {
    pub(super) request_id: String,
    pub(super) reason: String,
    pub(super) minutes: u8,
    expires: Option<(Instant, u64)>,
}

impl ExclusiveLock {
    pub(super) fn requested(request_id: String, reason: String, minutes: u8) -> Self {
        Self {
            request_id,
            reason,
            minutes,
            expires: None,
        }
    }

    pub(super) fn held(&self) -> bool {
        self.expires.is_some()
    }

    fn approve(&mut self) {
        let now = Instant::now();
        let seconds = u64::from(self.minutes) * 60;
        let expires_at_ms = epoch_ms().saturating_add(seconds * 1000);
        self.expires = Some((now + Duration::from_secs(seconds), expires_at_ms));
    }

    fn expired(&self) -> bool {
        self.expires
            .is_some_and(|(deadline, _)| Instant::now() >= deadline)
    }

    pub(super) fn status(&self) -> GroupTerminalLockStatus {
        GroupTerminalLockStatus {
            request_id: self.request_id.clone(),
            reason: self.reason.clone(),
            minutes: self.minutes,
            expires_at_ms: self.expires.map(|(_, expires_at_ms)| expires_at_ms),
            held: self.held(),
        }
    }
}

impl Collaboration {
    pub(crate) fn new() -> Self {
        let (changes, _) = watch::channel(());
        Self {
            state: Mutex::new(CollaborationState::default()),
            changes,
        }
    }

    pub(super) fn state(&self) -> Result<MutexGuard<'_, CollaborationState>, RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if state.lock.as_ref().is_some_and(ExclusiveLock::expired) {
            state.lock = None;
            self.invalidate_writes(&mut state);
        }
        Ok(state)
    }

    pub(super) fn notify(&self) {
        self.changes.send_replace(());
    }

    pub(super) fn invalidate_writes(&self, state: &mut CollaborationState) {
        state.revision = state.revision.wrapping_add(1);
        self.notify();
    }

    pub(super) fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    pub(super) fn status(&self) -> Result<GroupTerminalCollaborationStatus, RuntimeError> {
        Ok(self.state()?.status())
    }

    pub(crate) fn user_input_blocked(&self) -> bool {
        self.state().map_or(true, |state| {
            state.closed || state.lock.as_ref().is_some_and(ExclusiveLock::held)
        })
    }

    pub(crate) fn revoke(&self, agent: &GroupTerminalAgent) {
        self.revoke_if(|invited| invited == agent);
    }

    pub(super) fn revoke_if(&self, matches: impl FnOnce(&GroupTerminalAgent) -> bool) {
        if let Ok(mut state) = self.state()
            && state.invited.as_ref().is_some_and(matches)
        {
            state.end_invite();
            self.invalidate_writes(&mut state);
        }
    }

    pub(crate) fn record_terminal_response(&self) {
        if let Ok(mut state) = self.state()
            && !state.closed
        {
            state.record_input(None);
            self.notify();
        }
    }

    pub(crate) fn record_user_input(
        &self,
        frame: &[u8],
        written: usize,
        observation: InputObservation,
    ) -> Result<(), RuntimeError> {
        if written == 0 {
            return Ok(());
        }
        let mut state = self.state()?;
        state.observe_foreground(observation.foreground);
        state.record_input(None);
        let accepted = &frame[..written];
        let interrupted_paste_id = state.interrupted_paste_id;
        if paste_body(frame).is_some()
            && written < frame.len()
            && accepted.starts_with(super::input::PASTE_START)
        {
            state.interrupted_paste_id = Some(state.input_sequence);
        } else if accepted.ends_with(super::input::PASTE_END) {
            state.interrupted_paste_id = None;
        }
        // Windows reports no foreground process, so any program there may be a
        // shell with an unfinished line.
        let possible_shell = observation.shell || observation.foreground.is_none();
        if possible_shell && !terminal_report(accepted) {
            // Cursor movement, completion and deletion do not tell us whether
            // the shell's line is now empty. Only an observed submit or
            // interrupt ends the protection. Newlines in a paste are data.
            if paste_body(frame).is_none()
                && let Some(end) = accepted
                    .iter()
                    .rposition(|&byte| matches!(byte, b'\r' | b'\n' | 3))
            {
                state.typed = may_fill_line(&accepted[end + 1..]);
            } else {
                state.typed |= may_fill_line(accepted);
            }
        }
        if state.interrupted_paste_id != interrupted_paste_id {
            self.invalidate_writes(&mut state);
        } else {
            self.notify();
        }
        Ok(())
    }

    pub(crate) fn close(&self) {
        if let Ok(mut state) = self.state.lock()
            && !state.closed
        {
            state.closed = true;
            state.end_invite();
            self.invalidate_writes(&mut state);
        }
    }

    pub(super) fn control(
        &self,
        control: GroupTerminalControl,
        cursor: u64,
    ) -> Result<GroupTerminalCollaborationStatus, RuntimeError> {
        let mut state = self.state()?;
        if state.closed {
            return Err(RuntimeError::GroupTerminalChanged);
        }
        match control {
            GroupTerminalControl::Invite(agent) => {
                if state.invited.as_ref() == Some(&agent) {
                    return Ok(state.status());
                }
                state.end_invite();
                state.invite_cursor = cursor;
                state.invited = Some(agent);
            }
            GroupTerminalControl::End => state.end_invite(),
            GroupTerminalControl::Pause(paused) => {
                state.paused = paused && state.invited.is_some();
                if state.paused {
                    state.lock = None;
                }
            }
            GroupTerminalControl::DecideLock {
                request_id,
                approve,
            } => {
                let Some(lock) = state
                    .lock
                    .as_mut()
                    .filter(|lock| !lock.held() && lock.request_id == request_id)
                else {
                    return Err(RuntimeError::GroupTerminalControlChanged);
                };
                if approve {
                    lock.approve();
                } else {
                    state.lock = None;
                }
            }
            GroupTerminalControl::Unlock => state.lock = None,
            GroupTerminalControl::ClearInterruptedPaste(paste_id) => {
                if state
                    .interrupted_paste_id
                    .map(|id| id.to_string())
                    .as_deref()
                    != Some(paste_id.as_str())
                {
                    return Err(RuntimeError::GroupTerminalControlChanged);
                }
                state.interrupted_paste_id = None;
            }
        }
        self.invalidate_writes(&mut state);
        Ok(state.status())
    }
}

impl CollaborationState {
    pub(super) fn observe_foreground(&mut self, foreground: Option<u32>) {
        if foreground.is_some() && self.foreground != foreground {
            self.typed = false;
            self.foreground = foreground;
        }
    }

    pub(super) fn record_input(&mut self, agent: Option<GroupTerminalAgent>) {
        self.input_sequence = self.input_sequence.wrapping_add(1);
        self.last_input = Some((Instant::now(), agent));
    }

    fn end_invite(&mut self) {
        self.invited = None;
        self.invite_revision = self.invite_revision.wrapping_add(1);
        self.paused = false;
        self.lock = None;
        self.latest_read = None;
        self.receipts.clear();
    }

    fn status(&self) -> GroupTerminalCollaborationStatus {
        GroupTerminalCollaborationStatus {
            rev: self.revision,
            invited: self.invited.as_ref().map(|agent| agent.invitee.clone()),
            paused: self.paused,
            lock: self.lock.as_ref().map(ExclusiveLock::status),
            recent_writes: self
                .receipts
                .iter()
                .rev()
                .filter_map(|record| record.displayed.clone())
                .take(8)
                .collect(),
            interrupted_paste_id: self.interrupted_paste_id.map(|id| id.to_string()),
        }
    }
}

pub(super) fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// Shell history, search, completion and yank can populate even an empty
// prompt. We cannot tell whether a particular key actually found a match.
fn may_fill_line(bytes: &[u8]) -> bool {
    // Check the whole frame before skipping escapes. Ctrl+Alt+Y can send
    // ESC followed by Ctrl+Y, which recalls an argument in Readline.
    if printable_input(bytes)
        || bytes
            .iter()
            .any(|byte| matches!(byte, 9 | 14 | 16 | 18 | 25))
    {
        return true;
    }
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == 0x1b {
            let rest = &bytes[i..];
            // Up/Down and Readline's Meta-., Meta-_ and Meta-< recall
            // history. Meta-/, Meta-* and Meta-{ can insert completions.
            if matches!(
                rest,
                [0x1b, b'[' | b'O', b'A' | b'B', ..]
                    | [0x1b, b'.' | b'_' | b'<' | b'/' | b'*' | b'{', ..]
            ) {
                return true;
            }
            i += escape_sequence_len(rest);
            continue;
        }
        if byte < 0x20 || byte == 0x7f {
            i += 1;
            continue;
        }
        if byte < 0x80 {
            return true;
        }
        let start = i;
        while i < bytes.len() && bytes[i] >= 0x80 {
            i += 1;
        }
        if std::str::from_utf8(&bytes[start..i])
            .is_ok_and(|text| text.chars().any(|ch| !ch.is_control()))
        {
            return true;
        }
    }
    false
}

fn escape_sequence_len(rest: &[u8]) -> usize {
    match rest.get(1) {
        None | Some(0x1b) => 1,
        Some(b'[') => {
            let mut i = 2;
            while i < rest.len() && matches!(rest[i], 0x30..=0x3f) {
                i += 1;
            }
            while i < rest.len() && matches!(rest[i], 0x20..=0x2f) {
                i += 1;
            }
            if i < rest.len() && matches!(rest[i], 0x40..=0x7e) {
                i + 1
            } else {
                rest.len()
            }
        }
        Some(b'O') => rest.len().min(3),
        Some(b']') => {
            let mut i = 2;
            while i < rest.len() {
                if rest[i] == 0x07 {
                    return i + 1;
                }
                if rest[i] == 0x1b && rest.get(i + 1) == Some(&b'\\') {
                    return i + 2;
                }
                i += 1;
            }
            rest.len()
        }
        Some(_) => 2,
    }
}

#[cfg(test)]
#[test]
fn protect_the_shell_draft_across_edits_and_pastes() {
    let activity = Collaboration::new();
    let input = |bytes: &[u8]| {
        let shell = InputObservation {
            shell: true,
            foreground: Some(1),
            ..Default::default()
        };
        activity
            .record_user_input(bytes, bytes.len(), shell)
            .expect("record key");
        activity.state().expect("state").typed
    };
    assert!(!input(b"\x7f"));
    assert!(input(b"pending"));
    assert!(input(b"\x1b[D"));
    assert!(input(b"\x7f"));
    assert!(input(b"\t"));
    assert!(!input(b"\x03"));
    assert!(input(b"\x1b[200~one\n\x1b[201~"));
    assert!(!input(b"\r"));
    for recall in [
        b"\x1b[A".as_slice(),
        b"\x1bOB",
        b"\x10",
        b"\x12",
        b"\x19",
        b"\t",
    ] {
        assert!(input(recall));
        assert!(!input(b"\x03"));
    }
    assert!(input(b"sent\nnext"));
    let mut state = activity.state().expect("state");
    state.observe_foreground(None);
    assert!(state.typed);
    state.observe_foreground(Some(2));
    assert!(!state.typed);
}

#[cfg(test)]
#[test]
fn protect_a_possible_draft_when_the_foreground_cannot_be_observed() {
    let activity = Collaboration::new();
    let input = |bytes: &[u8], observation| {
        activity
            .record_user_input(bytes, bytes.len(), observation)
            .expect("record key");
        activity.state().expect("state").typed
    };
    let unknown = InputObservation::default();
    assert!(!input(b"\x1b[I", unknown));
    assert!(input(b"git pu", unknown));
    assert!(input(b"\x7f", unknown));
    assert!(!input(b"\r", unknown));
    assert!(input(b"git pu", unknown));
    assert!(!input(b"\x03", unknown));
    let program = InputObservation {
        foreground: Some(2),
        ..Default::default()
    };
    assert!(!input(b"git pu", program));
}

#[cfg(test)]
#[test]
fn protect_the_shell_draft_across_coalesced_and_partial_frames() {
    let activity = Collaboration::new();
    let shell = InputObservation {
        shell: true,
        foreground: Some(1),
        ..Default::default()
    };
    let input = |bytes: &[u8]| {
        activity
            .record_user_input(bytes, bytes.len(), shell)
            .expect("record key");
        activity.state().expect("state").typed
    };
    for non_filling in [
        b"\x1b[D".as_slice(),
        b"\x1b[1;5D",
        b"\x1b[3~",
        b"\x1bOD",
        b"\x1bb",
        b"\x1bf",
        b"\x1b!",
        b"\x1b[200~\x1b[201~",
    ] {
        assert!(!input(non_filling), "{non_filling:?}");
    }
    for filling in [
        b"ls\x7f".as_slice(),
        b"\x1b\x19",
        b"\x1b.",
        b"\x1b_",
        b"\x1b<",
        b"\x1b/",
        b"\x1b*",
        b"\x1b{",
        b"\x1b[D\x1b/",
        b"pending\x1b[D",
        b"\x1b[Dpending",
        b"\x1b[A\x1b[D",
        b"\x1b[D\x1bOB",
        b"sent\nnext\x1b[D",
        "\u{00e9}\x1b[D".as_bytes(),
    ] {
        assert!(input(filling), "{filling:?}");
        assert!(!input(b"\x03"));
    }
    let paste = b"\x1b[200~echo hi\x1b[201~";
    let partial = b"\x1b[200~echo hi".len();
    activity
        .record_user_input(paste, partial, shell)
        .expect("record partial paste");
    assert!(activity.state().expect("state").typed);
}
