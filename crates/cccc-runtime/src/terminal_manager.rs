use crate::RuntimeError;
use crate::registry::{lookup, with_session};
use crate::terminal_attach::{AttachmentRegistry, TerminalAttachMode, TerminalAttachment};

pub fn attach(
    group_id: &str,
    actor_id: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
) -> Result<TerminalAttachment, RuntimeError> {
    attach_inner(group_id, actor_id, mode, takeover, since, false, None)
}

pub fn attach_with_snapshot(
    group_id: &str,
    actor_id: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
) -> Result<TerminalAttachment, RuntimeError> {
    attach_inner(group_id, actor_id, mode, takeover, since, true, None)
}

pub fn attach_with_size(
    group_id: &str,
    actor_id: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
    cols: u16,
    rows: u16,
) -> Result<TerminalAttachment, RuntimeError> {
    attach_inner(
        group_id,
        actor_id,
        mode,
        takeover,
        since,
        false,
        Some((cols, rows)),
    )
}

pub fn attach_with_snapshot_and_size(
    group_id: &str,
    actor_id: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
    cols: u16,
    rows: u16,
) -> Result<TerminalAttachment, RuntimeError> {
    attach_inner(
        group_id,
        actor_id,
        mode,
        takeover,
        since,
        true,
        Some((cols, rows)),
    )
}

fn attach_inner(
    group_id: &str,
    actor_id: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
    prefer_snapshot: bool,
    initial_size: Option<(u16, u16)>,
) -> Result<TerminalAttachment, RuntimeError> {
    with_session(group_id, actor_id, |session| {
        session.attach(mode, takeover, since, prefer_snapshot, initial_size)
    })
}

pub fn attachment_writable(
    group_id: &str,
    actor_id: &str,
    attachment_id: u64,
) -> Result<bool, RuntimeError> {
    with_session(group_id, actor_id, |session| {
        session.attachment_writable(attachment_id)
    })
}

/// The PTY's current size as `(cols, rows)`. Viewers follow it; only the writer changes it.
pub fn terminal_size(group_id: &str, actor_id: &str) -> Result<(u16, u16), RuntimeError> {
    with_session(group_id, actor_id, |session| session.terminal_size())
}

pub fn resize_from_attachment(
    group_id: &str,
    actor_id: &str,
    attachment_id: u64,
    cols: u16,
    rows: u16,
) -> Result<bool, RuntimeError> {
    with_session(group_id, actor_id, |session| {
        session.resize_from_attachment(attachment_id, cols, rows)
    })
}

pub(crate) fn write_from_attachment(
    group_id: &str,
    actor_id: &str,
    registry: &AttachmentRegistry,
    attachment_id: u64,
    data: &[u8],
    current: impl Fn() -> bool,
) -> Result<bool, RuntimeError> {
    if data.is_empty() {
        return Ok(true);
    }
    let session = lookup(group_id, actor_id)?;
    let gate = session
        .lock()
        .map_err(|_| RuntimeError::Poisoned)?
        .input_gate();
    // Revocation is authoritative here too: a dropped or replaced attachment
    // must release the input lane even if its Actor has stopped reading.
    let revoked = || !current() || !matches!(registry.is_writer(attachment_id), Ok(true));
    let Some(_guard) = crate::cancellation::lock_interruptibly(&gate, &revoked)? else {
        return Ok(false);
    };
    let (writer, collaboration, observation) = {
        let mut session = session.lock().map_err(|_| RuntimeError::Poisoned)?;
        let Some(writer) = session.input_writer_from_attachment(registry, attachment_id)? else {
            return Ok(false);
        };
        let collaboration = session.group_terminal_collaboration().cloned();
        let observation = collaboration
            .as_ref()
            .map(|_| session.group_terminal_observation(false));
        (writer, collaboration, observation)
    };
    if let Some((collaboration, observation)) = collaboration.zip(observation) {
        let report = crate::group_terminal::terminal_report(data);
        let cancelled = || revoked() || (!report && collaboration.user_input_blocked());
        let progress =
            crate::pty_input::write_input_interruptibly_tracked(&writer, data, &cancelled)?;
        collaboration.record_user_input(data, progress.written, observation)?;
        progress.result.map_err(RuntimeError::from)
    } else {
        crate::pty_input::write_input_interruptibly(&writer, data, &revoked)
    }
}
