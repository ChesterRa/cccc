use super::*;
use anyhow::{Result, anyhow};
use cccc_contracts::codex_voice::VoiceCallMode;

impl ActiveSession {
    pub(super) fn matches_start(
        &self,
        client_session_id: &str,
        offer_digest: &[u8; 32],
        provider: cccc_contracts::codex_voice::VoiceProvider,
        voice: &str,
        context: Option<&cccc_contracts::codex_voice::VoiceApplicationContext>,
    ) -> bool {
        self.client_session_id == client_session_id
            && self.call.provider() == provider
            && &self.offer_digest == offer_digest
            && self.voice == voice
            && self.call.application_context() == context
    }

    pub(crate) fn notification_status(&self) -> tokio::sync::watch::Receiver<bool> {
        self.notification_paused.subscribe()
    }

    pub(crate) fn pause_notifications(&self) {
        self.notification_paused.send_replace(true);
    }

    pub(crate) fn call(&self) -> &Arc<CodexVoiceCall> {
        &self.call
    }

    pub(crate) fn analyst(&self) -> Option<Arc<AnalystRuntime>> {
        self.analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(super) fn bind_realtime_analyst(&self, analyst: Arc<AnalystRuntime>) -> Result<()> {
        let mut attachment = self
            .analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if attachment.is_some() {
            anyhow::bail!("The Voice call already has an Analyst");
        }
        self.call.bind_realtime_analyst(analyst.analyst())?;
        *attachment = Some(analyst);
        Ok(())
    }

    pub(crate) fn detach_realtime_analyst(&self, expected_generation: &str) -> bool {
        let mut attachment = self
            .analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if attachment
            .as_ref()
            .is_none_or(|analyst| analyst.analyst.generation() != expected_generation)
            || !self.call.detach_realtime_analyst(expected_generation)
        {
            return false;
        }
        *attachment = None;
        true
    }

    pub(crate) fn realtime(&self) -> Option<&RealtimeTarget> {
        self.realtime.as_ref()
    }

    pub(crate) fn info(&self) -> SessionInfo {
        let mode = self.call.mode();
        SessionInfo {
            provider: self.call.provider(),
            generation: self.call.generation().to_owned(),
            analyst_generation: self
                .analyst()
                .map(|analyst| analyst.analyst.generation().to_owned()),
            mode,
            voice: self.voice.clone(),
            connected: self.connection_state.load(Ordering::Acquire) == CONNECTION_ATTACHED,
            target: self
                .realtime()
                .map(|binding| {
                    let (target, revision) = binding.current();
                    (target.view, revision)
                })
                .or_else(|| {
                    (mode == VoiceCallMode::Assistant).then(|| (VoiceTargetView::chet(), 1))
                }),
        }
    }

    pub(super) fn attach(self: &Arc<Self>) -> Result<SessionAttachment> {
        self.connection_state
            .compare_exchange(
                CONNECTION_UNATTACHED,
                CONNECTION_ATTACHED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map_err(|_| anyhow!("Codex Voice call already has a browser connection"))?;
        Ok(SessionAttachment {
            session: Arc::clone(self),
        })
    }
}

impl RealtimeTarget {
    pub(crate) fn new(target: SelectedVoiceTarget, principal: VoiceRelayPrincipal) -> Self {
        let group_context = matches!(target.view.identity, VoiceTarget::Member { .. });
        Self {
            principal,
            admission: Mutex::new(()),
            cancelled: Arc::new(AtomicBool::new(false)),
            initial: target.view.identity.clone(),
            current: StdMutex::new((target, 1)),
            group_context: AtomicBool::new(group_context),
        }
    }

    pub(crate) fn current(&self) -> (SelectedVoiceTarget, u64) {
        self.current
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn confirm(&self, target: SelectedVoiceTarget, revision: u64) {
        if matches!(target.view.identity, VoiceTarget::Member { .. }) {
            self.note_group_context();
        }
        *self
            .current
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = (target, revision);
    }

    pub(crate) fn note_group_context(&self) {
        self.group_context.store(true, Ordering::Release);
    }

    pub(crate) fn allows_private_context(&self) -> bool {
        !self.group_context.load(Ordering::Acquire)
    }
}

impl SessionAttachment {
    pub(crate) fn session(&self) -> &Arc<ActiveSession> {
        &self.session
    }
}

impl Drop for SessionAttachment {
    fn drop(&mut self) {
        let _ = self.session.connection_state.compare_exchange(
            CONNECTION_ATTACHED,
            CONNECTION_UNATTACHED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}
