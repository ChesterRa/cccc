//! Chet's native PTY lives with its session. Browser attachments can be
//! retired independently without stopping the PTY or losing its replay buffer.
use crate::ops::codex_voice_controller::CodexVoiceAnalyst;
use anyhow::{Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use cccc_contracts::ActorRuntime;
use cccc_runtime::{
    TerminalAttachMode, TerminalAttachment, TerminalInitialOutputKind, TerminalInput,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{Mutex as AsyncMutex, watch};
use uuid::Uuid;

const SCOPE: &str = "codex-voice-terminal";
pub const PAGE_BYTES: usize = 64 * 1024;
const TERMINAL_SUBMIT_DELAY: Duration = Duration::from_millis(1_500);
const TERMINAL_REPEAT_SUBMIT_DELAY: Duration = Duration::from_millis(200);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
// A Web crash or a lost admission reply need not produce an explicit detach.
// Allow a full owner RPC deadline, but never retain an unwritten input forever.
const NATIVE_RESERVATION_TIMEOUT: Duration = Duration::from_secs(125);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    pub control: bool,
    pub takeover: bool,
    pub since: Option<u64>,
    pub snapshot: bool,
    pub size: Option<(u16, u16)>,
    pub allow_start: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Attach(Attach),
    Poll {
        id: u64,
        writable: bool,
    },
    Input {
        id: u64,
        data: String,
    },
    Resize {
        id: u64,
        cols: u16,
        rows: u16,
    },
    Detach {
        id: u64,
    },
    PrepareNative {
        delegation_id: String,
        allow_start: bool,
    },
    SubmitNative {
        delegation_id: String,
        id: Uuid,
        text: String,
    },
    CancelNative {
        delegation_id: String,
        id: Uuid,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputOutcome {
    Written,
    Blocked,
    Replaced,
}

#[derive(Serialize, Deserialize)]
pub struct Opened {
    pub id: u64,
    pub writable: bool,
    pub allowed: bool,
    pub replaced: bool,
    pub start: u64,
    pub end: u64,
    pub snapshot: bool,
    pub size: Option<(u16, u16)>,
    pub data: String,
}

#[derive(Serialize, Deserialize)]
pub struct Update {
    pub writable: bool,
    pub allowed: bool,
    pub closed: bool,
    pub end: u64,
    pub data: String,
}

struct Connection {
    output: Arc<AsyncMutex<TerminalAttachment>>,
    input: TerminalInput,
    // Dropping the sender wakes an idle reader and fences a blocked write.
    lease: watch::Sender<()>,
}

struct Submission {
    id: Uuid,
    owner: Weak<CodexVoiceAnalyst>,
    digest: [u8; 32],
    phase: Phase,
    cancelled: Arc<AtomicBool>,
}

enum Phase {
    Reserved,
    Prepared(Box<cccc_runtime::SessionStatus>),
    Waiting,
    Writing,
    NotWritten,
}

impl Submission {
    fn new(owner: Weak<CodexVoiceAnalyst>, text: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            owner,
            digest: Sha256::digest(text.as_bytes()).into(),
            phase: Phase::Reserved,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    fn cancel_before_write(&self) -> bool {
        // The owner must finish an admitted PTY transaction, including Enter.
        // Only its handoff evidence can establish that no byte was written.
        if matches!(self.phase, Phase::Writing) {
            return false;
        }
        self.cancelled.store(true, Ordering::Release);
        true
    }

    fn abandon(self, delegation_id: String) {
        if self.cancel_before_write()
            && let Some(owner) = self.owner.upgrade()
        {
            crate::ops::codex_voice_analyst::managed_runtime().spawn(async move {
                if owner.reject_native_input(&delegation_id).await.is_err() {
                    tracing::warn!("could not release an unwritten Chet terminal input");
                }
            });
        }
    }

    fn take_prepared(&mut self, text: &str) -> Result<Box<cccc_runtime::SessionStatus>> {
        ensure!(
            self.digest == <[u8; 32]>::from(Sha256::digest(text.as_bytes())),
            "Chet input does not match its reservation"
        );
        match std::mem::replace(&mut self.phase, Phase::Waiting) {
            Phase::Prepared(session) => Ok(session),
            phase => {
                self.phase = phase;
                anyhow::bail!("Chet input has no unused preparation")
            }
        }
    }

    fn begin_write(&mut self) -> bool {
        if !matches!(self.phase, Phase::Waiting) || self.cancelled.load(Ordering::Acquire) {
            return false;
        }
        self.phase = Phase::Writing;
        true
    }
}

#[derive(Default)]
struct Connections {
    epoch: u64,
    clients: HashMap<u64, Connection>,
    submissions: HashMap<String, Submission>,
}

#[derive(Default)]
pub struct Terminal {
    launch: AsyncMutex<()>,
    retired: AtomicBool,
    connections: Arc<Mutex<Connections>>,
}

impl Terminal {
    fn connections(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn epoch(&self) -> u64 {
        self.connections().epoch
    }

    /// Register before returning NativeInput to Web. A detach during Runtime
    /// admission must not let that old response authorize a new writer.
    pub async fn reserve_pending(
        &self,
        analyst: &Arc<CodexVoiceAnalyst>,
        epoch: u64,
        delegation_id: &str,
        text: &str,
    ) -> Result<()> {
        let submission = Submission::new(Arc::downgrade(analyst), text);
        let id = submission.id;
        let delegation_id = delegation_id.to_owned();
        let registered = {
            let mut state = self.connections();
            if state.epoch == epoch && !self.retired.load(Ordering::Acquire) {
                ensure!(
                    !state.submissions.contains_key(&delegation_id),
                    "Chet input is already registered"
                );
                state.submissions.insert(delegation_id.clone(), submission);
                true
            } else {
                false
            }
        };
        if !registered {
            analyst.reject_native_input(&delegation_id).await?;
            anyhow::bail!("Chet terminal connection changed");
        }
        let connections = Arc::downgrade(&self.connections);
        let until = tokio::time::Instant::now() + NATIVE_RESERVATION_TIMEOUT;
        tokio::spawn(async move {
            tokio::time::sleep_until(until).await;
            let Some(connections) = connections.upgrade() else {
                return;
            };
            let expired = connections
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take_submission(&delegation_id, id);
            if let Some(submission) = expired {
                submission.abandon(delegation_id);
            }
        });
        Ok(())
    }

    /// Web may have lost the reply to a successful write. A missing ticket
    /// or an in-flight write is never proof of non-delivery.
    pub(crate) async fn reject_pending(
        &self,
        analyst: &Arc<CodexVoiceAnalyst>,
        delegation_id: &str,
    ) -> Result<bool> {
        {
            let mut state = self.connections();
            let submission = state
                .submissions
                .get(delegation_id)
                .ok_or(super::OwnerUnavailable)?;
            if !submission.owner.ptr_eq(&Arc::downgrade(analyst))
                || !submission.cancel_before_write()
            {
                return Err(super::OwnerUnavailable.into());
            }
            state.submissions.remove(delegation_id);
        }
        analyst.reject_native_input(delegation_id).await
    }

    pub fn detach_all(&self) {
        let submissions = {
            let mut state = self.connections();
            state.epoch = state.epoch.wrapping_add(1);
            state.clients.clear();
            std::mem::take(&mut state.submissions)
        };
        for (delegation_id, submission) in submissions {
            submission.abandon(delegation_id);
        }
    }

    pub async fn execute(
        &self,
        analyst: &CodexVoiceAnalyst,
        workdir: &Path,
        runtime: ActorRuntime,
        command: Value,
    ) -> Result<Value> {
        let command: Command = serde_json::from_value(command)
            .map_err(|_| anyhow!("Invalid Chet terminal command"))?;
        let generation = analyst.generation();
        match command {
            Command::Attach(options) => {
                let epoch = self.connections().epoch;
                let _launch = self.launch.lock().await;
                let allowed = analyst.terminal_input_allowed().await;
                let attachment = self.open(analyst, workdir, options, epoch).await?;
                let mut state = self.connections();
                ensure!(state.epoch == epoch, "Chet terminal connection changed");
                state.register(attachment, allowed)
            }
            Command::Poll { id, writable } => {
                let update = self.poll(analyst, id, writable).await?;
                Ok(serde_json::to_value(update)?)
            }
            Command::Input { id, data } => {
                if !analyst.terminal_input_allowed().await {
                    return Ok(json!(InputOutcome::Blocked));
                }
                let data = STANDARD.decode(data)?;
                let (input, lease) = {
                    let state = self.connections();
                    let client = state.client(id)?;
                    (client.input.clone(), client.lease.subscribe())
                };
                let write = tokio::task::spawn_blocking(move || {
                    input.write_guarded(&data, || lease.has_changed().is_ok())
                });
                match tokio::time::timeout(WRITE_TIMEOUT, write).await {
                    Ok(result) => Ok(json!(if result?? {
                        InputOutcome::Written
                    } else {
                        InputOutcome::Replaced
                    })),
                    Err(_) => {
                        self.connections().detach(id);
                        anyhow::bail!("Chet terminal write timed out");
                    }
                }
            }
            Command::Resize { id, cols, rows } => {
                let state = self.connections();
                state.client(id)?;
                Ok(json!(cccc_runtime::resize_from_attachment(
                    SCOPE, generation, id, cols, rows
                )?))
            }
            Command::Detach { id } => {
                self.connections().detach(id);
                Ok(Value::Null)
            }
            Command::PrepareNative {
                delegation_id,
                allow_start,
            } => {
                let id = self
                    .connections()
                    .submissions
                    .get(&delegation_id)
                    .ok_or(super::OwnerUnavailable)?
                    .id;
                let _launch = self.launch.lock().await;
                ensure!(
                    matches!(
                        self.connections().submission(&delegation_id, id)?.phase,
                        Phase::Reserved
                    ),
                    "Chet input already prepared"
                );
                let session = self.ensure(analyst, workdir, None, allow_start).await?;
                self.connections().submission(&delegation_id, id)?.phase =
                    Phase::Prepared(Box::new(session));
                Ok(json!(id))
            }
            Command::SubmitNative {
                delegation_id,
                id,
                text,
            } => Ok(json!(
                self.submit(analyst, runtime, &delegation_id, id, &text)
                    .await?
            )),
            Command::CancelNative { delegation_id, id } => {
                if let Ok(submission) = self.connections().submission(&delegation_id, id) {
                    submission.cancel_before_write();
                }
                Ok(Value::Null)
            }
        }
    }

    async fn submit(
        &self,
        analyst: &CodexVoiceAnalyst,
        runtime: ActorRuntime,
        delegation_id: &str,
        id: Uuid,
        text: &str,
    ) -> Result<bool> {
        let (session, cancelled) = {
            let mut state = self.connections();
            let submission = state.submission(delegation_id, id)?;
            let session = submission.take_prepared(text)?;
            (session, Arc::clone(&submission.cancelled))
        };
        let (payload, submits) = prepared_native_input(runtime, text, true)?;
        let generation = session.actor_id.clone();
        let waiting = Arc::clone(&cancelled);
        let ready = tokio::task::spawn_blocking(move || {
            cccc_runtime::wait_for_input_ready(
                SCOPE,
                &generation,
                Duration::from_secs(15),
                &waiting,
            )
        })
        .await??;
        // Cancellation, detach and commitment to this writer are serialized.
        if !ready
            || !self
                .connections()
                .submission(delegation_id, id)?
                .begin_write()
        {
            return Ok(false);
        }
        let writing = Arc::clone(&cancelled);
        let mut write = tokio::task::spawn_blocking(move || {
            cccc_runtime::submit_sequence_for_session_with_evidence_interruptible(
                &session,
                payload.as_bytes(),
                submits,
                TERMINAL_SUBMIT_DELAY,
                TERMINAL_REPEAT_SUBMIT_DELAY,
                &writing,
            )
        });
        let handoff = match tokio::time::timeout(WRITE_TIMEOUT, &mut write).await {
            Ok(result) => result?,
            Err(_) => {
                cancelled.store(true, Ordering::Release);
                write.await?
            }
        };
        let detached = self
            .connections()
            .finish_submission(delegation_id, id, &handoff);
        match handoff {
            cccc_runtime::PtyHandoff::Accepted => Ok(true),
            cccc_runtime::PtyHandoff::Uncertain(error) => Err(error.into()),
            cccc_runtime::PtyHandoff::NotWritten(_) => {
                if detached {
                    // No caller remains to send RejectNative.
                    analyst.reject_native_input(delegation_id).await?;
                }
                Ok(false)
            }
        }
    }

    async fn poll(&self, analyst: &CodexVoiceAnalyst, id: u64, writable: bool) -> Result<Update> {
        let (output, mut lease) = {
            let state = self.connections();
            let client = state.client(id)?;
            (Arc::clone(&client.output), client.lease.subscribe())
        };
        let mut output = output.lock().await;
        let control = output.mode() == TerminalAttachMode::Control;
        // A takeover may have happened just before we subscribed. In that
        // case return the new state without waiting for the PTY to print.
        let changed = control
            && cccc_runtime::attachment_writable(SCOPE, analyst.generation(), id)? != writable;
        let mut update = Update {
            writable: false,
            allowed: false,
            closed: false,
            end: output.replay_end_cursor(),
            data: String::new(),
        };
        if !changed {
            tokio::select! {
                biased;
                result = lease.changed() => {
                    ensure!(result.is_ok(), "Chet terminal attachment closed");
                }
                result = output.next_output(PAGE_BYTES) => {
                    if let Some(page) = result? {
                        update.end = page.end_cursor;
                        update.data = STANDARD.encode(page.data);
                    } else {
                        update.closed = true;
                    }
                }
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
        if !update.closed && control {
            update.writable = cccc_runtime::attachment_writable(SCOPE, analyst.generation(), id)?;
            update.allowed = analyst.terminal_input_allowed().await;
        }
        Ok(update)
    }

    /// For in-process callers that own the attachment's lifetime directly.
    pub async fn attach_local(
        &self,
        analyst: &CodexVoiceAnalyst,
        workdir: &Path,
        options: Attach,
    ) -> Result<TerminalAttachment> {
        let epoch = self.connections().epoch;
        let _launch = self.launch.lock().await;
        self.open(analyst, workdir, options, epoch).await
    }

    async fn open(
        &self,
        analyst: &CodexVoiceAnalyst,
        workdir: &Path,
        options: Attach,
        epoch: u64,
    ) -> Result<TerminalAttachment> {
        ensure!(
            self.connections().epoch == epoch,
            "Chet terminal connection changed"
        );
        self.ensure(analyst, workdir, options.size, options.allow_start)
            .await?;
        let mode = if options.control {
            TerminalAttachMode::Control
        } else {
            TerminalAttachMode::Viewer
        };
        let state = self.connections();
        ensure!(state.epoch == epoch, "Chet terminal connection changed");
        attach(
            analyst.generation(),
            mode,
            options.takeover,
            options.since,
            options.snapshot,
            options.size,
        )
    }

    async fn ensure(
        &self,
        analyst: &CodexVoiceAnalyst,
        workdir: &Path,
        size: Option<(u16, u16)>,
        allow_start: bool,
    ) -> Result<cccc_runtime::SessionStatus> {
        ensure!(
            !self.retired.load(Ordering::Acquire),
            "Chet terminal is closing"
        );
        ensure!(
            !analyst.is_managed(),
            "Chet terminal requires the local session owner"
        );
        ensure!(analyst.tui_ready(), "This Runtime has no native terminal");
        match cccc_runtime::status(SCOPE, analyst.generation()) {
            Ok(status) if status.running => return Ok(status),
            Ok(_) | Err(cccc_runtime::RuntimeError::NotFound(_, _)) => {}
            Err(error) => return Err(error.into()),
        }
        ensure!(
            allow_start,
            "Restart Chet to apply its updated Runtime Profile."
        );
        let (cols, rows) = size.unwrap_or((120, 32));
        let spec = cccc_runtime::LaunchSpec {
            group_id: SCOPE.to_owned(),
            actor_id: analyst.generation().to_owned(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: analyst.tui_command(),
            cwd: workdir.to_owned(),
            env: analyst.tui_environment(),
            cols,
            rows,
        };
        Ok(tokio::task::spawn_blocking(move || cccc_runtime::start(spec)).await??)
    }

    pub async fn stop(&self, analyst: &CodexVoiceAnalyst, interrupt: bool) -> Result<()> {
        let _launch = self.launch.lock().await;
        self.retired.store(true, Ordering::Release);
        self.detach_all();
        let generation = analyst.generation().to_owned();
        tokio::task::spawn_blocking(move || {
            let status = match cccc_runtime::status(SCOPE, &generation) {
                Ok(status) => status,
                Err(cccc_runtime::RuntimeError::NotFound(_, _)) => return Ok(()),
                Err(error) => return Err(error),
            };
            if interrupt
                && status.running
                && !crate::ops::hermes_runtime::request_terminal_interrupt(&status)
            {
                tracing::warn!("Hermes Chet's terminal interrupt could not be confirmed");
            }
            cccc_runtime::stop_if_started_at(SCOPE, &generation, &status.started_at)?;
            Ok(())
        })
        .await??;
        Ok(())
    }
}

impl Connections {
    fn submission(&mut self, delegation_id: &str, id: Uuid) -> Result<&mut Submission> {
        self.submissions
            .get_mut(delegation_id)
            .filter(|s| s.id == id)
            .ok_or_else(|| super::OwnerUnavailable.into())
    }

    fn take_submission(&mut self, delegation_id: &str, id: Uuid) -> Option<Submission> {
        self.submission(delegation_id, id).ok()?;
        self.submissions.remove(delegation_id)
    }

    /// Return whether the caller detached before the writer finished.
    fn finish_submission(
        &mut self,
        delegation_id: &str,
        id: Uuid,
        handoff: &cccc_runtime::PtyHandoff,
    ) -> bool {
        let Ok(submission) = self.submission(delegation_id, id) else {
            return true;
        };
        if matches!(handoff, cccc_runtime::PtyHandoff::NotWritten(_)) {
            submission.phase = Phase::NotWritten;
        } else {
            self.submissions.remove(delegation_id);
        }
        false
    }

    fn detach(&mut self, id: u64) {
        if self.clients.remove(&id).is_some() {
            for client in self.clients.values() {
                client.lease.send_replace(());
            }
        }
    }

    fn client(&self, id: u64) -> Result<&Connection> {
        self.clients
            .get(&id)
            .ok_or_else(|| anyhow!("Chet terminal attachment closed"))
    }

    fn register(&mut self, mut attachment: TerminalAttachment, allowed: bool) -> Result<Value> {
        let id = attachment.attachment_id();
        let initial = attachment.take_initial_output();
        if attachment.writer_replaced() {
            for client in self.clients.values() {
                client.lease.send_replace(());
            }
        }
        let response = serde_json::to_value(Opened {
            id,
            allowed,
            writable: attachment.terminal_writable(),
            replaced: attachment.writer_replaced(),
            start: initial.start_cursor,
            end: initial.end_cursor,
            snapshot: initial.kind == TerminalInitialOutputKind::Snapshot,
            size: initial.cols.zip(initial.rows),
            data: STANDARD.encode(initial.data),
        })?;
        self.clients.insert(
            id,
            Connection {
                input: attachment.input(),
                output: Arc::new(AsyncMutex::new(attachment)),
                lease: watch::channel(()).0,
            },
        );
        Ok(response)
    }
}

fn attach(
    generation: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
    snapshot: bool,
    size: Option<(u16, u16)>,
) -> Result<TerminalAttachment> {
    match (snapshot, size) {
        (true, Some((cols, rows))) => cccc_runtime::attach_with_snapshot_and_size(
            SCOPE, generation, mode, takeover, since, cols, rows,
        ),
        (true, None) => {
            cccc_runtime::attach_with_snapshot(SCOPE, generation, mode, takeover, since)
        }
        (false, Some((cols, rows))) => {
            cccc_runtime::attach_with_size(SCOPE, generation, mode, takeover, since, cols, rows)
        }
        (false, None) => cccc_runtime::attach(SCOPE, generation, mode, takeover, since),
    }
    .map_err(Into::into)
}

fn prepared_native_input(
    runtime: ActorRuntime,
    text: &str,
    bracketed_paste: bool,
) -> Result<(String, &'static [&'static [u8]])> {
    let raw = text.trim_end_matches(['\r', '\n']);
    if raw.is_empty() {
        return Err(anyhow!("Voice Analyst native input is empty"));
    }
    let payload = if raw.contains(['\r', '\n']) && bracketed_paste {
        format!("\u{1b}[200~{raw}\u{1b}[201~")
    } else if raw.contains(['\r', '\n']) {
        return Err(anyhow!(
            "Voice Analyst terminal has not enabled safe multiline paste"
        ));
    } else {
        raw.to_owned()
    };
    let submits: &'static [&'static [u8]] = if runtime == ActorRuntime::Codex {
        crate::ops::actor_delivery::CODEX_SUBMIT
    } else {
        &[b"\r"]
    };
    Ok((payload, submits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_voice_input_uses_the_same_runtime_submit_conventions_as_actors() {
        let (codex, submits) =
            prepared_native_input(ActorRuntime::Codex, "one line", false).expect("Codex input");
        assert_eq!(codex, "one line");
        let first = if cfg!(windows) {
            &b"\x1b[F\r"[..]
        } else {
            b"\r"
        };
        assert_eq!(submits, &[first, &b"\r"[..]]);
        assert!(prepared_native_input(ActorRuntime::Codex, "one\ntwo", false).is_err());

        let (claude, submits) =
            prepared_native_input(ActorRuntime::Claude, "one\ntwo", true).expect("Claude input");
        assert_eq!(claude, "\u{1b}[200~one\ntwo\u{1b}[201~");
        assert_eq!(submits, &[&b"\r"[..]]);
    }

    #[test]
    fn disconnect_fences_registered_native_submissions() {
        let terminal = Terminal::default();
        for phase in [
            Phase::Reserved,
            Phase::Waiting,
            Phase::NotWritten,
            Phase::Writing,
        ] {
            let mut submission = Submission::new(Weak::new(), "question");
            let id = submission.id;
            let cancelled = Arc::clone(&submission.cancelled);
            let writing = matches!(phase, Phase::Writing);
            submission.phase = phase;
            let epoch = terminal.epoch();
            terminal
                .connections()
                .submissions
                .insert("input".into(), submission);
            terminal.detach_all();
            assert_ne!(terminal.epoch(), epoch);
            assert_eq!(cancelled.load(Ordering::Acquire), !writing);
            assert!(terminal.connections().submission("input", id).is_err());
            // An old deadline must not retire a later reservation.
            let next = Submission::new(Weak::new(), "next");
            let next_id = next.id;
            terminal
                .connections()
                .submissions
                .insert("input".into(), next);
            assert!(
                terminal
                    .connections()
                    .take_submission("input", id)
                    .is_none()
            );
            assert!(
                terminal
                    .connections()
                    .take_submission("input", next_id)
                    .is_some()
            );
        }
    }

    #[test]
    fn call_closure_can_cancel_the_wait_but_not_split_a_pty_write() {
        let mut waiting = Submission::new(Weak::new(), "question");
        waiting.phase = Phase::Waiting;
        assert!(waiting.cancel_before_write());
        assert!(!waiting.begin_write());

        let mut committed = Submission::new(Weak::new(), "question");
        committed.phase = Phase::Waiting;
        assert!(committed.begin_write());
        assert!(!committed.cancel_before_write());
        assert!(!committed.cancelled.load(Ordering::Acquire));
        assert!(!committed.begin_write());
    }

    #[test]
    fn only_an_unwritten_handoff_can_be_rejected_after_submission() {
        use cccc_runtime::{PtyHandoff, PtyHandoffReason};
        for handoff in [
            PtyHandoff::NotWritten(PtyHandoffReason::Cancelled),
            PtyHandoff::Uncertain(PtyHandoffReason::Cancelled),
            PtyHandoff::Accepted,
        ] {
            let mut state = Connections::default();
            let mut submission = Submission::new(Weak::new(), "question");
            let id = submission.id;
            submission.phase = Phase::Writing;
            state.submissions.insert("input".into(), submission);
            assert!(!state.finish_submission("input", id, &handoff));
            if matches!(handoff, PtyHandoff::NotWritten(_)) {
                let pending = state.submission("input", id).expect("awaiting rejection");
                assert!(matches!(pending.phase, Phase::NotWritten));
                assert!(pending.take_prepared("question").is_err());
            } else {
                assert!(state.submission("input", id).is_err());
            }
        }
    }

    #[test]
    fn native_preparation_matches_one_delegation_and_exact_text_once() {
        let mut state = Connections::default();
        let mut pending = Submission::new(Weak::new(), "question");
        assert!(pending.take_prepared("question").is_err());
        let session = serde_json::from_value(json!({
            "group_id": SCOPE, "actor_id": "generation", "runner": cccc_contracts::RunnerKind::Pty,
            "running": true, "cwd": ".", "started_at": "start"
        }))
        .expect("terminal fixture");
        pending.phase = Phase::Prepared(Box::new(session));
        let id = pending.id;
        state.submissions.insert("input".into(), pending);
        assert!(state.submission("another", id).is_err());
        assert!(state.submission("input", Uuid::new_v4()).is_err());
        let pending = state.submission("input", id).expect("same delegation");
        assert!(pending.take_prepared("substitution").is_err());
        assert!(pending.take_prepared("question").is_ok());
        assert!(pending.take_prepared("question").is_err());
    }

    #[test]
    fn reattaching_keeps_the_pty_but_revokes_old_writers() {
        let temp = tempfile::tempdir().expect("temporary terminal workspace");
        let generation = Uuid::new_v4().to_string();
        let original = cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: SCOPE.to_owned(),
            actor_id: generation.clone(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: crate::session_owner::idle_command(60),
            cwd: temp.path().to_owned(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        })
        .expect("start PTY");
        let terminal = Terminal::default();
        let register = |takeover| {
            let attachment = attach(
                &generation,
                TerminalAttachMode::Control,
                takeover,
                None,
                false,
                None,
            )
            .expect("control attachment");
            let input = attachment.input();
            let opened: Opened = serde_json::from_value(
                terminal
                    .connections()
                    .register(attachment, true)
                    .expect("register"),
            )
            .expect("read open response");
            (opened, input)
        };
        let (first, old) = register(false);
        assert!(first.writable && !first.replaced);
        let (second, current) = register(true);
        assert!(second.writable && second.replaced);
        assert!(
            !old.write(b"stale")
                .expect("replacement fences prior controller")
        );
        assert!(current.write(b"live\n").expect("current controller writes"));
        let lease = terminal
            .connections()
            .client(second.id)
            .expect("current lease")
            .lease
            .subscribe();
        terminal.detach_all();
        assert!(lease.has_changed().is_err());
        assert!(terminal.connections().client(second.id).is_err());
        assert!(
            !current
                .write(b"late")
                .expect("detach fences a cached input handle")
        );
        let (third, _) = register(false);
        assert!(third.writable && !third.replaced);
        assert_ne!(third.id, second.id);
        assert_eq!(
            cccc_runtime::status(SCOPE, &generation)
                .expect("still running")
                .started_at,
            original.started_at
        );
        terminal.detach_all();
        cccc_runtime::stop_if_started_at(SCOPE, &generation, &original.started_at)
            .expect("stop fixture");
    }
}
