//! The Hermes client for sessions shared with a writable native terminal.
mod connection;
mod projection;
mod worker;

use super::{AnalystEvent, SessionPurpose, acp::CancelOutcome};
use crate::ops::runtime_session::native_acp::PromptReceipt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

pub(super) use connection::Launch;

type Reply<T> = oneshot::Sender<io::Result<T>>;

pub(super) struct HermesGateway {
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<AnalystEvent>,
    task: Mutex<Option<JoinHandle<()>>>,
    running: Arc<AtomicBool>,
    prompt_state: watch::Receiver<PromptState>,
    session_execution: watch::Receiver<SessionExecution>,
    receipt: Arc<PromptReceipt>,
    permissions: Arc<Mutex<BTreeMap<String, Permission>>>,
}

// The transition time travels with the observation. Giving each status
// read a fresh timestamp would make a stale read win over a later event.
struct SessionExecution {
    generation: Option<u64>,
    observed_at: String,
}

impl SessionExecution {
    fn new(generation: Option<u64>) -> Self {
        Self {
            generation,
            observed_at: cccc_contracts::utc_now(),
        }
    }
}

#[derive(Clone)]
struct Permission {
    execution: u64,
    title: String,
    allows_once: bool,
    allows_deny: bool,
}

enum Command {
    Submit {
        delegation: String,
        text: String,
        reply: Reply<String>,
    },
    Cancel {
        target: CancelTarget,
        reply: Reply<bool>,
    },
    Permission {
        request_id: String,
        allow: bool,
        reply: Reply<()>,
    },
    Close,
}

enum CancelTarget {
    Current,
    Delegation(String),
    Admission(String),
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptState {
    Idle,
    Open,
    Settled,
    Unconfirmed,
}

/// The exact input was withdrawn before it could run.
#[derive(Debug)]
pub(crate) enum CancelledBeforeStart {
    Host,
    Runtime,
}

impl std::fmt::Display for CancelledBeforeStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hermes prompt was cancelled before starting")
    }
}

impl std::error::Error for CancelledBeforeStart {}

impl HermesGateway {
    pub(super) async fn attach(
        launch: Launch,
        session_id: String,
        generation: String,
        purpose: SessionPurpose,
        receipt: PromptReceipt,
    ) -> io::Result<Self> {
        let (connection, snapshot) =
            connection::Connection::attach(&launch, &session_id, None).await?;
        let (commands, receiver) = mpsc::channel(32);
        let (events, _) = broadcast::channel(2048);
        let (prompt_state, prompt_observation) = watch::channel(PromptState::Idle);
        let running = Arc::new(AtomicBool::new(true));
        let permissions = Arc::new(Mutex::new(BTreeMap::new()));
        let receipt = Arc::new(receipt);
        let worker = worker::Worker::new(
            launch,
            connection,
            &snapshot,
            session_id,
            generation,
            purpose,
            events.clone(),
            prompt_state,
            Arc::clone(&receipt),
            Arc::clone(&permissions),
        )?;
        let session_execution = worker.session_execution.subscribe();
        let worker_running = Arc::clone(&running);
        let task = tokio::spawn(async move {
            worker.run(receiver).await;
            worker_running.store(false, Ordering::Release);
        });
        Ok(Self {
            commands,
            events,
            task: Mutex::new(Some(task)),
            running,
            prompt_state: prompt_observation,
            session_execution,
            receipt,
            permissions,
        })
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        self.events.subscribe()
    }

    #[cfg(test)]
    pub(super) fn publish_for_test(&self, event: AnalystEvent) {
        let _ = self.events.send(event);
    }

    pub(super) fn running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub(super) fn resumable(&self) -> bool {
        self.receipt.resumable()
    }

    pub(super) fn has_open_prompt(&self) -> bool {
        *self.prompt_state.borrow() == PromptState::Open
    }

    pub(super) fn execution(&self) -> (bool, String) {
        let observation = self.session_execution.borrow();
        (
            observation.generation.is_some(),
            observation.observed_at.clone(),
        )
    }

    pub(super) fn permissions(&self) -> Vec<Value> {
        self.permissions
            .lock()
            .map(|permissions| {
                permissions
                    .iter()
                    .map(|(id, permission)| {
                        json!({
                            "request_id":id, "kind":"permission", "title":permission.title,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) async fn start_prompt(&self, delegation: &str, text: &str) -> io::Result<String> {
        self.request(|reply| Command::Submit {
            delegation: delegation.to_owned(),
            text: text.to_owned(),
            reply,
        })
        .await
    }

    pub(super) async fn cancel_current(&self) -> io::Result<bool> {
        self.cancel(CancelTarget::Current).await
    }

    pub(super) async fn cancel_pending(&self, delegation_id: &str) -> io::Result<bool> {
        self.cancel(CancelTarget::Delegation(delegation_id.to_owned()))
            .await
    }

    pub(super) async fn cancel_turn(&self, admission_id: &str) -> io::Result<()> {
        if self
            .cancel(CancelTarget::Admission(admission_id.to_owned()))
            .await?
        {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Hermes admission is no longer active",
        ))
    }

    async fn cancel(&self, target: CancelTarget) -> io::Result<bool> {
        self.request(|reply| Command::Cancel { target, reply })
            .await
    }

    pub(super) async fn cancel_and_settle(&self, timeout: Duration) -> CancelOutcome {
        let prior_state = *self.prompt_state.borrow();
        let deadline = tokio::time::Instant::now() + timeout;
        match tokio::time::timeout_at(deadline, self.cancel(CancelTarget::Stop)).await {
            Ok(Ok(true)) => {}
            Ok(Ok(false))
                if prior_state == PromptState::Idle || prior_state == PromptState::Settled =>
            {
                return CancelOutcome::NoTurn;
            }
            _ => return CancelOutcome::Unconfirmed,
        }
        let mut observation = self.prompt_state.clone();
        let settled = tokio::time::timeout_at(
            deadline,
            observation.wait_for(|state| *state != PromptState::Open),
        )
        .await
        .is_ok_and(|state| state.is_ok_and(|state| *state == PromptState::Settled));
        if settled {
            CancelOutcome::Settled
        } else {
            CancelOutcome::Requested
        }
    }

    pub(super) async fn respond_permission(&self, request_id: &str, allow: bool) -> io::Result<()> {
        self.request(|reply| Command::Permission {
            request_id: request_id.to_owned(),
            allow,
            reply,
        })
        .await
    }

    async fn request<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> io::Result<T> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(make(sender))
            .await
            .map_err(|_| closed())?;
        receiver.await.map_err(|_| closed())?
    }

    pub(super) async fn close(&self) {
        let mut task = self.task.lock().ok().and_then(|mut task| task.take());
        let Some(task) = task.as_mut() else {
            return;
        };
        if tokio::time::timeout(Duration::from_secs(2), async {
            let _ = self.commands.send(Command::Close).await;
            let _ = (&mut *task).await;
        })
        .await
        .is_err()
        {
            task.abort();
            let _ = task.await;
        }
        self.running.store(false, Ordering::Release);
    }
}

impl Drop for HermesGateway {
    fn drop(&mut self) {
        if let Ok(task) = self.task.get_mut()
            && let Some(task) = task.take()
        {
            task.abort();
        }
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "Hermes Gateway client is closed")
}
