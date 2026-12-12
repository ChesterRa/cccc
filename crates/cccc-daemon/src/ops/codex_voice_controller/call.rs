#[cfg(test)]
use super::delegation::validate_delegation;
use super::projection::{
    CallProjection, delegation_context_commands, grok_report_command, session_context_commands,
    validate_final_result,
};
use super::*;
use anyhow::{Context, Result, bail};
use cccc_contracts::codex_voice::VoiceHandoffContext;
use cccc_contracts::codex_voice::relay::VoiceRelayPrincipal;
use serde_json::Value;

impl CodexVoiceCall {
    #[cfg(test)]
    pub async fn launch(home: &HomeLayout, analyst: LaunchConfig) -> Result<Self> {
        let analyst = Arc::new(CodexVoiceAnalyst::launch(home, analyst).await?);
        Self::start(home, Some(analyst), None).await
    }

    pub async fn start(
        home: &HomeLayout,
        analyst: Option<Arc<CodexVoiceAnalyst>>,
        application_context: Option<cccc_contracts::codex_voice::VoiceApplicationContext>,
    ) -> Result<Self> {
        Self::start_with_provider(
            home,
            analyst,
            application_context,
            cccc_contracts::codex_voice::VoiceProvider::Codex,
        )
        .await
    }

    pub async fn start_with_provider(
        home: &HomeLayout,
        analyst: Option<Arc<CodexVoiceAnalyst>>,
        application_context: Option<cccc_contracts::codex_voice::VoiceApplicationContext>,
        provider: cccc_contracts::codex_voice::VoiceProvider,
    ) -> Result<Self> {
        Self::start_bound(home, analyst, application_context, provider, None).await
    }

    pub async fn start_realtime(
        home: &HomeLayout,
        analyst: Option<Arc<CodexVoiceAnalyst>>,
        principal: &VoiceRelayPrincipal,
    ) -> Result<Self> {
        Self::start_bound(
            home,
            analyst,
            None,
            cccc_contracts::codex_voice::VoiceProvider::Codex,
            Some(principal),
        )
        .await
    }

    async fn start_bound(
        home: &HomeLayout,
        analyst: Option<Arc<CodexVoiceAnalyst>>,
        application_context: Option<cccc_contracts::codex_voice::VoiceApplicationContext>,
        provider: cccc_contracts::codex_voice::VoiceProvider,
        principal: Option<&VoiceRelayPrincipal>,
    ) -> Result<Self> {
        let mode = application_context
            .as_ref()
            .map(|context| context.mode())
            .unwrap_or_default();
        if principal.is_none()
            && (mode == cccc_contracts::codex_voice::VoiceCallMode::Assistant) != analyst.is_some()
        {
            bail!("Voice call mode and Analyst ownership do not match");
        }
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let owner_id = format!("codex-voice:{generation}");
        let lease = match principal {
            Some(principal) => CallLease::acquire_realtime(home, principal, &owner_id),
            None => CallLease::acquire(home, "", "", &owner_id),
        }?;
        Ok(Self {
            provider,
            generation,
            application_context,
            analyst: Mutex::new(analyst),
            realtime: principal.is_some(),
            lease,
            state: tokio::sync::Mutex::new(CallState::default()),
        })
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn provider(&self) -> cccc_contracts::codex_voice::VoiceProvider {
        self.provider
    }

    pub fn relay_lease_id(&self) -> Result<String> {
        if !self.realtime {
            bail!("Voice call has no relay authority");
        }
        self.lease.current_id()
    }

    pub fn application_context(
        &self,
    ) -> Option<&cccc_contracts::codex_voice::VoiceApplicationContext> {
        self.application_context.as_ref()
    }

    fn delegation_input(&self, request: &str, conversation: &VoiceHandoffContext) -> String {
        let relayed;
        let request = if self.realtime {
            relayed = cccc_contracts::codex_voice::relay::with_source_note(request);
            relayed.as_str()
        } else {
            request
        };
        let request = conversation.analyst_input(request);
        match &self.application_context {
            Some(context) => context.analyst_input(&request),
            None => request,
        }
    }

    #[cfg(test)]
    pub fn analyst_thread_id(&self) -> String {
        self.require_analyst()
            .expect("assistant fixture")
            .thread_id()
            .to_owned()
    }

    #[cfg(test)]
    pub fn analyst_tui_command(&self) -> Vec<String> {
        self.require_analyst()
            .expect("assistant fixture")
            .tui_command()
    }

    #[cfg(test)]
    pub fn analyst_tui_ready(&self) -> bool {
        self.require_analyst()
            .expect("assistant fixture")
            .tui_ready()
    }

    #[cfg(test)]
    pub fn subscribe_analyst(&self) -> broadcast::Receiver<AnalystEvent> {
        self.require_analyst()
            .expect("assistant fixture")
            .subscribe()
    }

    pub fn analyst(&self) -> Option<Arc<CodexVoiceAnalyst>> {
        self.analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn bind_realtime_analyst(&self, analyst: Arc<CodexVoiceAnalyst>) -> Result<()> {
        let mut attachment = self
            .analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !self.realtime || attachment.is_some() {
            bail!("The Voice call cannot bind this Analyst");
        }
        *attachment = Some(analyst);
        Ok(())
    }

    pub fn detach_realtime_analyst(&self, expected_generation: &str) -> bool {
        let mut attachment = self
            .analyst
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !self.realtime
            || attachment
                .as_ref()
                .is_none_or(|analyst| analyst.generation() != expected_generation)
        {
            return false;
        }
        *attachment = None;
        true
    }

    pub fn mode(&self) -> cccc_contracts::codex_voice::VoiceCallMode {
        self.application_context
            .as_ref()
            .map(|context| context.mode())
            .unwrap_or_default()
    }

    fn require_analyst(&self) -> Result<Arc<CodexVoiceAnalyst>> {
        self.analyst().context("This Voice call has no Analyst")
    }

    pub fn heartbeat(&self, expected_generation: &str) -> Result<()> {
        self.require_generation(expected_generation)?;
        self.lease.heartbeat()
    }

    /// The recording lease uses synchronous file locking. Web callers must not
    /// run that I/O on an async runtime worker.
    pub async fn heartbeat_for_web(self: &Arc<Self>, expected_generation: &str) -> Result<()> {
        let call = Arc::clone(self);
        let generation = expected_generation.to_owned();
        tokio::task::spawn_blocking(move || call.heartbeat(&generation))
            .await
            .context("join Codex Voice lease heartbeat worker")?
    }

    #[cfg(test)]
    pub async fn begin_provider_event(
        &self,
        expected_generation: &str,
        event: &Value,
    ) -> Result<Option<TurnReceipt>> {
        self.require_generation(expected_generation)?;
        if self.mode() != cccc_contracts::codex_voice::VoiceCallMode::Assistant {
            return Ok(None);
        }
        let Some(delegation) = parse_provider_delegation_for(self.provider, event)? else {
            return Ok(None);
        };
        self.begin_delegation(expected_generation, &delegation)
            .await
            .map(Some)
    }

    pub async fn route_provider_event(
        &self,
        expected_generation: &str,
        event: &Value,
        conversation: &VoiceHandoffContext,
    ) -> Result<Option<VoiceDelegationAdmission>> {
        self.require_generation(expected_generation)?;
        if self.mode() != cccc_contracts::codex_voice::VoiceCallMode::Assistant {
            return Ok(None);
        }
        let Some(mut delegation) = parse_provider_delegation_for(self.provider, event)? else {
            return Ok(None);
        };
        if self.provider == cccc_contracts::codex_voice::VoiceProvider::Grok {
            delegation.id = format!("grok:{}:{}", self.generation, delegation.id);
        }
        let origin = if self.realtime {
            AnalystTurnOrigin::RealtimeVoice
        } else {
            AnalystTurnOrigin::Voice
        };
        // The parser validated the raw provider ID and payload. The host-only
        // namespace must not consume that provider's 256-byte ID budget.
        let admission = self
            .require_analyst()?
            .admit_input(
                &delegation.id,
                &self.delegation_input(&delegation.text, conversation),
                origin,
            )
            .await?;
        if let VoiceDelegationAdmission::Turn(receipt) = &admission {
            self.follow_analyst_turn(receipt).await;
        }
        Ok(Some(admission))
    }

    pub async fn reject_native_delegation(
        &self,
        expected_generation: &str,
        delegation_id: &str,
    ) -> Result<bool> {
        self.require_generation(expected_generation)?;
        self.require_analyst()?
            .reject_native_input(delegation_id)
            .await
    }

    #[cfg(test)]
    pub(super) async fn begin_delegation(
        &self,
        expected_generation: &str,
        delegation: &ProviderDelegation,
    ) -> Result<TurnReceipt> {
        self.require_generation(expected_generation)?;
        validate_delegation(delegation)?;
        let admission = self
            .require_analyst()?
            .local()
            .lifecycle
            .admit_voice(
                &delegation.id,
                &self.delegation_input(&delegation.text, &VoiceHandoffContext::default()),
            )
            .await?;
        let turn = match admission {
            VoiceDelegationAdmission::Turn(turn) => turn,
            VoiceDelegationAdmission::NativeInput { delegation_id, .. } => {
                let _ = self
                    .require_analyst()?
                    .local()
                    .lifecycle
                    .reject_native_voice(&delegation_id)
                    .await?;
                bail!("test caller cannot deliver a native Runtime Voice input")
            }
            VoiceDelegationAdmission::NativeInputPending => {
                bail!("test caller cannot replay a pending native Runtime Voice input")
            }
            VoiceDelegationAdmission::Queued { .. } => {
                bail!("test caller must observe the queued ACP input through lifecycle events")
            }
        };
        self.follow_analyst_turn(&turn).await;
        Ok(turn)
    }

    #[cfg(test)]
    pub async fn steer(
        &self,
        expected_generation: &str,
        delegation_id: &str,
        text: &str,
    ) -> Result<()> {
        self.require_generation(expected_generation)?;
        self.require_analyst()?
            .local()
            .lifecycle
            .steer_voice(delegation_id, text)
            .await
    }

    #[cfg(test)]
    pub async fn cancel(&self, expected_generation: &str, delegation_id: &str) -> Result<()> {
        self.require_generation(expected_generation)?;
        self.require_analyst()?
            .local()
            .lifecycle
            .cancel_voice(delegation_id)
            .await?;
        Ok(())
    }

    pub async fn cancel_current(&self, expected_generation: &str) -> Result<bool> {
        self.require_generation(expected_generation)?;
        let Some(analyst) = self.analyst() else {
            return Ok(false);
        };
        analyst.cancel_current().await
    }

    pub async fn follow_analyst_turn(&self, receipt: &TurnReceipt) {
        let mut state = self.state.lock().await;
        state
            .projections
            .entry(receipt.turn_id.clone())
            .and_modify(|projection| {
                projection.delegation_id = receipt.delegation_id.clone();
                if !projection.delegation_ids.contains(&receipt.delegation_id) {
                    projection
                        .delegation_ids
                        .push(receipt.delegation_id.clone());
                }
            })
            .or_insert_with(|| CallProjection {
                delegation_id: receipt.delegation_id.clone(),
                delegation_ids: vec![receipt.delegation_id.clone()],
                ..CallProjection::default()
            });
    }

    pub async fn project_analyst_delta(
        &self,
        expected_generation: &str,
        analyst_turn_id: &str,
        delta: &str,
    ) -> Result<Vec<Value>> {
        self.require_generation(expected_generation)?;
        if delta.is_empty() {
            return Ok(Vec::new());
        }
        let mut state = self.state.lock().await;
        let Some(projection) = state.projections.get_mut(analyst_turn_id) else {
            return Ok(Vec::new());
        };
        if projection.projected {
            return Ok(Vec::new());
        }
        if self.provider == cccc_contracts::codex_voice::VoiceProvider::Grok {
            // The Analyst UI still streams progress. Grok receives one complete
            // report per result so partial speech cannot consume its final answer.
            return Ok(Vec::new());
        }
        let chunks = projection.progress.push(delta)?;
        Ok(chunks
            .into_iter()
            .flat_map(|chunk| session_context_commands(&chunk))
            .collect())
    }

    pub async fn take_final_projection(
        &self,
        expected_generation: &str,
        delegation_id: &str,
        analyst_turn_id: &str,
        result: &str,
    ) -> Result<Option<FinalProjection>> {
        self.require_generation(expected_generation)?;
        let result = validate_final_result(result)?;
        let mut call_state = self.state.lock().await;
        let Some(projection) = call_state.projections.get_mut(analyst_turn_id) else {
            return Ok(None);
        };
        if projection.projected {
            return Ok(None);
        }
        if projection.delegation_id.is_empty() && !delegation_id.trim().is_empty() {
            projection.delegation_id = delegation_id.trim().to_owned();
        }
        let target = projection.delegation_id.clone();
        let commands = if self.provider == cccc_contracts::codex_voice::VoiceProvider::Grok {
            vec![grok_report_command(
                &self.generation,
                &projection.delegation_ids,
                analyst_turn_id,
                result,
            )]
        } else {
            let had_progress = projection.progress.streamed();
            let remaining = projection.progress.finish(result);
            if had_progress || projection.delegation_ids.len() > 1 {
                remaining
                    .into_iter()
                    .flat_map(|chunk| session_context_commands(&chunk))
                    .collect()
            } else {
                remaining
                    .into_iter()
                    .flat_map(|chunk| delegation_context_commands(&target, &chunk))
                    .collect()
            }
        };
        projection.projected = true;
        Ok(Some(FinalProjection {
            delegation_id: target,
            delegation_ids: projection.delegation_ids.clone(),
            commands,
        }))
    }

    pub async fn settle_without_projection(
        &self,
        expected_generation: &str,
        analyst_turn_id: &str,
    ) -> Result<bool> {
        self.require_generation(expected_generation)?;
        let mut state = self.state.lock().await;
        let Some(projection) = state.projections.get_mut(analyst_turn_id) else {
            return Ok(false);
        };
        if projection.projected {
            return Ok(false);
        }
        projection.projected = true;
        projection.progress = Default::default();
        Ok(true)
    }

    pub async fn stop(&self, expected_generation: &str) -> Result<()> {
        self.stop_sync(expected_generation)
    }

    /// Lease file locking is blocking; the Web cleanup barrier must not wait
    /// for it on an async worker thread.
    pub async fn stop_for_web(self: &Arc<Self>, expected_generation: &str) -> Result<()> {
        let call = Arc::clone(self);
        let generation = expected_generation.to_owned();
        tokio::task::spawn_blocking(move || call.stop_sync(&generation))
            .await
            .context("join Codex Voice lease cleanup worker")?
    }

    fn stop_sync(&self, expected_generation: &str) -> Result<()> {
        self.require_generation(expected_generation)?;
        self.lease
            .release()
            .context("release Codex Voice microphone lease")
    }

    fn require_generation(&self, expected: &str) -> Result<()> {
        if expected == self.generation {
            Ok(())
        } else {
            bail!("stale Codex Voice call generation")
        }
    }
}
