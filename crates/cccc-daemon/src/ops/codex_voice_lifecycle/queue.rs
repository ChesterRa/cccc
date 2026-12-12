use super::*;
use std::sync::OnceLock;

pub(super) const MAX_QUEUED_INPUTS: usize = 32;

/// The source worker owns this deadline while it waits to submit the Group
/// request. Its owner can observe the private inbox without submitting work.
#[derive(Debug, Clone)]
pub struct GroupWaitDeadline(Arc<ObservedDeadline>);

#[derive(Debug)]
pub(super) struct ObservedDeadline {
    at: tokio::time::Instant,
    blocked_at_deadline: OnceLock<bool>,
}

impl GroupWaitDeadline {
    pub fn new(at: tokio::time::Instant) -> Self {
        Self(Arc::new(ObservedDeadline {
            at,
            blocked_at_deadline: OnceLock::new(),
        }))
    }

    /// An elapsed deadline observed while Chet was stopped had no live blocker.
    pub fn observe_idle(&self, now: tokio::time::Instant) {
        if now >= self.0.at {
            let _ = self.0.blocked_at_deadline.set(false);
        }
    }

    pub(crate) fn remaining_ms(&self) -> u64 {
        self.0
            .at
            .saturating_duration_since(tokio::time::Instant::now())
            .as_millis()
            .min(600_000) as u64
    }

    pub(crate) fn observation(&self) -> Option<bool> {
        self.0.blocked_at_deadline.get().copied()
    }

    pub(crate) fn mark_expired(&self) {
        let _ = self.0.blocked_at_deadline.set(true);
    }

    pub fn expired(&self) -> bool {
        self.0.blocked_at_deadline.get() == Some(&true)
    }
}

#[derive(Debug)]
pub(super) struct QueuedInput {
    pub delegation_id: String,
    pub text: String,
    pub origin: AnalystTurnOrigin,
    wait: Option<GroupWaitDeadline>,
}

impl QueuedInput {
    pub(super) fn new(id: &str, text: &str, origin: AnalystTurnOrigin) -> Self {
        Self {
            delegation_id: id.into(),
            text: text.into(),
            origin,
            wait: None,
        }
    }

    pub(super) fn wait_expired(&self) -> bool {
        self.wait.as_ref().is_some_and(GroupWaitDeadline::expired)
    }
}

/// Private Chat can share local private or native terminal work, up to the
/// adapter's bounded inbox. All other origins retain a separate turn.
pub(super) fn can_admit_private(state: &LifecycleState) -> bool {
    state.pending.is_none()
        && state.native_pending.len() < MAX_QUEUED_INPUTS
        && state
            .native_pending
            .iter()
            .all(|input| input.origin == AnalystTurnOrigin::ChetText)
        && state.active.as_ref().is_none_or(|turn| {
            matches!(
                turn.origin,
                AnalystTurnOrigin::Terminal | AnalystTurnOrigin::ChetText
            )
        })
}

pub(super) fn can_dispatch_front(state: &LifecycleState) -> bool {
    let Some(front) = state.queue.front() else {
        return false;
    };
    if state.invalidated || front.wait_expired() {
        return false;
    }
    if front.origin == AnalystTurnOrigin::ChetText
        && can_admit_private(state)
        && !state
            .queue
            .iter()
            .any(|item| item.origin == AnalystTurnOrigin::Group)
    {
        return true;
    }
    state.active.is_none()
        && state.pending.is_none()
        && state.native_pending.is_empty()
        && !(state.resumed_inbox_pending && front.origin == AnalystTurnOrigin::Group)
}

pub(super) fn start(lifecycle: &Arc<AnalystLifecycle>) {
    let weak = Arc::downgrade(lifecycle);
    let notify = Arc::clone(&lifecycle.queue_notify);
    let task = tokio::spawn(async move {
        let mut deadline = None;
        'queue: loop {
            if let Some(at) = deadline.take() {
                tokio::select! {
                    _ = tokio::time::sleep_until(at) => {},
                    _ = notify.notified() => {},
                }
            } else {
                notify.notified().await;
            }
            let Some(lifecycle) = weak.upgrade() else {
                break;
            };
            loop {
                let mut state = lifecycle.state.lock().await;
                if state.retiring {
                    break 'queue;
                }
                deadline = update_group_waits(&mut state, tokio::time::Instant::now());
                if !can_dispatch_front(&state) {
                    break;
                }
                let input = state.queue.pop_front().expect("eligible queue head");
                lifecycle
                    .queue_len
                    .store(state.queue.len(), std::sync::atomic::Ordering::Release);
                let admission = if input.origin == AnalystTurnOrigin::ChetText {
                    let result = lifecycle
                        .submit_private_inbox(&input.delegation_id, &input.text, &mut state)
                        .await;
                    drop(state);
                    result
                } else {
                    lifecycle
                        .start_new(&input.delegation_id, &input.text, input.origin, state)
                        .await
                        .map(drop)
                };
                match admission {
                    Ok(_) => {}
                    Err(error) if super::turns::is_would_block(&error) => {
                        let mut state = lifecycle.state.lock().await;
                        lifecycle.requeue_after_busy(input, &mut state);
                        break;
                    }
                    Err(error) => {
                        tracing::warn!(%error,"Queued input could not be admitted; no replay");
                        let io_error = error.downcast_ref::<std::io::Error>();
                        let cancelled = io_error
                            .is_some_and(|error| error.kind() == std::io::ErrorKind::Interrupted);
                        use super::super::codex_voice_analyst::HermesCancelledBeforeStart;
                        let source = match io_error
                            .and_then(std::io::Error::get_ref)
                            .and_then(|cause| cause.downcast_ref::<HermesCancelledBeforeStart>())
                        {
                            Some(HermesCancelledBeforeStart::Host) => {
                                AnalystCompletionSource::HostNotStarted
                            }
                            Some(HermesCancelledBeforeStart::Runtime) => {
                                AnalystCompletionSource::RuntimeNotStarted
                            }
                            None => AnalystCompletionSource::HostUnconfirmed,
                        };
                        let diagnostic = error.root_cause().to_string();
                        lifecycle.complete_unadmitted_input(
                            &input.delegation_id,
                            input.origin,
                            if cancelled { "cancelled" } else { "failed" },
                            if cancelled { "" } else { &diagnostic },
                            source,
                        );
                    }
                }
            }
        }
    });
    *lifecycle
        .queue_task
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(task);
}

/// Keep the original deadline across normal host queuing. A private input
/// already ahead in the queue can become an upstream blocker when dispatched.
pub(super) fn update_group_waits(
    state: &mut LifecycleState,
    now: tokio::time::Instant,
) -> Option<tokio::time::Instant> {
    if state.retiring || state.invalidated {
        return None;
    }
    let blocked = state.resumed_inbox_pending
        || state
            .native_pending
            .iter()
            .any(|item| item.origin == AnalystTurnOrigin::ChetText);
    let mut next = None;
    let mut observe = |wait: &ObservedDeadline| {
        if now < wait.at {
            next = Some(next.map_or(wait.at, |at: tokio::time::Instant| at.min(wait.at)));
            true
        } else {
            wait.blocked_at_deadline.get_or_init(|| blocked);
            false
        }
    };
    // The submitting worker can be waiting for another Group's durable
    // outcome. Keep what was known at each source deadline even if its private
    // blocker is consumed before that worker reaches admission.
    state
        .source_waits
        .retain(|weak| weak.upgrade().is_some_and(|wait| observe(&wait)));
    for wait in state.queue.iter().filter_map(|input| input.wait.as_ref()) {
        observe(&wait.0);
    }
    next
}

impl AnalystLifecycle {
    pub(crate) async fn observe_group_wait(&self, wait: &GroupWaitDeadline) {
        if self.session.runtime() != cccc_contracts::ActorRuntime::Opencode {
            return;
        }
        let mut state = self.state.lock().await;
        if !state.invalidated && !state.retiring {
            // The Web work item and its eventual host queue entry share one observation.
            state.source_waits.push(Arc::downgrade(&wait.0));
            update_group_waits(&mut state, tokio::time::Instant::now());
            self.queue_notify.notify_one();
        }
    }

    pub(crate) async fn group_wait_expired(&self, id: &str) -> bool {
        self.state
            .lock()
            .await
            .queue
            .iter()
            .any(|input| input.delegation_id == id && input.wait_expired())
    }

    pub(crate) async fn settle_group_wait(&self, id: &str, source: AnalystCompletionSource) {
        let mut state = self.state.lock().await;
        let Some(index) = state
            .queue
            .iter()
            .position(|input| input.delegation_id == id && input.wait_expired())
        else {
            return;
        };
        let input = state.queue.remove(index).expect("position under lock");
        self.queue_len
            .store(state.queue.len(), std::sync::atomic::Ordering::Release);
        let status = if source == AnalystCompletionSource::HostGroupWaitExpired {
            "cancelled"
        } else {
            "unconfirmed"
        };
        self.complete_unadmitted_input(id, input.origin, status, "", source);
        self.queue_notify.notify_one();
    }

    /// Busy is a confirmed rejection. A lifecycle that was invalidated while
    /// admission was in flight cannot consume a requeued input.
    pub(super) fn requeue_after_busy(&self, input: QueuedInput, state: &mut LifecycleState) {
        if state.invalidated || state.retiring {
            self.complete_unadmitted_input(
                &input.delegation_id,
                input.origin,
                "cancelled",
                "",
                AnalystCompletionSource::HostNotStarted,
            );
            return;
        }
        state.queue.push_front(input);
        self.queue_len
            .store(state.queue.len(), std::sync::atomic::Ordering::Release);
    }

    pub(super) fn complete_unadmitted_input(
        &self,
        id: &str,
        origin: AnalystTurnOrigin,
        status: &str,
        error: &str,
        source: AnalystCompletionSource,
    ) {
        // Host outcomes have no provider receipt. One identity per broadcast
        // gives both Web consumers the same distinct persistence key.
        let _ = self.events.send(AnalystLifecycleEvent::Completed {
            source,
            turn_id: format!("host-input-{}", uuid::Uuid::new_v4().simple()),
            delegation_id: id.to_owned(),
            delegation_ids: vec![id.to_owned()],
            status: status.to_owned(),
            error: if status == "failed" {
                super::events::bounded_error(error)
            } else {
                String::new()
            },
            result: String::new(),
            speakable: origin.speakable(),
        });
    }

    pub(super) fn enqueue(
        &self,
        id: &str,
        text: &str,
        origin: AnalystTurnOrigin,
        state: tokio::sync::MutexGuard<'_, LifecycleState>,
    ) -> anyhow::Result<VoiceDelegationAdmission> {
        self.enqueue_until(id, text, origin, state, None)
    }

    pub(super) fn enqueue_until(
        &self,
        id: &str,
        text: &str,
        origin: AnalystTurnOrigin,
        mut state: tokio::sync::MutexGuard<'_, LifecycleState>,
        deadline: Option<&GroupWaitDeadline>,
    ) -> anyhow::Result<VoiceDelegationAdmission> {
        use sha2::Digest;
        let fingerprint: [u8; 32] = sha2::Sha256::digest(text.as_bytes()).into();
        if let Some(existing) = state.acp_inputs.get(id)
            && existing != &(fingerprint, origin)
        {
            anyhow::bail!("ACP input ID was reused with different content")
        }
        if let Some(receipt) = state.delegations.get(id) {
            return Ok(VoiceDelegationAdmission::Turn(receipt.clone()));
        }
        if let Some(index) = state
            .queue
            .iter()
            .position(|input| input.delegation_id == id)
        {
            if state.queue[index].text != text || state.queue[index].origin != origin {
                anyhow::bail!("Queued input ID was reused with different content")
            }
            return Ok(VoiceDelegationAdmission::Queued {
                delegation_id: id.to_owned(),
                position: index + 1,
            });
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.delegation_id == id)
        {
            return Ok(VoiceDelegationAdmission::Queued {
                delegation_id: id.to_owned(),
                position: 0,
            });
        }
        if state.acp_inputs.contains_key(id) {
            anyhow::bail!("ACP input outcome is unresolved or cancelled; it will not be replayed")
        }
        if state.queue.len() >= MAX_QUEUED_INPUTS {
            anyhow::bail!("ACP input queue is full; wait for or cancel the current investigation")
        }
        // A user speaking or typing while a Group input runs should not wait
        // behind additional Group work. Preserve arrival order among user
        // inputs and among all other queued inputs.
        let prioritize_user = self.session.runtime() != cccc_contracts::ActorRuntime::Opencode
            || state
                .pending
                .as_ref()
                .is_some_and(|input| input.origin == AnalystTurnOrigin::Group)
            || state
                .active
                .as_ref()
                .is_some_and(|turn| turn.origin == AnalystTurnOrigin::Group);
        let insert_at = if prioritize_user
            && matches!(
                origin,
                AnalystTurnOrigin::Voice
                    | AnalystTurnOrigin::RealtimeVoice
                    | AnalystTurnOrigin::Terminal
                    | AnalystTurnOrigin::ChetText
            ) {
            state
                .queue
                .iter()
                .position(|input| input.origin == AnalystTurnOrigin::Group)
                .unwrap_or(state.queue.len())
        } else {
            state.queue.len()
        };
        let mut input = QueuedInput::new(id, text, origin);
        input.wait = deadline.cloned();
        state.queue.insert(insert_at, input);
        state
            .acp_inputs
            .insert(id.to_owned(), (fingerprint, origin));
        let position = insert_at + 1;
        self.queue_len
            .store(state.queue.len(), std::sync::atomic::Ordering::Release);
        drop(state);
        self.queue_notify.notify_one();
        let _ = self.events.send(AnalystLifecycleEvent::Queued {
            delegation_id: id.to_owned(),
            position,
        });
        Ok(VoiceDelegationAdmission::Queued {
            delegation_id: id.to_owned(),
            position,
        })
    }

    pub(crate) fn queued_inputs(&self) -> usize {
        self.queue_len.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) async fn input_was_admitted(&self, id: &str) -> bool {
        self.state.lock().await.acp_inputs.contains_key(id)
    }

    pub(crate) async fn admit_terminal(
        &self,
        id: &str,
        text: &str,
    ) -> anyhow::Result<VoiceDelegationAdmission> {
        self.admit_input(id, text, AnalystTurnOrigin::Terminal)
            .await
    }
}
