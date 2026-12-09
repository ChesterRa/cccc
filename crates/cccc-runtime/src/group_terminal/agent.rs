use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use cccc_contracts::group_terminal::{
    GroupTerminalLockStatus, GroupTerminalReceipt, GroupTerminalRecentWrite,
    GroupTerminalRejection as Reject, GroupTerminalScreen, GroupTerminalWriteAction as Action,
    GroupTerminalWriteResult as WriteResult,
};
use serde::{Deserialize, Serialize};

use crate::RuntimeError;
use crate::cancellation::lock_interruptibly;
use crate::pty_input::write_input_interruptibly_tracked;
use crate::registry::{SharedSession, lookup};
use crate::session_history::{GroupTerminalOutput, OutputState};
use tokio::sync::watch;

use super::collaboration::{
    CollaborationState, ExclusiveLock, ReadTicket, StoredReceipt, epoch_ms,
};
use super::input::{InputObservation, PASTE_END, PASTE_START};
use super::{Collaboration, GroupTerminalAgent, SCOPE};

const OTHER_INPUT_WAIT: Duration = Duration::from_millis(500);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const RECEIPT_LIMIT: usize = 64;
const MAX_AGENT_INPUT: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupTerminalInput {
    Run(String),
    Keys(Vec<String>),
}

#[derive(Serialize)]
pub struct GroupTerminalRead {
    screen: Option<GroupTerminalScreen>,
    version: Option<String>,
    output_after_input: bool,
    input_line: &'static str,
    foreground: &'static str,
    secret_input: Option<bool>,
    paused: bool,
    lock: Option<GroupTerminalLockStatus>,
    output: String,
    cursor: u64,
    output_gap: bool,
    has_more: bool,
}

fn admitted(
    group: &str,
    agent: &GroupTerminalAgent,
) -> Result<(SharedSession, Arc<Collaboration>), RuntimeError> {
    let session = lookup(SCOPE, group).map_err(|error| match error {
        RuntimeError::NotFound(..) => RuntimeError::GroupTerminalNotInvited,
        other => other,
    })?;
    let collaboration = {
        let mut session = session.lock().map_err(|_| RuntimeError::Poisoned)?;
        if !session.status().running
            || agent.authority.as_ref().is_some_and(|authority| {
                session.group_terminal_generation() != Some(authority.generation.as_str())
            })
        {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        session
            .group_terminal_collaboration()
            .cloned()
            .ok_or(RuntimeError::GroupTerminalNotInvited)?
    };
    {
        let state = collaboration.state()?;
        require_invite(&state, agent)?;
    }
    Ok((session, collaboration))
}

fn require_invite(
    state: &CollaborationState,
    agent: &GroupTerminalAgent,
) -> Result<(), RuntimeError> {
    if state.closed || state.invited.as_ref() != Some(agent) {
        return Err(RuntimeError::GroupTerminalNotInvited);
    }
    Ok(())
}

pub fn read(
    group: &str,
    agent: &GroupTerminalAgent,
    cursor: Option<u64>,
    yield_time: Duration,
    byte_limit: usize,
    token: String,
) -> Result<GroupTerminalRead, RuntimeError> {
    read_guarded(group, agent, cursor, yield_time, byte_limit, token, || true)
}

pub fn read_guarded(
    group: &str,
    agent: &GroupTerminalAgent,
    cursor: Option<u64>,
    yield_time: Duration,
    byte_limit: usize,
    token: String,
    current: impl Fn() -> bool,
) -> Result<GroupTerminalRead, RuntimeError> {
    let (session, collaboration) = admitted(group, agent)?;
    let (gate, history) = {
        let session = session.lock().map_err(|_| RuntimeError::Poisoned)?;
        (session.input_gate(), session.history_handle())
    };
    let (order, invite_revision) = {
        let mut state = collaboration.state()?;
        require_invite(&state, agent)?;
        if !current() {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        state.reads = state.reads.wrapping_add(1);
        (state.reads, state.invite_revision)
    };
    let start = Instant::now();
    let output_deadline = start + yield_time.min(Duration::from_secs(30));
    let deadline = output_deadline.max(start + OTHER_INPUT_WAIT);
    let mut changes = collaboration.changes();
    let mut output_changes = history.output_changes();
    let cancelled = || {
        !current()
            || collaboration.state().map_or(true, |state| {
                state.closed || state.paused || state.invite_revision != invite_revision
            })
    };

    loop {
        let guard = read_gate(&gate, deadline, &cancelled)?;
        let observation = session
            .lock()
            .map_err(|_| RuntimeError::Poisoned)?
            .group_terminal_observation(false);
        let (input_sequence, revision, after, last_input, paused) = {
            let mut state = collaboration.state()?;
            require_invite(&state, agent)?;
            if !current() || state.invite_revision != invite_revision {
                return Err(RuntimeError::GroupTerminalNotInvited);
            }
            state.observe_foreground(observation.foreground);
            (
                state.input_sequence,
                state.revision,
                cursor
                    .unwrap_or(state.invite_cursor)
                    .max(state.invite_cursor),
                state.last_input.clone(),
                state.paused,
            )
        };
        let sampled_in_gate = guard.is_some();
        drop(guard);

        let recent_input = last_input.as_ref().and_then(|(at, source)| {
            (source.as_ref() != Some(agent)).then_some(*at + OTHER_INPUT_WAIT)
        });
        let now = Instant::now();
        let ready = recent_input.is_none_or(|until| until <= now);
        let waiting_for_output =
            cursor.is_some() && now < output_deadline && history.displayed_cursor()? <= after;
        if !paused && now < deadline && (!ready || waiting_for_output) {
            let until = if waiting_for_output {
                output_deadline
            } else {
                deadline
            };
            wait_for_change(
                &mut changes,
                &mut output_changes,
                recent_input
                    .filter(|at| *at > now)
                    .map_or(until, |at| at.min(until)),
            );
            continue;
        }

        let output = history.group_terminal_output(after, byte_limit.clamp(1, 200_000))?;
        let guard = read_gate(&gate, deadline, &cancelled)?;
        let mut state = collaboration.state()?;
        require_invite(&state, agent)?;
        if !current() || state.invite_revision != invite_revision {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        let consistent = state.input_sequence == input_sequence && state.revision == revision;
        if !consistent && !state.paused && Instant::now() < deadline {
            continue;
        }
        let version = if order == state.reads {
            let valid = sampled_in_gate
                && guard.is_some()
                && ready
                && consistent
                && !state.paused
                && output.screen.is_some();
            state.latest_read = valid.then(|| ReadTicket {
                token: token.clone(),
                input_sequence,
                revision,
            });
            valid.then_some(token)
        } else {
            None
        };
        return Ok(read_result(
            &state,
            output,
            observation,
            last_input.map(|(at, _)| at),
            version,
        ));
    }
}

fn read_gate<'a>(
    gate: &'a Mutex<()>,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<MutexGuard<'a, ()>>, RuntimeError> {
    match gate.try_lock() {
        Ok(guard) => Ok(Some(guard)),
        Err(TryLockError::WouldBlock) => {
            lock_interruptibly(gate, &|| Instant::now() >= deadline || cancelled())
        }
        Err(TryLockError::Poisoned(_)) => Err(RuntimeError::Poisoned),
    }
}

fn wait_for_change(
    changes: &mut watch::Receiver<()>,
    output: &mut watch::Receiver<OutputState>,
    until: Instant,
) {
    let wait = until.saturating_duration_since(Instant::now());
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.block_on(async {
            tokio::select! {
                _ = changes.changed() => {},
                _ = output.changed() => {},
                _ = tokio::time::sleep(wait) => {},
            }
        });
    } else {
        std::thread::sleep(wait.min(Duration::from_millis(25)));
    }
}

fn read_result(
    state: &CollaborationState,
    output: GroupTerminalOutput,
    observation: InputObservation,
    last_input: Option<Instant>,
    version: Option<String>,
) -> GroupTerminalRead {
    GroupTerminalRead {
        screen: output.screen,
        version,
        output_after_input: last_input
            .is_none_or(|input| output.last_output_at.is_some_and(|at| at >= input)),
        input_line: if state.typed { "typed" } else { "unknown" },
        foreground: if observation.shell {
            "shell"
        } else if observation.foreground.is_some() {
            "program"
        } else {
            "unknown"
        },
        secret_input: observation.hidden_input,
        paused: state.paused,
        lock: state.lock.as_ref().map(ExclusiveLock::status),
        output: output.page.data,
        cursor: output.page.end_cursor,
        output_gap: output.page.cursor_expired,
        has_more: output.page.has_more,
    }
}

pub fn request_lock(
    group: &str,
    agent: &GroupTerminalAgent,
    id: String,
    reason: String,
    minutes: u8,
) -> Result<Option<GroupTerminalLockStatus>, RuntimeError> {
    let (_, collaboration) = admitted(group, agent)?;
    let mut state = collaboration.state()?;
    require_invite(&state, agent)?;
    if !state.paused && state.lock.is_none() {
        state.lock = Some(ExclusiveLock::requested(id, reason, minutes));
        collaboration.invalidate_writes(&mut state);
    }
    Ok(state.lock.as_ref().map(ExclusiveLock::status))
}

pub fn release_lock(group: &str, agent: &GroupTerminalAgent) -> Result<(), RuntimeError> {
    let (_, collaboration) = admitted(group, agent)?;
    let mut state = collaboration.state()?;
    require_invite(&state, agent)?;
    if state.lock.take().is_some() {
        collaboration.invalidate_writes(&mut state);
    }
    Ok(())
}

pub fn receipt(
    group: &str,
    agent: &GroupTerminalAgent,
    id: &str,
) -> Result<Option<GroupTerminalReceipt>, RuntimeError> {
    let (_, collaboration) = admitted(group, agent)?;
    let state = collaboration.state()?;
    require_invite(&state, agent)?;
    Ok(state
        .receipts
        .iter()
        .find(|stored| stored.receipt.request_id == id)
        .map(|stored| stored.receipt.clone()))
}

pub fn write(
    group: &str,
    agent: &GroupTerminalAgent,
    input: GroupTerminalInput,
    version: String,
    request_id: String,
) -> Result<GroupTerminalReceipt, RuntimeError> {
    write_guarded(group, agent, input, version, request_id, || true)
}

pub fn write_guarded(
    group: &str,
    agent: &GroupTerminalAgent,
    input: GroupTerminalInput,
    version: String,
    request_id: String,
    current: impl Fn() -> bool,
) -> Result<GroupTerminalReceipt, RuntimeError> {
    let (session, collaboration) = admitted(group, agent)?;
    let deadline = Instant::now() + WRITE_TIMEOUT;
    let admitted_revision = {
        let state = collaboration.state()?;
        require_invite(&state, agent)?;
        if !current() {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        if let Some(receipt) = cached_receipt(&state, &input, &version, &request_id) {
            return Ok(receipt);
        }
        state.invite_revision
    };
    let (gate, history) = {
        let session = session.lock().map_err(|_| RuntimeError::Poisoned)?;
        (session.input_gate(), session.history_handle())
    };
    let cancelled = || {
        !current()
            || Instant::now() >= deadline
            || collaboration.state().map_or(true, |state| {
                state.closed || state.paused || state.invite_revision != admitted_revision
            })
    };
    let Some(_guard) = lock_interruptibly(&gate, &cancelled)? else {
        let mut state = collaboration.state()?;
        require_invite(&state, agent)?;
        if !current() || state.invite_revision != admitted_revision {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        // A matching operation may have completed while this call waited.
        if let Some(receipt) = cached_receipt(&state, &input, &version, &request_id) {
            return Ok(receipt);
        }
        let reason = if state.paused {
            Reject::Paused
        } else {
            Reject::NoVersion
        };
        let receipt = refused(request_id, reason);
        if version.len() <= 128 && encode_input(&input, false, false).is_some() {
            remember(
                &collaboration,
                &mut state,
                StoredReceipt {
                    receipt: receipt.clone(),
                    input,
                    version,
                    displayed: None,
                },
            );
        }
        return Ok(receipt);
    };
    let (paste, cursor_keys) = history.group_terminal_input_modes()?;
    let encoded = encode_input(&input, paste, cursor_keys);
    let (writer, observation) = {
        let mut session = session.lock().map_err(|_| RuntimeError::Poisoned)?;
        let observation = session.group_terminal_observation(true);
        (session.input_writer()?, observation)
    };
    let (revision, invite_revision) = {
        let mut state = collaboration.state()?;
        require_invite(&state, agent)?;
        if !current() || state.invite_revision != admitted_revision {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        if let Some(receipt) = cached_receipt(&state, &input, &version, &request_id) {
            return Ok(receipt);
        }
        if encoded.is_none() {
            return Ok(refused(request_id, Reject::InvalidInput));
        }
        if version.len() > 128 {
            return Ok(refused(request_id, Reject::NoVersion));
        }
        state.observe_foreground(observation.foreground);
        if let Some(reason) = write_refusal(&state, observation, &version) {
            let receipt = refused(request_id, reason);
            remember(
                &collaboration,
                &mut state,
                StoredReceipt {
                    receipt: receipt.clone(),
                    input,
                    version,
                    displayed: None,
                },
            );
            return Ok(receipt);
        }
        (state.revision, state.invite_revision)
    };
    let (action, text, data) = encoded.expect("validated terminal input");
    let cancelled = || {
        !current()
            || Instant::now() >= deadline
            || collaboration.state().map_or(true, |state| {
                state.closed || state.revision != revision || state.invited.as_ref() != Some(agent)
            })
    };
    let progress = write_input_interruptibly_tracked(&writer, &data, &cancelled)?;
    let mut state = collaboration.state()?;
    let receipt = if progress.written == 0 {
        if !current() {
            return Err(RuntimeError::GroupTerminalNotInvited);
        }
        refused(
            request_id,
            write_refusal(&state, observation, &version).unwrap_or(Reject::NoVersion),
        )
    } else {
        let result = if progress.written == data.len() && matches!(progress.result, Ok(true)) {
            WriteResult::Written
        } else {
            WriteResult::Uncertain
        };
        state.typed = false;
        state.record_input(Some(agent.clone()));
        if paste
            && action == Action::Run
            && progress.written >= PASTE_START.len()
            && progress.written < data.len() - 1
        {
            state.interrupted_paste_id = Some(state.input_sequence);
        }
        GroupTerminalReceipt {
            request_id,
            result,
            reason: None,
        }
    };
    let displayed = (progress.written > 0).then(|| GroupTerminalRecentWrite {
        at_ms: epoch_ms(),
        action,
        text,
        result: receipt.result,
    });
    if current()
        && !state.closed
        && state.invite_revision == invite_revision
        && state.invited.as_ref() == Some(agent)
    {
        remember(
            &collaboration,
            &mut state,
            StoredReceipt {
                receipt: receipt.clone(),
                input,
                version,
                displayed,
            },
        );
    } else {
        collaboration.invalidate_writes(&mut state);
    }
    Ok(receipt)
}

fn cached_receipt(
    state: &CollaborationState,
    input: &GroupTerminalInput,
    version: &str,
    request_id: &str,
) -> Option<GroupTerminalReceipt> {
    let stored = state
        .receipts
        .iter()
        .find(|item| item.receipt.request_id == request_id)?;
    Some(if &stored.input == input && stored.version == version {
        stored.receipt.clone()
    } else {
        refused(request_id.into(), Reject::RequestIdReused)
    })
}

fn remember(collaboration: &Collaboration, state: &mut CollaborationState, stored: StoredReceipt) {
    state.receipts.push_back(stored);
    if state.receipts.len() > RECEIPT_LIMIT {
        state.receipts.pop_front();
    }
    collaboration.invalidate_writes(state);
}

fn write_refusal(
    state: &CollaborationState,
    observation: InputObservation,
    version: &str,
) -> Option<Reject> {
    if state.closed || state.invited.is_none() {
        return Some(Reject::NotInvited);
    }
    if state.paused {
        return Some(Reject::Paused);
    }
    let Some(ticket) = state
        .latest_read
        .as_ref()
        .filter(|ticket| ticket.token == version)
    else {
        return Some(Reject::NoVersion);
    };
    if ticket.input_sequence != state.input_sequence {
        return Some(Reject::InputChanged);
    }
    if ticket.revision != state.revision {
        return Some(Reject::NoVersion);
    }
    if observation.hidden_input == Some(true) {
        return Some(Reject::SecretInput);
    }
    if state.interrupted_paste_id.is_some() {
        return Some(Reject::UserPasting);
    }
    if state.typed || observation.unread {
        return Some(Reject::InputPending);
    }
    None
}

fn refused(request_id: String, reason: Reject) -> GroupTerminalReceipt {
    GroupTerminalReceipt {
        request_id,
        result: WriteResult::NotWritten,
        reason: Some(reason),
    }
}

fn encode_input(
    input: &GroupTerminalInput,
    paste: bool,
    cursor_keys: bool,
) -> Option<(Action, String, Vec<u8>)> {
    let mut data = Vec::new();
    match input {
        GroupTerminalInput::Run(command) => {
            if command.trim().is_empty()
                || command.len() > MAX_AGENT_INPUT
                || command.chars().any(char::is_control)
            {
                return None;
            }
            if paste {
                data.extend_from_slice(PASTE_START);
            }
            data.extend_from_slice(command.as_bytes());
            if paste {
                data.extend_from_slice(PASTE_END);
            }
            data.push(b'\r');
            Some((Action::Run, command.clone(), data))
        }
        GroupTerminalInput::Keys(keys) => {
            if keys.is_empty() || keys.len() > 128 {
                return None;
            }
            for key in keys {
                let bytes: &[u8] = match key.as_str() {
                    "Enter" => b"\r",
                    "Tab" => b"\t",
                    "Esc" => b"\x1b",
                    "Up" if cursor_keys => b"\x1bOA",
                    "Down" if cursor_keys => b"\x1bOB",
                    "Right" if cursor_keys => b"\x1bOC",
                    "Left" if cursor_keys => b"\x1bOD",
                    "Up" => b"\x1b[A",
                    "Down" => b"\x1b[B",
                    "Right" => b"\x1b[C",
                    "Left" => b"\x1b[D",
                    "Backspace" => b"\x7f",
                    "C-c" => b"\x03",
                    "C-d" => b"\x04",
                    "C-l" => b"\x0c",
                    text if !text.is_empty() && !text.chars().any(char::is_control) => {
                        text.as_bytes()
                    }
                    _ => return None,
                };
                if data.len() + bytes.len() > MAX_AGENT_INPUT {
                    return None;
                }
                data.extend_from_slice(bytes);
            }
            Some((Action::Keys, keys.join(" "), data))
        }
    }
}
