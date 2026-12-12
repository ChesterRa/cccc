use super::codex_voice_analyst::{AnalystEvent, AnalystSession, ElicitationAction, TurnReceipt};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::{Mutex as AsyncMutex, broadcast};
use tokio::task::JoinHandle;

mod events;
mod queue;
pub use queue::GroupWaitDeadline;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::collect_normalized_events_for_test;
#[cfg(all(test, unix))]
pub(crate) use tests::test_session as lifecycle_test_session;
mod turn_wait;
mod turns;

const EVENT_CAPACITY: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AnalystTurnOrigin {
    Voice,
    RealtimeVoice,
    Terminal,
    /// Plain text from the private Chet Chat, on the bound OpenCode backend.
    ChetText,
    /// A durable Group input is admitted between user text and Voice turns.
    Group,
    ActorResult {
        speakable: bool,
    },
}

impl AnalystTurnOrigin {
    fn is_voice(self) -> bool {
        matches!(self, Self::Voice | Self::RealtimeVoice)
    }

    pub fn speakable(self) -> bool {
        self.is_voice() || matches!(self, Self::ActorResult { speakable: true })
    }

    pub fn is_actor_result(self) -> bool {
        matches!(self, Self::ActorResult { .. })
    }

    fn merged(self, other: Self) -> Self {
        match (self, other) {
            (Self::RealtimeVoice, _) | (_, Self::RealtimeVoice) => Self::RealtimeVoice,
            (Self::Voice, _) | (_, Self::Voice) => Self::Voice,
            (Self::ActorResult { speakable: a }, Self::ActorResult { speakable: b }) => {
                Self::ActorResult { speakable: a || b }
            }
            (Self::ChetText, origin)
            | (origin, Self::ChetText)
            | (Self::Terminal, origin)
            | (origin, Self::Terminal)
            | (Self::Group, origin)
            | (origin, Self::Group) => origin,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum AnalystLifecycleEvent {
    Started {
        receipt: TurnReceipt,
        origin: AnalystTurnOrigin,
    },
    Associated {
        receipt: TurnReceipt,
        origin: AnalystTurnOrigin,
    },
    Progress {
        turn_id: String,
        text: String,
        speakable: bool,
    },
    Completed {
        source: AnalystCompletionSource,
        turn_id: String,
        delegation_id: String,
        delegation_ids: Vec<String>,
        status: String,
        error: String,
        result: String,
        speakable: bool,
    },
    NeedsAttention {
        #[serde(deserialize_with = "attention_code")]
        code: AttentionCode,
    },
    Disconnected,
    /// All events observed for an explicitly stopped owner have been published.
    Retired,
    Queued {
        delegation_id: String,
        position: usize,
    },
}

type AttentionCode = &'static str;

// Closed list of diagnostic codes allowed on the private owner channel.
fn attention_code<'de, D: serde::Deserializer<'de>>(de: D) -> Result<&'static str, D::Error> {
    match <String as serde::Deserialize>::deserialize(de)?.as_str() {
        "unexpected_approval" => Ok("unexpected_approval"),
        "analyst_event_gap" => Ok("analyst_event_gap"),
        "actor_result_return_failed" => Ok("actor_result_return_failed"),
        _ => Err(serde::de::Error::custom("unknown analyst attention code")),
    }
}

/// A host error after an admission attempt does not prove what the Runtime did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AnalystCompletionSource {
    Runtime,
    HostNotStarted,
    RuntimeNotStarted,
    /// The Group owner has already persisted expiry of this unsubmitted input.
    HostGroupWaitExpired,
    HostUnconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VoiceDelegationAdmission {
    Turn(TurnReceipt),
    NativeInput {
        delegation_id: String,
        text: String,
    },
    NativeInputPending,
    Queued {
        delegation_id: String,
        position: usize,
    },
}

#[derive(Debug)]
struct ActiveTurn {
    turn_id: String,
    latest_delegation_id: String,
    delegation_ids: Vec<String>,
    origin: AnalystTurnOrigin,
    cancelling: bool,
    deltas: String,
    completed_text: String,
    result_overflowed: bool,
}

#[derive(Debug, Clone)]
struct PendingStart {
    delegation_id: String,
    origin: AnalystTurnOrigin,
    cancelling: bool,
}

#[derive(Debug, Default)]
struct LifecycleState {
    active: Option<ActiveTurn>,
    pending: Option<PendingStart>,
    settled_pending: Option<TurnReceipt>,
    native_pending: VecDeque<PendingStart>,
    resumed_inbox_pending: bool,
    source_waits: Vec<Weak<queue::ObservedDeadline>>,
    delegations: HashMap<String, TurnReceipt>,
    invalidated: bool,
    retiring: bool,
    queue: VecDeque<queue::QueuedInput>,
    host_context_sent: bool,
    acp_inputs: HashMap<String, ([u8; 32], AnalystTurnOrigin)>,
}

pub(crate) struct AnalystLifecycle {
    session: Arc<AnalystSession>,
    state: AsyncMutex<LifecycleState>,
    events: broadcast::Sender<AnalystLifecycleEvent>,
    monitor: Mutex<Option<JoinHandle<()>>>,
    finish_monitor: Arc<tokio::sync::Notify>,
    queue_task: Mutex<Option<JoinHandle<()>>>,
    queue_notify: Arc<tokio::sync::Notify>,
    queue_len: std::sync::atomic::AtomicUsize,
}

impl AnalystLifecycle {
    pub(crate) fn start(session: Arc<AnalystSession>) -> Arc<Self> {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let mut source = session.subscribe();
        let resumed_inbox_pending = session.has_resumed_inbox();
        let finish_monitor = Arc::new(tokio::sync::Notify::new());
        let lifecycle = Arc::new(Self {
            session,
            state: AsyncMutex::new(LifecycleState {
                resumed_inbox_pending,
                ..Default::default()
            }),
            events,
            monitor: Mutex::new(None),
            finish_monitor: Arc::clone(&finish_monitor),
            queue_task: Mutex::new(None),
            queue_notify: Arc::new(tokio::sync::Notify::new()),
            queue_len: std::sync::atomic::AtomicUsize::new(0),
        });
        let weak = Arc::downgrade(&lifecycle);
        let task = tokio::spawn(async move {
            loop {
                // A provider may close without publishing a disconnect. Once its
                // producer has stopped, finish after draining everything it sent.
                let received = tokio::select! {
                    biased;
                    event = source.recv() => event,
                    _ = finish_monitor.notified() => break,
                };
                match received {
                    Ok(event) => {
                        let disconnected = event.message["method"]
                            == super::codex_voice_analyst::MANAGED_AGENT_DISCONNECTED_METHOD;
                        let Some(lifecycle) = Weak::upgrade(&weak) else {
                            break;
                        };
                        if disconnected
                            && (event.message["params"]["expected"] == true
                                || lifecycle.state.lock().await.retiring)
                        {
                            break;
                        }
                        lifecycle.handle(event).await;
                        lifecycle.queue_notify.notify_one();
                        if disconnected {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(
                            skipped,
                            "Voice Analyst lifecycle reader fell behind; invalidating the unreplayable session"
                        );
                        if let Some(lifecycle) = Weak::upgrade(&weak) {
                            lifecycle.invalidate().await;
                            if let Err(error) = lifecycle
                                .session
                                .stop_for_voice(lifecycle.session.generation())
                                .await
                            {
                                tracing::warn!(%error, "failed to stop invalid Voice Analyst session");
                            }
                        }
                        break;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        if let Some(lifecycle) = Weak::upgrade(&weak) {
                            lifecycle.invalidate().await;
                        }
                        break;
                    }
                }
            }
        });
        *lifecycle
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(task);
        // Native sessions also use this queue when a Group input must wait
        // for an existing text turn. Ordinary native input is unchanged.
        queue::start(&lifecycle);
        lifecycle
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<AnalystLifecycleEvent> {
        self.events.subscribe()
    }

    /// Snapshot work known to this lifecycle without waiting on a provider RPC.
    /// None means the owner is busy, not that the queue is empty.
    pub(crate) fn try_in_flight(&self) -> Option<(Vec<String>, Vec<String>)> {
        let state = self.state.try_lock().ok()?;
        let queued = state
            .pending
            .iter()
            .chain(state.native_pending.iter())
            .map(|item| item.delegation_id.clone())
            .chain(state.queue.iter().map(|input| input.delegation_id.clone()))
            .collect();
        let working = state
            .active
            .as_ref()
            .map(|active| active.delegation_ids.clone())
            .unwrap_or_default();
        Some((queued, working))
    }

    async fn invalidate(&self) {
        let mut state = self.state.lock().await;
        self.invalidate_locked(&mut state);
    }

    fn invalidate_locked(&self, state: &mut LifecycleState) {
        if state.invalidated {
            return;
        }
        queue::update_group_waits(state, tokio::time::Instant::now());
        state.source_waits.clear();
        state.active = None;
        state.pending = None;
        state.settled_pending = None;
        state.native_pending.clear();
        // Queued inputs never reached the Runtime: say so, as a cancel does.
        state.queue.retain(|input| {
            if input.wait_expired() {
                return true;
            }
            self.complete_unadmitted_input(
                &input.delegation_id,
                input.origin,
                "cancelled",
                "",
                AnalystCompletionSource::HostNotStarted,
            );
            false
        });
        self.queue_len
            .store(state.queue.len(), std::sync::atomic::Ordering::Release);
        state.invalidated = true;
        let _ = self.events.send(AnalystLifecycleEvent::Disconnected);
    }

    pub(crate) async fn begin_retirement<E>(
        &self,
        save_intent: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let mut state = self.state.lock().await;
        save_intent()?;
        queue::update_group_waits(&mut state, tokio::time::Instant::now());
        state.retiring = true;
        self.queue_notify.notify_one();
        Ok(())
    }

    pub(crate) async fn finish_retirement(&self) -> anyhow::Result<()> {
        self.finish_monitor.notify_one();
        let monitor = self
            .monitor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let queue = self
            .queue_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let monitor_result = match monitor {
            Some(task) => task.await,
            None => Ok(()),
        };
        let queue_result = match queue {
            Some(task) => task.await,
            None => Ok(()),
        };
        self.invalidate().await;
        let _ = self.events.send(AnalystLifecycleEvent::Retired);
        monitor_result?;
        queue_result?;
        Ok(())
    }
}

impl Drop for AnalystLifecycle {
    fn drop(&mut self) {
        if let Ok(mut task) = self.queue_task.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
        if let Ok(mut monitor) = self.monitor.lock()
            && let Some(task) = monitor.take()
        {
            task.abort();
        }
    }
}
